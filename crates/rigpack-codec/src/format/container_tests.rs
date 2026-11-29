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
    assert_eq!(plain, u32::from(sum(&b[8..])));
    let suffixed = checksum_value(with, &b, r).unwrap();
    assert_eq!(suffixed, plain + 0xa5 + 0x5a + 0x0f);
    // wrapping: a range that sums above 65535
    let big = vec![0xFFu8; 300];
    let mut c = without.clone();
    c.start = 0;
    assert_eq!(checksum_value(&c, &big, r).unwrap(), 300u32 * 255 % 65536);
}

#[test]
fn a_negative_end_leaves_out_the_trailing_bytes() {
    let s = spec();
    let b = buf("a");
    let c = &s.format("cf").unwrap().checksums[1];
    let r = s.region("cf.head").unwrap();
    assert_eq!(checksum_value(c, &b, r).unwrap(), u32::from(sum(&b[8..16])));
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

// ------------------------------------------------------------------------------------ sum8, crc32 and hex storage

/// A made-up format `nf` (schema 0.1.9): a 32-byte header with one stored check value per declaration, then a body
/// of 16 bytes at 32. Every range lies in the body, so no stored field overlaps its range.
fn new_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let nf = |key: &str, offset: usize, size: usize, ty: &str, extra: Value| {
            let mut f = field(key, offset, size, ty, extra);
            f["record"] = json!("nf.head");
            f
        };
        let mut rest = nf("nf.head.rest", 27, 5, "bytes", json!({}));
        rest["kind"] = json!("unknown");
        rest.as_object_mut().unwrap().remove("doc_key");
        let fields = json!({
            "schema_version": "0.1.9", "spec_version": "1.0.0",
            "formats": [marks(json!({"key": "nf", "name": "NF", "radio": "Demo",
                "layouts": [{"name": "main", "size": 48}],
                "checksums": [
                    marks(json!({"key": "s8", "kind": "sum8", "field": "nf.head.s8", "start": 32, "length": 4})),
                    marks(json!({"key": "crc_le", "kind": "crc32", "field": "nf.head.crc_le", "start": 32, "suffix_hex": "a55a"})),
                    marks(json!({"key": "crc_be", "kind": "crc32", "field": "nf.head.crc_be", "start": 32, "length": 9})),
                    marks(json!({"key": "hx_up", "kind": "crc32", "field": "nf.head.hx_up", "start": 32, "stored_as": "hex_upper"})),
                    marks(json!({"key": "hx_lo", "kind": "crc32", "field": "nf.head.hx_lo", "start": 32, "length": 8, "stored_as": "hex_lower"})),
                    marks(json!({"key": "s8x", "kind": "sum8", "field": "nf.head.s8x", "start": 32, "length": 2, "stored_as": "hex_upper"})),
                ]}))],
            "regions": [
                marks(json!({"key": "nf.head", "format": "nf", "layouts": ["main"], "offset": 0, "size": 32,
                    "kind": "structure", "name": "Head", "record": "nf.head"})),
                marks(json!({"key": "nf.body", "format": "nf", "layouts": ["main"], "offset": 32, "size": 16,
                    "kind": "unknown", "name": "Body"})),
            ],
            "records": [marks(json!({"key": "nf.head", "name": "Head", "size": 32}))],
            "fields": [
                nf("nf.head.s8", 0, 1, "u8", json!({})),
                nf("nf.head.crc_le", 1, 4, "u32le", json!({})),
                nf("nf.head.crc_be", 5, 4, "u32be", json!({})),
                nf("nf.head.hx_up", 9, 8, "ascii", json!({})),
                nf("nf.head.hx_lo", 17, 8, "ascii", json!({})),
                nf("nf.head.s8x", 25, 2, "ascii", json!({})),
                rest,
            ],
        });
        let version = json!({"schema_version": "0.1.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Demo"]});
        let files: Vec<(&'static str, &'static str)> = vec![
            ("fields.json", Box::leak(fields.to_string().into_boxed_str())),
            ("version.json", Box::leak(version.to_string().into_boxed_str())),
        ];
        Spec::new(Box::leak(files.into_boxed_slice())).expect("the new-kinds spec loads")
    })
}

