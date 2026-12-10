//! Unsolicited events (schema 0.3.28, ADR 0037): the loader and the routing in the shared machine core.

use serde_json::{json, Value};

use crate::testkit::{demo_json, DemoHooks};
use crate::{Action, LiveMemory, Machine, Outcome, Protocol, Reason};

/// The demo protocol at 0.3.28 with one event on the `line` framing: a line that starts with `21` (`!`).
fn with_events() -> Protocol {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["events"] = json!([
        {"id": "alert", "framing": "line", "offset": 0, "bytes": "21", "doc": "A made-up alert line."},
        {"id": "noted", "framing": "line", "offset": 1, "bytes": "4e54", "doc": "A made-up note."}
    ]);
    Protocol::from_value(&v).unwrap()
}

fn get(p: &Protocol) -> LiveMemory<DemoHooks> {
    LiveMemory::get(p, "demo_get", DemoHooks, &["gain"]).unwrap()
}

fn done(a: &[Action]) -> Option<&Outcome> {
    a.iter().find_map(|x| match x {
        Action::Done(o) => Some(o),
        _ => None,
    })
}

#[test]
fn a_protocol_without_events_has_none_and_take_events_is_empty() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.events().is_empty() && p.ble().is_none());
    let mut m = get(&p);
    m.start(0);
    assert!(done(&m.feed(b"G=7\n", 1)).is_some());
    assert!(m.take_events().is_empty());
}

#[test]
fn an_event_before_the_answer_is_set_aside_and_the_answer_still_counts() {
    let p = with_events();
    assert_eq!(p.events().len(), 2);
    let mut m = get(&p);
    m.start(0);
    let a = m.feed(b"!hi\n", 10);
    assert!(a.is_empty(), "{a:?}");
    let a = m.feed(b"G=7\n", 20);
    assert_eq!(
        done(&a),
        Some(&Outcome::Values(vec![("gain".into(), json!(7))]))
    );
    let e = m.take_events();
    assert_eq!(e.len(), 1);
    assert_eq!(
        (e[0].id.as_str(), e[0].frame.as_slice(), e[0].at),
        ("alert", &b"!hi\n"[..], 10)
    );
    assert!(m.take_events().is_empty());
}

#[test]
fn an_event_in_the_same_feed_as_the_answer_is_set_aside_before_or_after_it() {
    for chunk in [&b"!hi\nG=7\n"[..], &b"G=7\n!hi\n"[..]] {
        let mut m = get(&with_events());
        m.start(0);
        let a = m.feed(chunk, 5);
        assert!(done(&a).is_some(), "{a:?}");
        assert_eq!(m.take_events().len(), 1);
    }
    let mut m = get(&with_events());
    m.start(0);
    m.feed(b"xNT\n", 3);
    assert_eq!(m.take_events()[0].id, "noted");
}

#[test]
fn events_never_move_the_deadline() {
    let mut m = get(&with_events());
    m.start(0);
    for t in [10, 20, 30, 40] {
        let a = m.feed(b"!x\n", t);
        assert!(a.iter().all(|x| matches!(x, Action::Wait(50))), "{a:?}");
    }
    let a = m.tick(50);
    assert!(
        matches!(a.last(), Some(Action::Failed(f)) if f.reason == Reason::Timeout),
        "{a:?}"
    );
    assert_eq!(m.take_events().len(), 4);
}

#[test]
fn a_tolerant_run_does_not_count_an_event_as_a_stray() {
    let p = with_events();
    let mut m = LiveMemory::get(&p, "demo_get", DemoHooks, &["gain"])
        .unwrap()
        .tolerant();
    m.start(0);
    let a = m.feed(b"!x\nG=7\n", 4);
    assert!(
        matches!(done(&a), Some(Outcome::Items(items)) if items.len() == 1),
        "{a:?}"
    );
    assert_eq!(m.take_events().len(), 1);
}

#[test]
fn a_frame_of_another_framing_or_other_bytes_is_not_an_event() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["events"] = json!([{"id": "e", "framing": "blk", "offset": 0, "bytes": "21", "doc": "x"}]);
    let p = Protocol::from_value(&v).unwrap();
    let mut m = get(&p);
    m.start(0);
    let a = m.feed(b"!hi\nG=7\n", 5);
    assert!(done(&a).is_some() || a.iter().any(|x| matches!(x, Action::Failed(_))));
    assert!(m.take_events().is_empty());
    let def = &p.events()[0];
    assert!(!def.matches("line", b"!") && !def.matches("blk", b"") && def.matches("blk", b"!"));
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, String> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["events"] =
        json!([{"id": "alert", "framing": "line", "offset": 0, "bytes": "21", "doc": "x"}]);
    edit(&mut v);
    Protocol::from_value(&v).map_err(|e| e.to_string())
}

