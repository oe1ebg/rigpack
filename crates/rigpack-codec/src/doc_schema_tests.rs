//! Unit tier of the generated document schema (ADR 0033 WP6): each field form pins its subschema with one valid and one
//! invalid value, the layouts, the determinism, the evaluated keywords and the rule that a violation never repeats a value.
//! The demo pack of the test kit supplies the spec; fields are made up here.

use serde_json::{json, Value};

use rigpack_spec::validate::violations_of;
use rigpack_spec::Field;

use crate::doc_schema::*;
use crate::field_type::FieldTypes;
use crate::pack::Kit;
use crate::testkit::{demo_spec, DEMO};

static KIT: Kit = Kit::new(&[&DEMO]);

fn ctx(lossless: bool) -> SchemaCtx<'static> {
    SchemaCtx {
        spec: demo_spec(),
        types: FieldTypes::NONE,
        pack: "demo",
        lossless,
    }
}

fn field(extra: Value) -> Field {
    let mut v = json!({"key": "x.f", "record": "x", "offset": 0, "size": 1, "type": "u8", "kind": "decoded", "doc_key": "f"});
    v.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::from_value(v).unwrap()
}

/// Is `value` valid for the schema of `f`?
fn accepts(f: &Field, value: Value) -> bool {
    violations_of(&field_value(&ctx(false), f).unwrap(), &value).is_empty()
}

#[test]
fn the_schema_follows_the_form_of_each_field() {
    // an integer takes its range from the storage width, or from the field's range
    let u8f = field(json!({}));
    assert_eq!(
        field_value(&ctx(false), &u8f).unwrap(),
        json!({"type": "integer", "minimum": 0, "maximum": 255})
    );
    assert!(accepts(&u8f, json!(255)) && !accepts(&u8f, json!(256)) && !accepts(&u8f, json!("1")));
    let s8 = field(json!({"type": "s8"}));
    assert!(accepts(&s8, json!(-128)) && !accepts(&s8, json!(-129)));
    let ranged = field(json!({"range": {"min": 2, "max": 9}}));
    assert!(
        accepts(&ranged, json!(9)) && !accepts(&ranged, json!(10)) && !accepts(&ranged, json!(1))
    );
    // scale and bias move the bounds
    let scaled = field(json!({"scale": 5, "bias": 100}));
    assert!(
        accepts(&scaled, json!(100 + 255 * 5))
            && !accepts(&scaled, json!(100 + 256 * 5))
            && !accepts(&scaled, json!(99))
    );
    // the half step is a number
    let half = field(json!({"type": "s8", "scale": 0.5}));
    assert!(
        accepts(&half, json!(-63.5)) && accepts(&half, json!(63.5)) && !accepts(&half, json!(64))
    );
    // a zero special is an alternative constant
    let zero = field(json!({"scale": 10, "zero_value": "off"}));
    assert!(
        accepts(&zero, json!("off")) && accepts(&zero, json!(20)) && !accepts(&zero, json!("on"))
    );
    // masked bits: the width of the mask
    let bits = field(json!({"type": "bits", "mask": "0x03"}));
    assert!(accepts(&bits, json!(3)) && !accepts(&bits, json!(4)));
    // a flag
    let flag = field(json!({"type": "flag", "mask": "0x80"}));
    assert!(accepts(&flag, json!(true)) && !accepts(&flag, json!(1)));
    // BCD: the digits
    let bcd = field(json!({"type": "bcd_be", "size": 2}));
    assert!(accepts(&bcd, json!(9999)) && !accepts(&bcd, json!(10000)));
    // text: capped at its characters, or the hex object; an empty text may be null
    let text = field(json!({"type": "ascii", "size": 4, "empty_text": "<empty>"}));
    assert!(accepts(&text, json!("abcd")) && !accepts(&text, json!("abcde")));
    assert!(
        accepts(&text, json!({"hex": "ff00"}))
            && accepts(&text, Value::Null)
            && !accepts(&text, json!(5))
    );
    let wide = field(json!({"type": "utf16le", "size": 6}));
    assert!(accepts(&wide, json!("abc")) && !accepts(&wide, json!("abcd")));
    // bytes: hex
    let bytes = field(json!({"type": "bytes", "size": 2}));
    assert!(
        accepts(&bytes, json!("00ff"))
            && !accepts(&bytes, json!("00fff"))
            && !accepts(&bytes, json!("zz"))
    );
    // a bitmap: the indexes of the set bits
    let map = field(json!({"type": "bitmap", "size": 2}));
    assert!(
        accepts(&map, json!([0, 15]))
            && !accepts(&map, json!([16]))
            && !accepts(&map, json!([1, 1]))
    );
    // a counted array
    let counted = field(json!({"size": 3, "count": 3}));
    assert!(accepts(&counted, json!([1, 2, 3])) && !accepts(&counted, json!([1, 2, 3, 4])));
    // an enum: the names, or a number
    let en = field(json!({"enum": "demo.mode"}));
    let names: Vec<String> = demo_spec()
        .enumeration("demo.mode")
        .unwrap()
        .values
        .iter()
        .map(|v| v.name.clone())
        .collect();
    assert!(
        accepts(&en, json!(names[0]))
            && accepts(&en, json!(7))
            && !accepts(&en, json!("no-such-name"))
    );
    // a type that nobody describes accepts any value
    let schema = FieldTypes::new(crate::pack::Pack::field_types(&DEMO));
    let custom = SchemaCtx {
        types: schema,
        ..ctx(false)
    };
    let f = field(json!({"type": "demo_tone"}));
    assert_eq!(field_value(&custom, &f).unwrap(), json!({}));
}

