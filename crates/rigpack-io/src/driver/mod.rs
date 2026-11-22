//! The radio-neutral driver (SPEC G3, R10, ADR 0014): it writes an image to a radio of a compiled-in
//! [`DriverPack`], in this order.
//!
//! 1. Image-only checks, before any frame or transport use: the pack can tell the identity of the image
//!    (`image-unknown`), and the image has the size of its model's plan (`image-size-plan`).
//! 2. Dry run is the default: without the live flag the driver opens nothing and sends nothing, and returns a
//!    [`DryRunPlan`] (identity, image size, the planned sessions with their block counts, the missing live
//!    preconditions).
//! 3. A live write needs the live flag and a backup directory that exists (`backup-dir-missing`).
//! 4. A full backup is read over a read-path session, with the read machine of the image's identity.
//! 5. The backup's identity is compared with the image's: `model-mismatch`, `firmware-mismatch`, `size-mismatch`
//!    (each names both values), `backup-unknown`.
//! 6. The backup is saved with its SHA-256 in the file name and a JSON sidecar, both flushed; an existing file of
//!    that name is kept when it is equal and never overwritten (`backup-exists-different`).
//! 7. The pack's image policy approves the image against the backup (`policy-refused`).
//! 8. The write session runs the write machine of the [`rigpack_proto::ApprovedImage`] on the write path. Its
//!    `SaveBackup` must have the saved digest (`backup-digest`). The driver ends the write on any disconnect
//!    (`write-disconnected`), whatever the machine answers; nothing is retried, reopened or sent again. On a read
//!    path a machine that answers a disconnect with frames ends the session with `send-after-disconnect`.
//! 9. The driver reconnects through the [`Opener`], a bounded number of attempts spaced on the injected [`Clock`]
//!    (`reconnect-exhausted`).
//! 10. A fresh read-path session reads the image back; it is compared with the approved image, leaving out the
//!     volatile ranges of the layout's regions (`readback-mismatch` names the offset, the region, the expected and
//!     the read byte).
//!
//! Every action batch of a machine goes through the gate of the session's own path, built with the pack's
//! session; a refused batch sends nothing (`gate-refused`). A failed run is `machine-failed` with the reason.
//!
//! The session loop serves stream transports. Packet-transport sessions and live sets through the driver are not
//! built yet. The generic [`Driver`] holds no branch (llvm-cov counts a generic function by its best
//! instantiation); the logic is in non-generic code over a table of the pack's functions.

mod backup;
mod readback;
pub(crate) mod session;
#[cfg(test)]
mod tests;

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rigpack_proto::{
    ApprovedImage, DriverPack, Gate, GatePath, Identity, ImagePolicy, Machine, Millis, ProtoError,
    Protocol,
};
use rigpack_spec::Region;

use crate::error::DriverError;
use crate::transport::Opener;

pub(crate) use session::GateFn;

/// The reconnect attempts of the kit default options.
pub const DEFAULT_RECONNECT_ATTEMPTS: u32 = 10;
/// The pause before each reconnect attempt of the kit default options, in milliseconds.
pub const DEFAULT_RECONNECT_DELAY_MS: Millis = 1000;

/// The clock the driver waits on: the pause between two frames and before each reconnect attempt. Tests inject a
/// virtual clock.
pub trait Clock {
    /// Wait `ms` milliseconds.
    fn sleep(&mut self, ms: Millis);
}

/// The wall clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn sleep(&mut self, ms: Millis) {
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// What the caller decides. [`DriverOptions::default`] is a dry run with the kit's reconnect defaults.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriverOptions {
    /// Write to the radio. Without it the driver only plans.
    pub live: bool,
    /// The directory the backup is saved in. A live write needs it to exist.
    pub backup_dir: Option<PathBuf>,
    /// Reconnect attempts before the read-back.
    pub reconnect_attempts: u32,
    /// The pause before each reconnect attempt, in milliseconds.
    pub reconnect_delay_ms: Millis,
}

impl Default for DriverOptions {
    fn default() -> DriverOptions {
        DriverOptions {
            live: false,
            backup_dir: None,
            reconnect_attempts: DEFAULT_RECONNECT_ATTEMPTS,
            reconnect_delay_ms: DEFAULT_RECONNECT_DELAY_MS,
        }
    }
}

