//! The radio-neutral driver (SPEC G3, R10, ADR 0014): it writes an image to a radio of a compiled-in
//! [`DriverPack`], in this order.
//!
//! 1. Image-only checks, before any frame or transport use: the pack can tell the identity of the image
//!    (`image-unknown`), and the image has the size of its model's plan (`image-size-plan`).
//! 2. Dry run is the default: without the live flag the driver opens nothing and sends nothing, and returns a
//!    [`DryRunPlan`] (identity, image size, the planned sessions with their block counts, the missing live
//!    preconditions).
//! 3. A live write needs the live flag and a backup directory that exists and accepts a file, proven before any open
//!    or frame (`backup-dir-missing`).
//! 4. A full backup is read over a read-path session, with the read machine of the image's identity (for a model
//!    with a secret view, the privileged read: see below).
//! 5. The backup's identity is compared with the image's: `backup-unknown`, then a backup firmware below the pack's
//!    declared minimum (`firmware-below-minimum`), then the model comparison, `firmware-mismatch`, `size-mismatch`
//!    (each names both values). Equal models pass. A pair of models that the pack's compiled-in variant set declares
//!    ([`DriverPack::variants`], P34) passes only with this write's confirmation ([`Driver::confirm_variant`]);
//!    without it the run ends with `variant-confirmation-required`, which names both models and the variant fields
//!    (after the firmware and size checks, so those keep their codes). A pair of models that the pack's compiled-in
//!    compatibility set declares in this direction ([`DriverPack::compat`], schema 0.3.25, P45) passes with its
//!    outcome: write as is, or convert. Any other difference is `model-mismatch`, naming both models. When the pack
//!    declares model-string positions, a text there that differs from its image's identity model ends the run first
//!    (`model-string-mismatch`). After the firmware and size checks the model access of P43 decides on the radio's
//!    model and then the image's. Then, for a write-as-is pair, the image to write is the user's image with the
//!    radio's own bytes at the declared model-string positions; for a convert pair it is the result of
//!    [`DriverPack::convert_image`], which runs exactly the declared rule over the backup as template and must identify
//!    as the radio's identity and carry its model string (`model-conversion-failed` otherwise). That image is what the
//!    image policy approves, what the write session sends under the radio's identity and what the read-back compares
//!    against. Then the radio-owned parts the pack declares ([`DriverPack::radio_owned`], schema 0.3.26, P44, ADR 0033
//!    approval (d)) are laid into that image from the backup ([`rigpack_proto::write_policy::preserve::build`]): the
//!    first set whose markers hold (or the default set), plus the parts of the `clone` write kind when the run has
//!    [`DriverOptions::clone`]. Only whole ranges and masked bits of the backup are taken; the merged image is what the
//!    policy approves, the write session sends and the read-back compares against. A part or marker that does not fit
//!    is `preserve-refused`. Last, the secret guard (P48, ADR 0033 WP18): for an image whose identity has a secret
//!    view, the image to be written (after the model decision and the radio-owned parts) is compared with the
//!    privileged backup in every range of the view (`driver/readback.rs`); a difference ends the run with
//!    `secret-differs`, which names the view, the first differing range and its region, never a byte value. The
//!    explicit per-run flag [`DriverOptions::allow_secret_change`] lets the write go ahead, and [`Written::secret_guard`]
//!    records the differing views. A restore's write step does not run the guard. Every refusal of this step comes
//!    before the backup is saved and before any write-path frame. The live set keeps strict model equality and runs no
//!    secret guard.
//! 6. The backup is saved with its SHA-256 in the file name and a JSON sidecar, both flushed; an existing file of
//!    that name is kept when it is equal and never overwritten (`backup-exists-different`).
//!    When the pack declares a drift check for the model ([`DriverPack::readback`], P32), a read-path session named
//!    `drift-check` runs after the save and before the write session (after the unchanged stop of step 7): the pack's
//!    [`DriverPack::drift_machine`] reads the declared ranges, sends the declared command and reads them again, behind
//!    the read-path gate with the check's read-only opt-in enabled. Two reads that differ end the run with
//!    `drift-detected`, which names the first differing offset and both bytes: no write session is opened and no
//!    write-path frame is sent.
//! 7. The pack's image policy approves the image against the backup (`policy-refused`). With
//!    [`DriverOptions::all_blocks`] the approved image is marked to be written whole. When the pack's plan has
//!    `partial_write` (schema 0.3.4, capability P8), the image is not marked, no write block changed and the image
//!    equals the backup, the run stops here with [`Report::Unchanged`]: no further line is opened, no write-path gate
//!    is built, the write factory is not called and nothing is read back.
//! 8. The write session runs the write machine of the [`rigpack_proto::ApprovedImage`] on the write path; it sends
//!    the blocks of [`rigpack_proto::BlockPlan::write_blocks`] (with `partial_write`, only the changed ones). Its
//!    `SaveBackup` must have the saved digest (`backup-digest`). A frame that announces a session bound (the pack's
//!    [`DriverPack::announced`]) narrows that bound for the rest of the write session; a larger value, or a bound
//!    the static session lacks, ends it before that frame is sent (`announced-bound`). A bound that the machine
//!    reports for an answer it accepted ([`Machine::take_answer_bound`]) narrows only a read-path session, never the
//!    write session (R10.22, ADR 0055). The driver ends the write on any disconnect
//!    (`write-disconnected`), whatever the machine answers; nothing is retried, reopened or sent again. On a read
//!    path a machine that answers a disconnect with frames ends the session with `send-after-disconnect`.
//!    For an identity whose pack declares a request-driven write ([`DriverPack::request_write`], schema 0.3.15, P26),
//!    the radio asks for slices and the machine serves them from the approved image. Before the gate the driver
//!    finds each request in what the session received, decodes it and the data frame by the compiled-in declaration
//!    and compares the frame with the approved image; a plain frame must be a control frame that the read path
//!    admits ([`served`]). A difference, a request outside the image or any other frame ends the write with
//!    `served-bytes-differ` (offset and region) before that frame is sent; a checked frame still goes through the
//!    write-path gate.
//! 9. The driver reconnects through the [`Opener`] (or the [`PacketOpener`]), a bounded number of attempts spaced
//!    on the injected [`Clock`] (`reconnect-exhausted`, naming the error of the last failed open). This is the only
//!    reconnect of a run (the verification read of step 10 opens the link once more, without retries).
//! 10. A fresh read-path session reads the whole image back, after a partial write too; it is compared with the
//!     whole approved image, leaving out the
//!     volatile ranges of the layout's regions. A differing byte is then tolerated only inside a commit-rewritten
//!     range, or inside a per-bit mask when every differing bit is set in its mask byte, both declared by the
//!     compiled-in pack for the model ([`DriverPack::readback`], P32); each tolerated byte is counted per declared
//!     entry and [`Written::readback_tolerance`] lists every entry with its count, zero included. Any other
//!     difference ends the run (`readback-mismatch` names the offset, the region, the expected and the read byte).
//!     A secret range is compared, never tolerated.
//!     When the pack declares a verification read for the model (schema 0.3.29, ADR 0039), one more read-path
//!     session named `verification` runs on a freshly opened link right after the read-back, before the compare:
//!     the pack's [`DriverPack::verification_machine`] sends only read-path frames behind the read-path gate with
//!     the read's read-only opt-in enabled, and must return exactly the bytes of the declared ranges. Those bytes
//!     replace the declared ranges (of the records that a verify-pass marker sends to the verification pass) and
//!     are compared exactly: no volatile range, rewritten range or mask tolerates a byte there. A failed, short or
//!     interrupted verification read ends the run as a failed read-back, never as a success; nothing switches it
//!     off. A model without a verification read opens no further session.
//!
//! # Secret views and drift checks (P32)
//!
//! For a model with a secret view, the read, every backup read (of a write and of a live set) and the read-back run
//! the pack's [`DriverPack::privileged_read_machine`] instead of the plan read machine, behind the read-path gate of
//! the pack's session with the view's read-only opt-in also enabled ([`PackFns::opt_in_gate`]): the stored backup and
//! the compared image hold the secret ranges in full. The opt-in gate is always a read-path gate; nothing enables the
//! opt-in on the write path. A read in another [`ReadMode`] keeps the machine of its mode. The declarations come only
//! from the compiled-in pack: no option, file or caller adds, widens or switches off one.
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
//! share one rule order and the one session core ([`step`]), with [`run_session`] as its native pump over a
//! [`SessionLink`] ([`StreamLink`], [`PacketLink`]); a packet receive takes at most the `in_buffer_size` of the pack's
//! declared USB settings, and a pack without them cannot run a packet session (`pack`, before anything is opened).
//!
//! [`Driver::live_get`] and [`Driver::live_set`] run the live items of the pack's protocol over stream transports,
//! [`Driver::live_get_packets`] and [`Driver::live_set_packets`] the same flows over packet transports ([`live`], ADR
//! 0017); a packet receive takes at most the `in_buffer_size` of the pack's USB settings, and a pack without them is
//! `pack` before anything is opened (for a live set together with the machine factories, so in a dry run too). A live
//! get is a read-path entry: one line, one read-path session with the pack's
//! [`DriverPack::live_get_machine`], no live flag, no backup directory, no write-path gate, nothing saved. A live set
//! is a dry run by default ([`LiveReport::DryRun`]). A live one needs the live flag and an existing backup directory;
//! every set frame passes a pre-flight write-path gate before any line opens (`gate-refused`), then the full backup is
//! read, checked (identity with firmware) and saved, the old values are read and kept in a live record, the set runs
//! on one write-path session and a fresh read-path get compares every value (`live-readback-mismatch`). An empty
//! request or a key twice is `live-keys`. A live set does not reconnect.
//!
//! For a model whose pack declares live-set options ([`DriverPack::live_set_options`], schema 0.3.16, P30) the live
//! set keeps that order and adds the rules of [`live`]: a link item without its opt-in is refused before anything is
//! opened (`live-link-not-opted-in`, also in a dry run); a refused item is reported and the next one sent; only items
//! that differ from the old values are set; the temporary items this session changed are put back to their old values
//! on a gated write-path session (`live-restore`) on success, error or interrupt; what was set or put back is read
//! back; an opted-in link item goes last on its own write-path session (`live-link`), with no read-back.
//! [`Driver::live_set_interruptible`] takes the caller's [`Interrupt`] handle, which the native pump turns into a core
//! event; [`Driver::live_set`] is never interrupted. A model without options keeps the order above unchanged.
//!
//! [`Driver::restore`] runs a restore of a backup file over stream transports, [`Driver::restore_packets`] over packet
//! transports ([`restore`], schema 0.3.17, P31, F25):
//! a file whose state marker is not radio-read is refused (`backup-not-radio-read`), and a model without a restore
//! declaration or an item outside its declared order is `restore-not-declared`, both before anything is opened and
//! also in a dry run. Then three steps, each on the gated sessions it uses today: the write (steps 1 to 10 above,
//! unchanged), the restart wait (the run's own bounded reopen: one read-path identify session per probe behind the
//! gate of the empty session, `restore-restart-timeout` when the declared limit runs out) and the live set of the
//! caller's items in the declared order. A failed step ends the run with its own error and names the step. Rule 9
//! stays the only reopen of the write step. Over packets a receive takes at most the `in_buffer_size` of the pack's
//! USB settings (a pack without them is `pack` before anything is opened), and a restart probe whose device open fails
//! is unanswered and waited out; over streams a failed open ends the restart step.
//!
//! [`Driver::read`] and [`Driver::read_packets`] read the whole image of a radio of an expected identity over a
//! read-path session, with no live flag and no write-path gate. The read needs an existing backup directory
//! (`backup-dir-missing`), the pack must tell the identity of what it read (`backup-unknown`), and its model and size
//! must be the expected ones (`model-mismatch`, `size-mismatch`); the firmware is reported, not compared. The image
//! is saved under the backup rules of step 6. [`Driver::read_with`] and [`Driver::read_packets_with`] take a
//! [`ReadMode`] (ADR 0032): the plan read (the default, which [`Driver::read`] runs), a radio-started read (the pack's
//! radio-started machine, which waits for the radio's first frame on the injected clock and acknowledges each data
//! frame on the read-path gate) or a grown read (the pack's growing machine; the size rule uses the grown total, which
//! must lie inside the `read_growth` limits and equal the size of the pack's grown identity) or a prepared read (the
//! pack's prepared machine, schema 0.3.20, P41: the size comes from the answer to the prepare step after the declared
//! wait, before any block read; a missing or late answer is `machine-failed` naming the prepare step, and the size
//! and identity rules apply to the image read) or a prepared-announced read (R8.11: the same prepared machine on the
//! read-path gate; the driver takes the expected size from the machine's [`rigpack_proto::Machine::announced_size`]
//! and compares the image length with it itself (`size-mismatch`, whatever size the pack's identity reports); an
//! image length outside the `min_size` and `max_size` of the pack's `prepared_read` is a `size-mismatch` against the
//! nearest limit; a run that ends with an image but no announced size fails closed (`pack`); in every failure nothing
//! is saved; the size of the caller's identity is not used and the model still is). A pack without the
//! machine of the mode, or a grown read of a pack without `read_growth`, or a prepared-announced read of a pack without
//! `prepared_read`, is a `pack` error. No write, restore, live get or live set takes a [`ReadMode`]. A write and its backup
//! read and read-back always use the plan read (the privileged read for a model with a secret view). Nothing is
//! reconnected or reopened. The only retry of the kit is here: a read whose sequence declares `retry.block_read`
//! (schema 0.3.9) repeats a failed block read, the same gated
//! frame, at most its limit times, after a drain and a pause of the session core. A write (its backup read included),
//! a live get or set and a probe never send a frame twice.
//!
//! [`Driver::read_diagnostic`] and [`Driver::read_record`] (and their packet forms) read a numbered diagnostic region
//! (P40) or one record by id and sub-selector (P46) on one read-path session ([`side_read`], schema 0.3.20). A pack
//! without the read, or a region, id or sub-selector it does not declare, is `read-not-declared` before anything is
//! opened. A diagnostic read needs an existing backup folder and saves the region bytes there as a diagnostic blob
//! under the backup-file rules, never as an image backup; a record read needs no folder and saves nothing.
//!
//! [`Driver::files`] and [`Driver::files_packets`] run the read-only file session of a radio ([`files`], schema
//! 0.3.23, P42): a [`FileRequest`] lists the files or exports one into a folder the caller names, on one read-path
//! session named `files`. A delete or a write is refused with `file-change-refused` before anything is checked or
//! opened. A pack without a `file_session` is `read-not-declared`, and a missing export folder `export-dir-missing`,
//! before anything is opened. An exported file is stored under its name with the store rules of a backup file.
//!
//! [`Driver::identify`] and [`Driver::identify_packets`] read which radio answers ([`identify`], ADR 0023): the pack's
//! identify machine on one read-path session named `identify`, behind the read-path gate of the empty session (the
//! gate of the rate search's probe). The id, the packet receive size, the machine and the gate are checked before
//! anything is opened; exactly one line or device is opened. It needs no live flag and no backup directory, builds no
//! write-path gate, never calls the write factory, the image policy or the live factories, and saves nothing. A
//! `Done` that is not an identity is a `pack` error. Nothing is reconnected, retried or reopened.
//!
//! [`Driver::identify_gatt`], [`Driver::read_gatt`] and [`Driver::write_gatt`] run the identify, the read and the
//! write over Bluetooth GATT links ([`gatt`], ADR 0037): the caller's [`crate::ble::GattOpener`] hands out backends,
//! each wrapped in a [`crate::ble::GattTransport`] for the pack's own declared `ble` settings only. A pack without
//! them is a `pack` error before anything is opened; a receive takes at most [`crate::ble::GATT_MAX_RECEIVE`] bytes.
//! The runs keep the one session core, the gate and the rule order of the packet entries.
//!
//! Every `Configure` must set a rate the pack declares (its `transport` rate, its `rate_search` candidates, its
//! `rate_change` rate); another ends the session before anything of its batch is sent or applied (`configure-rate`).
//!
//! # The per-run secret, the unlock and the re-lock (schema 0.3.33, P60, ADR 0040 WP-A2)
//!
//! [`Driver::with_secret`] hands the driver the secret of the next read or write run: one explicit per-run input, not
//! an option. [`DriverOptions`] and the gate session are unchanged. The read and write entries (stream, packet, GATT,
//! interruptible, every read mode) take it at their start and drop it when the run ends; no other entry uses it (an
//! identify, a restore, a live get or set, a side read or a file session never unlocks). Before anything opens, also in
//! a dry run, the secret is checked against the unlock entry that applies to the run's known identity (the given
//! identity of a read, the image's of a write) on a path of the run ([`unlock`]): a required slot with no secret is
//! `secret-missing`, a secret of the wrong encoding or length `secret-invalid`; both name the slot and the declared
//! range and never the value or its length. A secret for an identity that no unlock entry covers is dropped at once.
//!
//! Every session of the run on a path that the entry lists (a read; a write's backup, drift check, write, read-back
//! and verification read) runs behind the gate of its path built with the per-run marker
//! ([`rigpack_proto::Gate::new_with_secret`]) and starts with one unlock exchange before the first frame of the pack's
//! machine; with a declared re-lock it sends one re-lock frame after its data work and before any leave frame
//! ([`exchange`]). A refused, missing or late unlock answer, or a disconnect during it, ends the run with
//! `unlock-refused` (nothing else of that session is sent; a write's refused backup read saves nothing and opens no
//! further session). After a failed re-lock the session still leaves; no later session that leads to a write opens (a
//! failed re-lock in a read, a write's backup read or drift check ends the run with `relock-failed` before the next
//! session, and nothing is written). Once the write session has opened, its write is kept, read back and verified, and
//! a run that would succeed then ends with `relock-failed`. It names the first session and step whose re-lock failed and
//! lists every such session in order. Its text says that the write was done and verified and is kept (the write session
//! opened) or that nothing further was written, and in both cases that the radio may be left unlocked. The pack builds the unlock frame without the secret ([`DriverPack::unlock_frame`]); the kit fills the
//! declared field. The secret never reaches a report, an error, a backup, a stored plan or a gate.
//!
//! # The minimum firmware
//!
//! When the pack declares a minimum firmware ([`DriverPack::minimum_firmware`], schema 0.3.11), a known firmware below
//! it is refused with `firmware-below-minimum` at its earliest point, always before any write-path frame: an identify
//! whose answer names one; a read or live get whose given identity names one, before any line is opened; a write or
//! live set whose image or given identity names one, before any line is opened (a write image whose firmware is not
//! known is refused the same way); a write or live set whose backup names one, after the backup read.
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
//! # The session core and its pump
//!
//! Every rule above is decided in the sans-IO session core ([`step`], ADR 0028): the step machines of the operations
//! (`driver/flow.rs`), the session step machine (`driver/exchange.rs`) and the pure rules (`driver/rules.rs`). The
//! core takes events and emits steps; it uses no file, no thread, no wall clock and no transport, and builds for
//! wasm32 without the default features. [`Driver`], [`run_session`] and [`save_backup`] are its native pump
//! (`driver/session.rs`): they carry out each step on an opener, a link, the injected [`Clock`] and the backup
//! folder, and hold no rule.
//!
//! The generic items ([`Driver`], [`run_session`], [`pack_gate`], [`save_backup`], the constructors of [`step`]) hold
//! no branch (llvm-cov counts a
//! generic function by its best instantiation); the logic is in non-generic code over a table of the pack's
//! functions.

