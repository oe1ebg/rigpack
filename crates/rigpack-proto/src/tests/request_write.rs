//! The request-driven write (schema 0.3.15, capability P26): the loader refusals, the scope, the slice helper and the
//! machine shape. The demo protocol's `env` frame (a head byte, a little-endian size, an `inner` message, a checksum)
//! carries both the radio's request and the host's data frame.

use serde_json::{json, Value};

use crate::request_write::{send_served, Reply, RequestServer, ZeroCount};
use crate::testkit::{approved, demo_json, demo_protocol};
use crate::{Action, Identity, ProtoError, Protocol, Served};

/// An `env` frame around the `inner` message bytes.
fn env(inner: &[u8]) -> Vec<u8> {
    let mut f = vec![0x55, inner.len() as u8, 0];
    f.extend_from_slice(inner);
    let sum = f[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f.push(sum);
    f
}

fn header(address: u32, count: u16) -> Vec<u8> {
    let mut h = vec![0x52, 0x01, 0x07, 0x00];
    h.extend_from_slice(&address.to_le_bytes());
    h.extend_from_slice(&count.to_le_bytes());
    h
}

fn request(address: u32, count: u16) -> Vec<u8> {
    env(&header(address, count))
}

fn data(address: u32, bytes: &[u8]) -> Vec<u8> {
    let mut inner = header(address, bytes.len() as u16);
    inner.extend_from_slice(bytes);
    env(&inner)
}

fn decl() -> Value {
    json!({
        "key": "rq", "models": ["DEMO1"], "firmware": ["9.9"], "sequence": "demo_rw", "request_step": "req",
        "request": {"layout": "env", "address": "addr", "count": "n"},
        "data": {"layout": "env", "address": "addr", "count": "n"},
        "payload_offset": 10, "zero_count": "end",
        "doc": "Made up.", "evidence": "?", "source": ["capture"]
    })
}

fn doc(edit: impl FnOnce(&mut Value)) -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.15");
    v["steps"].as_array_mut().unwrap().push(
        json!({"key": "req", "framing": "blk", "timeout_ms": 100, "evidence": "?", "source": ["capture"]}),
    );
    v["sequences"].as_array_mut().unwrap().push(json!({
        "key": "demo_rw", "kind": "block_clone", "steps": ["ident", "read_block", "req", "write_block", "end"],
        "evidence": "?", "source": ["capture"]
    }));
    v["request_write"] = json!([decl()]);
    edit(&mut v["request_write"][0]);
    v
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    Protocol::from_value(&doc(edit))
}

fn id(model: &str, firmware: &str) -> Identity {
    Identity {
        model: model.to_string(),
        firmware: firmware.to_string(),
        size: 10,
    }
}

fn refused(edit: impl FnOnce(&mut Value), needle: &str) {
    let e = load(edit)
        .err()
        .unwrap_or_else(|| panic!("{needle:?}: the declaration is refused"));
    let text = e.to_string();
    assert!(text.contains("request_write rq"), "names the entry: {text}");
    assert!(text.contains(needle), "{needle:?} in {text}");
}

#[test]
fn a_well_formed_declaration_loads_and_is_scoped_by_model_and_firmware() {
    let p = load(|_| {}).unwrap();
    let set = p.request_write();
    assert_eq!(set.keys(), vec!["rq"]);
    let rw = set.for_identity(&id("DEMO1", "9.9")).expect("in scope");
    assert_eq!(rw.sequence, "demo_rw");
    assert_eq!(rw.zero_count, ZeroCount::End);
    assert!(set.for_identity(&id("DEMO1", "9.8")).is_none());
    assert!(set.for_identity(&id("DEMO2", "9.9")).is_none());
}

#[test]
fn a_protocol_without_the_section_loads_unchanged() {
    assert!(demo_protocol().request_write().is_empty());
    assert!(demo_protocol()
        .request_write()
        .for_identity(&id("DEMO1", "9.9"))
        .is_none());
}

