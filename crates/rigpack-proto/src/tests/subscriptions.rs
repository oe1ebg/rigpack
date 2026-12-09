//! Event subscriptions (schema 0.3.32, P58): the loader's refusals, the read-back and the default refusal by the gate.

use serde_json::{json, Value};

use crate::error::ProtoError;
use crate::subscriptions::load;
use crate::testkit::demo_json;
use crate::Protocol;

fn base() -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.32");
    let layout = |key: &str| {
        json!({"key": key, "kind": "binary",
               "fields": [{"name": "sync", "offset": 0, "width": 1}],
               "evidence": "?", "source": ["capture"]})
    };
    let step = |key: &str| json!({"key": key, "framing": "line", "timeout_ms": 10, "evidence": "?", "source": ["capture"]});
    v["frame_layouts"].as_array_mut().unwrap().extend([
        layout("sub_on"),
        layout("sub_off"),
        layout("cred"),
        layout("leave"),
    ]);
    v["steps"]
        .as_array_mut()
        .unwrap()
        .extend([step("sub_step"), step("unsub_step")]);
    v["events"] = json!([
        {"id": "alert", "framing": "line", "offset": 0, "bytes": "21", "doc": "A made-up alert."},
        {"id": "noted", "framing": "line", "offset": 1, "bytes": "4e54", "doc": "A made-up note."}
    ]);
    v["subscriptions"] = json!([
        {"event": "alert",
         "subscribe": {"step": "sub_step", "layout": "sub_on"},
         "cancel": {"step": "unsub_step", "layout": "sub_off"},
         "doc": "Made up.", "evidence": "?", "source": ["capture"]}
    ]);
    v
}

fn refused(edit: impl FnOnce(&mut Value), reason: &str) {
    let mut v = base();
    edit(&mut v);
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains("alert"), "{e} lacks the event id");
    assert!(e.contains(reason), "{e} lacks {reason}");
}

#[test]
fn a_valid_section_loads_and_reads_back() {
    let p = Protocol::from_value(&base()).unwrap();
    let s = p.subscriptions();
    assert_eq!(s.entries().len(), 1);
    let e = s.for_event("alert").unwrap();
    assert_eq!(
        (e.subscribe.step.as_str(), e.subscribe.layout.as_str()),
        ("sub_step", "sub_on")
    );
    assert_eq!(
        (e.cancel.step.as_str(), e.cancel.layout.as_str()),
        ("unsub_step", "sub_off")
    );
    assert!(s.for_event("noted").is_none());
}

#[test]
fn a_protocol_without_the_section_exposes_none() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.subscriptions().is_empty());
    assert!(p.subscriptions().entries().is_empty());
}

#[test]
fn a_section_below_0_3_32_is_refused_naming_it_and_the_version() {
    let mut v = base();
    v["schema_version"] = json!("0.3.31");
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains("subscriptions") && e.contains("0.3.32"), "{e}");
    assert!(Protocol::from_value(&v).is_err());
}

#[test]
fn an_unknown_event_is_refused() {
    let mut v = base();
    v["subscriptions"][0]["event"] = json!("ghost");
    let e = load(&v).unwrap_err().to_string();
    assert!(
        e.contains("ghost") && e.contains("not a declared event"),
        "{e}"
    );
}

#[test]
fn a_second_entry_for_the_same_event_is_refused() {
    refused(
        |v| {
            let first = v["subscriptions"][0].clone();
            v["subscriptions"].as_array_mut().unwrap().push(first);
        },
        "second subscription entry",
    );
}

#[test]
fn an_unknown_step_is_refused() {
    refused(
        |v| v["subscriptions"][0]["subscribe"]["step"] = json!("nope"),
        "not a step",
    );
    refused(
        |v| v["subscriptions"][0]["cancel"]["step"] = json!("nope"),
        "not a step",
    );
}

#[test]
fn an_unknown_layout_is_refused() {
    refused(
        |v| v["subscriptions"][0]["subscribe"]["layout"] = json!("nope"),
        "not a frame layout",
    );
    refused(
        |v| v["subscriptions"][0]["cancel"]["layout"] = json!("nope"),
        "not a frame layout",
    );
}

#[test]
fn equal_subscribe_and_cancel_layouts_are_refused() {
    refused(
        |v| v["subscriptions"][0]["cancel"]["layout"] = json!("sub_on"),
        "both",
    );
}

#[test]
fn a_layout_that_an_unlock_entry_uses_is_refused() {
    for (which, layout) in [("subscribe", "cred"), ("cancel", "leave")] {
        refused(
            |v| {
                v["operator_values"] = json!([
                    {"key": "pass_key", "models": ["M1"], "step": "sub_step", "layout": "cred",
                     "field": "sync", "type": "secret", "min": 1, "max": 1, "required": true,
                     "encoding": "ascii"}]);
                v["unlock"] = json!([
                    {"key": "u1", "models": ["M1"], "paths": ["read"], "secret": "pass_key",
                     "unlock": {"step": "sub_step", "layout": "cred"},
                     "relock": {"step": "unsub_step", "layout": "leave"}}]);
                v["subscriptions"][0][which]["layout"] = json!(layout);
            },
            "unlock or re-lock",
        );
    }
}

fn rule_refused(section: &str, layout: &str) {
    let mut v = base();
    v[section].as_array_mut().unwrap().push(
        json!({"id": "bad_rule", "match": {"kind": "structured", "layout": layout, "where": []},
               "evidence": "?", "source": ["capture"]}),
    );
    match load(&v) {
        Err(ProtoError::Rules { id, message }) => {
            assert_eq!(id, "bad_rule");
            assert!(message.contains("alert"), "{message}");
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn an_ordinary_rule_on_a_subscribe_or_cancel_layout_is_refused() {
    rule_refused("read_allowlist", "sub_on");
    rule_refused("read_allowlist", "sub_off");
    rule_refused("write_set", "sub_on");
    rule_refused("write_set", "sub_off");
}

#[test]
fn a_deny_entry_on_a_subscribe_layout_is_allowed() {
    let mut v = base();
    v["deny"].as_array_mut().unwrap().push(
        json!({"id": "dn_sub", "match": {"kind": "structured", "layout": "sub_on", "where": []},
               "evidence": "?", "source": ["capture"]}),
    );
    assert!(load(&v).is_ok());
}

#[test]
fn the_gate_refuses_a_frame_of_the_subscribe_and_cancel_layouts_by_default() {
    use crate::gate::rules::Rules;
    use crate::gate::{Gate, GatePath, Session};
    use crate::testkit::DemoPack;

    let v = base();
    Protocol::from_value(&v).unwrap();
    let session = Session::default();
    for path in [GatePath::Read, GatePath::Write] {
        let g =
            Gate::<DemoPack>::with_rules(Rules::load(&v).unwrap(), &[], path, &session).unwrap();
        assert!(g.check(&[0x55]).is_err());
        assert!(g.check(&[0x66]).is_err());
    }
}
