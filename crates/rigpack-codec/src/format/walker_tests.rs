//! Unit tests of the walker against the synthetic demo pack and against fields built in the test.

use super::*;
use crate::testkit::{demo_codec, demo_spec, hx};
use serde_json::json;

fn field(v: Value) -> Field {
    let mut base = json!({"key": "t.f", "record": "t", "offset": 0, "size": 1, "type": "u8", "kind": "decoded"});
    for (k, x) in v.as_object().unwrap() {
        base[k] = x.clone();
    }
    serde_json::from_value(base).unwrap()
}

fn val(f: &Field, bytes: &[u8]) -> Value {
    match demo_codec()
        .decode_field(f, bytes, At::new(0, "t"))
        .unwrap()
    {
        FieldValue::Value(v) => v,
        FieldValue::Raw(h) => panic!("raw {h}"),
    }
}

fn enc(f: &Field, v: Value, size: usize) -> Vec<u8> {
    let mut b = vec![0u8; size];
    demo_codec().encode_field(f, &v, &mut b, 0).unwrap();
    b
}

#[test]
fn integers_of_every_width_and_order() {
    let cases: &[(&str, &[u8], i128)] = &[
        ("u8", &[0xFE], 254),
        ("s8", &[0xFE], -2),
        ("u16be", &[0x01, 0x02], 0x0102),
        ("s16be", &[0xFF, 0xFE], -2),
        ("u16le", &[0x02, 0x01], 0x0102),
        ("s16le", &[0xFE, 0xFF], -2),
        ("u24le", &[1, 2, 3], 0x030201),
        ("u24be", &[1, 2, 3], 0x010203),
        ("s24be", &[0xFF, 0xFF, 0xFE], -2),
        ("u32be", &[0, 0, 1, 0], 256),
        ("u32le", &[1, 0, 0, 0], 1),
        ("s32le", &[0xFF, 0xFF, 0xFF, 0xFF], -1),
        ("s32be", &[0x80, 0, 0, 0], -(1 << 31)),
        ("u40le", &[1, 0, 0, 0, 1], (1 << 32) + 1),
        ("u48be", &[1, 0, 0, 0, 0, 2], (1 << 40) + 2),
        ("s56le", &[0xFF; 7], -1),
        ("u56be", &[0, 0, 0, 0, 0, 1, 0], 256),
        ("u64le", &[1, 0, 0, 0, 0, 0, 0, 0], 1),
        ("u64be", &[0xFF; 8], i128::from(u64::MAX)),
        ("s64be", &[0xFF; 8], -1),
        ("s64le", &[0, 0, 0, 0, 0, 0, 0, 0x80], i128::from(i64::MIN)),
    ];
    for (ty, bytes, want) in cases {
        let f = field(json!({"type": ty, "size": bytes.len()}));
        let v = val(&f, bytes);
        assert_eq!(value_int(&v), Some(*want), "{ty}");
        assert_eq!(enc(&f, v, bytes.len()), *bytes, "{ty} back");
    }
}

#[test]
fn integer_type_names() {
    for ok in [
        "u8", "s8", "u16le", "s16be", "u24be", "u32le", "u40be", "u48le", "u56be", "s64le",
    ] {
        assert!(int_shape(ok).is_some(), "{ok}");
        assert!(is_builtin_type(ok));
    }
    for bad in [
        "u16", "u12le", "u72be", "x16le", "u8le", "", "s", "u16xx", "ule",
    ] {
        assert!(int_shape(bad).is_none(), "{bad}");
    }
    let s = int_shape("s24be").unwrap();
    assert_eq!((s.signed, s.big_endian, s.width), (true, true, 3));
    assert!(!is_builtin_type("demo_tone"));
}

#[test]
fn integers_out_of_range_are_refused() {
    let f = field(json!({"type": "u8"}));
    let c = demo_codec();
    let mut b = [0u8; 1];
    assert!(c.encode_field(&f, &json!(256), &mut b, 0).is_err());
    assert!(c.encode_field(&f, &json!(-1), &mut b, 0).is_err());
    assert!(c.encode_field(&f, &json!("x"), &mut b, 0).is_err());
    let s = field(json!({"type": "s16le", "size": 2}));
    let mut b2 = [0u8; 2];
    assert!(c.encode_field(&s, &json!(32768), &mut b2, 0).is_err());
    c.encode_field(&s, &json!(-32768), &mut b2, 0).unwrap();
    assert_eq!(b2, [0, 0x80]);
}

#[test]
fn scale_and_bias() {
    let f = field(json!({"type": "u16be", "size": 2, "scale": 10, "bias": 5}));
    assert_eq!(val(&f, &[0x00, 0x96]), json!(1505));
    assert_eq!(enc(&f, json!(1505), 2), [0x00, 0x96]);
    let c = demo_codec();
    let mut b = [0u8; 2];
    let e = c
        .encode_field(&f, &json!(1500), &mut b, 0)
        .unwrap_err()
        .to_string();
    assert!(e.contains("not a multiple of 10"), "{e}");
    let neg = field(json!({"type": "u8", "bias": -40}));
    assert_eq!(val(&neg, &[25]), json!(-15));
    assert_eq!(enc(&neg, json!(-15), 1), [25]);
    let zero = field(json!({"type": "u8", "scale": 0}));
    assert_eq!(val(&zero, &[9]), json!(0));
    let wide = field(json!({"type": "u64be", "size": 8, "scale": 2}));
    assert!(
        c.decode_field(&wide, &[0xFF; 8], At::new(0, "t")).is_err(),
        "overflowing value"
    );
    let huge = field(json!({"type": "u64be", "size": 8}));
    assert_eq!(val(&huge, &[0xFF; 8]), json!(u64::MAX));
}

/// The refusal of a value of a field with a half step or a zero-special value: it names the field key, the absolute
/// offset of the field and the region (here the record of the field, which the test spec does not place).
fn refused(f: &Field, v: Value, base: usize) -> String {
    let mut b = vec![0u8; base + 4];
    let e = demo_codec()
        .encode_field(f, &v, &mut b, base)
        .expect_err("refused");
    let l = e.location().expect("a location");
    assert_eq!((l.offset, l.region.as_str()), (base + f.offset, "t"), "{e}");
    let m = e.to_string();
    assert!(m.contains("t.f"), "{m}");
    m
}

