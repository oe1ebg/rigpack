//! The rules of the session core that need no step: the pack id, the identity checks, the plan, the bounds, the
//! declared rates, the backup names and the live checks (SPEC G3, R10). Every function here is pure: no file, no
//! clock, no transport. The session core ([`super::step`]) and its step machines ([`super::flow`],
//! [`super::exchange`]) call them; the pump never does.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::write_policy::{
    build_preserved, decide_compat, decide_model_access, AccessPath, CompatDecision, CompatRefusal,
    ModelTexts,
};
use rigpack_proto::{
    standing, BlockPlan, CompatResult, CompatSet, DriftCheck, GatePath, GeneratedValues, Identity,
    ItemResult, LiveSetOptions, Machine, Outcome, ProtoError, Protocol, ReadGrowth, ReadMode,
    Snapshot, SourceError, Span, Standing, VariantSet, VendorRequest,
};
use rigpack_proto::{PreserveRecord, WriteKind};
use rigpack_spec::{ModelStatus, Region};
use serde_json::{json, Value};

use super::{DryRunPlan, PackFns, PlannedSession};
use crate::error::DriverError;

/// A backup the kit saved: its two files and its SHA-256. Only the kit's backup save creates one (the session core,
/// after the pump confirmed that both files were stored and flushed).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedBackup {
    image: PathBuf,
    sidecar: PathBuf,
    sha256: String,
}

impl SavedBackup {
    /// The image file.
    pub fn image(&self) -> &Path {
        &self.image
    }

    /// The JSON sidecar.
    pub fn sidecar(&self) -> &Path {
        &self.sidecar
    }

    /// The SHA-256 of the backup, hex.
    pub fn sha256(&self) -> &str {
        &self.sha256
    }

    /// The parts, for the driver's results.
    pub(crate) fn into_parts(self) -> (PathBuf, PathBuf, String) {
        (self.image, self.sidecar, self.sha256)
    }
}

/// The two files of a backup save, named and filled: what the core asks the pump to store, in this order.
pub(crate) struct BackupFiles {
    pub(crate) image: PathBuf,
    pub(crate) image_bytes: Vec<u8>,
    pub(crate) sidecar: PathBuf,
    pub(crate) sidecar_bytes: Vec<u8>,
    pub(crate) sha256: String,
}

/// The saved backup, once the pump stored both files of a [`BackupFiles`].
pub(crate) fn saved_backup(image: PathBuf, sidecar: PathBuf, sha256: String) -> SavedBackup {
    SavedBackup {
        image,
        sidecar,
        sha256,
    }
}

/// Refuse a pack id that is not a lower-case dotted key: `[a-z0-9]+(\.[a-z0-9]+)*`.
pub(crate) fn check_id(id: &str) -> Result<(), DriverError> {
    let key = id.split('.').all(|part| {
        !part.is_empty() && part.bytes().all(|b| matches!(b, b'a'..=b'z' | b'0'..=b'9'))
    });
    if key {
        Ok(())
    } else {
        Err(DriverError::Pack(ProtoError::Spec {
            step: "id".to_string(),
            message: format!("the pack id {id:?} is not a lower-case dotted key"),
        }))
    }
}

/// The backup files of `backup`, a radio of `identity`, in `dir`, named with the pack id `pack_id`:
/// `<pack id>-<sha256>.img` and its JSON sidecar `<pack id>-<sha256>.json` (pack id, model, firmware, size, sha256,
/// rigpack version). An id that is not a lower-case dotted key is refused (`pack`).
pub(crate) fn backup_files(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    backup: &[u8],
) -> Result<BackupFiles, DriverError> {
    check_id(pack_id)?;
    let sha256 = sha256_hex(backup);
    let stem = format!("{pack_id}-{sha256}");
    let meta = json!({
        "pack": pack_id,
        "model": identity.model,
        "firmware": identity.firmware,
        "size": backup.len(),
        "sha256": sha256,
        "rigpack_version": env!("CARGO_PKG_VERSION"),
    });
    Ok(BackupFiles {
        image: dir.join(format!("{stem}.img")),
        image_bytes: backup.to_vec(),
        sidecar: dir.join(format!("{stem}.json")),
        sidecar_bytes: format!("{meta:#}\n").into_bytes(),
        sha256,
    })
}

/// What the plan of a live write records besides its payload (P49).
pub(crate) struct PlanFacts<'r> {
    pub(crate) identity: &'r Identity,
    pub(crate) backup_sha256: &'r str,
    pub(crate) kind: Option<WriteKind>,
    pub(crate) all_blocks: bool,
    /// The blocks the write session sends, in order; empty for an unchanged stop.
    pub(crate) blocks: &'r [rigpack_proto::Block],
    pub(crate) compatibility: &'r CompatResult,
    pub(crate) preserve: &'r PreserveRecord,
    pub(crate) secret_guard: &'r super::SecretGuardRecord,
    pub(crate) generated: &'r [rigpack_proto::GeneratedEntry],
    /// The checked operator values the write session fills in (P52); never part of the payload.
    pub(crate) operator_values: &'r rigpack_proto::OperatorValues,
}

/// The two files of a payload store (P49), named and filled, in the order the core asks the pump to store them.
pub(crate) struct PayloadFiles {
    pub(crate) payload: PathBuf,
    pub(crate) payload_bytes: Vec<u8>,
    pub(crate) plan: PathBuf,
    pub(crate) plan_bytes: Vec<u8>,
    pub(crate) stored: super::StoredPayload,
}

