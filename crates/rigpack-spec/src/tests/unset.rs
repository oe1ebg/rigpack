//! The loader checks and the range test of `unset_value` (ADR 0052, fields schema 1.4.0, SPEC R6.5).

use serde_json::{json, Value};

use crate::tests::{build, demo, err, marks, with};
use crate::Spec;

/// The demo spec with `demo.head.count` (u8) in the range 1 to 9 and the unset value 0; `edit` changes the fields.
fn files(version: &str, edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!(version);
        f["fields"][3]["range"] = json!({"min": 1, "max": 9});
        f["fields"][3]["unset_value"] = json!(0);
        edit(f);
    })
}

fn count(s: &Spec) -> &crate::Field {
    s.field("demo.head.count").unwrap()
}

#[test]
fn a_field_with_an_unset_value_loads_and_exposes_it() {
    let s = build(files("1.4.0", |_| {})).expect("loads");
    assert_eq!(count(&s).unset_value, Some(0));
    assert_eq!(s.field("demo.item.v").unwrap().unset_value, None);
    assert!(build(demo())
        .unwrap()
        .fields
        .iter()
        .all(|f| f.unset_value.is_none()));
}

#[test]
fn an_older_schema_version_refuses_the_property_and_names_it_and_the_field() {
    for version in ["1.0.0", "1.3.0"] {
        let m = err(build(files(version, |_| {})));
        assert!(m.contains("unset_value"), "{m}");
        assert!(m.contains("demo.head.count"), "{m}");
        assert!(m.contains("1.4.0"), "{m}");
    }
}

#[test]
fn a_wrong_declaration_is_refused_and_names_the_field() {
    type Edit = fn(&mut Value);
    let cases: [(&str, Edit); 10] = [
        ("no range", |f| {
            f["fields"][3].as_object_mut().unwrap().remove("range");
        }),
        ("inside the range", |f| {
            f["fields"][3]["unset_value"] = json!(5)
        }),
        ("on the lowest value", |f| {
            f["fields"][3]["unset_value"] = json!(1)
        }),
        ("off the step grid inside min to max", |f| {
            f["fields"][3]["range"] = json!({"min": 2, "max": 8, "step": 2});
            f["fields"][3]["unset_value"] = json!(3);
        }),
        ("ascii", |f| f["fields"][3]["type"] = json!("ascii")),
        ("above the type", |f| {
            f["fields"][3]["unset_value"] = json!(256)
        }),
        ("below the type", |f| {
            f["fields"][3]["unset_value"] = json!(-1)
        }),
        ("with enum", |f| {
            f["fields"][3]["enum"] = json!("demo.magic")
        }),
        ("with zero_value", |f| {
            f["fields"][3]["zero_value"] = json!("off")
        }),
        ("with value_select", |f| {
            f["fields"][3]["value_select"] = json!({
                "selector": "demo.head.mode",
                "cases": [{"value": 1, "enum": "demo.magic"}]
            });
        }),
    ];
    for (what, edit) in cases {
        let m = err(build(files("1.4.0", edit)));
        assert!(m.contains("demo.head.count"), "{what}: {m}");
        assert!(m.contains("unset_value"), "{what}: {m}");
    }
}

#[test]
fn a_scaled_unset_value_must_be_a_stored_value() {
    let ok = |f: &mut Value| {
        f["fields"][3]["scale"] = json!(5);
        f["fields"][3]["range"] = json!({"min": 5, "max": 45});
        f["fields"][3]["unset_value"] = json!(1275);
    };
    build(files("1.4.0", ok)).expect("255 times 5 is a stored value");
    for value in [1280, 1277] {
        let m = err(build(files("1.4.0", move |f| {
            ok(f);
            f["fields"][3]["unset_value"] = json!(value);
        })));
        assert!(m.contains("does not fit"), "{value}: {m}");
    }
}

#[test]
fn a_masked_unset_value_must_fit_the_mask() {
    let masked = |value: i64| {
        move |f: &mut Value| {
            f["fields"][3]["mask"] = json!("0x0F");
            f["fields"][3]["unset_value"] = json!(value);
        }
    };
    build(files("1.4.0", masked(15))).expect("15 fits the mask 0x0F");
    for value in [16, 200] {
        let m = err(build(files("1.4.0", masked(value))));
        assert!(m.contains("does not fit"), "{value}: {m}");
    }
}

