//! The JSON forms of the driver's results (`spec/schema/machine_results.schema.json`, SPEC R3, R10).
//!
//! These functions only read the public fields of the driver's report types. They build no frame, open nothing and
//! change no gate or driver rule. Every value has a `kind`; the image bytes of a read are not in the JSON. A path is
//! a string, a digest is lower-case hex.

use std::path::Path;

use rigpack_proto::{
    CompatResult, EventDef, GeneratedEntry, Identity, OwnedMerge, OwnedRange, PlannedCompat,
    PlannedPreserve, PreserveRecord, Tolerance, WriteKind,
};
use serde_json::{json, Value};

use crate::driver::{
    DryRunPlan, LivePlan, LiveReport, LiveSet, LiveValues, PlannedSecretView, PlannedSession,
    ReadImage, Report, SecretGuardRecord, Unchanged, Written,
};
use crate::error::{DriverError, RadioEvent, RestoreError};

fn path(p: &Path) -> String {
    p.display().to_string()
}

fn identity(i: &Identity) -> Value {
    json!({"model": i.model, "firmware": i.firmware, "size": i.size})
}

fn pairs(p: &[(String, Value)]) -> Value {
    Value::Array(
        p.iter()
            .map(|(key, value)| json!({"key": key, "value": value}))
            .collect(),
    )
}

fn sessions(s: &[PlannedSession]) -> Value {
    Value::Array(
        s.iter()
            .map(|s| {
                json!({
                    "name": s.name,
                    "path": s.path.to_string(),
                    "read_blocks": s.read_blocks,
                    "write_blocks": s.write_blocks,
                })
            })
            .collect(),
    )
}

fn variants(p: &DryRunPlan) -> Value {
    Value::Array(
        p.variants
            .iter()
            .map(|v| json!({"model": v.model, "fields": v.fields}))
            .collect(),
    )
}

/// The JSON of the declared pairs of the image's model (schema 0.1.13, P45): each radio model with its outcome and
/// conversion key (null for write as is).
fn planned_compat(list: &[PlannedCompat]) -> Value {
    Value::Array(
        list.iter()
            .map(|c| {
                json!({
                    "radio": c.radio,
                    "outcome": c.kind.name(),
                    "conversion": c.conversion,
                })
            })
            .collect(),
    )
}

