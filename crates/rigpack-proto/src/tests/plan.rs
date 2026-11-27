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
    let e = with(|v| v["sequences"][0]["steps"] = json!(["nope"])).unwrap_err();
    assert!(e.to_string().contains("no step \"nope\""), "{e}");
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

// ------------------------------------------------------------------ rate search and rate change (schema 0.3.2)

/// The demo protocol with a probe sequence, a rate search, a rate-change step and object, and a read sequence that
/// uses the step (made-up values).
pub(super) fn with_rates(
    edit: impl FnOnce(&mut serde_json::Value),
) -> Result<Protocol, ProtoError> {
    with(|v| {
        v["rate_search"] = json!({"rates": [9600, 4800], "probe": "demo_probe", "attempts": 2,
                                  "pause_ms": 10, "evidence": "?", "source": ["capture"]});
        v["rate_change"] =
            json!({"step": "rate_change", "rate": 4800, "evidence": "?", "source": ["capture"]});
        v["steps"]
            .as_array_mut()
            .unwrap()
            .push(json!({"key": "rate_change", "framing": "line",
            "timeout_ms": 100, "evidence": "?", "source": ["capture"]}));
        let seqs = v["sequences"].as_array_mut().unwrap();
        seqs.push(
            json!({"key": "demo_probe", "kind": "block_clone", "steps": ["ident"],
                         "evidence": "?", "source": ["capture"]}),
        );
        seqs.push(json!({"key": "demo_read_rate", "kind": "block_clone",
                         "steps": ["ident", "rate_change", "read_block"], "evidence": "?",
                         "source": ["capture"]}));
        seqs.push(json!({"key": "demo_write_rate", "kind": "block_clone",
                         "steps": ["ident", "rate_change", "read_block", "write_block", "end"],
                         "evidence": "?", "source": ["capture"]}));
        edit(v);
    })
}

fn spec_refusal(r: Result<Protocol, ProtoError>) -> (String, String) {
    match r {
        Err(ProtoError::Spec { step, message }) => (step, message),
        other => panic!("not a spec refusal: {other:?}"),
    }
}

#[test]
fn a_rate_search_and_a_rate_change_are_parsed_as_options() {
    let p = with_rates(|_| {}).unwrap();
    let s = p.rate_search.as_ref().unwrap();
    assert_eq!(
        (s.rates.as_slice(), s.probe.as_str(), s.attempts, s.pause_ms),
        (&[9600, 4800][..], "demo_probe", 2, 10)
    );
    let c = p.rate_change.as_ref().unwrap();
    assert_eq!((c.step.as_str(), c.rate), ("rate_change", 4800));
    let plain = demo_protocol();
    assert!(plain.rate_search.is_none() && plain.rate_change.is_none());
}

#[test]
fn the_toyclone_protocol_declares_its_made_up_rates() {
    let v: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../packs/toyclone/spec/protocol.json"
    ))
    .unwrap();
    let p = Protocol::from_value(&v).unwrap();
    let s = p.rate_search.unwrap();
    assert_eq!(
        (s.rates, s.attempts, s.pause_ms, s.probe.as_str()),
        (vec![19200, 25000, 12500], 2, 100, "probe")
    );
    assert_eq!(p.rate_change.unwrap().rate, 25000);
    assert_eq!(p.transport.unwrap().rate, 19200);
}

#[test]
fn a_probe_that_names_no_sequence_is_refused() {
    let (step, message) = spec_refusal(with_rates(|v| v["rate_search"]["probe"] = json!("nope")));
    assert_eq!(step, "rate_search");
    assert!(
        message.contains("\"nope\"") && message.contains("no sequence"),
        "{message}"
    );
}

#[test]
fn a_probe_sequence_must_start_with_the_ident() {
    let (step, message) = spec_refusal(with_rates(|v| {
        v["rate_search"]["probe"] = json!("demo_get")
    }));
    assert_eq!(step, "rate_search");
    assert!(
        message.contains("\"demo_get\"") && message.contains("ident"),
        "{message}"
    );
}

#[test]
fn a_rate_search_needs_a_serial_transport() {
    let (step, message) = spec_refusal(with_rates(|v| {
        v.as_object_mut().unwrap().remove("transport");
        v["usb"] = usb();
    }));
    assert_eq!(step, "rate_search");
    assert!(message.contains("serial transport"), "{message}");
}

#[test]
fn a_rate_search_has_at_most_sixteen_candidates() {
    let rates: Vec<u32> = (1..=17).map(|n| n * 1200).collect();
    let (step, message) = spec_refusal(with_rates(|v| v["rate_search"]["rates"] = json!(rates)));
    assert_eq!(step, "rate_search");
    assert!(message.contains("17 candidates"), "{message}");
    let sixteen: Vec<u32> = (1..=16).map(|n| n * 1200).collect();
    assert!(with_rates(|v| v["rate_search"]["rates"] = json!(sixteen)).is_ok());
}

