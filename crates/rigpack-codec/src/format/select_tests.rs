//! Unit tests of `value_select` (fields schema 0.1.16) in the walker: decode and encode through the selected case,
//! the offset rule, the raw fallback, the errors, selectors in another record, chains and the generated document
//! schema.

use serde_json::{json, Map, Value};

use rigpack_spec::validate::violations_of;

use super::*;
use crate::doc_schema::{field_value, SchemaCtx};
use crate::field_type::FieldTypes;

fn marks(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

fn cases() -> Value {
    json!([
        {"value": 0, "enum": "x.e1"},
        {"value": 1, "enum": "x.e2", "offset": 4},
        {"value": 2, "offset": -10}
    ])
}

/// A file of 11 bytes: a header (selector `sel`, `v` selected by `sel` of the same record, `w` selected by `v`) and two
/// zones of four bytes (`a` and the three `list` values are selected by the `sel` of the header, another record).
fn spec() -> &'static Spec {
    // w: the offset 100 when the stored v is 1, else 7
    let chain_cases: Vec<Value> = (0..256)
        .map(|i| json!({"value": i, "offset": if i == 1 { 100 } else { 7 }}))
        .collect();
    let fields = json!({
        "schema_version": "1.0.0", "spec_version": "1.0.0",
        "formats": [marks(json!({"key": "x_file", "name": "X", "radio": "X", "layouts": [{"name": "l", "size": 11}]}))],
        "regions": [
            marks(json!({"key": "x_file.h", "format": "x_file", "layouts": ["l"], "offset": 0, "size": 3, "kind": "structure", "name": "H", "record": "x.h"})),
            marks(json!({"key": "x_file.z", "format": "x_file", "layouts": ["l"], "offset": 3, "size": 8, "kind": "decoded", "name": "Z", "record": "x.z", "count": 2})),
        ],
        "records": [
            marks(json!({"key": "x.h", "name": "H", "size": 3})),
            marks(json!({"key": "x.z", "name": "Z", "size": 4})),
        ],
        "fields": [
            marks(json!({"key": "x.h.sel", "record": "x.h", "offset": 0, "size": 1, "type": "u8", "kind": "decoded", "doc_key": "sel"})),
            marks(json!({"key": "x.h.v", "record": "x.h", "offset": 1, "size": 1, "type": "u8", "kind": "decoded", "doc_key": "v",
                "value_select": {"selector": "x.h.sel", "cases": cases()}})),
            marks(json!({"key": "x.h.w", "record": "x.h", "offset": 2, "size": 1, "type": "u8", "kind": "decoded", "doc_key": "w",
                "value_select": {"selector": "x.h.v", "cases": chain_cases}})),
            marks(json!({"key": "x.z.a", "record": "x.z", "offset": 0, "size": 1, "type": "u8", "kind": "decoded", "doc_key": "a",
                "value_select": {"selector": "x.h.sel", "cases": cases()}})),
            marks(json!({"key": "x.z.list", "record": "x.z", "offset": 1, "size": 3, "count": 3, "type": "u8", "kind": "decoded",
                "doc_key": "list", "value_select": {"selector": "x.h.sel", "cases": cases()}})),
        ],
    });
    let enums = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "enums": [
        marks(json!({"key": "x.e1", "name": "E1", "values": [{"value": 1, "name": "A1"}, {"value": 2, "name": "A2"}]})),
        marks(json!({"key": "x.e2", "name": "E2", "values": [{"value": 5, "name": "B5"}, {"value": 6, "name": "B6"}]})),
    ]});
    let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["X"]});
    let files: Vec<(&'static str, &'static str)> = [
        ("fields.json", fields),
        ("enums.json", enums),
        ("version.json", version),
    ]
    .into_iter()
    .map(|(n, v)| (n, &*Box::leak(v.to_string().into_boxed_str())))
    .collect();
    Box::leak(Box::new(
        Spec::new(Box::leak(files.into_boxed_slice())).unwrap(),
    ))
}

fn codec() -> Codec<'static> {
    Codec::new(spec(), FieldTypes::NONE)
}

fn file(sel: u8, v: u8, w: u8, zones: [[u8; 4]; 2]) -> Vec<u8> {
    let mut b = vec![sel, v, w];
    b.extend(zones.iter().flatten());
    b
}

/// The header document and the two zone documents of a file.
fn decode(bytes: &[u8]) -> Result<(Value, Vec<Value>)> {
    let c = codec();
    let sel = c.read_selectors("x_file", "l", bytes, 0)?;
    let c = c.with_selectors(&sel);
    let mut h = Map::new();
    c.decode_record("x.h", &bytes[..3], At::new(0, "x_file.h"), &mut h)?;
    let mut zones = Vec::new();
    for i in 0..2 {
        let mut m = Map::new();
        let at = 3 + 4 * i;
        c.decode_record("x.z", &bytes[at..at + 4], At::new(at, "x_file.z"), &mut m)?;
        zones.push(Value::Object(m));
    }
    Ok((Value::Object(h), zones))
}