/// A session the driver would run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSession {
    /// `backup`, `write` or `read-back`.
    pub name: &'static str,
    /// The gate path of its frames.
    pub path: GatePath,
    /// Blocks read (the write session reads its own backup first).
    pub read_blocks: usize,
    /// Blocks written.
    pub write_blocks: usize,
}

/// The result of a dry run: nothing was opened or sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DryRunPlan {
    /// The identity of the image.
    pub identity: Identity,
    /// The size of the image.
    pub image_size: usize,
    /// The sessions of a live write, in order.
    pub sessions: Vec<PlannedSession>,
    /// The live preconditions that are not met (`live flag`, `backup directory`).
    pub missing: Vec<&'static str>,
}

/// The result of a live write that was read back and compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The identity of the image (and of the radio).
    pub identity: Identity,
    /// The saved backup.
    pub backup: PathBuf,
    /// Its JSON sidecar.
    pub sidecar: PathBuf,
    /// The SHA-256 of the backup, hex.
    pub sha256: String,
    /// The reconnect attempt that succeeded before the read-back (1 for the first).
    pub reconnect_attempts: u32,
}

/// What a write did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// A dry run.
    DryRun(DryRunPlan),
    /// A live write.
    Written(Written),
}

/// The driver of the pack type `P`.
pub struct Driver<P: DriverPack + 'static> {
    pack_id: String,
    options: DriverOptions,
    pack: PhantomData<fn() -> P>,
}

/// A machine factory of a pack.
type MachineResult = Result<Box<dyn Machine>, ProtoError>;

/// The functions of a pack type, so the logic is not generic.
pub(crate) struct PackFns {
    pub(crate) identity: fn(&[u8]) -> Option<Identity>,
    pub(crate) read: fn(&Identity) -> MachineResult,
    pub(crate) write: fn(&Identity, ApprovedImage) -> MachineResult,
    pub(crate) regions: fn(&Identity) -> &'static [Region],
    pub(crate) gate: fn(GatePath, &Identity) -> Result<GateFn, ProtoError>,
    pub(crate) approve: fn(&[u8], Vec<u8>) -> Result<ApprovedImage, DriverError>,
    pub(crate) protocol: &'static str,
}

/// The gate of `path` for the pack type, narrowed by its session for `identity`.
fn gate_of<P: DriverPack + 'static>(
    path: GatePath,
    identity: &Identity,
) -> Result<GateFn, ProtoError> {
    Gate::<P>::new(path, &P::session(identity))
        .map(|g| Box::new(move |actions| g.gate_actions(actions)) as GateFn)
}

/// The image policy of the pack type, applied.
fn approve_of<P: DriverPack>(backup: &[u8], image: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    ImagePolicy::<P>::load()
        .map_err(DriverError::Pack)
        .and_then(|p| p.approve(backup, image).map_err(DriverError::PolicyRefused))
}

impl<P: DriverPack + 'static> Driver<P> {
    /// A driver for the pack `pack_id` (the backup files are named with it).
    pub fn new(pack_id: &str, options: DriverOptions) -> Driver<P> {
        Driver {
            pack_id: pack_id.to_string(),
            options,
            pack: PhantomData,
        }
    }

    /// Write `image` (or plan it, without the live flag). `opener` opens the line for each session; `clock` is
    /// what the driver waits on.
    pub fn write(
        &self,
        image: Vec<u8>,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        let pack = PackFns {
            identity: P::identity,
            read: P::read_machine,
            write: P::write_machine,
            regions: P::regions,
            gate: gate_of::<P>,
            approve: approve_of::<P>,
            protocol: P::PROTOCOL,
        };
        run(&pack, &self.pack_id, &self.options, image, opener, clock)
    }
}

