//! MSB-first bit fields and the short and long forms of a binary layout (schema 0.3.30): the bit numbering, the loader
//! refusals, the request-driven write decoder over such layouts and the refusal of an operator value or a gate entry
//! that reads one.

use serde_json::{json, Value};

use crate::bit_fields::msb_bits;
use crate::request_write::RequestWrite;
use crate::testkit::demo_json;
use crate::{Identity, ProtoError, Protocol, Request};

// ------------------------------------------------------------------------------------------------ the bit numbering

#[test]
fn a_bit_range_reads_the_bits_from_the_most_significant_bit_of_the_first_byte() {
    // 1010_0101 0110_1000
    let raw = [0xA5, 0x68];
    assert_eq!(msb_bits(&raw, 0, 1), Some(1));
    assert_eq!(msb_bits(&raw, 0, 4), Some(0xA));
    assert_eq!(msb_bits(&raw, 4, 4), Some(0x5));
    assert_eq!(msb_bits(&raw, 6, 4), Some(0b0101));
    assert_eq!(msb_bits(&raw, 0, 16), Some(0xA568));
    assert_eq!(msb_bits(&raw, 15, 1), Some(0));
    assert_eq!(msb_bits(&raw, 13, 3), Some(0b000));
}

#[test]
fn every_width_from_1_to_8_bytes_and_every_range_equals_the_expected_value() {
    let pattern = [0x9B, 0x34, 0xE7, 0x01, 0xC8, 0x5A, 0xF2, 0x6D];
    for width in 1..=8usize {
        let raw = &pattern[..width];
        let all = raw.iter().fold(0u128, |a, b| (a << 8) | u128::from(*b));
        let bits = (width * 8) as u32;
        for first in 0..bits {
            for count in 1..=(bits - first) {
                let want = (all >> (bits - first - count)) & ((1u128 << count) - 1);
                assert_eq!(
                    msb_bits(raw, first, count),
                    Some(want as u64),
                    "width {width}, first {first}, count {count}"
                );
            }
        }
        // a range past the last bit, an empty range and one above 64 bits read nothing
        assert_eq!(msb_bits(raw, bits, 1), None);
        assert_eq!(msb_bits(raw, 0, 0), None);
        assert_eq!(msb_bits(raw, 0, bits + 1), None);
    }
    assert_eq!(msb_bits(&[0; 9], 0, 65), None);
}

// ------------------------------------------------------------------------------------------------ a layout under test

/// A flat request layout with bit fields and the short (5 bytes) and the long (6 bytes) form:
/// sync, a 12 bit address and 4 flag bits, a more bit and a 7 bit count, [a long-only tag], a sum8.
fn rq_layout() -> Value {
    json!({
        "key": "rq", "kind": "binary",
        "fields": [
            {"name": "sync", "offset": 0, "width": 1},
            {"name": "ra", "offset": 1, "width": 2, "bit_offset": 0, "bit_count": 12},
            {"name": "rf", "offset": 1, "width": 2, "bit_offset": 12, "bit_count": 4},
            {"name": "rm", "offset": 3, "width": 1, "bit_offset": 0, "bit_count": 1},
            {"name": "rn", "offset": 3, "width": 1, "bit_offset": 1, "bit_count": 7},
            {"name": "tag", "offset": 4, "width": 1, "long_only": true}
        ],
        "forms": {"short_length": 5, "long_length": 6},
        "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1},
        "evidence": "?", "source": ["capture"]
    })
}

fn sealed(mut f: Vec<u8>) -> Vec<u8> {
    let sum = f.iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f.push(sum);
    f
}

fn rq_short(address: u16, flags: u8, more: u8, count: u8) -> Vec<u8> {
    let w = (address << 4) | u16::from(flags);
    sealed(vec![0x77, (w >> 8) as u8, w as u8, (more << 7) | count])
}

fn rq_long(address: u16, flags: u8, more: u8, count: u8, tag: u8) -> Vec<u8> {
    let w = (address << 4) | u16::from(flags);
    sealed(vec![
        0x77,
        (w >> 8) as u8,
        w as u8,
        (more << 7) | count,
        tag,
    ])
}