#[test]
fn a_secret_field_accepts_the_marker_and_its_own_form_only() {
    let f = field(json!({"secret": true, "range": {"min": 0, "max": 9}}));
    assert!(accepts(&f, json!({"redacted": true})) && accepts(&f, json!(5)));
    assert!(
        !accepts(&f, json!("text"))
            && !accepts(&f, json!({"redacted": false}))
            && !accepts(&f, json!(50))
    );
    assert!(!accepts(&f, json!({"redacted": true, "extra": 1})));
}

#[test]
fn a_layout_schema_is_exact_and_the_default_merges_the_layouts() {
    let format = demo_image_format();
    let all = KIT.document_schema(None, &format, false, None).unwrap();
    let names: Vec<String> = demo_spec()
        .format(&format)
        .unwrap()
        .layouts
        .iter()
        .map(|l| l.name.clone())
        .collect();
    assert_eq!(all["x-rigpack"]["layout"], json!(names));
    assert_eq!(all["x-rigpack"]["pack"], "demo");
    assert_eq!(
        all["x-rigpack"]["spec_version"],
        demo_spec().info.spec_version
    );
    for l in &names {
        let one = KIT
            .document_schema(Some("demo"), &format, false, Some(l))
            .unwrap();
        assert_eq!(one["x-rigpack"]["layout"], json!(l));
        assert_eq!(one["properties"]["layout"], json!({"const": l}));
    }
    assert!(KIT
        .document_schema(None, &format, false, Some("zz"))
        .is_err());
    assert!(KIT
        .document_schema(None, "no_such_format", false, None)
        .is_err());
    assert!(KIT
        .document_schema(Some("nope"), &format, false, None)
        .is_err());
    // an unknown pack or format is named by its key and never quoted
    for (pack, fmt, key) in [
        (Some("ZQXPACK"), format.as_str(), "pack:"),
        (None, "ZQXFORMAT", "format:"),
    ] {
        let e = KIT.document_schema(pack, fmt, false, None).unwrap_err();
        let (shown, debug) = (e.to_string(), format!("{e:?}"));
        assert!(shown.contains(key), "{shown}");
        assert!(!shown.contains("ZQX") && !debug.contains("ZQX"), "{shown}");
    }
    let e = KIT
        .document_schema(None, &format, false, Some("ZQXLAYOUT"))
        .unwrap_err();
    assert!(!e.to_string().contains("ZQX"), "{e}");
    // merging keeps the keys that every layout requires and takes the larger array limit
    let a = json!({"type": "object", "properties": {"k": {"type": "array", "items": {"type": "integer"}, "maxItems": 2}, "o": {}}, "required": ["k", "o"], "additionalProperties": false});
    let b = json!({"type": "object", "properties": {"k": {"type": "array", "items": {"type": "integer"}, "maxItems": 5}}, "required": ["k"], "additionalProperties": false});
    let m = merge_schema(&a, &b);
    assert_eq!(m["required"], json!(["k"]));
    assert_eq!(m["properties"]["k"]["maxItems"], 5);
    assert!(m["properties"].get("o").is_some());
    assert_eq!(
        merge_schema(&json!({"enum": ["a"]}), &json!({"enum": ["a", "b"]})),
        json!({"enum": ["a", "b"]})
    );
}

