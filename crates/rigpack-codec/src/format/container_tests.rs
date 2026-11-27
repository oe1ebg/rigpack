//! Unit tests of the container module, against a small made-up format with two layouts.

use std::sync::OnceLock;

use serde_json::{json, Value};

use rigpack_spec::Spec;

use super::*;
use crate::field_type::FieldTypes;
use crate::format::walker::Codec;
use crate::testkit::demo_codec;

fn marks(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

fn field(key: &str, offset: usize, size: usize, ty: &str, extra: Value) -> Value {
    let mut f = marks(
        json!({"key": key, "record": "cf.head", "offset": offset, "size": size,
        "type": ty, "kind": "decoded", "doc_key": key.rsplit('.').next().unwrap()}),
    );
    for (k, v) in extra.as_object().unwrap() {
        f[k] = v.clone();
    }
    f
}

fn spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let fields = json!({
            "schema_version": "0.1.6", "spec_version": "1.0.0",
            "formats": [marks(json!({"key": "cf", "name": "CF", "radio": "Demo",
                "layouts": [{"name": "a", "size": 20}, {"name": "b", "size": 28}],
                "checksums": [
                    marks(json!({"key": "s1", "kind": "sum16", "field": "cf.head.sum", "start": 8, "suffix_hex": "a55a0f"})),
                    marks(json!({"key": "s2", "kind": "sum16", "field": "cf.head.sum2", "start": 8, "end": -4})),
                ]}))],
            "regions": [
                marks(json!({"key": "cf.head", "format": "cf", "layouts": ["a", "b"], "offset": 0, "size": 8,
                    "kind": "structure", "name": "Head", "record": "cf.head"})),
                marks(json!({"key": "cf.body_a", "format": "cf", "layouts": ["a"], "offset": 8, "size": 12,
                    "kind": "unknown", "name": "Body"})),
                marks(json!({"key": "cf.body_b", "format": "cf", "layouts": ["b"], "offset": 8, "size": 20,
                    "kind": "unknown", "name": "Body"})),
            ],
            "records": [marks(json!({"key": "cf.head", "name": "Head", "size": 8}))],
            "fields": [
                field("cf.head.sum", 0, 2, "u16le", json!({})),
                field("cf.head.sum2", 2, 2, "u16be", json!({})),
                field("cf.head.len", 4, 2, "u16le", json!({"length_of": ["cf.body_a", "cf.body_b"]})),
                field("cf.head.counter", 6, 1, "u8", json!({"default": 9, "value_policy": "regenerate"})),
                field("cf.head.keep", 7, 1, "u8", json!({"default": 9, "value_policy": "accept"})),
            ],
        });
        let version = json!({"schema_version": "0.1.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Demo"]});
        let files: Vec<(&'static str, &'static str)> = vec![
            ("fields.json", Box::leak(fields.to_string().into_boxed_str())),
            ("version.json", Box::leak(version.to_string().into_boxed_str())),
        ];
        Spec::new(Box::leak(files.into_boxed_slice())).expect("the container spec loads")
    })
}

fn codec() -> Codec<'static> {
    Codec::new(spec(), FieldTypes::new(&[]))
}

fn sum(bytes: &[u8]) -> u16 {
    bytes
        .iter()
        .fold(0u16, |a, &b| a.wrapping_add(u16::from(b)))
}

fn buf(layout: &str) -> Vec<u8> {
    let n = if layout == "a" { 20 } else { 28 };
    (0..n).map(|i| i as u8).collect()
}

#[test]
fn a_suffix_adds_exactly_the_sum_of_its_bytes() {
    let s = spec();
    let b = buf("a");
    let r = s.region("cf.head").unwrap();
    let with = &s.format("cf").unwrap().checksums[0];
    let mut without = with.clone();
    without.suffix_hex = None;
    let plain = checksum_value(&without, &b, r).unwrap();
    assert_eq!(plain, sum(&b[8..]));
    let suffixed = checksum_value(with, &b, r).unwrap();
    assert_eq!(suffixed, plain.wrapping_add(0xa5 + 0x5a + 0x0f));
    // wrapping: a range that sums above 65535
    let big = vec![0xFFu8; 300];
    let mut c = without.clone();
    c.start = 0;
    assert_eq!(
        checksum_value(&c, &big, r).unwrap(),
        (300u32 * 255 % 65536) as u16
    );
}