/// The demo protocol at 0.3.30 with the `rq` layout, its request-driven write declaration and the data layout `env`.
fn doc() -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.30");
    v["steps"].as_array_mut().unwrap().push(
        json!({"key": "req", "framing": "blk", "timeout_ms": 100, "evidence": "?", "source": ["capture"]}),
    );
    v["sequences"].as_array_mut().unwrap().push(json!({
        "key": "demo_rw", "kind": "block_clone", "steps": ["ident", "read_block", "req", "write_block", "end"],
        "evidence": "?", "source": ["capture"]
    }));
    v["frame_layouts"].as_array_mut().unwrap().push(rq_layout());
    v["request_write"] = json!([{
        "key": "rq_forms", "models": ["DEMO1"], "firmware": ["9.9"], "sequence": "demo_rw", "request_step": "req",
        "request": {"layout": "rq", "address": "ra", "count": "rn"},
        "data": {"layout": "env", "address": "addr", "count": "n"},
        "payload_offset": 10, "zero_count": "end",
        "doc": "Made up.", "evidence": "?", "source": ["capture"]
    }]);
    v
}

fn layout_mut<'a>(v: &'a mut Value, key: &str) -> &'a mut Value {
    v["frame_layouts"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|l| l["key"] == key)
        .unwrap()
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = doc();
    edit(&mut v);
    Protocol::from_value(&v)
}

fn refused(edit: impl FnOnce(&mut Value), needles: &[&str]) {
    let e = load(edit)
        .err()
        .unwrap_or_else(|| panic!("{needles:?}: the document is refused"))
        .to_string();
    for n in needles {
        assert!(e.contains(n), "{n:?} in {e}");
    }
}

fn decl() -> RequestWrite {
    let p = load(|_| {}).unwrap();
    p.request_write()
        .for_identity(&Identity {
            model: "DEMO1".to_string(),
            firmware: "9.9".to_string(),
            size: 10,
        })
        .expect("in scope")
}

// ------------------------------------------------------------------------------------------------ the loader

#[test]
fn a_well_formed_layout_with_bit_fields_and_forms_loads() {
    assert!(load(|_| {}).is_ok());
}

#[test]
fn a_dictionary_without_the_new_properties_loads_exactly_as_before() {
    assert!(Protocol::from_value(&demo_json()).is_ok());
}

#[test]
fn the_loader_refuses_a_bad_bit_range_and_names_the_layout_and_the_field() {
    // a count of 0 is refused by the schema, a count above 64 as well
    for count in [0, 65] {
        refused(
            |v| layout_mut(v, "rq")["fields"][1]["bit_count"] = json!(count),
            &[],
        );
    }
    // a range that reaches past the field's last bit
    refused(
        |v| layout_mut(v, "rq")["fields"][1]["bit_offset"] = json!(5),
        &["rq", "ra", "past the last bit"],
    );
    refused(
        |v| {
            let f = &mut layout_mut(v, "rq")["fields"][3];
            f["bit_offset"] = json!(7);
            f["bit_count"] = json!(2);
        },
        &["rq", "rm", "past the last bit"],
    );
    // a little-endian bit field
    refused(
        |v| layout_mut(v, "rq")["fields"][1]["byte_order"] = json!("le"),
        &["rq", "ra", "little-endian"],
    );
    // the two properties come together
    assert!(load(|v| {
        layout_mut(v, "rq")["fields"][1]
            .as_object_mut()
            .unwrap()
            .remove("bit_count");
    })
    .is_err());
}