/// The JSON of how a write settled the model difference (schema 0.1.13, P45).
pub fn compatibility_json(c: &CompatResult) -> Value {
    json!({
        "image_model": c.image_model,
        "radio_model": c.radio_model,
        "outcome": c.kind.name(),
        "conversion": c.conversion,
    })
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn parts_plan(ranges: &[OwnedRange], merges: &[OwnedMerge]) -> (Value, Value) {
    (
        Value::Array(
            ranges
                .iter()
                .map(|r| json!({"id": r.id, "start": r.start, "length": r.length}))
                .collect(),
        ),
        Value::Array(
            merges
                .iter()
                .map(|m| {
                    json!({"id": m.id, "start": m.start, "length": m.length, "mask": hex_of(&m.mask)})
                })
                .collect(),
        ),
    )
}

/// The JSON of the radio-owned parts a dry run reports (schema 0.1.14, P44): the write kind of the run, the declared
/// sets in order with their markers and parts, and the parts the kind adds.
pub fn preserve_plan_json(p: &PlannedPreserve) -> Value {
    let sets: Vec<Value> = p
        .sets
        .iter()
        .map(|s| {
            let (ranges, merges) = parts_plan(&s.ranges, &s.merges);
            json!({
                "id": s.id,
                "markers": s.markers.iter().map(|m| json!({
                    "source": m.source().name(),
                    "field": m.field(),
                    "value": hex_of(m.value()),
                })).collect::<Vec<_>>(),
                "ranges": ranges,
                "merges": merges,
            })
        })
        .collect();
    let kind_parts = p.kind_parts.as_ref().map(|k| {
        let (ranges, merges) = parts_plan(&k.ranges, &k.merges);
        json!({"ranges": ranges, "merges": merges})
    });
    json!({
        "kind": p.kind.map(WriteKind::name),
        "sets": sets,
        "kind_parts": kind_parts,
    })
}

/// The JSON of what a write laid into the image (schema 0.1.14, P44): the chosen set, the write kind and each applied
/// part with its changed-byte count.
pub fn preserve_json(p: &PreserveRecord) -> Value {
    json!({
        "set": p.set,
        "kind": p.kind.map(WriteKind::name),
        "parts": p.parts.iter().map(|a| json!({
            "id": a.id,
            "kind": a.kind.name(),
            "start": a.start,
            "length": a.length,
            "changed": a.changed,
        })).collect::<Vec<_>>(),
    })
}

/// The JSON of a write dry-run plan without its digest: what a restore shows for its write step, and what
/// [`crate::plan_digest`] is computed over.
pub(crate) fn dry_run(p: &DryRunPlan) -> Value {
    json!({
        "kind": "dry-run",
        "identity": identity(&p.identity),
        "image_size": p.image_size,
        "sessions": sessions(&p.sessions),
        "missing": p.missing,
        "partial_write": p.partial_write,
        "variants": variants(p),
        "variant_confirmed": p.variant_confirmed,
        "model_status": p.model_status,
        "allow_unverified": p.allow_unverified,
        "compatibility": planned_compat(&p.compatibility),
        "preserve": preserve_plan_json(&p.preserve),
        "secret_views": secret_views_json(&p.secret_views),
        "allow_secret_change": p.allow_secret_change,
        "operator_values": planned_operator_values_json(&p.operator_values),
    })
}

/// The JSON of the dry run of a write: the plan with its `plan_digest` (ADR 0044 S2).
fn write_dry_run(p: &DryRunPlan) -> Value {
    let mut plan = dry_run(p);
    plan["plan_digest"] = json!(crate::plan_digest(p));
    plan
}

/// The JSON of the secret views a dry run lists (schema 0.1.15, P48): each view's key and its ranges.
fn secret_views_json(list: &[PlannedSecretView]) -> Value {
    Value::Array(
        list.iter()
            .map(|v| {
                json!({
                    "key": v.key,
                    "ranges": v.ranges.iter()
                        .map(|r| json!({"offset": r.offset, "size": r.size}))
                        .collect::<Vec<_>>(),
                })
            })
            .collect(),
    )
}

/// The JSON of the secret guard of a written report (schema 0.1.15, P48): whether it checked, the run's flag and the
/// differing views with their first differing range and region. Never a byte value.
pub fn secret_guard_json(g: &SecretGuardRecord) -> Value {
    json!({
        "checked": g.checked,
        "allow_secret_change": g.allow_secret_change,
        "differing": g.differing.iter().map(|d| json!({
            "key": d.key,
            "offset": d.offset,
            "size": d.size,
            "region": d.region,
        })).collect::<Vec<_>>(),
    })
}

/// The JSON of the read-back tolerance list (schema 0.3.13, P32): every declared mask and commit-rewritten range in
/// declaration order, with its count.
pub fn tolerance_json(list: &[Tolerance]) -> Value {
    Value::Array(
        list.iter()
            .map(|t| {
                json!({
                    "kind": t.kind.name(),
                    "key": t.key,
                    "offset": t.offset,
                    "size": t.size,
                    "count": t.count,
                })
            })
            .collect(),
    )
}

/// The JSON of the generated-value list (schema 0.3.14, P33): every declared entry in declaration order with its key,
/// kind, position and count. Never the value.
pub fn generated_json(list: &[GeneratedEntry]) -> Value {
    Value::Array(
        list.iter()
            .map(|g| {
                json!({
                    "key": g.key,
                    "kind": g.kind.name(),
                    "offset": g.offset,
                    "size": g.size,
                    "count": g.count,
                })
            })
            .collect(),
    )
}

/// The JSON of the operator value slots of a dry-run plan (schema 0.1.17, P52): every slot of the image's identity with
/// its type, range, required flag, default, step, rule and field, and the supplied value or null. Empty for an
/// identity without slots.
pub fn planned_operator_values_json(list: &[crate::operator::PlannedOperatorValue]) -> Value {
    Value::Array(
        list.iter()
            .map(|s| {
                json!({
                    "key": s.key,
                    "type": s.kind,
                    "min": s.min,
                    "max": s.max,
                    "required": s.required,
                    "default": s.default,
                    "step": s.step,
                    "rule": s.rule,
                    "field": s.field,
                    "value": s.supplied,
                })
            })
            .collect(),
    )
}

/// The JSON of the operator values a written run used (schema 0.1.17, P52): the slot key and the value.
pub fn used_operator_values_json(list: &[crate::operator::UsedOperatorValue]) -> Value {
    Value::Array(
        list.iter()
            .map(|u| json!({"key": u.key, "value": u.value}))
            .collect(),
    )
}

/// The JSON of the stored payload and plan of a written or unchanged report (schema 0.1.16, P49): the two files and
/// their SHA-256, the payload's size. Never the bytes.
pub fn stored_payload_json(s: &crate::driver::StoredPayload) -> Value {
    json!({
        "payload": path(&s.payload),
        "sha256": s.sha256,
        "size": s.size,
        "plan": path(&s.plan),
        "plan_sha256": s.plan_sha256,
    })
}

fn written(w: &Written) -> Value {
    json!({
        "kind": "written",
        "identity": identity(&w.identity),
        "backup": path(&w.backup),
        "sidecar": path(&w.sidecar),
        "sha256": w.sha256,
        "reconnect_attempts": w.reconnect_attempts,
        "blocks_written": w.blocks_written,
        "readback_tolerance": tolerance_json(&w.readback_tolerance),
        "generated": generated_json(&w.generated),
        "compatibility": compatibility_json(&w.compatibility),
        "preserve": preserve_json(&w.preserve),
        "secret_guard": secret_guard_json(&w.secret_guard),
        "stored_payload": stored_payload_json(&w.stored_payload),
        "operator_values": used_operator_values_json(&w.operator_values),
    })
}

fn unchanged(u: &Unchanged) -> Value {
    json!({
        "kind": "unchanged",
        "identity": identity(&u.identity),
        "backup": path(&u.backup),
        "sidecar": path(&u.sidecar),
        "sha256": u.sha256,
        "compatibility": compatibility_json(&u.compatibility),
        "preserve": preserve_json(&u.preserve),
        "stored_payload": stored_payload_json(&u.stored_payload),
    })
}

/// The JSON of unsolicited events (schema 0.1.20), in arrival order: session, id, time and the frame in hex. The
/// subscription warnings that travel in the same list ([`RadioEvent::warning`]) are not events.
pub fn events_json(events: &[RadioEvent]) -> Value {
    events_json_with(events, &[])
}

/// The decoded body of an event (schema 0.1.24, ADR 0040), information only: the entries of
/// [`rigpack_proto::decode_body`] against the definition of the event's id; none when the id has no definition with a
/// body or the frame is too short.
fn decoded_of(e: &RadioEvent, defs: &[EventDef]) -> Option<Vec<rigpack_proto::DecodedField>> {
    let def = defs.iter().find(|d| d.id == e.id)?;
    rigpack_proto::decode_body(def, &e.frame)
}

fn decoded_value_json(v: rigpack_proto::DecodedValue) -> Value {
    match v {
        rigpack_proto::DecodedValue::Flag(b) => json!(b),
        rigpack_proto::DecodedValue::Bits(n) => json!(n),
    }
}

/// [`events_json`] with the decoded bodies of the events whose id has a definition in `defs` (schema 0.1.24). With an
/// empty `defs` the output is the one of [`events_json`].
pub fn events_json_with(events: &[RadioEvent], defs: &[EventDef]) -> Value {
    Value::Array(
        events
            .iter()
            .filter(|e| e.warning.is_none())
            .map(|e| {
                let mut v = json!({
                    "session": e.session,
                    "id": e.id,
                    "at_ms": e.at_ms,
                    "hex": hex_of(&e.frame),
                });
                if let (Some(list), Some(o)) = (decoded_of(e, defs), v.as_object_mut()) {
                    let list: Vec<Value> = list
                        .iter()
                        .map(|f| {
                            json!({
                                "field": f.key,
                                "bits": f.bits,
                                "value": decoded_value_json(f.value),
                            })
                        })
                        .collect();
                    o.insert("decoded".to_string(), Value::Array(list));
                }
                v
            })
            .collect(),
    )
}

/// One text line per event and then one per subscription warning, for the text outputs; none when nothing arrived.
pub fn event_lines(events: &[RadioEvent]) -> Vec<String> {
    event_lines_with(events, &[])
}

/// [`event_lines`] with `; decoded: key=value, ...` appended to the line of an event that decodes against `defs`.
pub fn event_lines_with(events: &[RadioEvent], defs: &[EventDef]) -> Vec<String> {
    events
        .iter()
        .filter(|e| e.warning.is_none())
        .map(|e| {
            let mut text = format!(
                "event: session {} id {} at {} ms: {}",
                e.session,
                e.id,
                e.at_ms,
                hex_of(&e.frame)
            );
            if let Some(list) = decoded_of(e, defs) {
                let pairs: Vec<String> = list
                    .iter()
                    .map(|f| match f.value {
                        rigpack_proto::DecodedValue::Flag(b) => format!("{}={b}", f.key),
                        rigpack_proto::DecodedValue::Bits(n) => format!("{}={n}", f.key),
                    })
                    .collect();
                text.push_str("; decoded: ");
                text.push_str(&pairs.join(", "));
            }
            text
        })
        .chain(warning_lines(events))
        .collect()
}

/// The JSON of the subscription warnings of a read run (schema 0.1.22), in the order they happened; none when there
/// were none. No frame bytes.
pub fn subscription_warnings_json(events: &[RadioEvent]) -> Option<Value> {
    let list: Vec<Value> = events
        .iter()
        .filter_map(|e| {
            e.warning.map(|w| {
                json!({
                    "session": e.session,
                    "event": e.id,
                    "frame": w.frame.name(),
                    "outcome": w.outcome.name(),
                })
            })
        })
        .collect();
    (!list.is_empty()).then_some(Value::Array(list))
}

/// One text line per subscription warning; none when there were none.
fn warning_lines(events: &[RadioEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|e| {
            e.warning.map(|w| {
                format!(
                    "warning: session {} event {}: the {} frame was {}",
                    e.session,
                    e.id,
                    w.frame.name(),
                    w.outcome.name()
                )
            })
        })
        .collect()
}

fn with_events(mut v: Value, events: &[RadioEvent], defs: &[EventDef]) -> Value {
    if let Some(o) = v.as_object_mut() {
        o.insert("events".to_string(), events_json_with(events, defs));
        if let Some(w) = subscription_warnings_json(events) {
            o.insert("subscription_warnings".to_string(), w);
        }
    }
    v
}

/// The JSON form of the error of an identify, read, write or restore run: [`error_json`] with the `events` collected
/// before the failure (schema 0.1.20).
pub fn run_error_json(e: &DriverError, events: &[RadioEvent]) -> Value {
    run_error_json_with(e, events, &[])
}

/// [`run_error_json`] with the decoded event bodies of `defs`.
pub fn run_error_json_with(e: &DriverError, events: &[RadioEvent], defs: &[EventDef]) -> Value {
    with_events(error_json(e), events, defs)
}

/// The JSON form of a write report (`report` of the schema) with the run's `events`.
pub fn report_json(r: &Report, events: &[RadioEvent]) -> Value {
    report_json_with(r, events, &[])
}

/// [`report_json`] with the decoded event bodies of `defs`.
pub fn report_json_with(r: &Report, events: &[RadioEvent], defs: &[EventDef]) -> Value {
    with_events(report_value(r), events, defs)
}

fn report_value(r: &Report) -> Value {
    match r {
        Report::DryRun(p) => write_dry_run(p),
        Report::Written(w) => written(w),
        Report::Unchanged(u) => unchanged(u),
    }
}

/// The JSON form of a read (`read` of the schema). The image is not in it.
pub fn read_json(r: &ReadImage, events: &[RadioEvent]) -> Value {
    read_json_with(r, events, &[])
}

/// [`read_json`] with the decoded event bodies of `defs`.
pub fn read_json_with(r: &ReadImage, events: &[RadioEvent], defs: &[EventDef]) -> Value {
    let v = json!({
        "kind": "read",
        "identity": identity(&r.identity),
        "bytes": r.image.len(),
        "backup": path(&r.backup),
        "sidecar": path(&r.sidecar),
        "sha256": r.sha256,
    });
    with_events(v, events, defs)
}

/// The result of a diagnostic region read (schema 0.3.20, P40): the blob saved in the backup folder as a diagnostic
/// blob, never as an image backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiagnosticBlob {
    /// The identity the session expected.
    pub identity: Identity,
    /// The region number.
    pub region: u32,
    /// The blob bytes (not in the JSON).
    pub data: Vec<u8>,
    /// The saved blob file.
    pub file: std::path::PathBuf,
    /// Its JSON sidecar.
    pub sidecar: std::path::PathBuf,
    /// The SHA-256 of the blob, hex.
    pub sha256: String,
}

