//! Unit tests of the field dependency rules (schema 0.1.12). Each refusal has its own test and the message names the key
//! of the rule and the key of the field.

use serde_json::{json, Value};

use super::tests::{build, err, marks, with};
use crate::Spec;

/// The demo spec with a record `demo.item` of seven fields (an enum, a flag, a number with a default, a text) and
/// two rules.
fn files() -> Vec<(&'static str, Value)> {
    with(super::tests::demo(), "fields.json", |f| {
        f["schema_version"] = json!("0.1.12");
        f["records"][1]["size"] = json!(9);
        let fields = f["fields"].as_array_mut().unwrap();
        for x in [
            json!({"key": "demo.item.mode", "record": "demo.item", "offset": 2, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "mode", "enum": "demo.magic"}),
            json!({"key": "demo.item.on", "record": "demo.item", "offset": 3, "size": 1, "type": "flag",
                   "mask": "0x01", "kind": "decoded", "doc_key": "on"}),
            json!({"key": "demo.item.rest", "record": "demo.item", "offset": 3, "size": 1, "type": "bits",
                   "mask": "0xFE", "kind": "unknown"}),
            json!({"key": "demo.item.n", "record": "demo.item", "offset": 4, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "n", "range": {"min": 0, "max": 10}, "default": 5}),
            json!({"key": "demo.item.m", "record": "demo.item", "offset": 5, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "m"}),
            json!({"key": "demo.item.t", "record": "demo.item", "offset": 6, "size": 2, "type": "ascii",
                   "kind": "decoded", "doc_key": "t", "default": "ab"}),
            json!({"key": "demo.item.z", "record": "demo.item", "offset": 8, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "z", "derived": true}),
        ] {
            fields.push(marks(x));
        }
        f["dependencies"] = json!([
            marks(
                json!({"key": "demo.r_n", "record": "demo.item", "field": "demo.item.n",
                "condition": {"field": "demo.item.mode", "op": "eq", "value": "ONE"}})
            ),
            marks(
                json!({"key": "demo.r_mode", "record": "demo.item", "field": "demo.item.mode",
                "effects": [
                    {"target": "demo.item.m", "set": 3, "when": {"op": "in", "values": ["TWO"]}},
                    {"target": "demo.item.n", "reset": true}
                ]})
            ),
        ]);
    })
}

fn dep_err(edit: impl FnOnce(&mut Value)) -> String {
    err(build(with(files(), "fields.json", edit)))
}

/// A message that names the rule key and the field key.
fn names(msg: &str, rule: &str, field: &str) {
    assert!(msg.contains(rule), "{msg}");
    assert!(msg.contains(field), "{msg}");
}

#[test]
fn rules_load_and_answer_lookups() {
    let s: Spec = build(files()).expect("loads");
    assert_eq!(s.dependencies.len(), 2);
    assert_eq!(s.dependencies_of("demo.item", "demo.item.n").count(), 1);
    assert_eq!(s.dependencies_of("demo.item", "demo.item.m").count(), 0);
    assert!(build(super::tests::demo()).unwrap().dependencies.is_empty());
}

#[test]
fn a_dictionary_of_schema_0_1_11_without_rules_still_loads() {
    let f = with(super::tests::demo(), "fields.json", |f| {
        f["schema_version"] = json!("0.1.11");
    });
    build(f).expect("loads");
}

#[test]
fn comparisons_hold_for_every_kind_of_value() {
    use crate::Comparison;
    let c = |op: &str, value: Option<Value>, values: Option<Vec<Value>>| Comparison {
        op: op.into(),
        value,
        values,
    };
    for (v, yes, no) in [
        (json!("ONE"), json!("ONE"), json!("TWO")),
        (json!(true), json!(true), json!(false)),
        (json!(4), json!(4), json!(5)),
        (json!("ab"), json!("ab"), json!("cd")),
    ] {
        assert!(c("eq", Some(yes.clone()), None).holds(&v));
        assert!(!c("eq", Some(no.clone()), None).holds(&v));
        assert!(c("ne", Some(no.clone()), None).holds(&v));
        assert!(!c("ne", Some(yes.clone()), None).holds(&v));
        assert!(c("in", None, Some(vec![no.clone(), yes.clone()])).holds(&v));
        assert!(!c("in", None, Some(vec![no.clone()])).holds(&v));
        assert!(c("not_in", None, Some(vec![no.clone()])).holds(&v));
        assert!(!c("not_in", None, Some(vec![yes.clone()])).holds(&v));
    }
    assert!(!c("nope", Some(json!(1)), None).holds(&json!(1)));
}

#[test]
fn a_rule_may_use_a_flag_a_number_and_a_text() {
    let ok = |edit: fn(&mut Value)| {
        build(with(files(), "fields.json", edit)).expect("loads");
    };
    ok(|f| {
        f["dependencies"][0]["condition"] =
            json!({"field": "demo.item.on", "op": "ne", "value": true});
    });
    ok(|f| {
        f["dependencies"][0]["condition"] =
            json!({"field": "demo.item.m", "op": "not_in", "values": [1, 2]});
    });
    ok(|f| {
        f["dependencies"][0]["condition"] =
            json!({"field": "demo.item.t", "op": "eq", "value": "xy"});
    });
}

#[test]
fn a_duplicate_rule_key_is_refused() {
    let m = dep_err(|f| f["dependencies"][1]["key"] = json!("demo.r_n"));
    names(&m, "demo.r_n", "defined twice");
}

#[test]
fn an_unknown_record_is_refused() {
    let m = dep_err(|f| f["dependencies"][0]["record"] = json!("demo.nope"));
    names(&m, "demo.r_n", "demo.nope");
}