#[test]
fn the_half_step_decodes_raw_over_two_and_encodes_multiples_of_a_half() {
    let f = field(json!({"type": "s8", "scale": 0.5}));
    assert_eq!(f.scale, Some(Scale::Half));
    assert_eq!(val(&f, &[(-3i8) as u8]), json!(-1.5));
    assert_eq!(val(&f, &[4]), json!(2));
    assert!(
        val(&f, &[4]).is_i64(),
        "an even raw value is a JSON integer"
    );
    assert_eq!(val(&f, &[127]), json!(63.5));
    assert_eq!(val(&f, &[(-128i8) as u8]), json!(-64));
    assert_eq!(enc(&f, json!(-1.5), 1), [(-3i8) as u8]);
    assert_eq!(enc(&f, json!(2), 1), [4]);
    assert_eq!(enc(&f, json!(2.0), 1), [4]);
    // every raw value of the type: decode then encode gives the byte back
    for raw in 0..=255u8 {
        let v = val(&f, &[raw]);
        assert_eq!(enc(&f, v, 1), [raw], "raw {raw}");
    }
    // refusals: not a multiple of 0.5, not a number, and a raw value that does not fit s8 (64 -> 128)
    for (v, at) in [
        (json!(1.25), 0),
        (json!("1"), 0),
        (json!(64), 0),
        (json!(1.25), 2),
        (json!(null), 0),
    ] {
        refused(&f, v, at);
    }
    let wide = field(json!({"type": "s16le", "size": 2, "scale": 0.5}));
    assert_eq!(val(&wide, &[0xFF, 0xFF]), json!(-0.5));
    assert_eq!(enc(&wide, json!(-0.5), 2), [0xFF, 0xFF]);
}

#[test]
fn the_zero_special_value_is_the_text_at_raw_zero_and_raw_times_scale_otherwise() {
    let f = field(json!({"type": "u8", "scale": 10, "zero_value": "off"}));
    assert_eq!(val(&f, &[0]), json!("off"));
    assert_eq!(val(&f, &[1]), json!(10));
    assert_eq!(val(&f, &[255]), json!(2550));
    assert_eq!(enc(&f, json!("off"), 1), [0]);
    assert_eq!(enc(&f, json!(30), 1), [3]);
    for raw in 0..=255u8 {
        let v = val(&f, &[raw]);
        assert_eq!(enc(&f, v, 1), [raw], "raw {raw}");
    }
    // refusals: the number 0, another text, a non-multiple of the scale and a value that does not fit
    for (v, at) in [
        (json!(0), 0),
        (json!("on"), 0),
        (json!(25), 0),
        (json!(2560), 0),
        (json!(25), 3),
    ] {
        refused(&f, v, at);
    }
    // without a scale the factor is 1
    let plain = field(json!({"type": "u16le", "size": 2, "zero_value": "auto"}));
    assert_eq!(val(&plain, &[0, 0]), json!("auto"));
    assert_eq!(val(&plain, &[7, 0]), json!(7));
    assert_eq!(enc(&plain, json!(7), 2), [7, 0]);
}

#[test]
fn a_scale_that_is_neither_an_integer_nor_a_half_does_not_load() {
    for bad in [json!(0.25), json!("2"), json!(1.5)] {
        let mut v = json!({"key": "t.f", "record": "t", "offset": 0, "size": 1, "type": "u8", "kind": "decoded"});
        v["scale"] = bad;
        assert!(serde_json::from_value::<Field>(v).is_err());
    }
}

#[test]
fn masks_flags_and_bits() {
    let flag = field(json!({"type": "flag", "mask": "0x80"}));
    assert_eq!(val(&flag, &[0x80]), json!(true));
    assert_eq!(val(&flag, &[0x7F]), json!(false));
    let bits = field(json!({"type": "bits", "mask": "0x1C"}));
    assert_eq!(val(&bits, &[0b0001_0100]), json!(5));
    let masked_int = field(json!({"type": "u8", "mask": "0x0F"}));
    assert_eq!(val(&masked_int, &[0xAB]), json!(0x0B));
    // the encoder keeps the other bits of the byte
    let c = demo_codec();
    let mut b = [0b1110_0011u8];
    c.encode_field(&bits, &json!(2), &mut b, 0).unwrap();
    assert_eq!(b[0], 0b1110_1011);
    assert!(c.encode_field(&bits, &json!(8), &mut b, 0).is_err());
    assert!(c.encode_field(&bits, &json!(-1), &mut b, 0).is_err());
    let word = field(json!({"type": "u16be", "size": 2, "mask": "0x03FF"}));
    let mut w = [0xFCu8, 0x00];
    c.encode_field(&word, &json!(0x123), &mut w, 0).unwrap();
    assert_eq!(w, [0xFD, 0x23]);
    assert!(c.encode_field(&word, &json!(0x400), &mut w, 0).is_err());
    let nomask = field(json!({"type": "flag"}));
    assert!(c.encode_field(&nomask, &json!(true), &mut b, 0).is_err());
    for v in [
        json!(true),
        json!(null),
        json!(1),
        json!(0),
        json!("x"),
        json!(""),
    ] {
        let n = c.to_raw(&flag, &v).unwrap();
        assert!(n == 0 || n == 1);
    }
    assert_eq!(c.to_raw(&flag, &json!([1])).unwrap(), 1);
}

#[test]
fn enums_name_known_values_and_keep_unknown_numbers() {
    let f = field(json!({"type": "u8", "enum": "demo.mode"}));
    assert_eq!(val(&f, &[2]), json!("USB"));
    assert_eq!(val(&f, &[9]), json!(9), "outside the table: the raw number");
    assert_eq!(enc(&f, json!("AM"), 1), [1]);
    assert_eq!(enc(&f, json!(9), 1), [9]);
    let c = demo_codec();
    let mut b = [0u8];
    let e = c
        .encode_field(&f, &json!("NOPE"), &mut b, 0)
        .unwrap_err()
        .to_string();
    assert!(e.contains("not in enum demo.mode"), "{e}");
    let missing = field(json!({"type": "u8", "enum": "no.such"}));
    assert!(matches!(
        c.decode_field(&missing, &[0], At::new(0, "t")),
        Err(Error::Spec(_))
    ));
}

#[test]
fn bcd_in_both_orders_and_raw_fallback() {
    let le = field(json!({"type": "bcd_le", "size": 4, "scale": 10}));
    assert_eq!(val(&le, &[0x00, 0x50, 0x57, 0x14]), json!(145_750_000));
    assert_eq!(enc(&le, json!(145_750_000), 4), [0x00, 0x50, 0x57, 0x14]);
    let be = field(json!({"type": "bcd_be", "size": 2}));
    assert_eq!(val(&be, &[0x12, 0x34]), json!(1234));
    assert_eq!(enc(&be, json!(1234), 2), [0x12, 0x34]);
    let c = demo_codec();
    assert_eq!(
        c.decode_field(&le, &[0x00, 0x5A, 0x57, 0x14], At::new(0, "t"))
            .unwrap(),
        FieldValue::Raw("005a5714".into()),
        "a nibble above 9 keeps the bytes raw"
    );
    let mut out = Map::new();
    let f2 = field(json!({"type": "bcd_le", "size": 4, "doc_key": "x.y"}));
    let raw = c
        .decode_fields(&[&f2], &[0xFF, 0, 0, 0], At::new(40, "t"), &mut out)
        .unwrap();
    assert!(out.is_empty());
    assert_eq!(
        raw,
        vec![RawField {
            field: "t.f".into(),
            offset: 40,
            hex: "ff000000".into()
        }]
    );
    let mut b = [0u8; 2];
    assert!(c
        .encode_field(&be, &json!(12345), &mut b, 0)
        .unwrap_err()
        .to_string()
        .contains("more digits"));
    assert!(c.encode_field(&be, &json!(-1), &mut b, 0).is_err());
    // too many digits for the value type
    let long = field(json!({"type": "bcd_be", "size": 20}));
    assert!(matches!(
        c.decode_field(&long, &[0x99; 20], At::new(0, "t")).unwrap(),
        FieldValue::Raw(_)
    ));
}

