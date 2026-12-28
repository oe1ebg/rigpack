//! No error of a build from a document quotes a value of the document (SPEC R20.10): the error names the key path
//! with the list entry, the reason and the sizes, never the value. Each test plants a distinct marker in one value,
//! builds, and searches the text and the debug form of the error for the marker.

use serde_json::{json, Value};

use super::*;
use crate::field_type::FieldTypes;
use crate::secrets::{self, SecretsSource};
use crate::testkit::quote_spec;

const PLANT: &str = "ZQXMARK";

fn codec() -> Codec<'static> {
    Codec::new(quote_spec(), FieldTypes::NONE)
}

/// A document of `q.rec` that builds.
fn rec() -> Value {
    json!({"name": "ab", "title": "ab", "half": 1.5, "level": 7, "mode": "Low", "digits": 12, "bits": [0, 3],
        "raw": "0102", "small": 2, "pin": "1-2", "ver": "3.4", "zv": 20})
}

fn build(record: &str, doc: &Value) -> Result<Vec<u8>> {
    let size = quote_spec().record(record).unwrap().size;
    let mut buf = vec![0u8; size];
    codec().encode_record(record, doc, &mut buf, 0, EncodeOptions::STRICT)?;
    Ok(buf)
}

/// The error of the build of `doc` with `key` set to `value`; it must not hold the marker.
fn refused(key: &str, value: Value) -> String {
    let mut doc = rec();
    doc[key] = value;
    let e = build("q.rec", &doc).unwrap_err();
    let (shown, debug) = (e.to_string(), format!("{e:?}"));
    assert!(
        !shown.contains(PLANT) && !debug.contains(PLANT),
        "the error quotes the value: {shown}"
    );
    shown
}

#[test]
fn the_plain_document_builds() {
    assert_eq!(build("q.rec", &rec()).unwrap().len(), 23);
}

#[test]
fn every_value_refusal_names_the_key_and_the_reason_and_not_the_value() {
    let plant_num = 7_654_321;
    // (key, value, what the error says)
    let cases: Vec<(&str, Value, &str)> = vec![
        (
            "name",
            json!(format!("{PLANT}{PLANT}")),
            "longer than the field (4 bytes)",
        ),
        ("name", json!(format!("é{PLANT}")), "not printable ASCII"),
        (
            "title",
            json!(format!("{PLANT}{PLANT}")),
            "longer than the field (2 characters)",
        ),
        ("name", json!({"hex": PLANT}), "not hex"),
        ("name", json!(7), "expected text"),
        (
            "half",
            json!(1.25 + f64::from(plant_num)),
            "not a multiple of 0.5",
        ),
        ("level", json!(plant_num), "out of range"),
        ("level", json!(PLANT), "expected an integer"),
        ("mode", json!(PLANT), "not in enum q.mode"),
        (
            "digits",
            json!(plant_num),
            "more digits than 1 bytes of BCD",
        ),
        ("digits", json!(-plant_num), "negative"),
        ("bits", json!([plant_num]), "outside the 8 bits"),
        ("bits", json!([PLANT]), "not a bit number"),
        ("raw", json!(format!("{PLANT}{PLANT}")), "expected hex text"),
        ("raw", json!("0102030405"), "bytes, the field 2"),
        ("small", json!(plant_num), "does not fit the mask"),
        ("zv", json!(plant_num * 10 + 1), "not a multiple of 10"),
    ];
    for (key, value, says) in cases {
        let planted = value.to_string();
        let shown = refused(key, value);
        assert!(shown.contains(says), "{key}: {shown} lacks {says}");
        assert!(shown.contains(key) || shown.contains("q.rec"), "{shown}");
        for digits in ["7654321", "7654322", "76543211"] {
            assert!(
                !shown.contains(digits),
                "{key}: {shown} holds {digits} ({planted})"
            );
        }
    }
}

#[test]
fn a_list_entry_error_names_the_entry_and_the_field_size_never_the_name() {
    let doc = json!({"channels": [{"name": "ab"}, {"name": format!("{PLANT}{PLANT}")}]});
    let e = build("q.list", &doc).unwrap_err();
    let (shown, debug) = (e.to_string(), format!("{e:?}"));
    assert!(shown.contains("channels[1]"), "{shown}");
    assert!(shown.contains("name"), "{shown}");
    assert!(shown.contains("longer than the field (4 bytes)"), "{shown}");
    assert!(!shown.contains(PLANT) && !debug.contains(PLANT), "{shown}");
    // the first entry is named when it is the bad one
    let doc = json!({"channels": [{"name": format!("{PLANT}{PLANT}")}, {"name": "ab"}]});
    assert!(build("q.list", &doc)
        .unwrap_err()
        .to_string()
        .contains("channels[0]"));
}

#[test]
fn a_value_stored_in_parts_is_refused_without_a_part() {
    for (key, bad) in [
        ("ver", PLANT.to_string()),
        ("ver", format!("1.{PLANT}")),
        ("ver", format!("1.2.{PLANT}")),
        ("pin", PLANT.to_string()),
        ("pin", format!("1-{PLANT}")),
        ("pin", format!("1-2-{PLANT}")),
    ] {
        let shown = refused(key, json!(bad));
        assert!(shown.contains(key), "{shown}");
        assert!(shown.contains("part"), "{shown}");
    }
}