#[cfg(test)]
mod access_tests;
mod backup;
#[cfg(test)]
mod compat_tests;
#[cfg(test)]
pub(crate) mod declared_tests;
mod digest;
#[cfg(test)]
mod digest_tests;
mod exchange;
mod files;
#[cfg(test)]
mod files_tests;
mod flow;
mod gatt;
#[cfg(test)]
mod gatt_tests;
pub(crate) mod identify;
#[cfg(test)]
mod leave_tests;
pub(crate) mod link;
pub mod live;
mod live_declared;
#[cfg(test)]
mod live_packets_tests;
#[cfg(test)]
mod live_set_tests;
#[cfg(test)]
mod operator_tests;
#[cfg(test)]
mod payload_tests;
#[cfg(test)]
mod preserve_tests;
#[cfg(test)]
mod purge_tests;
#[cfg(test)]
mod read_mode_tests;
mod readback;
#[cfg(test)]
mod readback_tests;
mod restore;
#[cfg(test)]
mod restore_packets_tests;
#[cfg(test)]
mod restore_tests;
mod rules;
mod search;
#[cfg(test)]
mod secret_tests;
mod served;
#[cfg(test)]
mod served_tests;
pub(crate) mod session;
mod side_read;
#[cfg(test)]
mod side_read_tests;
pub mod step;
#[cfg(test)]
mod step_tests;
#[cfg(test)]
mod subscription_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod timing_tests;
mod unlock;
#[cfg(test)]
mod unlock_tests;
#[cfg(test)]
mod verification_tests;