#[test]
fn a_field_of_3_to_8_bytes_needs_a_bit_range() {
    let wide = |v: &mut Value, width: u64| {
        let f = &mut layout_mut(v, "rq")["fields"][1];
        f["width"] = json!(width);
        let o = f.as_object_mut().unwrap();
        o.remove("bit_offset");
        o.remove("bit_count");
    };
    assert!(load(|v| wide(v, 3)).is_err());
    // with a range, an 8 byte field and a 64 bit range load
    assert!(load(|v| {
        let f = &mut layout_mut(v, "rq")["fields"][1];
        f["width"] = json!(8);
        f["bit_offset"] = json!(0);
        f["bit_count"] = json!(64);
        // the field now ends at 9, past the short length: move the forms out of the way
        layout_mut(v, "rq")["forms"] = json!({"short_length": 12, "long_length": 13});
        layout_mut(v, "rq")["fields"][5]["offset"] = json!(11);
    })
    .is_ok());
}

#[test]
fn the_loader_refuses_bad_forms_and_names_the_layout() {
    refused(
        |v| layout_mut(v, "rq")["forms"] = json!({"short_length": 6, "long_length": 6}),
        &["rq", "short length", "not below"],
    );
    refused(
        |v| layout_mut(v, "rq")["forms"] = json!({"short_length": 7, "long_length": 6}),
        &["rq", "not below"],
    );
    // a common field past the short length
    refused(
        |v| layout_mut(v, "rq")["forms"] = json!({"short_length": 3, "long_length": 6}),
        &["rq", "common field", "short length"],
    );
    // a long-only field past the long length
    refused(
        |v| layout_mut(v, "rq")["fields"][5]["offset"] = json!(6),
        &["rq", "tag", "long length"],
    );
    // long-only in a layout without forms
    refused(
        |v| {
            layout_mut(v, "rq").as_object_mut().unwrap().remove("forms");
        },
        &["rq", "tag", "without forms"],
    );
    // the length field cannot be a long-only field
    refused(
        |v| {
            layout_mut(v, "rq")["fields"][5]["long_only"] = json!(true);
            layout_mut(v, "rq")["length"] = json!({"field": "tag", "adjust": 0});
        },
        &["rq", "length field", "long_only"],
    );
}

#[test]
fn a_dictionary_below_0_3_30_that_uses_a_new_property_is_refused_naming_it() {
    let old = |v: &mut Value| v["schema_version"] = json!("0.3.29");
    // bit_offset
    refused(old, &["bit_offset", "0.3.30"]);
    // forms alone
    refused(
        |v| {
            old(v);
            let l = layout_mut(v, "rq");
            for f in l["fields"].as_array_mut().unwrap() {
                let o = f.as_object_mut().unwrap();
                o.remove("bit_offset");
                o.remove("bit_count");
                o.remove("long_only");
            }
            l["fields"][1]["width"] = json!(1);
            l["fields"][2]["offset"] = json!(2);
            l["fields"][2]["width"] = json!(1);
            l["fields"][3]["offset"] = json!(3);
            l["fields"][4]["offset"] = json!(3);
            l["fields"][5]["offset"] = json!(4);
        },
        &["forms", "0.3.30"],
    );
    // long_only alone
    refused(
        |v| {
            old(v);
            let l = layout_mut(v, "rq");
            l.as_object_mut().unwrap().remove("forms");
            for f in l["fields"].as_array_mut().unwrap() {
                let o = f.as_object_mut().unwrap();
                o.remove("bit_offset");
                o.remove("bit_count");
            }
            l["fields"][1]["width"] = json!(1);
            l["fields"][2]["width"] = json!(1);
            l["fields"][2]["offset"] = json!(2);
            l["fields"][3]["offset"] = json!(3);
            l["fields"][4]["offset"] = json!(3);
        },
        &["long_only", "0.3.30"],
    );
    // mirror
    refused(
        |v| {
            old(v);
            v["items"][1]["mirror"] = json!({"record": "r", "field": "f", "selector": "gain"});
            v["frame_layouts"]
                .as_array_mut()
                .unwrap()
                .retain(|l| l["key"] != "rq");
            v.as_object_mut().unwrap().remove("request_write");
        },
        &["mirror", "0.3.30"],
    );
}

// ------------------------------------------------------------------------------------------------ the decoder