/// The payload and plan files of a live write in `dir`, named with the pack id `pack_id`: the payload
/// `<pack id>-payload-<sha256>.bin` holds `payload`, the exact image the write session is built with; the plan
/// `<pack id>-plan-<sha256 of the plan>.json` is deterministic UTF-8 JSON with no time stamp and no folder (the
/// payload is named by its file name only), so equal runs give equal plan files. Neither name ends in `.img`, and
/// neither can equal a backup or sidecar name. The pack id was checked by the backup save before.
pub(crate) fn payload_files(
    dir: &Path,
    pack_id: &str,
    payload: &[u8],
    facts: &PlanFacts<'_>,
) -> PayloadFiles {
    use crate::report::{
        compatibility_json, generated_json, preserve_json, secret_guard_json,
        used_operator_values_json,
    };
    let sha256 = sha256_hex(payload);
    let file = format!("{pack_id}-payload-{sha256}.bin");
    let doc = json!({
        "kind": "write-plan",
        "pack": pack_id,
        "identity": {
            "model": facts.identity.model,
            "firmware": facts.identity.firmware,
            "size": facts.identity.size,
        },
        "payload": {"file": file, "size": payload.len(), "sha256": sha256},
        "backup_sha256": facts.backup_sha256,
        "write_kind": facts.kind.map(WriteKind::name),
        "all_blocks": facts.all_blocks,
        "blocks": facts.blocks.iter().map(|b| json!({"offset": b.address, "size": b.length})).collect::<Vec<_>>(),
        "compatibility": compatibility_json(facts.compatibility),
        "preserve": preserve_json(facts.preserve),
        "secret_guard": secret_guard_json(facts.secret_guard),
        "generated": generated_json(facts.generated),
        "operator_values": used_operator_values_json(&crate::operator::used(facts.operator_values)),
        "rigpack_version": env!("CARGO_PKG_VERSION"),
    });
    let plan_bytes = format!("{doc:#}\n").into_bytes();
    let plan_sha256 = sha256_hex(&plan_bytes);
    let payload_path = dir.join(file);
    let plan = dir.join(format!("{pack_id}-plan-{plan_sha256}.json"));
    PayloadFiles {
        stored: super::StoredPayload {
            payload: payload_path.clone(),
            sha256,
            size: payload.len(),
            plan: plan.clone(),
            plan_sha256,
        },
        payload: payload_path,
        payload_bytes: payload.to_vec(),
        plan,
        plan_bytes,
    }
}

/// The files of a diagnostic blob (P40) of `region`, read from a radio of `identity`, in `dir`, named with the pack
/// id `pack_id`: `<pack id>-diagnostic-<region>-<sha256>.bin` and its JSON sidecar of the same stem (kind, pack,
/// model, firmware, region, size, sha256, rigpack version). The name never has the form of an image backup.
pub(crate) fn diagnostic_files(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    region: u32,
    blob: &[u8],
) -> BackupFiles {
    let sha256 = sha256_hex(blob);
    let stem = format!("{pack_id}-diagnostic-{region}-{sha256}");
    let meta = json!({
        "kind": "diagnostic",
        "pack": pack_id,
        "model": identity.model,
        "firmware": identity.firmware,
        "region": region,
        "size": blob.len(),
        "sha256": sha256,
        "rigpack_version": env!("CARGO_PKG_VERSION"),
    });
    BackupFiles {
        image: dir.join(format!("{stem}.bin")),
        image_bytes: blob.to_vec(),
        sidecar: dir.join(format!("{stem}.json")),
        sidecar_bytes: format!("{meta:#}\n").into_bytes(),
        sha256,
    }
}

/// A read the pack does not declare: `read-not-declared`.
fn not_declared(what: String) -> DriverError {
    DriverError::ReadNotDeclared(what)
}

/// `region` against the pack's diagnostic read declaration: a pack without one, or a region it does not declare, is
/// `read-not-declared`.
pub(crate) fn check_region(
    decl: Option<rigpack_proto::DiagnosticDecl>,
    region: u32,
) -> Result<(), DriverError> {
    let decl = decl.ok_or_else(|| not_declared("the pack has no diagnostic read".to_string()))?;
    decl.region(region)
        .map(drop)
        .ok_or_else(|| not_declared(format!("diagnostic region {region} is not declared")))
}

/// `id` and `sub` against the pack's record read declaration: a pack without one, an id it does not declare or a
/// sub-selector the id does not allow is `read-not-declared`.
pub(crate) fn check_record(
    decl: Option<rigpack_proto::RecordDecl>,
    id: u32,
    sub: u32,
) -> Result<(), DriverError> {
    let decl = decl.ok_or_else(|| not_declared("the pack has no record read".to_string()))?;
    let record = decl
        .record(id)
        .ok_or_else(|| not_declared(format!("record id {id} is not declared")))?;
    match record.sub_selectors.contains(&sub) {
        true => Ok(()),
        false => Err(not_declared(format!(
            "sub-selector {sub} of record id {id} is not declared"
        ))),
    }
}

/// The pack's file session declaration (schema 0.3.23, P42): a pack without one is `read-not-declared`.
pub(crate) fn check_files(decl: Option<rigpack_proto::FileDecl>) -> Result<(), DriverError> {
    decl.map(drop)
        .ok_or_else(|| not_declared("the pack has no file session".to_string()))
}

/// A radio file's name must be a plain file name before anything is stored under it: not empty, not `.` or `..`, and
/// without a path separator, a drive colon or a control character (`file-name-unsafe`).
pub(crate) fn check_file_name(name: &str) -> Result<(), DriverError> {
    let plain = !matches!(name, "" | "." | "..")
        && !name
            .chars()
            .any(|c| matches!(c, '/' | '\\' | ':') || c.is_control());
    match plain {
        true => Ok(()),
        false => Err(DriverError::FileNameUnsafe {
            name: name.to_string(),
        }),
    }
}

/// The entries of a file list's outcome, in list order (key: the index, value: the name and the size). Another
/// outcome is a `pack` error.
pub(crate) fn file_items(outcome: Outcome) -> Result<Vec<crate::report::FileItem>, DriverError> {
    let Outcome::Values(values) = outcome else {
        return Err(DriverError::Pack(ProtoError::Spec {
            step: rigpack_proto::file_session::REGION.to_string(),
            message: "the file list did not end with the entries".to_string(),
        }));
    };
    Ok(values
        .into_iter()
        .enumerate()
        .map(|(index, (_, v))| crate::report::FileItem {
            index,
            name: v["name"].as_str().unwrap_or_default().to_string(),
            size: v["size"].as_u64().unwrap_or_default() as usize,
        })
        .collect())
}

