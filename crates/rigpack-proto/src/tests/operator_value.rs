//! Operator value slots (schema 0.3.27, P52): the loader's refusals, the value check and the frame fill.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use crate::driver_pack::Identity;
use crate::operator_value::{check, load, INVALID, MISSING, UNKNOWN};

fn base() -> Value {
    json!({
        "schema_version": "0.3.27",
        "steps": [{"key": "stamp"}],
        "frame_layouts": [
            {"key": "outer", "kind": "binary",
             "fields": [{"name": "sync", "offset": 0, "width": 1}],
             "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1},
             "payload": {"start": 1, "end": -1, "layout": "inner"}},
            {"key": "inner", "kind": "binary",
             "fields": [
                 {"name": "cmd", "offset": 0, "width": 1},
                 {"name": "unit", "offset": 1, "width": 2, "byte_order": "le"}]}
        ],
        "write_set": [{
            "id": "wr_stamp",
            "match": {"kind": "structured", "layout": "outer", "where": [
                {"payload": [
                    {"field": "cmd", "equals": 7},
                    {"field": "unit", "range": [1, 9999]}]}]},
            "targets": ["M1"]
        }],
        "operator_values": [{
            "key": "unit_id", "models": ["M1"], "firmware": ["F1"], "step": "stamp",
            "rule": "wr_stamp", "layout": "outer", "field": "inner.unit", "type": "uint",
            "min": 1, "max": 9999, "required": true
        }]
    })
}

fn slot(v: &mut Value) -> &mut Value {
    &mut v["operator_values"][0]
}

fn refused(edit: impl FnOnce(&mut Value), needle: &str) {
    let mut v = base();
    edit(&mut v);
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains("unit_id") || e.contains("-"), "{e}");
    assert!(e.contains(needle), "{e} lacks {needle}");
}

#[test]
fn a_valid_slot_loads_and_a_protocol_without_the_section_is_empty() {
    let set = load(&base()).unwrap();
    assert_eq!(set.slots().len(), 1);
    assert!(!set.is_empty());
    let mut v = base();
    v.as_object_mut().unwrap().remove("operator_values");
    assert!(load(&v).unwrap().is_empty());
}

#[test]
fn every_loader_refusal_names_the_slot_and_the_reason() {
    refused(
        |v| {
            let s = slot(v).clone();
            v["operator_values"].as_array_mut().unwrap().push(s);
        },
        "listed twice",
    );
    refused(|v| v["schema_version"] = json!("0.3.26"), "0.3.27 or above");
    refused(|v| slot(v)["step"] = json!("nope"), "not a step");
    refused(|v| slot(v)["rule"] = json!("nope"), "not a write_set entry");
    refused(|v| slot(v)["layout"] = json!("inner"), "match layout");
    refused(|v| slot(v)["field"] = json!("ghost"), "not a field");
    refused(|v| slot(v)["type"] = json!("text"), "not uint");
    refused(
        |v| {
            slot(v)["min"] = json!(9);
            slot(v)["max"] = json!(3);
        },
        "greater than max",
    );
    refused(|v| slot(v)["max"] = json!(70000), "does not fit");
    refused(|v| slot(v)["max"] = json!(9999 + 1), "puts on the field");
    refused(|v| slot(v)["models"] = json!(["M2"]), "not a target");
    refused(
        |v| {
            slot(v)["required"] = json!(false);
        },
        "needs a default",
    );
    refused(
        |v| {
            slot(v)["required"] = json!(false);
            slot(v)["default"] = json!(10000);
        },
        "outside the range",
    );
    refused(
        |v| {
            v["write_set"][0]["match"]["where"][0]["payload"][1] =
                json!({"field": "unit", "equals": 5})
        },
        "pins the field",
    );
    refused(
        |v| {
            v["write_set"][0]["match"]["where"][0]["payload"][1] =
                json!({"field": "unit", "one_of": [1, 3]})
        },
        "gaps",
    );
    refused(
        |v| {
            v["write_set"][0]["match"]["where"][0]["payload"][1] =
                json!({"address_range": {"address": "unit", "length": "x"}})
        },
        "address_range",
    );
    refused(
        |v| v["frame_layouts"][0]["checksum"]["kind"] = json!("crc16"),
        "cannot be recomputed",
    );
    // the kinds of schema 1.2.0 are checked by the gate, but the operator values do not recompute them (issue 473)
    for kind in ["ones16", "inv_sum8_plus"] {
        refused(
            |v| {
                v["schema_version"] = json!("1.2.0");
                v["frame_layouts"][0]["checksum"]["kind"] = json!(kind);
            },
            kind,
        );
    }
}