#[test]
fn two_bit_fields_over_the_same_bytes_each_read_only_their_own_bits() {
    let d = decl();
    for (a, f, n) in [(0xABC, 0x3, 0x55), (0x001, 0xF, 0x7F), (0xFFF, 0x0, 0x01)] {
        // the flags bits change and the address does not
        let r = d.decode_request(&rq_short(a, f, 1, n)).unwrap();
        assert_eq!((r.address, r.count), (u32::from(a), u32::from(n)));
        let other = d.decode_request(&rq_short(a, f ^ 0xF, 0, n)).unwrap();
        assert_eq!(other, r, "the flag and the more bits are not read");
    }
}

#[test]
fn a_short_and_a_long_request_decode_to_the_address_and_the_count() {
    let d = decl();
    assert_eq!(
        d.decode_request(&rq_short(0x123, 5, 1, 64)),
        Some(Request {
            address: 0x123,
            count: 64
        })
    );
    assert_eq!(
        d.decode_request(&rq_long(0x123, 5, 1, 64, 0xEE)),
        Some(Request {
            address: 0x123,
            count: 64
        })
    );
    // the long-only field does not matter to the request
    assert_eq!(
        d.decode_request(&rq_long(0x123, 5, 1, 64, 0x00)),
        d.decode_request(&rq_long(0x123, 5, 1, 64, 0xFF))
    );
}

#[test]
fn a_request_of_neither_length_or_with_a_wrong_checksum_decodes_to_nothing() {
    let d = decl();
    let mut four = rq_short(1, 0, 0, 1);
    four.pop();
    assert_eq!(d.decode_request(&four), None);
    let mut seven = rq_long(1, 0, 0, 1, 2);
    seven.push(0);
    assert_eq!(d.decode_request(&seven), None);
    let mut bad = rq_short(1, 0, 0, 1);
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(d.decode_request(&bad), None);
    let mut bad = rq_long(1, 0, 0, 1, 2);
    *bad.last_mut().unwrap() ^= 1;
    assert_eq!(d.decode_request(&bad), None);
    assert_eq!(d.decode_request(&[]), None);
}

#[test]
fn a_short_frame_has_every_common_field_and_a_long_frame_every_field() {
    // read the layout through a declaration that asks for the long-only field as its count: the short form has none
    let mut v = doc();
    v["request_write"][0]["request"]["count"] = json!("tag");
    let p = Protocol::from_value(&v).unwrap();
    let d = p
        .request_write()
        .for_identity(&Identity {
            model: "DEMO1".to_string(),
            firmware: "9.9".to_string(),
            size: 10,
        })
        .unwrap();
    assert_eq!(d.decode_request(&rq_short(2, 0, 0, 3)), None);
    assert_eq!(
        d.decode_request(&rq_long(2, 0, 0, 3, 9)),
        Some(Request {
            address: 2,
            count: 9
        })
    );
}