/// The result of a record read (schema 0.3.20, P46): nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecordBytes {
    /// The identity the session expected.
    pub identity: Identity,
    /// The record id.
    pub id: u32,
    /// The sub-selector.
    pub sub: u32,
    /// The record bytes.
    pub data: Vec<u8>,
    /// The SHA-256 of the record bytes, hex.
    pub sha256: String,
}

/// One entry of a radio's file list (schema 0.3.23, P42).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileItem {
    /// The index in the list.
    pub index: usize,
    /// The name.
    pub name: String,
    /// The size in bytes.
    pub size: usize,
}

/// The result of a file list (schema 0.3.23, P42): nothing is saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileList {
    /// The identity the session expected.
    pub identity: Identity,
    /// The entries, in list order.
    pub entries: Vec<FileItem>,
}

/// The result of a file export (schema 0.3.23, P42): the file is stored in the output folder under its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileExport {
    /// The identity the session expected.
    pub identity: Identity,
    /// The index in the list.
    pub index: usize,
    /// The name.
    pub name: String,
    /// The size in bytes.
    pub size: usize,
    /// The stored file.
    pub path: std::path::PathBuf,
    /// The SHA-256 of the file bytes, hex.
    pub sha256: String,
    /// Whether an identical file was already there and was not rewritten.
    pub already_present: bool,
}