use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rigpack_proto::{
    ApprovedImage, DriverPack, Gate, GatePath, Identity, ImagePolicy, Machine, Millis,
    PlannedVariant, ProtoError, ReadMode, Readback, Session, Tolerance, VariantSet,
};
use rigpack_spec::Region;

use crate::error::DriverError;
use crate::transport::{Opener, PacketOpener};
pub use backup::probe_dir as probe_backup_dir;
pub use digest::plan_digest;
pub use files::{refuse_file_change, FileRequest, FileResult};
use link::{LinkOpener, Streams};
pub use link::{PacketLink, SessionLink, StreamLink};
pub use live::{LiveOutcome, LivePlan, LiveReport, LiveSet, LiveValues};
pub use rules::SavedBackup;
pub use search::RateFound;
use session::{pump, pump_files, pump_interruptible, PacketLines, StreamLines};
pub use session::{run_session, SessionEnd, SessionPath};
use step::Core;

pub(crate) use exchange::GateFn;
#[cfg(test)]
pub(crate) use rules::{
    block_plan_of, check_identity, check_identity_variants, narrow_bounds, overlay, packet_size,
    plan,
};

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

/// The caller's interrupt handle of a live set ([`Driver::live_set_interruptible`], schema 0.3.16, P30). The native
/// pump asks it at each progress step and turns a raised handle into the core's [`step::Event::Interrupted`]. What the
/// interrupt does is the core's rule: no further set or link frame, the restore and its read-back, then
/// `live-interrupted`. An interrupt during the restore takes effect after it.
///
/// The interruptible identify, read, write and restore entries ([`Driver::identify_interruptible`],
/// [`Driver::read_interruptible`], [`Driver::write_interruptible`], their packet forms and
/// [`Driver::restore_interruptible`], ADR 0033 WP14) take it too: there a raised handle ends the run with
/// `interrupted`, after the leave frame of a session that entered the radio's mode. No interruptible write skips the
/// read-back of a write that was sent.
pub trait Interrupt {
    /// Whether the caller has interrupted.
    fn interrupted(&mut self) -> bool;
}

impl Interrupt for std::sync::Arc<std::sync::atomic::AtomicBool> {
    fn interrupted(&mut self) -> bool {
        self.load(std::sync::atomic::Ordering::SeqCst)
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
    /// The sources of the generated values of a live write (schema 0.3.14, P33), taken once by the caller
    /// ([`crate::sources`]). A live write of a model that declares generated values needs them
    /// (`generated-source-missing` otherwise); a model without declarations ignores them. A dry run never uses them.
    pub sources: Option<rigpack_proto::Snapshot>,
    /// The explicit flag of this run that lets a model which the pack lists but has not verified be written (schema
    /// 0.3.24, P43, ADR 0033 approval (c)). Off by default and never remembered across runs. It covers the image write,
    /// the packet write, the restore's write step and the live set; a read needs no flag. It never lets a model the
    /// pack does not list (`model-unknown`) or a forbidden allowance (`model-write-not-allowed`) pass, and it never
    /// reaches a gate, the image policy, an allowlist or a write set.
    pub allow_unverified: bool,
    /// The explicit flag of this run that names the write kind `clone` (schema 0.3.26, P44, ADR 0033 approval (d)): the
    /// pack's clone entry adds its radio-owned parts to the chosen set. Off by default and never remembered across runs.
    /// A pack that declares no clone entry refuses it before any line opens, also in a dry run (`clone-not-declared`).
    /// A restore never uses it. It never reaches a gate, an allowlist, a write set or the image policy.
    pub clone: bool,
    /// The explicit flag of this run that lets a write go ahead whose image differs from the radio's privileged backup
    /// inside a secret view the pack declares (P48, ADR 0033 WP18). Off by default and never remembered across runs.
    /// It reaches only the secret guard of step 5 and the reports: never a gate, an allowlist, a write set, the image
    /// policy, the model access or any other check. A restore never uses it.
    pub allow_secret_change: bool,
    /// The operator values of this write (schema 0.3.27, P52, ADR 0033 WP20): slot key to decimal text, empty by
    /// default. The driver checks them against the slots the pack declares for the image's identity before any line
    /// opens (also in a dry run) and again for the identity the write session runs under, before the backup is saved;
    /// the pack's write machine fills the checked values into the declared fields of frames its write-set rules
    /// already admit. They are never remembered across runs and never reach a gate, an allowlist, a write set, an
    /// opt-in, the image policy or the approved image. A restore never takes them.
    pub operator_values: BTreeMap<String, String>,
    /// The `plan_digest` of the dry run the caller confirmed (ADR 0044 S2), none by default. A live write builds its
    /// own plan with the dry run's function and compares its [`plan_digest`] with this value; when they differ the run
    /// ends with `plan-differs` before the generated-value overlay, before any line opens, before the backup read and
    /// before any file is stored or frame sent. A dry run ignores it, and a restore never takes it. It reaches only that
    /// comparison: never a gate, an allowlist, a write set, an opt-in, the image policy, the model access or any other
    /// check, and it is never remembered across runs.
    pub expected_plan: Option<String>,
}

impl Default for DriverOptions {
    fn default() -> DriverOptions {
        DriverOptions {
            live: false,
            backup_dir: None,
            reconnect_attempts: DEFAULT_RECONNECT_ATTEMPTS,
            reconnect_delay_ms: DEFAULT_RECONNECT_DELAY_MS,
            all_blocks: false,
            sources: None,
            allow_unverified: false,
            clone: false,
            allow_secret_change: false,
            operator_values: BTreeMap::new(),
            expected_plan: None,
        }
    }
}

/// A secret view the pack declares for the image's model, as a dry run lists it (P48): its key and its ranges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSecretView {
    /// The key of the secret view.
    pub key: String,
    /// Its secret ranges.
    pub ranges: Vec<rigpack_proto::Span>,
}

/// A secret view whose bytes in the image to be written differ from the radio's privileged backup (P48): the view,
/// its first differing range and the layout region at that offset. Never a byte value.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretDiff {
    /// The key of the secret view.
    pub key: String,
    /// The offset of the first differing range.
    pub offset: usize,
    /// The size of that range.
    pub size: usize,
    /// The name of the layout region at that offset (`image` when no region holds it).
    pub region: String,
}

/// What the secret guard of a written report did (P48).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SecretGuardRecord {
    /// The guard compared: the image's identity has a secret view and the run is not a restore.
    pub checked: bool,
    /// The run's [`DriverOptions::allow_secret_change`].
    pub allow_secret_change: bool,
    /// The secret views that differed (only with the flag set; without it the run ended), in declaration order.
    pub differing: Vec<SecretDiff>,
}

