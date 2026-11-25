//! Unit tier of the binding's plain-data core (data-free): files are built here from zeros and a few made-up bytes.

use std::sync::OnceLock;

use rigpack_codec::Kit;
use rigpack_pack_toyclone::{container_sum, toyclone_spec, TOYCLONE};
use rigpack_pack_toypacket::TOYPACKET;
use serde_json::{json, Value};

use super::api::*;

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);
static OTHER: Kit = Kit::new(&[&TOYCLONE]);

fn ready() {
    set_kit(&KIT).unwrap();
}

/// An image of the toyclone pack, layout `a` (model TC1A): zero except for the magic, the model code and the firmware.
fn blank() -> Vec<u8> {
    let size = toyclone_spec()
        .format("tc_image")
        .unwrap()
        .layout("a")
        .unwrap()
        .size;
    let mut b = vec![0u8; size];
    b[..4].copy_from_slice(b"TCIM");
    b[4..8].copy_from_slice(b"TC1A");
    b[8..16].copy_from_slice(b"1.00    ");
    b
}

/// A container of layout `a` around `blank()`, with a good checksum.
fn container() -> Vec<u8> {
    let img = blank();
    let mut c = vec![
        0u8;
        toyclone_spec()
            .format("tc_container")
            .unwrap()
            .layout("a")
            .unwrap()
            .size
    ];
    c[..4].copy_from_slice(b"TOYC");
    c[4] = 1;
    c[6..10].copy_from_slice(b"TC1A");
    c[10..20].copy_from_slice(b"TCW 2.1.0 ");
    c[212..212 + img.len()].copy_from_slice(&img);
    fix_sum(&mut c);
    c
}

fn fix_sum(c: &mut [u8]) {
    let n = c.len() - 2;
    let sum = container_sum(c);
    c[n..].copy_from_slice(&sum.to_le_bytes());
}

#[test]
fn a_second_different_kit_is_refused_and_the_same_kit_is_not() {
    ready();
    ready();
    assert!(set_kit(&OTHER).unwrap_err().contains("another kit"));
}

#[test]
fn a_call_before_init_is_an_internal_error() {
    let empty = OnceLock::new();
    let e = kit_in(&empty).unwrap_err();
    assert_eq!(e.kind, "internal");
    assert!(set_in(&empty, &KIT).is_ok());
    assert!(kit_in(&empty).is_ok());
}

#[test]
fn detect_check_info_and_regions_read_a_file() {
    ready();
    let a = blank();
    let d = detect(&a).unwrap();
    assert_eq!(d["pack"], "toyclone");
    assert_eq!(d["model"], "TC1A");
    let report = check(&a, false).unwrap();
    assert_eq!(report["ok"], true);
    assert!(info(&a).unwrap().is_object());
    let regions = regions(&a).unwrap();
    assert!(!regions.as_array().unwrap().is_empty());
}

#[test]
fn strict_check_is_ok_only_without_findings() {
    ready();
    let mut c = blank();
    c[24] |= 1; // used slot 0 whose name field is zero ...
    c[98 + 8..98 + 16].copy_from_slice(b"<empty>\xff"); // ... and holds the placeholder name: one finding
    let normal = check(&c, false).unwrap();
    let strict = check(&c, true).unwrap();
    assert_eq!(normal["findings"].as_array().unwrap().len(), 1);
    assert_eq!(strict["ok"], false);
    assert_eq!(check(&blank(), true).unwrap()["ok"], true);
}

#[test]
fn the_errors_of_the_core_are_mapped_to_kinds() {
    ready();
    assert_eq!(detect(&[]).unwrap_err().kind, "unknown_format");
    let mut a = blank();
    a[98..102].copy_from_slice(&[0xFF; 4]);
    let e = export(&a, false).unwrap_err();
    assert_eq!(
        (e.kind, e.offset, e.region.as_deref()),
        ("parse", Some(98), Some("tc_image.channels"))
    );
    assert_eq!(
        build(&json!({"radio": "x"}), None, None, false)
            .unwrap_err()
            .kind,
        "document"
    );
    assert_eq!(
        dump(&blank(), "no_such_region", false).unwrap_err().kind,
        "request"
    );
    assert_eq!(
        dump(&blank(), "no_such_region", true).unwrap_err().kind,
        "request"
    );
    let e = from_yaml("a: [").unwrap_err();
    assert!(["json", "document", "request"].contains(&e.kind), "{e:?}");
    // the remaining kinds of the table
    for (err, kind) in [
        (rigpack_spec::Error::Spec("s".into()), "spec"),
        (rigpack_spec::Error::Document("d".into()), "document"),
        (rigpack_spec::Error::FieldType("f".into()), "field_type"),
        (rigpack_spec::Error::Unsupported("u"), "unsupported"),
        (rigpack_spec::Error::Request("r".into()), "request"),
        (
            rigpack_spec::Error::Json(serde_json::from_str::<Value>("{").unwrap_err()),
            "json",
        ),
    ] {
        assert_eq!(BindError::from(err).kind, kind);
    }
    assert_eq!(BindError::request("x").kind, "request");
}

