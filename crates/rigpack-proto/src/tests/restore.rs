//! The restore declarations (schema 0.3.17, capability P31): the loader accepts a declaration and refuses each
//! malformed one naming its entry.

use serde_json::{json, Value};

use crate::testkit::{demo_json, demo_protocol};
use crate::{ProtoError, Protocol};

fn doc(edit: impl FnOnce(&mut Value)) -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.17");
    v["live_set"] = json!([{
        "key": "opts", "models": ["DEMO1"],
        "temporary": [{"item": "gain", "restore": "set"}],
        "link": [{"item": "mode", "opt_in": true}],
        "doc": "d", "evidence": "?", "source": ["capture"]
    }]);
    v["restore"] = json!([{
        "key": "rs", "models": ["DEMO1"], "items": ["gain", "mode"],
        "restart": {"limit_ms": 500, "poll_ms": 100},
        "doc": "d", "evidence": "?", "source": ["capture"]
    }]);
    edit(&mut v["restore"][0]);
    v
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    Protocol::from_value(&doc(edit))
}

fn refusal(edit: impl FnOnce(&mut Value)) -> String {
    load(edit).expect_err("refused").to_string()
}

#[test]
fn the_declaration_loads_in_order_with_its_limits_and_an_other_model_has_none() {
    let p = load(|_| {}).unwrap();
    let r = p.restore().for_model("DEMO1").unwrap();
    assert_eq!(r.key, "rs");
    assert_eq!(r.items, ["gain".to_string(), "mode".to_string()]);
    assert_eq!((r.limit_ms, r.poll_ms), (500, 100));
    assert!(p.restore().for_model("OTHER").is_none());
    assert_eq!(p.restore().models(), vec!["DEMO1".to_string()]);
    assert!(!p.restore().is_empty());
    let p = demo_protocol();
    assert!(p.restore().is_empty() && p.restore().for_model("DEMO1").is_none());
}

#[test]
fn a_dictionary_below_0_3_17_that_carries_the_section_is_refused() {
    let mut v = doc(|_| {});
    v["schema_version"] = json!("0.3.16");
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("0.3.17") && e.contains("rs"), "{e}");
}

#[test]
fn each_malformed_entry_is_refused_and_named() {
    let e = refusal(|d| d["items"] = json!([]));
    assert!(e.contains("rs") && e.contains("no item"), "{e}");
    let e = refusal(|d| d["items"] = json!(["gain", "gain", "mode"]));
    assert!(e.contains("rs") && e.contains("twice"), "{e}");
    let e = refusal(|d| d["items"] = json!(["volume", "mode"]));
    assert!(e.contains("rs") && e.contains("volume"), "{e}");
    let e = refusal(|d| d["items"] = json!(["mode", "gain"]));
    assert!(e.contains("rs") && e.contains("last"), "{e}");
    let e = refusal(|d| d["restart"]["limit_ms"] = json!(0));
    assert!(e.contains("rs") && e.contains("limit_ms"), "{e}");
    let e = refusal(|d| d["restart"]["poll_ms"] = json!(0));
    assert!(e.contains("rs") && e.contains("poll_ms"), "{e}");
    let e = refusal(|d| d["restart"]["poll_ms"] = json!(500));
    assert!(e.contains("rs") && e.contains("poll_ms"), "{e}");
}

#[test]
fn an_item_without_a_set_command_a_repeated_key_and_a_model_listed_twice_are_refused() {
    let mut v = doc(|_| {});
    let mut second = v["restore"][0].clone();
    second["key"] = json!("rs2");
    v["restore"].as_array_mut().unwrap().push(second);
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("rs2") && e.contains("DEMO1"), "{e}");
    let mut second = v["restore"][0].clone();
    second["models"] = json!(["DEMO2"]);
    v["restore"][1] = second;
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("rs") && e.contains("twice"), "{e}");
    let e = refusal(|d| d["items"] = json!(["gain", "readonly", "mode"]));
    assert!(e.contains("rs"), "{e}");
}