/// The live record of a live set: `<id>-live-<sha256 of the record>.json` in `dir` and its text.
pub(crate) fn live_record(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    backup_sha256: &str,
    old: &[(String, Value)],
    new: &[(String, Value)],
) -> (PathBuf, Vec<u8>) {
    let record = json!({
        "pack": pack_id,
        "model": identity.model,
        "firmware": identity.firmware,
        "backup_sha256": backup_sha256,
        "old": pairs_json(old),
        "new": pairs_json(new),
        "rigpack_version": env!("CARGO_PKG_VERSION"),
    });
    let text = format!("{record:#}\n");
    let path = dir.join(format!(
        "{pack_id}-live-{}.json",
        sha256_hex(text.as_bytes())
    ));
    (path, text.into_bytes())
}

/// The key and value pairs as JSON, in order.
fn pairs_json(pairs: &[(String, Value)]) -> Value {
    Value::Array(pairs.iter().map(|(k, v)| json!([k, v])).collect())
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

/// The `ble` settings of a GATT session: only the object the pack's `protocol` declares, never a caller's value.
pub(crate) fn gatt_settings(protocol: &str) -> Result<rigpack_proto::BleSettings, DriverError> {
    protocol_of(protocol)
        .and_then(|p| {
            p.ble().cloned().ok_or_else(|| ProtoError::Spec {
                step: "ble".to_string(),
                message: "a GATT session needs the pack's ble settings".to_string(),
            })
        })
        .map_err(DriverError::Pack)
}

/// The rates a `Configure` may set: the pack's `transport` rate, its `rate_search` candidates and its `rate_change`
/// rate, sorted.
pub(crate) fn declared_rates(protocol: &str) -> Result<Vec<u32>, DriverError> {
    protocol_of(protocol).map_err(DriverError::Pack).map(|p| {
        let mut rates: Vec<u32> = p
            .transport
            .map(|t| t.rate)
            .into_iter()
            .chain(p.rate_search.into_iter().flat_map(|s| s.rates))
            .chain(p.rate_change.map(|c| c.rate))
            .collect();
        rates.sort_unstable();
        rates.dedup();
        rates
    })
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
        variants: Vec::new(),
        variant_confirmed: false,
        model_status: rigpack_spec::ModelStatus::Unknown,
        allow_unverified: false,
        compatibility: Vec::new(),
        preserve: rigpack_proto::PlannedPreserve::default(),
        secret_views: Vec::new(),
        allow_secret_change: false,
        operator_values: Vec::new(),
        image_sha256: String::new(),
    }
}

/// The session name of a drift check (P32).
pub(crate) const DRIFT_CHECK: &str = "drift-check";

/// `sessions` of a dry-run plan with the read-path `drift-check` session after the backup when the model declares a
/// drift check (P32). Its read blocks are the read blocks of the plan that hold a byte of a declared range, read twice
/// (before and after the command); it writes none. Without a drift check the sessions are unchanged.
pub(crate) fn plan_drift(
    mut sessions: Vec<PlannedSession>,
    block_plan: &BlockPlan,
    check: Option<&DriftCheck>,
) -> Vec<PlannedSession> {
    if let Some(check) = check {
        let blocks = block_plan
            .read
            .iter()
            .filter(|b| {
                let block = Span {
                    offset: b.address as usize,
                    size: b.length,
                };
                check.ranges.iter().any(|s| {
                    s.offset < block.offset + block.size && block.offset < s.offset + s.size
                })
            })
            .count();
        sessions.insert(
            1,
            PlannedSession {
                name: DRIFT_CHECK,
                path: GatePath::Read,
                read_blocks: 2 * blocks,
                write_blocks: 0,
            },
        );
    }
    sessions
}

/// The verdict of a drift-check session (P32): its outcome is the image of the declared `ranges` read before the
/// command followed by the same ranges read after it. Equal halves pass; the first differing byte is
/// `drift-detected` with its image offset and both bytes. Another outcome, or an image of another length, is a `pack`
/// error.
pub(crate) fn drift_of(ranges: &[Span], outcome: Outcome) -> Result<(), DriverError> {
    let total: usize = ranges.iter().map(|s| s.size).sum();
    let bytes = match outcome {
        Outcome::Image(bytes) if bytes.len() == 2 * total => bytes,
        _ => {
            return Err(DriverError::Pack(ProtoError::Spec {
                step: DRIFT_CHECK.to_string(),
                message: format!(
                    "a drift-check machine ends with an image of {} bytes (the ranges twice)",
                    2 * total
                ),
            }))
        }
    };
    let (before, after) = bytes.split_at(total);
    match rigpack_proto::readback::first_drift(ranges, before, after) {
        None => Ok(()),
        Some(d) => Err(DriverError::DriftDetected {
            offset: d.offset,
            before: d.expected,
            after: d.read,
        }),
    }
}

/// Step 5 without a variant set: the backup's identity against the image's, every model difference a
/// `model-mismatch`.
#[cfg(test)]
pub(crate) fn check_identity(
    image: &Identity,
    backup: Option<Identity>,
    backup_len: usize,
) -> Result<(), DriverError> {
    check_identity_variants(&VariantSet::default(), false, image, backup, backup_len)
}

/// Step 5 with the pack's variant set (P34, ADR 0027) and no compatibility set: the backup's identity against the
/// image's, by [`model_decision`]. Every model difference but a declared variant pair is a `model-mismatch`.
pub(crate) fn check_identity_variants(
    variants: &VariantSet,
    confirmed: bool,
    image: &Identity,
    backup: Option<Identity>,
    backup_len: usize,
) -> Result<(), DriverError> {
    let radio = backup.ok_or(DriverError::BackupUnknown)?;
    model_decision(
        &CompatSet::default(),
        variants,
        confirmed,
        (image, &[]),
        (&radio, &[]),
        backup_len,
    )
    .map(drop)
}