fn demo_image_format() -> String {
    demo_spec().formats[0].key.clone()
}

#[test]
fn the_schema_is_the_same_every_time_and_uses_only_evaluated_keywords() {
    let format = demo_image_format();
    for lossless in [false, true] {
        let a = KIT.document_schema(None, &format, lossless, None).unwrap();
        let b = KIT.document_schema(None, &format, lossless, None).unwrap();
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
        assert_eq!(a["$schema"], "https://json-schema.org/draft/2020-12/schema");
        assert_eq!(unevaluated_keywords(&a), Vec::<String>::new());
        assert!(!serde_json::to_string(&a).unwrap().contains("\"$ref\""));
    }
    // the plain schema refuses the lossless keys, the lossless one accepts them
    let plain = KIT.document_schema(None, &format, false, None).unwrap();
    let lossless = KIT.document_schema(None, &format, true, None).unwrap();
    assert!(plain["properties"].get("unknown_hex").is_none());
    assert!(lossless["properties"].get("unknown_hex").is_some());
    // the checker itself finds a keyword that the evaluator does not know
    assert_eq!(
        unevaluated_keywords(&json!({"type": "object", "properties": {"a": {"multipleOf": 3}}})),
        ["multipleOf"]
    );
}

/// The smallest value that the schema accepts: the required keys, the first alternative, the lower bound.
fn sample(schema: &Value) -> Value {
    if let Some(c) = schema.get("const") {
        return c.clone();
    }
    if let Some(e) = schema.get("enum").and_then(Value::as_array) {
        return e[0].clone();
    }
    if let Some(a) = schema.get("anyOf").and_then(Value::as_array) {
        return sample(&a[0]);
    }
    match schema["type"].as_str() {
        Some("object") => {
            let mut m = serde_json::Map::new();
            for k in schema["required"].as_array().into_iter().flatten() {
                let k = k.as_str().unwrap();
                m.insert(k.to_owned(), sample(&schema["properties"][k]));
            }
            Value::Object(m)
        }
        Some("array") => json!([]),
        Some("integer") | Some("number") => schema.get("minimum").cloned().unwrap_or(json!(0)),
        Some("boolean") => json!(false),
        Some("null") => Value::Null,
        _ => json!(""),
    }
}