fn decl(key: &str) -> &'static ChecksumDef {
    new_spec()
        .format("nf")
        .unwrap()
        .checksums
        .iter()
        .find(|c| c.key == key)
        .unwrap()
}

fn head() -> &'static Region {
    new_spec().region("nf.head").unwrap()
}

fn nf_buf() -> Vec<u8> {
    let mut b = vec![0u8; 48];
    for (i, x) in b[32..].iter_mut().enumerate() {
        *x = 0x37u8.wrapping_mul(i as u8 + 1);
    }
    b
}

/// The reflected CRC-32 over the parts, bitwise: written here again, so that the test does not use the codec's.
fn crc_ref(parts: &[&[u8]]) -> u32 {
    let mut crc = u32::MAX;
    for &b in parts.iter().flat_map(|p| p.iter()) {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[test]
fn sum8_wraps_follows_the_suffix_and_a_fixed_length_ignores_the_file_size() {
    let mut b = nf_buf();
    b[32..36].copy_from_slice(&[200, 100, 50, 10]);
    let c = decl("s8");
    assert_eq!(checksum_value(c, &b, head()).unwrap(), 360 % 256);
    let mut with = c.clone();
    with.suffix_hex = Some("ff01".into());
    assert_eq!(
        checksum_value(&with, &b, head()).unwrap(),
        (360 + 255 + 1) % 256
    );
    // a byte outside the fixed range does not matter, a byte inside it does
    let mut outside = b.clone();
    outside[40] ^= 0x55;
    assert_eq!(checksum_value(c, &outside, head()).unwrap(), 104);
    let mut inside = b.clone();
    inside[33] ^= 1;
    assert_ne!(checksum_value(c, &inside, head()).unwrap(), 104);
    // the range does not depend on the size of the file
    let mut longer = b.clone();
    longer.extend_from_slice(&[9; 30]);
    assert_eq!(checksum_value(c, &longer, head()).unwrap(), 104);
}

#[test]
fn a_buffer_shorter_than_the_fixed_range_is_refused_with_the_offset_and_the_region() {
    let b = nf_buf();
    let e = checksum_value(decl("s8"), &b[..35], head()).unwrap_err();
    let l = e.location().unwrap();
    assert_eq!((l.offset, l.region.as_str()), (32, "nf.head"));
    // the stored field itself lies beyond the buffer
    let e = apply_checksums(new_spec(), "nf", "main", &mut nf_buf()[..20]).unwrap_err();
    assert!(e.location().is_some(), "{e}");
}

#[test]
fn crc32_is_the_reflected_crc_over_the_range_and_then_the_suffix() {
    let mut b = nf_buf();
    b[32..41].copy_from_slice(b"123456789");
    assert_eq!(
        checksum_value(decl("crc_be"), &b, head()).unwrap(),
        0xCBF4_3926
    );
    // the suffix follows the range, is not in the file and changes the value
    let le = decl("crc_le");
    let with = checksum_value(le, &b, head()).unwrap();
    assert_eq!(with, crc_ref(&[&b[32..], &[0xa5, 0x5a]]));
    let mut bare = le.clone();
    bare.suffix_hex = None;
    let without = checksum_value(&bare, &b, head()).unwrap();
    assert_eq!(without, crc_ref(&[&b[32..]]));
    assert_ne!(with, without);
    // the range with the suffix appended as file bytes gives the same value as the suffix
    let mut joined = b[32..].to_vec();
    joined.extend_from_slice(&[0xa5, 0x5a]);
    let mut as_bytes = bare.clone();
    as_bytes.length = Some(joined.len());
    as_bytes.start = 0;
    assert_eq!(checksum_value(&as_bytes, &joined, head()).unwrap(), with);
}

#[test]
fn apply_writes_integers_in_the_field_order_and_verify_finds_a_flipped_byte() {
    let s = new_spec();
    let mut b = nf_buf();
    apply_checksums(s, "nf", "main", &mut b).unwrap();
    let le = crc_ref(&[&b[32..], &[0xa5, 0x5a]]);
    assert_eq!(&b[1..5], &le.to_le_bytes());
    assert_eq!(&b[5..9], &crc_ref(&[&b[32..41]]).to_be_bytes());
    assert_eq!(b[0], b[32..36].iter().fold(0u8, |a, &x| a.wrapping_add(x)));
    assert_eq!(verify_checksums(s, "nf", "main", &b).unwrap(), None);
    // a flipped byte in the range: the first declaration that covers it names its stored field
    let mut c = b.clone();
    c[33] ^= 1;
    let m = verify_checksums(s, "nf", "main", &c).unwrap().unwrap();
    assert_eq!(
        (m.key.as_str(), m.offset, m.region.as_str()),
        ("s8", 0, "nf.head")
    );
    // a flipped stored byte of the big-endian CRC
    let mut d = b.clone();
    d[5] ^= 0x80;
    let m = verify_checksums(s, "nf", "main", &d).unwrap().unwrap();
    assert_eq!((m.key.as_str(), m.offset), ("crc_be", 5));
    assert_eq!(m.stored, u32::from_be_bytes([d[5], d[6], d[7], d[8]]));
    assert_eq!(m.computed, crc_ref(&[&b[32..41]]));
    assert!(
        m.computed > 0xFFFF || m.stored > 0xFFFF,
        "the report holds 32 bits"
    );
}

#[test]
fn hex_storage_writes_fixed_width_text_of_the_declared_case() {
    assert_eq!(hex_text(0x0000_ABCD, 8, true), b"0000ABCD");
    assert_eq!(hex_text(0x0000_ABCD, 8, false), b"0000abcd");
    assert_eq!(hex_text(0x0F, 2, true), b"0F");
    assert_eq!(hex_text(0x0F, 2, false), b"0f");
    let s = new_spec();
    let mut b = nf_buf();
    apply_checksums(s, "nf", "main", &mut b).unwrap();
    assert_eq!(
        &b[9..17],
        format!("{:08X}", crc_ref(&[&b[32..]])).as_bytes()
    );
    assert_eq!(
        &b[17..25],
        format!("{:08x}", crc_ref(&[&b[32..40]])).as_bytes()
    );
    assert_eq!(
        &b[25..27],
        format!("{:02X}", b[32].wrapping_add(b[33])).as_bytes()
    );
    assert_eq!(verify_checksums(s, "nf", "main", &b).unwrap(), None);
    // one digit changed, the wrong case, and a character that is no hex digit: each is a mismatch at the stored text
    for (at, value, key) in [
        (9, if b[9] == b'0' { b'1' } else { b'0' }, "hx_up"),
        (17, b[17].to_ascii_uppercase().max(b'A'), "hx_lo"),
        (18, b'g', "hx_lo"),
        (26, b'z', "s8x"),
    ] {
        let mut c = b.clone();
        c[at] = value;
        let m = verify_checksums(s, "nf", "main", &c).unwrap().unwrap();
        let (off, region) = (m.offset, m.region.as_str());
        let want = match key {
            "hx_up" => 9,
            "hx_lo" => 17,
            _ => 25,
        };
        assert_eq!(
            (m.key.as_str(), off, region),
            (key, want, "nf.head"),
            "byte {at}"
        );
    }
    // a wrong case that keeps the value: upper-case digits in a lower-case field
    let mut c = b.clone();
    for x in &mut c[17..25] {
        *x = x.to_ascii_uppercase();
    }
    let changed = c != b;
    let m = verify_checksums(s, "nf", "main", &c).unwrap();
    assert_eq!(
        m.is_some(),
        changed,
        "upper-case text in a lower-case field is a mismatch"
    );
}