#[test]
fn a_negative_end_leaves_out_the_trailing_bytes() {
    let s = spec();
    let b = buf("a");
    let c = &s.format("cf").unwrap().checksums[1];
    let r = s.region("cf.head").unwrap();
    assert_eq!(checksum_value(c, &b, r).unwrap(), sum(&b[8..16]));
}

#[test]
fn apply_then_verify_and_a_changed_byte_is_found_at_the_field() {
    let s = spec();
    let mut b = buf("a");
    apply_checksums(s, "cf", "a", &mut b).unwrap();
    assert_eq!(
        u16::from_le_bytes([b[0], b[1]]),
        sum(&b[8..]).wrapping_add(0xa5 + 0x5a + 0x0f)
    );
    assert_eq!(u16::from_be_bytes([b[2], b[3]]), sum(&b[8..16]));
    assert_eq!(verify_checksums(s, "cf", "a", &b).unwrap(), None);
    // a byte inside the first range, but outside the second (a trailing byte)
    let mut c = b.clone();
    c[18] ^= 1;
    let m = verify_checksums(s, "cf", "a", &c).unwrap().unwrap();
    assert_eq!(
        (m.key.as_str(), m.offset, m.region.as_str()),
        ("s1", 0, "cf.head")
    );
    // a byte inside both ranges: the first mismatch is reported
    let mut c = b.clone();
    c[9] ^= 1;
    assert_eq!(
        verify_checksums(s, "cf", "a", &c).unwrap().unwrap().offset,
        0
    );
    // a byte outside both ranges (inside the header, not a checksum field)
    let mut c = b.clone();
    c[5] ^= 1;
    assert_eq!(verify_checksums(s, "cf", "a", &c).unwrap(), None);
    // only the second sum is wrong
    let mut c = b.clone();
    c[3] ^= 1;
    let m = verify_checksums(s, "cf", "a", &c).unwrap().unwrap();
    assert_eq!((m.key.as_str(), m.offset), ("s2", 2));
}

#[test]
fn length_of_writes_the_placed_region_size_whatever_the_buffer_held() {
    for (layout, size) in [("a", 12u16), ("b", 20)] {
        let mut b = buf(layout);
        b[4] = 0xEE;
        b[5] = 0xEE;
        apply_container_fields(&codec(), "cf", layout, &mut b).unwrap();
        assert_eq!(u16::from_le_bytes([b[4], b[5]]), size, "{layout}");
        assert_eq!(verify_checksums(spec(), "cf", layout, &b).unwrap(), None);
    }
}

#[test]
fn regenerate_writes_the_default_and_accept_keeps_the_value() {
    let mut b = buf("a");
    b[6] = 0x55;
    b[7] = 0x66;
    apply_container_fields(&codec(), "cf", "a", &mut b).unwrap();
    assert_eq!((b[6], b[7]), (9, 0x66));
    // the checksums are written after the container fields: they cover the regenerated bytes
    assert_eq!(verify_checksums(spec(), "cf", "a", &b).unwrap(), None);
}

#[test]
fn the_demo_dictionary_regenerates_a_field() {
    let codec = demo_codec();
    let f = codec.spec.field("demo.header.version").unwrap();
    assert_eq!(f.value_policy.as_deref(), Some("regenerate"));
    let mut b = vec![0u8; 80];
    b[4] = 0x77;
    apply_container_fields(&codec, "demo_image", "image", &mut b).unwrap();
    assert_eq!(
        Some(b[4] as u64),
        f.default.as_ref().and_then(Value::as_u64)
    );
}

#[test]
fn a_truncated_buffer_is_an_error_with_an_offset_and_a_region() {
    let s = spec();
    for n in [0usize, 5, 8, 11] {
        let mut b = vec![0u8; n];
        let e = apply_checksums(s, "cf", "a", &mut b)
            .unwrap_err()
            .to_string();
        assert!(e.contains("cf.head"), "{n}: {e}");
        assert!(verify_checksums(s, "cf", "a", &b).is_err(), "{n}");
        assert!(
            apply_container_fields(&codec(), "cf", "a", &mut b).is_err(),
            "{n}"
        );
    }
    // the fields fit but the range does not: the end bound of the second sum lies before its start
    let mut b = vec![0u8; 10];
    let e = apply_checksums(s, "cf", "a", &mut b)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("cf.head") && e.contains("s2") || e.contains("s1"),
        "{e}"
    );
    assert!(apply_checksums(s, "nope", "a", &mut b).is_err());
    assert!(apply_checksums(s, "cf", "nope", &mut b).is_err());
}