#[test]
fn every_broken_reference_is_refused_with_the_entry_and_the_problem() {
    refused(|d| d["sequence"] = json!("nope"), "not a sequence");
    refused(|d| d["request_step"] = json!("nope"), "request step");
    refused(|d| d["request_step"] = json!("live_get"), "request step");
    refused(
        |d| d["request"]["layout"] = json!("nope"),
        "unknown frame layout",
    );
    refused(
        |d| d["data"]["layout"] = json!("nope"),
        "unknown frame layout",
    );
    refused(
        |d| d["request"]["layout"] = json!("line"),
        "not a binary layout",
    );
    refused(|d| d["request"]["address"] = json!("nope"), "address field");
    refused(|d| d["request"]["count"] = json!("nope"), "count field");
    refused(|d| d["data"]["address"] = json!("nope"), "address field");
    refused(|d| d["data"]["count"] = json!("nope"), "count field");
    refused(|d| d["data"]["count"] = json!("addr"), "same field");
    refused(|d| d["data"]["count"] = json!("size"), "same layout");
    // an empty scope is refused by the schema already
    assert!(load(|d| d["models"] = json!([])).is_err());
    assert!(load(|d| d["firmware"] = json!([])).is_err());
    assert!(load(|d| d["zero_count"] = json!("allow")).is_err());
    refused(|d| d["payload_offset"] = json!(9), "payload offset");
}

#[test]
fn a_model_that_no_write_rule_targets_is_refused() {
    let only_targeted = |models: Value| {
        let mut v = doc(|d| d["models"] = models);
        for w in v["write_set"].as_array_mut().unwrap() {
            w["targets"] = json!(["DEMO1"]);
        }
        Protocol::from_value(&v)
    };
    assert!(only_targeted(json!(["DEMO1"])).is_ok());
    let e = only_targeted(json!(["NOPE"])).err().unwrap().to_string();
    assert!(
        e.contains("request_write rq") && e.contains("not a target"),
        "{e}"
    );
}

#[test]
fn a_duplicate_key_and_an_old_schema_version_are_refused() {
    let mut v = doc(|_| {});
    let second = v["request_write"][0].clone();
    v["request_write"].as_array_mut().unwrap().push(second);
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("listed twice"), "{e}");
    let mut v = doc(|_| {});
    v["schema_version"] = json!("0.3.14");
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("0.3.15"), "{e}");
}

type Approved = crate::ApprovedImage;

fn image() -> Approved {
    let img: Vec<u8> = (1..=10).collect();
    approved(&img, &img)
}

fn rw() -> crate::RequestWrite {
    load(|_| {})
        .unwrap()
        .request_write()
        .for_identity(&id("DEMO1", "9.9"))
        .unwrap()
}

#[test]
fn the_frames_decode_by_the_declared_layouts() {
    let rw = rw();
    let r = rw.decode_request(&request(6, 3)).unwrap();
    assert_eq!((r.address, r.count), (6, 3));
    let frame = data(2, &[7, 8]);
    let d = rw.decode_data(&frame).unwrap();
    assert_eq!((d.address, d.count, d.payload), (2, 2, &[7u8, 8][..]));
    // a broken checksum, a wrong length and a short frame decode as nothing
    let mut bad = request(6, 3);
    *bad.last_mut().unwrap() ^= 1;
    assert!(rw.decode_request(&bad).is_none());
    assert!(rw.decode_request(&request(6, 3)[..5]).is_none());
    assert!(rw.decode_data(&[0x55]).is_none());
}

#[test]
fn the_helper_serves_exactly_the_approved_bytes() {
    let (rw, img) = (rw(), image());
    assert_eq!(rw.serve(&img, 0, 1).unwrap(), &[1]);
    assert_eq!(rw.serve(&img, 9, 1).unwrap(), &[10]);
    assert_eq!(rw.serve(&img, 0, 10).unwrap(), img.image());
    assert_eq!(rw.serve(&img, 3, 4).unwrap(), &[4, 5, 6, 7]);
    assert_eq!(rw.serve(&img, 10, 0).unwrap(), &[] as &[u8]);
}