/// The model decision of step 5 and the checks after it. The pure decision of the write policy
/// ([`rigpack_proto::write_policy::compat::decide`]) runs first: `model-string-mismatch` (a text at a declared position
/// that differs from its image's model), then equal models, a declared variant pair, a declared write-as-is or convert
/// pair in this direction, and `model-mismatch` for every other difference. Then `firmware-mismatch` and
/// `size-mismatch`, for a declared pair too. A variant pair without this write's confirmation ends with
/// `variant-confirmation-required` after them, so those refusals keep their codes. `image` and `radio` carry the texts
/// at the declared positions ([`CompatSet::texts`]).
pub(crate) fn model_decision(
    compat: &CompatSet,
    variants: &VariantSet,
    confirmed: bool,
    image: (&Identity, &[Vec<u8>]),
    radio: (&Identity, &[Vec<u8>]),
    backup_len: usize,
) -> Result<CompatDecision, DriverError> {
    let ((image, image_texts), (radio, radio_texts)) = (image, radio);
    let decision = decide_compat(
        compat,
        variants,
        ModelTexts {
            model: &image.model,
            texts: image_texts,
        },
        ModelTexts {
            model: &radio.model,
            texts: radio_texts,
        },
    )
    .map_err(|r| match r {
        CompatRefusal::ModelString {
            side,
            model,
            offset,
            size,
            text,
        } => DriverError::ModelStringMismatch {
            side,
            model,
            offset,
            size,
            text,
        },
        CompatRefusal::ModelMismatch { image, radio } => {
            DriverError::ModelMismatch { radio, image }
        }
    })?;
    let held = match &decision {
        CompatDecision::Variant(fields) if !confirmed => {
            Some(DriverError::VariantConfirmationRequired {
                radio: radio.model.clone(),
                image: image.model.clone(),
                fields: fields.clone(),
            })
        }
        _ => None,
    };
    if radio.firmware != image.firmware {
        return Err(DriverError::FirmwareMismatch {
            radio: radio.firmware.clone(),
            image: image.firmware.clone(),
        });
    }
    check_size(image, radio, backup_len)?;
    held.map_or(Ok(decision), Err)
}

/// Step 5 of a write (P34, P45): `backup-unknown`, then a backup firmware below the pack's `minimum`
/// (`firmware-below-minimum`), then [`model_decision`] with the pack's compatibility and variant sets and this write's
/// confirmation, over the texts of the image and of the backup at the declared positions. Returns the radio's identity
/// and the decision.
pub(crate) fn check_compat(
    compat: &CompatSet,
    variants: &VariantSet,
    confirmed: bool,
    minimum: Option<String>,
    image: (&Identity, &[u8]),
    backup: (Option<Identity>, &[u8]),
) -> Result<(Identity, CompatDecision), DriverError> {
    let radio = backup.0.ok_or(DriverError::BackupUnknown)?;
    check_minimum(minimum, &radio.firmware, false)?;
    let decision = model_decision(
        compat,
        variants,
        confirmed,
        (image.0, &compat.texts(image.1)),
        (&radio, &compat.texts(backup.1)),
        backup.1.len(),
    )?;
    Ok((radio, decision))
}

/// The image a write sends after the decision of step 5 (P45), with the report of the decision and the identity the
/// write runs under. Equal models and a variant pair keep the image and the image's identity. A write-as-is pair takes
/// the radio's own bytes at the declared model-string positions ([`CompatSet::transfer`]); every other byte is the
/// image. A convert pair runs the pack's [`super::PackFns::convert`] with exactly the declared rule and params over the
/// backup as template; a failed rule, or a result that does not identify as the radio's identity (model, firmware,
/// size), has another length or does not carry the radio's model at every declared position, is
/// `model-conversion-failed`. Both pairs run under the radio's identity.
pub(crate) fn compat_image(
    pack: &PackFns,
    decision: &CompatDecision,
    image_identity: &Identity,
    radio: Identity,
    image: Vec<u8>,
    backup: &[u8],
) -> Result<(Identity, Vec<u8>, CompatResult), DriverError> {
    let result = CompatResult {
        image_model: image_identity.model.clone(),
        radio_model: radio.model.clone(),
        kind: decision.kind(),
        conversion: decision.conversion().map(str::to_string),
    };
    let compat = (pack.compat)();
    match decision {
        CompatDecision::SameModel | CompatDecision::Variant(_) => {
            Ok((image_identity.clone(), image, result))
        }
        CompatDecision::WriteAsIs => Ok((radio, compat.transfer(&image, backup), result)),
        CompatDecision::Convert { conversion, params } => {
            let fail = |reason: String| DriverError::ModelConversionFailed {
                radio: radio.model.clone(),
                image: image_identity.model.clone(),
                conversion: conversion.clone(),
                reason,
            };
            let out = (pack.convert)(conversion, params, &image, backup)
                .map_err(|e| fail(e.to_string()))?;
            let got = (pack.identity)(&out);
            let texts_ok = compat
                .texts(&out)
                .iter()
                .all(|t| t.as_slice() == radio.model.as_bytes());
            match (got.as_ref() == Some(&radio)) & (out.len() == radio.size) & texts_ok {
                true => Ok((radio, out, result)),
                false => Err(fail(format!(
                    "the converted image of {} bytes identifies as {got:?}, not as the radio's {} {} of {} \
                     bytes with its model string",
                    out.len(),
                    radio.model,
                    radio.firmware,
                    radio.size
                ))),
            }
        }
    }
}

/// One row of the declaration check (R10.16): a section of the pack's `protocol.json` and the
/// [`rigpack_proto::DriverPack`] hook that returns it. `check` compares the hook's value with the section for the
/// run's identity, in both directions; `Err` holds what differs.
#[derive(Clone, Copy)]
pub(crate) struct DeclarationRow {
    /// The section of the protocol dictionary; the refusal names it.
    pub(crate) section: &'static str,
    /// The name of the `DriverPack` hook.
    pub(crate) hook: &'static str,
    /// The compare of the hook with the section, for an identity.
    pub(crate) check: fn(&PackFns, &Protocol, &Identity) -> Result<(), &'static str>,
}

/// What a row reports when the hook and the section differ.
const DIFFERS: &str = "a declared part differs or is missing on one side";

fn same<T: PartialEq>(hook: &T, dictionary: &T) -> Result<(), &'static str> {
    match hook == dictionary {
        true => Ok(()),
        false => Err(DIFFERS),
    }
}

/// `radio_owned`: the same sets, parts, masks, markers and write kinds (the resolved position left out,
/// [`rigpack_proto::RadioOwned::same_declaration`]), and every marker resolved against the pack's spec (R10.18).
pub(crate) fn same_radio_owned(
    hook: &rigpack_proto::RadioOwned,
    dictionary: &rigpack_proto::RadioOwned,
) -> Result<(), &'static str> {
    match (
        hook.same_declaration(dictionary),
        hook.is_resolved(),
    ) {
        (false, _) => Err(DIFFERS),
        (true, false) => Err(
            "a marker has no resolved position: the hook must return the declaration resolved against the \
             pack's spec (RadioOwned::resolve)",
        ),
        (true, true) => Ok(()),
    }
}