fn encode(doc_h: &Value, doc_z: [&Value; 2], stale: &[u8]) -> Result<Vec<u8>> {
    let c = codec();
    let entries = [doc_h.clone(), doc_z[0].clone()];
    let sel = c.doc_selectors("x_file", "l", &|r: &Region| {
        (r.key == "x_file.h").then_some(&entries[0])
    })?;
    let c = c.with_selectors(&sel);
    let mut buf = stale.to_vec();
    c.encode_record("x.h", doc_h, &mut buf, 0, EncodeOptions::STRICT)?;
    for (i, z) in doc_z.into_iter().enumerate() {
        c.encode_record("x.z", z, &mut buf, 3 + 4 * i, EncodeOptions::STRICT)?;
    }
    Ok(buf)
}

#[test]
fn the_same_stored_value_decodes_through_the_case_of_its_selector() {
    // selector 0: the enum alone; 1: the offset 4, then the enum; 2: the offset -10 alone
    let (h, z) = decode(&file(0, 1, 0, [[2, 1, 2, 9], [0; 4]])).unwrap();
    assert_eq!(h["v"], "A1");
    assert_eq!(z[0]["a"], "A2");
    assert_eq!(z[0]["list"], json!(["A1", "A2", 9]));
    let (h, z) = decode(&file(1, 1, 0, [[1, 2, 3, 4], [0; 4]])).unwrap();
    assert_eq!(h["v"], "B5");
    assert_eq!(z[0]["a"], "B5");
    // the offset-shifted number when the enum lacks it
    assert_eq!(z[0]["list"], json!(["B6", 7, 8]));
    let (h, z) = decode(&file(2, 25, 0, [[20, 10, 0, 200], [0; 4]])).unwrap();
    assert_eq!(h["v"], 15);
    assert_eq!(z[0]["a"], 10);
    assert_eq!(z[0]["list"], json!([0, -10, 190]));
}

#[test]
fn a_selector_chain_reads_the_stored_integer_of_each_link() {
    // w is selected by the stored v (not by its document value)
    let (h, _) = decode(&file(1, 1, 3, [[0; 4]; 2])).unwrap();
    assert_eq!(h["w"], 103);
    let (h, _) = decode(&file(0, 0, 3, [[0; 4]; 2])).unwrap();
    assert_eq!(h["w"], 10);
}

#[test]
fn an_unknown_selector_value_is_a_parse_error_with_offset_and_region() {
    let e = decode(&file(9, 1, 0, [[0; 4]; 2])).unwrap_err();
    let loc = e.location().expect("a location");
    assert_eq!((loc.offset, loc.region.as_str()), (1, "x_file.h"));
    let m = e.to_string();
    assert!(
        m.contains("x.h.v") && m.contains("x.h.sel") && m.contains('9'),
        "{m}"
    );
    // the zone fields lie in another record: the error names the zone's own offset and region
    let c = codec();
    let mut sel = Selectors::default();
    sel.insert("x.h.sel", 9);
    let mut m = Map::new();
    let e = c
        .with_selectors(&sel)
        .decode_record("x.z", &[0; 4], At::new(7, "x_file.z"), &mut m)
        .unwrap_err();
    let loc = e.location().expect("a location");
    assert_eq!((loc.offset, loc.region.as_str()), (7, "x_file.z"));
    // without the selectors of the file a field of another record cannot be decoded
    let e = c
        .decode_record("x.z", &[0; 4], At::new(7, "x_file.z"), &mut Map::new())
        .unwrap_err();
    assert!(e.to_string().contains("x.h.sel"), "{e}");
}

#[test]
fn encoding_takes_the_selector_from_the_document_and_subtracts_the_offset() {
    let h = |sel: u8, v: Value| json!({"sel": sel, "v": v, "w": 150});
    let z = |a: Value, l: Value| json!({"a": a, "list": l});
    // the buffer holds stale bytes of another selector: the document says what the selector is
    let stale = file(2, 0xEE, 0xEE, [[0xEE; 4]; 2]);
    let b = encode(
        &h(1, json!("B6")),
        [
            &z(json!("B5"), json!(["B5", 9, "B6"])),
            &z(json!(5), json!([5, 5, 5])),
        ],
        &stale,
    )
    .unwrap();
    // B6 is 6, minus the offset 4; 9 is 9 - 4
    assert_eq!(&b[..2], &[1, 2]);
    assert_eq!(&b[3..7], &[1, 1, 5, 2]);
    assert_eq!(&b[7..11], &[1, 1, 1, 1]);
    // offset-only: the number v is stored as v + 10
    let b = encode(
        &h(2, json!(15)),
        [
            &z(json!(0), json!([1, 2, 3])),
            &z(json!(0), json!([0, 0, 0])),
        ],
        &stale,
    )
    .unwrap();
    assert_eq!((b[1], b[3], &b[4..7]), (25, 10, &[11, 12, 13][..]));
    // changing the selector together with the value builds, and the result parses back to the same values
    for (sel, v, a) in [
        (0, json!("A2"), json!("A1")),
        (1, json!("B5"), json!(9)),
        (2, json!(30), json!(-3)),
    ] {
        let doc = h(sel, v.clone());
        let zone = z(a.clone(), json!([a, a, a]));
        let b = encode(&doc, [&zone, &zone], &stale).unwrap();
        let (hd, zd) = decode(&b).unwrap();
        assert_eq!(
            (&hd["v"], &zd[0]["a"], &zd[1]["list"][2]),
            (&v, &a, &a),
            "{sel}"
        );
    }
}

