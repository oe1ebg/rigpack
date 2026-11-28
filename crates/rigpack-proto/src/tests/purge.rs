//! The purge declaration of a sequence (schema 0.3.8, capabilities P21 and P22): the loader and the machine accessor.

use serde_json::{json, Value};

use crate::testkit::{demo_json, DemoHooks};
use crate::{BlockClone, LiveMemory, Machine, ProtoError, Protocol, PurgeDecl, ResetDecl};

fn purge(extra: Value) -> Value {
    let mut p = json!({"window_ms": 20, "evidence": "?", "source": ["capture"]});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.8");
    edit(&mut v);
    Protocol::from_value(&v)
}

fn on(index: usize, p: Value) -> impl FnOnce(&mut Value) {
    move |v: &mut Value| v["sequences"][index]["purge"] = p
}

fn names(e: ProtoError, who: &str, text: &str) {
    assert!(
        matches!(&e, ProtoError::Spec { step, message } if step == who && message.contains(text)),
        "{who} {text}: {e}"
    );
}

#[test]
fn a_valid_declaration_loads_and_its_values_come_back() {
    let p = with(on(
        0,
        purge(json!({"after_open": true, "reset": {"settle_ms": 40}})),
    ))
    .unwrap();
    let q = p
        .sequence("demo_read", crate::plan::SequenceKind::BlockClone)
        .unwrap();
    assert_eq!(
        q.purge,
        Some(PurgeDecl {
            after_open: true,
            after_rate_change: false,
            before_send: false,
            window_ms: 20,
            reset: Some(ResetDecl { settle_ms: 40 }),
        })
    );
    let q = p
        .sequence("demo_write", crate::plan::SequenceKind::BlockClone)
        .unwrap();
    assert_eq!(q.purge, None);
    // a live sequence may carry one too
    let p = with(on(3, purge(json!({"before_send": true})))).unwrap();
    let q = p
        .sequence("demo_get", crate::plan::SequenceKind::LiveMemory)
        .unwrap();
    assert!(q.purge.unwrap().before_send);
}

#[test]
fn the_machines_return_the_declaration_of_their_sequence() {
    let p = with(|v| {
        on(0, purge(json!({"after_open": true})))(v);
        on(3, purge(json!({"before_send": true})))(v);
    })
    .unwrap();
    let read = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    assert_eq!(Machine::purge(&read).map(|d| d.after_open), Some(true));
    let other = BlockClone::read(&p, "demo_write", DemoHooks).unwrap();
    assert_eq!(Machine::purge(&other), None);
    let probe = BlockClone::probe(&p, "demo_read", DemoHooks).unwrap();
    assert_eq!(Machine::purge(&probe), None);
    let get = LiveMemory::get(&p, "demo_get", DemoHooks, &["gain"]).unwrap();
    assert_eq!(Machine::purge(&get).map(|d| d.before_send), Some(true));
    let set = LiveMemory::set(&p, "demo_set", DemoHooks, &[("gain", json!(1))]).unwrap();
    assert_eq!(Machine::purge(&set), None);
}

#[test]
fn a_machine_without_a_declaration_has_no_purge_point() {
    struct Plain;
    impl Machine for Plain {
        fn start(&mut self, _: u64) -> Vec<crate::Action> {
            Vec::new()
        }
        fn feed(&mut self, _: &[u8], _: u64) -> Vec<crate::Action> {
            Vec::new()
        }
        fn tick(&mut self, _: u64) -> Vec<crate::Action> {
            Vec::new()
        }
        fn disconnected(&mut self) -> Vec<crate::Action> {
            Vec::new()
        }
    }
    assert_eq!(Plain.purge(), None);
}

#[test]
fn a_purge_below_schema_0_3_8_is_refused_naming_the_version() {
    let e = with(|v| {
        on(0, purge(json!({"after_open": true})))(v);
        v["schema_version"] = json!("0.3.7");
    })
    .unwrap_err();
    names(e, "demo_read", "0.3.8");
}

#[test]
fn a_purge_on_a_packet_sequence_is_refused() {
    let e = with(|v| {
        v["sequences"][0]["kind"] = json!("packet");
        on(0, purge(json!({"after_open": true})))(v);
    })
    .unwrap_err();
    names(e, "demo_read", "packet");
}

#[test]
fn a_purge_without_a_serial_transport_is_refused() {
    let e = with(|v| {
        v.as_object_mut().unwrap().remove("transport");
        v["usb"] = json!({
            "match": {"vendor_id": 1, "product_id": 2},
            "interface": 0, "endpoint_out": 1, "endpoint_in": 129,
            "in_buffer_size": 64, "send_timeout_ms": 100, "recv_timeout_ms": 100,
            "evidence": "?", "source": ["capture"]
        });
        on(0, purge(json!({"after_open": true})))(v);
    })
    .unwrap_err();
    names(e, "demo_read", "serial transport");
}

#[test]
fn after_rate_change_needs_the_rate_change_step_in_the_sequence() {
    let e = with(on(0, purge(json!({"after_rate_change": true})))).unwrap_err();
    names(e, "demo_read", "rate_change");
    // the protocol has a rate change, but this sequence does not use it
    let e = with(|v| {
        v["steps"].as_array_mut().unwrap().push(
            json!({"key": "rate_change", "framing": "line", "timeout_ms": 50, "evidence": "?", "source": ["capture"]}),
        );
        v["rate_change"] =
            json!({"step": "rate_change", "rate": 19200, "evidence": "?", "source": ["capture"]});
        on(0, purge(json!({"after_rate_change": true})))(v);
    })
    .unwrap_err();
    names(e, "demo_read", "rate_change");
    // and it loads when the sequence has the step
    let p = with(|v| {
        v["steps"].as_array_mut().unwrap().push(
            json!({"key": "rate_change", "framing": "line", "timeout_ms": 50, "evidence": "?", "source": ["capture"]}),
        );
        v["rate_change"] =
            json!({"step": "rate_change", "rate": 19200, "evidence": "?", "source": ["capture"]});
        v["sequences"][0]["steps"] = json!(["ident", "rate_change", "read_block"]);
        on(0, purge(json!({"after_rate_change": true})))(v);
    })
    .unwrap();
    assert!(
        p.sequence("demo_read", crate::plan::SequenceKind::BlockClone)
            .unwrap()
            .purge
            .unwrap()
            .after_rate_change
    );
}

#[test]
fn a_purge_that_does_nothing_is_refused() {
    let e = with(on(0, purge(json!({"before_send": false})))).unwrap_err();
    names(e, "demo_read", "none of");
}

#[test]
fn the_bounds_of_the_windows_are_the_schemas() {
    for (extra, ok) in [
        (json!({"after_open": true, "window_ms": 0}), false),
        (json!({"after_open": true, "window_ms": 1}), true),
        (json!({"after_open": true, "window_ms": 1000}), true),
        (json!({"after_open": true, "window_ms": 1001}), false),
        (json!({"reset": {"settle_ms": 0}}), false),
        (json!({"reset": {"settle_ms": 1}}), true),
        (json!({"reset": {"settle_ms": 10000}}), true),
        (json!({"reset": {"settle_ms": 10001}}), false),
    ] {
        assert_eq!(with(on(0, purge(extra.clone()))).is_ok(), ok, "{extra}");
    }
}