/// A session the driver would run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedSession {
    /// `backup`, `drift-check`, `write` or `read-back`.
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
    /// The models the pack declares as variants of the image's model, each with its variant fields (P34). The dry run
    /// opens nothing, so these are the differences a confirmation of this write would cover.
    pub variants: Vec<PlannedVariant>,
    /// This write carries the operator's confirmation of a declared variant difference.
    pub variant_confirmed: bool,
    /// The verification status of the image's model, from the pack's version dictionary (P43).
    pub model_status: rigpack_spec::ModelStatus,
    /// This write carries the explicit flag [`DriverOptions::allow_unverified`] (P43).
    pub allow_unverified: bool,
    /// The pairs the pack declares for the image's model as image model, each with its radio model and outcome (P45).
    pub compatibility: Vec<rigpack_proto::PlannedCompat>,
    /// The radio-owned parts a live write would lay in (P44): the write kind, the declared sets in order with their
    /// markers, and the kind's parts. Nothing is read in a dry run, so no set is chosen.
    pub preserve: rigpack_proto::PlannedPreserve,
    /// The secret views the pack declares for the image's model (P48), each with its ranges; empty for a model
    /// without one and for a restore's write step. Nothing is compared in a dry run.
    pub secret_views: Vec<PlannedSecretView>,
    /// This write carries the explicit flag [`DriverOptions::allow_secret_change`] (P48).
    pub allow_secret_change: bool,
    /// Every operator value slot the pack declares for the image's identity (P52), with the supplied value or none.
    pub operator_values: Vec<crate::operator::PlannedOperatorValue>,
    /// The SHA-256 of the image handed to the write (hex), before any generated-value overlay (ADR 0044 S2): the
    /// [`plan_digest`] covers it, so an edited image is another plan.
    pub image_sha256: String,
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
    /// Every per-bit mask and commit-rewritten range that the pack declares for the identity (P32), masks first, each
    /// in declaration order, with the number of read-back bytes it tolerated (0 included). Empty for a pack that
    /// declares none. Volatile ranges are never listed.
    pub readback_tolerance: Vec<Tolerance>,
    /// Every generated value the pack declares for the identity (P33), in declaration order, with the number of bytes
    /// whose generated value differs from the image before the overlay (0 included). Never the value. Empty for a
    /// model that declares none.
    pub generated: Vec<rigpack_proto::GeneratedEntry>,
    /// How step 5 settled the model of the image against the radio's (P45).
    pub compatibility: rigpack_proto::CompatResult,
    /// The radio-owned parts laid into the image (P44): the chosen set, the write kind and each applied part with the
    /// number of bytes it changed. Empty for a pack without a declaration.
    pub preserve: rigpack_proto::PreserveRecord,
    /// The secret guard of step 5 (P48): whether it compared, the run's flag and the secret views that differed.
    pub secret_guard: SecretGuardRecord,
    /// The payload the write session sent and the plan of the write, stored before the first write-path frame (P49).
    pub stored_payload: StoredPayload,
    /// Every operator value slot of the identity the write session ran under, with the value it used (P52).
    pub operator_values: Vec<crate::operator::UsedOperatorValue>,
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
    /// How step 5 settled the model of the image against the radio's (P45).
    pub compatibility: rigpack_proto::CompatResult,
    /// The radio-owned parts laid into the image (P44); the merged image equals the backup.
    pub preserve: rigpack_proto::PreserveRecord,
    /// The payload and the plan (with no blocks), stored before the stop (P49).
    pub stored_payload: StoredPayload,
}

/// The payload and the plan of a live write, stored next to the backup after the image policy approval and before
/// the first write-path frame (P49): `<pack id>-payload-<sha256>.bin` holds the exact image the write session is
/// built with, `<pack id>-plan-<sha256 of the plan>.json` the plan. Neither is ever overwritten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredPayload {
    /// The payload file.
    pub payload: PathBuf,
    /// The SHA-256 of the payload, hex.
    pub sha256: String,
    /// The size of the payload in bytes.
    pub size: usize,
    /// The plan file.
    pub plan: PathBuf,
    /// The SHA-256 of the plan file, hex.
    pub plan_sha256: String,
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
    /// The operator's confirmation of a declared variant difference for a write ([`Driver::confirm_variant`]).
    variant_confirmed: bool,
    /// The unsolicited events of the last identify, read, write or restore run ([`Driver::take_events`]).
    events: std::cell::Cell<Vec<crate::RadioEvent>>,
    /// The secret of the next read or write run ([`Driver::with_secret`]); that run takes it and drops it at its end.
    secret: std::cell::Cell<Option<rigpack_proto::SecretValue>>,
    pack: PhantomData<fn() -> P>,
}

impl<P: DriverPack + 'static> std::fmt::Debug for Driver<P> {
    /// The options, the variant confirmation and whether a secret is held; never the secret.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let secret = self.secret.take();
        let held = secret.is_some();
        self.secret.set(secret);
        f.debug_struct("Driver")
            .field("pack", &P::ID)
            .field("options", &self.options)
            .field("variant_confirmed", &self.variant_confirmed)
            .field("secret", &unlock::held(held))
            .finish()
    }
}