/// The JSON form of a file list (`files` of the schema).
pub fn files_json(l: &FileList) -> Value {
    json!({
        "kind": "files",
        "identity": identity(&l.identity),
        "entries": l.entries.iter().map(|e| json!({"index": e.index, "name": e.name, "size": e.size})).collect::<Vec<_>>(),
    })
}

/// The JSON form of a file export (`file_export` of the schema). The file bytes are not in it.
pub fn file_export_json(x: &FileExport) -> Value {
    json!({
        "kind": "file-export",
        "identity": identity(&x.identity),
        "index": x.index,
        "name": x.name,
        "size": x.size,
        "path": path(&x.path),
        "sha256": x.sha256,
        "already_present": x.already_present,
    })
}

/// The JSON form of a diagnostic read (`diagnostic` of the schema). The blob is not in it.
pub fn diagnostic_json(d: &DiagnosticBlob) -> Value {
    json!({
        "kind": "diagnostic",
        "identity": identity(&d.identity),
        "region": d.region,
        "bytes": d.data.len(),
        "file": path(&d.file),
        "sidecar": path(&d.sidecar),
        "sha256": d.sha256,
    })
}

/// The JSON form of a record read (`record` of the schema).
pub fn record_json(r: &RecordBytes) -> Value {
    json!({
        "kind": "record",
        "identity": identity(&r.identity),
        "id": r.id,
        "sub": r.sub,
        "hex": crate::hex::encode(&r.data),
        "sha256": r.sha256,
    })
}