#[test]
fn a_violation_names_path_and_keyword_and_never_a_value() {
    let format = demo_image_format();
    // the demo format has sections of its own: a document is made from the schema, with the required keys only
    let doc = sample(
        &KIT.document_schema(None, &format, false, Some("image"))
            .unwrap(),
    );
    let ok = KIT
        .validate_document(&doc, &ValidateOptions::default())
        .unwrap();
    assert_eq!(ok["valid"], true, "{}", ok["violations"]);
    assert_eq!(ok["violations"], json!([]));
    // an unknown property, a wrong type: one violation each, sorted by path
    let mut bad = doc.clone();
    bad["surplus-key"] = json!("surplus-secret-value");
    bad["radio"] = json!(12345678);
    let r = KIT
        .validate_document(&bad, &ValidateOptions::default())
        .unwrap();
    let got: Vec<(String, String)> = r["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| {
            (
                v["path"].as_str().unwrap().to_owned(),
                v["keyword"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            ("/radio".to_owned(), "type".to_owned()),
            ("/surplus-key".to_owned(), "additionalProperties".to_owned())
        ]
    );
    let text = r.to_string();
    assert!(!text.contains("surplus-secret-value") && !text.contains("12345678"));
    // a missing required key is named at its parent
    let mut missing = doc.clone();
    missing.as_object_mut().unwrap().remove("pack");
    let r = KIT
        .validate_document(&missing, &ValidateOptions::default())
        .unwrap();
    assert_eq!(r["violations"][0]["path"], "");
    assert_eq!(r["violations"][0]["keyword"], "required");
    // the errors: a document without a format, an unknown format or pack
    let mut no_format = doc.clone();
    no_format.as_object_mut().unwrap().remove("source");
    assert!(matches!(
        KIT.validate_document(&no_format, &ValidateOptions::default()),
        Err(rigpack_spec::Error::Document(_))
    ));
    let named = ValidateOptions {
        format: Some(format.clone()),
        ..ValidateOptions::default()
    };
    assert_eq!(
        KIT.validate_document(&no_format, &named).unwrap()["valid"],
        false
    );
    let unknown = ValidateOptions {
        format: Some("no_such".into()),
        ..ValidateOptions::default()
    };
    assert!(matches!(
        KIT.validate_document(&doc, &unknown),
        Err(rigpack_spec::Error::Request(_))
    ));
    let pack = ValidateOptions {
        pack: Some("nope".into()),
        ..ValidateOptions::default()
    };
    assert!(matches!(
        KIT.validate_document(&doc, &pack),
        Err(rigpack_spec::Error::Request(_))
    ));
    // more violations than the cap are cut and flagged
    let mut many = doc.clone();
    for i in 0..(MAX_VIOLATIONS + 5) {
        many[format!("extra{i:04}")] = json!(i);
    }
    let r = KIT
        .validate_document(&many, &ValidateOptions::default())
        .unwrap();
    assert_eq!(r["violations"].as_array().unwrap().len(), MAX_VIOLATIONS);
    assert_eq!(r["truncated"], true);
}

#[test]
fn an_opaque_record_field_has_no_property_in_the_document_schema() {
    for lossless in [false, true] {
        let ctx = SchemaCtx {
            spec: crate::testkit::opaque_spec(true),
            types: FieldTypes::NONE,
            pack: "toy",
            lossless,
        };
        let schema = record_obj(&ctx, "toy.head").unwrap().schema();
        let props = schema["properties"].as_object().unwrap();
        assert!(props.contains_key("magic"), "{schema}");
        assert!(!props.contains_key("blob"), "{schema}");
        assert!(!props.keys().any(|k| k.contains("blob")), "{schema}");
    }
}

#[test]
fn a_field_with_an_unset_value_accepts_a_number_inside_the_range_or_exactly_that_value() {
    let f = field(json!({"range": {"min": 1, "max": 9}, "unset_value": 0}));
    assert!(accepts(&f, json!(0)) && accepts(&f, json!(5)) && accepts(&f, json!(9)));
    assert!(!accepts(&f, json!(10)) && !accepts(&f, json!(-1)) && !accepts(&f, json!("0")));
    // a field without the property keeps today's schema
    let plain = field(json!({"range": {"min": 1, "max": 9}}));
    assert_eq!(
        field_value(&ctx(false), &plain).unwrap(),
        json!({"type": "integer", "minimum": 1.0, "maximum": 9.0})
    );
    assert!(!accepts(&plain, json!(0)));
    // a counted field: each element
    let counted =
        field(json!({"size": 3, "count": 3, "range": {"min": 1, "max": 9}, "unset_value": 0}));
    assert!(accepts(&counted, json!([0, 5, 9])) && !accepts(&counted, json!([0, 5, 10])));
}