#[test]
fn a_bad_event_is_refused_and_the_error_names_its_id() {
    let e = load(|v| v["events"][0]["framing"] = json!("nope")).unwrap_err();
    assert!(e.contains("alert") && e.contains("nope"), "{e}");
    let e = load(|v| {
        let first = v["events"][0].clone();
        v["events"].as_array_mut().unwrap().push(first);
    })
    .unwrap_err();
    assert!(e.contains("alert") && e.contains("twice"), "{e}");
    let e = load(|v| v["events"][0]["bytes"] = json!("")).unwrap_err();
    assert!(e.contains("bytes"), "{e}");
    let e = load(|v| v["events"][0]["bytes"] = json!("2")).unwrap_err();
    assert!(e.contains("bytes") || e.contains("pattern"), "{e}");
}

#[test]
fn events_need_schema_0_3_28() {
    for old in ["0.3.0", "0.3.27"] {
        let e = load(|v| v["schema_version"] = json!(old)).unwrap_err();
        assert!(
            e.contains("alert")
                && e.contains("the section events needs a schema_version of 0.3.28 or above"),
            "{e}"
        );
    }
    assert!(load(|v| v["schema_version"] = json!("0.3.28")).is_ok());
}

#[test]
fn the_event_loader_reports_a_malformed_section() {
    let e = load(|v| v["events"] = json!("x")).unwrap_err();
    assert!(e.contains("events"), "{e}");
}

// ------------------------------------------------------------------------------------ event body (schema 0.3.32)

mod body {
    use rigpack_pack_toyclone::toyclone_spec;
    use rigpack_spec::{Field, Record};
    use serde_json::{json, Value};

    use crate::events::{resolve_body, BodyBitOrder, EventBody};
    use crate::testkit::demo_json;
    use crate::Protocol;

    fn doc(order: &str) -> Value {
        let mut v = demo_json();
        v["schema_version"] = json!("0.3.32");
        v["events"] = json!([
            {"id": "plain", "framing": "line", "offset": 0, "bytes": "21", "doc": "A made-up line."},
            {"id": "state", "framing": "line", "offset": 1, "bytes": "4e54", "doc": "A made-up state.",
             "body": {"record": "tc.channel_a", "offset": 3, "bit_order": order}}
        ]);
        v
    }

    fn refused(edit: impl FnOnce(&mut Value), needle: &str) {
        let mut v = doc("lsb0");
        edit(&mut v);
        let e = Protocol::from_value_in(&v, toyclone_spec())
            .err()
            .map(|e| e.to_string())
            .or_else(|| Protocol::from_value(&v).err().map(|e| e.to_string()))
            .expect("refused");
        assert!(e.contains("state"), "names the event: {e}");
        assert!(e.contains(needle), "{needle:?} in {e}");
    }

    #[test]
    fn a_body_loads_and_reads_back_as_declared() {
        let p = Protocol::from_value(&doc("msb0")).unwrap();
        let b = p.events()[1].body.as_ref().unwrap();
        assert_eq!(
            (b.record.as_str(), b.offset, b.bit_order),
            ("tc.channel_a", 3, BodyBitOrder::Msb0)
        );
        assert!(p.events()[0].body.is_none());
    }

    #[test]
    fn a_body_in_a_document_below_0_3_32_is_refused_naming_the_event_and_the_version() {
        let mut v = doc("lsb0");
        v["schema_version"] = json!("0.3.31");
        let e = Protocol::from_value(&v).unwrap_err().to_string();
        assert!(e.contains("state") && e.contains("0.3.32"), "{e}");
        // without a body the same document loads
        v["events"][1].as_object_mut().unwrap().remove("body");
        assert!(Protocol::from_value(&v).is_ok());
    }

    #[test]
    fn a_malformed_body_does_not_follow_the_schema() {
        for edit in [
            |v: &mut Value| {
                v["events"][1]["body"]
                    .as_object_mut()
                    .unwrap()
                    .remove("offset");
            },
            |v: &mut Value| v["events"][1]["body"]["offset"] = json!(-1),
            |v: &mut Value| v["events"][1]["body"]["bit_order"] = json!("big"),
            |v: &mut Value| v["events"][1]["body"]["extra"] = json!(1),
        ] {
            let mut v = doc("lsb0");
            edit(&mut v);
            assert!(Protocol::from_value(&v).is_err());
        }
    }

