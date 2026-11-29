//! Unit tests of the evaluation of field dependency rules on the mini spec of the testkit: the header record has a
//! number with a range (`level`), an enum (`mode`) and a text (`name`).

use serde_json::{json, Map, Value};

use rigpack_spec::Spec;

use super::*;
use crate::testkit::mini;

const REC: &str = "mini.header";

fn spec() -> &'static Spec {
    let mut files = mini::files();
    files[0].1["schema_version"] = json!("0.1.12");
    files[0].1["dependencies"] = json!([
        {"key": "mini.r_level", "record": REC, "field": "mini.header.level",
         "condition": {"field": "mini.header.mode", "op": "eq", "value": "a"},
         "evidence": "E", "source": ["capture"]},
        {"key": "mini.r_name", "record": REC, "field": "mini.header.name",
         "condition": {"field": "mini.header.level", "op": "in", "values": [1, 2, 3]},
         "evidence": "E", "source": ["capture"]},
        {"key": "mini.r_mode", "record": REC, "field": "mini.header.mode",
         "effects": [
            {"target": "mini.header.level", "set": 9, "when": {"op": "ne", "value": "a"}},
            {"target": "mini.header.name", "reset": true, "when": {"op": "not_in", "values": ["a"]}}],
         "evidence": "E", "source": ["capture"]}
    ]);
    mini::spec(files).expect("the mini spec with rules loads")
}

fn rec(mode: &str, level: i64, name: &str) -> Map<String, Value> {
    json!({"mode": mode, "level": level, "name": name})
        .as_object()
        .unwrap()
        .clone()
}

#[test]
fn eq_decides_an_enum_condition() {
    let s = spec();
    assert!(blocked_by(s, REC, "level", &rec("a", 5, "xy")).is_none());
    let b = blocked_by(s, REC, "level", &rec("b", 5, "xy")).unwrap();
    assert_eq!((b.rule.as_str(), b.by.as_str()), ("mini.r_level", "mode"));
}

#[test]
fn in_decides_a_numeric_condition() {
    let s = spec();
    assert!(blocked_by(s, REC, "name", &rec("a", 2, "xy")).is_none());
    let b = blocked_by(s, REC, "name", &rec("a", 7, "xy")).unwrap();
    assert_eq!(b.by, "level");
}

#[test]
fn a_field_without_a_rule_is_always_editable() {
    let s = spec();
    assert!(blocked_by(s, REC, "pin", &rec("b", 0, "")).is_none());
    assert!(blocked_by(s, REC, "mode", &rec("b", 0, "")).is_none());
}

#[test]
fn a_missing_condition_value_blocks() {
    let s = spec();
    assert!(blocked_by(s, REC, "level", &Map::new()).is_some());
}

#[test]
fn the_declared_condition_and_effects_are_dictionary_data() {
    let s = spec();
    let level = s.field("mini.header.level").unwrap();
    let c = condition_info(s, level).unwrap();
    assert_eq!(c.field, "mode");
    assert_eq!(c.comparison.op, "eq");
    assert_eq!(c.comparison.value, Some(json!("a")));
    assert!(effect_infos(s, level).is_empty());
    let mode = s.field("mini.header.mode").unwrap();
    assert!(condition_info(s, mode).is_none());
    let e = effect_infos(s, mode);
    assert_eq!(e.len(), 2);
    assert_eq!(
        (e[0].target.as_str(), e[0].action.as_str()),
        ("level", "set")
    );
    assert_eq!(e[1].action, "reset");
    assert_eq!(e[1].value, None);
    assert_eq!(e[0].when.as_ref().unwrap().op, "ne");
}

#[test]
fn side_effects_fire_on_a_matching_change() {
    let s = spec();
    let cur = rec("a", 5, "zz");
    let ch = vec![("mode".to_owned(), json!("b"))];
    let mut req = Map::new();
    req.insert("mode".into(), json!("b"));
    let e = side_effects(s, REC, &ch, &req, &cur);
    assert_eq!(e.len(), 2);
    assert_eq!(
        e[0],
        AppliedEffect {
            target: "level".into(),
            action: "set".into(),
            old: json!(5),
            new: json!(9),
            cause: "mode".into()
        }
    );
    assert_eq!(
        (e[1].target.as_str(), e[1].action.as_str()),
        ("name", "reset")
    );
    assert_eq!(e[1].new, json!("xy"));
    assert_eq!(e[1].old, json!("zz"));
}

#[test]
fn a_comparison_that_does_not_match_fires_nothing() {
    let s = spec();
    let cur = rec("b", 5, "xy");
    let ch = vec![("mode".to_owned(), json!("a"))];
    let mut req = Map::new();
    req.insert("mode".into(), json!("a"));
    assert!(side_effects(s, REC, &ch, &req, &cur).is_empty());
}

#[test]
fn a_requested_target_overrides_the_side_effect() {
    let s = spec();
    let cur = rec("a", 5, "zz");
    let ch = vec![
        ("mode".to_owned(), json!("b")),
        ("level".to_owned(), json!(2)),
    ];
    let mut req = Map::new();
    req.insert("mode".into(), json!("b"));
    req.insert("level".into(), json!(2));
    let e = side_effects(s, REC, &ch, &req, &cur);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].target, "name");
}

#[test]
fn a_target_that_would_not_change_is_not_reported() {
    let s = spec();
    let cur = rec("a", 9, "zz");
    let ch = vec![("mode".to_owned(), json!("b"))];
    let mut req = Map::new();
    req.insert("mode".into(), json!("b"));
    let e = side_effects(s, REC, &ch, &req, &cur);
    assert_eq!(e.len(), 1);
    assert_eq!(e[0].target, "name");
}
