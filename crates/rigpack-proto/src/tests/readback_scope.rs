//! The record-class scope, the verification read and the verify-pass marker (schema 0.3.29, ADR 0039): the loader checks
//! against the layout of the made-up toyclone pack, and the compare with the new rules.

use rigpack_pack_toyclone::driver::regions_of_model;
use rigpack_pack_toyclone::toyclone_spec;
use serde_json::{json, Value};

use crate::readback::{compare, compare_verified, Readback, Span};
use crate::{Pass, PassScope, Protocol, ScopedMask, ScopedRewritten, VerificationRead, VerifyPass};

const IMAGE: usize = 1734;
const AT: usize = 98;
const RECORD: usize = 16;

fn toy() -> Value {
    serde_json::from_str(include_str!(
        "../../../../packs/toyclone/spec/protocol.json"
    ))
    .unwrap()
}

/// The toy dictionary with an edit of its read-back section, loaded and checked against the toy layout.
fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, String> {
    let mut v = toy();
    edit(&mut v["readback"]);
    let p = Protocol::from_value(&v).map_err(|e| e.to_string())?;
    p.readback()
        .check_spec(toyclone_spec(), Some(IMAGE))
        .map_err(|e| e.to_string())?;
    Ok(p)
}

fn refused(r: Result<Protocol, String>, text: &str) {
    match r {
        Ok(_) => panic!("loaded, want {text:?}"),
        Err(e) => assert!(e.contains(text), "{e:?} lacks {text:?}"),
    }
}

fn entry<'a>(list: &'a mut Value, key: &str) -> &'a mut Value {
    list.as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["key"] == key)
        .unwrap()
}

#[test]
fn the_toy_declarations_load_and_check_against_the_layout() {
    let p = load(|_| {}).unwrap();
    let d = p.readback().for_model("TC1D");
    assert_eq!(d.scoped_masks().len(), 1);
    assert_eq!(d.verification_size(), 1600);
    assert!(p.readback().for_model("TC1A").verification_read().is_none());
}

#[test]
fn a_dictionary_below_0_3_29_that_uses_the_new_properties_is_refused() {
    let mut v = toy();
    v["schema_version"] = json!("0.3.28");
    // the item mirror needs 0.3.30 of its own (tests/bit_fields.rs): drop it here
    for i in v["items"].as_array_mut().unwrap() {
        i.as_object_mut().unwrap().remove("mirror");
    }
    let e = Protocol::from_value(&v).unwrap_err().to_string();
    assert!(
        e.contains("needs a schema_version of 0.3.29 or above"),
        "{e}"
    );
}

#[test]
fn the_loader_refuses_a_scope_the_layout_does_not_have() {
    refused(
        load(|r| entry(&mut r["masks"], "tc_channel_flags")["record"] = json!("tc.nope")),
        "not a record of the pack",
    );
    // a record of the pack without an instance in the image layout of the model
    refused(
        load(|r| entry(&mut r["masks"], "tc_channel_flags")["record"] = json!("tc.channel_b")),
        "has no instance in the image layout",
    );
}

#[test]
fn the_loader_refuses_a_scoped_entry_that_does_not_fit_inside_the_record() {
    refused(
        load(|r| entry(&mut r["masks"], "tc_channel_flags")["mask"] = json!(vec![1; 11])),
        "does not fit inside the record",
    );
    refused(
        load(|r| entry(&mut r["rewritten"], "tc_channel_tail")["size"] = json!(3)),
        "does not fit inside the record",
    );
}

#[test]
fn the_loader_refuses_scoped_entries_that_overlap_within_one_instance() {
    refused(
        load(|r| {
            let mut m = entry(&mut r["masks"], "tc_channel_flags").clone();
            m["key"] = json!("second");
            m["offset"] = json!(6);
            r["masks"].as_array_mut().unwrap().push(m);
        }),
        "overlaps mask",
    );
    refused(
        load(|r| {
            let mut m = entry(&mut r["rewritten"], "tc_channel_tail").clone();
            m["key"] = json!("second");
            m["offset"] = json!(15);
            m["size"] = json!(1);
            r["rewritten"].as_array_mut().unwrap().push(m);
        }),
        "overlaps range",
    );
}