/// `readback`: every declaration but the layout the pack adds from its spec ([`rigpack_proto::Readback::same_declaration`]).
pub(crate) fn same_readback(
    hook: &rigpack_proto::Readback,
    dictionary: &rigpack_proto::Readback,
) -> Result<(), &'static str> {
    match hook.same_declaration(dictionary) {
        true => Ok(()),
        false => Err(DIFFERS),
    }
}

/// `request_write`: none on both sides, or the same declaration ([`rigpack_proto::RequestWrite::same_declaration`]).
pub(crate) fn same_request_write(
    hook: &Option<rigpack_proto::RequestWrite>,
    dictionary: &Option<rigpack_proto::RequestWrite>,
) -> Result<(), &'static str> {
    let equal = match (hook, dictionary) {
        (None, None) => true,
        (Some(a), Some(b)) => a.same_declaration(b),
        _ => false,
    };
    match equal {
        true => Ok(()),
        false => Err(DIFFERS),
    }
}

/// `operator_values`: the same slots in the same order ([`rigpack_proto::OperatorSlot::same_declaration`]).
pub(crate) fn same_operator_slots(
    hook: &[rigpack_proto::OperatorSlot],
    dictionary: &[rigpack_proto::OperatorSlot],
) -> Result<(), &'static str> {
    let equal = hook.len() == dictionary.len()
        && hook
            .iter()
            .zip(dictionary)
            .all(|(a, b)| a.same_declaration(b));
    match equal {
        true => Ok(()),
        false => Err(DIFFERS),
    }
}

/// `minimum_firmware`: none on both sides, or the same version.
pub(crate) fn same_minimum(
    hook: &Option<String>,
    dictionary: &Option<String>,
) -> Result<(), &'static str> {
    same(hook, dictionary)
}

/// `generated`: the same generated values in the same order, every part of each.
pub(crate) fn same_generated(
    hook: &GeneratedValues,
    dictionary: &GeneratedValues,
) -> Result<(), &'static str> {
    same(hook, dictionary)
}

/// `live_set`: the same temporary items and link items with their opt-ins.
pub(crate) fn same_live_set(
    hook: &LiveSetOptions,
    dictionary: &LiveSetOptions,
) -> Result<(), &'static str> {
    same(hook, dictionary)
}

/// `variant_set`: the same fields and pairs.
pub(crate) fn same_variants(
    hook: &VariantSet,
    dictionary: &VariantSet,
) -> Result<(), &'static str> {
    same(hook, dictionary)
}

/// `model_compatibility`: the same positions and pairs with their outcomes.
pub(crate) fn same_compat(hook: &CompatSet, dictionary: &CompatSet) -> Result<(), &'static str> {
    same(hook, dictionary)
}

/// `restore`: none on both sides, or the same key, items and restart bounds.
pub(crate) fn same_restore(
    hook: &Option<rigpack_proto::Restore>,
    dictionary: &Option<rigpack_proto::Restore>,
) -> Result<(), &'static str> {
    same(hook, dictionary)
}

/// `model_access`: the same `(read, write)` allowances of the model.
pub(crate) fn same_access(
    hook: &(bool, bool),
    dictionary: &(bool, bool),
) -> Result<(), &'static str> {
    same(hook, dictionary)
}

fn row_radio_owned(pack: &PackFns, p: &Protocol, _: &Identity) -> Result<(), &'static str> {
    same_radio_owned(&(pack.radio_owned)(), p.radio_owned())
}

fn row_minimum(pack: &PackFns, p: &Protocol, _: &Identity) -> Result<(), &'static str> {
    same_minimum(
        &(pack.minimum)(),
        &p.generations().minimum().map(str::to_string),
    )
}

fn row_readback(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    same_readback(&(pack.readback)(id), &p.readback().for_model(&id.model))
}

fn row_generated(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    same_generated(&(pack.generated)(id), &p.generated().for_model(&id.model))
}

fn row_request_write(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    same_request_write(
        &(pack.request_write)(id),
        &p.request_write().for_identity(id),
    )
}

fn row_operator_values(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    same_operator_slots(
        &(pack.operator_slots)(id),
        &p.operator_values().for_identity(id),
    )
}

fn row_live_set(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    same_live_set(
        &(pack.live_set_options)(id),
        &p.live_set().for_model(&id.model),
    )
}

fn row_variants(pack: &PackFns, p: &Protocol, _: &Identity) -> Result<(), &'static str> {
    same_variants(&(pack.variants)(), p.variants())
}

fn row_compat(pack: &PackFns, p: &Protocol, _: &Identity) -> Result<(), &'static str> {
    same_compat(&(pack.compat)(), p.compat())
}

fn row_restore(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    same_restore(&(pack.restore)(id), &p.restore().for_model(&id.model))
}

/// The rank of a model status: verified is better than unverified, unverified better than unknown.
fn status_rank(status: ModelStatus) -> u8 {
    match status {
        ModelStatus::Verified => 2,
        ModelStatus::Unverified => 1,
        ModelStatus::Unknown => 0,
    }
}

/// The reason of a `model_access` hook whose status is better than the version dictionary's (ADR 0056).
pub(crate) const BETTER_STATUS: &str =
    "the hook returns a better model status than the pack's version dictionary";

/// `model_access` status (ADR 0056): the hook's status may equal or be worse than the status of the pack's version
/// dictionary for the same model, never better. A worse status only makes the run stricter.
pub(crate) fn status_not_better(
    hook: ModelStatus,
    declared: ModelStatus,
) -> Result<(), &'static str> {
    match status_rank(hook) > status_rank(declared) {
        true => Err(BETTER_STATUS),
        false => Ok(()),
    }
}

// the allowances of the hook are compared with the protocol dictionary, its status with the version dictionary of the
// pack's embedded spec ([`DriverPack::spec`]): a better status is refused, an equal or worse one passes
fn row_model_access(pack: &PackFns, p: &Protocol, id: &Identity) -> Result<(), &'static str> {
    let access = (pack.model_access)(&id.model);
    same_access(
        &(access.read, access.write),
        &p.model_access().allowances(&id.model),
    )?;
    status_not_better(access.status, (pack.declared_status)(&id.model))
}