#[test]
fn a_sequence_with_the_rate_change_step_needs_the_rate_change_object() {
    let (step, message) = spec_refusal(with_rates(|v| {
        v.as_object_mut().unwrap().remove("rate_change");
    }));
    assert_eq!(step, "demo_read_rate");
    assert!(message.contains("rate_change"), "{message}");
}

#[test]
fn a_rate_change_that_names_no_step_is_refused() {
    let (step, message) = spec_refusal(with_rates(|v| v["rate_change"]["step"] = json!("nope")));
    assert_eq!(step, "rate_change");
    assert!(
        message.contains("\"nope\"") && message.contains("no step"),
        "{message}"
    );
}

#[test]
fn a_rate_change_step_needs_a_request_from_the_hooks_and_a_serial_transport() {
    let p = with_rates(|_| {}).unwrap();
    // the demo hooks have no rate-change request
    let e = BlockClone::read(&p, "demo_read_rate", DemoHooks)
        .err()
        .unwrap();
    assert!(
        matches!(&e, ProtoError::Spec { step, message } if step == "demo_read_rate" && message.contains("hooks")),
        "{e}"
    );
    // a sequence without the step is built as before
    assert!(BlockClone::read(&p, "demo_read", DemoHooks).is_ok());
    let only_usb = with_rates(|v| {
        v.as_object_mut().unwrap().remove("transport");
        v["usb"] = usb();
        v.as_object_mut().unwrap().remove("rate_search");
    })
    .unwrap();
    let e = BlockClone::read(&only_usb, "demo_read_rate", DemoHooks)
        .err()
        .unwrap();
    assert!(e.to_string().contains("serial transport"), "{e}");
}

#[test]
fn a_probe_runs_the_ident_only_and_emits_no_configure() {
    let p = with_rates(|_| {}).unwrap();
    let mut m = BlockClone::probe(&p, "demo_probe", DemoHooks).unwrap();
    let first = m.start(0);
    assert!(matches!(first.first(), Some(Action::Send(_))), "{first:?}");
    assert!(!first.iter().any(|a| matches!(a, Action::Configure(_))));
}

// ------------------------------------------------------------------ partial write (schema 0.3.4, P8)

mod partial {
    use serde_json::json;

    use super::with;
    use crate::testkit::{approved, demo_protocol, demo_protocol_partial};

    const IMG: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];

    fn changed(at: &[usize]) -> Vec<u8> {
        let mut v = IMG.to_vec();
        for &i in at {
            v[i] ^= 0x10;
        }
        v
    }

    fn addresses(p: &crate::Protocol, image: &crate::ApprovedImage) -> Vec<u32> {
        p.block_plan()
            .unwrap()
            .write_blocks(image)
            .iter()
            .map(|b| b.address)
            .collect()
    }

    #[test]
    fn a_dictionary_without_the_flag_has_none_and_writes_every_block() {
        let p = demo_protocol();
        assert!(!p.block_plan().unwrap().partial_write);
        let same = approved(&IMG, &IMG);
        assert_eq!(addresses(&p, &same), vec![0, 4, 8]);
        // an older schema version without the flag still loads
        assert!(with(|v| v["schema_version"] = json!("0.3.3")).is_ok());
    }

    #[test]
    fn a_partial_plan_names_the_blocks_that_differ_in_plan_order() {
        let p = demo_protocol_partial();
        assert!(p.block_plan().unwrap().partial_write);
        assert_eq!(addresses(&p, &approved(&IMG, &changed(&[5]))), vec![4]);
        assert_eq!(
            addresses(&p, &approved(&IMG, &changed(&[9, 2]))),
            vec![0, 8]
        );
        assert!(addresses(&p, &approved(&IMG, &IMG)).is_empty());
    }

    #[test]
    fn a_difference_in_the_last_byte_of_the_short_final_block_is_found() {
        let p = demo_protocol_partial();
        let plan = p.block_plan().unwrap();
        let image = approved(&IMG, &changed(&[9]));
        let blocks = plan.write_blocks(&image);
        assert_eq!((blocks[0].address, blocks[0].length), (8, 2));
        assert_eq!(blocks.len(), 1);
    }

    #[test]
    fn the_all_blocks_marker_or_a_plan_without_the_flag_returns_every_write_block() {
        let p = demo_protocol_partial();
        let marked = approved(&IMG, &changed(&[5])).all_blocks();
        assert!(marked.is_all_blocks());
        assert_eq!(addresses(&p, &marked), vec![0, 4, 8]);
        let unchanged = approved(&IMG, &IMG).all_blocks();
        assert_eq!(addresses(&p, &unchanged), vec![0, 4, 8]);
        let plain = approved(&IMG, &changed(&[5]));
        assert!(!plain.is_all_blocks());
        assert_eq!(addresses(&demo_protocol(), &plain), vec![0, 4, 8]);
    }

    #[test]
    fn a_flag_that_is_not_a_boolean_is_refused_naming_the_block_plan() {
        for bad in [json!("yes"), json!(1), json!(null)] {
            let e = with(|v| v["block_plan"]["partial_write"] = bad.clone()).unwrap_err();
            assert!(e.to_string().contains("block_plan"), "{e}");
        }
    }
}

