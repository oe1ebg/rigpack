//! The JSON forms of the driver's results (`spec/schema/machine_results.schema.json`, SPEC R3, R10).
//!
//! These functions only read the public fields of the driver's report types. They build no frame, open nothing and
//! change no gate or driver rule. Every value has a `kind`; the image bytes of a read are not in the JSON. A path is
//! a string, a digest is lower-case hex.

use std::path::Path;

use rigpack_proto::{GeneratedEntry, Identity, Tolerance};
use serde_json::{json, Value};

use crate::driver::{
    DryRunPlan, LivePlan, LiveReport, LiveSet, LiveValues, PlannedSession, ReadImage, Report,
    Unchanged, Written,
};
use crate::error::DriverError;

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

fn dry_run(p: &DryRunPlan) -> Value {
    json!({
        "kind": "dry-run",
        "identity": identity(&p.identity),
        "image_size": p.image_size,
        "sessions": sessions(&p.sessions),
        "missing": p.missing,
        "partial_write": p.partial_write,
        "variants": variants(p),
        "variant_confirmed": p.variant_confirmed,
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
    })
}

fn unchanged(u: &Unchanged) -> Value {
    json!({
        "kind": "unchanged",
        "identity": identity(&u.identity),
        "backup": path(&u.backup),
        "sidecar": path(&u.sidecar),
        "sha256": u.sha256,
    })
}

/// The JSON form of a write report (`report` of the schema).
pub fn report_json(r: &Report) -> Value {
    match r {
        Report::DryRun(p) => dry_run(p),
        Report::Written(w) => written(w),
        Report::Unchanged(u) => unchanged(u),
    }
}

/// The JSON form of a read (`read` of the schema). The image is not in it.
pub fn read_json(r: &ReadImage) -> Value {
    json!({
        "kind": "read",
        "identity": identity(&r.identity),
        "bytes": r.image.len(),
        "backup": path(&r.backup),
        "sidecar": path(&r.sidecar),
        "sha256": r.sha256,
    })
}

/// The JSON form of an identify result (`identify` of the schema). `firmware` is `""` and `size` is 0 where the pack
/// could not tell them.
pub fn identify_json(i: &Identity) -> Value {
    json!({
        "kind": "identify",
        "identity": identity(i),
    })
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

/// The JSON form of a live report (`live_report` of the schema).
pub fn live_report_json(r: &LiveReport) -> Value {
    match r {
        LiveReport::DryRun(p) => live_plan(p),
        LiveReport::Set(s) => live_set(s),
    }
}

/// The JSON form of a driver error (`driver_error` of the schema): its stable code and its message.
pub fn error_json(e: &DriverError) -> Value {
    json!({"code": e.code(), "message": e.to_string()})
}

/// The exit code of a driver error code, defined once for every front end: 2 for a generated value the caller did not
/// supply or that does not fit (`generated-source-missing`), 3 for a read-back that differs, 4 for a
/// refusal (gate, model, variant confirmation, drift, firmware, size, policy, served bytes, image-size plan), 1 for every other code.
pub fn exit_of_code(code: &str) -> u8 {
    match code {
        "generated-source-missing" => 2,
        "readback-mismatch" | "live-readback-mismatch" => 3,
        "gate-refused"
        | "model-mismatch"
        | "variant-confirmation-required"
        | "drift-detected"
        | "firmware-mismatch"
        | "firmware-below-minimum"
        | "size-mismatch"
        | "policy-refused"
        | "served-bytes-differ"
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
            "variant-confirmation-required",
            "drift-detected",
            "firmware-mismatch",
            "firmware-below-minimum",
            "size-mismatch",
            "policy-refused",
            "served-bytes-differ",
            "image-size-plan",
        ] {
            assert_eq!(exit_of_code(c), 4, "{c}");
        }
        assert_eq!(exit_of_code("generated-source-missing"), 2);
        assert_eq!(exit_of_code("backup-dir-missing"), 1);
        assert_eq!(exit_of_code("something-unknown"), 1);
    }
}