#[test]
fn text_in_four_encodings_with_padding() {
    let utf16be = field(json!({"type": "utf16be", "size": 12, "padding": "U+0020"}));
    let mut b = Vec::new();
    for c in "AB\u{c4}  ".encode_utf16() {
        b.extend(c.to_be_bytes());
    }
    b.extend([0, 0x20]);
    assert_eq!(val(&utf16be, &b), json!("AB\u{c4}"));
    assert_eq!(enc(&utf16be, json!("AB\u{c4}"), 12), b);
    assert_eq!(val(&utf16be, &[0, 0x20].repeat(6)), json!(""));
    let le = field(json!({"type": "utf16le", "size": 4}));
    assert_eq!(val(&le, &[0x41, 0, 0, 0]), json!("A"));
    assert_eq!(enc(&le, json!("A"), 4), [0x41, 0, 0, 0]);
    assert!(demo_codec()
        .decode_field(&le, &[0x41], At::new(0, "t"))
        .is_err());
    let a = field(json!({"type": "ascii", "size": 6}));
    assert_eq!(val(&a, b"AB\0\0\0\0"), json!("AB"));
    assert_eq!(enc(&a, json!("AB"), 6), b"AB\0\0\0\0");
    let sp = field(json!({"type": "ascii", "size": 6, "padding": "0x20"}));
    assert_eq!(val(&sp, b"A B   "), json!("A B"));
    assert_eq!(enc(&sp, json!("A B"), 6), b"A B   ");
    let u8f = field(json!({"type": "utf8", "size": 8, "padding": "U+0020"}));
    assert_eq!(val(&u8f, "h\u{e9}llo  ".as_bytes()), json!("h\u{e9}llo"));
    assert_eq!(enc(&u8f, json!("h\u{e9}llo"), 8), "h\u{e9}llo  ".as_bytes());
    // a pad byte above 0x7F for ASCII is allowed in the 0xNN form only
    let hi = field(json!({"type": "ascii", "size": 3, "padding": "0xFF"}));
    assert_eq!(val(&hi, &[b'a', 0xFF, 0xFF]), json!("a"));
}

#[test]
fn bad_padding_is_a_spec_error() {
    let c = demo_codec();
    for p in ["U+110000", "x", "U+00E9", "0x"] {
        let f = field(json!({"type": "ascii", "size": 2, "padding": p}));
        assert!(
            matches!(
                c.decode_field(&f, b"ab", At::new(0, "t")),
                Err(Error::Spec(_))
            ),
            "{p}"
        );
    }
    let f = field(json!({"type": "utf16le", "size": 2, "padding": "U+1F600"}));
    assert!(c.decode_field(&f, &[0, 0], At::new(0, "t")).is_err());
}

#[test]
fn text_that_is_not_text_stays_hex_and_comes_back() {
    let c = demo_codec();
    let a = field(json!({"type": "ascii", "size": 4}));
    assert_eq!(val(&a, &[b'A', 1, 2, 3]), json!({"hex": "41010203"}));
    assert_eq!(enc(&a, json!({"hex": "41010203"}), 4), [b'A', 1, 2, 3]);
    let u8f = field(json!({"type": "utf8", "size": 2}));
    assert_eq!(val(&u8f, &[0xFF, 0xFE]), json!({"hex": "fffe"}));
    let u16 = field(json!({"type": "utf16le", "size": 2}));
    assert_eq!(
        val(&u16, &[0x00, 0xD8]),
        json!({"hex": "00d8"}),
        "a lone surrogate"
    );
    assert_eq!(enc(&u16, json!({"hex": "00d8"}), 2), [0x00, 0xD8]);
    let mut b = [0u8; 4];
    assert!(
        c.encode_field(&a, &json!({"hex": "41"}), &mut b, 0)
            .is_err(),
        "wrong length"
    );
    assert!(c
        .encode_field(&a, &json!({"hex": "zz"}), &mut b, 0)
        .is_err());
}

#[test]
fn ascii_char_map_replaces_a_byte_both_ways() {
    let f = field(json!({"type": "ascii", "size": 3, "char_map": {"0xDF": "\u{b0}"}}));
    assert_eq!(val(&f, &[b'5', 0xDF, 0]), json!("5\u{b0}"));
    assert_eq!(enc(&f, json!("5\u{b0}"), 3), [b'5', 0xDF, 0]);
    // without the map the byte is not text
    let plain = field(json!({"type": "ascii", "size": 3}));
    assert_eq!(val(&plain, &[b'5', 0xDF, 0]), json!({"hex": "35df00"}));
    let c = demo_codec();
    let mut b = [0u8; 3];
    assert!(c.encode_field(&plain, &json!("\u{b0}"), &mut b, 0).is_err());
    let bad = field(json!({"type": "ascii", "size": 3, "char_map": {"0xDF": "ab"}}));
    assert!(matches!(
        c.decode_field(&bad, &[0, 0, 0], At::new(0, "t")),
        Err(Error::Spec(_))
    ));
}

#[test]
fn text_longer_than_the_field_is_refused_never_cut() {
    let c = demo_codec();
    let mut b = [0u8; 4];
    for (ty, text) in [("ascii", "ABCDE"), ("utf8", "ABCDE"), ("utf16le", "ABC")] {
        let f = field(json!({"type": ty, "size": 4}));
        let e = c
            .encode_field(&f, &json!(text), &mut b, 0)
            .unwrap_err()
            .to_string();
        assert!(e.contains("longer than the field"), "{ty}: {e}");
    }
    let f = field(json!({"type": "ascii", "size": 4}));
    assert!(c.encode_field(&f, &json!(5), &mut b, 0).is_err());
    let notext = field(json!({"type": "u8", "size": 4}));
    assert!(matches!(
        text_field_bytes(&notext, &json!("a"), 4),
        Err(Error::Spec(_))
    ));
}

