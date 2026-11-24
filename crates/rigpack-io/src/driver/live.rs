//! Live get and live set through the driver (SPEC G3, R10, ADR 0017): the single items of a pack's protocol, on the
//! one session loop, behind the gate of [`super::pack_gate`].
//!
//! [`get`] reads live items on the read path: the pack id, the keys, the pack's live-get machine, one line, one
//! read-path session. It needs no live flag and no backup directory, builds no write-path gate and saves nothing.
//!
//! [`set`] keeps this rule order:
//!
//! 1. the pack id (`pack`);
//! 2. the keys: an empty request or a key twice is `live-keys`, before any machine factory and before anything is
//!    opened;
//! 3. the machine factories (a key the pack does not list or a value its hooks cannot encode is `pack`), then the dry
//!    run by default: without the live flag nothing is opened or sent ([`LiveReport::DryRun`]);
//! 4. the live flag and an existing backup directory (`backup-dir-missing`);
//! 5. the pre-flight gate: each pair on its own, its set machine started and its first action batch gated with the
//!    write-path gate, before any line opens (`gate-refused`); the gated frames are dropped and never reach a link;
//! 6. a full backup on its own read-path session, checked in the order `backup-unknown`, `model-mismatch`,
//!    `firmware-mismatch`, `size-mismatch`;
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

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::{GatePath, Identity, Outcome, ProtoError};
use serde_json::{json, Value};

use super::backup::{self, SavedBackup};
use super::link::LinkOpener;
use super::session::{self, SessionPath};
use super::{
    backup_dir, block_plan_of, check_identity, Clock, DriverOptions, PackFns, PlannedSession,
};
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

/// Refuse an empty request and a key that appears twice (`live-keys`).
pub(crate) fn check_keys<'a>(
    keys: impl ExactSizeIterator<Item = &'a str>,
) -> Result<(), DriverError> {
    if keys.len() == 0 {
        return Err(DriverError::LiveKeys(
            "the request names no key".to_string(),
        ));
    }
    let mut seen = BTreeSet::new();
    match keys.into_iter().find(|k| !seen.insert(*k)) {
        Some(key) => Err(DriverError::LiveKeys(format!(
            "the key {key:?} appears twice"
        ))),
        None => Ok(()),
    }
}

/// The values of a live-get outcome, when they are those of exactly `keys` in order; another outcome is `pack`.
fn values_of(outcome: Outcome, keys: &[&str]) -> Result<Vec<(String, Value)>, DriverError> {
    let values = match outcome {
        Outcome::Values(values) => values,
        _ => Vec::new(),
    };
    let same =
        values.len() == keys.len() && values.iter().zip(keys).all(|((k, _), want)| k == want);
    if same {
        Ok(values)
    } else {
        Err(DriverError::Pack(ProtoError::Spec {
            step: "live".to_string(),
            message: format!("the live get did not return the values of {keys:?} in order"),
        }))
    }
}

/// One read-path live-get session `name` of `keys` on a freshly opened line, with a fresh machine of the pack. The
/// machine is built before the line is opened.
fn get_session(
    pack: &PackFns,
    identity: &Identity,
    keys: &[&str],
    (opener, clock): (&mut dyn LinkOpener, &mut dyn Clock),
    name: &'static str,
) -> Result<Vec<(String, Value)>, DriverError> {
    (pack.live_get)(identity, keys)
        .map_err(DriverError::Pack)
        .and_then(|machine| {
            opener
                .open_link()
                .map_err(DriverError::Io)
                .map(|link| (machine, link))
        })
        .and_then(|(mut machine, mut link)| {
            let path = SessionPath::Read;
            session::run(pack, name, path, identity, &mut *machine, &mut *link, clock)
        })
        .and_then(session::failed(name))
        .and_then(|outcome| values_of(outcome, keys))
}

