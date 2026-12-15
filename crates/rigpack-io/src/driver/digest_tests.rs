//! Unit tests of the plan digest definition (ADR 0044 S2).

use rigpack_proto::{
    BlockPlan, CompatKind, GatePath, Identity, KindParts, Marker, MarkerSource, OwnedMerge,
    OwnedRange, OwnedSet, PlannedCompat, PlannedPreserve, PlannedVariant, Span, WriteKind,
};
use rigpack_spec::ModelStatus;
use serde_json::json;

use super::digest::{canonical, digest_object, plan_digest, DIGEST_VERSION};
use super::rules::plan;
use super::{DryRunPlan, PlannedSecretView, PlannedSession};
use crate::operator::PlannedOperatorValue;

fn sample() -> DryRunPlan {
    let identity = Identity {
        model: "TOY-1".to_owned(),
        size: 64,
        firmware: "1.0".to_owned(),
    };
    let block_plan = BlockPlan {
        image_size: 64,
        read: Vec::new(),
        write: Vec::new(),
        partial_write: true,
        growth: None,
    };
    let mut p = plan(&block_plan, identity, 64, vec!["live flag"], false);
    p.image_sha256 = "ab".repeat(32);
    p
}

#[test]
fn canonical_sorts_keys_by_bytes_keeps_arrays_and_drops_whitespace() {
    let v = json!({"b": [3, 1, {"z": "é", "a": null}], "a": true, "B": 1.5});
    assert_eq!(
        canonical(&v),
        r#"{"B":1.5,"a":true,"b":[3,1,{"a":null,"z":"é"}]}"#
    );
}

#[test]
fn the_object_has_the_version_and_image_hash_and_leaves_out_kind_and_missing() {
    let o = digest_object(&sample());
    assert_eq!(o["digest_version"], json!(DIGEST_VERSION));
    assert_eq!(o["image_sha256"], json!("ab".repeat(32)));
    assert!(o.get("kind").is_none());
    assert!(o.get("missing").is_none());
    assert!(o.get("plan_digest").is_none());
    assert!(o.get("sessions").is_some());
}

#[test]
fn the_digest_is_lower_hex_stable_and_ignores_missing() {
    let p = sample();
    let d = plan_digest(&p);
    assert_eq!(d.len(), 64);
    assert!(d.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')));
    assert_eq!(d, plan_digest(&p.clone()));
    let mut no_missing = p.clone();
    no_missing.missing.clear();
    assert_eq!(d, plan_digest(&no_missing));
}

#[test]
fn every_planned_field_and_the_image_hash_change_the_digest() {
    let p = sample();
    let d = plan_digest(&p);
    let mut changes: Vec<DryRunPlan> = Vec::new();
    let mut c = p.clone();
    c.image_sha256 = "cd".repeat(32);
    changes.push(c);
    let mut c = p.clone();
    c.image_size += 1;
    changes.push(c);
    let mut c = p.clone();
    c.partial_write = !c.partial_write;
    changes.push(c);
    let mut c = p.clone();
    c.variant_confirmed = true;
    changes.push(c);
    let mut c = p.clone();
    c.allow_unverified = true;
    changes.push(c);
    let mut c = p.clone();
    c.allow_secret_change = true;
    changes.push(c);
    let mut c = p.clone();
    c.identity.model = "TOY-2".to_owned();
    changes.push(c);
    let mut c = p.clone();
    c.sessions[1].write_blocks += 1;
    changes.push(c);
    for c in changes {
        assert_ne!(plan_digest(&c), d);
    }
}

/// The plan digest of [`golden_plan`], computed outside this code base's digest functions.
///
/// Another value here means that the digest definition changed (the canonical form, the covered fields or the version).
/// Such a change needs a new digest version (`DIGEST_VERSION`, ADR 0044 S2). Do not update this literal without one.
const GOLDEN_DIGEST: &str = "5197827a1b59fd5d33cfc1c1f96f2dd2fcc4c3a554f9d66c0bb048b3e18910ac";

/// A fixed, made-up plan with every list filled, so the digest pins the form of each nested object too. It is written
/// out in full: a new plan field does not compile here until someone decides about the digest.
fn golden_plan() -> DryRunPlan {
    let session = |name, path, read_blocks, write_blocks| PlannedSession {
        name,
        path,
        read_blocks,
        write_blocks,
    };
    let range = |id: &str, start, length| OwnedRange {
        id: id.to_owned(),
        start,
        length,
    };
    let merge = |id: &str, start, mask: &[u8]| OwnedMerge {
        id: id.to_owned(),
        start,
        length: mask.len(),
        mask: mask.to_vec(),
    };
    DryRunPlan {
        identity: Identity {
            model: "TOY-1".to_owned(),
            size: 64,
            firmware: "1.0 \"é\"".to_owned(),
        },
        image_size: 64,
        sessions: vec![
            session("backup", GatePath::Read, 4, 0),
            session("write", GatePath::Write, 4, 3),
            session("read-back", GatePath::Read, 4, 0),
        ],
        missing: vec!["live flag"],
        partial_write: true,
        variants: vec![PlannedVariant {
            model: "TOY-2".to_owned(),
            fields: vec!["zone".to_owned(), "band".to_owned()],
        }],
        variant_confirmed: false,
        model_status: ModelStatus::Unverified,
        allow_unverified: true,
        compatibility: vec![
            PlannedCompat {
                radio: "TOY-3".to_owned(),
                kind: CompatKind::WriteAsIs,
                conversion: None,
            },
            PlannedCompat {
                radio: "TOY-4".to_owned(),
                kind: CompatKind::Convert,
                conversion: Some("toy-1-to-4".to_owned()),
            },
        ],
        preserve: PlannedPreserve {
            kind: Some(WriteKind::Clone),
            sets: vec![OwnedSet {
                id: "set-a".to_owned(),
                markers: vec![Marker {
                    source: MarkerSource::Radio,
                    field: "flag".to_owned(),
                    value: vec![0x0a, 0xff],
                    at: Some((2, 2)),
                }],
                ranges: vec![range("range-a", 8, 4)],
                merges: vec![merge("merge-a", 16, &[0xf0])],
            }],
            kind_parts: Some(KindParts {
                kind: WriteKind::Clone,
                ranges: vec![range("range-b", 24, 2)],
                merges: vec![merge("merge-b", 32, &[0x0f, 0x01])],
            }),
        },
        secret_views: vec![PlannedSecretView {
            key: "secret-a".to_owned(),
            ranges: vec![Span {
                offset: 40,
                size: 8,
            }],
        }],
        allow_secret_change: false,
        operator_values: vec![PlannedOperatorValue {
            key: "slot-a".to_owned(),
            kind: "uint",
            min: 0,
            max: u64::MAX,
            required: false,
            default: None,
            step: "step-a".to_owned(),
            rule: "rule-a".to_owned(),
            field: "field-a".to_owned(),
            supplied: Some(7),
        }],
        image_sha256: "0123456789abcdef".repeat(4),
    }
}

#[test]
fn the_digest_of_the_golden_plan_is_pinned() {
    assert_eq!(plan_digest(&golden_plan()), GOLDEN_DIGEST);
}

#[test]
fn one_changed_field_of_the_golden_plan_gives_another_digest() {
    let mut p = golden_plan();
    p.sessions[1].write_blocks = 2;
    assert_ne!(plan_digest(&p), GOLDEN_DIGEST);
    let mut p = golden_plan();
    p.operator_values[0].supplied = None;
    assert_ne!(plan_digest(&p), GOLDEN_DIGEST);
}
