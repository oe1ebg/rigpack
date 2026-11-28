//! The read-back declarations (schema 0.3.13, capability P32): the loader refusals and the compare.

use serde_json::{json, Value};

use crate::readback::{compare, first_drift, gather, Difference, Readback, Span, ToleranceKind};
use crate::testkit::demo_json;
use crate::{ProtoError, Protocol};

fn mark(mut v: Value) -> Value {
    v["evidence"] = json!("?");
    v["source"] = json!(["capture"]);
    v["doc"] = json!("Made up.");
    v
}

fn base() -> Value {
    json!({
        "masks": [mark(json!({"key": "m1", "models": ["M1"], "offset": 4, "mask": [15, 128]}))],
        "rewritten": [
            mark(json!({"key": "r1", "models": ["M1", "M2"], "offset": 10, "size": 4})),
            mark(json!({"key": "r2", "models": ["M1"], "offset": 20, "size": 2})),
        ],
        "secret_views": [mark(json!({
            "key": "s1", "models": ["M1"], "ranges": [{"offset": 30, "size": 4}], "fill": 255,
            "opt_in": "diag", "entries": ["r_ident"]
        }))],
        "drift_checks": [mark(json!({
            "key": "d1", "models": ["M1"], "ranges": [{"offset": 0, "size": 2}],
            "opt_in": "diag", "entry": "r_ident"
        }))],
    })
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.13");
    v["readback"] = base();
    edit(&mut v["readback"]);
    Protocol::from_value(&v)
}

fn refused(r: Result<Protocol, ProtoError>, text: &str) {
    let e = r.err().unwrap_or_else(|| panic!("{text}: loaded"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message } if step == "readback" && message.contains(text)),
        "{text}: {e}"
    );
}

#[test]
fn a_dictionary_without_the_section_declares_nothing() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.12");
    let p = Protocol::from_value(&v).unwrap();
    assert!(p.readback().is_empty());
    assert!(p.readback().for_model("M1").is_empty());
}

#[test]
fn a_declared_section_loads_scoped_by_model() {
    let p = with(|_| {}).unwrap();
    let m1 = p.readback().for_model("M1");
    assert_eq!(m1.masks().len(), 1);
    assert_eq!(m1.rewritten().len(), 2);
    assert_eq!(m1.secret_view().unwrap().fill, 255);
    assert_eq!(m1.drift_check().unwrap().entry, "r_ident");
    let m2 = p.readback().for_model("M2");
    assert_eq!(m2.rewritten().len(), 1);
    assert!(m2.masks().is_empty() && m2.secret_view().is_none() && m2.drift_check().is_none());
    assert!(p.readback().for_model("M9").is_empty());
    assert_eq!(p.readback().models(), ["M1", "M2"]);
}

#[test]
fn the_loader_refuses_a_duplicate_key() {
    refused(
        with(|r| r["rewritten"][1]["key"] = json!("r1")),
        "range \"r1\" is listed twice",
    );
}

#[test]
fn the_loader_refuses_a_size_of_zero() {
    refused(
        with(|r| r["rewritten"][1]["size"] = json!(0)),
        "range \"r2\" has size 0",
    );
    refused(
        with(|r| r["secret_views"][0]["ranges"][0]["size"] = json!(0)),
        "secret view \"s1\" has a range of size 0",
    );
    refused(
        with(|r| r["drift_checks"][0]["ranges"][0]["size"] = json!(0)),
        "drift check \"d1\" has a range of size 0",
    );
}

#[test]
fn the_loader_refuses_an_empty_or_all_zero_mask() {
    refused(
        with(|r| r["masks"][0]["mask"] = json!([])),
        "mask \"m1\" has no mask byte",
    );
    refused(
        with(|r| r["masks"][0]["mask"] = json!([0, 0])),
        "mask \"m1\" is all zero",
    );
}

#[test]
fn the_loader_refuses_overlapping_masks_and_overlapping_ranges() {
    refused(
        with(|r| {
            r["masks"].as_array_mut().unwrap().push(mark(
                json!({"key": "m2", "models": ["M1"], "offset": 5, "mask": [1]}),
            ))
        }),
        "mask \"m2\" overlaps mask \"m1\"",
    );
    refused(
        with(|r| r["rewritten"][1]["offset"] = json!(13)),
        "range \"r2\" overlaps range \"r1\"",
    );
}

#[test]
fn masks_of_different_models_may_share_bytes() {
    with(|r| {
        r["masks"].as_array_mut().unwrap().push(mark(
            json!({"key": "m2", "models": ["M2"], "offset": 5, "mask": [1]}),
        ))
    })
    .unwrap();
}

#[test]
fn the_loader_refuses_an_opt_in_that_is_missing_or_not_read_only() {
    refused(
        with(|r| r["secret_views"][0]["opt_in"] = json!("nope")),
        "which the protocol does not declare",
    );
    refused(
        with(|r| r["drift_checks"][0]["opt_in"] = json!("expert")),
        "which is not read-path only",
    );
}