/// The rows of the declaration check, one per section of the protocol dictionary that a hook returns (R10.16).
pub(crate) const DECLARATION_ROWS: [DeclarationRow; 11] = [
    DeclarationRow {
        section: "radio_owned",
        hook: "radio_owned",
        check: row_radio_owned,
    },
    DeclarationRow {
        section: "minimum_firmware",
        hook: "minimum_firmware",
        check: row_minimum,
    },
    DeclarationRow {
        section: "readback",
        hook: "readback",
        check: row_readback,
    },
    DeclarationRow {
        section: "generated",
        hook: "generated",
        check: row_generated,
    },
    DeclarationRow {
        section: "request_write",
        hook: "request_write",
        check: row_request_write,
    },
    DeclarationRow {
        section: "operator_values",
        hook: "operator_slots",
        check: row_operator_values,
    },
    DeclarationRow {
        section: "live_set",
        hook: "live_set_options",
        check: row_live_set,
    },
    DeclarationRow {
        section: "variant_set",
        hook: "variants",
        check: row_variants,
    },
    DeclarationRow {
        section: "model_compatibility",
        hook: "compat",
        check: row_compat,
    },
    DeclarationRow {
        section: "restore",
        hook: "restore",
        check: row_restore,
    },
    DeclarationRow {
        section: "model_access",
        hook: "model_access",
        check: row_model_access,
    },
];

/// R10.16, R10.17, R10.18: every declaration hook of the pack ([`DECLARATION_ROWS`]) must return the declaration of
/// its section of the pack's `protocol.json` for `identity`, in both directions. A `protocol.json` that does not load,
/// or the first row that differs, is a `pack` error that names the section. The driver calls it before any line opens
/// (a write, a restore's write step and a live set, in a dry run too) and again before a backup is saved when the
/// radio's identity differs from the image's. Nothing turns it off: no option, binding, client, environment variable
/// or build switch.
pub(crate) fn check_declarations(pack: &PackFns, identity: &Identity) -> Result<(), DriverError> {
    let protocol = protocol_of(pack.protocol).map_err(DriverError::Pack)?;
    DECLARATION_ROWS.iter().try_for_each(|row| {
        (row.check)(pack, &protocol, identity).map_err(|reason| {
            DriverError::Pack(ProtoError::Spec {
                step: row.section.to_string(),
                message: format!(
                    "the pack's {}() hook does not return the {} declaration of its protocol.json for the model \
                     {} with firmware {:?} ({reason}); every write, restore and live set is refused",
                    row.hook, row.section, identity.model, identity.firmware
                ),
            })
        })
    })
}

/// The write kind of a run (P44): `clone` with the run's explicit `clone` option, which the pack's radio-owned
/// declaration must have an entry for (`clone-not-declared` otherwise, before any line opens); none without it.
pub(crate) fn write_kind(pack: &PackFns, clone: bool) -> Result<Option<WriteKind>, DriverError> {
    let kind = clone.then_some(WriteKind::Clone);
    match kind.filter(|k| (pack.radio_owned)().kind(*k).is_none()) {
        Some(k) => Err(DriverError::CloneNotDeclared { kind: k.name() }),
        None => Ok(kind),
    }
}

/// The image a write sends with the pack's radio-owned parts laid in from `backup` (P44,
/// [`rigpack_proto::write_policy::preserve::build`]), and the record of what was laid in. A part or marker that does
/// not fit is `preserve-refused`, naming it.
pub(crate) fn preserve_image(
    pack: &PackFns,
    image: &[u8],
    backup: &[u8],
    kind: Option<WriteKind>,
) -> Result<(Vec<u8>, PreserveRecord), DriverError> {
    build_preserved(image, backup, &(pack.radio_owned)(), kind).map_err(|r| {
        DriverError::PreserveRefused {
            item: r.item(),
            message: r.to_string(),
        }
    })
}

/// A firmware against the pack's declared `minimum`: a known firmware below it is `firmware-below-minimum`; a firmware
/// that is not known is refused the same way only when `unknown_refused` (a write image) and a minimum is declared.
/// Without a minimum nothing is refused.
pub(crate) fn check_minimum(
    minimum: Option<String>,
    firmware: &str,
    unknown_refused: bool,
) -> Result<(), DriverError> {
    let Some(minimum) = minimum else {
        return Ok(());
    };
    let refused = match standing(&minimum, firmware) {
        Standing::Below => true,
        Standing::Unknown => unknown_refused,
        Standing::AtOrAbove => false,
    };
    match refused {
        false => Ok(()),
        true => Err(DriverError::FirmwareBelowMinimum {
            firmware: match firmware.trim() {
                "" => "unknown".to_string(),
                known => known.to_string(),
            },
            minimum,
        }),
    }
}

/// Step 5 with the minimum: `backup-unknown`, then a backup firmware below the pack's `minimum`
/// (`firmware-below-minimum`), then the identity check without a variant or compatibility set: every model difference
/// is a `model-mismatch` (the live set).
pub(crate) fn check_backup(
    minimum: Option<String>,
    image: &Identity,
    backup: Option<Identity>,
    backup_len: usize,
) -> Result<(), DriverError> {
    let radio = backup.ok_or(DriverError::BackupUnknown)?;
    check_minimum(minimum, &radio.firmware, false)?;
    check_identity_variants(
        &VariantSet::default(),
        false,
        image,
        Some(radio),
        backup_len,
    )
}

/// The rule of a read mode, decided before anything is opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ReadRule {
    /// The plan read: the pack's read machine and identity, the plan's size.
    Plan,
    /// The radio-started read: the pack's radio-started machine, its identity and the plan's size.
    RadioStarted,
    /// The grown read: the pack's growing machine and grown identity; the size lies inside these limits.
    Grown(ReadGrowth),
    /// The prepared read (P41): the pack's prepared machine, its identity and the plan's size.
    Prepared,
    /// The prepared read with the announced size (R8.11): the pack's prepared machine and identity; the expected size
    /// lies inside the `min_size` and `max_size` that the pack's `prepared_read` declares, never a caller's size.
    PreparedAnnounced {
        /// The declared smallest size.
        min_size: usize,
        /// The declared largest size.
        max_size: usize,
    },
}