/// The gate of a path for an identity, with the bounds a write session narrowed.
pub(crate) type GateOf =
    fn(GatePath, &Identity, &[(&'static str, u64)]) -> Result<GateFn, ProtoError>;

/// The embedded image of a backup file and whether its state marker is radio-read ([`DriverPack::backup_state`]).
type BackupState = Option<(Vec<u8>, bool)>;

/// A machine factory of a pack.
type MachineResult = Result<Box<dyn Machine>, ProtoError>;

/// The set frames of a live set, or the pack's error ([`DriverPack::live_set_frames`]).
type FramesResult = Result<Vec<Vec<u8>>, ProtoError>;

/// The export machine of a file and the handle of the exported entry's name.
type ExportMachine = Result<(Box<dyn Machine>, rigpack_proto::FileName), ProtoError>;

/// The conversion of a convert pair ([`DriverPack::convert_image`], P45): rule key, params, image, template.
pub(crate) type ConvertFn =
    fn(&str, &std::collections::BTreeMap<String, i64>, &[u8], &[u8]) -> Result<Vec<u8>, ProtoError>;

/// The functions of a pack type, so the logic is not generic.
#[derive(Clone, Copy)]
pub(crate) struct PackFns {
    /// The pack's id ([`rigpack_proto::GatePack::ID`]): the backup files are named with it.
    pub(crate) id: &'static str,
    pub(crate) identity: fn(&[u8]) -> Option<Identity>,
    pub(crate) read: fn(&Identity) -> MachineResult,
    /// The machine of a radio-started read ([`ReadMode::RadioStarted`]).
    pub(crate) radio_started: fn(&Identity) -> MachineResult,
    /// The machine of a grown read ([`ReadMode::Grown`]).
    pub(crate) growing: fn(&Identity) -> MachineResult,
    /// The machine of a prepared read ([`ReadMode::Prepared`], P41).
    pub(crate) prepared: fn(&Identity) -> MachineResult,
    /// The machine of a diagnostic read of a region ([`DriverPack::diagnostic_machine`], P40).
    pub(crate) diagnostic: fn(u32) -> MachineResult,
    /// The machine of a record read of an id and a sub-selector ([`DriverPack::record_machine`], P46).
    pub(crate) record: fn(u32, u32) -> MachineResult,
    /// The pack's diagnostic read declaration ([`DriverPack::diagnostic_decl`]): `None` without one.
    pub(crate) diagnostic_decl: fn() -> Option<rigpack_proto::DiagnosticDecl>,
    /// The pack's record read declaration ([`DriverPack::record_decl`]): `None` without one.
    pub(crate) record_decl: fn() -> Option<rigpack_proto::RecordDecl>,
    /// The machine of the file list ([`DriverPack::files_list_machine`], P42).
    pub(crate) files_list: fn() -> MachineResult,
    /// The machine of the export of a file by index and its name handle ([`DriverPack::files_export_machine`], P42).
    pub(crate) files_export: fn(usize) -> ExportMachine,
    /// The pack's file session declaration ([`DriverPack::file_decl`]): `None` without one.
    pub(crate) file_decl: fn() -> Option<rigpack_proto::FileDecl>,
    /// The identity of a grown image: its size is the image's length.
    pub(crate) grown_identity: fn(&[u8]) -> Option<Identity>,
    /// The write machine of an identity with the checked operator values filled in ([`DriverPack::write_machine_with`]).
    pub(crate) write: fn(&Identity, ApprovedImage, &rigpack_proto::OperatorValues) -> MachineResult,
    /// The compiled-in operator value slots of an identity ([`DriverPack::operator_slots`], schema 0.3.27, P52).
    pub(crate) operator_slots: fn(&Identity) -> Vec<rigpack_proto::OperatorSlot>,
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
    /// The set frames the live-set machine of an identity sends for key and value pairs
    /// ([`DriverPack::live_set_frames`]): the pre-flight gates each of them on the write path before any line opens.
    pub(crate) live_set_frames: fn(&Identity, &[(&str, serde_json::Value)]) -> FramesResult,
    /// The probe machine of the rate search.
    pub(crate) probe: fn() -> MachineResult,
    /// The read-path gate of the empty session (no opt-in, no target, no bounds): the gate of every probe.
    pub(crate) probe_gate: fn() -> Result<GateFn, ProtoError>,
    /// The identify machine (ADR 0023); it runs behind [`PackFns::probe_gate`].
    pub(crate) identify: fn() -> MachineResult,
    /// The minimum firmware the pack declares ([`DriverPack::minimum_firmware`]).
    pub(crate) minimum: fn() -> Option<String>,
    /// The pack's compiled-in variant set ([`DriverPack::variants`], P34).
    pub(crate) variants: fn() -> VariantSet,
    /// The pack's compiled-in model compatibility set ([`DriverPack::compat`], P45).
    pub(crate) compat: fn() -> rigpack_proto::CompatSet,
    /// The pack's conversion of a convert pair ([`DriverPack::convert_image`], P45).
    pub(crate) convert: ConvertFn,
    /// The pack's compiled-in radio-owned declaration ([`DriverPack::radio_owned`], P44).
    pub(crate) radio_owned: fn() -> rigpack_proto::RadioOwned,
    /// The compiled-in read-back declarations of an identity ([`DriverPack::readback`], P32).
    pub(crate) readback: fn(&Identity) -> Readback,
    /// The compiled-in generated values of an identity ([`DriverPack::generated`], P33).
    pub(crate) generated: fn(&Identity) -> rigpack_proto::GeneratedValues,
    /// The privileged read machine of a model with a secret view ([`DriverPack::privileged_read_machine`]).
    pub(crate) privileged_read: fn(&Identity) -> MachineResult,
    /// The drift-check machine of a model with a drift check ([`DriverPack::drift_machine`]).
    pub(crate) drift: fn(&Identity) -> MachineResult,
    /// The verification-read machine of a model with a verification read ([`DriverPack::verification_machine`],
    /// schema 0.3.29, ADR 0039).
    pub(crate) verification: fn(&Identity) -> MachineResult,
    /// The read-path gate of the pack's session for an identity with one more read-only opt-in enabled: the gate of
    /// the privileged read and of the drift check. It is never a write-path gate.
    pub(crate) opt_in_gate: fn(&Identity, &str) -> Result<GateFn, ProtoError>,
    /// The read-path gate of the pack's session for an identity with the protocol's subscription opt-in enabled (ADR
    /// 0040 WP-E2), and the one more read-only opt-in when given: the gate of a subscribing read session. Without
    /// declared subscriptions it is the read-path gate of [`PackFns::gate`] (or of [`PackFns::opt_in_gate`]). It is
    /// never a write-path gate.
    pub(crate) subscription_gate: fn(&Identity, Option<&str>) -> Result<GateFn, ProtoError>,
    /// The compiled-in request-driven write of an identity ([`DriverPack::request_write`], P26): the declaration the
    /// write session checks every data frame with before the gate ([`served`]).
    pub(crate) request_write: fn(&Identity) -> Option<rigpack_proto::RequestWrite>,
    /// The compiled-in live-set options of an identity ([`DriverPack::live_set_options`], schema 0.3.16, P30): the
    /// temporary items a live set puts back, and the link items with their opt-ins.
    pub(crate) live_set_options: fn(&Identity) -> rigpack_proto::LiveSetOptions,
    /// The compiled-in restore declaration of an identity ([`DriverPack::restore`], schema 0.3.17, P31).
    pub(crate) restore: fn(&Identity) -> Option<rigpack_proto::Restore>,
    /// The backup-file hook of the pack ([`DriverPack::backup_state`], F25): the embedded image of a container and
    /// whether its state marker is radio-read.
    pub(crate) backup_state: fn(&[u8]) -> BackupState,
    /// The compiled-in status and allowances of a model code ([`DriverPack::model_access`], schema 0.3.24, P43).
    pub(crate) model_access: fn(&str) -> rigpack_proto::ModelAccess,
    /// The model status that the pack's version dictionary declares for a model code, from its compile-time embedded
    /// spec ([`DriverPack::spec`], ADR 0056). The declaration check refuses a `model_access` hook with a better status.
    pub(crate) declared_status: fn(&str) -> rigpack_spec::ModelStatus,
    /// Whether the run takes the caller's interrupt at the progress points of its sessions (ADR 0033 WP14): only the
    /// interruptible identify, read, write and restore entries set it. It is never a permission and widens no gate.
    pub(crate) interruptible: bool,
    /// The unlock frame of an unlock entry for an identity, without the secret ([`DriverPack::unlock_frame`]).
    pub(crate) unlock_frame: fn(&Identity, &rigpack_proto::UnlockEntry) -> Option<Vec<u8>>,
    /// The re-lock frame of an unlock entry for an identity ([`DriverPack::relock_frame`]).
    pub(crate) relock_frame: fn(&Identity, &rigpack_proto::UnlockEntry) -> Option<Vec<u8>>,
    /// The pack's check of an unlock answer ([`DriverPack::accepts_unlock_answer`]).
    pub(crate) accepts_unlock: fn(&rigpack_proto::UnlockEntry, &[u8]) -> bool,
    /// The pack's check of a re-lock answer ([`DriverPack::accepts_relock_answer`]).
    pub(crate) accepts_relock: fn(&rigpack_proto::UnlockEntry, &[u8]) -> bool,
    /// The gate of a path for an identity built with the per-run secret marker (schema 0.3.33): the pack's session
    /// with an optional read-only opt-in and the narrowed bounds, as the other gates of this table.
    pub(crate) marked_gate: MarkedGateOf,
    /// Whether the read sessions of the run subscribe to the protocol's declared events after the mode was entered and
    /// cancel before leave (ADR 0040 WP-E2). Only the core's read entries set it, for their own read session: an image
    /// read in any transport, the diagnostic and the record read. Identify, its probe, the write path and the backup
    /// and read-back sessions of a write or restore never do. No caller sets it; it is never a permission of the gate
    /// of any other frame.
    pub(crate) subscribing: bool,
}

/// The marked gate of a path for an identity, with one more read-only opt-in, the narrowed bounds and whether the
/// session subscribes ([`marked_gate_of`]).
pub(crate) type MarkedGateOf = fn(
    GatePath,
    &Identity,
    Option<&str>,
    &[(&'static str, u64)],
    bool,
    &rigpack_proto::SecretValue,
) -> Result<GateFn, ProtoError>;

/// The read-path gate of the pack type with the empty session (no opt-in, no target, no bounds): the gate of identify,
/// of every restart probe of a restore run and of every probe of the rate search.
fn probe_gate_of<P: DriverPack + 'static>() -> Result<GateFn, ProtoError> {
    Gate::<P>::new(GatePath::Read, &Session::default())
        .map(|gate| Box::new(EmptyGate(gate)) as GateFn)
}

/// The read-path gate of the empty session ([`probe_gate_of`]). It decides exactly as its [`Gate`]. Its rebuild with
/// narrowed bounds is the empty-session gate again (R10.22, ADR 0055): the empty session has no bound to narrow, and a
/// reported bound never turns it into the pack's session gate, which can admit frames the empty session refuses.
struct EmptyGate<P: DriverPack>(Gate<P>);

impl<P: DriverPack + 'static> exchange::PathGate for EmptyGate<P> {
    fn actions(
        &self,
        actions: Vec<rigpack_proto::Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        self.0.gate_actions(actions)
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.0.check_vendor(request)
    }

    fn narrowed(
        &self,
        _narrowed: &[(&'static str, u64)],
        _secret: Option<&rigpack_proto::SecretValue>,
    ) -> Option<Result<GateFn, ProtoError>> {
        Some(probe_gate_of::<P>())
    }
}

/// The model status that the version dictionary of the pack type's embedded spec gives `model` (ADR 0056). Only
/// [`DriverPack::spec`] supplies it: no caller, file or environment variable.
fn declared_status_of<P: DriverPack>(model: &str) -> rigpack_spec::ModelStatus {
    P::spec().model_status(model)
}

/// The read-path gate of the pack type for a run for `identity`, with `opt_in` enabled besides the opt-ins of
/// [`DriverPack::session`] (P32: the privileged read and the drift check). The path is always [`GatePath::Read`]; the
/// gate refuses an undeclared opt-in, and opens a declared one only on the paths it declares.
fn opt_in_gate_of<P: DriverPack + 'static>(
    identity: &Identity,
    opt_in: &str,
) -> Result<GateFn, ProtoError> {
    read_gate_with::<P>(identity, Some(opt_in), &[], false, None)
}

/// The gate of `path` for the pack type `P` and a run for `identity` with the per-run secret marker (schema 0.3.33):
/// [`Gate::new_with_secret`] with the pack's session, `opt_in` enabled besides its opt-ins, and its bounds lowered by
/// `narrowed`. The driver builds it only for a session that unlocks ([`unlock`]). With `subscribing` on, a read-path
/// gate also enables the protocol's subscription opt-in when the protocol declares subscriptions, as
/// [`subscription_gate_of`] does (ADR 0040 WP-E2); a write-path gate never does.
fn marked_gate_of<P: DriverPack + 'static>(
    path: GatePath,
    identity: &Identity,
    opt_in: Option<&str>,
    narrowed: &[(&'static str, u64)],
    subscribing: bool,
    secret: &rigpack_proto::SecretValue,
) -> Result<GateFn, ProtoError> {
    if path == GatePath::Read {
        return read_gate_with::<P>(identity, opt_in, narrowed, subscribing, Some(secret));
    }
    let session = P::session(identity);
    let bounds = rules::narrow_bounds(session.bounds, narrowed);
    let opt_ins: Vec<&str> = session.opt_ins.iter().copied().chain(opt_in).collect();
    let session = Session {
        opt_ins: &opt_ins,
        bounds: &bounds,
        ..session
    };
    Gate::<P>::new_with_secret(path, &session, secret).map(|g| Box::new(g) as GateFn)
}

/// The read-path gate of the pack type for a subscribing read session of `identity` ([`PackFns::subscription_gate`]):
/// the opt-ins of [`DriverPack::session`], `extra` when given, and the protocol's subscription opt-in when the protocol
/// declares subscriptions. The path is always [`GatePath::Read`]: the gate refuses subscribe and cancel frames on the
/// write path whatever the session lists.
fn subscription_gate_of<P: DriverPack + 'static>(
    identity: &Identity,
    extra: Option<&str>,
) -> Result<GateFn, ProtoError> {
    read_gate_with::<P>(identity, extra, &[], true, None)
}

/// The one builder of the kit's read-path gates of a run for `identity` (the plain, opt-in, subscription and marked
/// read gate): the pack's session with `opt_in` enabled besides its opt-ins, the protocol's subscription opt-in when
/// `subscribing` is on and the protocol declares subscriptions, its bounds lowered by `narrowed` (never raised or
/// added), and the per-run secret marker when `secret` is given ([`Gate::new_with_secret`]). The gate keeps these
/// inputs, so that the session core can rebuild it with a bound that an accepted answer narrowed (R10.22, ADR 0055):
/// only the bounds change, never the target, an opt-in, the subscription or the secret marker.
fn read_gate_with<P: DriverPack + 'static>(
    identity: &Identity,
    opt_in: Option<&str>,
    narrowed: &[(&'static str, u64)],
    subscribing: bool,
    secret: Option<&rigpack_proto::SecretValue>,
) -> Result<GateFn, ProtoError> {
    let session = P::session(identity);
    let bounds = rules::narrow_bounds(session.bounds, narrowed);
    // a protocol that does not load has no gate either: `Gate::new` refuses the same text
    let protocol = subscribing
        .then(|| rules::protocol_of(P::PROTOCOL).ok())
        .flatten();
    let subscription = protocol.as_ref().and_then(|p| p.subscriptions().opt_in());
    let opt_ins: Vec<&str> = session
        .opt_ins
        .iter()
        .copied()
        .chain(opt_in)
        .chain(subscription)
        .collect();
    let session = Session {
        opt_ins: &opt_ins,
        bounds: &bounds,
        ..session
    };
    let gate = match secret {
        Some(secret) => Gate::<P>::new_with_secret(GatePath::Read, &session, secret),
        None => Gate::<P>::new(GatePath::Read, &session),
    };
    gate.map(|gate| {
        Box::new(ReadGate {
            gate,
            identity: identity.clone(),
            opt_in: opt_in.map(str::to_string),
            subscribing,
        }) as GateFn
    })
}

/// A read-path gate of the pack type with the inputs it was built from ([`read_gate_with`]). It decides exactly as
/// its [`Gate`]; the session core asks it for its rebuild with narrowed bounds (R10.22).
struct ReadGate<P: DriverPack> {
    gate: Gate<P>,
    identity: Identity,
    opt_in: Option<String>,
    subscribing: bool,
}

impl<P: DriverPack + 'static> exchange::PathGate for ReadGate<P> {
    fn actions(
        &self,
        actions: Vec<rigpack_proto::Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        self.gate.gate_actions(actions)
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.gate.check_vendor(request)
    }

    fn narrowed(
        &self,
        narrowed: &[(&'static str, u64)],
        secret: Option<&rigpack_proto::SecretValue>,
    ) -> Option<Result<GateFn, ProtoError>> {
        Some(read_gate_with::<P>(
            &self.identity,
            self.opt_in.as_deref(),
            narrowed,
            self.subscribing,
            secret,
        ))
    }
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
    let bounds = rules::narrow_bounds(session.bounds, narrowed);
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
    match path {
        GatePath::Read => read_gate_with::<P>(identity, None, narrowed, false, None),
        GatePath::Write => {
            narrowed_gate::<P>(path, identity, narrowed).map(|g| Box::new(g) as GateFn)
        }
    }
}

/// Save `backup`, the image of a radio of `identity`, in `dir` under the backup rules: `<P::ID>-<sha256>.img` and a
/// JSON sidecar, both flushed; an equal existing file is kept, a different one is never overwritten
/// (`backup-exists-different`); an id that is not a lower-case dotted key is refused (`pack`). This is the only way
/// to a [`SavedBackup`], which a write-path [`run_session`] needs. The core names and fills the files
/// ([`flow::save`]); this pump stores them.
pub fn save_backup<P: DriverPack>(
    dir: &Path,
    identity: &Identity,
    backup: &[u8],
) -> Result<SavedBackup, DriverError> {
    pump_files(Core::new(flow::save(dir, P::ID, identity, backup)))
}

/// The static session bounds of the pack type for `identity`.
fn bounds_of<P: DriverPack>(identity: &Identity) -> Vec<(String, u64)> {
    P::session(identity)
        .bounds
        .iter()
        .map(|&(name, value)| (name.to_string(), value))
        .collect()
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
            variant_confirmed: false,
            events: std::cell::Cell::new(Vec::new()),
            secret: std::cell::Cell::new(None),
            pack: PhantomData,
        }
    }

    /// This driver with `secret` as the secret of its next read or write run (schema 0.3.33, P60, ADR 0040 WP-A2). That
    /// run takes it at its start and drops it when it ends; a later run has none unless it is given again. It is
    /// checked before anything opens against the unlock entry of the run's identity (`secret-missing`,
    /// `secret-invalid`), dropped at once when no entry applies, and otherwise used only to fill the unlock frame and to
    /// build the marked gate of each session that unlocks. It never reaches a report, an error or a stored file.
    pub fn with_secret(self, secret: rigpack_proto::SecretValue) -> Driver<P> {
        self.secret.set(Some(secret));
        self
    }

    /// The unsolicited events (ADR 0037) of the last identify, read, write or restore run of this driver (every
    /// variant: stream, packet, interruptible, read mode), on success and on error: those of every session of the run
    /// up to its end, in arrival order, each with the name of its session. Empty when none arrived or no session ran.
    /// The unsolicited events (ADR 0037) of the last identify, read, write, restore, diagnostic or record run of this
    /// driver (every variant: stream, packet, interruptible, read mode), with the run's subscription warnings (ADR 0040
    /// WP-E2) in the same list, on success and on error: those of every session of the run up to its end, in arrival
    /// order, each with the name of its session. Empty when none arrived or no session ran.
    /// Each such run clears the list at its start; no other run changes it. Information only: no gate, verdict, result
    /// or error code of the run depends on them.
    pub fn take_events(&self) -> Vec<crate::RadioEvent> {
        self.events.take()
    }

    /// Run `run` as an identify, read, write, restore, diagnostic or record run: its events replace those of the last
    /// one. They are also handed to a collecting scope in force (an entry that runs through another entry).
    fn collected<R>(&self, run: impl FnOnce() -> R) -> R {
        self.events.take();
        let (result, events) = step::collecting(run);
        step::forward(events.clone());
        self.events.set(events);
        result
    }

    /// This driver with the operator's confirmation of a declared variant difference set to `confirmed` (P34, ADR
    /// 0027). A new driver is unconfirmed. The confirmation applies only to [`Driver::write`] and
    /// [`Driver::write_packets`]: in step 5 a model pair that the pack's [`DriverPack::variants`] declares passes only
    /// with it (otherwise `variant-confirmation-required`), and the dry run reports it. It widens no gate and changes no
    /// image policy decision, backup or read-back; every other refusal keeps its code.
    pub fn confirm_variant(self, confirmed: bool) -> Driver<P> {
        Driver {
            variant_confirmed: confirmed,
            ..self
        }
    }

    /// The table of the pack type's functions.
    pub(crate) fn fns() -> PackFns {
        PackFns {
            id: P::ID,
            identity: P::identity,
            read: P::read_machine,
            radio_started: P::radio_started_machine,
            growing: P::growing_machine,
            prepared: P::prepared_machine,
            diagnostic: P::diagnostic_machine,
            record: P::record_machine,
            diagnostic_decl: P::diagnostic_decl,
            record_decl: P::record_decl,
            files_list: P::files_list_machine,
            files_export: P::files_export_machine,
            file_decl: P::file_decl,
            grown_identity: P::grown_identity,
            write: P::write_machine_with,
            operator_slots: P::operator_slots,
            regions: P::regions,
            gate: gate_of::<P>,
            bounds: bounds_of::<P>,
            announced: P::announced,
            approve: approve_of::<P>,
            protocol: P::PROTOCOL,
            live_get: P::live_get_machine,
            live_set: P::live_set_machine,
            live_set_frames: P::live_set_frames,
            probe: P::probe_machine,
            probe_gate: probe_gate_of::<P>,
            identify: P::identify_machine,
            minimum: P::minimum_firmware,
            variants: P::variants,
            compat: P::compat,
            convert: P::convert_image,
            radio_owned: P::radio_owned,
            readback: P::readback,
            generated: P::generated,
            privileged_read: P::privileged_read_machine,
            drift: P::drift_machine,
            verification: P::verification_machine,
            opt_in_gate: opt_in_gate_of::<P>,
            subscription_gate: subscription_gate_of::<P>,
            request_write: P::request_write,
            live_set_options: P::live_set_options,
            restore: P::restore,
            backup_state: P::backup_state,
            model_access: P::model_access,
            declared_status: declared_status_of::<P>,
            interruptible: false,
            unlock_frame: P::unlock_frame,
            relock_frame: P::relock_frame,
            accepts_unlock: P::accepts_unlock_answer,
            accepts_relock: P::accepts_relock_answer,
            marked_gate: marked_gate_of::<P>,
            subscribing: false,
        }
    }

    /// The table of the pack type's functions for a run that takes the caller's interrupt (ADR 0033 WP14).
    fn interruptible_fns() -> PackFns {
        PackFns {
            interruptible: true,
            ..Self::fns()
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
        self.collected(|| identify::identify(&Self::fns(), &mut Streams(opener), clock))
    }

    /// [`Driver::identify`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's USB
    /// settings, and a pack without them fails with a `pack` error before anything is opened.
    pub fn identify_packets(
        &self,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<Identity, DriverError> {
        self.collected(|| identify::identify_packets(&Self::fns(), opener, clock))
    }

    /// [`Driver::identify`] with the caller's `interrupt` handle (ADR 0033 WP14). The handle is asked at every progress
    /// point of the identify session and once after it. A raised handle ends the run with `interrupted` and no identity:
    /// inside the session nothing more of that batch is sent and the leave frame is sent once when the radio's mode was
    /// entered (the error's leave record); nothing is retried or reopened. Every other rule of [`Driver::identify`]
    /// holds; [`Driver::identify`] itself is never interrupted.
    pub fn identify_interruptible(
        &self,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<Identity, DriverError> {
        self.collected(|| {
            identify::identify_interruptible(
                &Self::interruptible_fns(),
                &mut Streams(opener),
                clock,
                interrupt,
            )
        })
    }

    /// [`Driver::identify_interruptible`] over packet transports, with the rules of [`Driver::identify_packets`].
    pub fn identify_packets_interruptible(
        &self,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<Identity, DriverError> {
        self.collected(|| {
            identify::identify_packets_interruptible(
                &Self::interruptible_fns(),
                opener,
                clock,
                interrupt,
            )
        })
    }

    /// Write `image` (or plan it, without the live flag) over stream transports. `opener` opens the line for each
    /// session; `clock` is what the driver waits on.
    pub fn write(
        &self,
        image: Vec<u8>,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        self.collected(|| {
            unlock::write_run(&Self::fns(), image, self.secret.take(), |image| {
                run_variant(
                    &Self::fns(),
                    &self.options,
                    self.variant_confirmed,
                    image,
                    &mut Streams(opener),
                    clock,
                )
            })
        })
    }

    /// Write `image` (or plan it, without the live flag) over packet transports, with the same rules and the same
    /// session core as [`Driver::write`]. `opener` opens the device for each session and finds it again for the
    /// read-back; a receive takes at most the `in_buffer_size` of the pack's USB settings. A pack without USB
    /// settings fails with a `pack` error before anything is opened.
    pub fn write_packets(
        &self,
        image: Vec<u8>,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        self.collected(|| {
            unlock::write_run(&Self::fns(), image, self.secret.take(), |image| {
                run_packets_variant(
                    &Self::fns(),
                    &self.options,
                    self.variant_confirmed,
                    image,
                    opener,
                    clock,
                )
            })
        })
    }

    /// [`Driver::identify`] over Bluetooth GATT links: `opener` hands out the connected backend, which is opened as a
    /// [`crate::ble::GattTransport`] for the pack's declared `ble` settings. A receive takes at most
    /// [`crate::ble::GATT_MAX_RECEIVE`] bytes. A pack without `ble` settings fails with a `pack` error before anything
    /// is opened; a backend without the declared layout, or below the declared MTU, fails before any value is written.
    pub fn identify_gatt(
        &self,
        opener: &mut dyn crate::ble::GattOpener,
        clock: &mut dyn Clock,
    ) -> Result<Identity, DriverError> {
        self.collected(|| gatt::identify(&Self::fns(), opener, clock))
    }

    /// [`Driver::read`] over Bluetooth GATT links, with the rules of [`Driver::identify_gatt`].
    pub fn read_gatt(
        &self,
        identity: &Identity,
        opener: &mut dyn crate::ble::GattOpener,
        clock: &mut dyn Clock,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            unlock::read_run(&Self::fns(), identity, self.secret.take(), || {
                gatt::read(&Self::fns(), &self.options, identity, opener, clock)
            })
        })
    }

    /// [`Driver::write`] over Bluetooth GATT links, with the same rules and the same session core as
    /// [`Driver::write_packets`]: a dry run by default, backup before write, the identity checks, the image policy, the
    /// write, the reopen through `opener` and the read-back. The rules of [`Driver::identify_gatt`] hold.
    pub fn write_gatt(
        &self,
        image: Vec<u8>,
        opener: &mut dyn crate::ble::GattOpener,
        clock: &mut dyn Clock,
    ) -> Result<Report, DriverError> {
        self.collected(|| {
            unlock::write_run(&Self::fns(), image, self.secret.take(), |image| {
                gatt::write(
                    &Self::fns(),
                    &self.options,
                    self.variant_confirmed,
                    image,
                    opener,
                    clock,
                )
            })
        })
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
        self.collected(|| self.read_with(identity, ReadMode::Plan, opener, clock))
    }

    /// [`Driver::read`] in a read mode (ADR 0032). [`ReadMode::Plan`] is [`Driver::read`]. [`ReadMode::RadioStarted`]
    /// runs the pack's radio-started machine: it sends nothing before the radio's first frame, waits for it at most
    /// the declared `first_frame_ms` on `clock`, and acknowledges each data frame with a frame of the read-path gate.
    /// [`ReadMode::Grown`] runs the pack's growing machine: the total comes from the first block, must lie inside the
    /// limits of `read_growth` and equal the size of the pack's grown identity, and the image, the identity and the
    /// saved backup have that size. Every rule of [`Driver::read`] holds in each mode.
    pub fn read_with(
        &self,
        identity: &Identity,
        mode: ReadMode,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            unlock::read_run(&Self::fns(), identity, self.secret.take(), || {
                let core = Core::new(flow::read(
                    Self::fns(),
                    self.options.clone(),
                    identity.clone(),
                    None,
                    mode,
                ));
                pump(core, &mut StreamLines(&mut Streams(opener)), clock)
            })
        })
    }

    /// [`Driver::read`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's USB
    /// settings, and a pack without them fails with a `pack` error before anything is opened.
    pub fn read_packets(
        &self,
        identity: &Identity,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            unlock::read_run(&Self::fns(), identity, self.secret.take(), || {
                read_packets(&Self::fns(), &self.options, identity, opener, clock)
            })
        })
    }

    /// [`Driver::read_with`] over packet transports.
    pub fn read_packets_with(
        &self,
        identity: &Identity,
        mode: ReadMode,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            unlock::read_run(&Self::fns(), identity, self.secret.take(), || {
                read_packets_in(&Self::fns(), &self.options, identity, mode, opener, clock)
            })
        })
    }

    /// [`Driver::write`] with the caller's `interrupt` handle (ADR 0033 WP14). The handle is asked at every progress
    /// point of the backup read, the drift check and the write session up to its last write frame. A raised handle
    /// there ends the run with `interrupted`: nothing more of that batch is sent, the session's leave frame is sent once
    /// when the radio's mode was entered (the error's leave record), and no later session runs. No sent write is left
    /// without its read-back: once the last write frame is out, the reconnect, the read-back and the compare run to
    /// their end without the handle (a failed read-back or compare keeps its own code), and the handle is asked once
    /// more after the compare; a raised one then ends the run with `interrupted`. Every other rule of [`Driver::write`]
    /// holds; [`Driver::write`] itself is never interrupted.
    pub fn write_interruptible(
        &self,
        image: Vec<u8>,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<Report, DriverError> {
        self.collected(|| {
            unlock::write_run(&Self::fns(), image, self.secret.take(), |image| {
                let core = Core::new(flow::write_variant(
                    Self::interruptible_fns(),
                    self.options.clone(),
                    self.variant_confirmed,
                    image,
                    None,
                ));
                pump_interruptible(
                    core,
                    &mut StreamLines(&mut Streams(opener)),
                    clock,
                    interrupt,
                )
            })
        })
    }

    /// [`Driver::write_interruptible`] over packet transports, with the rules of [`Driver::write_packets`].
    pub fn write_packets_interruptible(
        &self,
        image: Vec<u8>,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<Report, DriverError> {
        self.collected(|| {
            unlock::write_run(&Self::fns(), image, self.secret.take(), |image| {
                let core = Core::new(flow::write_packets_variant(
                    Self::interruptible_fns(),
                    self.options.clone(),
                    self.variant_confirmed,
                    image,
                ));
                pump_interruptible(core, &mut PacketLines(opener), clock, interrupt)
            })
        })
    }

    /// [`Driver::read`] with the caller's `interrupt` handle (ADR 0033 WP14). The handle is asked at every progress
    /// point of the read session. A raised handle ends the run with `interrupted`: nothing more of that batch is sent,
    /// the leave frame is sent once when the radio's mode was entered (the error's leave record), and nothing is saved.
    /// Every other rule of [`Driver::read`] holds; [`Driver::read`] itself is never interrupted.
    pub fn read_interruptible(
        &self,
        identity: &Identity,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            self.read_with_interruptible(identity, ReadMode::Plan, opener, clock, interrupt)
        })
    }

    /// [`Driver::read_interruptible`] in a read mode: the core of [`Driver::read_with`] with the interruptible table.
    /// A raised handle ends the run as in [`Driver::read_interruptible`]; every rule of [`Driver::read_with`] holds.
    pub fn read_with_interruptible(
        &self,
        identity: &Identity,
        mode: ReadMode,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            unlock::read_run(&Self::fns(), identity, self.secret.take(), || {
                let core = Core::new(flow::read(
                    Self::interruptible_fns(),
                    self.options.clone(),
                    identity.clone(),
                    None,
                    mode,
                ));
                pump_interruptible(
                    core,
                    &mut StreamLines(&mut Streams(opener)),
                    clock,
                    interrupt,
                )
            })
        })
    }

    /// [`Driver::read_interruptible`] over packet transports, with the rules of [`Driver::read_packets`].
    pub fn read_packets_interruptible(
        &self,
        identity: &Identity,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            self.read_packets_with_interruptible(identity, ReadMode::Plan, opener, clock, interrupt)
        })
    }

    /// [`Driver::read_with_interruptible`] over packet transports, with the rules of [`Driver::read_packets_with`].
    pub fn read_packets_with_interruptible(
        &self,
        identity: &Identity,
        mode: ReadMode,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<ReadImage, DriverError> {
        self.collected(|| {
            unlock::read_run(&Self::fns(), identity, self.secret.take(), || {
                let core = Core::new(flow::read_packets(
                    Self::interruptible_fns(),
                    self.options.clone(),
                    identity.clone(),
                    mode,
                ));
                pump_interruptible(core, &mut PacketLines(opener), clock, interrupt)
            })
        })
    }

    /// Read the diagnostic region `region` of a radio of `identity` over stream transports (schema 0.3.20, P40;
    /// [`side_read`]), on one read-path session, and save the region bytes in the backup folder as a diagnostic blob
    /// (never as an image backup). A pack without a diagnostic read, or a region it does not declare, is
    /// `read-not-declared` before anything is opened; a backup folder that is missing or accepts no file is
    /// `backup-dir-missing`. Needs no live
    /// flag, builds no write-path gate and never calls the write factory or the image policy.
    pub fn read_diagnostic(
        &self,
        identity: &Identity,
        region: u32,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<crate::report::DiagnosticBlob, DriverError> {
        self.collected(|| {
            let streams = &mut Streams(opener);
            side_read::read_diagnostic(
                &Self::fns(),
                &self.options,
                identity,
                region,
                streams,
                clock,
            )
        })
    }

    /// [`Driver::read_diagnostic`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's
    /// USB settings, and a pack without them fails with a `pack` error before anything is opened.
    pub fn read_diagnostic_packets(
        &self,
        identity: &Identity,
        region: u32,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<crate::report::DiagnosticBlob, DriverError> {
        self.collected(|| {
            let options = &self.options;
            side_read::read_diagnostic_packets(
                &Self::fns(),
                options,
                identity,
                region,
                opener,
                clock,
            )
        })
    }

    /// Read the record `id` with the sub-selector `sub` of a radio of `identity` over stream transports (schema
    /// 0.3.20, P46; [`side_read`]), on one read-path session. A pack without a record read, or an id or sub-selector
    /// it does not declare, is `read-not-declared` before anything is opened. Needs no live flag and no backup folder,
    /// saves nothing, builds no write-path gate and never calls the write factory or the image policy. The
    /// [`DriverOptions`] do not affect it.
    pub fn read_record(
        &self,
        identity: &Identity,
        id: u32,
        sub: u32,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<crate::report::RecordBytes, DriverError> {
        self.collected(|| {
            side_read::read_record(&Self::fns(), identity, id, sub, &mut Streams(opener), clock)
        })
    }

    /// [`Driver::read_record`] over packet transports.
    pub fn read_record_packets(
        &self,
        identity: &Identity,
        id: u32,
        sub: u32,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<crate::report::RecordBytes, DriverError> {
        self.collected(|| {
            side_read::read_record_packets(&Self::fns(), identity, id, sub, opener, clock)
        })
    }

    /// Run the file request `request` on a radio of `identity` over stream transports (schema 0.3.23, P42; [`files`]):
    /// list the files, or export one by index into the folder the request names. The session is read-only: a delete
    /// or a write is `file-change-refused` before anything is checked or opened. A pack without a file session is
    /// `read-not-declared` and a missing export folder `export-dir-missing`, both before anything is opened. One
    /// read-path session named `files` runs the pack's machine; nothing is retried or reopened. The [`DriverOptions`]
    /// do not affect it.
    pub fn files(
        &self,
        identity: &Identity,
        request: &FileRequest,
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
    ) -> Result<FileResult, DriverError> {
        files::run(&Self::fns(), identity, request, &mut Streams(opener), clock)
    }

    /// [`Driver::files`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's USB
    /// settings. A delete or a write is refused before that size is looked up.
    pub fn files_packets(
        &self,
        identity: &Identity,
        request: &FileRequest,
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<FileResult, DriverError> {
        files::run_packets(&Self::fns(), identity, request, opener, clock)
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
        let options = &self.options;
        live::set(
            &Self::fns(),
            options,
            identity,
            pairs,
            &mut Streams(opener),
            clock,
        )
    }

    /// [`Driver::live_set`] with the caller's `interrupt` handle (schema 0.3.16, P30), with the per-item results of a
    /// model with live-set options ([`LiveOutcome`]). On an interrupt no further set or link frame is sent, the
    /// temporary items this session changed are put back and read back, and the run ends with `live-interrupted`,
    /// which lists them. An interrupt during the restore takes effect after it.
    pub fn live_set_interruptible(
        &self,
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<LiveOutcome, DriverError> {
        live::set_interruptible(
            &Self::fns(),
            &self.options,
            identity,
            pairs,
            &mut Streams(opener),
            clock,
            interrupt,
        )
    }

    /// [`Driver::live_get`] over packet transports: a receive takes at most the `in_buffer_size` of the pack's USB
    /// settings. A pack without USB settings is `pack`, after the keys and before anything is opened.
    pub fn live_get_packets(
        &self,
        identity: &Identity,
        keys: &[&str],
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<LiveValues, DriverError> {
        live::get_packets(&Self::fns(), identity, keys, opener, clock)
    }

    /// [`Driver::live_set`] over packet transports, in the same rule order: a receive takes at most the
    /// `in_buffer_size` of the pack's USB settings. A pack without USB settings is `pack`, checked together with the
    /// machine factories, so in a dry run too, and before anything is opened.
    pub fn live_set_packets(
        &self,
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
    ) -> Result<LiveReport, DriverError> {
        live::set_packets(&Self::fns(), &self.options, identity, pairs, opener, clock)
    }

    /// [`Driver::live_set_interruptible`] over packet transports, with the rules of [`Driver::live_set_packets`].
    pub fn live_set_packets_interruptible(
        &self,
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<LiveOutcome, DriverError> {
        live::set_packets_interruptible(
            &Self::fns(),
            &self.options,
            identity,
            pairs,
            opener,
            clock,
            interrupt,
        )
    }

    /// The restore run of a backup `file` over stream transports (schema 0.3.17, P31, F25; [`restore`]; over packet
    /// transports [`Driver::restore_packets`]): the image
    /// write with every rule of [`Driver::write`], the bounded wait for the radio's restart on read-path identify
    /// probes, then the live set of the caller's `items` in the pack's declared order, with the rules of
    /// [`Driver::live_set_interruptible`]. Without the live flag it is a dry run that opens nothing. A failed step
    /// ends the run with its own error and names the step.
    pub fn restore(
        &self,
        file: &[u8],
        items: &[(&str, serde_json::Value)],
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<crate::report::RestoreReport, crate::error::RestoreError> {
        self.collected(|| {
            restore::run(
                &Self::fns(),
                &self.options,
                self.variant_confirmed,
                file,
                items,
                &mut Streams(opener),
                clock,
                interrupt,
            )
        })
    }

    /// [`Driver::restore`] with the caller's `interrupt` handle asked at every step of the run (ADR 0033 WP14; the
    /// rules per step are in [`restore`]): in the write step as in [`Driver::write_interruptible`] (step `write`, code
    /// `interrupted`), in the restart step before each probe and inside it (step `restart`, after a sent write's
    /// read-back and before any probe), and at the start of the live-set step and inside it as in
    /// [`Driver::restore`] (`live-interrupted`). The checks before any line opens and a dry run take no interrupt and
    /// open nothing. A run that is not interrupted gives the result, the files and the frames of [`Driver::restore`].
    pub fn restore_interruptible(
        &self,
        file: &[u8],
        items: &[(&str, serde_json::Value)],
        opener: &mut dyn Opener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<crate::report::RestoreReport, crate::error::RestoreError> {
        self.collected(|| {
            restore::run(
                &Self::interruptible_fns(),
                &self.options,
                self.variant_confirmed,
                file,
                items,
                &mut Streams(opener),
                clock,
                interrupt,
            )
        })
    }

    /// [`Driver::restore`] over packet transports, in the same rule order with the same codes and steps: a receive
    /// takes at most the `in_buffer_size` of the pack's USB settings, and a pack without them is `pack` before anything
    /// is opened, in a dry run too. The write step is the packet write (its reconnect through `opener`). In the
    /// restart wait a probe whose device open fails counts as unanswered and is waited out (a packet radio may drop
    /// off the bus while it restarts); over streams a failed open still ends the step.
    pub fn restore_packets(
        &self,
        file: &[u8],
        items: &[(&str, serde_json::Value)],
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<crate::report::RestoreReport, crate::error::RestoreError> {
        self.collected(|| {
            restore::run_packets(
                &Self::fns(),
                &self.options,
                self.variant_confirmed,
                file,
                items,
                opener,
                clock,
                interrupt,
            )
        })
    }

    /// [`Driver::restore_interruptible`] over packet transports, with the rules of [`Driver::restore_packets`]. A run
    /// that is not interrupted gives the result, the files and the frames of [`Driver::restore_packets`].
    pub fn restore_packets_interruptible(
        &self,
        file: &[u8],
        items: &[(&str, serde_json::Value)],
        opener: &mut dyn PacketOpener,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<crate::report::RestoreReport, crate::error::RestoreError> {
        self.collected(|| {
            restore::run_packets(
                &Self::interruptible_fns(),
                &self.options,
                self.variant_confirmed,
                file,
                items,
                opener,
                clock,
                interrupt,
            )
        })
    }
}

/// The packet read: the core's packet read over the devices of `opener`.
pub(crate) fn read_packets(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<ReadImage, DriverError> {
    read_packets_in(pack, options, identity, ReadMode::Plan, opener, clock)
}

/// The packet read in a read mode.
pub(crate) fn read_packets_in(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<ReadImage, DriverError> {
    let core = Core::new(flow::read_packets(
        *pack,
        options.clone(),
        identity.clone(),
        mode,
    ));
    pump(core, &mut PacketLines(opener), clock)
}

/// The packet write: the core's packet write (the receive size from the pack's USB settings, then the rule order of
/// [`run`]) over the devices of `opener`.
#[cfg(test)]
pub(crate) fn run_packets(
    pack: &PackFns,
    options: &DriverOptions,
    image: Vec<u8>,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    run_packets_variant(pack, options, false, image, opener, clock)
}

/// [`run_packets`] with this write's variant confirmation.
pub(crate) fn run_packets_variant(
    pack: &PackFns,
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    let core = Core::new(flow::write_packets_variant(
        *pack,
        options.clone(),
        variant_confirmed,
        image,
    ));
    pump(core, &mut PacketLines(opener), clock)
}

/// The write: the core's write (steps 1 to 10) over the lines of `opener`, without the variant confirmation.
#[cfg(test)]
pub(crate) fn run(
    pack: &PackFns,
    options: &DriverOptions,
    image: Vec<u8>,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    run_variant(pack, options, false, image, opener, clock)
}

/// [`run`] with this write's variant confirmation (P34): it reaches only the dry-run plan and step 5.
pub(crate) fn run_variant(
    pack: &PackFns,
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<Report, DriverError> {
    let core = Core::new(flow::write_variant(
        *pack,
        options.clone(),
        variant_confirmed,
        image,
        None,
    ));
    pump(core, &mut StreamLines(opener), clock)
}