#[test]
fn the_loader_refuses_a_verification_read_that_is_not_read_only() {
    refused(
        load(|r| r["verification_reads"][0]["entries"] = json!(["wr_block"])),
        "write_set entry",
    );
    refused(
        load(|r| r["verification_reads"][0]["entries"] = json!(["rd_nope"])),
        "not in the read_allowlist",
    );
    refused(
        load(|r| r["verification_reads"][0]["opt_in"] = json!("tc_nope")),
        "does not declare",
    );
    let mut v = toy();
    v["opt_ins"][0]["paths"] = json!(["read", "write"]);
    let e = Protocol::from_value(&v).unwrap_err().to_string();
    assert!(e.contains("not read-path only"), "{e}");
}

#[test]
fn the_loader_refuses_bad_verification_ranges() {
    refused(
        load(|r| r["verification_reads"][0]["ranges"] = json!([{"offset": 98, "size": 0}])),
        "range of size 0",
    );
    refused(
        load(|r| {
            r["verification_reads"][0]["ranges"] =
                json!([{"offset": 98, "size": 1600}, {"offset": 100, "size": 4}])
        }),
        "overlapping ranges",
    );
    refused(
        load(|r| r["verification_reads"][0]["ranges"] = json!([{"offset": 98, "size": 1700}])),
        "outside the image",
    );
}

#[test]
fn the_loader_refuses_a_bad_marker() {
    refused(
        load(|r| r["pass_markers"][0]["pass"] = json!("loud")),
        "unknown pass",
    );
    refused(
        load(|r| r["pass_markers"][0]["record"] = json!("tc.nope")),
        "not a record of the pack",
    );
    refused(
        load(|r| r["pass_markers"][0]["field"] = json!("tc.channel_a.nope")),
        "not a field of the pack",
    );
    // a masked field and a field of another record are no marker field
    refused(
        load(|r| r["pass_markers"][0]["field"] = json!("tc.channel_a.mode")),
        "has a bit mask",
    );
    refused(
        load(|r| r["pass_markers"][0]["field"] = json!("tc.header.model_code")),
        "belongs to the record",
    );
    // both forms at once
    refused(
        load(|r| r["pass_markers"][0]["records"] = json!(["tc.channel_a"])),
        "needs either records",
    );
    // the verification pass on a model without a verification read
    refused(
        load(|r| r["verification_reads"] = json!([])),
        "no verification read",
    );
}

#[test]
fn the_loader_refuses_a_record_that_may_lie_outside_the_verification_ranges() {
    refused(
        load(|r| r["verification_reads"][0]["ranges"] = json!([{"offset": 98, "size": 1000}])),
        "outside the ranges of the verification read",
    );
    // the list form marks every instance
    refused(
        load(|r| {
            r["pass_markers"][0] = json!({
                "key": "all", "models": ["TC1D"], "pass": "verification", "records": ["tc.settings"],
                "doc": "Made up.", "evidence": "?", "source": ["capture"]
            })
        }),
        "outside the ranges of the verification read",
    );
}

// ------------------------------------------------------------------------------------------------ the compare

fn decls() -> Readback {
    let p = load(|_| {}).unwrap();
    p.readback()
        .for_model_in("TC1D", toyclone_spec(), regions_of_model("TC1D"))
}

/// The approved image: zero bytes, the tone code of record 40 is 7 (verification pass), that of record 1 is 5.
fn approved() -> Vec<u8> {
    let mut e = vec![0u8; IMAGE];
    e[AT + 40 * RECORD + 7] = 7;
    e[AT + RECORD + 7] = 5;
    e
}

fn verification_of(image: &[u8]) -> Vec<u8> {
    image[AT..AT + 1600].to_vec()
}