    #[test]
    fn the_body_resolves_against_the_pack_spec_and_numbers_the_bits_in_both_orders() {
        let lsb = Protocol::from_value_in(&doc("lsb0"), toyclone_spec()).unwrap();
        let msb = Protocol::from_value_in(&doc("msb0"), toyclone_spec()).unwrap();
        let fields = |p: &Protocol| p.events()[1].body.clone().unwrap().fields;
        let (l, m) = (fields(&lsb), fields(&msb));
        assert_eq!(l.len(), 5);
        let keys: Vec<&str> = l.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(
            keys,
            [
                "tc.channel_a.mode",
                "tc.channel_a.high_power",
                "tc.channel_a.scramble",
                "tc.channel_a.busy_lock",
                "tc.channel_a.tone_mode"
            ]
        );
        // offset 6 holds every mask: the mask 0x07 is bits 48..50 lsb0 and 53..55 msb0
        assert_eq!(l[0].bits, [48, 49, 50]);
        assert_eq!(m[0].bits, [53, 54, 55]);
        assert_eq!((l[1].ty.as_str(), l[1].bits.clone()), ("flag", vec![51]));
        assert_eq!(m[1].bits, [52]);
        assert_eq!(l[4].bits, [54, 55]);
        assert_eq!(m[4].bits, [48, 49]);
        // a protocol without bodies exposes none
        let plain = Protocol::from_value_in(&demo_json(), toyclone_spec()).unwrap();
        assert!(plain.events().is_empty());
    }

    fn record(variable: bool) -> Record {
        serde_json::from_value(
            json!({"key": "demo.rec", "name": "n", "size": 32, "variable": variable}),
        )
        .unwrap()
    }

    fn field(key: &str, ty: &str, offset: usize, mask: Option<&str>) -> Field {
        serde_json::from_value(
            json!({"key": key, "record": "demo.rec", "offset": offset, "size": 1,
            "mask": mask, "type": ty, "kind": "decoded"}),
        )
        .unwrap()
    }

    fn body(order: BodyBitOrder) -> EventBody {
        EventBody {
            record: "demo.rec".to_string(),
            offset: 0,
            bit_order: order,
            fields: Vec::new(),
        }
    }

    fn resolved(
        order: BodyBitOrder,
        rec: Option<&Record>,
        fields: &[Field],
    ) -> crate::Result<Vec<crate::BodyField>> {
        let refs: Vec<&Field> = fields.iter().collect();
        resolve_body("ev", &body(order), rec, &refs)
    }