/// Steps 1 to 3, then the live write.
fn run(
    pack: &PackFns,
    pack_id: &str,
    options: &DriverOptions,
    image: Vec<u8>,
    opener: &mut dyn Opener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    let identity = (pack.identity)(&image).ok_or(DriverError::ImageUnknown)?;
    if image.len() != identity.size {
        return Err(DriverError::ImageSizePlan {
            model: identity.model,
            image: image.len(),
            plan: identity.size,
        });
    }
    let dir = options.backup_dir.as_deref().filter(|d| d.is_dir());
    let missing: Vec<&'static str> = [
        (!options.live).then_some("live flag"),
        dir.is_none().then_some("backup directory"),
    ]
    .into_iter()
    .flatten()
    .collect();
    match (options.live, dir) {
        (false, _) => plan(pack.protocol, identity, image.len(), missing).map(Report::DryRun),
        (true, None) => Err(DriverError::BackupDirMissing {
            path: options.backup_dir.clone(),
        }),
        (true, Some(dir)) => {
            let live = Live {
                pack,
                pack_id,
                options,
                dir,
            };
            live.write(identity, image, opener, clock)
                .map(Report::Written)
        }
    }
}

/// The dry-run plan: the block counts come from the pack's protocol.
pub(crate) fn plan(
    protocol: &str,
    identity: Identity,
    image_size: usize,
    missing: Vec<&'static str>,
) -> Result<DryRunPlan, DriverError> {
    let (read, write) = serde_json::from_str(protocol)
        .map_err(|e| ProtoError::Spec {
            step: "protocol.json".to_string(),
            message: e.to_string(),
        })
        .and_then(|v| Protocol::from_value(&v))
        .and_then(|p| p.block_plan().map(|b| (b.read.len(), b.write.len())))
        .map_err(DriverError::Pack)?;
    let session = |name, path, write_blocks| PlannedSession {
        name,
        path,
        read_blocks: read,
        write_blocks,
    };
    Ok(DryRunPlan {
        identity,
        image_size,
        sessions: vec![
            session("backup", GatePath::Read, 0),
            session("write", GatePath::Write, write),
            session("read-back", GatePath::Read, 0),
        ],
        missing,
    })
}

/// Step 5: the backup's identity against the image's.
pub(crate) fn check_identity(
    image: &Identity,
    backup: Option<Identity>,
    backup_len: usize,
) -> Result<(), DriverError> {
    let radio = backup.ok_or(DriverError::BackupUnknown)?;
    if radio.model != image.model {
        return Err(DriverError::ModelMismatch {
            radio: radio.model,
            image: image.model.clone(),
        });
    }
    if radio.firmware != image.firmware {
        return Err(DriverError::FirmwareMismatch {
            radio: radio.firmware,
            image: image.firmware.clone(),
        });
    }
    match [backup_len, radio.size]
        .into_iter()
        .find(|&s| s != image.size)
    {
        Some(radio) => Err(DriverError::SizeMismatch {
            radio,
            image: image.size,
        }),
        None => Ok(()),
    }
}

/// A live write whose preconditions hold.
struct Live<'a> {
    pack: &'a PackFns,
    pack_id: &'a str,
    options: &'a DriverOptions,
    dir: &'a Path,
}

impl Live<'_> {
    /// Steps 4 to 10.
    fn write(
        &self,
        identity: Identity,
        image: Vec<u8>,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<Written, DriverError> {
        let pack = self.pack;
        let link = opener.open().map_err(DriverError::Io)?;
        let backup = session::read(pack, &identity, link, clock, "backup")?;
        check_identity(&identity, (pack.identity)(&backup), backup.len())?;
        let saved = backup::save(self.dir, self.pack_id, &identity, &backup)?;
        let approved = (pack.approve)(&backup, image)?;
        let expected = approved.image().to_vec();
        let link = opener.open().map_err(DriverError::Io)?;
        session::write(pack, &identity, approved, link, clock, &saved.sha256)?;
        let (link, attempts) = session::reconnect(
            opener,
            clock,
            self.options.reconnect_attempts,
            self.options.reconnect_delay_ms,
        )?;
        let read = session::read(pack, &identity, link, clock, "read-back")?;
        readback::compare(&expected, &read, (pack.regions)(&identity))?;
        Ok(Written {
            identity,
            backup: saved.image,
            sidecar: saved.sidecar,
            sha256: saved.sha256,
            reconnect_attempts: attempts,
        })
    }
}