#[test]
fn bitmaps_list_the_set_bits_in_either_order() {
    let f = field(json!({"type": "bitmap", "size": 3, "bit_order": "lsb0"}));
    assert_eq!(val(&f, &[0b0000_0101, 0, 0b1000_0000]), json!([0, 2, 23]));
    assert_eq!(enc(&f, json!([0, 2, 23]), 3), [0b0000_0101, 0, 0b1000_0000]);
    assert_eq!(val(&f, &[0, 0, 0]), json!([]));
    let m = field(json!({"type": "bitmap", "size": 2, "bit_order": "msb0"}));
    assert_eq!(val(&m, &[0b1000_0001, 0b0100_0000]), json!([0, 7, 9]));
    assert_eq!(enc(&m, json!([0, 7, 9]), 2), [0b1000_0001, 0b0100_0000]);
    let bad = field(json!({"type": "bitmap", "size": 1, "bit_order": "zigzag"}));
    assert!(demo_codec()
        .decode_field(&bad, &[0], At::new(0, "t"))
        .is_err());
    let c = demo_codec();
    let mut b = [0u8; 1];
    assert!(c
        .encode_field(&f, &json!([24]), &mut [0u8; 3], 0)
        .unwrap_err()
        .to_string()
        .contains("outside"));
    assert!(c.encode_field(&f, &json!("x"), &mut b, 0).is_err());
    assert!(c.encode_field(&f, &json!([-1]), &mut b, 0).is_err());
}

#[test]
fn bytes_are_hex() {
    let f = field(json!({"type": "bytes", "size": 3}));
    assert_eq!(val(&f, &[1, 2, 255]), json!("0102ff"));
    assert_eq!(enc(&f, json!("0102ff"), 3), [1, 2, 255]);
    let c = demo_codec();
    let mut b = [0u8; 3];
    assert!(c.encode_field(&f, &json!("01"), &mut b, 0).is_err());
    assert!(c.encode_field(&f, &json!(1), &mut b, 0).is_err());
}

#[test]
fn counted_values_become_arrays() {
    let f = field(json!({"type": "u8", "size": 3, "count": 3}));
    assert_eq!(val(&f, &[1, 2, 3]), json!([1, 2, 3]));
    assert_eq!(enc(&f, json!([1, 2, 3]), 3), [1, 2, 3]);
    let s = field(json!({"type": "ascii", "size": 4, "count": 2}));
    assert_eq!(val(&s, b"A\0BC"), json!(["A", "BC"]));
    let c = demo_codec();
    let mut b = [0u8; 3];
    assert!(c.encode_field(&f, &json!([1, 2]), &mut b, 0).is_err());
    // a raw element makes the whole field raw
    let bcd = field(json!({"type": "bcd_be", "size": 2, "count": 2}));
    assert_eq!(
        c.decode_field(&bcd, &[0x12, 0xFF], At::new(0, "t"))
            .unwrap(),
        FieldValue::Raw("12ff".into())
    );
}

#[test]
fn a_short_record_is_a_parse_error_with_offset_and_region() {
    let f = field(json!({"type": "u16be", "size": 2, "offset": 3}));
    let e = demo_codec()
        .decode_field(&f, &[0, 0, 0, 0], At::new(100, "r.x"))
        .unwrap_err();
    let loc = e.location().unwrap();
    assert_eq!((loc.offset, loc.region.as_str()), (103, "r.x"));
    let s = demo_codec()
        .decode_record("demo.header", &[0; 3], At::new(7, "r"), &mut Map::new())
        .unwrap_err();
    assert_eq!(s.location().unwrap().offset, 7);
    assert!(s.to_string().contains("8 needed"));
    assert!(matches!(
        demo_codec().decode_record("nope", &[0; 3], At::new(0, "r"), &mut Map::new()),
        Err(Error::Spec(_))
    ));
}

#[test]
fn the_demo_header_decodes_and_encodes_by_doc_key() {
    let c = demo_codec();
    let img = crate::testkit::demo_image();
    let mut m = Map::new();
    let raw = c
        .decode_record("demo.header", &img, At::new(0, "demo_image.header"), &mut m)
        .unwrap();
    assert!(raw.is_empty());
    let v = Value::Object(m);
    assert_eq!(
        v,
        json!({"magic": "DEMO", "version": 1, "model": "D1", "flags": {"a": true, "level": 2}, "count": 2})
    );
    let mut buf = vec![0u8; 8];
    c.encode_record("demo.header", &v, &mut buf, 0, EncodeOptions::STRICT)
        .unwrap();
    // the unknown low nibble of byte 6 is not decoded: the residual brings it back
    assert_eq!(
        c.residual_hex("demo.header", &img[..8]).unwrap().as_deref(),
        Some("0000000000000500")
    );
    c.apply_residual("demo.header", &mut buf, Some("0000000000000500"))
        .unwrap();
    assert_eq!(buf, &img[..8]);
}

#[test]
fn missing_keys_are_errors_or_keep_the_buffer() {
    let c = demo_codec();
    let doc = json!({"magic": "DEMO"});
    let mut buf = vec![0xAAu8; 8];
    let e = c
        .encode_record("demo.header", &doc, &mut buf, 0, EncodeOptions::STRICT)
        .unwrap_err()
        .to_string();
    assert!(e.contains("the document has no key"), "{e}");
    c.encode_record("demo.header", &doc, &mut buf, 0, EncodeOptions::KEEP)
        .unwrap();
    assert_eq!(&buf[..4], b"DEMO");
    assert_eq!(buf[4], 0xAA, "kept");
    assert!(c
        .encode_record("nope", &doc, &mut buf, 0, EncodeOptions::KEEP)
        .is_err());
}

#[test]
fn counted_sub_records_are_arrays_of_objects() {
    let c = demo_codec();
    let img = crate::testkit::demo_image();
    let mut m = Map::new();
    c.decode_record("demo.settings", &img[8..28], At::new(8, "s"), &mut m)
        .unwrap();
    assert_eq!(m["limits"], json!([{"a": 1, "b": 2}, {"a": 3, "b": 4}]));
    assert_eq!(m["title"], "AB\u{b0}CD");
    assert_eq!(m["bank"], json!([0, 2]));
    assert_eq!(m["pin"], 1234);
    let doc = Value::Object(m);
    let mut buf = vec![0u8; 20];
    c.encode_record("demo.settings", &doc, &mut buf, 0, EncodeOptions::STRICT)
        .unwrap();
    assert_eq!(buf, &img[8..28]);
    let mut bad = doc.clone();
    bad["limits"] = json!([{"a": 1, "b": 2}]);
    assert!(c
        .encode_record("demo.settings", &bad, &mut buf, 0, EncodeOptions::STRICT)
        .is_err());
    let mut none = doc.clone();
    none.as_object_mut().unwrap().remove("limits");
    assert!(c
        .encode_record("demo.settings", &none, &mut buf, 0, EncodeOptions::STRICT)
        .is_err());
    c.encode_record("demo.settings", &none, &mut buf, 0, EncodeOptions::KEEP)
        .unwrap();
}