    #[test]
    fn the_status_bit_numbers_follow_the_declared_order() {
        let fields = [
            field("demo.rec.on", "flag", 20, Some("0x02")),
            field("demo.rec.mode", "bits", 0, Some("0x0c")),
            field("demo.rec.name", "ascii", 4, None),
        ];
        let rec = record(false);
        let l = resolved(BodyBitOrder::Lsb0, Some(&rec), &fields).unwrap();
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].bits, [161]);
        assert_eq!(l[1].bits, [2, 3]);
        let m = resolved(BodyBitOrder::Msb0, Some(&rec), &fields).unwrap();
        assert_eq!(m[0].bits, [166]);
        assert_eq!(m[1].bits, [4, 5]);
    }

    fn refusal(rec: Option<&Record>, fields: &[Field], needle: &str) {
        let e = resolved(BodyBitOrder::Lsb0, rec, fields)
            .unwrap_err()
            .to_string();
        assert!(e.contains("ev") && e.contains(needle), "{needle:?} in {e}");
    }

    #[test]
    fn every_refusal_of_the_body_names_the_event_and_the_reason() {
        let fixed = record(false);
        let ok = field("demo.rec.on", "flag", 0, Some("0x01"));
        refusal(None, &[], "not a record of the pack");
        refusal(
            Some(&record(true)),
            std::slice::from_ref(&ok),
            "variable record",
        );
        refusal(
            Some(&fixed),
            &[field("demo.rec.n", "ascii", 0, None)],
            "no bits or flag field",
        );
        refusal(
            Some(&fixed),
            &[ok, field("demo.rec.two", "flag", 1, Some("0x03"))],
            "demo.rec.two",
        );
        refusal(
            Some(&fixed),
            &[field("demo.rec.nomask", "bits", 1, None)],
            "demo.rec.nomask",
        );
        refusal(
            Some(&fixed),
            &[field("demo.rec.zero", "bits", 1, Some("0x00"))],
            "demo.rec.zero",
        );
        // a bits field may have several mask bits
        assert!(resolved(
            BodyBitOrder::Lsb0,
            Some(&fixed),
            &[field("demo.rec.many", "bits", 1, Some("0x03"))]
        )
        .is_ok());
    }

    #[test]
    fn the_spec_loader_refuses_an_unknown_record_naming_the_event() {
        refused(
            |v| v["events"][1]["body"]["record"] = json!("tc.nope"),
            "not a record of the pack",
        );
    }

    #[test]
    fn the_spec_loader_refuses_a_record_without_a_bits_or_flag_field_naming_the_event() {
        refused(
            |v| v["events"][1]["body"]["record"] = json!("tc.bitmaps"),
            "no bits or flag field",
        );
    }

    // ------------------------------------------------------------------------------------ decoding (ADR 0040 WP-E3)

    use crate::events::{decode_body, DecodedValue};
    use crate::EventDef;

    fn state_def(order: &str) -> EventDef {
        Protocol::from_value_in(&doc(order), toyclone_spec())
            .unwrap()
            .events()[1]
            .clone()
    }

    /// A frame of ten bytes: the record starts at body offset 3 and its status byte (record offset 6) is the last.
    fn frame_with(status: u8) -> Vec<u8> {
        let mut f = vec![0u8; 10];
        f[9] = status;
        f
    }

    #[test]
    fn a_frame_decodes_to_the_five_fields_in_record_order_in_both_bit_orders() {
        // 0xD3: mode 3, high_power off, scramble on, busy_lock off, tone_mode 3
        let want = [
            ("tc.channel_a.mode", DecodedValue::Bits(3)),
            ("tc.channel_a.high_power", DecodedValue::Flag(false)),
            ("tc.channel_a.scramble", DecodedValue::Flag(true)),
            ("tc.channel_a.busy_lock", DecodedValue::Flag(false)),
            ("tc.channel_a.tone_mode", DecodedValue::Bits(3)),
        ];
        for order in ["lsb0", "msb0"] {
            let def = state_def(order);
            let got = decode_body(&def, &frame_with(0xD3)).unwrap();
            assert_eq!(got.len(), 5, "{order}");
            for (g, (key, value)) in got.iter().zip(want) {
                assert_eq!((g.key.as_str(), g.value), (key, value), "{order}");
            }
            let body = def.body.as_ref().unwrap();
            for (g, f) in got.iter().zip(&body.fields) {
                assert_eq!(g.bits, f.bits, "{order}");
            }
        }
        let lsb = decode_body(&state_def("lsb0"), &frame_with(0x28)).unwrap();
        let msb = decode_body(&state_def("msb0"), &frame_with(0x28)).unwrap();
        let values = |l: &[crate::DecodedField]| l.iter().map(|f| f.value).collect::<Vec<_>>();
        assert_eq!(values(&lsb), values(&msb));
        assert_eq!(
            values(&lsb),
            [
                DecodedValue::Bits(0),
                DecodedValue::Flag(true),
                DecodedValue::Flag(false),
                DecodedValue::Flag(true),
                DecodedValue::Bits(0)
            ]
        );
        assert_ne!(lsb[0].bits, msb[0].bits);
    }

    #[test]
    fn a_mask_over_two_bytes_has_the_lower_offset_byte_as_mask_bits_0_to_7() {
        let fields = [field("demo.rec.wide", "bits", 2, Some("0x0180"))];
        let rec = record(false);
        let refs = resolved(BodyBitOrder::Lsb0, Some(&rec), &fields).unwrap();
        assert_eq!(refs[0].bits, [23, 24]);
        let def = EventDef {
            id: "ev".to_string(),
            framing: "line".to_string(),
            offset: 0,
            bytes: vec![1],
            doc: String::new(),
            body: Some(EventBody {
                fields: refs,
                ..body(BodyBitOrder::Lsb0)
            }),
        };
        let value = |frame: &[u8]| decode_body(&def, frame).unwrap()[0].value;
        assert_eq!(value(&[0, 0, 0x80, 0x01]), DecodedValue::Bits(3));
        assert_eq!(value(&[0, 0, 0x80, 0x00]), DecodedValue::Bits(1));
        assert_eq!(value(&[0, 0, 0x00, 0x01]), DecodedValue::Bits(2));
        assert_eq!(value(&[0, 0, 0x7f, 0xfe]), DecodedValue::Bits(0));
    }

    #[test]
    fn a_short_frame_no_body_or_unresolved_fields_decode_to_none() {
        let def = state_def("lsb0");
        let frame = frame_with(0xFF);
        assert!(decode_body(&def, &frame).is_some());
        assert!(decode_body(&def, &frame[..9]).is_none());
        let plain = Protocol::from_value_in(&doc("lsb0"), toyclone_spec()).unwrap();
        assert!(decode_body(&plain.events()[0], &frame).is_none());
        let unresolved = Protocol::from_value(&doc("lsb0")).unwrap();
        assert!(decode_body(&unresolved.events()[1], &frame).is_none());
    }

    #[test]
    fn decoding_changes_neither_the_definition_nor_the_frame() {
        let def = state_def("msb0");
        let (d0, f0) = (def.clone(), frame_with(0x5A));
        let f1 = f0.clone();
        let _ = decode_body(&def, &f1);
        assert_eq!((def, f1), (d0, f0));
    }
}
