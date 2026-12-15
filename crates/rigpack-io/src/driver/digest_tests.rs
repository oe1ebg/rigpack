//! Unit tests of the plan digest definition (ADR 0044 S2).

use rigpack_proto::{BlockPlan, Identity};
use serde_json::json;

use super::digest::{canonical, digest_object, plan_digest, DIGEST_VERSION};
use super::rules::plan;
use super::DryRunPlan;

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