#[test]
fn a_union_decodes_the_record_its_tag_selects() {
    let c = demo_codec();
    let img = crate::testkit::demo_image();
    let mut m = Map::new();
    c.decode_record("demo.slot", &img[60..68], At::new(60, "s"), &mut m)
        .unwrap();
    assert_eq!(
        Value::Object(m.clone()),
        json!({"used": true, "kind": 1, "body": {"len": 3, "text": "hey"}})
    );
    // the other case
    let mut num = img[60..68].to_vec();
    num[1] = 2;
    num[2..8].copy_from_slice(&[0, 0, 1, 0, 0xAB, 0xCD]);
    let mut m2 = Map::new();
    c.decode_record("demo.slot", &num, At::new(0, "s"), &mut m2)
        .unwrap();
    // the bytes after the 4-byte record are kept in unknown_hex
    assert_eq!(
        m2["body"],
        json!({"value": 256, "unknown_hex": "00000000abcd"})
    );
}

#[test]
fn union_round_trips_for_each_case_and_for_an_unknown_tag() {
    let c = demo_codec();
    let img = crate::testkit::demo_image();
    let mut cases: Vec<Vec<u8>> = vec![img[60..68].to_vec()];
    let mut n = img[60..68].to_vec();
    n[1] = 2;
    n[2..8].copy_from_slice(&[0, 0, 1, 0, 0xAB, 0xCD]);
    cases.push(n);
    let mut u = img[60..68].to_vec();
    u[1] = 77;
    u[2..8].copy_from_slice(&[1, 2, 3, 4, 5, 6]);
    cases.push(u);
    for bytes in cases {
        let mut m = Map::new();
        c.decode_record("demo.slot", &bytes, At::new(0, "s"), &mut m)
            .unwrap();
        let doc = Value::Object(m);
        let mut buf = vec![0u8; 8];
        c.encode_record("demo.slot", &doc, &mut buf, 0, EncodeOptions::STRICT)
            .unwrap();
        let res = c.residual_hex("demo.slot", &bytes).unwrap();
        c.apply_residual("demo.slot", &mut buf, res.as_deref())
            .unwrap();
        assert_eq!(buf, bytes, "{doc}");
    }
    let mut m = Map::new();
    let mut u = img[60..68].to_vec();
    u[1] = 77;
    c.decode_record("demo.slot", &u, At::new(0, "s"), &mut m)
        .unwrap();
    assert!(
        m["body"]["unknown_hex"].is_string(),
        "an unknown tag keeps all bytes"
    );
    let mut buf = vec![0u8; 8];
    buf[1] = 77;
    let bad = json!({"used": true, "kind": 77, "body": {}});
    assert!(c
        .encode_record("demo.slot", &bad, &mut buf, 0, EncodeOptions::STRICT)
        .is_err());
}

#[test]
fn a_registered_field_type_round_trips_and_an_unknown_one_is_an_error() {
    let f = field(json!({"type": "demo_tone"}));
    assert_eq!(val(&f, &[7]), json!("T07"));
    assert_eq!(enc(&f, json!("T07"), 1), [7]);
    let c = demo_codec();
    let e = c.decode_field(&f, &[200], At::new(5, "r")).unwrap_err();
    assert_eq!(e.location().unwrap().offset, 5);
    assert!(e.to_string().contains("tone code out of range"));
    let mut b = [0u8];
    assert!(c
        .encode_field(&f, &json!("X1"), &mut b, 0)
        .unwrap_err()
        .to_string()
        .contains("not a tone code"));
    let none = Codec::new(demo_spec(), FieldTypes::NONE);
    let e = none.decode_field(&f, &[7], At::new(0, "r")).unwrap_err();
    assert!(matches!(e, Error::Spec(_)), "{e}");
    assert!(matches!(
        none.encode_field(&f, &json!("T07"), &mut b, 0),
        Err(Error::Spec(_))
    ));
    // counted elements of a registered type
    let counted = field(json!({"type": "demo_tone", "size": 2, "count": 2}));
    assert_eq!(val(&counted, &[1, 2]), json!(["T01", "T02"]));
    assert_eq!(enc(&counted, json!(["T01", "T02"]), 2), [1, 2]);
}

#[test]
fn field_types_are_validated() {
    use crate::testkit::DemoTone;
    struct Shadow(&'static str);
    impl crate::field_type::FieldType for Shadow {
        fn name(&self) -> &'static str {
            self.0
        }
        fn decode(&self, _: &Field, _: &[u8]) -> Result<Value> {
            Ok(Value::Null)
        }
        fn encode(&self, _: &Field, _: &Value, _: &mut [u8]) -> Result<()> {
            Ok(())
        }
    }
    let (a, b, c, d) = (
        Shadow("u8"),
        Shadow("Upper"),
        Shadow("ok_type"),
        Shadow("ok_type"),
    );
    let la: [&dyn crate::field_type::FieldType; 1] = [&a];
    let lb: [&dyn crate::field_type::FieldType; 1] = [&b];
    let lcd: [&dyn crate::field_type::FieldType; 2] = [&c, &d];
    assert!(
        FieldTypes::new(&la).validate().is_err(),
        "shadows a built-in"
    );
    assert!(FieldTypes::new(&lb).validate().is_err(), "not well formed");
    assert!(FieldTypes::new(&lcd).validate().is_err(), "twice");
    let list: [&dyn crate::field_type::FieldType; 2] = [&c, &DemoTone];
    let ok = FieldTypes::new(&list);
    ok.validate().unwrap();
    assert!(ok.knows("u16le") && ok.knows("demo_tone") && !ok.knows("nope"));
    assert_eq!(ok.names().collect::<Vec<_>>(), ["ok_type", "demo_tone"]);
    assert_eq!(format!("{ok:?}"), "[\"ok_type\", \"demo_tone\"]");
    assert!(ok.get("nope").is_none());
}

#[test]
fn a_record_with_a_run_time_size_decodes_only_the_fields_that_fit() {
    let c = demo_codec();
    let img = crate::testkit::demo_image_v2();
    // the v2 channel record is 20 bytes; a pack that finds 17 bytes decodes name, frequency ... and the squelch
    let rec = &img[28..48];
    let mut full = Map::new();
    let d = c
        .decode_record_sized("demo.channel_v2", rec, 20, At::new(28, "r"), &mut full)
        .unwrap();
    assert!(d.skipped.is_empty());
    assert_eq!(full["squelch"], 5);
    assert_eq!(full["tone_code"], "T07");
    let mut short = Map::new();
    let d = c
        .decode_record_sized("demo.channel_v2", rec, 17, At::new(28, "r"), &mut short)
        .unwrap();
    assert_eq!(
        d.skipped,
        ["demo.channel_v2.tone_code", "demo.channel_v2.pad"]
    );
    assert_eq!(short["squelch"], 5);
    assert!(short.get("tone_code").is_none());
    let mut tiny = Map::new();
    let d = c
        .decode_record_sized("demo.channel_v2", rec, 8, At::new(28, "r"), &mut tiny)
        .unwrap();
    assert_eq!(tiny.keys().collect::<Vec<_>>(), ["name"]);
    assert_eq!(d.skipped.len(), 10);
    // the buffer must hold the size
    assert!(c
        .decode_record_sized(
            "demo.channel_v2",
            &rec[..10],
            17,
            At::new(0, "r"),
            &mut Map::new()
        )
        .is_err());
    assert!(c
        .decode_record_sized("nope", rec, 4, At::new(0, "r"), &mut Map::new())
        .is_err());
    // a larger run-time size: the extra bytes are all residual
    assert_eq!(
        c.residual_mask_sized("demo.channel", 18).unwrap()[14..],
        [0xF8, 0, 0xFF, 0xFF]
    );
    assert_eq!(c.residual_mask_sized("demo.channel", 15).unwrap().len(), 15);
    assert!(c.residual_mask_sized("nope", 1).is_err());
}