#[test]
fn a_scoped_mask_tolerates_its_relative_offset_in_every_instance_and_nowhere_else() {
    let (e, d) = (approved(), decls());
    for record in [0, 1, 2, 99] {
        let mut r = e.clone();
        r[AT + record * RECORD + 6] ^= 0x05;
        // the differing bit is in a normal-pass record or in an instance the marker leaves normal
        let got = compare_verified(&e, &r, Some(&verification_of(&e)), |_| false, &d);
        let t = got.unwrap_or_else(|x| panic!("record {record}: {x:?}"));
        assert_eq!(
            (t[0].key.as_str(), t[0].offset, t[0].count),
            ("tc_channel_flags", 6, 1)
        );
    }
    // the same relative offset 6 outside any channel record is not tolerated
    for at in [6, 50 + 6, 74 + 6, AT + 1600 + 6] {
        let mut r = e.clone();
        r[at] ^= 0x05;
        let x = compare_verified(&e, &r, Some(&verification_of(&e)), |_| false, &d).unwrap_err();
        assert_eq!(x.offset, at);
    }
    // a bit the mask does not cover is a difference even inside a record
    let mut r = e.clone();
    r[AT + 3 * RECORD + 6] ^= 0x10;
    let x = compare_verified(&e, &r, Some(&verification_of(&e)), |_| false, &d).unwrap_err();
    assert_eq!(x.offset, AT + 3 * RECORD + 6);
}

#[test]
fn a_scoped_rewritten_range_tolerates_every_instance_and_is_counted_once_per_entry() {
    let (e, d) = (approved(), decls());
    let mut r = e.clone();
    for record in [2, 3] {
        r[AT + record * RECORD + 14] = 9;
        r[AT + record * RECORD + 15] = 9;
    }
    let t = compare_verified(&e, &r, Some(&verification_of(&e)), |_| false, &d).unwrap();
    assert_eq!(
        (t[1].key.as_str(), t[1].offset, t[1].size, t[1].count),
        ("tc_channel_tail", 14, 2, 4)
    );
    // byte 13 of a record is outside the range
    r[AT + 2 * RECORD + 13] = 9;
    assert!(compare_verified(&e, &r, Some(&verification_of(&e)), |_| false, &d).is_err());
}

#[test]
fn a_difference_in_a_verification_pass_record_is_found_though_the_mask_covers_it() {
    let (e, d) = (approved(), decls());
    let at = AT + 40 * RECORD + 6;
    let mut r = e.clone();
    r[at] ^= 0x05;
    // the radio holds the same bytes in the normal read and in the verification read
    let x = compare_verified(&e, &r, Some(&verification_of(&r)), |_| false, &d).unwrap_err();
    assert_eq!((x.offset, x.expected, x.read), (at, e[at], r[at]));
    // the normal read is clean and only the verification read differs: still found
    let x = compare_verified(&e, &e, Some(&verification_of(&r)), |_| false, &d).unwrap_err();
    assert_eq!(x.offset, at);
    // a volatile offset does not excuse it either
    let x = compare_verified(&e, &r, Some(&verification_of(&r)), |o| o == at, &d).unwrap_err();
    assert_eq!(x.offset, at);
}

#[test]
fn a_difference_in_a_normal_pass_record_is_found_too() {
    let (e, d) = (approved(), decls());
    let at = AT + RECORD + 5;
    let mut r = e.clone();
    r[at] ^= 0x01;
    let x = compare_verified(&e, &r, Some(&verification_of(&r)), |_| false, &d).unwrap_err();
    assert_eq!(x.offset, at);
    // each byte is compared once: a normal-pass record's bytes are not compared against the verification bytes
    let mut v = verification_of(&e);
    v[RECORD + 6] ^= 0x01;
    assert!(compare_verified(&e, &e, Some(&v), |_| false, &d).is_ok());
}

#[test]
fn a_verification_read_that_returned_too_little_never_passes() {
    let (e, d) = (approved(), decls());
    let v = verification_of(&e);
    let at = AT + 40 * RECORD;
    // no bytes, or bytes that stop before the marked record
    for given in [None, Some(&v[..40 * RECORD - 1]), Some(&v[..0])] {
        let x = compare_verified(&e, &e, given, |_| false, &d).unwrap_err();
        assert!(x.offset >= at, "{x:?}");
    }
    assert!(compare_verified(&e, &e, Some(&v), |_| false, &d).is_ok());
}