#[test]
fn an_encode_error_names_the_field_and_the_selector_value() {
    let h = |sel: u8, v: Value| json!({"sel": sel, "v": v, "w": 150});
    let z = json!({"a": 5, "list": [5, 5, 5]});
    let zn = json!({"a": "A1", "list": ["A1", "A1", "A1"]});
    let err = |doc: Value, z: &Value| encode(&doc, [z, z], &[0; 11]).unwrap_err().to_string();
    // a name of the other case's enum, and a name for an offset-only case
    let e = err(h(1, json!("A1")), &z);
    assert!(e.contains("x.h.v") && e.contains("selector x.h.sel"), "{e}");
    let e = err(h(2, json!("A1")), &z);
    assert!(e.contains("x.h.v") && e.contains("selector x.h.sel"), "{e}");
    // a selector value without a case
    let e = err(h(9, json!(1)), &z);
    assert!(e.contains("x.h.v") && !e.contains('9'), "{e}");
    // a value that leaves the stored range after the offset: field, selector and offset, never the value
    let e = err(h(2, json!(300)), &z);
    assert!(
        e.contains("x.h.v")
            && e.contains("selector x.h.sel")
            && e.contains("offset -10")
            && !e.contains("300"),
        "{e}"
    );
    let e = err(h(1, json!(3)), &zn);
    assert!(e.contains("x.z.a") || e.contains("x.h.v"), "{e}");
    // a name in a counted field is checked per element
    let e = err(
        h(0, json!("A1")),
        &json!({"a": "A1", "list": ["A1", "B5", "A2"]}),
    );
    assert!(e.contains("x.z.list"), "{e}");
}

#[test]
fn the_public_encode_field_reads_the_selector_of_the_buffer() {
    let c = codec();
    let f = c.spec.field("x.h.v").unwrap();
    let mut b = vec![1u8, 0, 0];
    c.encode_field(f, &json!("B5"), &mut b, 0).unwrap();
    assert_eq!(b[1], 1);
    // a field whose selector lies in another record needs the selectors of the file
    let z = c.spec.field("x.z.a").unwrap();
    assert!(c.encode_field(z, &json!(1), &mut [0u8; 4], 0).is_err());
    let mut sel = Selectors::default();
    sel.insert("x.h.sel", 2);
    let mut buf = [0u8; 4];
    c.with_selectors(&sel)
        .encode_field(z, &json!(4), &mut buf, 0)
        .unwrap();
    assert_eq!(buf[0], 14);
}

#[test]
fn the_selectors_come_from_the_bytes_and_from_the_document() {
    let c = codec();
    let keys: Vec<_> = c
        .cross_selectors("x_file", "l")
        .iter()
        .map(|f| f.key.clone())
        .collect();
    assert_eq!(keys, ["x.h.sel"]);
    let sel = c.read_selectors("x_file", "l", &[7, 0, 0], 0).unwrap();
    assert_eq!(sel.get("x.h.sel"), Some(7));
    assert!(c.read_selectors("x_file", "l", &[], 0).is_err());
    // a region of another layout holds no selector
    assert!(c.cross_selectors("x_file", "nope").is_empty());
    // from the document: the selector is the stored value, a chain included
    let doc = json!({"sel": 1, "v": "B5", "w": 100});
    let s = c.doc_selectors("x_file", "l", &|_| Some(&doc)).unwrap();
    assert_eq!(s.get("x.h.sel"), Some(1));
    assert!(c.doc_selectors("x_file", "l", &|_| None).is_err());
    let without = json!({"v": 1});
    let e = c
        .doc_selectors("x_file", "l", &|_| Some(&without))
        .unwrap_err();
    assert!(e.to_string().contains("sel"), "{e}");
}

#[test]
fn the_document_schema_follows_the_cases() {
    let ctx = SchemaCtx {
        spec: spec(),
        types: FieldTypes::NONE,
        pack: "x",
        lossless: false,
    };
    let f = spec().field("x.z.a").unwrap();
    let schema = field_value(&ctx, f).unwrap();
    let ok = |v: Value| violations_of(&schema, &v).is_empty();
    // the names of every case's enum
    assert!(ok(json!("A1")) && ok(json!("B6")) && !ok(json!("C")));
    // the stored range 0..255 shifted by the offsets 0, 4 and -10: -10..259
    assert!(ok(json!(-10)) && ok(json!(259)) && !ok(json!(-11)) && !ok(json!(260)));
    // a field without value_select keeps its schema
    let plain = spec().field("x.h.sel").unwrap();
    let schema = field_value(&ctx, plain).unwrap();
    assert!(
        violations_of(&schema, &json!(255)).is_empty()
            && !violations_of(&schema, &json!(256)).is_empty()
    );
}