/// The live get entry: the id, the keys, the factory, one line, one read-path session.
pub(crate) fn get(
    pack: &PackFns,
    identity: &Identity,
    keys: &[&str],
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<LiveValues, DriverError> {
    backup::check_id(pack.id)?;
    check_keys(keys.iter().copied())?;
    get_session(pack, identity, keys, (opener, clock), "live-get").map(|values| LiveValues {
        identity: identity.clone(),
        values,
    })
}

/// The planned sessions of a live set. The backup reads the blocks of the pack's plan (none when it has no plan).
fn sessions(pack: &PackFns) -> Vec<PlannedSession> {
    let read = block_plan_of(pack.protocol).map_or(0, |p| p.read.len());
    [
        ("backup", GatePath::Read, read),
        ("live-get", GatePath::Read, 0),
        ("live-set", GatePath::Write, 0),
        ("live-read-back", GatePath::Read, 0),
    ]
    .into_iter()
    .map(|(name, path, read_blocks)| PlannedSession {
        name,
        path,
        read_blocks,
        write_blocks: 0,
    })
    .collect()
}

/// Step 5: every pair on its own, its set machine started and its first batch gated on the write path. The gated
/// frames are dropped here.
fn preflight(
    pack: &PackFns,
    identity: &Identity,
    pairs: &[(&str, Value)],
) -> Result<(), DriverError> {
    (pack.gate)(GatePath::Write, identity, &[])
        .map_err(DriverError::Pack)
        .and_then(|gate| {
            pairs.iter().try_for_each(|pair| {
                (pack.live_set)(identity, std::slice::from_ref(pair))
                    .map_err(DriverError::Pack)
                    .and_then(|mut machine| {
                        gate.actions(machine.start(0)).map(drop).map_err(|refusal| {
                            DriverError::GateRefused {
                                path: GatePath::Write,
                                refusal,
                            }
                        })
                    })
            })
        })
}

/// The key and value pairs as JSON, in order.
fn pairs_json(pairs: &[(String, Value)]) -> Value {
    Value::Array(pairs.iter().map(|(k, v)| json!([k, v])).collect())
}

/// Step 9: the live record, named with its own SHA-256, written and flushed under the store rules.
fn save_record(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    saved: &SavedBackup,
    old: &[(String, Value)],
    new: &[(String, Value)],
) -> Result<PathBuf, DriverError> {
    let record = json!({
        "pack": pack_id,
        "model": identity.model,
        "firmware": identity.firmware,
        "backup_sha256": saved.sha256(),
        "old": pairs_json(old),
        "new": pairs_json(new),
        "rigpack_version": env!("CARGO_PKG_VERSION"),
    });
    let text = format!("{record:#}\n");
    let path = dir.join(format!(
        "{pack_id}-live-{}.json",
        sha256_hex(text.as_bytes())
    ));
    backup::store(&path, text.as_bytes()).map(|()| path)
}

/// The first value read back that is not the one set (`live-readback-mismatch`).
fn compare(new: &[(String, Value)], read: &[(String, Value)]) -> Result<(), DriverError> {
    match new
        .iter()
        .zip(read)
        .find(|((_, want), (_, got))| want != got)
    {
        Some(((key, expected), (_, read))) => Err(DriverError::LiveReadbackMismatch {
            key: key.clone(),
            expected: expected.clone(),
            read: read.clone(),
        }),
        None => Ok(()),
    }
}

/// Steps 6 and 7: the full backup on a freshly opened read-path line, its identity checked, then saved.
fn backup_session(
    pack: &PackFns,
    identity: &Identity,
    dir: &Path,
    (opener, clock): (&mut dyn LinkOpener, &mut dyn Clock),
) -> Result<SavedBackup, DriverError> {
    opener
        .open_link()
        .map_err(DriverError::Io)
        .and_then(|mut link| session::read(pack, identity, &mut *link, clock, "backup"))
        .and_then(|image| {
            check_identity(identity, (pack.identity)(&image), image.len())
                .and_then(|()| backup::save(dir, pack.id, identity, &image))
        })
}

/// Step 10: the set on one write-path session with the saved backup, on a freshly opened line. The machine is built
/// before the line is opened.
fn set_session(
    pack: &PackFns,
    identity: &Identity,
    pairs: &[(&str, Value)],
    saved: &SavedBackup,
    (opener, clock): (&mut dyn LinkOpener, &mut dyn Clock),
) -> Result<(), DriverError> {
    (pack.live_set)(identity, pairs)
        .map_err(DriverError::Pack)
        .and_then(|machine| {
            opener
                .open_link()
                .map_err(DriverError::Io)
                .map(|link| (machine, link))
        })
        .and_then(|(mut machine, mut link)| {
            let path = SessionPath::Write(saved);
            session::run(
                pack,
                "live-set",
                path,
                identity,
                &mut *machine,
                &mut *link,
                clock,
            )
        })
        .and_then(session::failed("live-set"))
        .map(drop)
}

/// The live set entry, in the rule order of the module.
pub(crate) fn set(
    pack: &PackFns,
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
) -> Result<LiveReport, DriverError> {
    backup::check_id(pack.id)?;
    check_keys(pairs.iter().map(|(k, _)| *k))?;
    let keys: Vec<&str> = pairs.iter().map(|(k, _)| *k).collect();
    (pack.live_set)(identity, pairs)
        .and_then(|_| (pack.live_get)(identity, &keys))
        .map_err(DriverError::Pack)?;
    let new: Vec<(String, Value)> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect();
    if !options.live {
        let dir = options.backup_dir.as_deref().filter(|d| d.is_dir());
        let missing = ["live flag"]
            .into_iter()
            .chain(dir.is_none().then_some("backup directory"))
            .collect();
        return Ok(LiveReport::DryRun(LivePlan {
            identity: identity.clone(),
            pairs: new,
            sessions: sessions(pack),
            missing,
        }));
    }
    let dir = backup_dir(options)?;
    preflight(pack, identity, pairs)?;
    let saved = backup_session(pack, identity, dir, (&mut *opener, &mut *clock))?;
    let old = get_session(
        pack,
        identity,
        &keys,
        (&mut *opener, &mut *clock),
        "live-get",
    )?;
    let record = save_record(dir, pack.id, identity, &saved, &old, &new)?;
    set_session(pack, identity, pairs, &saved, (&mut *opener, &mut *clock))?;
    let read_back = get_session(pack, identity, &keys, (opener, clock), "live-read-back")?;
    compare(&new, &read_back)?;
    let (backup, sidecar, sha256) = saved.into_parts();
    Ok(LiveReport::Set(LiveSet {
        identity: identity.clone(),
        backup,
        sidecar,
        sha256,
        record,
        old,
        read_back,
    }))
}
