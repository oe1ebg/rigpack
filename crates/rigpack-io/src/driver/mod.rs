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
//! 7. The pack's image policy approves the image against the backup (`policy-refused`). With
//!    [`DriverOptions::all_blocks`] the approved image is marked to be written whole. When the pack's plan has
//!    `partial_write` (schema 0.3.4, capability P8), the image is not marked, no write block changed and the image
//!    equals the backup, the run stops here with [`Report::Unchanged`]: no further line is opened, no write-path gate
//!    is built, the write factory is not called and nothing is read back.
//! 8. The write session runs the write machine of the [`rigpack_proto::ApprovedImage`] on the write path; it sends
//!    the blocks of [`rigpack_proto::BlockPlan::write_blocks`] (with `partial_write`, only the changed ones). Its
//!    `SaveBackup` must have the saved digest (`backup-digest`). A frame that announces a session bound (the pack's
//!    [`DriverPack::announced`]) narrows that bound for the rest of the write session; a larger value, or a bound
//!    the static session lacks, ends it before that frame is sent (`announced-bound`). The driver ends the write on any disconnect
//!    (`write-disconnected`), whatever the machine answers; nothing is retried, reopened or sent again. On a read
//!    path a machine that answers a disconnect with frames ends the session with `send-after-disconnect`.
//! 9. The driver reconnects through the [`Opener`] (or the [`PacketOpener`]), a bounded number of attempts spaced
//!    on the injected [`Clock`] (`reconnect-exhausted`). This is the only reopen of a run.
//! 10. A fresh read-path session reads the whole image back, after a partial write too; it is compared with the
//!     whole approved image, leaving out the
//!     volatile ranges of the layout's regions (`readback-mismatch` names the offset, the region, the expected and
//!     the read byte).
//!
//! Every action batch of a machine goes through the gate of the session's own path, built with the pack's
//! session; a refused batch sends nothing (`gate-refused`). On a link behind a bridge, the vendor requests that carry
//! out a line setting are gated with the same gate in that batch (ADR 0015); a refused request ends the session the
//! same way, before anything of its batch reaches the link. A failed run is `machine-failed` with the reason.
//!
//! [`Driver::search_rate`] searches the serial rate of the radio before any session (schema 0.3.2, [`search`]): one
//! line per candidate rate of the pack's `rate_search`, a bounded number of probes on each, every probe frame on the
//! read-path gate of the empty session. It needs no live flag and no backup directory, builds no write-path gate and
//! never calls the write factory. A machine that changes the rate inside a session (an accepted rate-change answer
//! followed by `Configure`) has the new line settings applied before its next frame; nothing is retried.
//!
//! [`Driver::write`] runs the sessions over stream transports, [`Driver::write_packets`] over packet transports. Both
//! share one rule order and one session loop, the public [`run_session`] over a [`SessionLink`] ([`StreamLink`],
//! [`PacketLink`]); a packet receive takes at most the `in_buffer_size` of the pack's declared USB settings, and a
//! pack without them cannot run a packet session (`pack`, before anything is opened).
//!
//! [`Driver::live_get`] and [`Driver::live_set`] run the live items of the pack's protocol over stream transports
//! ([`live`], ADR 0017). A live get is a read-path entry: one line, one read-path session with the pack's
//! [`DriverPack::live_get_machine`], no live flag, no backup directory, no write-path gate, nothing saved. A live set
//! is a dry run by default ([`LiveReport::DryRun`]). A live one needs the live flag and an existing backup directory;
//! every set frame passes a pre-flight write-path gate before any line opens (`gate-refused`), then the full backup is
//! read, checked (identity with firmware) and saved, the old values are read and kept in a live record, the set runs
//! on one write-path session and a fresh read-path get compares every value (`live-readback-mismatch`). An empty
//! request or a key twice is `live-keys`. A live set does not reconnect.
//!
//! [`Driver::read`] and [`Driver::read_packets`] read the whole image of a radio of an expected identity over a
//! read-path session, with no live flag and no write-path gate. The read needs an existing backup directory
//! (`backup-dir-missing`), the pack must tell the identity of what it read (`backup-unknown`), and its model and size
//! must be the expected ones (`model-mismatch`, `size-mismatch`); the firmware is reported, not compared. The image
//! is saved under the backup rules of step 6. Nothing is reconnected, retried or reopened.
//!
//! [`Driver::identify`] and [`Driver::identify_packets`] read which radio answers ([`identify`], ADR 0023): the pack's
//! identify machine on one read-path session named `identify`, behind the read-path gate of the empty session (the
//! gate of the rate search's probe). The id, the packet receive size, the machine and the gate are checked before
//! anything is opened; exactly one line or device is opened. It needs no live flag and no backup directory, builds no
//! write-path gate, never calls the write factory, the image policy or the live factories, and saves nothing. A
//! `Done` that is not an identity is a `pack` error. Nothing is reconnected, retried or reopened.
//!
//! Every `Configure` must set a rate the pack declares (its `transport` rate, its `rate_search` candidates, its
//! `rate_change` rate); another ends the session before anything of its batch is sent or applied (`configure-rate`).
//!
//! # One gate, one approval
//!
//! The gate session of a pack comes only from [`DriverPack::session`]. The kit builds the gate with [`pack_gate`],
//! which is `Gate::<P>::new(path, &P::session(identity))`; the write session narrows its bounds from the same
//! session. A test that needs another session calls `Gate::<P>::new` itself. An image is approved only with
//! `ImagePolicy::<P>::load()?.approve(backup, image)`, and a write machine is built only from that
//! [`ApprovedImage`]. The backup files are named with the pack's [`rigpack_proto::GatePack::ID`]; the driver
//! refuses an id that is not a lower-case dotted key (`pack`) before anything is opened.
//!
//! The generic items ([`Driver`], [`run_session`], [`pack_gate`], [`save_backup`]) hold no branch (llvm-cov counts a
//! generic function by its best instantiation); the logic is in non-generic code over a table of the pack's
//! functions.

