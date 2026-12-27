//! Secret operator value slots and unlock declarations (schema 0.3.31, P57): the loader's refusals, the lookup, the
//! separation from the uint slots and from the gate rules.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::driver_pack::Identity;
use crate::error::ProtoError;
use crate::operator_value::{self, check, UNKNOWN};
use crate::unlock::{load, SecretEncoding, UnlockPath};

fn base() -> Value {
    json!({
        "schema_version": "0.3.31",
        "steps": [{"key": "open_step"}, {"key": "close_step"}, {"key": "stamp"}],
        "frame_layouts": [
            {"key": "cred", "kind": "binary",
             "fields": [
                 {"name": "sync", "offset": 0, "width": 1},
                 {"name": "pass", "offset": 1, "width": 8}],
             "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1}},
            {"key": "leave", "kind": "binary",
             "fields": [{"name": "sync", "offset": 0, "width": 1}]},
            {"key": "ord", "kind": "binary",
             "fields": [{"name": "sync", "offset": 0, "width": 1}]},
            {"key": "text", "kind": "line"}
        ],
        "read_allowlist": [
            {"id": "rd_ord", "match": {"kind": "structured", "layout": "ord", "where": []}}],
        "write_set": [
            {"id": "wr_ord", "match": {"kind": "structured", "layout": "ord", "where": []}}],
        "deny": [],
        "operator_values": [
            {"key": "unit_id", "models": ["M1"], "step": "stamp", "rule": "wr_ord",
             "layout": "ord", "field": "sync", "type": "uint", "min": 1, "max": 9,
             "required": true},
            {"key": "pass_key", "models": ["M1", "M2"], "firmware": ["F1", "F2"],
             "step": "open_step", "layout": "cred", "field": "pass", "type": "secret",
             "min": 4, "max": 8, "required": true, "encoding": "ascii", "pad": 0}
        ],
        "unlock": [
            {"key": "u1", "models": ["M1"], "firmware": ["F1"], "paths": ["read", "write"],
             "secret": "pass_key",
             "unlock": {"step": "open_step", "layout": "cred"},
             "relock": {"step": "close_step", "layout": "leave"}}
        ]
    })
}

fn refused(edit: impl FnOnce(&mut Value), names: &str, reason: &str) {
    let mut v = base();
    edit(&mut v);
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains(names), "{e} lacks {names}");
    assert!(e.contains(reason), "{e} lacks {reason}");
}

fn id(model: &str, firmware: &str) -> Identity {
    Identity {
        model: model.to_string(),
        firmware: firmware.to_string(),
        size: 0,
    }
}

#[test]
fn a_valid_declaration_loads_and_reads_back() {
    let set = load(&base()).unwrap();
    assert_eq!(set.entries().len(), 1);
    let e = set
        .for_identity(&id("M1", "F1"), UnlockPath::Write)
        .unwrap();
    assert_eq!(e.key, "u1");
    assert_eq!(e.unlock.step, "open_step");
    assert_eq!(e.unlock.layout, "cred");
    let r = e.relock.as_ref().unwrap();
    assert_eq!(
        (r.step.as_str(), r.layout.as_str()),
        ("close_step", "leave")
    );
    let s = &e.secret;
    assert_eq!((s.key.as_str(), s.min, s.max), ("pass_key", 4, 8));
    assert_eq!(s.encoding, SecretEncoding::Ascii);
    assert_eq!(s.pad, Some(0));
    assert!(s.required);
    assert_eq!(s.field, "pass");
    assert_eq!(e.models(), ["M1"]);
    assert_eq!(e.firmware(), ["F1"]);
}

#[test]
fn the_padded_secret_fills_the_field_width_with_the_declared_pad_byte_or_zero() {
    use crate::credential::SecretValue;
    let set = load(&base()).unwrap();
    let e = &set.entries()[0];
    let s = SecretValue::new("abcd");
    assert_eq!(e.padded_secret(&s).unwrap(), b"abcd\0\0\0\0");
    // a full-width secret is its own padded form
    let full = SecretValue::new("abcdefgh");
    assert_eq!(e.padded_secret(&full).unwrap(), b"abcdefgh");
    // a secret wider than the field has no padded form
    assert_eq!(e.padded_secret(&SecretValue::new("abcdefghi")), None);
    // a declared pad byte
    let mut v = base();
    v["operator_values"][1]["pad"] = json!(32);
    let set = load(&v).unwrap();
    assert_eq!(set.entries()[0].padded_secret(&s).unwrap(), b"abcd    ");
    // no declared pad: zero
    let mut v = base();
    v["operator_values"][1]
        .as_object_mut()
        .unwrap()
        .remove("pad");
    let set = load(&v).unwrap();
    assert_eq!(set.entries()[0].padded_secret(&s).unwrap(), b"abcd\0\0\0\0");
}

