//! Unit tests of the `eligible` rule (ADR 0046 D5), data-free: a mini pack whose settings name a row, and the
//! comparison of two documents.

use serde_json::{json, Value};

use crate::check::codes;
use crate::edit_api::{
    channels_add, channels_get, channels_set, settings_get, settings_set, Outcome,
};
use crate::testkit::mini;
use crate::{Kit, Parsed};

/// The mini dictionary with a settings section whose `level` names a row (a 0-based position): a row with the tag `x`
/// or in the mode `c` is not eligible, 9 is a none value, and a change of `mode` to `b` sets `level` to 1.
fn files() -> Vec<(&'static str, Value)> {
    let mut files: Vec<(&'static str, Value)> = mini::files()
        .into_iter()
        .map(|(n, v)| {
            let text = v.to_string().replace("mini.header", "mini.settings");
            (n, serde_json::from_str(&text).unwrap())
        })
        .collect();
    let marks = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([marks(
        json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"})
    )]);
    f["references"] = json!([marks(json!({
        "key": "r.level", "field": "mini.settings.level", "path": "settings.level", "table": "t.rows",
        "none": [9], "on_delete": "clear",
        "eligible": [
            {"field": "mini.row.tag", "op": "ne", "value": "x"},
            {"field": "mini.row.mode", "op": "in", "values": ["a", "b"]}
        ]
    }))]);
    f["dependencies"] = json!([marks(json!({
        "key": "d.mode", "record": "mini.settings", "field": "mini.settings.mode",
        "effects": [{"target": "mini.settings.level", "set": 1, "when": {"op": "eq", "value": "b"}}]
    }))]);
    files
}

fn setup() -> (Kit, Parsed) {
    let kit = mini::kit(vec![mini::pack("mini", files())]);
    // rows: 0 is eligible, 1 fails the tag only, 2 fails the mode only, 3 is eligible
    let rows = [(1, 0, b'a'), (2, 0, b'x'), (3, 2, b'c'), (4, 1, b'd')];
    let parsed = kit.parse(&mini::image("M1", rows, [0x5A; 4])).unwrap();
    (kit, parsed)
}

fn refused(o: &Outcome, path: &str) {
    assert!(!o.applied && o.document.is_none(), "{:?}", o.findings);
    let got: Vec<_> = o
        .findings
        .iter()
        .map(|f| (f.code.as_str(), f.rule.as_str(), f.path.as_deref()))
        .collect();
    assert_eq!(got, [(codes::INELIGIBLE_TARGET, "r.level", Some(path))]);
}

#[test]
fn a_settings_call_takes_only_a_target_that_meets_every_condition() {
    let (kit, p) = setup();
    // the stored level 5 names no row
    for bad in [1, 2] {
        let r = settings_set(&kit, &p, "level", &json!(bad)).unwrap();
        refused(&r.outcome, "settings.level");
        assert!(r.effects.is_empty());
    }
    for good in [0, 3, 9] {
        let r = settings_set(&kit, &p, "level", &json!(good)).unwrap();
        assert!(r.outcome.applied, "{good}: {:?}", r.outcome.findings);
    }
    // a declared side effect that sets an ineligible target
    let r = settings_set(&kit, &p, "mode", &json!("b")).unwrap();
    refused(&r.outcome, "settings.level");
}

#[test]
fn a_stored_ineligible_target_stays_and_a_referenced_target_cannot_become_one() {
    let (kit, p) = setup();
    let set = |p: &Parsed, level: i64| settings_set(&kit, p, "level", &json!(level)).unwrap();
    let named = |level| kit.parse(&set(&p, level).outcome.bytes.unwrap()).unwrap();
    // row 0 is named: its tag and its mode cannot break a condition
    let p0 = named(0);
    for values in [json!({"tag": "x"}), json!({"mode": "c"})] {
        let r = channels_set(&kit, &p0, "t.rows", 0, &values).unwrap();
        refused(&r.outcome, "settings.level");
        assert!(r.changed.is_empty());
    }
    let r = channels_set(&kit, &p0, "t.rows", 1, &json!({"tag": "x"})).unwrap();
    assert!(r.outcome.applied, "another row");
    // an image that stores level 1, an ineligible row
    let mut bytes = mini::image(
        "M1",
        [(1, 0, b'a'), (2, 0, b'x'), (3, 2, b'c'), (4, 1, b'd')],
        [0x5A; 4],
    );
    bytes[4] = 1;
    let p1 = kit.parse(&bytes).unwrap();
    for (key, value) in [("level", json!(1)), ("name", json!("zz"))] {
        let r = settings_set(&kit, &p1, key, &value).unwrap();
        assert!(r.outcome.applied, "{key}: {:?}", r.outcome.findings);
        assert_eq!(r.outcome.bytes.unwrap()[4], 1);
    }
    let r = channels_set(&kit, &p1, "t.rows", 1, &json!({"freq": 7})).unwrap();
    assert!(r.outcome.applied, "the row was ineligible before");
}

#[test]
fn an_add_keeps_the_stored_values_and_the_get_functions_show_the_rule() {
    let (kit, p) = setup();
    let got = settings_get(&kit, &p, Some("level")).unwrap();
    let references = serde_json::to_value(&got.settings[0]).unwrap()["references"].clone();
    assert_eq!(
        references,
        json!([{"list": "t.rows", "base": 0, "none": [9], "eligible": [
            {"field": "tag", "op": "ne", "value": "x", "values": null},
            {"field": "mode", "op": "in", "value": null, "values": ["a", "b"]}
        ]}])
    );
    let other = settings_get(&kit, &p, Some("name")).unwrap();
    assert!(other.settings[0].field.references.is_none());
    let columns = channels_get(&kit, &p, "t.rows").unwrap().columns;
    assert!(columns.iter().all(|c| c.references.is_none()));
    // the rows region has a fixed count: the refusal of the build is not one of the rule
    assert!(
        channels_add(&kit, &p, "t.rows", &json!({}), None).map_or(true, |r| r
            .outcome
            .findings
            .iter()
            .all(|f| f.code != codes::INELIGIBLE_TARGET))
    );
}

/// Position rows, and slots whose `freq` names a row: a row with the tag `x` is not eligible.
#[test]
fn only_a_new_name_or_a_lost_eligibility_of_a_live_value_is_broken() {
    let mut files = mini::files();
    let marks = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([
        marks(
            json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"})
        ),
        marks(
            json!({"key": "t.slots", "path": "slots", "record": "mini.row", "identity": "slot",
            "live": "live"})
        ),
    ]);
    f["references"] = json!([marks(json!({
        "key": "r.freq", "field": "mini.row.freq", "path": "slots.*.freq", "table": "t.rows", "none": [9],
        "on_delete": "clear", "eligible": [{"field": "mini.row.tag", "op": "ne", "value": "x"}]
    }))]);
    let spec = mini::spec(files).expect("loads");
    let doc = |tag: &str, first: Value, second: Value| {
        json!({"rows": [{"tag": tag}, {"tag": "x"}], "slots": [{"freq": first}, {"freq": second}],
            "live": [0]})
    };
    let paths = |before: &Value, after: &Value| -> Vec<String> {
        super::broken(spec, before, after)
            .iter()
            .map(|b| b.path.join("."))
            .collect()
    };
    // the slot that is not live is no referrer
    let lost = paths(&doc("a", json!(0), json!(0)), &doc("x", json!(0), json!(0)));
    assert_eq!(lost, ["slots.0.freq"]);
    // a list that holds an ineligible target: the same, fewer and eligible ones more are fine, the same one more is not
    let before = doc("a", json!([1]), json!(9));
    for list in [json!([1]), json!([]), json!([1, 0, 9])] {
        assert!(paths(&before, &doc("a", list, json!(9))).is_empty());
    }
    let more = paths(&before, &doc("a", json!([1, 1]), json!(9)));
    assert_eq!(more, ["slots.0.freq"]);
}

/// A text counts as the field gives it back after a build: trailing padding does not hide an ineligible value.
#[test]
fn a_text_is_judged_without_its_trailing_padding() {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let tag = f["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|x| x["key"] == "mini.row.tag")
        .unwrap();
    tag["padding"] = json!("0x20");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    f["references"] = json!([{"key": "r.freq", "field": "mini.row.freq", "path": "rows.*.freq", "table": "t.rows",
        "none": [9], "on_delete": "clear", "eligible": [{"field": "mini.row.tag", "op": "ne", "value": ""}],
        "evidence": "E", "source": ["capture"]}]);
    let spec = mini::spec(files).expect("loads");
    let doc = |tag: &str| json!({"rows": [{"tag": tag, "freq": 0}]});
    assert_eq!(super::broken(spec, &doc("a"), &doc(" ")).len(), 1);
    assert!(super::broken(spec, &doc("a"), &doc("b")).is_empty());
}