mod backup;
pub(crate) mod identify;
pub(crate) mod link;
pub mod live;
mod readback;
mod search;
pub(crate) mod session;
#[cfg(test)]
mod tests;

use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rigpack_proto::{
    ApprovedImage, BlockPlan, DriverPack, Gate, GatePath, Identity, ImagePolicy, Machine, Millis,
    ProtoError, Protocol, Session,
};
use rigpack_spec::Region;

use crate::error::DriverError;
use crate::transport::{Opener, PacketOpener};
pub use backup::SavedBackup;
use link::{LinkOpener, Packets, Streams};
pub use link::{PacketLink, SessionLink, StreamLink};
pub use live::{LivePlan, LiveReport, LiveSet, LiveValues};
pub use search::RateFound;
pub use session::{run_session, SessionEnd, SessionPath};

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
    /// Write every write block of the plan, even when the pack's plan has `partial_write`. Without it such a pack
    /// writes only the changed blocks.
    pub all_blocks: bool,
}

impl Default for DriverOptions {
    fn default() -> DriverOptions {
        DriverOptions {
            live: false,
            backup_dir: None,
            reconnect_attempts: DEFAULT_RECONNECT_ATTEMPTS,
            reconnect_delay_ms: DEFAULT_RECONNECT_DELAY_MS,
            all_blocks: false,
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
    /// A live write would send only the changed blocks (the pack's plan has `partial_write` and
    /// [`DriverOptions::all_blocks`] is not set). The write session's `write_blocks` is then the most it may send.
    pub partial_write: bool,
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
    /// The number of blocks the write session wrote.
    pub blocks_written: usize,
}

/// The result of a live write in partial mode whose image equals the backup: the backup was read, checked, saved
/// and approved, and nothing was written or read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unchanged {
    /// The identity of the image (and of the radio).
    pub identity: Identity,
    /// The saved backup.
    pub backup: PathBuf,
    /// Its JSON sidecar.
    pub sidecar: PathBuf,
    /// The SHA-256 of the backup, hex.
    pub sha256: String,
}

/// The result of a read: the identity read, the image, and its saved backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadImage {
    /// The identity of the image read (its firmware is reported, not compared).
    pub identity: Identity,
    /// The image.
    pub image: Vec<u8>,
    /// The saved image file.
    pub backup: PathBuf,
    /// Its JSON sidecar.
    pub sidecar: PathBuf,
    /// The SHA-256 of the image, hex.
    pub sha256: String,
}

/// What a write did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    /// A dry run.
    DryRun(DryRunPlan),
    /// A live write.
    Written(Written),
    /// A live write in partial mode with nothing to write.
    Unchanged(Unchanged),
}

/// The driver of the pack type `P`.
pub struct Driver<P: DriverPack + 'static> {
    options: DriverOptions,
    pack: PhantomData<fn() -> P>,
}