#[test]
fn a_declaration_without_relock_and_without_pad_loads() {
    let mut v = base();
    v["unlock"][0].as_object_mut().unwrap().remove("relock");
    v["operator_values"][1]
        .as_object_mut()
        .unwrap()
        .remove("pad");
    v["operator_values"][1]["encoding"] = json!("utf-8");
    let set = load(&v).unwrap();
    let e = &set.entries()[0];
    assert!(e.relock.is_none());
    assert_eq!(e.secret.pad, None);
    assert_eq!(e.secret.encoding, SecretEncoding::Utf8);
}

#[test]
fn a_protocol_without_the_declarations_has_an_empty_set() {
    let mut v = base();
    v.as_object_mut().unwrap().remove("unlock");
    v["operator_values"].as_array_mut().unwrap().pop();
    let set = load(&v).unwrap();
    assert!(set.is_empty());
    assert!(set
        .for_identity(&id("M1", "F1"), UnlockPath::Read)
        .is_none());
}

#[test]
fn a_document_below_0_3_31_is_refused_naming_the_section_or_the_slot() {
    let mut v = base();
    v["schema_version"] = json!("0.3.30");
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains("pass_key") && e.contains("0.3.31"), "{e}");
    v["operator_values"].as_array_mut().unwrap().pop();
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains("unlock") && e.contains("0.3.31"), "{e}");
}

#[test]
fn the_same_documents_at_0_3_31_load() {
    assert!(load(&base()).is_ok());
}

// -------------------------------------------------------------------------------------------- secret slots

#[test]
fn a_repeated_slot_key_is_refused() {
    refused(
        |v| v["operator_values"][0]["key"] = json!("pass_key"),
        "pass_key",
        "listed twice",
    );
}

#[test]
fn a_slot_with_an_unknown_step_is_refused() {
    refused(
        |v| v["operator_values"][1]["step"] = json!("nope"),
        "pass_key",
        "not a step",
    );
}

#[test]
fn a_slot_with_an_unknown_layout_is_refused() {
    refused(
        |v| v["operator_values"][1]["layout"] = json!("nope"),
        "pass_key",
        "not a frame layout",
    );
}

#[test]
fn a_slot_with_a_non_binary_layout_is_refused() {
    refused(
        |v| v["operator_values"][1]["layout"] = json!("text"),
        "pass_key",
        "not a binary layout",
    );
}

#[test]
fn a_slot_with_an_unknown_field_is_refused() {
    refused(
        |v| v["operator_values"][1]["field"] = json!("nope"),
        "pass_key",
        "not a field",
    );
}

#[test]
fn a_slot_with_min_above_max_is_refused() {
    refused(
        |v| v["operator_values"][1]["min"] = json!(9),
        "pass_key",
        "greater than max",
    );
}

#[test]
fn a_slot_with_max_above_the_field_width_is_refused() {
    refused(
        |v| v["operator_values"][1]["max"] = json!(9),
        "pass_key",
        "above the 8 byte field",
    );
}

#[test]
fn a_slot_whose_checksum_cannot_be_recomputed_is_refused() {
    refused(
        |v| v["frame_layouts"][0]["checksum"]["kind"] = json!("crc16"),
        "pass_key",
        "cannot be recomputed",
    );
    // the kinds of schema 1.2.0 are checked by the gate, but the unlock fill does not recompute them (issue 473)
    for kind in ["ones16", "inv_sum8_plus"] {
        refused(
            |v| {
                v["schema_version"] = json!("1.2.0");
                v["frame_layouts"][0]["checksum"]["kind"] = json!(kind);
            },
            "pass_key",
            kind,
        );
    }
}

#[test]
fn a_slot_that_no_entry_names_is_refused() {
    refused(
        |v| {
            v["operator_values"].as_array_mut().unwrap().push(json!({
                "key": "other", "models": ["M1"], "step": "open_step", "layout": "cred",
                "field": "pass", "type": "secret", "min": 1, "max": 8, "required": false,
                "encoding": "ascii"}));
        },
        "other",
        "0 unlock entries",
    );
}

#[test]
fn a_slot_that_two_entries_name_is_refused() {
    refused(
        |v| {
            v["unlock"].as_array_mut().unwrap().push(json!({
                "key": "u2", "models": ["M2"], "firmware": ["F1"], "paths": ["write"], "secret": "pass_key",
                "unlock": {"step": "open_step", "layout": "cred"}}));
        },
        "pass_key",
        "2 unlock entries",
    );
}

// -------------------------------------------------------------------------------------------- unlock entries

#[test]
fn a_repeated_entry_key_is_refused() {
    refused(
        |v| {
            let e = v["unlock"][0].clone();
            v["unlock"].as_array_mut().unwrap().push(e);
        },
        "u1",
        "listed twice",
    );
}

