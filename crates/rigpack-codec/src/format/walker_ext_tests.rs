//! Unit tests of the walker extensions: `b64z`, list elements in paths, `empty_text`, `count_from`, region entries.

use super::*;
use crate::field_type::FieldTypes;
use serde_json::json;

fn marks(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

fn spec() -> &'static Spec {
    let fields = json!({
        "schema_version": "0.1.0", "spec_version": "1.0.0",
        "formats": [marks(json!({"key": "x_file", "name": "X", "radio": "X", "layouts": [{"name": "l", "size": 24}]}))],
        "regions": [
            marks(json!({"key": "x_file.a", "format": "x_file", "layouts": ["l"], "offset": 0, "size": 10, "kind": "decoded", "name": "A", "record": "x.a"})),
            marks(json!({"key": "x_file.b", "format": "x_file", "layouts": ["l"], "offset": 10, "size": 9, "kind": "decoded", "name": "B", "record": "x.b"})),
            marks(json!({"key": "x_file.blob", "format": "x_file", "layouts": ["l"], "offset": 19, "size": 5, "kind": "unknown", "name": "Blob", "doc_form": "b64z"})),
        ],
        "records": [
            marks(json!({"key": "x.a", "name": "A", "size": 10})),
            marks(json!({"key": "x.b", "name": "B", "size": 9})),
            marks(json!({"key": "x.el", "name": "El", "size": 2})),
        ],
        "fields": [
            marks(json!({"key": "x.a.count", "record": "x.a", "offset": 0, "size": 1, "type": "u8", "kind": "decoded"})),
            marks(json!({"key": "x.a.list", "record": "x.a", "offset": 1, "size": 8, "count": 8, "type": "u8", "kind": "decoded",
                "doc_key": "list", "count_from": "x.a.count"})),
            marks(json!({"key": "x.a.name", "record": "x.a", "offset": 9, "size": 1, "type": "ascii", "kind": "decoded",
                "doc_key": "name", "padding": "0xFF", "empty_text": "-"})),
            marks(json!({"key": "x.b.count", "record": "x.b", "offset": 0, "size": 1, "type": "bits", "mask": "0x07", "kind": "decoded"})),
            marks(json!({"key": "x.b.els", "record": "x.b", "offset": 1, "size": 8, "count": 4, "type": "record", "element": "x.el",
                "kind": "decoded", "doc_key": "els", "count_from": "x.b.count"})),
            marks(json!({"key": "x.el.v", "record": "x.el", "offset": 0, "size": 2, "type": "u16le", "kind": "decoded", "doc_key": "v"})),
        ],
    });
    let version = json!({"schema_version": "0.1.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["X"]});
    let files: Vec<(&'static str, &'static str)> = vec![
        (
            "fields.json",
            &*Box::leak(fields.to_string().into_boxed_str()),
        ),
        (
            "version.json",
            &*Box::leak(version.to_string().into_boxed_str()),
        ),
    ];
    Box::leak(Box::new(
        Spec::new(Box::leak(files.into_boxed_slice())).unwrap(),
    ))
}

fn codec() -> Codec<'static> {
    Codec::new(spec(), FieldTypes::NONE)
}

fn dec(record: &str, b: &[u8]) -> Value {
    let mut m = Map::new();
    codec()
        .decode_record(record, b, At::new(100, "x_file.a"), &mut m)
        .unwrap();
    Value::Object(m)
}

fn enc(record: &str, v: &Value, size: usize) -> Vec<u8> {
    let mut b = vec![0u8; size];
    codec()
        .encode_record(record, v, &mut b, 0, EncodeOptions::STRICT)
        .unwrap();
    b
}

#[test]
fn b64z_round_trips_by_decoded_bytes() {
    let raw: Vec<u8> = (0..5000u32).map(|i| (i / 40) as u8).collect();
    let text = b64z_encode(&raw);
    assert!(text.len() < raw.len());
    assert_eq!(b64z_decode(&text).unwrap(), raw);
    assert_eq!(b64z_decode(&b64z_encode(&[])).unwrap(), Vec::<u8>::new());
    // any valid zlib stream is accepted, whatever the compression level
    let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
    z.write_all(&raw).unwrap();
    let other = base64::engine::general_purpose::STANDARD.encode(z.finish().unwrap());
    assert_eq!(b64z_decode(&other).unwrap(), raw);
    assert!(matches!(b64z_decode("!!"), Err(Error::Document(_))));
    assert!(matches!(b64z_decode("AAAA"), Err(Error::Document(_))));
}

#[test]
fn a_numeric_path_part_selects_a_list_element() {
    let mut doc = json!({"channels": [{"a": 1}, {"a": 2}], "k": {"v": 3}});
    assert_eq!(get_path(&doc, "channels.1.a"), Some(&json!(2)));
    assert_eq!(get_path(&doc, "k.v"), Some(&json!(3)));
    assert!(get_path(&doc, "channels.2.a").is_none());
    assert!(get_path(&doc, "channels.x").is_none());
    *get_path_mut(&mut doc, "channels.0").unwrap() = json!({"a": 9});
    assert_eq!(doc["channels"][0]["a"], 9);
    assert!(get_path_mut(&mut doc, "channels.7").is_none());
}

#[test]
fn empty_text_is_null_and_null_is_the_placeholder() {
    let f = spec().field("x.a.name").unwrap();
    assert_eq!(text_field_bytes(f, &Value::Null, 1).unwrap(), b"-");
    assert_eq!(text_field_bytes(f, &json!("Q"), 1).unwrap(), b"Q");
    let mut a = vec![0u8; 10];
    a[9] = b'-';
    assert_eq!(dec("x.a", &a)["name"], Value::Null);
    a[9] = b'Q';
    assert_eq!(dec("x.a", &a)["name"], "Q");
    // a padded placeholder, wider than the field's text, decodes the same way
    let wide = field_with(json!({"size": 8, "empty_text": "<empty>", "padding": "0xFF"}));
    let bytes = text_field_bytes(&wide, &Value::Null, 8).unwrap();
    assert_eq!(bytes, b"<empty>\xFF");
    assert_eq!(
        codec()
            .decode_field(&wide, &bytes, At::new(0, "r"))
            .unwrap(),
        FieldValue::Value(Value::Null)
    );
    // null without a placeholder is refused
    let plain = field_with(json!({"size": 8}));
    assert!(text_field_bytes(&plain, &Value::Null, 8).is_err());
}

fn field_with(v: Value) -> Field {
    let mut base = json!({"key": "t.f", "record": "t", "offset": 0, "size": 1, "type": "ascii", "kind": "decoded"});
    for (k, x) in v.as_object().unwrap() {
        base[k] = x.clone();
    }
    serde_json::from_value(base).unwrap()
}

#[test]
fn a_counted_list_has_as_many_elements_as_its_count_field_says() {
    let mut a = vec![0u8; 10];
    a[0] = 3;
    a[1..4].copy_from_slice(&[7, 8, 9]);
    a[9] = b'-';
    let d = dec("x.a", &a);
    assert_eq!(d["list"], json!([7, 8, 9]));
    assert!(d.get("list_tail_hex").is_none());
    assert!(
        d.get("count").is_none(),
        "the count field has no document key"
    );
    assert_eq!(enc("x.a", &d, 10), a);
    // an empty list, and a full one
    a[0] = 0;
    a[1..4].fill(0);
    assert_eq!(dec("x.a", &a)["list"], json!([]));
    a[0] = 8;
    a[1..9].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(dec("x.a", &a)["list"].as_array().unwrap().len(), 8);
    assert_eq!(enc("x.a", &dec("x.a", &a), 10), a);
}

#[test]
fn bytes_after_the_live_elements_survive_in_a_tail_key() {
    let mut a = vec![0u8; 10];
    a[0] = 2;
    a[1..3].copy_from_slice(&[7, 8]);
    a[5] = 0x42; // stale element beyond the count
    a[9] = b'-';
    let d = dec("x.a", &a);
    assert_eq!(d["list"], json!([7, 8]));
    assert_eq!(d["list_tail_hex"], "000042000000");
    assert_eq!(enc("x.a", &d, 10), a);
    // an import without the tail key zeroes the tail
    let mut plain = d.clone();
    plain.as_object_mut().unwrap().remove("list_tail_hex");
    let b = enc("x.a", &plain, 10);
    assert_eq!(b[5], 0);
    // a shorter list updates the count and clears what the longer list had written
    let mut shorter = plain.clone();
    shorter["list"] = json!([1]);
    let b = enc("x.a", &shorter, 10);
    assert_eq!((b[0], &b[1..4]), (1, &[1u8, 0, 0][..]));
}

#[test]
fn a_bad_count_or_list_is_refused() {
    let mut a = vec![0u8; 10];
    a[0] = 9;
    a[9] = b'-';
    let mut m = Map::new();
    let e = codec()
        .decode_record("x.a", &a, At::new(100, "x_file.a"), &mut m)
        .unwrap_err();
    let loc = e.location().expect("a parse error with a location");
    assert_eq!((loc.offset, loc.region.as_str()), (100, "x_file.a"));
    assert!(e.to_string().contains("at most 8"), "{e}");
    let mut b = vec![0u8; 10];
    let long = json!({"list": [1,2,3,4,5,6,7,8,9], "name": "Q"});
    assert!(codec()
        .encode_record("x.a", &long, &mut b, 0, EncodeOptions::STRICT)
        .is_err());
    let bad_tail = json!({"list": [1], "list_tail_hex": "00", "name": "Q"});
    let e = codec()
        .encode_record("x.a", &bad_tail, &mut b, 0, EncodeOptions::STRICT)
        .unwrap_err();
    assert!(e.to_string().contains("list_tail_hex"), "{e}");
}

#[test]
fn a_counted_record_list_follows_its_count_field() {
    let mut b = vec![0u8; 9];
    b[0] = 0xF8 | 2; // count 2 in the low bits, the other bits are not decoded
    b[1..5].copy_from_slice(&[1, 0, 2, 0]);
    let d = dec("x.b", &b);
    assert_eq!(d["els"], json!([{"v": 1}, {"v": 2}]));
    assert!(d.get("els_tail_hex").is_none());
    let mut back = enc("x.b", &d, 9);
    // the bits outside the mask come from the residual, as for any record
    back[0] |= 0xF8;
    assert_eq!(back, b);
    // a stale element behind the live ones is kept in the tail key
    b[6] = 9;
    let d = dec("x.b", &b);
    assert_eq!(d["els_tail_hex"], "00090000");
    let mut back = enc("x.b", &d, 9);
    back[0] |= 0xF8;
    assert_eq!(back, b);
    // too many entries
    let many = json!({"els": [{"v":1},{"v":2},{"v":3},{"v":4},{"v":5}]});
    let mut buf = vec![0u8; 9];
    assert!(codec()
        .encode_record("x.b", &many, &mut buf, 0, EncodeOptions::STRICT)
        .is_err());
}

#[test]
fn region_entries_use_the_region_form() {
    let blob = spec().region("x_file.blob").unwrap();
    let chunk = [1u8, 2, 3, 4, 5];
    let e = unknown_entry_for(blob, "l", 19, &chunk, false);
    assert_eq!(e["name"], "blob");
    assert_eq!(
        (e["offset"].clone(), e["length"].clone()),
        (json!(19), json!(5))
    );
    assert!(e.get("unknown_hex").is_none());
    assert_eq!(b64z_decode(e["b64z"].as_str().unwrap()).unwrap(), chunk);
    // a zero piece stays a zero entry; a hex region stays hex
    let z = unknown_entry_for(blob, "l", 19, &[0; 5], true);
    assert_eq!(z["zero"], true);
    let hexed = spec().region("x_file.a").unwrap();
    assert_eq!(
        unknown_entry_for(hexed, "l", 0, &chunk, false)["unknown_hex"],
        "0102030405"
    );
    // the entry is written back
    let mut buf = vec![0u8; 24];
    apply_unknown_hex(&mut buf, Some(&json!([e])), 0).unwrap();
    assert_eq!(&buf[19..24], &chunk);
    // a b64z entry of the wrong length is refused
    let mut bad = e.clone();
    bad["length"] = json!(4);
    assert!(apply_unknown_hex(&mut buf, Some(&json!([bad])), 0).is_err());
    let mut broken = e;
    broken["b64z"] = json!("AAAA");
    assert!(apply_unknown_hex(&mut buf, Some(&json!([broken])), 0).is_err());
}