/// The rule of `mode` for the pack's `protocol.json`: a grown read needs its `block_plan.read_growth` (`pack`).
pub(crate) fn read_rule(protocol: &str, mode: ReadMode) -> Result<ReadRule, DriverError> {
    match mode {
        ReadMode::Plan => Ok(ReadRule::Plan),
        ReadMode::RadioStarted => Ok(ReadRule::RadioStarted),
        ReadMode::Prepared => Ok(ReadRule::Prepared),
        // the limits come only from the pack's own declaration (R8.11)
        ReadMode::PreparedAnnounced => protocol_of(protocol)
            .map_err(DriverError::Pack)?
            .prepared_read()
            .map(|d| ReadRule::PreparedAnnounced {
                min_size: d.min_size,
                max_size: d.max_size,
            })
            .ok_or_else(|| {
                DriverError::Pack(ProtoError::Spec {
                    step: "prepared_read".to_string(),
                    message: "a prepared-announced read needs the pack's prepared_read".to_string(),
                })
            }),
        ReadMode::Grown => block_plan_of(protocol)?
            .growth
            .map(ReadRule::Grown)
            .ok_or_else(|| {
                DriverError::Pack(ProtoError::Spec {
                    step: "read_growth".to_string(),
                    message: "a grown read needs the pack's block_plan.read_growth".to_string(),
                })
            }),
    }
}

impl ReadRule {
    /// The machine factory of the rule.
    pub(crate) fn factory(
        self,
        pack: &PackFns,
    ) -> fn(&Identity) -> Result<Box<dyn Machine>, ProtoError> {
        match self {
            ReadRule::Plan => pack.read,
            ReadRule::RadioStarted => pack.radio_started,
            ReadRule::Grown(_) => pack.growing,
            ReadRule::Prepared | ReadRule::PreparedAnnounced { .. } => pack.prepared,
        }
    }

    /// The identity of the `image` read and the identity it is checked against: the expected one; for a grown read
    /// the expected one with the image's length held inside the declared limits (a length outside them is a
    /// `size-mismatch` against the nearest limit); for a prepared-announced read the expected one with the size that
    /// the machine `announced`, or the nearest declared limit when the image's length lies outside the limits. The
    /// driver compares the image's length with that size itself (`size-mismatch`), whatever size the pack's identity
    /// reports. A prepared-announced read whose machine announced no size fails closed (`pack`, no backup).
    pub(crate) fn radio(
        self,
        pack: &PackFns,
        expected: &Identity,
        image: &[u8],
        announced: Option<usize>,
    ) -> Result<(Option<Identity>, Identity), DriverError> {
        Ok(match self {
            ReadRule::Grown(g) => (
                (pack.grown_identity)(image),
                Identity {
                    size: image.len().clamp(g.min_size, g.max_size),
                    ..expected.clone()
                },
            ),
            ReadRule::PreparedAnnounced { min_size, max_size } => {
                let announced = announced.ok_or_else(|| {
                    DriverError::Pack(ProtoError::Spec {
                        step: "prepared_read.size".to_string(),
                        message: "the prepared machine ended with an image but announced no size"
                            .to_string(),
                    })
                })?;
                let len = image.len();
                let size = if (min_size..=max_size).contains(&len) {
                    announced
                } else {
                    len.clamp(min_size, max_size)
                };
                // the caller's check_size compares the image's length (not only the identity's size) with `size`
                (
                    (pack.identity)(image),
                    Identity {
                        size,
                        ..expected.clone()
                    },
                )
            }
            ReadRule::Plan | ReadRule::RadioStarted | ReadRule::Prepared => {
                ((pack.identity)(image), expected.clone())
            }
        })
    }
}

