use serde_json::json;

use crate::testkit::{demo_json, demo_protocol, DemoHooks};
use crate::{
    framer_for, Action, BlockClone, FramingKind, LiveMemory, Machine, ProtoError, Protocol,
};

fn with(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    edit(&mut v);
    Protocol::from_value(&v)
}

#[test]
fn the_demo_plan_is_cut_into_blocks() {
    let p = demo_protocol();
    let plan = p.block_plan().unwrap();
    let got: Vec<(u32, usize)> = plan.read.iter().map(|b| (b.address, b.length)).collect();
    assert_eq!(got, vec![(0, 4), (4, 4), (8, 2)]);
    assert_eq!(plan.image_size, 10);
    assert_eq!(p.transport.as_ref().map(|t| t.rate), Some(9600));
    assert!(p.item("gain").is_some() && p.item("nope").is_none());
    assert!(matches!(
        p.framing("ack").unwrap().kind,
        FramingKind::FixedSize { size: 2 }
    ));
    for k in ["line", "blk", "ack"] {
        let _ = framer_for(p.framing(k).unwrap());
    }
}

#[test]
fn overlapping_and_oversized_ranges_are_refused_with_step_and_address() {
    let e = with(|v| {
        v["block_plan"]["read"] = json!([{"start": 0, "length": 6}, {"start": 4, "length": 4}])
    })
    .unwrap_err();
    assert!(
        matches!(&e, ProtoError::Plan { step, address: 4, .. } if step == "block_plan.read"),
        "{e}"
    );
    let e = with(|v| v["block_plan"]["write"] = json!([{"start": 8, "length": 4}])).unwrap_err();
    assert!(
        matches!(&e, ProtoError::Plan { step, address: 8, .. } if step == "block_plan.write"),
        "{e}"
    );
    assert!(e.to_string().contains("0x0008"));
}

#[test]
fn broken_references_and_schema_violations_are_refused() {
    assert!(with(|v| v["steps"][0]["framing"] = json!("nope")).is_err());
    assert!(with(|v| v["sequences"][0]["steps"] = json!(["nope"])).is_err());
    assert!(with(|v| v["framings"][1]["key"] = json!("line")).is_err());
    assert!(with(|v| v["steps"][1]["key"] = json!("ident")).is_err());
    assert!(with(|v| v["read_allowlist"] = json!([])).is_err());
    assert!(with(|v| {
        v.as_object_mut().unwrap().remove("schema_version");
    })
    .is_err());
    let mut v = demo_json();
    v.as_object_mut().unwrap().remove("block_plan");
    v.as_object_mut().unwrap().remove("image_policy");
    let p = Protocol::from_value(&v).unwrap();
    assert!(p.block_plan().is_err());
    assert!(p
        .sequence("demo_read", crate::plan::SequenceKind::LiveMemory)
        .is_err());
    assert!(p
        .sequence("nope", crate::plan::SequenceKind::LiveMemory)
        .is_err());
    assert!(p.step("nope").is_err() && p.framing("nope").is_err());
}

fn usb() -> serde_json::Value {
    json!({
        "match": {"vendor_id": 4660, "product_id": 22136},
        "interface": 0,
        "endpoint_out": 2,
        "endpoint_in": 130,
        "in_buffer_size": 64,
        "send_timeout_ms": 100,
        "recv_timeout_ms": 100,
        "evidence": "?",
        "source": ["capture"]
    })
}

#[test]
fn a_protocol_needs_a_serial_transport_or_usb_settings() {
    // neither: the schema refuses it
    let e = with(|v| {
        v.as_object_mut().unwrap().remove("transport");
    })
    .unwrap_err();
    assert!(matches!(e, ProtoError::Spec { .. }), "{e}");
    assert!(e.to_string().contains("anyOf"), "{e}");
    // usb alone is enough (schema 0.3.1); the serial settings are then absent
    let p = with(|v| {
        v.as_object_mut().unwrap().remove("transport");
        v["usb"] = usb();
    })
    .unwrap();
    assert!(p.transport.is_none() && p.usb().is_some());
    // both together stay valid
    let p = with(|v| v["usb"] = usb()).unwrap();
    assert!(p.transport.is_some() && p.usb().is_some());
}

#[test]
fn a_machine_emits_configure_only_for_a_serial_transport() {
    let serial = demo_protocol();
    let mut m = BlockClone::read(&serial, "demo_read", DemoHooks).unwrap();
    assert!(matches!(m.start(0).first(), Some(Action::Configure(_))));
    let only_usb = with(|v| {
        v.as_object_mut().unwrap().remove("transport");
        v["usb"] = usb();
    })
    .unwrap();
    let mut m = BlockClone::read(&only_usb, "demo_read", DemoHooks).unwrap();
    let first = m.start(0);
    assert!(
        matches!(first.first(), Some(Action::Send(_))),
        "no Configure without a serial transport: {first:?}"
    );
    assert!(!first.iter().any(|a| matches!(a, Action::Configure(_))));
}

#[test]
fn a_packet_sequence_is_refused_by_the_kit_machines_and_names_the_sequence() {
    let p = with(|v| {
        v["sequences"][0]["kind"] = json!("packet");
    })
    .unwrap();
    let name = "demo_read";
    let e = BlockClone::read(&p, name, DemoHooks).err().unwrap();
    assert!(
        matches!(&e, ProtoError::Spec { step, .. } if step == "demo_read"),
        "{e}"
    );
    assert!(e.to_string().contains("BlockClone"), "{e}");
    assert!(e.to_string().contains("demo_read"), "{e}");
    let e = LiveMemory::get(&p, name, DemoHooks, &["gain"])
        .err()
        .unwrap();
    assert!(
        matches!(&e, ProtoError::Spec { step, .. } if step == "demo_read"),
        "{e}"
    );
    assert!(e.to_string().contains("LiveMemory"), "{e}");
    assert!(p
        .sequence("demo_read", crate::plan::SequenceKind::Packet)
        .is_ok());
}