#[test]
fn a_secret_in_parts_that_is_refused_shows_no_part_of_it() {
    // the secret `pin` is two numbers; planted digits that do not fit one byte or are no numbers
    for planted in ["7654321-1", "1-7654321", "7654321", "1-2-7654321", "ab-cd"] {
        let mut doc = rec();
        doc["pin"] = json!(planted);
        let e = build("q.rec", &doc).unwrap_err();
        let (shown, debug) = (e.to_string(), format!("{e:?}"));
        for part in ["7654321", "ab", "cd"] {
            assert!(!shown.contains(part) && !debug.contains(part), "{shown}");
        }
        assert!(shown.contains("pin"), "{shown}");
    }
}

#[test]
fn an_import_with_a_secrets_document_refuses_without_a_planted_secret() {
    // a redacted marker at the secret `pin` that the secrets document fills with a planted value: refused, no value
    for planted in [
        json!("7654321-1"),
        json!("1-2-7654321"),
        json!(7_654_321),
        json!("ab-cd"),
    ] {
        let mut doc = rec();
        doc["pin"] = secrets::marker();
        let source = SecretsSource::Document(json!({"secrets": {"pin": planted}}));
        secrets::fill(&mut doc, &source).unwrap();
        let e = build("q.rec", &doc).unwrap_err();
        let (shown, debug) = (e.to_string(), format!("{e:?}"));
        for part in ["7654321", "ab", "cd"] {
            assert!(!shown.contains(part) && !debug.contains(part), "{shown}");
        }
    }
    // a marker at a field that is not secret, filled with a planted value
    for planted in [json!(PLANT), json!(7_654_321), json!([PLANT])] {
        let mut doc = rec();
        doc["level"] = secrets::marker();
        let source = SecretsSource::Document(json!({"secrets": {"level": planted}}));
        secrets::fill(&mut doc, &source).unwrap();
        let e = build("q.rec", &doc).unwrap_err();
        let (shown, debug) = (e.to_string(), format!("{e:?}"));
        assert!(
            !shown.contains(PLANT) && !shown.contains("7654321"),
            "{shown}"
        );
        assert!(
            !debug.contains(PLANT) && !debug.contains("7654321"),
            "{debug}"
        );
    }
    // a planted value that is valid builds as before
    let mut doc = rec();
    doc["level"] = secrets::marker();
    let source = SecretsSource::Document(json!({"secrets": {"level": 9}}));
    secrets::fill(&mut doc, &source).unwrap();
    assert_eq!(build("q.rec", &doc).unwrap()[9], 9);
}

#[test]
fn the_stored_copies_name_the_entry_and_not_the_region_text() {
    let mut buf = vec![0u8; 31];
    for (list, says) in [
        (
            json!([{"region": PLANT, "offset": 0, "hex": "00"}]),
            "unknown region",
        ),
        (
            json!([{"region": "q_file.rec", "offset": 9999, "hex": "00"}]),
            "outside the file",
        ),
        (
            json!([{"region": "q_file.rec", "offset": 0}]),
            "needs region",
        ),
    ] {
        let e =
            crate::format::copies::apply_kept(quote_spec(), &mut buf, 0, Some(&list)).unwrap_err();
        let (shown, debug) = (e.to_string(), format!("{e:?}"));
        assert!(
            shown.contains("stored_derived[0]") && shown.contains(says),
            "{shown}"
        );
        assert!(!shown.contains(PLANT) && !debug.contains(PLANT), "{shown}");
    }
}

#[test]
fn a_value_out_of_range_at_the_integer_conversion_names_the_field_and_not_the_number() {
    let f = quote_spec().field("q.rec.level").unwrap();
    let mut buf = [0u8; 4];
    let e = put_stored_at(f, &mut buf, 0, 7_654_321)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("q.rec.level") && e.contains("out of range for u8"),
        "{e}"
    );
    assert!(!e.contains("7654321"), "{e}");
    let e = put_stored_at(f, &mut buf, 0, -7_654_321)
        .unwrap_err()
        .to_string();
    assert!(!e.contains("7654321"), "{e}");
    // the masked field
    let m = quote_spec().field("q.rec.small").unwrap();
    let e = put_stored_at(m, &mut buf, 0, 7_654_321)
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("does not fit the mask") && !e.contains("7654321"),
        "{e}"
    );
}

#[test]
fn encode_entry_names_the_entry_of_a_section_and_not_the_name() {
    let mut buf = vec![0u8; 4];
    let bad = json!({"name": format!("{PLANT}{PLANT}")});
    let e = codec()
        .encode_entry(
            "q.ch",
            "channels",
            3,
            &bad,
            &mut buf,
            0,
            EncodeOptions::STRICT,
        )
        .unwrap_err();
    let (shown, debug) = (e.to_string(), format!("{e:?}"));
    assert!(shown.contains("channels[3].name"), "{shown}");
    assert!(shown.contains("longer than the field (4 bytes)"), "{shown}");
    assert!(!shown.contains(PLANT) && !debug.contains(PLANT), "{shown}");
    // an entry that builds is written as by encode_record
    codec()
        .encode_entry(
            "q.ch",
            "channels",
            3,
            &json!({"name": "ab"}),
            &mut buf,
            0,
            EncodeOptions::STRICT,
        )
        .unwrap();
    assert_eq!(&buf, b"ab  ");
}