/// The JSON form of an identify result (`identify` of the schema). `firmware` is `""` and `size` is 0 where the pack
/// could not tell them.
pub fn identify_json(i: &Identity, events: &[RadioEvent]) -> Value {
    identify_json_with(i, events, &[])
}

/// [`identify_json`] with the decoded event bodies of `defs`.
pub fn identify_json_with(i: &Identity, events: &[RadioEvent], defs: &[EventDef]) -> Value {
    let v = json!({
        "kind": "identify",
        "identity": identity(i),
    });
    with_events(v, events, defs)
}

/// The JSON form of a live get (`live_get` of the schema).
pub fn live_values_json(v: &LiveValues) -> Value {
    json!({
        "kind": "live-get",
        "identity": identity(&v.identity),
        "values": pairs(&v.values),
    })
}

fn live_plan(p: &LivePlan) -> Value {
    json!({
        "kind": "live-dry-run",
        "identity": identity(&p.identity),
        "pairs": pairs(&p.pairs),
        "sessions": sessions(&p.sessions),
        "missing": p.missing,
    })
}

fn live_set(s: &LiveSet) -> Value {
    json!({
        "kind": "live-set",
        "identity": identity(&s.identity),
        "backup": path(&s.backup),
        "sidecar": path(&s.sidecar),
        "sha256": s.sha256,
        "record": path(&s.record),
        "old": pairs(&s.old),
        "read_back": pairs(&s.read_back),
    })
}