#[test]
fn the_range_test_is_one_function_for_a_value_inside_the_unset_value_and_the_rest() {
    let s = build(files("1.4.0", |_| {})).unwrap();
    let f = count(&s);
    // inside the range, exactly the unset value, outside and not the unset value
    assert!(f.in_range_or_unset(1.0, true) && f.in_range_or_unset(9.0, true));
    assert!(f.in_range_or_unset(0.0, true));
    assert!(!f.in_range_or_unset(10.0, true) && !f.in_range_or_unset(-1.0, false));
    assert!(f.inside_range(5.0) && !f.inside_range(0.0));
    // a field without unset_value: the value 0 is outside the range
    let plain = build(files("1.4.0", |f| {
        f["fields"][3]
            .as_object_mut()
            .unwrap()
            .remove("unset_value");
    }))
    .unwrap();
    assert!(!count(&plain).in_range_or_unset(0.0, true));
    assert!(count(&plain).in_range_or_unset(5.0, true));
    // a field without a range accepts every number
    let item = plain.field("demo.item.v").unwrap();
    assert!(item.in_range_or_unset(123456.0, true));
    // the step grid: an unset value off the grid passes, another value off the grid does not
    let grid = build(files("1.4.0", |f| {
        f["fields"][3]["range"] = json!({"min": 2, "max": 8, "step": 2});
        f["fields"][3]["unset_value"] = json!(1);
    }))
    .unwrap();
    let g = count(&grid);
    assert!(g.in_range_or_unset(1.0, true) && g.in_range_or_unset(4.0, true));
    assert!(!g.in_range_or_unset(3.0, true));
    assert!(
        g.in_range_or_unset(3.0, false),
        "the grid is looked at only on request"
    );
    assert!(!g.in_range_or_unset(10.0, true));
}

/// The demo spec with a record `demo.item` of three more fields and rules on the number `n` (range 1 to 9, unset
/// value 0).
fn rules(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.4.0");
        f["records"][1]["size"] = json!(5);
        let fields = f["fields"].as_array_mut().unwrap();
        for x in [
            json!({"key": "demo.item.mode", "record": "demo.item", "offset": 2, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "mode", "enum": "demo.magic"}),
            json!({"key": "demo.item.n", "record": "demo.item", "offset": 3, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "n", "range": {"min": 1, "max": 9}, "unset_value": 0,
                   "default": 0}),
            json!({"key": "demo.item.m", "record": "demo.item", "offset": 4, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "m"}),
        ] {
            fields.push(marks(x));
        }
        f["dependencies"] = json!([
            marks(
                json!({"key": "demo.r_cond", "record": "demo.item", "field": "demo.item.m",
                "condition": {"field": "demo.item.n", "op": "eq", "value": 0}})
            ),
            marks(
                json!({"key": "demo.r_set", "record": "demo.item", "field": "demo.item.mode",
                "effects": [{"target": "demo.item.n", "set": 0}]})
            ),
            marks(
                json!({"key": "demo.r_when", "record": "demo.item", "field": "demo.item.n",
                "effects": [{"target": "demo.item.m", "set": 3, "when": {"op": "eq", "value": 0}}]})
            ),
        ]);
        edit(f);
    })
}

#[test]
fn a_rule_may_test_and_set_the_unset_value_and_no_other_value_outside_the_range() {
    build(rules(|_| {})).expect("the value 0 in a condition, a when and a set loads");
    for (what, edit, rule) in [
        (
            "condition",
            (|f: &mut Value| f["dependencies"][0]["condition"]["value"] = json!(10))
                as fn(&mut Value),
            "demo.r_cond",
        ),
        (
            "set",
            |f| f["dependencies"][1]["effects"][0]["set"] = json!(10),
            "demo.r_set",
        ),
        (
            "when",
            |f| f["dependencies"][2]["effects"][0]["when"]["value"] = json!(10),
            "demo.r_when",
        ),
    ] {
        let m = err(build(rules(edit)));
        assert!(
            m.contains(rule) && m.contains("outside the range"),
            "{what}: {m}"
        );
    }
}