#[test]
fn an_unknown_governed_field_is_refused() {
    let m = dep_err(|f| f["dependencies"][0]["field"] = json!("demo.item.nope"));
    names(&m, "demo.r_n", "demo.item.nope");
}

#[test]
fn an_unknown_condition_field_is_refused() {
    let m = dep_err(|f| f["dependencies"][0]["condition"]["field"] = json!("demo.item.nope"));
    names(&m, "demo.r_n", "demo.item.nope");
}

#[test]
fn an_unknown_target_is_refused() {
    let m = dep_err(|f| f["dependencies"][1]["effects"][0]["target"] = json!("demo.item.nope"));
    names(&m, "demo.r_mode", "demo.item.nope");
}

#[test]
fn a_field_of_another_record_is_refused() {
    let m = dep_err(|f| f["dependencies"][0]["condition"]["field"] = json!("demo.head.count"));
    names(&m, "demo.r_n", "demo.head.count");
    let m = dep_err(|f| f["dependencies"][1]["effects"][0]["target"] = json!("demo.head.count"));
    names(&m, "demo.r_mode", "demo.head.count");
    let m = dep_err(|f| f["dependencies"][0]["field"] = json!("demo.head.count"));
    names(&m, "demo.r_n", "demo.head.count");
}

#[test]
fn a_file_only_attribute_key_is_refused() {
    let m = dep_err(|f| {
        f["dependencies"][0]["condition"]["field"] = json!("demo.note");
        f["attributes"] = json!([]);
    });
    names(&m, "demo.r_n", "demo.note");
}

#[test]
fn a_value_that_does_not_fit_the_field_is_refused() {
    // an unknown enum name, a wrong kind, outside the range
    let m = dep_err(|f| f["dependencies"][0]["condition"]["value"] = json!("NINE"));
    names(&m, "demo.r_n", "demo.item.mode");
    let m = dep_err(|f| f["dependencies"][0]["condition"]["value"] = json!(1));
    names(&m, "demo.r_n", "demo.item.mode");
    let m = dep_err(|f| f["dependencies"][1]["effects"][0]["set"] = json!(true));
    names(&m, "demo.r_mode", "demo.item.m");
    let m = dep_err(|f| {
        f["dependencies"][1]["effects"][1] = json!({"target": "demo.item.n", "set": 11});
    });
    names(&m, "demo.r_mode", "demo.item.n");
    let m = dep_err(|f| f["dependencies"][1]["effects"][0]["set"] = json!("x"));
    names(&m, "demo.r_mode", "demo.item.m");
    let m = dep_err(|f| {
        f["dependencies"][0]["condition"] =
            json!({"field": "demo.item.on", "op": "eq", "value": "yes"});
    });
    names(&m, "demo.r_n", "demo.item.on");
    let m = dep_err(|f| {
        f["dependencies"][1]["effects"][0]["when"] = json!({"op": "eq", "value": "NINE"});
    });
    names(&m, "demo.r_mode", "demo.item.mode");
}

#[test]
fn a_comparison_of_the_wrong_shape_is_refused() {
    let m = dep_err(|f| f["dependencies"][0]["condition"]["op"] = json!("in"));
    names(&m, "demo.r_n", "demo.item.mode");
    let m = dep_err(|f| {
        f["dependencies"][1]["effects"][0]["when"] = json!({"op": "eq", "values": ["TWO"]});
    });
    names(&m, "demo.r_mode", "demo.item.m");
}

#[test]
fn a_read_only_target_or_governed_field_is_refused() {
    let m = dep_err(|f| f["dependencies"][1]["effects"][0]["target"] = json!("demo.item.z"));
    names(&m, "demo.r_mode", "demo.item.z");
    let m = dep_err(|f| f["dependencies"][0]["field"] = json!("demo.item.z"));
    names(&m, "demo.r_n", "demo.item.z");
}

#[test]
fn a_reset_of_a_field_without_a_default_is_refused() {
    let m = dep_err(|f| {
        f["dependencies"][1]["effects"][1] = json!({"target": "demo.item.m", "reset": true});
    });
    names(&m, "demo.r_mode", "demo.item.m");
}

#[test]
fn an_effect_needs_exactly_one_of_set_and_reset_in_the_schema() {
    let m = dep_err(|f| {
        f["dependencies"][1]["effects"][1] = json!({"target": "demo.item.n"});
    });
    assert!(m.contains("effects"), "{m}");
}

#[test]
fn an_unknown_property_or_comparison_is_refused_by_the_schema() {
    dep_err(|f| f["dependencies"][0]["extra"] = json!(1));
    dep_err(|f| f["dependencies"][0]["condition"]["op"] = json!("gt"));
    dep_err(|f| f["dependencies"][1]["effects"][0]["when"]["op"] = json!("gt"));
}

#[test]
fn a_rule_on_itself_is_a_cycle() {
    let m = dep_err(|f| f["dependencies"][0]["condition"]["field"] = json!("demo.item.n"));
    names(&m, "demo.r_n", "demo.item.n");
    let m = dep_err(|f| f["dependencies"][1]["effects"][0]["target"] = json!("demo.item.mode"));
    names(&m, "demo.r_mode", "demo.item.mode");
}

#[test]
fn rules_that_form_a_cycle_through_two_rules_are_refused() {
    // n is governed by mode, and a change of n sets mode: mode -> n -> mode
    let m = dep_err(|f| {
        f["dependencies"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.r_back", "record": "demo.item", "field": "demo.item.n",
            "effects": [{"target": "demo.item.mode", "set": "ONE"}]
        })));
    });
    assert!(m.contains("cycle"), "{m}");
    assert!(
        m.contains("demo.item.mode") || m.contains("demo.item.n"),
        "{m}"
    );
}