#[test]
fn the_loader_refuses_an_entry_outside_the_read_allowlist() {
    refused(
        with(|r| r["drift_checks"][0]["entry"] = json!("w_block")),
        "which is a write_set entry",
    );
    refused(
        with(|r| r["secret_views"][0]["entries"] = json!(["missing"])),
        "which is not in the read_allowlist",
    );
}

#[test]
fn the_loader_refuses_a_drift_range_inside_a_secret_range() {
    refused(
        with(|r| r["drift_checks"][0]["ranges"][0]["offset"] = json!(31)),
        "drift check \"d1\" overlaps the secret view \"s1\"",
    );
}

#[test]
fn the_loader_refuses_an_entry_without_models_and_a_second_view_or_check() {
    refused(
        with(|r| r["masks"][0]["models"] = json!([])),
        "names no model",
    );
    refused(
        with(|r| {
            let mut s = r["secret_views"][0].clone();
            s["key"] = json!("s2");
            r["secret_views"].as_array_mut().unwrap().push(s);
        }),
        "has 2 secret views",
    );
    refused(
        with(|r| {
            let mut s = r["drift_checks"][0].clone();
            s["key"] = json!("d2");
            r["drift_checks"].as_array_mut().unwrap().push(s);
        }),
        "has 2 drift checks",
    );
}

fn decls() -> Readback {
    with(|_| {}).unwrap().readback().for_model("M1")
}

fn counts(t: &[crate::Tolerance]) -> Vec<(&str, usize)> {
    t.iter().map(|t| (t.key.as_str(), t.count)).collect()
}

#[test]
fn a_masked_bit_and_a_rewritten_byte_are_tolerated_and_counted() {
    let expected = vec![0u8; 40];
    let mut read = expected.clone();
    read[4] = 0b0000_0101;
    read[11] = 9;
    let t = compare(&expected, &read, |_| false, &decls()).unwrap();
    assert_eq!(counts(&t), [("m1", 1), ("r1", 1), ("r2", 0)]);
    assert_eq!(t[0].kind, ToleranceKind::Mask);
    assert_eq!(t[1].kind, ToleranceKind::CommitRewritten);
    assert_eq!(
        (t[0].offset, t[0].size, t[1].offset, t[1].size),
        (4, 2, 10, 4)
    );
}

#[test]
fn a_declared_range_the_radio_did_not_rewrite_counts_zero() {
    let data = vec![1u8; 40];
    let t = compare(&data, &data, |_| false, &decls()).unwrap();
    assert_eq!(counts(&t), [("m1", 0), ("r1", 0), ("r2", 0)]);
    assert!(compare(&data, &data, |_| false, &Readback::default())
        .unwrap()
        .is_empty());
}

#[test]
fn a_difference_one_bit_outside_a_mask_fails() {
    let expected = vec![0u8; 40];
    let mut read = expected.clone();
    read[5] = 0b0100_0000;
    assert_eq!(
        compare(&expected, &read, |_| false, &decls()),
        Err(Difference {
            offset: 5,
            expected: 0,
            read: 0x40
        })
    );
    read[5] = 0b1000_0000;
    assert!(compare(&expected, &read, |_| false, &decls()).is_ok());
}

#[test]
fn a_difference_one_byte_outside_a_range_fails() {
    let expected = vec![0u8; 40];
    for offset in [9usize, 14, 19, 22] {
        let mut read = expected.clone();
        read[offset] = 1;
        assert_eq!(
            compare(&expected, &read, |_| false, &decls())
                .unwrap_err()
                .offset,
            offset
        );
    }
}

#[test]
fn a_volatile_byte_is_never_counted_and_a_secret_byte_is_compared() {
    let expected = vec![0u8; 40];
    let mut read = expected.clone();
    read[11] = 7;
    let t = compare(&expected, &read, |i| i == 11, &decls()).unwrap();
    assert_eq!(counts(&t), [("m1", 0), ("r1", 0), ("r2", 0)]);
    read[31] = 7;
    assert_eq!(
        compare(&expected, &read, |_| false, &decls())
            .unwrap_err()
            .offset,
        31
    );
}

#[test]
fn the_drift_reads_are_gathered_and_compared() {
    let image: Vec<u8> = (0..20).collect();
    let ranges = [
        Span { offset: 2, size: 2 },
        Span {
            offset: 10,
            size: 1,
        },
    ];
    assert_eq!(gather(&image, &ranges), [2, 3, 10]);
    assert_eq!(first_drift(&ranges, &[2, 3, 10], &[2, 3, 10]), None);
    assert_eq!(
        first_drift(&ranges, &[2, 3, 10], &[2, 3, 11]),
        Some(Difference {
            offset: 10,
            expected: 10,
            read: 11
        })
    );
}

#[test]
fn the_tolerance_kind_names_are_those_of_the_report() {
    assert_eq!(ToleranceKind::Mask.name(), "mask");
    assert_eq!(ToleranceKind::CommitRewritten.name(), "commit-rewritten");
    let r = Readback::new(vec![], vec![], None, None);
    assert!(r.is_empty() && r.check().is_ok());
}