#[test]
fn an_optional_slot_with_a_default_and_a_contiguous_one_of_load() {
    let mut v = base();
    slot(&mut v)["required"] = json!(false);
    slot(&mut v)["default"] = json!(5);
    v["write_set"][0]["match"]["where"][0]["payload"][1] =
        json!({"field": "unit", "one_of": [1, 2, 3, 4, 5, 6, 7, 8, 9, 10000, 11000]});
    assert!(load(&v).is_err());
    v["write_set"][0]["match"]["where"][0]["payload"][1] =
        json!({"field": "unit", "one_of": (1..=9999).collect::<Vec<u64>>()});
    assert_eq!(load(&v).unwrap().slots()[0].default, Some(5));
}

fn identity(model: &str, firmware: &str) -> Identity {
    Identity {
        model: model.into(),
        firmware: firmware.into(),
        size: 0,
    }
}

fn supplied(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn slots_are_scoped_by_model_and_firmware() {
    let set = load(&base()).unwrap();
    assert_eq!(set.for_identity(&identity("M1", "F1")).len(), 1);
    assert!(set.for_identity(&identity("M1", "F2")).is_empty());
    assert!(set.for_identity(&identity("M2", "F1")).is_empty());
    let mut v = base();
    slot(&mut v).as_object_mut().unwrap().remove("firmware");
    assert_eq!(
        load(&v).unwrap().for_identity(&identity("M1", "any")).len(),
        1
    );
}

#[test]
fn the_check_refuses_missing_invalid_and_unknown_values() {
    let slots = load(&base()).unwrap().for_identity(&identity("M1", "F1"));
    let e = check(&slots, &supplied(&[])).unwrap_err();
    assert_eq!((e.code, e.key.as_str()), (MISSING, "unit_id"));
    assert!(e.message.contains("uint") && e.message.contains("1..=9999"));
    for bad in [
        "0",
        "10000",
        "-1",
        "+5",
        "1.5",
        "",
        "abc",
        "99999999999999999999999",
    ] {
        let e = check(&slots, &supplied(&[("unit_id", bad)])).unwrap_err();
        assert_eq!(e.code, INVALID, "{bad:?}");
        assert!(e.to_string().starts_with(INVALID));
    }
    let e = check(&slots, &supplied(&[("unit_id", "5"), ("other", "1")])).unwrap_err();
    assert_eq!((e.code, e.key.as_str()), (UNKNOWN, "other"));
    let ok = check(&slots, &supplied(&[("unit_id", "0042")])).unwrap();
    assert_eq!(ok.get("unit_id"), Some(42));
    assert_eq!(ok.iter().collect::<Vec<_>>(), vec![("unit_id", 42)]);
    assert!(!ok.is_empty());
    assert!(check(&[], &supplied(&[])).unwrap().is_empty());
}

#[test]
fn an_optional_slot_takes_its_declared_default() {
    let mut v = base();
    slot(&mut v)["required"] = json!(false);
    slot(&mut v)["default"] = json!(77);
    let slots = load(&v).unwrap().for_identity(&identity("M1", "F1"));
    assert_eq!(
        check(&slots, &supplied(&[])).unwrap().get("unit_id"),
        Some(77)
    );
}

#[test]
fn fill_encodes_the_value_at_the_declared_width_and_order_with_the_checksum_valid() {
    let slots = load(&base()).unwrap().for_identity(&identity("M1", "F1"));
    let frame = [0x55, 7, 0, 0, 0];
    let out = slots[0].fill(&frame, 0x1234).unwrap();
    assert_eq!(&out[..4], &[0x55, 7, 0x34, 0x12]);
    assert_eq!(out[4], out[..4].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
    assert_eq!(slots[0].fill(&frame, 0x1_0000), None);
    assert_eq!(slots[0].fill(&frame[..3], 1), None);
}

fn slot_ok(v: &Value) -> bool {
    let mut full = v.clone();
    full["evidence"] = json!("?");
    full["source"] = json!(["capture"]);
    rigpack_spec::schema::validate_def("protocol.schema.json", "operator_value", &full, "slot")
        .is_ok()
}

#[test]
fn the_schema_accepts_a_valid_slot_and_refuses_one_that_lacks_a_member() {
    let ok = base()["operator_values"][0].clone();
    assert!(slot_ok(&ok));
    for gone in [
        "key", "rule", "field", "type", "min", "max", "required", "models", "step", "layout",
    ] {
        let mut v = ok.clone();
        v.as_object_mut().unwrap().remove(gone);
        assert!(!slot_ok(&v), "{gone}");
    }
    // an optional slot needs a default; a required one needs none
    let mut optional = ok.clone();
    optional["required"] = json!(false);
    assert!(!slot_ok(&optional));
    optional["default"] = json!(5);
    assert!(slot_ok(&optional));
    let mut other_type = ok;
    other_type["type"] = json!("text");
    assert!(!slot_ok(&other_type));
}

#[test]
fn the_demo_protocol_has_no_slots() {
    assert!(crate::testkit::demo_protocol().operator_values().is_empty());
    assert!(load(&crate::testkit::demo_json()).unwrap().is_empty());
}

#[test]
fn every_part_of_a_slot_is_in_the_declaration_compare() {
    let first = |edit: &dyn Fn(&mut Value)| {
        let mut v = base();
        edit(&mut v);
        load(&v).unwrap().slots()[0].clone()
    };
    let base_slot = first(&|_| {});
    assert!(base_slot.same_declaration(&first(&|_| {})));
    type Edit = Box<dyn Fn(&mut Value)>;
    let edits: Vec<(&str, Edit)> = vec![
        ("key", Box::new(|v| slot(v)["key"] = json!("other"))),
        (
            "models",
            Box::new(|v| {
                slot(v)["models"] = json!(["M1", "M2"]);
                v["write_set"][0]["targets"] = json!(["M1", "M2"]);
            }),
        ),
        (
            "firmware",
            Box::new(|v| slot(v)["firmware"] = json!(["F2"])),
        ),
        ("min", Box::new(|v| slot(v)["min"] = json!(2))),
        ("max", Box::new(|v| slot(v)["max"] = json!(9000))),
        (
            "required",
            Box::new(|v| {
                slot(v)["required"] = json!(false);
                slot(v)["default"] = json!(5);
            }),
        ),
        ("doc", Box::new(|v| slot(v)["doc"] = json!("Another text."))),
        (
            "step",
            Box::new(|v| {
                v["steps"] = json!([{"key": "stamp"}, {"key": "stamp2"}]);
                slot(v)["step"] = json!("stamp2");
            }),
        ),
        (
            "rule",
            Box::new(|v| {
                v["write_set"][0]["id"] = json!("wr_other");
                slot(v)["rule"] = json!("wr_other");
            }),
        ),
        (
            "layout",
            Box::new(|v| {
                v["frame_layouts"][0]["key"] = json!("outer2");
                v["write_set"][0]["match"]["layout"] = json!("outer2");
                slot(v)["layout"] = json!("outer2");
            }),
        ),
        // the same field without its layout name
        ("field", Box::new(|v| slot(v)["field"] = json!("unit"))),
    ];
    for (what, edit) in edits {
        let mut v = base();
        edit(&mut v);
        let set = load(&v).unwrap();
        assert!(
            !base_slot.same_declaration(&set.slots()[0]),
            "{what} is in the compare"
        );
    }
    let optional = |default: u64| {
        first(&|v| {
            slot(v)["required"] = json!(false);
            slot(v)["default"] = json!(default);
        })
    };
    assert!(optional(5).same_declaration(&optional(5)));
    assert!(
        !optional(5).same_declaration(&optional(6)),
        "default is in the compare"
    );
    // the parts are public, so a hook can change one alone
    let mut other = base_slot.clone();
    other.required = false;
    assert!(
        !base_slot.same_declaration(&other),
        "required is in the compare"
    );
}

#[test]
fn the_frame_layouts_are_left_out_of_the_declaration_compare() {
    // the target field one byte further: the declaration is the same, the filled bytes are not
    let mut v = base();
    v["frame_layouts"][1]["fields"][1]["offset"] = json!(2);
    let (a, b) = (load(&base()).unwrap(), load(&v).unwrap());
    assert!(a.slots()[0].same_declaration(&b.slots()[0]));
    let frame = [0x55, 7, 0, 0, 0, 0];
    assert_ne!(a.slots()[0].fill(&frame, 5), b.slots()[0].fill(&frame, 5));
}