#[test]
fn the_helper_refuses_a_range_that_is_not_fully_inside_the_image() {
    let (rw, img) = (rw(), image());
    let e = rw.serve(&img, 10, 1).unwrap_err();
    assert_eq!((e.offset, e.region), (10, "image"));
    let e = rw.serve(&img, 400, 1).unwrap_err();
    assert_eq!(e.offset, 400);
    let e = rw.serve(&img, 8, 5).unwrap_err();
    assert_eq!((e.offset, e.region), (10, "image"));
    assert!(e.to_string().contains("offset 10"));
    let e = rw.serve(&img, 11, 0).unwrap_err();
    assert_eq!(e.offset, 11);
}

#[test]
fn a_count_of_zero_is_refused_when_the_declaration_forbids_it() {
    let p = load(|d| d["zero_count"] = json!("refuse")).unwrap();
    let rw = p.request_write().for_identity(&id("DEMO1", "9.9")).unwrap();
    assert_eq!(rw.zero_count, ZeroCount::Refuse);
    let e = rw.serve(&image(), 4, 0).unwrap_err();
    assert_eq!((e.offset, e.region), (4, "request"));
}

fn build(address: u32, bytes: &[u8]) -> Vec<u8> {
    data(address, bytes)
}

#[test]
fn the_server_follows_the_radio_in_its_order_and_size_and_serves_a_repeat_again() {
    let server = RequestServer::new(rw(), image());
    let asks = [(6u32, 4u16), (0, 2), (2, 1), (6, 4), (9, 1)];
    let mut served = Vec::new();
    for (a, n) in asks {
        let Reply::Serve(s) = server.on_request(&request(a, n), build) else {
            panic!("served")
        };
        assert_eq!(s.request, request(a, n));
        served.push(s.frame);
    }
    let img = server.approved().to_vec();
    for ((a, n), frame) in asks.iter().zip(&served) {
        let want = &img[*a as usize..*a as usize + *n as usize];
        assert_eq!(frame, &data(*a, want), "exactly the requested slice");
    }
    assert_eq!(
        served[0], served[3],
        "a repeated request gives an identical frame"
    );
    assert_eq!(served.len(), 5, "a skipped slice (4..6) gives no frame");
}

#[test]
fn the_server_ends_on_a_zero_count_and_refuses_what_the_image_does_not_hold() {
    let server = RequestServer::new(rw(), image());
    assert_eq!(server.on_request(&request(0, 0), build), Reply::End);
    assert_eq!(server.on_request(&[1, 2, 3], build), Reply::Unexpected);
    let Reply::Serve(s) = server.on_request(&request(8, 5), build) else {
        panic!("a serve with no frame")
    };
    assert!(
        s.frame.is_empty(),
        "an empty frame decodes as no data frame"
    );
    assert!(server.decl().decode_data(&s.frame).is_none());
}

#[test]
fn a_served_frame_is_a_serve_action_never_a_send() {
    let p = demo_protocol();
    let step = p.resolve("write_block").unwrap();
    let mut core = crate::machine::Core::new(p);
    let mut out = Vec::new();
    let served = Served {
        request: vec![1],
        frame: vec![2, 3],
    };
    send_served(&mut core, &mut out, 0, &step, served.clone(), (None, None));
    assert_eq!(out[0], Action::Serve(served));
    assert!(matches!(out[1], Action::Wait(_)));
    assert!(!out.iter().any(|a| matches!(a, Action::Send(_))));
}

