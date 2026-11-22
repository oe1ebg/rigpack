use serde_json::json;

use crate::testkit::{demo_json, demo_protocol};
use crate::{framer_for, FramingKind, ProtoError, Protocol};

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
    assert_eq!(p.transport.rate, 9600);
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