#[test]
fn a_length_field_and_the_checksum_must_hold_for_the_frames_actual_length() {
    // a length field in a layout with forms: value + adjust is the frame length of the form
    let mut v = doc();
    {
        let l = layout_mut(&mut v, "rq");
        l["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "len", "offset": 0, "width": 1}));
        l["fields"].as_array_mut().unwrap().remove(0);
        l["length"] = json!({"field": "len", "adjust": 0});
    }
    let p = Protocol::from_value(&v).unwrap();
    let d = p
        .request_write()
        .for_identity(&Identity {
            model: "DEMO1".to_string(),
            firmware: "9.9".to_string(),
            size: 10,
        })
        .unwrap();
    // the first byte is the frame length: 5 for the short form, 6 for the long form
    let mut short = rq_short(7, 0, 0, 9);
    short[0] = 5;
    let mut long = rq_long(7, 0, 0, 9, 1);
    long[0] = 6;
    let reseal = |mut f: Vec<u8>| {
        f.pop();
        sealed(f)
    };
    assert!(d.decode_request(&reseal(short.clone())).is_some());
    assert!(d.decode_request(&reseal(long.clone())).is_some());
    // the short form's length byte on a long frame, and the other way round
    let mut wrong = long.clone();
    wrong[0] = 5;
    assert_eq!(d.decode_request(&reseal(wrong)), None);
    let mut wrong = short;
    wrong[0] = 6;
    assert_eq!(d.decode_request(&reseal(wrong)), None);
}

#[test]
fn a_request_driven_write_without_the_new_forms_decodes_as_before() {
    let p = Protocol::from_value(&{
        let mut v = doc();
        v["request_write"][0]["request"] =
            json!({"layout": "env", "address": "addr", "count": "n"});
        v
    })
    .unwrap();
    let d = p
        .request_write()
        .for_identity(&Identity {
            model: "DEMO1".to_string(),
            firmware: "9.9".to_string(),
            size: 10,
        })
        .unwrap();
    let mut inner = vec![0x52, 0x01, 0x07, 0x00];
    inner.extend_from_slice(&5u32.to_le_bytes());
    inner.extend_from_slice(&3u16.to_le_bytes());
    let mut f = vec![0x55, inner.len() as u8, 0];
    f.extend_from_slice(&inner);
    let sum = f[1..].iter().fold(0u8, |a, &b| a.wrapping_add(b));
    f.push(sum);
    assert_eq!(
        d.decode_request(&f),
        Some(Request {
            address: 5,
            count: 3
        })
    );
}

// ------------------------------------------------------------------------------------------------ operator values and the gate

fn gate_entry(layout: &str) -> Value {
    let field = if layout == "blk_req" { "op" } else { "sync" };
    json!({
        "id": "g_rq",
        "match": {"kind": "structured", "layout": layout, "where": [{"field": field, "equals": 119}]},
        "evidence": "?", "source": ["capture"]
    })
}

#[test]
fn a_gate_entry_that_reads_a_layout_with_bit_fields_or_forms_is_refused_naming_entry_and_layout() {
    for section in ["read_allowlist", "write_set", "deny"] {
        let e = load(|v| v[section].as_array_mut().unwrap().push(gate_entry("rq")))
            .err()
            .unwrap_or_else(|| panic!("{section}: refused"))
            .to_string();
        assert!(e.contains("g_rq") && e.contains("rq"), "{section}: {e}");
    }
}

#[test]
fn a_gate_entry_reached_through_a_payload_layout_is_refused_too() {
    // `outer` is a plain layout whose payload layout is `rq`
    let e = load(|v| {
        v["frame_layouts"].as_array_mut().unwrap().push(json!({
            "key": "outer", "kind": "binary",
            "fields": [{"name": "sync", "offset": 0, "width": 1}],
            "payload": {"start": 1, "end": -1, "layout": "rq"},
            "evidence": "?", "source": ["capture"]
        }));
        v["write_set"]
            .as_array_mut()
            .unwrap()
            .push(gate_entry("outer"));
    })
    .expect_err("refused")
    .to_string();
    assert!(
        e.contains("g_rq") && e.contains("outer") && e.contains("rq"),
        "{e}"
    );
}

#[test]
fn a_gate_entry_on_a_plain_layout_is_not_refused() {
    assert!(load(|v| {
        v["write_set"]
            .as_array_mut()
            .unwrap()
            .push(gate_entry("blk_req"));
    })
    .is_ok());
}

#[test]
fn an_operator_value_on_a_layout_with_bit_fields_or_forms_is_refused_naming_value_and_layout() {
    let e = load(|v| {
        v["write_set"].as_array_mut().unwrap().push(json!({
            "id": "w_rq", "match": {"kind": "structured", "layout": "rq", "where": [{"field": "sync", "equals": 119}]},
            "evidence": "?", "source": ["capture"]
        }));
        v["operator_values"] = json!([{
            "key": "ov", "models": ["DEMO1"], "firmware": ["9.9"], "step": "live_set", "rule": "w_rq", "layout": "rq",
            "field": "rn", "type": "uint", "min": 0, "max": 100, "required": true, "evidence": "?", "source": ["capture"]
        }]);
    })
    .expect_err("refused")
    .to_string();
    assert!(e.contains("ov") && e.contains("rq"), "{e}");
}