/// The gate of a path for an identity, with the bounds a write session narrowed.
pub(crate) type GateOf =
    fn(GatePath, &Identity, &[(&'static str, u64)]) -> Result<GateFn, ProtoError>;

/// A machine factory of a pack.
type MachineResult = Result<Box<dyn Machine>, ProtoError>;

/// The functions of a pack type, so the logic is not generic.
pub(crate) struct PackFns {
    /// The pack's id ([`rigpack_proto::GatePack::ID`]): the backup files are named with it.
    pub(crate) id: &'static str,
    pub(crate) identity: fn(&[u8]) -> Option<Identity>,
    pub(crate) read: fn(&Identity) -> MachineResult,
    pub(crate) write: fn(&Identity, ApprovedImage) -> MachineResult,
    pub(crate) regions: fn(&Identity) -> &'static [Region],
    /// The gate of a path for an identity, with the session bounds a write session narrowed.
    pub(crate) gate: GateOf,
    /// The static session bounds of an identity.
    pub(crate) bounds: fn(&Identity) -> Vec<(String, u64)>,
    /// The bound a gated write-path frame announces.
    pub(crate) announced: fn(&[u8]) -> Option<(&'static str, u64)>,
    pub(crate) approve: fn(&[u8], Vec<u8>) -> Result<ApprovedImage, DriverError>,
    pub(crate) protocol: &'static str,
    /// The live-get machine of an identity for keys.
    pub(crate) live_get: fn(&Identity, &[&str]) -> MachineResult,
    /// The live-set machine of an identity for key and value pairs.
    pub(crate) live_set: fn(&Identity, &[(&str, serde_json::Value)]) -> MachineResult,
    /// The probe machine of the rate search.
    pub(crate) probe: fn() -> MachineResult,
    /// The read-path gate of the empty session (no opt-in, no target, no bounds): the gate of every probe.
    pub(crate) probe_gate: fn() -> Result<GateFn, ProtoError>,
    /// The identify machine (ADR 0023); it runs behind [`PackFns::probe_gate`].
    pub(crate) identify: fn() -> MachineResult,
}

/// The read-path gate of the pack type with the empty session.
fn probe_gate_of<P: DriverPack + 'static>() -> Result<GateFn, ProtoError> {
    Gate::<P>::new(GatePath::Read, &Session::default()).map(|g| Box::new(g) as GateFn)
}

/// The static bounds of `session`, each replaced by its narrowed value when `narrowed` names it. A name the static
/// session lacks is never added.
pub(crate) fn narrow_bounds<'a>(
    bounds: &[(&'a str, u64)],
    narrowed: &[(&'static str, u64)],
) -> Vec<(&'a str, u64)> {
    bounds
        .iter()
        .map(|&(name, value)| {
            let v = narrowed.iter().find(|(n, _)| *n == name).map(|&(_, v)| v);
            (name, v.unwrap_or(value).min(value))
        })
        .collect()
}

/// The gate of `path` for the pack type `P` and a run for `identity`: `Gate::<P>::new(path, &P::session(identity))`.
/// This is the one way the kit builds a pack's gate; the gate session comes only from [`DriverPack::session`]. A
/// write session narrows the bounds of the same session ([`DriverPack::announced`]).
pub fn pack_gate<P: DriverPack>(
    path: GatePath,
    identity: &Identity,
) -> Result<Gate<P>, ProtoError> {
    narrowed_gate::<P>(path, identity, &[])
}

/// [`pack_gate`] with the bounds of the session lowered by `narrowed`; a bound is never raised or added.
fn narrowed_gate<P: DriverPack>(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<Gate<P>, ProtoError> {
    let session = P::session(identity);
    let bounds = narrow_bounds(session.bounds, narrowed);
    Gate::<P>::new(
        path,
        &Session {
            bounds: &bounds,
            ..session
        },
    )
}

/// The narrowed gate of `path` for the pack type, as a function of an action batch.
fn gate_of<P: DriverPack + 'static>(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    narrowed_gate::<P>(path, identity, narrowed).map(|g| Box::new(g) as GateFn)
}

/// Save `backup`, the image of a radio of `identity`, in `dir` under the backup rules: `<P::ID>-<sha256>.img` and a
/// JSON sidecar, both flushed; an equal existing file is kept, a different one is never overwritten
/// (`backup-exists-different`); an id that is not a lower-case dotted key is refused (`pack`). This is the only way
/// to a [`SavedBackup`], which a write-path [`run_session`] needs.
pub fn save_backup<P: DriverPack>(
    dir: &Path,
    identity: &Identity,
    backup: &[u8],
) -> Result<SavedBackup, DriverError> {
    backup::save(dir, P::ID, identity, backup)
}

/// The static session bounds of the pack type for `identity`.
fn bounds_of<P: DriverPack>(identity: &Identity) -> Vec<(String, u64)> {
    P::session(identity)
        .bounds
        .iter()
        .map(|&(name, value)| (name.to_string(), value))
        .collect()
}

/// The receive size of a packet session: the `in_buffer_size` of the USB settings of `protocol`.
pub(crate) fn packet_size(protocol: &str) -> Result<usize, DriverError> {
    protocol_of(protocol)
        .and_then(|p| {
            p.usb()
                .map(|u| u.in_buffer_size)
                .ok_or_else(|| ProtoError::Spec {
                    step: "usb".to_string(),
                    message: "a packet session needs the pack's usb settings".to_string(),
                })
        })
        .map_err(DriverError::Pack)
}

/// The image policy of the pack type, applied.
fn approve_of<P: DriverPack>(backup: &[u8], image: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    ImagePolicy::<P>::load()
        .map_err(DriverError::Pack)
        .and_then(|p| p.approve(backup, image).map_err(DriverError::PolicyRefused))
}

impl<P: DriverPack + 'static> Driver<P> {
    /// A driver of the pack type `P` (the backup files are named with its [`rigpack_proto::GatePack::ID`]).
    pub fn new(options: DriverOptions) -> Driver<P> {
        Driver {
            options,
            pack: PhantomData,
        }
    }

    /// The table of the pack type's functions.
    pub(crate) fn fns() -> PackFns {
        PackFns {
            id: P::ID,
            identity: P::identity,
            read: P::read_machine,
            write: P::write_machine,
            regions: P::regions,
            gate: gate_of::<P>,
            bounds: bounds_of::<P>,
            announced: P::announced,
            approve: approve_of::<P>,
            protocol: P::PROTOCOL,
            live_get: P::live_get_machine,
            live_set: P::live_set_machine,
            probe: P::probe_machine,
            probe_gate: probe_gate_of::<P>,
            identify: P::identify_machine,
        }
    }

    /// Search the serial rate of the radio over stream transports: one line per candidate rate of the pack's
    /// `rate_search`, in order, each set to the candidate; on each at most `attempts` probes, `pause_ms` apart on
    /// `clock`. Returns the first rate whose probe answered, or `rate-not-found`. A refused probe frame, a disconnect
    /// or a probe `Configure` ends the search. A pack without `rate_search` or a serial transport gets a `pack` error
    /// before anything is opened.
    pub fn search_rate(
        &self,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<RateFound, DriverError> {
        search::search(&Self::fns(), &mut Streams(opener), clock)
    }

    /// Read which radio answers over stream transports: the pack's identify machine on one read-path session behind
    /// the gate of the empty session (ADR 0023). Opens exactly one line; needs no live flag and no backup directory,
    /// builds no write-path gate and saves nothing. The [`DriverOptions`] do not affect it.
    pub fn identify(
        &self,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<Identity, DriverError> {
        identify::identify(&Self::fns(), &mut Streams(opener), clock)
    }

    /// [`Driver::identify`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's USB
    /// settings, and a pack without them fails with a `pack` error before anything is opened.
    pub fn identify_packets(
        &self,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<Identity, DriverError> {
        identify::identify_packets(&Self::fns(), opener, clock)
    }

    /// Write `image` (or plan it, without the live flag) over stream transports. `opener` opens the line for each
    /// session; `clock` is what the driver waits on.
    pub fn write(
        &self,
        image: Vec<u8>,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        run(
            &Self::fns(),
            &self.options,
            image,
            &mut Streams(opener),
            clock,
        )
    }

    /// Write `image` (or plan it, without the live flag) over packet transports, with the same rules and the same
    /// session loop as [`Driver::write`]. `opener` opens the device for each session and finds it again for the
    /// read-back; a receive takes at most the `in_buffer_size` of the pack's USB settings. A pack without USB
    /// settings fails with a `pack` error before anything is opened.
    pub fn write_packets(
        &self,
        image: Vec<u8>,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        run_packets(&Self::fns(), &self.options, image, opener, clock)
    }

    /// Read the whole image of a radio of `identity` over stream transports, on a read-path session, and save it
    /// under the backup rules. Needs no live flag, but an existing backup directory; builds no write-path gate and
    /// never calls the write factory or the image policy. The model and the size read must be `identity`'s.
    pub fn read(
        &self,
        identity: &Identity,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<ReadImage, DriverError> {
        read_image(
            &Self::fns(),
            &self.options,
            identity,
            &mut Streams(opener),
            clock,
        )
    }

    /// [`Driver::read`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's USB
    /// settings, and a pack without them fails with a `pack` error before anything is opened.
    pub fn read_packets(
        &self,
        identity: &Identity,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<ReadImage, DriverError> {
        read_packets(&Self::fns(), &self.options, identity, opener, clock)
    }

    /// Read the live items `keys` of a radio of `identity` over stream transports, on one read-path session with the
    /// pack's live-get machine (ADR 0017). Needs no live flag and no backup directory, builds no write-path gate and
    /// saves nothing. Returns the values in the order of `keys`. An empty request or a key twice is `live-keys`.
    pub fn live_get(
        &self,
        identity: &Identity,
        keys: &[&str],
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<LiveValues, DriverError> {
        live::get(&Self::fns(), identity, keys, &mut Streams(opener), clock)
    }

    /// Set the live items of `pairs` on a radio of `identity` (or plan it, without the live flag) over stream
    /// transports, in the rule order of [`live`] (ADR 0017): a pre-flight gate of every set frame, a full backup,
    /// the identity check, the live record of the old values, the gated set and a read-back by a fresh get.
    pub fn live_set(
        &self,
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<LiveReport, DriverError> {
        live::set(
            &Self::fns(),
            &self.options,
            identity,
            pairs,
            &mut Streams(opener),
            clock,
        )
    }
}

/// The packet read: the receive size from the pack's USB settings, then [`read_image`].
pub(crate) fn read_packets(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<ReadImage, DriverError> {
    let max_len = packet_size(pack.protocol)?;
    let mut packets = Packets { opener, max_len };
    read_image(pack, options, identity, &mut packets, clock)
}

/// The read entry: the id, the backup directory, one read-path session, the identity read, the save.
pub(crate) fn read_image(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<ReadImage, DriverError> {
    backup::check_id(pack.id)?;
    let dir = backup_dir(options)?;
    let mut link = opener.open_link().map_err(DriverError::Io)?;
    let image = session::read(pack, identity, &mut *link, clock, "read")?;
    let radio = (pack.identity)(&image).ok_or(DriverError::BackupUnknown)?;
    check_model(identity, &radio)?;
    check_size(identity, &radio, image.len())?;
    let (backup, sidecar, sha256) = backup::save(dir, pack.id, &radio, &image)?.into_parts();
    Ok(ReadImage {
        identity: radio,
        image,
        backup,
        sidecar,
        sha256,
    })
}

/// The backup directory of the options, when it exists (`backup-dir-missing`).
fn backup_dir(options: &DriverOptions) -> Result<&Path, DriverError> {
    options
        .backup_dir
        .as_deref()
        .filter(|d| d.is_dir())
        .ok_or_else(|| DriverError::BackupDirMissing {
            path: options.backup_dir.clone(),
        })
}

/// The packet entry point: the receive size from the pack's USB settings, then the rule order of [`run`].
pub(crate) fn run_packets(
    pack: &PackFns,
    options: &DriverOptions,
    image: Vec<u8>,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    let max_len = packet_size(pack.protocol)?;
    let mut packets = Packets { opener, max_len };
    run(pack, options, image, &mut packets, clock)
}

/// Steps 1 to 3, then the live write.
pub(crate) fn run(
    pack: &PackFns,
    options: &DriverOptions,
    image: Vec<u8>,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    backup::check_id(pack.id)?;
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
    let block_plan = block_plan_of(pack.protocol)?;
    match (options.live, dir) {
        (false, _) => Ok(Report::DryRun(plan(
            &block_plan,
            identity,
            image.len(),
            missing,
            options.all_blocks,
        ))),
        (true, None) => Err(DriverError::BackupDirMissing {
            path: options.backup_dir.clone(),
        }),
        (true, Some(dir)) => {
            let live = Live {
                pack,
                options,
                dir,
                block_plan: &block_plan,
            };
            live.write(identity, image, opener, clock)
        }
    }
}

/// The pack's `protocol.json`, parsed.
pub(crate) fn protocol_of(text: &str) -> Result<Protocol, ProtoError> {
    serde_json::from_str(text)
        .map_err(|e| ProtoError::Spec {
            step: "protocol.json".to_string(),
            message: e.to_string(),
        })
        .and_then(|v| Protocol::from_value(&v))
}

/// The block plan of the pack's `protocol.json`.
pub(crate) fn block_plan_of(protocol: &str) -> Result<BlockPlan, DriverError> {
    protocol_of(protocol)
        .and_then(|p| p.block_plan().cloned())
        .map_err(DriverError::Pack)
}

/// The dry-run plan: the block counts come from the pack's plan. The backup is unknown, so the write session counts
/// every write block, the most a partial write may send.
pub(crate) fn plan(
    block_plan: &BlockPlan,
    identity: Identity,
    image_size: usize,
    missing: Vec<&'static str>,
    all_blocks: bool,
) -> DryRunPlan {
    let (read, write) = (block_plan.read.len(), block_plan.write.len());
    let session = |name, path, write_blocks| PlannedSession {
        name,
        path,
        read_blocks: read,
        write_blocks,
    };
    DryRunPlan {
        identity,
        image_size,
        sessions: vec![
            session("backup", GatePath::Read, 0),
            session("write", GatePath::Write, write),
            session("read-back", GatePath::Read, 0),
        ],
        missing,
        partial_write: block_plan.partial_write & !all_blocks,
    }
}

/// Step 5: the backup's identity against the image's.
pub(crate) fn check_identity(
    image: &Identity,
    backup: Option<Identity>,
    backup_len: usize,
) -> Result<(), DriverError> {
    let radio = backup.ok_or(DriverError::BackupUnknown)?;
    check_model(image, &radio)?;
    if radio.firmware != image.firmware {
        return Err(DriverError::FirmwareMismatch {
            radio: radio.firmware,
            image: image.firmware.clone(),
        });
    }
    check_size(image, &radio, backup_len)
}

/// The radio's model against the expected one.
fn check_model(expected: &Identity, radio: &Identity) -> Result<(), DriverError> {
    if radio.model == expected.model {
        Ok(())
    } else {
        Err(DriverError::ModelMismatch {
            radio: radio.model.clone(),
            image: expected.model.clone(),
        })
    }
}

/// The length read and the radio's size against the expected size.
fn check_size(expected: &Identity, radio: &Identity, len: usize) -> Result<(), DriverError> {
    match [len, radio.size].into_iter().find(|&s| s != expected.size) {
        Some(radio) => Err(DriverError::SizeMismatch {
            radio,
            image: expected.size,
        }),
        None => Ok(()),
    }
}

/// A live write whose preconditions hold.
struct Live<'a> {
    pack: &'a PackFns,
    options: &'a DriverOptions,
    dir: &'a Path,
    /// The pack's block plan: it picks the blocks the write sends.
    block_plan: &'a BlockPlan,
}

impl Live<'_> {
    /// Steps 4 to 10.
    fn write(
        &self,
        identity: Identity,
        image: Vec<u8>,
        opener: &mut dyn LinkOpener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        let pack = self.pack;
        let mut link = opener.open_link().map_err(DriverError::Io)?;
        let backup = session::read(pack, &identity, &mut *link, clock, "backup")?;
        check_identity(&identity, (pack.identity)(&backup), backup.len())?;
        let saved = backup::save(self.dir, pack.id, &identity, &backup)?;
        let approved = (pack.approve)(&backup, image)?;
        let approved = match self.options.all_blocks {
            true => approved.all_blocks(),
            false => approved,
        };
        let blocks = self.block_plan.write_blocks(&approved).len();
        // partial mode with nothing to write: stop after the approval, before any further line or the write factory
        let partial = self.block_plan.partial_write & !approved.is_all_blocks();
        if partial & (blocks == 0) & (approved.image() == approved.backup()) {
            let (backup, sidecar, sha256) = saved.into_parts();
            return Ok(Report::Unchanged(Unchanged {
                identity,
                backup,
                sidecar,
                sha256,
            }));
        }
        let expected = approved.image().to_vec();
        let mut link = opener.open_link().map_err(DriverError::Io)?;
        session::write(pack, &identity, approved, &mut *link, clock, &saved)?;
        let (mut link, attempts) = session::reconnect(
            opener,
            clock,
            self.options.reconnect_attempts,
            self.options.reconnect_delay_ms,
        )?;
        let read = session::read(pack, &identity, &mut *link, clock, "read-back")?;
        readback::compare(&expected, &read, (pack.regions)(&identity))?;
        let (backup, sidecar, sha256) = saved.into_parts();
        Ok(Report::Written(Written {
            identity,
            backup,
            sidecar,
            sha256,
            reconnect_attempts: attempts,
            blocks_written: blocks,
        }))
    }
}