#[test]
fn a_field_may_be_named_with_its_layout_and_a_wrong_layout_is_refused() {
    let p = load(|d| {
        d["request"]["address"] = json!("inner.addr");
        d["request"]["count"] = json!("inner.n");
    })
    .unwrap();
    let rw = p.request_write().for_identity(&id("DEMO1", "9.9")).unwrap();
    let r = rw.decode_request(&request(6, 3)).unwrap();
    assert_eq!((r.address, r.count), (6, 3));
    // `env` has no field `addr`: naming it there is refused
    refused(
        |d| d["request"]["address"] = json!("env.addr"),
        "address field",
    );
}

/// The checksum kinds of schema 1.2.0 (issue 473): the one arithmetic, on frames worked out by hand.
mod kinds {
    use crate::request_write::checksum_holds;

    fn ones(frame: &[u8], span: (usize, usize), at: usize, order: &str) -> bool {
        checksum_holds("ones16", Some(order), None, frame, span, at)
    }

    fn inv(frame: &[u8], span: (usize, usize), at: usize, constant: i64) -> bool {
        checksum_holds("inv_sum8_plus", None, Some(constant), frame, span, at)
    }

    #[test]
    fn ones16_holds_for_even_and_odd_spans_in_both_byte_orders() {
        for order in ["be", "le"] {
            assert!(ones(&[1, 2, 3, 4, 0xfb, 0xf9], (0, 4), 4, order));
            assert!(ones(&[1, 2, 3, 0xfb, 0xfd], (0, 3), 3, order));
            // the checksum bytes in the other order do not match
            assert!(!ones(&[1, 2, 3, 4, 0xf9, 0xfb], (0, 4), 4, order));
            assert!(!ones(&[1, 2, 3, 0xfd, 0xfb], (0, 3), 3, order));
            // one changed checksum byte, one changed span byte
            assert!(!ones(&[1, 2, 3, 4, 0xfb, 0xf8], (0, 4), 4, order));
            assert!(!ones(&[1, 2, 3, 5, 0xfb, 0xf9], (0, 4), 4, order));
        }
    }

    #[test]
    fn ones16_folds_every_carry_and_has_no_special_case_for_zero_or_ffff() {
        for order in ["be", "le"] {
            // 0xffff + 0xffff + 0x0001 = 0x1ffff: the first fold gives 0x10000, a second fold gives 1
            assert!(ones(
                &[0xff, 0xff, 0xff, 0xff, 0, 1, 0xff, 0xfe],
                (0, 6),
                6,
                order
            ));
            // a sum of 0 is stored as 0xffff, a sum of 0xffff as 0x0000
            assert!(ones(&[0, 0, 0xff, 0xff], (0, 2), 2, order));
            assert!(ones(&[0xff, 0xff, 0, 0], (0, 2), 2, order));
            assert!(!ones(&[0xff, 0xff, 0xff, 0xff], (0, 2), 2, order));
        }
    }

    #[test]
    fn ones16_counts_a_stored_checksum_inside_the_span_as_zero() {
        for order in ["be", "le"] {
            // the span is the whole frame, the checksum sits at 2 and 3
            assert!(ones(&[1, 2, 0xfb, 0xf9, 3, 4], (0, 6), 2, order));
            assert!(!ones(&[1, 2, 0xfb, 0xf8, 3, 4], (0, 6), 2, order));
            // half of it inside the span
            assert!(ones(&[1, 2, 0xfe, 0xfd], (0, 3), 2, order));
        }
    }

    #[test]
    fn inv_sum8_plus_inverts_first_then_adds_the_constant() {
        assert!(inv(&[1, 2, 0xfc], (0, 2), 2, 0));
        assert!(inv(&[1, 2, 0x01], (0, 2), 2, 5));
        // the sum of 0 inverts to 0xff, and 0xff + 5 wraps to 4
        assert!(inv(&[0, 4], (0, 1), 1, 5));
        assert!(inv(&[0, 0xff], (0, 1), 1, 0));
        // not the plain sum8 byte, not NOT(sum + constant), not a changed span byte
        assert!(!inv(&[1, 2, 3], (0, 2), 2, 0));
        assert!(!inv(&[1, 2, 0xf7], (0, 2), 2, 5));
        assert!(!inv(&[1, 3, 0xfc], (0, 2), 2, 0));
        // the stored byte inside the span is summed as it is
        assert!(inv(&[1, 2, 0x7e], (0, 3), 2, 0));
        assert!(!inv(&[1, 2, 0xfc], (0, 3), 2, 0));
    }