/// What became of one requested item of a live set of a model with live-set options (schema 0.3.16, P30).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LiveItemStatus {
    /// The item was set (the link item too: it is listed under `not_read_back`).
    Set,
    /// The requested value equals the old value as a JSON value: no frame was sent.
    Unchanged,
    /// The radio did not answer the item in the old-value read (refusal or timeout): no frame was sent.
    UnansweredInBackup,
    /// The radio refused the set.
    Refused,
}

impl LiveItemStatus {
    /// The name in the schema.
    pub fn name(self) -> &'static str {
        match self {
            LiveItemStatus::Set => "set",
            LiveItemStatus::Unchanged => "unchanged",
            LiveItemStatus::UnansweredInBackup => "unanswered-in-backup",
            LiveItemStatus::Refused => "refused",
        }
    }
}

/// The per-item part of the result of a live set of a model with live-set options: what became of each requested item
/// in request order, the temporary items put back with the value they were put back to, and the items that were set
/// but not read back (the link item). Only compile-time pack data decides which items are temporary or link items.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveDetail {
    /// The key and status of every requested item, in request order.
    pub items: Vec<(String, LiveItemStatus)>,
    /// The temporary items this session changed and restored, with their restored (old) values.
    pub restored: Vec<(String, Value)>,
    /// The keys that were set and are not in the read-back (the link item).
    pub not_read_back: Vec<String>,
}

/// The JSON of the per-item part: the `items`, `restored` and `not_read_back` members of a `live-set` result.
pub fn live_detail_json(d: &LiveDetail) -> Value {
    json!({
        "items": d.items.iter().map(|(key, status)| json!({"key": key, "status": status.name()})).collect::<Vec<_>>(),
        "restored": pairs(&d.restored),
        "not_read_back": d.not_read_back,
    })
}

/// The JSON form of a live set with its per-item part (schema 0.1.7): the members of [`live_report_json`] and those
/// of [`live_detail_json`].
pub fn live_set_detail_json(s: &LiveSet, d: &LiveDetail) -> Value {
    let mut v = live_set(s);
    if let (Some(o), Value::Object(extra)) = (v.as_object_mut(), live_detail_json(d)) {
        o.extend(extra);
    }
    v
}

/// The JSON form of a live report (`live_report` of the schema).
pub fn live_report_json(r: &LiveReport) -> Value {
    match r {
        LiveReport::DryRun(p) => live_plan(p),
        LiveReport::Set(s) => live_set(s),
    }
}

