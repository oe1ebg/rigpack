//! The plan digest of ADR 0044 S2: the one definition every shell reaches through the core.
//!
//! The digest is the lower-case hex SHA-256 of a canonical JSON object. The object holds:
//!
//! - `digest_version`: the integer 1, the version of this definition;
//! - `image_sha256`: the SHA-256 of the image handed to the write, before any generated-value overlay;
//! - every field of the write dry-run plan JSON except `kind`, `missing` and `plan_digest`: `identity`, `image_size`,
//!   `sessions` (with their gate paths and block counts), `partial_write`, `variants`, `variant_confirmed`,
//!   `model_status`, `allow_unverified`, `compatibility`, `preserve`, `secret_views`, `allow_secret_change` and
//!   `operator_values` with the supplied values.
//!
//! Canonical means: object keys sorted by byte order at every level, arrays in plan order, no whitespace, UTF-8;
//! strings and numbers are written as `serde_json` writes them. The digest never covers the live flag, the backup
//! folder, the port, the host name or adapter address, the reconnect settings, the generated-value sources or the
//! per-run secret: none of them is part of the plan, so a dry run without a backup folder gives the digest of the live
//! run.

use rigpack_codec::format::walker::sha256_hex;
use serde_json::{json, Value};

use super::DryRunPlan;

/// The version of the digest definition, part of the hashed object.
pub(crate) const DIGEST_VERSION: u64 = 1;

/// The plan digest of a write dry-run plan (ADR 0044 S2), 64 lower-case hex characters. See the module doc.
pub fn plan_digest(plan: &DryRunPlan) -> String {
    sha256_hex(canonical(&digest_object(plan)).as_bytes())
}

/// The object the digest is computed over: the plan JSON without `kind` and `missing`, with the version and the
/// image's SHA-256.
pub(crate) fn digest_object(plan: &DryRunPlan) -> Value {
    // the plan JSON is always an object, so indexing inserts the keys
    let mut object = crate::report::dry_run(plan);
    object["digest_version"] = json!(DIGEST_VERSION);
    object["image_sha256"] = json!(plan.image_sha256);
    let _ = object.as_object_mut().map(|map| {
        map.remove("kind");
        map.remove("missing");
        map.remove("plan_digest")
    });
    object
}

/// The canonical text of a JSON value: keys sorted by byte order at every level, arrays in order, no whitespace.
pub(crate) fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
            out.push('{');
            for (i, (key, v)) in entries.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(&Value::String(key.clone()).to_string());
                out.push(':');
                write(v, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (i, v) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write(v, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}
