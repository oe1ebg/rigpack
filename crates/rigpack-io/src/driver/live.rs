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
//! 4. the live flag and an existing backup directory (`backup-dir-missing`);
//! 5. the pre-flight gate: each pair on its own, its set machine started and its first action batch gated with the
//!    write-path gate, before any line opens (`gate-refused`); the gated frames are dropped and never reach a link;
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
//! Each session opens its line once through the opener; nothing is retried, reconnected, reopened or sent again. A set
//! that fails after its first item leaves the earlier items set; the live record holds their old values.

use std::path::PathBuf;

use rigpack_proto::Identity;
use serde_json::Value;

use super::link::LinkOpener;
use super::session::{pump, StreamLines};
use super::step::{owned_keys, owned_pairs, Core};
use super::{flow, Clock, DriverOptions, PackFns, PlannedSession};
use crate::error::DriverError;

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
    /// The sessions of a live set, in order: `backup`, `live-get`, `live-set`, `live-read-back`.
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
    /// The values read back after the set, in request order (equal to the request).
    pub read_back: Vec<(String, Value)>,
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
    pump(core, &mut StreamLines(opener), clock)
}