/// The JSON form of a driver error (`driver_error` of the schema): its stable code and its message.
///
/// The errors of a live set that ran restores (schema 0.1.7) carry more: `restored` (the temporary items put back, with
/// their values), `not_restored` (the items that were not) and `original_code` (the code of the error the restore
/// followed). A session that had entered the radio's mode carries `leave` (schema 0.1.11): `answered`, `unanswered`,
/// `unsent` or `refused`.
pub fn error_json(e: &DriverError) -> Value {
    let mut v = json!({"code": e.code(), "message": e.to_string()});
    if let Some(o) = v.as_object_mut() {
        if let Some(restored) = e.restored() {
            o.insert("restored".to_string(), pairs(restored));
        }
        if let Some(leave) = e.leave() {
            o.insert("leave".to_string(), json!(leave.name()));
        }
        if let DriverError::ModelAccessRefused { model, status, .. } = e {
            o.insert("model".to_string(), json!(model));
            o.insert("status".to_string(), json!(status));
        }
        if let DriverError::SecretDiffers {
            view,
            offset,
            size,
            region,
        } = e
        {
            o.insert("view".to_string(), json!(view));
            o.insert("offset".to_string(), json!(offset));
            o.insert("size".to_string(), json!(size));
            o.insert("region".to_string(), json!(region));
        }
        if let DriverError::LiveRestoreFailed {
            not_restored,
            original,
        } = e
        {
            o.insert("not_restored".to_string(), json!(not_restored));
            o.insert("original_code".to_string(), json!(original));
        }
    }
    v
}

/// The wait for the radio's restart (schema 0.3.17, P31): how many probes it took and the time waited on the clock.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RestartWait {
    /// The probe sessions that were opened, the answering one included.
    pub probes: u32,
    /// The time from the start of the wait to the answer, in milliseconds.
    pub waited_ms: u64,
}

/// The plan of a restore run without the live flag: the three steps in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestorePlan {
    /// The write step's own dry-run plan.
    pub write: DryRunPlan,
    /// The declared limit of the restart wait, in milliseconds.
    pub limit_ms: u64,
    /// The declared spacing of the probes, in milliseconds.
    pub poll_ms: u64,
    /// The live-set step's plan: the items in the order they would be set (the link item last).
    pub live_set: LivePlan,
    /// The items of the live-set step that are temporary (put back when it ends).
    pub temporary: Vec<String>,
}

/// What a finished restore run did: the result of each step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreDone {
    /// The write step's report.
    pub write: Report,
    /// The restart wait.
    pub restart: RestartWait,
    /// The live-set step's outcome with its per-item part.
    pub live_set: crate::driver::LiveOutcome,
}

/// The result of a restore run (schema 0.3.17, P31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreReport {
    /// A dry run.
    DryRun(Box<RestorePlan>),
    /// A live run, all three steps done.
    Done(Box<RestoreDone>),
}

/// The JSON form of a restore result (`restore` of the schema): the three steps in order, each with its own result.
/// `events` is the one list of the whole run; the write step's nested report has an empty one.
pub fn restore_json(r: &RestoreReport, events: &[RadioEvent]) -> Value {
    restore_json_with(r, events, &[])
}

/// [`restore_json`] with the decoded event bodies of `defs` in the top-level `events`.
pub fn restore_json_with(r: &RestoreReport, events: &[RadioEvent], defs: &[EventDef]) -> Value {
    let v = match r {
        RestoreReport::DryRun(p) => json!({
            "kind": "restore-dry-run",
            "steps": [
                {"step": "write", "plan": with_events(dry_run(&p.write), &[], &[])},
                {"step": "restart", "limit_ms": p.limit_ms, "poll_ms": p.poll_ms},
                {"step": "live-set", "plan": live_plan(&p.live_set), "temporary": p.temporary},
            ],
        }),
        RestoreReport::Done(d) => json!({
            "kind": "restore",
            "steps": [
                {"step": "write", "result": report_json(&d.write, &[])},
                {"step": "restart", "probes": d.restart.probes, "waited_ms": d.restart.waited_ms},
                {"step": "live-set", "result": match &d.live_set.report {
                    LiveReport::Set(s) => live_set_detail_json(s, &d.live_set.detail),
                    LiveReport::DryRun(p) => live_plan(p),
                }},
            ],
        }),
    };
    with_events(v, events, defs)
}

