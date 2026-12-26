//! Live get and live set through the driver (SPEC G3, R10, ADR 0017): the single items of a pack's protocol, on the
//! session core ([`super::step`]), behind the gate of [`super::pack_gate`].
//!
//! [`get`] reads live items on the read path: the pack id, a given firmware below the pack's declared minimum
//! (`firmware-below-minimum`), the keys, the pack's live-get machine, one line, one read-path session. It needs no
//! live flag and no backup directory, builds no write-path gate and saves nothing.
//!
//! [`set`] keeps this rule order:
//!
//! 1. the pack id (`pack`), then a given firmware below the pack's declared minimum, or not known while the pack
//!    declares one (`firmware-below-minimum`), before anything is opened;
//! 2. the keys: an empty request or a key twice is `live-keys`, before any machine factory and before anything is
//!    opened;
//! 3. the machine factories (a key the pack does not list or a value its hooks cannot encode is `pack`), then the dry
//!    run by default: without the live flag nothing is opened or sent ([`LiveReport::DryRun`]);
//! 4. the live flag and an existing backup directory that accepts a file (`backup-dir-missing`);
//! 5. the pre-flight gate: each pair on its own, its set machine started and its first action batch gated with the
//!    write-path gate, then every set frame the pack lists for the pair ([`rigpack_proto::DriverPack::live_set_frames`],
//!    which a machine that sends an enter frame first uses) gated on the same gate, before any line opens
//!    (`gate-refused`; a factory error is `pack`); the gated frames are dropped and never reach a link;
//! 6. a full backup on its own read-path session, checked in the order `backup-unknown`, `firmware-below-minimum`,
//!    `model-mismatch`, `firmware-mismatch`, `size-mismatch`;
//! 7. the backup is saved under the backup rules (`backup-exists-different`);
//! 8. the old values of the keys, on a read-path live-get session;
//! 9. the live record `<id>-live-<sha256 of the record>.json` (pack id, model, firmware, the backup's SHA-256, the old
//!    and the new values in request order, the rigpack version), written and flushed under the store rules of a
//!    backup;
//! 10. the set on one write-path session with the saved backup (`write-disconnected` on a disconnect, `machine-failed`
//!     naming the item on a failed answer);
//! 11. a fresh read-path live-get of the same keys; the first value that differs, as a JSON value, from the one set is
//!     `live-readback-mismatch`.
//!
//! [`get_packets`], [`set_packets`] and [`set_packets_interruptible`] run the same flows over packet transports. A
//! receive takes at most the `in_buffer_size` of the pack's USB settings; a pack without them is `pack`, checked for a
//! get after the keys and for a set together with the machine factories (rule 3), so in a dry run too, and before
//! anything is opened.
//!
//! Each session opens its line once through the opener; nothing is retried, reconnected, reopened or sent again. A set
//! that fails after its first item leaves the earlier items set; the live record holds their old values.
//!
//! # A model with live-set options (schema 0.3.16, P30)
//!
//! When the pack declares live-set options for the model ([`rigpack_proto::DriverPack::live_set_options`]), its live
//! machines are tolerant (they end with per-item results) and the order above changes only here:
//!
//! * after rule 2, a requested link item whose declaration lacks the opt-in is `live-link-not-opted-in` (exit 4),
//!   before any factory and before anything is opened, in a dry run too; the dry-run plan lists `live-restore` when a
//!   requested item is temporary and `live-link` when one is a link item;
//! * rule 8 reports per item: an item the radio left unanswered (refused or timed out) is `unanswered-in-backup`, an
//!   item whose requested value equals its old value as a JSON value is `unchanged`; neither sends a frame, and neither
//!   is put back or read back; the live record holds the answered old values;
//! * rule 10 sets the remaining items other than link items, in request order, one machine per item on the one line of
//!   the write-path session, so that the caller's interrupt is taken before each item; a refused item is `refused`
//!   and the next is sent; an item with no answer ends the set (`machine-failed`); no write-path session is opened
//!   when nothing is left to set;
//! * then, on success, error or interrupt, the temporary items this session changed (and the one an error hit), and
//!   only those, are put back to their old values on a write-path session `live-restore` of their own line: the
//!   pack's own live-set machine for the pairs of old values, so every restore frame is the item's declared set frame
//!   and a gated frame of the write-path gate. Every restore frame is gated before the line opens. A refused frame, a
//!   failed session or an item the radio does not put back ends the run with `live-restore-failed`, which names the
//!   items not put back and the code of the error the run had ended with (`live-interrupted` for an interrupt, the
//!   restore's own cause on a run that had not failed);
//! * rule 11 reads back, on a fresh read-path session, every item that was set and not put back (compared with its
//!   requested value) and every item put back (compared with its old value); refused, unchanged and unanswered items
//!   and link items are not read back. On a run that had not failed, any difference is `live-readback-mismatch`; after
//!   an error or an interrupt, a put-back item that differs is `live-restore-failed`;
//! * last, when nothing failed and the caller did not interrupt, the opted-in link items go on their own write-path
//!   session `live-link`, after the read-back and after every restore; they get no read-back and the result lists them
//!   under `not_read_back`.
//!
//! An error after a restore keeps its own code and carries the items put back (`DriverError::LiveRestored`); an
//! interrupt ends with `live-interrupted`, which lists them.