#[test]
fn encoding_a_record_with_a_run_time_size_writes_only_the_fields_that_fit() {
    let c = demo_codec();
    let img = crate::testkit::demo_image_v2();
    let mut m = Map::new();
    c.decode_record("demo.channel_v2", &img[28..48], At::new(0, "r"), &mut m)
        .unwrap();
    let doc = Value::Object(m);
    let mut buf = vec![0xEEu8; 20];
    c.encode_record_sized(
        "demo.channel_v2",
        &doc,
        &mut buf,
        0,
        17,
        EncodeOptions::STRICT,
    )
    .unwrap();
    assert_eq!(buf[16], 5, "the squelch fits");
    assert_eq!(
        buf[17], 0xEE,
        "the tone code lies beyond the size and is untouched"
    );
    assert!(c
        .encode_record_sized("nope", &doc, &mut buf, 0, 17, EncodeOptions::STRICT)
        .is_err());
}

#[test]
fn parts_of_one_string_are_joined_and_split_again() {
    let c = demo_codec();
    let a = field(
        json!({"key": "t.a", "type": "u8", "doc_key": "version", "doc_part": 0, "doc_join": "."}),
    );
    let b = field(
        json!({"key": "t.b", "type": "u8", "offset": 1, "doc_key": "version", "doc_part": 1, "doc_join": "."}),
    );
    let d = field(
        json!({"key": "t.d", "type": "u8", "offset": 2, "doc_key": "version", "doc_part": 2, "doc_join": "."}),
    );
    let mut out = Map::new();
    c.decode_fields(&[&a, &b, &d], &[6, 1, 70], At::new(0, "t"), &mut out)
        .unwrap();
    assert_eq!(out["version"], "6.1.70");
    let mut buf = [0u8; 3];
    c.encode_fields(
        &[&a, &b, &d],
        &Value::Object(out),
        &mut buf,
        0,
        EncodeOptions::STRICT,
    )
    .unwrap();
    assert_eq!(buf, [6, 1, 70]);
    assert!(c
        .encode_fields(
            &[&a, &b, &d],
            &json!({"version": "6.1"}),
            &mut buf,
            0,
            EncodeOptions::STRICT
        )
        .is_err());
    assert!(c
        .encode_fields(
            &[&a, &b, &d],
            &json!({"version": "6.x.1"}),
            &mut buf,
            0,
            EncodeOptions::STRICT
        )
        .is_err());
    assert!(c
        .encode_fields(
            &[&a, &b, &d],
            &json!({}),
            &mut buf,
            0,
            EncodeOptions::STRICT
        )
        .is_err());
    c.encode_fields(&[&a, &b, &d], &json!({}), &mut buf, 0, EncodeOptions::KEEP)
        .unwrap();
    // raw parts join as hex
    let r1 = field(json!({"key": "t.r", "type": "bcd_le", "doc_key": "x", "doc_part": 0}));
    let mut o2 = Map::new();
    c.decode_fields(&[&r1], &[0xFF], At::new(0, "t"), &mut o2)
        .unwrap();
    assert_eq!(o2["x"], "ff");
}

#[test]
fn a_secret_never_shows_in_an_error() {
    let c = demo_codec();
    let f = field(json!({"type": "bcd_be", "size": 2, "secret": true}));
    let mut b = [0u8; 2];
    let e = c
        .encode_field(&f, &json!(98765), &mut b, 0)
        .unwrap_err()
        .to_string();
    assert!(e.contains("value not shown") && !e.contains("98765"), "{e}");
    let e = c
        .encode_field(&f, &json!("1234567890"), &mut b, 0)
        .unwrap_err()
        .to_string();
    assert!(!e.contains("1234567890"), "{e}");
    let raw = c.decode_field(&f, &[0xAB, 0xCD], At::new(0, "t")).unwrap();
    assert_eq!(
        raw,
        FieldValue::Raw(String::new()),
        "no raw bytes of a secret"
    );
    let t = field(json!({"type": "utf16le", "size": 3, "secret": true}));
    let e = c.decode_field(&t, &[1, 2, 3], At::new(9, "r")).unwrap_err();
    assert!(
        !e.to_string().contains("odd byte") && e.location().unwrap().offset == 9,
        "{e}"
    );
}

#[test]
fn small_helpers() {
    assert_eq!(hex(&[0, 255, 16]), "00ff10");
    assert_eq!(from_hex("00ff10").unwrap(), [0, 255, 16]);
    assert!(from_hex("0").is_none() && from_hex("zz").is_none() && from_hex("é").is_none());
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    let mut m = Map::new();
    set_path(&mut m, "a.b.c", json!(1));
    set_path(&mut m, "a.d", json!(2));
    set_path(&mut m, "a.b.c.x", json!(3));
    let v = Value::Object(m);
    assert_eq!(get_path(&v, "a.d"), Some(&json!(2)));
    assert_eq!(
        get_path(&v, "a.b.c.x"),
        Some(&json!(3)),
        "a non-object on the way is replaced"
    );
    assert!(get_path(&v, "a.z").is_none());
    let mut v2 = v.clone();
    *get_path_mut(&mut v2, "a.d").unwrap() = json!(9);
    assert_eq!(v2["a"]["d"], 9);
    assert!(get_path_mut(&mut v2, "q").is_none());
    assert!(lookup(&v, "a.d").is_ok());
    assert!(lookup(&v, "a.q")
        .unwrap_err()
        .to_string()
        .contains("no key a.q"));
}

#[test]
fn regions_and_unknown_ranges() {
    let s = demo_spec();
    let top: Vec<&str> = top_regions(s, "demo_image", "image")
        .iter()
        .map(|r| r.key.as_str())
        .collect();
    assert_eq!(
        top,
        [
            "demo_image.header",
            "demo_image.settings",
            "demo_image.channels",
            "demo_image.slot",
            "demo_image.vault",
            "demo_image.header_copy"
        ]
    );
    assert!(child_regions(s, "demo_image.header", "image").is_empty());
    let un: Vec<&str> = undecoded_regions(s, "demo_image", "image", "x")
        .iter()
        .map(|r| r.key.as_str())
        .collect();
    assert_eq!(un, ["demo_image.vault"]);
    let r = s.region("demo_image.channels_v2").unwrap();
    assert_eq!(doc_name(r, "v2"), "channels");
    assert_eq!(
        doc_name(s.region("demo_image.header_copy").unwrap(), "image"),
        "header-copy"
    );
    let mut named = r.clone();
    named.doc_name = Some("chan".into());
    assert_eq!(doc_name(&named, "v2"), "chan");
    let mut nokey = r.clone();
    nokey.key = "plain".into();
    assert_eq!(doc_name(&nokey, "x"), "plain");
}