/// The JSON form of the error of a restore run: the driver error's members, the run's `events` and, when a step ran,
/// its name (`step`).
pub fn restore_error_json(e: &RestoreError, events: &[RadioEvent]) -> Value {
    restore_error_json_with(e, events, &[])
}

/// [`restore_error_json`] with the decoded event bodies of `defs`.
pub fn restore_error_json_with(
    e: &RestoreError,
    events: &[RadioEvent],
    defs: &[EventDef],
) -> Value {
    let mut v = run_error_json_with(&e.error, events, defs);
    if let (Some(o), Some(step)) = (v.as_object_mut(), e.step) {
        o.insert("step".to_string(), json!(step.name()));
    }
    v
}

/// The exit code of a driver error code, defined once for every front end: 2 for a generated value the caller did not
/// supply or that does not fit (`generated-source-missing`) or an operator value that is missing, invalid or unknown (`operator-value-*`), 3 for a read-back that differs, 4 for a
/// refusal (gate, model, variant confirmation, secret view difference, drift, firmware, size, policy, served bytes, image-size plan, a link item without its opt-in), 1 for every other code.
pub fn exit_of_code(code: &str) -> u8 {
    match code {
        "generated-source-missing"
        | "operator-value-missing"
        | "operator-value-invalid"
        | "operator-value-unknown"
        | "secret-missing"
        | "secret-invalid" => 2,
        "readback-mismatch" | "live-readback-mismatch" => 3,
        "gate-refused"
        | "model-mismatch"
        | "model-string-mismatch"
        | "model-conversion-failed"
        | "preserve-refused"
        | "clone-not-declared"
        | "secret-differs"
        | "plan-differs"
        | "variant-confirmation-required"
        | "model-unverified"
        | "model-unknown"
        | "model-write-not-allowed"
        | "model-read-not-allowed"
        | "drift-detected"
        | "firmware-mismatch"
        | "firmware-below-minimum"
        | "size-mismatch"
        | "policy-refused"
        | "served-bytes-differ"
        | "live-link-not-opted-in"
        | "backup-not-radio-read"
        | "restore-not-declared"
        | "file-change-refused"
        | "unlock-refused"
        | "image-size-plan" => 4,
        _ => 1,
    }
}

#[cfg(test)]
mod exit_tests {
    use super::exit_of_code;

    #[test]
    fn the_table_maps_every_code() {
        for c in ["readback-mismatch", "live-readback-mismatch"] {
            assert_eq!(exit_of_code(c), 3, "{c}");
        }
        for c in [
            "gate-refused",
            "model-mismatch",
            "model-string-mismatch",
            "model-conversion-failed",
            "preserve-refused",
            "clone-not-declared",
            "secret-differs",
            "variant-confirmation-required",
            "model-unverified",
            "model-unknown",
            "model-write-not-allowed",
            "model-read-not-allowed",
            "drift-detected",
            "firmware-mismatch",
            "firmware-below-minimum",
            "size-mismatch",
            "policy-refused",
            "served-bytes-differ",
            "live-link-not-opted-in",
            "backup-not-radio-read",
            "restore-not-declared",
            "unlock-refused",
            "image-size-plan",
        ] {
            assert_eq!(exit_of_code(c), 4, "{c}");
        }
        assert_eq!(exit_of_code("generated-source-missing"), 2);
        for c in [
            "operator-value-missing",
            "operator-value-invalid",
            "operator-value-unknown",
            "secret-missing",
            "secret-invalid",
        ] {
            assert_eq!(exit_of_code(c), 2, "{c}");
        }
        assert_eq!(exit_of_code("relock-failed"), 1);
        assert_eq!(exit_of_code("backup-dir-missing"), 1);
        assert_eq!(exit_of_code("live-interrupted"), 1);
        assert_eq!(exit_of_code("interrupted"), 1);
        assert_eq!(exit_of_code("live-restore-failed"), 1);
        assert_eq!(exit_of_code("restore-restart-timeout"), 1);
        assert_eq!(exit_of_code("something-unknown"), 1);
    }
}