#[test]
fn replaced_ranges_without_a_marker_are_compared_exactly() {
    // a model with a verification read and no marker: every replaced byte is exact, whatever the normal read tolerates
    let d = Readback::default()
        .with_scoped(
            Vec::new(),
            vec![ScopedRewritten {
                key: "r".to_string(),
                record: "tc.channel_a".to_string(),
                span: Span {
                    offset: 0,
                    size: 16,
                },
            }],
        )
        .with_verification(
            Some(VerificationRead {
                key: "v".to_string(),
                opt_in: "o".to_string(),
                entries: vec!["e".to_string()],
                ranges: vec![Span {
                    offset: 10,
                    size: 4,
                }],
            }),
            Vec::new(),
        )
        .with_layout(toyclone_spec(), regions_of_model("TC1D"));
    assert!(d.check().is_ok());
    let e = vec![0u8; IMAGE];
    // outside the replaced range a difference is tolerated as before (here: nowhere, the range is of the record)
    let mut r = e.clone();
    r[AT + 3] = 1;
    assert!(compare_verified(&e, &r, Some(&[0; 4]), |_| false, &d).is_ok());
    // inside it, an exact compare: a volatile offset and a rewritten range do not tolerate a byte
    r[11] = 1;
    let x = compare_verified(&e, &e, Some(&[0, 1, 0, 0]), |_| true, &d).unwrap_err();
    assert_eq!((x.offset, x.read), (11, 1));
    assert!(compare_verified(&e, &r, Some(&[0; 4]), |o| o == 11, &d).is_ok());
}

#[test]
fn a_model_that_declares_none_of_it_compares_as_before() {
    let d = Readback::default();
    let e = vec![1u8, 2, 3, 4];
    let mut r = e.clone();
    assert_eq!(
        compare(&e, &r, |_| false, &d),
        compare_verified(&e, &r, None, |_| false, &d)
    );
    r[2] = 9;
    assert_eq!(
        compare(&e, &r, |_| false, &d),
        compare_verified(&e, &r, Some(&[7, 7]), |_| false, &d)
    );
    assert!(compare(&e, &r, |_| false, &d).is_err());
    assert!(d.is_empty());
}

#[test]
fn the_marker_selects_by_the_field_value_or_by_the_list() {
    // the list form marks every instance of the class: a masked bit differs anywhere in the channel records
    let list = Readback::default()
        .with_scoped(
            vec![ScopedMask {
                key: "m".to_string(),
                record: "tc.channel_a".to_string(),
                offset: 6,
                mask: vec![0x0F],
            }],
            Vec::new(),
        )
        .with_verification(
            Some(VerificationRead {
                key: "v".to_string(),
                opt_in: "o".to_string(),
                entries: vec!["e".to_string()],
                ranges: vec![Span {
                    offset: AT,
                    size: 1600,
                }],
            }),
            vec![VerifyPass {
                key: "p".to_string(),
                pass: Pass::Verification,
                scope: PassScope::Records(vec!["tc.channel_a".to_string()]),
            }],
        )
        .with_layout(toyclone_spec(), regions_of_model("TC1D"));
    let e = vec![0u8; IMAGE];
    let mut r = e.clone();
    r[AT + RECORD + 6] = 1;
    let x = compare_verified(&e, &r, Some(&verification_of(&r)), |_| false, &list).unwrap_err();
    assert_eq!(x.offset, AT + RECORD + 6);
    // a pass 'normal' for the whole class leaves the compare as the normal read-back
    let normal = list.clone();
    let read = normal.verification_read().cloned();
    let normal = normal.with_verification(
        read,
        vec![VerifyPass {
            key: "p".to_string(),
            pass: Pass::Normal,
            scope: PassScope::Records(vec!["tc.channel_a".to_string()]),
        }],
    );
    let t = compare_verified(&e, &r, Some(&verification_of(&r)), |_| false, &normal).unwrap();
    assert_eq!(t[0].count, 1);
}