    #[test]
    fn a_span_or_checksum_outside_the_frame_never_holds() {
        assert!(!ones(&[1, 2, 3, 4], (0, 5), 2, "be"));
        assert!(!ones(&[1, 2, 3, 4], (3, 2), 2, "be"));
        // the two stored bytes must both lie inside the frame
        assert!(!ones(&[1, 2, 3, 0xfd], (0, 3), 3, "be"));
        assert!(!ones(&[1, 2], (0, 2), 9, "be"));
        assert!(!inv(&[1, 2], (0, 2), 2, 0));
        assert!(!inv(&[1, 2], (0, 3), 1, 0));
        assert!(!checksum_holds("sum8", None, None, &[1, 2], (0, 2), 2));
        // a kind that is not checked never holds
        assert!(!checksum_holds("crc8", None, None, &[1, 2, 3], (0, 2), 2));
    }
}

/// A request-write document at schema 1.2.0 whose `env` layout carries `checksum`; `adjust` is the length adjust and
/// `end` the payload end, which follow the width of the checksum.
fn doc_with(version: &str, checksum: Value, adjust: i64, end: i64) -> Value {
    let mut v = doc(|_| {});
    v["schema_version"] = json!(version);
    for l in v["frame_layouts"].as_array_mut().unwrap() {
        if l["key"] == "env" {
            l["checksum"] = checksum.clone();
            l["length"]["adjust"] = json!(adjust);
            l["payload"]["end"] = json!(end);
        }
    }
    v
}

/// The reference of these tests: the checksum bytes of an `env` frame, worked out by words and by plain loops.
fn frame_with(kind: &str, order: &str, constant: u8, inner: &[u8]) -> Vec<u8> {
    // the size field holds the inner length: the frame is that many bytes plus 4 (one checksum byte) or 5 (two)
    let mut f = vec![0x55];
    f.extend_from_slice(&(inner.len() as u16).to_le_bytes());
    f.extend_from_slice(inner);
    let span = f[1..].to_vec();
    if kind == "ones16" {
        let mut padded = span.clone();
        if padded.len() % 2 == 1 {
            padded.push(0);
        }
        let mut sum = 0u32;
        for w in padded.chunks(2) {
            sum += if order == "le" {
                u32::from(w[1]) << 8 | u32::from(w[0])
            } else {
                u32::from(w[0]) << 8 | u32::from(w[1])
            };
        }
        while sum >> 16 != 0 {
            sum = (sum & 0xffff) + (sum >> 16);
        }
        let ck = !(sum as u16);
        if order == "le" {
            f.extend_from_slice(&ck.to_le_bytes());
        } else {
            f.extend_from_slice(&ck.to_be_bytes());
        }
    } else {
        let sum = span.iter().fold(0u8, |a, &b| a.wrapping_add(b));
        f.push((255 - sum).wrapping_add(constant));
    }
    f
}

fn rw_of(v: &Value) -> crate::RequestWrite {
    // the request-write loader alone: the gate's rules check the same dictionary on their own
    crate::request_write::load(v)
        .unwrap()
        .for_identity(&id("DEMO1", "9.9"))
        .unwrap()
}

