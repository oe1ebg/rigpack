//! The event body layout and the subscriptions (schema 0.3.32, P58) on the toypacket protocol, in the integration tier
//! (SPEC R16): the protocol of the pack is taken as a value, declared at 0.3.33 (the pack's own schema) in the test and
//! extended with a made-up event, an event body on a record that has flag fields, made-up subscribe and cancel steps
//! and layouts and a subscriptions entry. Nothing is added to the pack's own protocol, its fixtures or the conformance tree.

use serde_json::{json, Value};

use rigpack_pack_toypacket::tp_spec;
use rigpack_proto::{BodyBitOrder, ProtoError, Protocol};

fn extended() -> Value {
    let mut v = tp_spec().dictionary("protocol.json").unwrap().clone();
    v["schema_version"] = json!("0.3.33");
    v["frame_layouts"].as_array_mut().unwrap().extend([
        json!({"key": "tp_sub_on", "kind": "binary",
               "fields": [{"name": "sync", "offset": 0, "width": 1}],
               "doc": "Made up. A frame that subscribes to the toy state event.",
               "evidence": "?", "source": ["capture"]}),
        json!({"key": "tp_sub_off", "kind": "binary",
               "fields": [{"name": "sync", "offset": 0, "width": 1}],
               "doc": "Made up. A frame that cancels the subscription.",
               "evidence": "?", "source": ["capture"]}),
    ]);
    v["steps"].as_array_mut().unwrap().extend([
        json!({"key": "tp_sub_step", "framing": "packet_answer", "timeout_ms": 500,
               "evidence": "?", "source": ["capture"]}),
        json!({"key": "tp_unsub_step", "framing": "packet_answer", "timeout_ms": 500,
               "evidence": "?", "source": ["capture"]}),
    ]);
    v["events"].as_array_mut().unwrap().push(json!({
        "id": "list_state", "framing": "packet_answer", "offset": 3, "bytes": "7f03",
        "doc": "Made up. An unsolicited state frame whose bytes after the command word are a list record.",
        "body": {"record": "tp.list", "offset": 5, "bit_order": "msb0"}}));
    v["subscriptions"] = json!([{
        "event": "list_state",
        "subscribe": {"step": "tp_sub_step", "layout": "tp_sub_on"},
        "cancel": {"step": "tp_unsub_step", "layout": "tp_sub_off"},
        "doc": "Made up.", "evidence": "?", "source": ["capture"]}]);
    v
}

#[test]
fn the_extended_toypacket_protocol_loads_and_the_declarations_read_back() {
    let p = Protocol::from_value_in(&extended(), tp_spec()).unwrap();
    let e = p.events().iter().find(|e| e.id == "list_state").unwrap();
    let b = e.body.as_ref().unwrap();
    assert_eq!(
        (b.record.as_str(), b.offset, b.bit_order),
        ("tp.list", 5, BodyBitOrder::Msb0)
    );
    let flag = b.fields.iter().find(|f| f.key == "tp.list.in_use").unwrap();
    assert_eq!((flag.ty.as_str(), flag.bits.clone()), ("flag", vec![166]));
    let first = b
        .fields
        .iter()
        .find(|f| f.key == "tp.list.priority_is_first")
        .unwrap();
    assert_eq!(first.bits, [167]);
    // the events of the pack are the same as before
    assert!(p
        .events()
        .iter()
        .filter(|e| e.id != "list_state")
        .all(|e| e.body.is_none()));
    let s = p.subscriptions().for_event("list_state").unwrap();
    assert_eq!(
        (s.subscribe.step.as_str(), s.subscribe.layout.as_str()),
        ("tp_sub_step", "tp_sub_on")
    );
    assert_eq!(
        (s.cancel.step.as_str(), s.cancel.layout.as_str()),
        ("tp_unsub_step", "tp_sub_off")
    );
}

#[test]
fn the_toypacket_protocol_itself_has_no_body_and_no_subscription() {
    let p = Protocol::from_spec(tp_spec()).unwrap();
    assert!(p.events().iter().all(|e| e.body.is_none()));
    assert!(p.subscriptions().is_empty());
}

#[test]
fn an_allowlist_entry_on_the_subscribe_layout_is_refused_naming_the_rule_and_the_event() {
    let mut v = extended();
    v["read_allowlist"].as_array_mut().unwrap().push(json!({
        "id": "rd_sub", "match": {"kind": "structured", "layout": "tp_sub_on", "where": []},
        "evidence": "?", "source": ["capture"], "doc": "Made up."}));
    match Protocol::from_value_in(&v, tp_spec()) {
        Err(ProtoError::Rules { id, message }) => {
            assert_eq!(id, "rd_sub");
            assert!(message.contains("list_state"), "{message}");
        }
        other => panic!("not refused: {other:?}"),
    }
}

#[test]
fn the_same_value_declared_as_0_3_31_is_refused_naming_0_3_33() {
    let mut v = extended();
    v["schema_version"] = json!("0.3.31");
    let e = Protocol::from_value(&v).unwrap_err().to_string();
    assert!(e.contains("0.3.33"), "{e}");
}