// ---------------------------------------------------------------------------------------------------- 0.3.6

fn with36(edit: impl FnOnce(&mut serde_json::Value)) -> Result<Protocol, ProtoError> {
    with(|v| {
        v["schema_version"] = json!("0.3.6");
        edit(v)
    })
}

fn pad(v: &mut serde_json::Value, idle: u64) {
    v["framings"][1]["padding"] = json!({"idle_ms": idle, "max_padding": 3});
}

fn grow(v: &mut serde_json::Value, edit: impl FnOnce(&mut serde_json::Value)) {
    let mut g = json!({"size_offset": 1, "size_width": 1, "byte_order": "be",
        "min_size": 4, "max_size": 10, "block_size": 4});
    edit(&mut g);
    v["block_plan"]["read_growth"] = g;
}

#[test]
fn padding_and_read_growth_load_at_0_3_6_and_stay_in_the_protocol() {
    let p = with36(|v| {
        pad(v, 10);
        grow(v, |_| {});
    })
    .unwrap();
    assert!(matches!(
        p.framing("blk").unwrap().kind,
        FramingKind::LengthPrefixed { padding: Some(x), .. } if x.idle_ms == 10 && x.max_padding == 3
    ));
    let g = p.block_plan().unwrap().growth.unwrap();
    assert_eq!((g.min_size, g.max_size, g.block_size), (4, 10, 4));
    assert!(demo_protocol().block_plan().unwrap().growth.is_none());
}

#[test]
fn the_new_members_need_schema_0_3_6() {
    let e = with(|v| pad(v, 10)).unwrap_err().to_string();
    assert!(e.contains("padding") && e.contains("0.3.6"), "{e}");
    let e = with(|v| grow(v, |_| {})).unwrap_err().to_string();
    assert!(e.contains("read_growth") && e.contains("0.3.6"), "{e}");
}

#[test]
fn a_padding_idle_gap_not_below_a_step_timeout_is_refused_naming_the_step() {
    // the step read_block waits 200 ms
    for idle in [200, 201] {
        let e = with36(|v| pad(v, idle)).unwrap_err().to_string();
        assert!(e.contains("read_block") && e.contains("idle_ms"), "{e}");
    }
    assert!(with36(|v| pad(v, 199)).is_ok());
}

#[test]
fn padding_is_refused_by_the_schema_on_other_framings_and_with_unknown_members() {
    assert!(
        with36(|v| v["framings"][0]["padding"] = json!({"idle_ms": 5, "max_padding": 1})).is_err()
    );
    assert!(
        with36(|v| v["framings"][2]["padding"] = json!({"idle_ms": 5, "max_padding": 1})).is_err()
    );
    assert!(with36(
        |v| v["framings"][1]["padding"] = json!({"idle_ms": 5, "max_padding": 1, "x": 1})
    )
    .is_err());
    assert!(
        with36(|v| v["framings"][1]["padding"] = json!({"idle_ms": 0, "max_padding": 1})).is_err()
    );
    assert!(with36(|v| grow(v, |g| g["size_width"] = json!(3))).is_err());
    assert!(with36(|v| grow(v, |g| g["min_size"] = json!(-1))).is_err());
    assert!(with36(|v| grow(v, |g| g["extra"] = json!(1))).is_err());
}

#[test]
fn read_growth_limits_are_checked_once_and_name_read_growth() {
    for edit in [
        (|g: &mut serde_json::Value| g["min_size"] = json!(11)) as fn(&mut serde_json::Value),
        |g| g["max_size"] = json!(11),
        |g| g["block_size"] = json!(5),
        |g| g["size_offset"] = json!(4),
        |g| g["size_width"] = json!(4),
    ] {
        let e = with36(|v| grow(v, edit)).unwrap_err().to_string();
        assert!(e.contains("read_growth"), "{e}");
    }
    assert!(with36(|v| grow(v, |g| g["max_size"] = json!(10))).is_ok());
}