#[test]
fn segments_split_zero_runs() {
    let b = [1, 0, 0, 0, 0, 2, 3, 0, 0];
    assert_eq!(
        segment(&b, 0, 9, 4),
        [(0, 1, false), (1, 4, true), (5, 4, false)]
    );
    assert_eq!(
        segment(&b, 0, 9, 2),
        [(0, 1, false), (1, 4, true), (5, 2, false), (7, 2, true)]
    );
    assert_eq!(segment(&[0; 5], 0, 5, 9), [(0, 5, true)]);
    assert!(segment(&b, 5, 5, 1).is_empty());
    assert_eq!(segment(&[1, 2, 3], 0, 3, 2), [(0, 3, false)]);
    let z = unknown_entry("n", 4, &[0; 3], true);
    assert_eq!(z["zero"], true);
    assert_eq!(z["sha256"].as_str().unwrap().len(), 64);
    let h = unknown_entry("n", 4, &[1, 2], false);
    assert_eq!(
        h,
        json!({"name": "n", "offset": 4, "length": 2, "unknown_hex": "0102"})
    );
    assert_eq!(
        runs([(0, 'a'), (1, 'a'), (2, 'b'), (4, 'b'), (5, 'a')]),
        [(0, 2, 'a'), (2, 1, 'b'), (4, 1, 'b'), (5, 1, 'a')]
    );
}

#[test]
fn unknown_hex_entries_are_written_back() {
    let mut buf = vec![0xFFu8; 12];
    let list = json!([
        {"name": "a", "offset": 2, "length": 3, "zero": true, "sha256": "x"},
        {"name": "b", "offset": 6, "length": 2, "unknown_hex": "abcd"}
    ]);
    apply_unknown_hex(&mut buf, Some(&list), 0).unwrap();
    assert_eq!(
        buf,
        [255, 255, 0, 0, 0, 255, 0xAB, 0xCD, 255, 255, 255, 255]
    );
    apply_unknown_hex(&mut buf, None, 0).unwrap();
    let shifted = json!([{"name": "b", "offset": 10, "length": 1, "unknown_hex": "01"}]);
    apply_unknown_hex(&mut buf, Some(&shifted), 8).unwrap();
    assert_eq!(buf[2], 1);
    for bad in [
        json!({"x": 1}),
        json!([{"length": 1}]),
        json!([{"offset": 0}]),
        json!([{"offset": 1, "length": 2, "unknown_hex": "00"}]),
        json!([{"offset": 99, "length": 1, "zero": true}]),
    ] {
        assert!(apply_unknown_hex(&mut buf, Some(&bad), 0).is_err(), "{bad}");
    }
    assert!(apply_unknown_hex(
        &mut buf,
        Some(&json!([{"offset": 1, "length": 1, "zero": true}])),
        5
    )
    .is_err());
}

#[test]
fn encode_doc_is_strict_over_decoded_fields_and_ors_the_residual() {
    let c = demo_codec();
    let img = crate::testkit::demo_image();
    let mut m = Map::new();
    c.decode_record("demo.header", &img, At::new(0, "h"), &mut m)
        .unwrap();
    let doc = Value::Object(m);
    let res = c.residual("demo.header", &img[..8]).unwrap();
    let out = c.encode_doc("demo.header", &doc, Some(&res)).unwrap();
    assert_eq!(out, &img[..8]);
    assert!(c.encode_doc("demo.header", &json!({}), None).is_err());
    assert!(c.encode_doc("nope", &doc, None).is_err());
    assert!(c.residual("nope", &[]).is_err());
    assert!(c.apply_residual("nope", &mut [], None).is_err());
    let mut buf = [0u8; 8];
    assert!(
        c.apply_residual("demo.header", &mut buf, Some("00"))
            .is_err(),
        "wrong length"
    );
    assert!(
        c.apply_residual("demo.header", &mut buf, Some("ff00000000000000"))
            .is_err(),
        "bits a field owns"
    );
    assert_eq!(
        c.field_doc(c.spec.field("demo.header.version").unwrap(), &img, 0)
            .unwrap(),
        json!(1)
    );
    let mut o = Map::new();
    c.decode_doc("demo.header", &img, 0, &mut o).unwrap();
    assert_eq!(o["count"], 2);
}