#[test]
fn an_entry_with_an_unknown_secret_is_refused() {
    refused(
        |v| v["unlock"][0]["secret"] = json!("nope"),
        "u1",
        "not a declared",
    );
}

#[test]
fn an_entry_that_names_a_uint_slot_is_refused() {
    refused(
        |v| v["unlock"][0]["secret"] = json!("unit_id"),
        "u1",
        "not a secret operator value slot",
    );
}

#[test]
fn an_entry_whose_step_or_layout_differs_from_the_slot_is_refused() {
    refused(
        |v| v["unlock"][0]["unlock"]["step"] = json!("stamp"),
        "u1",
        "differ from the step",
    );
    refused(
        |v| v["unlock"][0]["unlock"]["layout"] = json!("ord"),
        "u1",
        "differ from the step",
    );
}

#[test]
fn an_entry_with_an_unknown_unlock_step_or_layout_is_refused() {
    refused(
        |v| v["unlock"][0]["unlock"]["step"] = json!("nope"),
        "u1",
        "unlock step",
    );
    refused(
        |v| v["unlock"][0]["unlock"]["layout"] = json!("nope"),
        "u1",
        "unlock layout",
    );
}

#[test]
fn an_entry_with_an_unknown_relock_step_or_layout_is_refused() {
    refused(
        |v| v["unlock"][0]["relock"]["step"] = json!("nope"),
        "u1",
        "relock step",
    );
    refused(
        |v| v["unlock"][0]["relock"]["layout"] = json!("nope"),
        "u1",
        "relock layout",
    );
}

#[test]
fn a_relock_step_equal_to_the_unlock_step_is_refused() {
    refused(
        |v| v["unlock"][0]["relock"]["step"] = json!("open_step"),
        "u1",
        "is the unlock step",
    );
}

#[test]
fn an_entry_model_that_is_not_a_model_of_the_slot_is_refused() {
    refused(
        |v| v["unlock"][0]["models"] = json!(["M3"]),
        "u1",
        "not a model of the secret slot",
    );
}

#[test]
fn an_entry_firmware_outside_the_slot_firmware_is_refused() {
    refused(
        |v| v["unlock"][0]["firmware"] = json!(["F3"]),
        "u1",
        "not a firmware of the secret slot",
    );
    refused(
        |v| {
            v["unlock"][0].as_object_mut().unwrap().remove("firmware");
        },
        "u1",
        "has none",
    );
}

#[test]
fn two_entries_for_the_same_model_and_path_are_refused() {
    refused(
        |v| {
            v["unlock"].as_array_mut().unwrap().push(json!({
                "key": "u2", "models": ["M1"], "firmware": ["F1"], "paths": ["write"], "secret": "pass_key",
                "unlock": {"step": "open_step", "layout": "cred"}}));
        },
        "u2",
        "also declared by the entry",
    );
}

// -------------------------------------------------------------------------------------------- lookup

fn two_entries() -> Value {
    let mut v = base();
    v["operator_values"].as_array_mut().unwrap().push(json!({
        "key": "pass_w", "models": ["M2"], "step": "open_step", "layout": "cred",
        "field": "pass", "type": "secret", "min": 1, "max": 8, "required": true,
        "encoding": "utf-8"}));
    v["unlock"].as_array_mut().unwrap().push(json!({
        "key": "u2", "models": ["M2"], "paths": ["write"], "secret": "pass_w",
        "unlock": {"step": "open_step", "layout": "cred"}}));
    v
}

#[test]
fn the_lookup_gives_the_entry_per_model_and_path() {
    let set = load(&two_entries()).unwrap();
    assert_eq!(set.entries().len(), 2);
    let get = |m, f, p| set.for_identity(&id(m, f), p).map(|e| e.key.as_str());
    assert_eq!(get("M1", "F1", UnlockPath::Read), Some("u1"));
    assert_eq!(get("M1", "F1", UnlockPath::Write), Some("u1"));
    assert_eq!(get("M2", "F9", UnlockPath::Write), Some("u2"));
    assert_eq!(get("M2", "F9", UnlockPath::Read), None);
    assert_eq!(get("M3", "F1", UnlockPath::Write), None);
}

#[test]
fn an_identity_with_another_firmware_gets_none() {
    let set = load(&base()).unwrap();
    assert!(set
        .for_identity(&id("M1", "F2"), UnlockPath::Read)
        .is_none());
}

// -------------------------------------------------------------------------------------------- uint slot set

#[test]
fn secret_slots_stay_out_of_the_uint_slot_set() {
    let v = base();
    let set = operator_value::load(&v).unwrap();
    assert_eq!(set.slots().len(), 1);
    assert_eq!(set.slots()[0].key, "unit_id");
    let m1 = set.for_identity(&id("M1", "F1"));
    assert_eq!(m1.len(), 1);
    assert!(set.for_identity(&id("M2", "F1")).is_empty());
}