#[test]
fn a_request_write_layout_reads_a_frame_of_each_new_kind() {
    for (ck, kind, order, constant, adjust, end) in [
        (
            json!({"kind": "ones16", "start": 1, "end": -2, "at": -2, "byte_order": "be"}),
            "ones16",
            "be",
            0u8,
            5,
            -2,
        ),
        (
            json!({"kind": "ones16", "start": 1, "end": -2, "at": -2, "byte_order": "le"}),
            "ones16",
            "le",
            0,
            5,
            -2,
        ),
        (
            json!({"kind": "inv_sum8_plus", "start": 1, "end": -1, "at": -1, "constant": 7}),
            "inv_sum8_plus",
            "be",
            7,
            4,
            -1,
        ),
    ] {
        let rw = rw_of(&doc_with("1.2.0", ck, adjust, end));
        let (hdr, even) = (header(6, 3), header(6, 3));
        let mut odd = hdr.clone();
        odd.push(1);
        for inner in [even, odd] {
            let good = frame_with(kind, order, constant, &inner);
            let r = rw.decode_request(&good).unwrap_or_else(|| {
                panic!("{kind} {order} {} bytes is read", good.len());
            });
            assert_eq!((r.address, r.count), (6, 3));
            let mut bad = good.clone();
            *bad.last_mut().unwrap() ^= 1;
            assert!(rw.decode_request(&bad).is_none(), "{kind} {order}");
        }
    }
}

#[test]
fn a_new_checksum_kind_needs_schema_1_2_0_and_an_unknown_kind_is_refused() {
    let ones = json!({"kind": "ones16", "start": 1, "end": -2, "at": -2, "byte_order": "be"});
    let plus = json!({"kind": "inv_sum8_plus", "start": 1, "end": -1, "at": -1, "constant": 1});
    for ck in [ones, plus] {
        assert!(crate::request_write::load(&doc_with("1.2.0", ck.clone(), 4, -1)).is_ok());
        let e = crate::request_write::load(&doc_with("1.1.0", ck.clone(), 4, -1))
            .unwrap_err()
            .to_string();
        assert!(e.contains("env") && e.contains("1.2.0"), "{e}");
        assert!(e.contains(ck["kind"].as_str().unwrap()), "{e}");
    }
    let e = crate::request_write::load(&doc_with(
        "1.2.0",
        json!({"kind": "crc8", "start": 1, "end": -1, "at": -1}),
        4,
        -1,
    ))
    .unwrap_err()
    .to_string();
    assert!(e.contains("env") && e.contains("crc8"), "{e}");
}

#[test]
fn every_part_of_a_request_write_is_in_the_declaration_compare() {
    let base = rw();
    assert!(base.same_declaration(&rw()));
    type Edit = Box<dyn Fn(&mut crate::RequestWrite)>;
    let edits: Vec<(&str, Edit)> = vec![
        ("key", Box::new(|r| r.key = "x".into())),
        ("sequence", Box::new(|r| r.sequence = "x".into())),
        ("request step", Box::new(|r| r.request_step = "x".into())),
        (
            "request layout",
            Box::new(|r| r.request.layout = "x".into()),
        ),
        (
            "request address",
            Box::new(|r| r.request.address = "x".into()),
        ),
        ("request count", Box::new(|r| r.request.count = "x".into())),
        ("data layout", Box::new(|r| r.data.layout = "x".into())),
        ("data address", Box::new(|r| r.data.address = "x".into())),
        ("data count", Box::new(|r| r.data.count = "x".into())),
        ("payload offset", Box::new(|r| r.payload_offset += 1)),
        ("zero count", Box::new(|r| r.zero_count = ZeroCount::Refuse)),
    ];
    for (what, edit) in edits {
        let mut other = rw();
        edit(&mut other);
        assert!(!base.same_declaration(&other), "{what} is in the compare");
    }
}

#[test]
fn the_frame_layouts_are_left_out_of_the_declaration_compare() {
    // the same declaration from a protocol with one more layout
    let mut v = doc(|_| {});
    let layouts = v["frame_layouts"].as_array_mut().unwrap();
    let mut more = layouts[0].clone();
    more["key"] = json!("one_more");
    layouts.push(more);
    let p = Protocol::from_value(&v).unwrap();
    let other = p.request_write().for_identity(&id("DEMO1", "9.9"));
    assert!(rw().same_declaration(&other.unwrap()));
}