#[test]
fn export_then_build_over_the_file_is_byte_identical() {
    ready();
    let a = blank();
    let tpl = Source::Bytes(a.clone());
    for lossless in [true, false] {
        let doc = export(&a, lossless).unwrap();
        let built = build(&doc, Some(&tpl), None, false).unwrap();
        assert_eq!(built.data, a, "lossless {lossless}");
        assert_eq!(built.facts["errors"], 0);
    }
}

#[test]
fn a_document_that_hides_a_secret_needs_a_template_file() {
    ready();
    let doc = export(&blank(), true).unwrap();
    // without a file the redacted secret cannot be built, as a bare document or as a template
    assert_eq!(build(&doc, None, None, true).unwrap_err().kind, "document");
    let as_template = Source::Document(doc.clone());
    assert_eq!(
        build(&doc, Some(&as_template), None, true)
            .unwrap_err()
            .kind,
        "document"
    );
}

#[test]
fn a_built_file_with_errors_is_refused_unless_forced() {
    ready();
    // a container whose embedded image has a non-zero byte in a reserved region (checksum fixed): the merge keeps it
    let mut c = container();
    c[1911] = 1;
    fix_sum(&mut c);
    let doc = export(&c, true).unwrap();
    let tpl = Source::Bytes(c.clone());
    let e = build(&doc, Some(&tpl), None, false).unwrap_err();
    assert_eq!(e.kind, "refused");
    assert!(e.message.contains("not returned"), "{}", e.message);
    let forced = build(&doc, Some(&tpl), None, true).unwrap();
    assert!(forced.facts["errors"].as_u64().unwrap() > 0);
    assert_eq!(forced.data, c);
}

#[test]
fn convert_needs_exactly_one_base() {
    ready();
    let src = Source::Bytes(container());
    let neither = convert(&src, "toyclone", "tc_image", &ConvertOptions::default());
    assert_eq!(neither.unwrap_err().kind, "request");
    let both = ConvertOptions {
        template: Some(Source::Bytes(blank())),
        model: Some("TC1A".into()),
        ..ConvertOptions::default()
    };
    assert_eq!(
        convert(&src, "toyclone", "tc_image", &both)
            .unwrap_err()
            .kind,
        "request"
    );
    let bad_params = ConvertOptions {
        model: Some("TC1A".into()),
        params: Some(json!([1])),
        ..ConvertOptions::default()
    };
    assert_eq!(
        convert(&src, "toyclone", "tc_image", &bad_params)
            .unwrap_err()
            .kind,
        "request"
    );
}

#[test]
fn convert_builds_over_a_template_or_the_defaults_of_a_model() {
    ready();
    let img = blank();
    let c = container();
    // container to image over the defaults of a model
    let by_model = ConvertOptions {
        model: Some("TC1A".into()),
        params: Some(json!({"model": "TC1A"})),
        ..ConvertOptions::default()
    };
    let m = convert(&Source::Bytes(c.clone()), "toyclone", "tc_image", &by_model).unwrap();
    assert_eq!(m.data.len(), img.len());
    assert_eq!(m.facts["format"], "tc_image");
    let null_params = ConvertOptions {
        params: Some(Value::Null),
        ..by_model.clone()
    };
    // a null `params` is no params (the model's defaults may then lack the parameter they need, which is not a type error)
    let r = convert(
        &Source::Bytes(c.clone()),
        "toyclone",
        "tc_image",
        &null_params,
    );
    assert!(r.is_ok() || !r.unwrap_err().message.contains("params must be"));
    // image to container over a template container
    let by_template = ConvertOptions {
        template: Some(Source::Bytes(c.clone())),
        ..ConvertOptions::default()
    };
    let t = convert(
        &Source::Bytes(img.clone()),
        "toyclone",
        "tc_container",
        &by_template,
    )
    .unwrap();
    assert_eq!(t.data.len(), c.len());
    // a template given as a document goes through the importer: the redacted secret has no file to come from
    let as_doc = ConvertOptions {
        template: Some(Source::Document(export(&c, true).unwrap())),
        ..ConvertOptions::default()
    };
    let e = convert(
        &Source::Bytes(img.clone()),
        "toyclone",
        "tc_container",
        &as_doc,
    )
    .unwrap_err();
    assert_eq!(e.kind, "document");
    // a document as the source goes through the importer as well
    let doc = Source::Document(export(&img, true).unwrap());
    let e = convert(&doc, "toyclone", "tc_image", &by_model).unwrap_err();
    assert_eq!(e.kind, "document");
}

#[test]
fn diff_and_dump_describe_files_and_regions() {
    ready();
    let a = blank();
    assert_eq!(diff(&a, &a).unwrap()["differs"], false);
    let mut b = a.clone();
    b[30] ^= 1;
    assert_eq!(diff(&a, &b).unwrap()["differs"], true);
    assert_eq!(diff(&a, &[]).unwrap_err().kind, "unknown_format");
    let keys: Vec<String> = regions(&a)
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["key"].as_str().unwrap().to_owned())
        .collect();
    assert!(!keys.is_empty());
    let raw = dump(&a, &keys[0], false).unwrap();
    assert!(raw.is_object());
    let any_decoded = keys.iter().any(|k| dump(&a, k, true).is_ok());
    assert!(any_decoded);
}

#[test]
fn yaml_goes_both_ways() {
    ready();
    let doc = export(&blank(), true).unwrap();
    let text = to_yaml(&doc);
    assert_eq!(from_yaml(&text).unwrap(), doc);
}