use std::path::PathBuf;

use rigpack_proto::Identity;
use serde_json::Value;

use super::link::LinkOpener;
use super::rules::packet_size;
use super::session::{pump, pump_interruptible, SizedPacketLines, StreamLines};
use super::step::{owned_keys, owned_pairs, Core};
use super::{flow, Clock, DriverOptions, Interrupt, PackFns, PlannedSession};
use crate::error::DriverError;
use crate::report::LiveDetail;
use crate::transport::PacketOpener;

/// The values of a live get, in request order, with the identity they were read for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveValues {
    /// The expected identity of the radio.
    pub identity: Identity,
    /// The key and value of each item, in request order.
    pub values: Vec<(String, Value)>,
}

/// The plan of a live set that was not run: nothing was opened or sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePlan {
    /// The expected identity of the radio.
    pub identity: Identity,
    /// The keys and values to set, in request order.
    pub pairs: Vec<(String, Value)>,
    /// The sessions of a live set, in order: `backup`, `live-get`, `live-set`, `live-restore` (a model with live-set
    /// options, when a requested item is temporary), `live-read-back`, `live-link` (when a requested item is a link
    /// item).
    pub sessions: Vec<PlannedSession>,
    /// The live preconditions that are not met (`live flag`, `backup directory`).
    pub missing: Vec<&'static str>,
}

/// The result of a live set that was read back and compared.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSet {
    /// The expected identity (the backup's matched it).
    pub identity: Identity,
    /// The saved backup.
    pub backup: PathBuf,
    /// Its JSON sidecar.
    pub sidecar: PathBuf,
    /// The SHA-256 of the backup, hex.
    pub sha256: String,
    /// The live record with the old and the new values.
    pub record: PathBuf,
    /// The values before the set, in request order.
    pub old: Vec<(String, Value)>,
    /// The values read back after the set, in request order (equal to the request; for a model with live-set
    /// options, the items set and not put back with their requested values and the items put back with their old
    /// values).
    pub read_back: Vec<(String, Value)>,
}

/// What a live set did, with the per-item part of a model with live-set options (schema 0.3.16, P30): what became of
/// each requested item, the temporary items put back and the items not read back. The part is empty for a dry run and
/// for a model without options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveOutcome {
    /// The report.
    pub report: LiveReport,
    /// The per-item part.
    pub detail: LiveDetail,
}

/// What a live set did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveReport {
    /// A dry run.
    DryRun(LivePlan),
    /// A live set.
    Set(LiveSet),
}

/// The live get entry: the core's live get over the lines of `opener`.
pub(crate) fn get(
    pack: &PackFns,
    identity: &Identity,
    keys: &[&str],
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<LiveValues, DriverError> {
    let core = Core::new(flow::live_get(*pack, identity.clone(), owned_keys(keys)));
    pump(core, &mut StreamLines(opener), clock)
}

/// The live set entry: the core's live set over the lines of `opener`, in the rule order of the module.
pub(crate) fn set(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<LiveReport, DriverError> {
    let core = Core::new(flow::live_set(
        *pack,
        options.clone(),
        identity.clone(),
        owned_pairs(pairs),
    ));
    pump(core, &mut StreamLines(opener), clock).map(|o| o.report)
}

/// The live set entry with the caller's interrupt handle: the same flow, with a pump that turns a raised handle into
/// the core's interrupt event.
pub(crate) fn set_interruptible(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
    interrupt: &mut dyn Interrupt,
) -> Result<LiveOutcome, DriverError> {
    let core = Core::new(flow::live_set(
        *pack,
        options.clone(),
        identity.clone(),
        owned_pairs(pairs),
    ));
    pump_interruptible(core, &mut StreamLines(opener), clock, interrupt)
}

/// The packet lines of a live entry: the receive size of the pack's USB settings. A pack without them gets size 0
/// here; its flow refuses it (`pack`) at its rule, before any line opens.
fn packet_lines<'o>(pack: &PackFns, opener: &'o mut dyn PacketOpener) -> SizedPacketLines<'o> {
    SizedPacketLines {
        opener,
        receive: packet_size(pack.protocol).unwrap_or_default(),
    }
}

/// [`get`] over packet transports.
pub(crate) fn get_packets(
    pack: &PackFns,
    identity: &Identity,
    keys: &[&str],
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<LiveValues, DriverError> {
    let core = Core::new(flow::live_get_packets(
        *pack,
        identity.clone(),
        owned_keys(keys),
    ));
    pump(core, &mut packet_lines(pack, opener), clock)
}

/// [`set`] over packet transports.
pub(crate) fn set_packets(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<LiveReport, DriverError> {
    let core = Core::new(flow::live_set_packets(
        *pack,
        options.clone(),
        identity.clone(),
        owned_pairs(pairs),
    ));
    pump(core, &mut packet_lines(pack, opener), clock).map(|o| o.report)
}

/// [`set_interruptible`] over packet transports.
pub(crate) fn set_packets_interruptible(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
    interrupt: &mut dyn Interrupt,
) -> Result<LiveOutcome, DriverError> {
    let core = Core::new(flow::live_set_packets(
        *pack,
        options.clone(),
        identity.clone(),
        owned_pairs(pairs),
    ));
    pump_interruptible(core, &mut packet_lines(pack, opener), clock, interrupt)
}