#[test]
fn a_secret_key_supplied_as_an_ordinary_value_is_refused_without_the_value() {
    let set = operator_value::load(&base()).unwrap();
    let slots = set.for_identity(&id("M1", "F1"));
    let supplied: BTreeMap<String, String> = [
        ("unit_id".to_string(), "3".to_string()),
        ("pass_key".to_string(), "hunter2-text".to_string()),
    ]
    .into();
    let r = check(&slots, &supplied).unwrap_err();
    assert_eq!(r.code, UNKNOWN);
    assert!(!r.message.contains("hunter2-text"), "{}", r.message);
    assert!(!r.to_string().contains("hunter2-text"));
}

// -------------------------------------------------------------------------------------------- gate rules

fn rule_refused(section: &str, layout: &str) {
    let mut v = base();
    v[section].as_array_mut().unwrap().push(
        json!({"id": "bad_rule", "match": {"kind": "structured", "layout": layout, "where": []}}),
    );
    match load(&v) {
        Err(ProtoError::Rules { id, message }) => {
            assert_eq!(id, "bad_rule");
            assert!(message.contains("u1"), "{message}");
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn a_read_allowlist_entry_on_an_unlock_layout_is_refused() {
    rule_refused("read_allowlist", "cred");
}

#[test]
fn a_write_set_entry_on_a_relock_layout_is_refused() {
    rule_refused("write_set", "leave");
}

#[test]
fn a_deny_entry_on_an_unlock_layout_is_allowed() {
    let mut v = base();
    v["deny"].as_array_mut().unwrap().push(
        json!({"id": "dn_cred", "match": {"kind": "structured", "layout": "cred", "where": []}}),
    );
    assert!(load(&v).is_ok());
}

#[test]
fn the_gate_refuses_a_frame_of_the_unlock_layout_by_default() {
    use crate::gate::rules::Rules;
    use crate::gate::{Gate, GatePath, Session};
    use crate::testkit::{demo_json, DemoPack};

    let mut v = demo_json();
    v["frame_layouts"].as_array_mut().unwrap().push(json!({
        "key": "cred", "kind": "binary",
        "fields": [{"name": "sync", "offset": 0, "width": 1}, {"name": "pass", "offset": 1, "width": 4}],
        "evidence": "?", "source": ["capture"]}));
    v["steps"]
        .as_array_mut()
        .unwrap()
        .push(json!({"key": "open_step", "framing": "line", "timeout_ms": 10, "evidence": "?", "source": ["capture"]}));
    let session = Session::default();
    for path in [GatePath::Read, GatePath::Write] {
        let g =
            Gate::<DemoPack>::with_rules(Rules::load(&v).unwrap(), &[], path, &session).unwrap();
        assert!(g.check(&[0x55, 1, 2, 3, 4]).is_err());
    }
}

#[test]
fn the_secret_ranges_are_the_field_over_its_full_width_and_the_checksum_over_it() {
    let set = load(&base()).unwrap();
    let e = set.entry("u1").unwrap();
    // sync, an eight byte field, sum8
    assert_eq!(e.secret_ranges(10).unwrap(), [1..9, 9..10]);
    // the frame must hold the field
    assert!(e.secret_ranges(5).is_none());
}

#[test]
fn a_layout_without_a_checksum_has_only_the_field_range() {
    let mut v = base();
    v["frame_layouts"][0]
        .as_object_mut()
        .unwrap()
        .remove("checksum");
    let set = load(&v).unwrap();
    assert_eq!(
        set.entry("u1").unwrap().secret_ranges(9).unwrap(),
        vec![1..9]
    );
}

#[test]
fn a_checksum_of_an_outer_layout_over_the_field_is_a_secret_range_too() {
    let mut v = base();
    v["frame_layouts"] = json!([
        {"key": "outer", "kind": "binary",
         "fields": [{"name": "head", "offset": 0, "width": 2}],
         "payload": {"start": 2, "end": -1, "layout": "cred"},
         "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1}},
        {"key": "cred", "kind": "binary",
         "fields": [{"name": "pass", "offset": 0, "width": 8}]},
        {"key": "leave", "kind": "binary", "fields": [{"name": "sync", "offset": 0, "width": 1}]},
        {"key": "ord", "kind": "binary", "fields": [{"name": "sync", "offset": 0, "width": 1}]}
    ]);
    v["operator_values"][1]["layout"] = json!("outer");
    v["unlock"][0]["unlock"]["layout"] = json!("outer");
    let set = load(&v).unwrap();
    assert_eq!(
        set.entry("u1").unwrap().secret_ranges(11).unwrap(),
        [2..10, 10..11]
    );
}
