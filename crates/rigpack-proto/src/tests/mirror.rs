//! The mirrored live item (schema 0.3.30): the loader checks inside the protocol, the checks against the pack's spec and
//! the mapping of the selector value and the mirrored value to the channel instance and field.

use rigpack_pack_toyclone::toyclone_spec;
use serde_json::{json, Value};

use crate::testkit::demo_json;
use crate::{mirror_target, MirrorError, Protocol};

fn doc() -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.30");
    v["items"].as_array_mut().unwrap().push(json!({
        "key": "tone", "get": "T?", "set": "T {value}", "answer_prefix": "T=", "set_answer": "OK",
        "mirror": {"record": "tc.channel_a", "field": "tc.channel_a.tone", "selector": "gain"},
        "evidence": "?", "source": ["capture"]
    }));
    v
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, String> {
    let mut v = doc();
    edit(&mut v);
    Protocol::from_value(&v).map_err(|e| e.to_string())
}

fn refused(edit: impl FnOnce(&mut Value), needle: &str) {
    let e = load(edit).expect_err("refused");
    assert!(e.contains("tone"), "names the item: {e}");
    assert!(e.contains(needle), "{needle:?} in {e}");
}

#[test]
fn a_dictionary_without_mirrors_loads_as_before() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.item("gain").unwrap().mirror.is_none());
}

#[test]
fn a_mirror_loads_and_is_kept_on_the_item() {
    let p = load(|_| {}).unwrap();
    let m = p.item("tone").unwrap().mirror.clone().unwrap();
    assert_eq!(
        (m.record.as_str(), m.field.as_str(), m.selector.as_str()),
        ("tc.channel_a", "tc.channel_a.tone", "gain")
    );
}

#[test]
fn the_loader_refuses_a_selector_that_is_undeclared_the_item_itself_or_a_mirror() {
    refused(
        |v| v["items"][2]["mirror"]["selector"] = json!("nope"),
        "not a declared item",
    );
    refused(
        |v| v["items"][2]["mirror"]["selector"] = json!("tone"),
        "the item itself",
    );
    refused(
        |v| {
            v["items"][0]["mirror"] =
                json!({"record": "tc.channel_a", "field": "tc.channel_a.tone", "selector": "mode"});
            v["items"][2]["mirror"]["selector"] = json!("gain");
        },
        "itself a mirror",
    );
}

#[test]
fn the_spec_check_refuses_a_record_that_is_not_the_packs_or_a_field_not_of_that_record() {
    // the demo protocol is checked against the toyclone spec through the same check the pack's loader runs
    let items = |edit: &dyn Fn(&mut Value)| {
        let p = load(edit).unwrap();
        vec![p.item("tone").unwrap().clone()]
    };
    let ok = items(&|_| {});
    crate::mirror::check_spec(&ok, toyclone_spec()).unwrap();
    let e = crate::mirror::check_spec(
        &items(&|v| v["items"][2]["mirror"]["record"] = json!("tc.nope")),
        toyclone_spec(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("tone") && e.contains("not a record of the pack"),
        "{e}"
    );
    let e = crate::mirror::check_spec(
        &items(&|v| v["items"][2]["mirror"]["field"] = json!("tc.nope.field")),
        toyclone_spec(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("tone") && e.contains("not a field of the record"),
        "{e}"
    );
    // a field of another record
    let e = crate::mirror::check_spec(
        &items(&|v| v["items"][2]["mirror"]["record"] = json!("tc.channel_b")),
        toyclone_spec(),
    )
    .unwrap_err()
    .to_string();
    assert!(
        e.contains("tone") && e.contains("not a field of the record"),
        "{e}"
    );
}

#[test]
fn selector_value_n_maps_to_instance_n_minus_1() {
    let p = load(|_| {}).unwrap();
    let item = p.item("tone").unwrap();
    for (sel, want) in [
        (json!(1), 0),
        (json!("1"), 0),
        (json!(7), 6),
        (json!("100"), 99),
    ] {
        let t = mirror_target(item, &sel, &json!(2), 100).unwrap();
        assert_eq!(t.record, "tc.channel_a");
        assert_eq!(t.field, "tc.channel_a.tone");
        assert_eq!(t.instance, want, "{sel}");
        assert_eq!(t.value, json!(2));
    }
}

#[test]
fn a_zero_a_non_decimal_or_a_too_large_selector_is_a_named_error() {
    let p = load(|_| {}).unwrap();
    let item = p.item("tone").unwrap();
    let get = |sel: Value, n: usize| mirror_target(item, &sel, &json!(0), n);
    assert!(matches!(get(json!(0), 100), Err(MirrorError::Zero { .. })));
    assert!(matches!(
        get(json!("0"), 100),
        Err(MirrorError::Zero { .. })
    ));
    for bad in [
        json!("x"),
        json!(""),
        json!("+3"),
        json!(" 3"),
        json!(-1),
        json!(1.5),
        json!(null),
        json!("0x10"),
    ] {
        assert!(
            matches!(get(bad.clone(), 100), Err(MirrorError::NotDecimal { .. })),
            "{bad}"
        );
    }
    let e = get(json!(101), 100).unwrap_err();
    assert!(matches!(
        e,
        MirrorError::PastEnd {
            channel: 101,
            instances: 100,
            ..
        }
    ));
    assert!(
        e.to_string().contains("tone") && e.to_string().contains("101"),
        "{e}"
    );
    assert!(get(json!(100), 100).is_ok());
    assert!(matches!(get(json!(1), 0), Err(MirrorError::PastEnd { .. })));
    assert!(matches!(
        get(json!("99999999999999999999"), 100),
        Err(MirrorError::NotDecimal { .. })
    ));
}

#[test]
fn an_item_that_mirrors_nothing_is_a_named_error_and_live_get_is_unchanged() {
    let p = load(|_| {}).unwrap();
    let gain = p.item("gain").unwrap();
    let e = mirror_target(gain, &json!(1), &json!(1), 10).unwrap_err();
    assert_eq!(e, MirrorError::NotMirrored("gain".to_string()));
    assert!(e.to_string().contains("gain"));
    // the item's commands are those of any item
    let tone = p.item("tone").unwrap();
    assert_eq!((tone.get.as_str(), tone.set.as_str()), ("T?", "T {value}"));
}