/// The radio's model against the expected one.
pub(crate) fn check_model(expected: &Identity, radio: &Identity) -> Result<(), DriverError> {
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
pub(crate) fn check_size(
    expected: &Identity,
    radio: &Identity,
    len: usize,
) -> Result<(), DriverError> {
    match [len, radio.size].into_iter().find(|&s| s != expected.size) {
        Some(radio) => Err(DriverError::SizeMismatch {
            radio,
            image: expected.size,
        }),
        None => Ok(()),
    }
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

/// The write machine's backup against the saved one.
pub(crate) fn check_digest(saved: &str, backup: &[u8]) -> Result<(), DriverError> {
    let got = sha256_hex(backup);
    if got == saved {
        Ok(())
    } else {
        Err(DriverError::BackupDigest {
            saved: saved.to_string(),
            got,
        })
    }
}

/// The image of a read's outcome; another outcome has none.
pub(crate) fn image_of(outcome: Outcome) -> Vec<u8> {
    match outcome {
        Outcome::Image(image) => image,
        _ => Vec::new(),
    }
}

/// The identity of an identify's outcome; another outcome is a `pack` error.
pub(crate) fn identity_of(outcome: Outcome, name: &str) -> Result<Identity, DriverError> {
    match outcome {
        Outcome::Identity(identity) => Ok(identity),
        _ => Err(DriverError::Pack(ProtoError::Spec {
            step: name.to_string(),
            message: "the identify machine did not end with an identity".to_string(),
        })),
    }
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
pub(crate) fn values_of(
    outcome: Outcome,
    keys: &[String],
) -> Result<Vec<(String, Value)>, DriverError> {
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

/// The per-item results of a tolerant live machine (schema 0.3.16, P30), when they are those of exactly `keys` in order;
/// another outcome is `pack`.
pub(crate) fn items_of(
    outcome: Outcome,
    keys: &[String],
) -> Result<Vec<(String, ItemResult)>, DriverError> {
    let items = match outcome {
        Outcome::Items(items) => items,
        _ => Vec::new(),
    };
    let same = items.len() == keys.len() && items.iter().zip(keys).all(|((k, _), want)| k == want);
    if same {
        Ok(items)
    } else {
        Err(DriverError::Pack(ProtoError::Spec {
            step: "live".to_string(),
            message: format!(
                "the tolerant live machine did not return the results of {keys:?} in order"
            ),
        }))
    }
}

/// Refuse a requested link item whose declaration lacks the opt-in (`live-link-not-opted-in`, schema 0.3.16). Without
/// options nothing is refused.
pub(crate) fn check_link_opt_in(
    options: &LiveSetOptions,
    keys: &[String],
) -> Result<(), DriverError> {
    match keys
        .iter()
        .find(|k| options.link_item(k).is_some_and(|l| !l.opt_in))
    {
        Some(key) => Err(DriverError::LiveLinkNotOptedIn { key: key.clone() }),
        None => Ok(()),
    }
}

/// The image of a live write with the identity's generated values laid in (schema 0.3.14, P33), before the image
/// policy (rule 7). A model without declarations gets `image` back unchanged and needs no sources. A declared position
/// on a volatile range of `regions` is a pack error; missing sources, or a source value that does not fit its
/// declaration, are `generated-source-missing`. Pure: the caller took the sources once before.
pub(crate) fn overlay(
    decls: &GeneratedValues,
    sources: Option<&Snapshot>,
    regions: &[Region],
    image: Vec<u8>,
) -> Result<Vec<u8>, DriverError> {
    let Some(first) = decls.items().first() else {
        return Ok(image);
    };
    let volatile = rigpack_codec::volatile_spans(regions);
    if let Some(g) = decls.overlapping(|i| {
        volatile
            .iter()
            .any(|v| (v.offset..v.offset + v.size).contains(&i))
    }) {
        return Err(DriverError::Pack(ProtoError::Spec {
            step: "generated".to_string(),
            message: format!(
                "the generated value {:?} has a position on a volatile range",
                g.key
            ),
        }));
    }
    let Some(snap) = sources else {
        return Err(DriverError::GeneratedSourceMissing(SourceError {
            key: first.key.clone(),
            message: "no sources were supplied".to_string(),
        }));
    };
    decls
        .overlay(&image, snap)
        .map_err(DriverError::GeneratedSourceMissing)
}

/// The first value read back that is not the one set (`live-readback-mismatch`).
pub(crate) fn compare_live(
    new: &[(String, Value)],
    read: &[(String, Value)],
) -> Result<(), DriverError> {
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

/// The planned sessions of a live set. The backup reads the blocks of the pack's plan (none when it has no plan). With
/// live-set options (schema 0.3.16), `live-restore` follows `live-set` when a requested key is temporary, and
/// `live-link` comes last when one is a link item.
pub(crate) fn live_sessions(
    protocol: &str,
    options: &LiveSetOptions,
    keys: &[String],
) -> Vec<PlannedSession> {
    let read = block_plan_of(protocol).map_or(0, |p| p.read.len());
    let restore = keys.iter().any(|k| options.is_temporary(k));
    let link = keys.iter().any(|k| options.link_item(k).is_some());
    [
        Some(("backup", GatePath::Read, read)),
        Some(("live-get", GatePath::Read, 0)),
        Some(("live-set", GatePath::Write, 0)),
        restore.then_some(("live-restore", GatePath::Write, 0)),
        Some(("live-read-back", GatePath::Read, 0)),
        link.then_some(("live-link", GatePath::Write, 0)),
    ]
    .into_iter()
    .flatten()
    .map(|(name, path, read_blocks)| PlannedSession {
        name,
        path,
        read_blocks,
        write_blocks: 0,
    })
    .collect()
}

/// The live preconditions that are not met: the live flag, and a backup directory that is usable.
pub(crate) fn missing(live: bool, usable: bool) -> Vec<&'static str> {
    [
        (!live).then_some("live flag"),
        (!usable).then_some("backup directory"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The label of the missing explicit flag in a dry-run plan (P43): the image's model is not verified and the write
/// does not carry [`super::DriverOptions::allow_unverified`].
pub(crate) const MISSING_FLAG: &str = "allow-unverified flag";

/// The label of a model the pack does not list in a dry-run plan (P43): such a write is refused, flag or not.
pub(crate) const MISSING_MODEL: &str =
    "known model (an unknown model is never written, with or without allow-unverified)";

/// [`missing`] with the model-access precondition of a write (P43): the missing flag for an unverified model without
/// it, or the missing known model for an unknown one.
pub(crate) fn missing_access(
    mut missing: Vec<&'static str>,
    status: ModelStatus,
    allow_unverified: bool,
) -> Vec<&'static str> {
    match status {
        ModelStatus::Verified => {}
        ModelStatus::Unverified if allow_unverified => {}
        ModelStatus::Unverified => missing.push(MISSING_FLAG),
        ModelStatus::Unknown => missing.push(MISSING_MODEL),
    }
    missing
}

/// The model-access decision of `write_policy` (P43, ADR 0033 approval (c)) for `model` on `path` with this run's
/// explicit flag: the pack's compiled-in status and allowances, or `model-read-not-allowed`,
/// `model-write-not-allowed`, `model-unverified` or `model-unknown`.
pub(crate) fn check_access(
    pack: &PackFns,
    model: &str,
    path: AccessPath,
    allow_unverified: bool,
) -> Result<(), DriverError> {
    decide_model_access(model, (pack.model_access)(model), path, allow_unverified).map_err(|r| {
        DriverError::ModelAccessRefused {
            code: r.code,
            model: r.model,
            status: r.status,
            message: r.message,
        }
    })
}

/// Only the write allowance of `model`, whatever its status and the flag: the check of a write's image before any line
/// opens (`model-write-not-allowed`).
pub(crate) fn check_write_allowance(pack: &PackFns, model: &str) -> Result<(), DriverError> {
    match (pack.model_access)(model).write {
        true => Ok(()),
        // a forbidden allowance is refused whatever the status, so the flag cannot change the outcome here
        false => check_access(pack, model, AccessPath::Write, true),
    }
}

/// The vendor requests of a control, each admitted by `gate` on `path`, every one before any is performed: the gated
/// requests in order, or the refusal of the first one (`gate-refused`).
pub(crate) fn gate_requests(
    gate: &dyn super::exchange::PathGate,
    path: GatePath,
    requests: &[VendorRequest],
) -> Result<Vec<rigpack_proto::GatedVendorRequest>, DriverError> {
    requests
        .iter()
        .map(|r| {
            gate.vendor(r)
                .map_err(|refusal| DriverError::GateRefused { path, refusal })
        })
        .collect()
}
