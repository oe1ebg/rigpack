//! Event subscriptions (schema 0.3.32, P58; the read-only opt-in P59): the loader's refusals, the read-back and the
//! decisions of the gate.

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
    v["opt_ins"].as_array_mut().unwrap().push(json!(
        {"id": "subs", "description": "Made up.", "paths": ["read"], "evidence": "?", "source": ["capture"]}));
    let entry = |id: &str, layout: &str, byte: u8| {
        json!({"id": id, "match": {"kind": "structured", "layout": layout,
                                   "where": [{"field": "sync", "equals": byte}]},
               "opt_in": "subs", "evidence": "?", "source": ["capture"]})
    };
    v["read_allowlist"].as_array_mut().unwrap().extend([
        entry("r_sub", "sub_on", 0x55),
        entry("r_unsub", "sub_off", 0x66),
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

fn rule_refused(edit: impl FnOnce(&mut Value), id: &str, needle: &str) {
    let mut v = base();
    edit(&mut v);
    match load(&v) {
        Err(ProtoError::Rules { id: got, message }) => {
            assert_eq!(got, id);
            assert!(message.contains(needle), "{message} lacks {needle}");
        }
        other => panic!("not refused: {other:?}"),
    }
}

fn entry_of(v: &mut Value, id: &str) -> usize {
    v["read_allowlist"]
        .as_array()
        .unwrap()
        .iter()
        .position(|e| e["id"] == id)
        .unwrap()
}

#[test]
fn the_opt_in_loads_and_is_reported() {
    let p = Protocol::from_value(&base()).unwrap();
    assert_eq!(p.subscriptions().opt_in(), Some("subs"));
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert_eq!(p.subscriptions().opt_in(), None);
}

#[test]
fn a_write_entry_on_a_subscribe_or_cancel_layout_is_refused() {
    for layout in ["sub_on", "sub_off"] {
        rule_refused(
            |v| {
                v["write_set"].as_array_mut().unwrap().push(
                    json!({"id": "bad_rule", "match": {"kind": "structured", "layout": layout, "where": []},
                           "evidence": "?", "source": ["capture"]}),
                )
            },
            "bad_rule",
            "alert",
        );
    }
}

#[test]
fn a_read_entry_without_the_opt_in_is_refused() {
    rule_refused(
        |v| {
            let n = entry_of(v, "r_sub");
            v["read_allowlist"][n]
                .as_object_mut()
                .unwrap()
                .remove("opt_in");
        },
        "r_sub",
        "alert",
    );
}

#[test]
fn an_opt_in_that_reaches_the_write_path_is_refused() {
    rule_refused(
        |v| {
            for e in v["read_allowlist"].as_array_mut().unwrap() {
                if e["id"] == "r_sub" || e["id"] == "r_unsub" {
                    e["opt_in"] = json!("expert");
                }
            }
        },
        "r_sub",
        "read path only",
    );
}

#[test]
fn an_opt_in_that_guards_another_entry_is_refused() {
    rule_refused(
        |v| {
            let n = entry_of(v, "r_diag");
            v["read_allowlist"][n]["opt_in"] = json!("subs");
        },
        "r_diag",
        "guards nothing else",
    );
    rule_refused(
        |v| {
            v["vendor_control"] = json!({"requests": [
                {"id": "vc_one", "opt_in": "subs", "paths": ["read"],
                 "request_type": {"lo": 0, "hi": 0}, "request": {"lo": 0, "hi": 0},
                 "value": {"lo": 0, "hi": 0}, "index": {"lo": 0, "hi": 0},
                 "length": {"lo": 0, "hi": 0}, "direction": "in",
                 "evidence": "?", "source": ["capture"]}]});
        },
        "vc_one",
        "guards nothing else",
    );
}

#[test]
fn different_opt_ins_on_the_entries_are_refused() {
    rule_refused(
        |v| {
            v["opt_ins"].as_array_mut().unwrap().push(json!(
                {"id": "subs2", "description": "Made up.", "paths": ["read"], "evidence": "?", "source": ["capture"]}));
            let n = entry_of(v, "r_unsub");
            v["read_allowlist"][n]["opt_in"] = json!("subs2");
        },
        "r_unsub",
        "differs",
    );
}

#[test]
fn a_layout_without_a_read_entry_is_refused() {
    for gone in ["r_sub", "r_unsub"] {
        refused(
            |v| {
                let n = entry_of(v, gone);
                v["read_allowlist"].as_array_mut().unwrap().remove(n);
            },
            "no read_allowlist entry",
        );
    }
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
fn the_gate_decides_the_subscribe_and_cancel_frames_by_the_opt_in() {
    use crate::gate::rules::Rules;
    use crate::gate::{Gate, GatePath, Refusal, Session};
    use crate::testkit::DemoPack;

    let v = base();
    Protocol::from_value(&v).unwrap();
    let gate = |path, opt_ins: &[&str]| {
        let session = Session {
            opt_ins,
            ..Session::default()
        };
        Gate::<DemoPack>::with_rules(Rules::load(&v).unwrap(), &[], path, &session).unwrap()
    };
    let (g_off, g_on) = (gate(GatePath::Read, &[]), gate(GatePath::Read, &["subs"]));
    for (frame, entry) in [([0x55], "r_sub"), ([0x66], "r_unsub")] {
        assert!(g_on.check(&frame).is_ok());
        assert!(matches!(
            g_off.check(&frame),
            Err(Refusal::OptInDisabled { entry: e, opt_in }) if e == entry && opt_in == "subs"
        ));
        let w = gate(GatePath::Write, &["subs"]);
        assert!(matches!(
            w.check(&frame),
            Err(Refusal::OptInDisabled { .. })
        ));
    }
    // Another frame decides the same with and without the opt-in.
    assert_eq!(
        g_off.check(b"ID\n").map(|_| ()).map_err(|e| e.to_string()),
        g_on.check(b"ID\n").map(|_| ()).map_err(|e| e.to_string())
    );
}

#[test]
fn the_gate_refuses_a_subscribe_frame_that_a_deny_entry_matches() {
    use crate::gate::rules::Rules;
    use crate::gate::{Gate, GatePath, Refusal, Session};
    use crate::testkit::DemoPack;

    let mut v = base();
    v["deny"].as_array_mut().unwrap().push(
        json!({"id": "dn_sub", "match": {"kind": "structured", "layout": "sub_on", "where": [{"field": "sync", "equals": 0x55}]},
               "evidence": "?", "source": ["capture"]}),
    );
    Protocol::from_value(&v).unwrap();
    let session = Session {
        opt_ins: &["subs"],
        ..Session::default()
    };
    let g = Gate::<DemoPack>::with_rules(Rules::load(&v).unwrap(), &[], GatePath::Read, &session)
        .unwrap();
    assert!(matches!(g.check(&[0x55]), Err(Refusal::Denied { deny }) if deny == "dn_sub"));
    assert!(g.check(&[0x66]).is_ok());
}