/// Property test (SPEC R4): `encode(decode(x)) == x` for every field type, on pseudo-random bytes.
#[test]
fn encode_after_decode_gives_the_bytes_back_for_every_type() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut specs: Vec<(Value, bool)> = Vec::new();
    for ty in ["u8", "s8"] {
        specs.push((json!({"type": ty, "size": 1}), false));
    }
    for bits in [16, 24, 32, 40, 48, 56, 64] {
        for s in ["u", "s"] {
            for e in ["le", "be"] {
                specs.push((
                    json!({"type": format!("{s}{bits}{e}"), "size": bits / 8}),
                    false,
                ));
            }
        }
    }
    specs.extend([
        (
            json!({"type": "u16be", "size": 2, "scale": 3, "bias": 7}),
            false,
        ),
        (json!({"type": "u16le", "size": 2, "mask": "0x0FF0"}), false),
        (
            json!({"type": "u32be", "size": 4, "enum": "demo.mode"}),
            false,
        ),
        (json!({"type": "flag", "mask": "0x20"}), false),
        (json!({"type": "bits", "mask": "0x7C"}), false),
        (json!({"type": "bytes", "size": 5}), false),
        (json!({"type": "bitmap", "size": 3}), false),
        (
            json!({"type": "bitmap", "size": 3, "bit_order": "msb0"}),
            false,
        ),
        (json!({"type": "bcd_le", "size": 4, "scale": 10}), true),
        (json!({"type": "bcd_be", "size": 4, "bias": -1}), true),
        (json!({"type": "ascii", "size": 6}), false),
        (
            json!({"type": "ascii", "size": 6, "padding": "0x20", "char_map": {"0xDF": "\u{b0}"}}),
            false,
        ),
        (json!({"type": "utf8", "size": 6}), false),
        (
            json!({"type": "utf8", "size": 6, "padding": "U+0020"}),
            false,
        ),
        (json!({"type": "utf16le", "size": 6}), false),
        (
            json!({"type": "utf16be", "size": 6, "padding": "U+0020"}),
            false,
        ),
        (json!({"type": "u8", "size": 4, "count": 4}), false),
        (json!({"type": "ascii", "size": 6, "count": 2}), false),
        (json!({"type": "demo_tone", "size": 2, "count": 2}), false),
    ]);
    let c = demo_codec();
    for (spec, bcd_digits) in specs {
        let f = field(spec.clone());
        for round in 0..200 {
            let mut bytes: Vec<u8> = (0..f.size).map(|_| next() as u8).collect();
            // make some of the text inputs real text, and keep the BCD nibbles and tone codes valid
            match (f.ty.as_str(), round % 3) {
                ("ascii", 0) => bytes.iter_mut().for_each(|b| *b = 0x20 + (*b % 90)),
                ("utf8", 0) => bytes.iter_mut().for_each(|b| *b = 0x20 + (*b % 90)),
                ("utf16le" | "utf16be", 0) => bytes.iter_mut().enumerate().for_each(|(i, b)| {
                    *b = if (i % 2 == 0) == (f.ty == "utf16le") {
                        0x20 + (*b % 90)
                    } else {
                        0
                    }
                }),
                ("demo_tone", _) => bytes.iter_mut().for_each(|b| *b %= 100),
                _ => {}
            }
            if bcd_digits {
                bytes
                    .iter_mut()
                    .for_each(|b| *b = (((*b >> 4) % 10) << 4) | ((*b & 0xF) % 10));
            }
            let ctxt = format!("{spec} {bytes:02x?}");
            let v = match c.decode_field(&f, &bytes, At::new(0, "t")).unwrap() {
                FieldValue::Value(v) => v,
                FieldValue::Raw(_) => panic!("raw: {ctxt}"),
            };
            let mut back = vec![0u8; f.size];
            c.encode_field(&f, &v, &mut back, 0)
                .unwrap_or_else(|e| panic!("{ctxt}: {e}"));
            if f.ty == "flag" || f.ty == "bits" || f.mask.is_some() {
                // only the masked bits are decoded: the others stay as they were
                let m = mask_of(&f).unwrap().unwrap();
                let mut want = vec![0u8; f.size];
                want.copy_from_slice(&bytes);
                let mut r = bytes.clone();
                let _ = &mut r;
                let w: u64 = want.iter().fold(0, |a, b| (a << 8) | u64::from(*b));
                let g: u64 = back.iter().fold(0, |a, b| (a << 8) | u64::from(*b));
                let (w, g) = if f.ty == "u16le" {
                    (
                        u64::from(u16::from_le_bytes([bytes[0], bytes[1]])),
                        u64::from(u16::from_le_bytes([back[0], back[1]])),
                    )
                } else {
                    (w, g)
                };
                assert_eq!(w & m, g & m, "{ctxt}");
            } else {
                assert_eq!(back, bytes, "{ctxt}");
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------- record order (F29)

fn ordered(count: usize, reverse_first: Option<usize>) -> rigpack_spec::Region {
    rigpack_spec::Region {
        key: "demo_image.items".into(),
        format: "demo_image".into(),
        layouts: vec!["image".into()],
        offset: 0,
        size: count * 2,
        kind: "decoded".into(),
        name: "Items".into(),
        record: Some("demo.item".into()),
        count: Some(count),
        parent: None,
        raw_in: vec![],
        size_rule: None,
        doc_name: None,
        vendor_name: None,
        copy_of: None,
        secret: false,
        doc_form: None,
        volatile: None,
        record_order: reverse_first.map(|n| rigpack_spec::RecordOrder { reverse_first: n }),
        authority: None,
        copy_transform: None,
        links: None,
        in_use: None,
    }
}

/// The logical entries of `stored` (two-byte records) by the helper.
fn logical_entries(r: &rigpack_spec::Region, stored: &[u8]) -> Vec<[u8; 2]> {
    (0..stored.len() / 2)
        .map(|i| {
            let at = record_offset(r, i, 2);
            [stored[at], stored[at + 1]]
        })
        .collect()
}

#[test]
fn logical_entry_i_is_the_stored_record_n_minus_1_minus_i_and_later_entries_stay() {
    let r = ordered(6, Some(4));
    let stored: Vec<u8> = (0..12).collect();
    let logical = logical_entries(&r, &stored);
    assert_eq!(logical[0], [6, 7], "entry 0 is stored record 3");
    assert_eq!(logical[3], [0, 1], "entry 3 is stored record 0");
    assert_eq!(logical[4], [8, 9], "entry 4 stays");
    assert_eq!(logical[5], [10, 11]);
    for i in 0..6 {
        assert_eq!(stored_index(&r, i), if i < 4 { 3 - i } else { i });
        assert_eq!(logical_index(&r, stored_index(&r, i)), i);
    }
}

#[test]
fn building_the_logical_entries_restores_the_stored_bytes_also_when_n_is_the_count() {
    for n in [2, 3, 6] {
        let r = ordered(6, Some(n));
        let stored: Vec<u8> = (0..12).map(|b| b * 3 + 1).collect();
        let logical = logical_entries(&r, &stored);
        let mut rebuilt = vec![0u8; 12];
        for (i, e) in logical.iter().enumerate() {
            let at = record_offset(&r, i, 2);
            rebuilt[at..at + 2].copy_from_slice(e);
        }
        assert_eq!(rebuilt, stored, "reverse_first {n}");
    }
}

#[test]
fn a_region_without_a_record_order_maps_every_position_to_itself() {
    let r = ordered(6, None);
    assert!((0..6).all(|i| stored_index(&r, i) == i && logical_index(&r, i) == i));
    assert_eq!(record_offset(&r, 5, 2), 10);
}

#[test]
fn an_opaque_record_field_is_skipped_and_its_bytes_are_undecoded() {
    let spec = crate::testkit::opaque_spec(true);
    let c = Codec::new(spec, FieldTypes::NONE);
    let image = hx("0001deadbeef0042");
    // the decoder gives no value for the opaque field
    let mut out = Map::new();
    c.decode_record("toy.head", &image, At::new(0, "r"), &mut out)
        .unwrap();
    assert_eq!(Value::Object(out), json!({"magic": 1}));
    // its bytes are the residual: the lossless document keeps them as unknown_hex
    let mask = c.residual_mask_sized("toy.head", 8).unwrap();
    assert_eq!(mask, [0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]);
    let entry = unknown_entry("blob", 2, &image[2..], false);
    assert_eq!(entry["unknown_hex"], "deadbeef0042");
    // build from the document and the entry is byte-identical, also after a byte of the range changed
    for img in [image.clone(), hx("0001deadbeef0043")] {
        let mut doc = Map::new();
        c.decode_record("toy.head", &img, At::new(0, "r"), &mut doc)
            .unwrap();
        let entry = unknown_entry("blob", 2, &img[2..], false);
        let mut buf = vec![0u8; 8];
        c.encode_record(
            "toy.head",
            &Value::Object(doc),
            &mut buf,
            0,
            EncodeOptions::STRICT,
        )
        .unwrap();
        apply_unknown_hex(&mut buf, Some(&json!([entry])), 0).unwrap();
        assert_eq!(buf, img);
    }
}
