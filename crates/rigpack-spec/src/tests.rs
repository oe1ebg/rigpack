//! Unit tests of the spec layer, against a small synthetic spec of a made-up radio "demo" built in the test.

use serde_json::{json, Value};

use crate::{Error, Spec};

pub(crate) fn marks(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

/// The dictionaries of the made-up radio, as JSON values (so that a test can change them).
pub(crate) fn demo() -> Vec<(&'static str, Value)> {
    let fields = json!({
        "schema_version": "1.0.0",
        "spec_version": "1.0.0",
        "formats": [marks(json!({
            "key": "demo_image", "name": "Demo image", "radio": "Demo",
            "layouts": [{"name": "image", "size": 16, "models": ["D1"]}, {"name": "big", "size": 32, "models": ["D2"]}]
        }))],
        "regions": [
            marks(json!({"key": "demo_image.head", "format": "demo_image", "layouts": ["image", "big"],
                "offset": 0, "size": 4, "kind": "structure", "name": "Head", "record": "demo.head"})),
            marks(json!({"key": "demo_image.body", "format": "demo_image", "layouts": ["image"],
                "offset": 4, "size": 12, "kind": "unknown", "name": "Body"})),
            marks(json!({"key": "demo_image.body_big", "format": "demo_image", "layouts": ["big"],
                "offset": 4, "size": 28, "kind": "unknown", "name": "Body"})),
        ],
        "records": [
            marks(json!({"key": "demo.head", "name": "Head", "size": 4})),
            marks(json!({"key": "demo.item", "name": "Item", "size": 2})),
        ],
        "fields": [
            marks(json!({"key": "demo.head.magic", "record": "demo.head", "offset": 0, "size": 2,
                "type": "u16be", "kind": "decoded", "doc_key": "magic", "enum": "demo.magic"})),
            marks(json!({"key": "demo.head.mode", "record": "demo.head", "offset": 2, "size": 1,
                "type": "bits", "mask": "0xF0", "kind": "decoded", "doc_key": "mode"})),
            marks(json!({"key": "demo.head.rest", "record": "demo.head", "offset": 2, "size": 1,
                "type": "bits", "mask": "0x0F", "kind": "unknown"})),
            marks(json!({"key": "demo.head.count", "record": "demo.head", "offset": 3, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "count"})),
            marks(json!({"key": "demo.item.v", "record": "demo.item", "offset": 0, "size": 2,
                "type": "u16le", "kind": "decoded", "doc_key": "v"})),
        ],
    });
    let enums = json!({
        "schema_version": "1.0.0",
        "spec_version": "1.0.0",
        "enums": [marks(json!({"key": "demo.magic", "name": "Magic", "values": [
            {"value": 1, "name": "ONE"}, {"value": 2, "name": "TWO"}], "raw_values": [9]}))],
    });
    let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Demo"]});
    vec![
        ("fields.json", fields),
        ("enums.json", enums),
        ("version.json", version),
    ]
}

fn leak(files: Vec<(&'static str, Value)>) -> &'static [(&'static str, &'static str)] {
    let v: Vec<(&'static str, &'static str)> = files
        .into_iter()
        .map(|(n, v)| (n, &*Box::leak(v.to_string().into_boxed_str())))
        .collect();
    Box::leak(v.into_boxed_slice())
}

pub(crate) fn build(files: Vec<(&'static str, Value)>) -> crate::Result<Spec> {
    Spec::new(leak(files))
}

pub(crate) fn with(
    mut files: Vec<(&'static str, Value)>,
    file: &str,
    f: impl FnOnce(&mut Value),
) -> Vec<(&'static str, Value)> {
    let slot = files.iter_mut().find(|(n, _)| *n == file).unwrap();
    f(&mut slot.1);
    files
}

pub(crate) fn err(r: crate::Result<Spec>) -> String {
    match r {
        Ok(_) => panic!("the spec was accepted"),
        Err(e) => {
            assert!(matches!(e, Error::Spec(_)), "{e:?}");
            e.to_string()
        }
    }
}

#[test]
fn a_valid_spec_loads_and_answers_lookups() {
    let s = build(demo()).expect("loads");
    assert_eq!(s.version, "1.0.0");
    assert_eq!(s.info.radios, ["Demo"]);
    assert_eq!(
        s.format("demo_image").unwrap().layout("big").unwrap().size,
        32
    );
    assert!(s.format("nope").is_none());
    assert_eq!(s.region("demo_image.head").unwrap().size, 4);
    assert!(s.region("nope").is_none());
    assert_eq!(s.record("demo.head").unwrap().size, 4);
    assert_eq!(s.field("demo.head.count").unwrap().offset, 3);
    assert_eq!(s.enumeration("demo.magic").unwrap().raw_values, [9]);
    assert!(s.check_rule("x").is_none());
    assert_eq!(s.regions_of("demo_image", "big").count(), 2);
    assert_eq!(s.fields_of("demo.head").count(), 4);
    assert_eq!(s.enum_code("demo.magic", "TWO"), Some(2));
    assert_eq!(s.enum_name("demo.magic", 1), Some("ONE"));
    assert_eq!(s.enum_name("demo.magic", 7), None);
    assert_eq!(s.enum_code("nope", "A"), None);
    assert!(s.dictionary("fields.json").unwrap().is_object());
    assert!(s.dictionary("nope.json").is_err());
    assert_eq!(s.dictionary_names().count(), 3);
    assert!(s.normalisation.is_null());
    assert!(s.normalisation_rule("x").is_none());
    assert_eq!(s.normalisation_rules_of_kind("x").count(), 0);
}

/// The made-up description of a clone stream (guesses, no real radio).
fn wire_facts() -> Value {
    json!({
        "evidence": "?",
        "source": ["capture"],
        "frames": [
            {"kind": "start", "first_byte": "a1", "size": 3},
            {"kind": "data", "first_byte": "b2",
             "length": {"offset": 1, "width": 1},
             "address": {"offset": 2, "width": 1, "order": "be", "meaning": "byte address in the image"},
             "payload_from": 3}
        ],
        "checksum": {"kind": "sum8", "covers": "all earlier bytes of the frame", "stored": "last byte"},
        "assembly": {"image_size": 16, "by": "address", "sent": [[0, 8], [12, 16]], "fill": "ff"}
    })
}

#[test]
fn clone_stream_facts_live_in_the_format_params() {
    let files = with(demo(), "fields.json", |v| {
        v["formats"][0]["params"] = json!({"wire": wire_facts()});
    });
    let s = build(files).expect("params.wire loads");
    let p = &s.format("demo_image").unwrap().params;
    assert_eq!(p["wire"], wire_facts());
    assert_eq!(p["wire"]["frames"][1]["first_byte"], "b2");
    assert_eq!(p["wire"]["checksum"]["kind"], "sum8");
    assert_eq!(p["wire"]["assembly"]["sent"], json!([[0, 8], [12, 16]]));

    let files = with(demo(), "fields.json", |v| {
        v["formats"][0]["wire"] = wire_facts();
    });
    let e = err(build(files));
    assert!(
        e.contains("fields.json")
            && e.contains("wire")
            && e.contains("the property is not allowed"),
        "{e}"
    );

    let s = build(demo()).unwrap();
    assert!(s.format("demo_image").unwrap().params.is_null());
}

#[test]
fn layouts_belong_to_models() {
    let s = build(demo()).unwrap();
    let f = s.format("demo_image").unwrap();
    fn names<'a>(f: &'a crate::FormatDef, m: &'a str) -> Vec<&'a str> {
        f.layouts_for_model(m).map(|l| l.name.as_str()).collect()
    }
    let names = |m: &str| {
        names(f, m)
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    assert_eq!(names("D1"), ["image"]);
    assert_eq!(names("D2"), ["big"]);
    assert!(names("D3").is_empty());
}

#[test]
fn fields_are_ordered_by_offset_and_wider_mask_first() {
    let s = build(demo()).unwrap();
    let keys: Vec<&str> = s
        .record_fields("demo.head")
        .iter()
        .map(|f| f.key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "demo.head.magic",
            "demo.head.mode",
            "demo.head.rest",
            "demo.head.count"
        ]
    );
    assert!(s.record_fields("nope").is_empty());
}

#[test]
fn the_residual_is_the_bits_no_decoded_field_covers() {
    let s = build(demo()).unwrap();
    // magic (2 bytes) and count are decoded, mode is the high nibble of byte 2, the low nibble is unknown
    assert_eq!(s.residual_mask("demo.head").unwrap(), [0, 0, 0x0F, 0]);
    assert_eq!(s.residual_mask("demo.item").unwrap(), [0, 0]);
    assert!(s.residual_mask("nope").is_none());
}

#[test]
fn unknown_field_types_are_listed_for_the_kit_to_refuse() {
    let s = build(with(demo(), "fields.json", |v| {
        v["fields"][4]["type"] = json!("x_custom");
        v["fields"][3]["type"] = json!("x_custom");
    }))
    .unwrap();
    let builtin = |t: &str| matches!(t, "u16be" | "u16le" | "bits" | "u8");
    assert_eq!(s.unknown_field_types(builtin), ["x_custom"]);
    assert!(s.unknown_field_types(|_| true).is_empty());
}

#[test]
fn a_dictionary_that_breaks_its_schema_is_refused() {
    let e = err(build(with(demo(), "fields.json", |v| {
        v["records"][0].as_object_mut().unwrap().remove("evidence");
    })));
    assert!(
        e.contains("fields.json does not follow fields.schema.json"),
        "{e}"
    );
    let e = err(build(with(demo(), "version.json", |v| {
        v["date"] = json!(5);
    })));
    assert!(e.contains("version.json"), "{e}");
}

#[test]
fn the_schema_version_must_be_the_kits() {
    let e = err(build(with(demo(), "enums.json", |v| {
        v["schema_version"] = json!("0.1.16")
    })));
    assert!(e.contains("not supported"), "{e}");
}

#[test]
fn required_files_and_versions() {
    let no_fields: Vec<_> = demo()
        .into_iter()
        .filter(|(n, _)| *n != "fields.json")
        .collect();
    assert!(err(build(no_fields)).contains("no fields.json"));
    let no_version: Vec<_> = demo()
        .into_iter()
        .filter(|(n, _)| *n != "version.json")
        .collect();
    assert!(err(build(no_version)).contains("no version.json"));
    let e = err(build(with(demo(), "version.json", |v| {
        v["spec_version"] = json!("2.0.0")
    })));
    assert!(e.contains("version.json says 2.0.0"), "{e}");
    let mut twice = demo();
    twice.push(("fields.json", json!({})));
    assert!(err(build(twice)).contains("listed twice"));
}

#[test]
fn files_of_the_pack_are_kept_raw_and_bad_json_is_refused() {
    let mut files = demo();
    files.push(("extra.json", json!({"anything": [1, 2]})));
    let s = build(files).unwrap();
    assert_eq!(s.dictionary("extra.json").unwrap()["anything"][1], 2);
    let bad: &'static [(&str, &str)] = Box::leak(Box::new([("fields.json", "{ not json")]));
    assert!(matches!(Spec::new(bad), Err(Error::Spec(m)) if m.starts_with("fields.json:")));
}

#[test]
fn optional_files_default_to_empty() {
    let mut files: Vec<_> = demo()
        .into_iter()
        .filter(|(n, _)| *n != "enums.json")
        .collect();
    files = with(files, "fields.json", |v| {
        v["fields"][0].as_object_mut().unwrap().remove("enum");
    });
    let s = build(files).unwrap();
    assert!(s.enums.is_empty() && s.undecoded.is_empty() && s.check_rules.is_empty());
}

#[test]
fn duplicate_keys_are_refused() {
    let e = err(build(with(demo(), "fields.json", |v| {
        let f = v["fields"][0].clone();
        v["fields"].as_array_mut().unwrap().push(f);
    })));
    assert!(
        e.contains("field \"demo.head.magic\" is defined twice"),
        "{e}"
    );
}

#[test]
fn references_must_resolve() {
    type Mutation = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Mutation)> = vec![
        (
            "unknown format",
            Box::new(|v| v["regions"][0]["format"] = json!("nope")),
        ),
        (
            "has no layout",
            Box::new(|v| v["regions"][0]["layouts"] = json!(["nope"])),
        ),
        (
            "unknown record",
            Box::new(|v| v["regions"][0]["record"] = json!("nope")),
        ),
        (
            "unknown parent",
            Box::new(|v| v["regions"][0]["parent"] = json!("nope")),
        ),
        (
            "copy_of",
            Box::new(|v| v["regions"][0]["copy_of"] = json!("nope")),
        ),
        (
            "copy_of",
            Box::new(|v| v["regions"][0]["copy_of"] = json!("demo_image.body")),
        ),
        (
            "unknown embedded",
            Box::new(|v| v["formats"][0]["embeds"] = json!("nope")),
        ),
        (
            "unknown record nope",
            Box::new(|v| v["fields"][0]["record"] = json!("nope")),
        ),
        (
            "unknown element",
            Box::new(|v| {
                v["fields"][0]["type"] = json!("record");
                v["fields"][0]["element"] = json!("nope");
            }),
        ),
        (
            "unknown enum",
            Box::new(|v| v["fields"][0]["enum"] = json!("nope")),
        ),
        (
            "without element",
            Box::new(|v| v["fields"][0]["type"] = json!("record")),
        ),
        (
            "union data on",
            Box::new(|v| {
                v["fields"][0]["union"] =
                    json!({"tag": "demo.head.count", "cases": [{"tag": 1, "record": "demo.item"}]});
            }),
        ),
        (
            "without union data",
            Box::new(|v| v["fields"][0]["type"] = json!("union")),
        ),
    ];
    for (want, f) in cases {
        let e = err(build(with(demo(), "fields.json", |v| f(v))));
        assert!(e.contains(want), "{want}: {e}");
    }
}

fn with_opaque(extra: Value) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |v| {
        v["records"].as_array_mut().unwrap().push(marks(
            json!({"key": "demo.blob", "name": "Blob", "size": 4}),
        ));
        let mut f = marks(
            json!({"key": "demo.blob.raw", "record": "demo.blob", "offset": 0,
            "size": 4, "type": "record", "kind": "unknown"}),
        );
        for (k, x) in extra.as_object().unwrap() {
            f[k] = x.clone();
        }
        v["fields"].as_array_mut().unwrap().push(f);
    })
}

#[test]
fn an_opaque_record_field_loads() {
    let s = build(with_opaque(json!({}))).expect("loads");
    assert!(s.field("demo.blob.raw").unwrap().element.is_none());
}

#[test]
fn an_opaque_record_field_refuses_modelled_options() {
    let cases = [
        ("doc_key", json!("raw")),
        ("count", json!(2)),
        ("count_from", json!("demo.head.count")),
        ("default", json!(0)),
        ("default_param", json!("p")),
        ("enum", json!("demo.magic")),
        ("mask", json!("0xFF")),
    ];
    for (name, value) in cases {
        let e = err(build(with_opaque(json!({ name: value }))));
        assert!(e.contains("demo.blob.raw"), "{name}: {e}");
        assert!(e.contains(name), "{name}: {e}");
    }
}

#[test]
fn union_fields_are_checked() {
    let union = |tag: &'static str, rec: &'static str, size: u64| {
        move |v: &mut Value| {
            v["fields"][0]["type"] = json!("union");
            v["fields"][0]["size"] = json!(size);
            v["fields"][0]["union"] = json!({"tag": tag, "cases": [{"tag": 1, "record": rec}]});
        }
    };
    build(with(
        demo(),
        "fields.json",
        union("demo.head.count", "demo.item", 2),
    ))
    .unwrap();
    let e = err(build(with(
        demo(),
        "fields.json",
        union("demo.item.v", "demo.item", 2),
    )));
    assert!(e.contains("not a field of the same record"), "{e}");
    let e = err(build(with(
        demo(),
        "fields.json",
        union("nope", "demo.item", 2),
    )));
    assert!(e.contains("not a field of the same record"), "{e}");
    let e = err(build(with(
        demo(),
        "fields.json",
        union("demo.head.count", "nope", 2),
    )));
    assert!(e.contains("unknown record nope"), "{e}");
    let e = err(build(with(
        demo(),
        "fields.json",
        union("demo.head.count", "demo.head", 2),
    )));
    assert!(e.contains("does not fit the union"), "{e}");
}

#[test]
fn a_field_must_lie_inside_its_record() {
    let e = err(build(with(demo(), "fields.json", |v| {
        v["fields"][3]["offset"] = json!(4)
    })));
    assert!(e.contains("ends at byte 5"), "{e}");
    // a variable record is exempt
    build(with(demo(), "fields.json", |v| {
        v["fields"][3]["offset"] = json!(4);
        v["records"][0]["variable"] = json!(true);
    }))
    .unwrap();
}

#[test]
fn a_bad_mask_is_refused() {
    // the schema allows only whole bytes of hex digits; a mask that parses badly cannot get through it
    let e = err(build(with(demo(), "fields.json", |v| {
        v["fields"][1]["mask"] = json!("0xZZ")
    })));
    assert!(e.contains("does not follow"), "{e}");
}

#[test]
fn regions_must_tile_every_fixed_layout() {
    let e = err(build(with(demo(), "fields.json", |v| {
        v["regions"][1]["offset"] = json!(5)
    })));
    assert!(e.contains("gap or overlap"), "{e}");
    let e = err(build(with(demo(), "fields.json", |v| {
        v["regions"][1]["size"] = json!(11)
    })));
    assert!(e.contains("the regions end at 15"), "{e}");
    let e = err(build(with(demo(), "fields.json", |v| {
        v["regions"] = json!([]);
    })));
    assert!(e.contains("has no regions"), "{e}");
}

#[test]
fn a_variable_layout_needs_no_regions_in_the_spec() {
    build(with(demo(), "fields.json", |v| {
        v["formats"][0]["layouts"][1]["variable"] = json!(true);
        v["regions"].as_array_mut().unwrap().pop();
    }))
    .unwrap();
}

#[test]
fn check_rules_and_normalisation_rules_are_read() {
    let mut files = demo();
    files.push((
        "check.json",
        json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "conventions": {"offset": "o", "region": "r", "order": "o", "severity": "s", "message": "m", "fatal": "f"},
            "codes": [marks(json!({"key": "structure", "severities": ["error"], "summary": "s", "doc": "d"}))],
            "rules": [marks(json!({"key": "demo_size", "code": "structure", "severity": "error", "formats": ["demo_image"],
                "input": "file", "fatal": true, "uses": [], "offset": "start", "doc": "d", "params": {"size": 16}}))],
        }),
    ));
    files.push((
        "normalisation.json",
        json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "rules": [marks(json!({"key": "name_len", "rule": "name", "params": {"max": 8}}))],
        }),
    ));
    let s = build(files).unwrap();
    let r = s.check_rule("demo_size").unwrap();
    assert!(r.fatal);
    assert_eq!(r.params["size"], 16);
    assert_eq!(s.check_codes[0].key, "structure");
    assert_eq!(
        s.normalisation_rule("name_len").unwrap()["params"]["max"],
        8
    );
    assert_eq!(s.normalisation_rules_of_kind("name").count(), 1);
    assert_eq!(s.normalisation_rules_of_kind("other").count(), 0);
}

#[test]
fn duplicate_check_rules_and_codes_are_refused() {
    let rule = marks(
        json!({"key": "r", "code": "structure", "severity": "error", "formats": ["demo_image"],
        "input": "file", "fatal": false, "uses": [], "offset": "start", "doc": "d"}),
    );
    let code =
        marks(json!({"key": "structure", "severities": ["error"], "summary": "s", "doc": "d"}));
    let mk = |codes: Vec<Value>, rules: Vec<Value>| {
        let mut files = demo();
        files.push((
            "check.json",
            json!({"schema_version": "1.0.0", "spec_version": "1.0.0",
                "conventions": {"offset": "o", "region": "r", "order": "o", "severity": "s", "message": "m", "fatal": "f"},
                "codes": codes, "rules": rules}),
        ));
        files
    };
    assert!(err(build(mk(
        vec![code.clone()],
        vec![rule.clone(), rule.clone()]
    )))
    .contains("check rule"));
    assert!(err(build(mk(vec![code.clone(), code], vec![rule]))).contains("check code"));
}

#[test]
fn undecoded_ranges_must_have_unique_keys() {
    let range = marks(
        json!({"key": "demo_image.tail", "format": "demo_image", "layouts": ["image"],
        "kind": "unknown", "seen": "zero", "field": "demo.head.rest"}),
    );
    let mk = |n: usize| {
        let mut files = demo();
        files.push(("undecoded.json", json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "ranges": vec![range.clone(); n]})));
        files
    };
    assert_eq!(build(mk(1)).unwrap().undecoded.len(), 1);
    assert!(err(build(mk(2))).contains("undecoded range"));
}

#[test]
fn models_have_a_status() {
    let files = with(demo(), "version.json", |v| {
        v["models"] = json!([
            {"code": "D1", "name": "First", "verified": true},
            {"code": "D2", "verified": false}
        ]);
    });
    let s = build(files).unwrap();
    use crate::ModelStatus::*;
    assert_eq!(s.model_status("D1"), Verified);
    assert_eq!(s.model_status("D2"), Unverified);
    assert_eq!(s.model_status("D3"), Unknown);
    assert_eq!(crate::ModelStatus::default(), Unknown);
    assert_eq!(s.info.models[0].name.as_deref(), Some("First"));
    // a pack without a model list knows no model
    assert_eq!(build(demo()).unwrap().model_status("D1"), Unknown);
}

#[test]
fn a_model_without_the_flag_is_refused() {
    let files = with(demo(), "version.json", |v| {
        v["models"] = json!([{"code": "D1"}]);
    });
    assert!(err(build(files)).contains("version.json"));
}

#[test]
fn count_from_and_empty_text_are_checked() {
    let add = |extra: Value| {
        with(demo(), "fields.json", |v| {
            v["fields"].as_array_mut().unwrap().push(marks(extra));
        })
    };
    // a counted byte field whose live count is in the (doc-key-less) count byte of the same record
    let mut f = demo();
    f = with(f, "fields.json", |v| {
        v["fields"][3].as_object_mut().unwrap().remove("doc_key");
    });
    let ok = with(f, "fields.json", |v| {
        v["records"][0]["size"] = json!(8);
        v["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.head.list", "record": "demo.head", "offset": 4, "size": 4, "count": 4,
            "type": "u8", "kind": "decoded", "doc_key": "list", "count_from": "demo.head.count"})));
    });
    let s = build(ok).unwrap();
    assert_eq!(
        s.field("demo.head.list").unwrap().count_from.as_deref(),
        Some("demo.head.count")
    );
    // the count field must have no doc_key (here it has one)
    let bad = add(
        json!({"key": "demo.item.w", "record": "demo.item", "offset": 0, "size": 1, "count": 1,
        "type": "u8", "kind": "decoded", "doc_key": "w", "count_from": "demo.head.count"}),
    );
    assert!(err(build(bad)).contains("count_from"));
    // not a counted field
    let bad = add(
        json!({"key": "demo.item.w", "record": "demo.item", "offset": 0, "size": 1,
        "type": "u8", "kind": "decoded", "doc_key": "w", "count_from": "demo.item.v"}),
    );
    assert!(err(build(bad)).contains("count_from"));
    // empty_text only on text
    let bad = add(
        json!({"key": "demo.item.t", "record": "demo.item", "offset": 0, "size": 1,
        "type": "u8", "kind": "decoded", "doc_key": "t", "empty_text": "-"}),
    );
    assert!(err(build(bad)).contains("empty_text"));
    let good = add(
        json!({"key": "demo.item.t", "record": "demo.item", "offset": 0, "size": 2,
        "type": "ascii", "kind": "decoded", "doc_key": "t", "empty_text": "--"}),
    );
    assert_eq!(
        build(good)
            .unwrap()
            .field("demo.item.t")
            .unwrap()
            .empty_text
            .as_deref(),
        Some("--")
    );
}

#[test]
fn doc_form_is_hex_or_b64z() {
    let ok = with(demo(), "fields.json", |v| {
        v["regions"][1]["doc_form"] = json!("b64z");
    });
    assert_eq!(
        build(ok)
            .unwrap()
            .region("demo_image.body")
            .unwrap()
            .doc_form
            .as_deref(),
        Some("b64z")
    );
    let bad = with(demo(), "fields.json", |v| {
        v["regions"][1]["doc_form"] = json!("base64");
    });
    assert!(err(build(bad)).contains("fields.json"));
}

fn with_volatile(ranges: Value) -> crate::Result<Spec> {
    build(with(demo(), "fields.json", |v| {
        v["regions"][1]["volatile"] = marks(json!({"ranges": ranges}));
    }))
}

fn range(offset: u64, size: u64, name: &str) -> Value {
    json!({"offset": offset, "size": size, "name": name})
}

#[test]
fn volatile_ranges_load_in_order_and_default_to_none() {
    let s = with_volatile(json!([range(0, 2, "a"), range(2, 3, "b")])).unwrap();
    let v = s
        .region("demo_image.body")
        .unwrap()
        .volatile
        .as_ref()
        .unwrap();
    assert_eq!(
        v.ranges,
        [
            crate::VolatileRange {
                offset: 0,
                size: 2,
                name: "a".into()
            },
            crate::VolatileRange {
                offset: 2,
                size: 3,
                name: "b".into()
            }
        ]
    );
    let plain = build(demo()).unwrap();
    assert!(plain.regions.iter().all(|r| r.volatile.is_none()));
}

#[test]
fn volatile_ranges_are_checked_at_load() {
    // (a) empty: refused by the schema or the loader, naming the file or the region.
    let e = err(with_volatile(json!([])));
    assert!(
        e.contains("demo_image.body") && e.contains("no ranges"),
        "{e}"
    );
    // (b) size 0, schema or loader.
    let e = err(with_volatile(json!([range(3, 0, "z")])));
    assert!(
        e.contains("demo_image.body") && e.contains("offset 3") && e.contains("\"z\""),
        "{e}"
    );
    // (c) past the end of the region (size 12).
    let e = err(with_volatile(json!([range(10, 3, "far")])));
    assert!(
        e.contains("demo_image.body") && e.contains("offset 10") && e.contains("far"),
        "{e}"
    );
    // a huge offset is refused and never panics.
    let e = err(with_volatile(json!([range(u64::MAX - 1, 4, "huge")])));
    assert!(e.contains("demo_image.body"), "{e}");
    // (e) not ascending.
    let e = err(with_volatile(json!([range(4, 1, "a"), range(2, 1, "b")])));
    assert!(
        e.contains("demo_image.body") && e.contains("offset 2") && e.contains("\"b\""),
        "{e}"
    );
    let e = err(with_volatile(json!([range(4, 1, "a"), range(4, 1, "b")])));
    assert!(e.contains("offset 4"), "{e}");
    // (f) overlap.
    let e = err(with_volatile(json!([range(2, 4, "a"), range(5, 1, "b")])));
    assert!(
        e.contains("demo_image.body") && e.contains("offset 5") && e.contains("overlaps"),
        "{e}"
    );
    // touching ranges are fine.
    assert!(with_volatile(json!([range(2, 4, "a"), range(6, 1, "b")])).is_ok());
}

#[test]
fn volatile_ranges_in_the_loader_name_region_and_offset() {
    // Direct check of the loader's own cases that the schema would not catch first.
    use crate::spec::Volatile;
    let s = build(demo()).unwrap();
    let mut r = s.region("demo_image.body").unwrap().clone();
    let mk = |ranges: Vec<crate::VolatileRange>| Volatile { ranges, doc: None };
    let g = |o, n| crate::VolatileRange {
        offset: o,
        size: n,
        name: "r".into(),
    };
    r.volatile = Some(mk(vec![]));
    let e = crate::spec::check_volatile(&r, r.volatile.as_ref().unwrap())
        .unwrap_err()
        .to_string();
    assert!(e.contains("demo_image.body"), "{e}");
    r.volatile = Some(mk(vec![g(7, 0)]));
    let e = crate::spec::check_volatile(&r, r.volatile.as_ref().unwrap())
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("demo_image.body") && e.contains("offset 7"),
        "{e}"
    );
    r.volatile = Some(mk(vec![g(usize::MAX - 1, 4)]));
    assert!(crate::spec::check_volatile(&r, r.volatile.as_ref().unwrap()).is_err());
    // (d) a variable-size region.
    r.size = 0;
    r.volatile = Some(mk(vec![g(1, 1)]));
    let e = crate::spec::check_volatile(&r, r.volatile.as_ref().unwrap())
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("demo_image.body") && e.contains("offset 1") && e.contains("variable"),
        "{e}"
    );
}

#[test]
fn volatile_schema_refuses_bad_shapes() {
    let bad = |f: &dyn Fn(&mut Value)| {
        let files = with(demo(), "fields.json", |v| {
            v["regions"][1]["volatile"] = marks(json!({"ranges": [range(0, 2, "a")]}));
            f(&mut v["regions"][1]["volatile"]);
        });
        let e = err(build(files));
        assert!(e.contains("fields.json"), "{e}");
    };
    bad(&|v| {
        v["ranges"][0]
            .as_object_mut()
            .unwrap()
            .remove("name")
            .map(|_| ())
            .unwrap()
    });
    bad(&|v| v["ranges"][0]["offset"] = json!(-1));
    bad(&|v| v["ranges"][0]["extra"] = json!(1));
    bad(&|v| v["extra"] = json!(1));
    bad(&|v| {
        v.as_object_mut().unwrap().remove("source");
    });
    bad(&|v| {
        v.as_object_mut().unwrap().remove("evidence");
    });
}

fn protocol_json() -> Value {
    let mark = json!({"evidence": "?", "source": ["capture"]});
    let with_mark = |mut v: Value| {
        v.as_object_mut()
            .unwrap()
            .extend(mark.as_object().unwrap().clone());
        v
    };
    json!({
        "schema_version": "1.0.0",
        "spec_version": "1.0.0",
        "transport": with_mark(json!({"rate": 9600, "data_bits": 8, "parity": "none", "stop_bits": 1, "inter_frame_ms": 0})),
        "framings": [with_mark(json!({"key": "line", "kind": "terminator", "terminator": "0a", "max_length": 16}))],
        "steps": [with_mark(json!({"key": "ident", "framing": "line", "timeout_ms": 100}))],
        "sequences": [with_mark(json!({"key": "read", "kind": "live_memory", "steps": ["ident"]}))]
    })
}

#[test]
fn a_protocol_dictionary_follows_its_schema_and_version() {
    let mut files = demo();
    files.push(("protocol.json", protocol_json()));
    let s = build(files.clone()).unwrap();
    assert!(s.dictionary("protocol.json").unwrap().is_object());

    let e = err(build(with(files.clone(), "protocol.json", |v| {
        v["read_allowlist"] = json!([]);
    })));
    assert!(
        e.contains("protocol.json does not follow protocol.schema.json"),
        "{e}"
    );
    let e = err(build(with(files.clone(), "protocol.json", |v| {
        v["framings"][0]["max_length"] = json!("long");
    })));
    assert!(e.contains("protocol.json"), "{e}");
    let e = err(build(with(files.clone(), "protocol.json", |v| {
        v["schema_version"] = json!("0.3.33");
    })));
    assert!(e.contains("not supported"), "{e}");
    let e = err(build(with(files, "protocol.json", |v| {
        v.as_object_mut().unwrap().remove("schema_version");
    })));
    assert!(e.contains("protocol.json"), "{e}");
}

// ---------------------------------------------------------------------------- checks ported from the Python tool

fn undecoded_with(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    let mut range = marks(
        json!({"key": "demo_image.tail", "format": "demo_image", "layouts": ["image"],
        "kind": "unknown", "seen": "zero", "field": "demo.head.rest", "regions": ["demo_image.head"], "offset": 0, "size": 2}),
    );
    edit(&mut range);
    let mut files = demo();
    files.push((
        "undecoded.json",
        json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "ranges": [range]}),
    ));
    files
}

#[test]
fn undecoded_ranges_must_resolve() {
    build(undecoded_with(|_| {})).expect("the base range loads");
    for (edit, needle) in [
        (
            (|r: &mut Value| r["format"] = json!("nope")) as fn(&mut Value),
            "range demo_image.tail: unknown format nope",
        ),
        (|r| r["layouts"] = json!(["huge"]), "has no layout huge"),
        (|r| r["regions"] = json!(["ghost"]), "unknown region ghost"),
        (|r| r["field"] = json!("ghost.f"), "unknown field ghost.f"),
        (|r| r["values_seen"] = json!(["00"]), "is not 2 bytes"),
    ] {
        let e = err(build(undecoded_with(edit)));
        assert!(e.contains("undecoded.json") && e.contains(needle), "{e}");
    }
}

#[test]
fn check_rules_must_name_known_formats() {
    let mk = |format: &str| {
        let mut files = demo();
        files.push((
            "check.json",
            json!({"schema_version": "1.0.0", "spec_version": "1.0.0",
                "conventions": {"offset": "o", "region": "r", "order": "o", "severity": "s", "message": "m", "fatal": "f"},
                "codes": [marks(json!({"key": "structure", "severities": ["error"], "summary": "s", "doc": "d"}))],
                "rules": [marks(json!({"key": "r1", "code": "structure", "severity": "error",
                    "formats": [format], "input": "file", "fatal": false, "uses": [], "offset": "x", "doc": "d"}))]}),
        ));
        files
    };
    build(mk("demo_image")).expect("a known format loads");
    let e = err(build(mk("nope")));
    assert!(
        e.contains("check.json: rule r1: unknown format nope"),
        "{e}"
    );
}

#[test]
fn every_dictionary_agrees_with_fields_on_spec_version() {
    let e = err(build(with(demo(), "enums.json", |v| {
        v["spec_version"] = json!("2.0.0")
    })));
    assert!(
        e.contains("enums.json: spec_version 2.0.0 differs from fields.json (1.0.0)"),
        "{e}"
    );
}

#[test]
fn model_codes_are_unique() {
    let e = err(build(with(demo(), "version.json", |v| {
        v["models"] = json!([
            {"code": "D1", "verified": true},
            {"code": "D1", "verified": false}
        ]);
    })));
    assert!(e.contains("version.json: model") && e.contains("D1"), "{e}");
}

#[test]
fn layout_models_must_be_listed_when_the_pack_lists_models() {
    let listing = |codes: &[&str]| {
        with(demo(), "version.json", |v| {
            v["models"] = json!(codes
                .iter()
                .map(|c| json!({"code": c, "verified": true}))
                .collect::<Vec<_>>());
        })
    };
    assert!(build(listing(&["D1", "D2"])).is_ok());
    let e = err(build(listing(&["D1"])));
    assert!(
        e.contains("layout big of demo_image names model D2, which version.json does not list"),
        "{e}"
    );
}

// ---------------------------------------------------------------------------------------------- tables, references,
// derived values (schema 0.1.5)

/// The demo spec with a table, a reference and a derived value (`items` of record `demo.item`).
fn with_rules() -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.0.0");
        f["tables"] = json!([marks(json!({
            "key": "demo.items", "path": "items", "record": "demo.item", "identity": "position", "min_live": 1,
            "sort": {"key": "v", "direction": "asc"}
        }))]);
        f["references"] = json!([marks(json!({
            "key": "demo.r_count", "field": "demo.head.count", "path": "head.count", "table": "demo.items",
            "none": [255], "on_delete": "clear"
        }))]);
        f["derived"] = json!([marks(json!({
            "key": "demo.d_mode", "kind": "count", "field": "demo.head.mode", "target": "head.mode",
            "of_table": "demo.items"
        }))]);
    })
}

fn rules_err(f: impl FnOnce(&mut Value)) -> String {
    err(build(with(with_rules(), "fields.json", f)))
}

#[test]
fn tables_references_and_derived_values_load_into_typed_values() {
    let s = build(with_rules()).expect("loads");
    assert_eq!(s.tables.len() + s.references.len() + s.derived.len(), 3);
    let t = s.table("demo.items").unwrap();
    assert_eq!(t.identity, crate::Identity::Position);
    assert_eq!(t.min_live, Some(1));
    let r = s.reference("demo.r_count").unwrap();
    assert_eq!(
        (r.on_delete, r.on_move),
        (crate::OnDelete::Clear, crate::OnMove::Follow)
    );
    assert_eq!(s.derived[0].kind, crate::DerivedKind::Count);
    assert!(s.table("nope").is_none() && s.reference("nope").is_none());
    // a spec without the sections loads as before
    let plain = build(demo()).unwrap();
    assert!(plain.tables.is_empty() && plain.references.is_empty() && plain.derived.is_empty());
}

#[test]
fn a_slot_table_an_id_table_and_every_policy_load() {
    let s = build(with(with_rules(), "fields.json", |f| {
        f["tables"][0].as_object_mut().unwrap().remove("sort");
        f["tables"][0]["identity"] = json!("id");
        f["tables"][0]["id_field"] = json!("demo.item.v");
        f["references"][0]["on_delete"] = json!("fallback");
        f["references"][0]["fallback"] = json!(0);
    }))
    .expect("an id table with a fallback loads");
    assert_eq!(
        s.table("demo.items").unwrap().id_field.as_deref(),
        Some("demo.item.v")
    );
}

/// The `id_key` of a table (schema 1.5.0, ADR 0059): one of `id_field` and `id_key`, and each inconsistent form is
/// refused with the table and the property.
#[test]
fn an_id_key_loads_and_each_inconsistent_form_is_refused_by_table_and_property() {
    let id_key = json!({"key": "slot", "min": 1, "max": 6});
    let load = |version: &str, table: Value| {
        build(with(with_rules(), "fields.json", |f| {
            f["schema_version"] = json!(version);
            let t = f["tables"][0].as_object_mut().unwrap();
            t.remove("sort");
            t.extend(table.as_object().unwrap().clone());
        }))
    };
    let ok = load(
        "1.5.0",
        json!({"identity": "id", "id_key": id_key, "sort": {"key": "slot", "direction": "asc"}}),
    )
    .expect("an id_key table with a sort by its key loads");
    let k = ok.table("demo.items").unwrap().id_key.clone().unwrap();
    assert_eq!((k.key.as_str(), k.min, k.max, k.size()), ("slot", 1, 6, 6));
    assert_eq!(k.numbers().collect::<Vec<_>>(), [1, 2, 3, 4, 5, 6]);
    // the size saturates for a range that no count holds: no panic, no wrap
    let wide = |min, max| crate::IdKey {
        key: "slot".into(),
        min,
        max,
    };
    assert_eq!(
        wide(0, i64::MAX).size(),
        usize::try_from(1u64 << 63).unwrap_or(usize::MAX)
    );
    assert_eq!(wide(0, 0).size(), 1);
    assert!(wide(0, i64::MAX).size() > 0);
    // the identities of the older forms load as before
    load("1.0.0", json!({})).unwrap();
    load(
        "1.4.0",
        json!({"identity": "id", "id_field": "demo.item.v"}),
    )
    .unwrap();
    let cases = [
        (
            json!({"identity": "id", "id_field": "demo.item.v", "id_key": id_key}),
            "id_field and id_key",
        ),
        (json!({"identity": "id"}), "needs id_field or id_key"),
        (json!({"id_key": id_key}), "id_key is only for identity id"),
        (
            json!({"identity": "slot", "live": "live", "id_key": id_key}),
            "id_key is only for identity id",
        ),
        (
            json!({"identity": "id", "id_key": {"key": "slot", "min": 7, "max": 6}}),
            "id_key min is above max",
        ),
        (
            json!({"identity": "id", "id_key": {"key": "slot", "min": -1, "max": 6}}),
            "id_key min is negative",
        ),
        (
            json!({"identity": "id", "id_key": {"key": "", "min": 1, "max": 6}}),
            "id_key key is empty",
        ),
        (
            json!({"identity": "id", "id_key": {"key": "a.b", "min": 1, "max": 6}}),
            "id_key key has a dot",
        ),
        (
            json!({"identity": "id", "id_key": {"key": "index", "min": 1, "max": 6}}),
            "id_key key is index",
        ),
        (
            json!({"identity": "id", "id_key": {"key": "v", "min": 1, "max": 6}}),
            "id_key key is the doc_key of a field",
        ),
        (
            json!({"identity": "id", "id_key": id_key, "capacity": 6}),
            "id_key takes no capacity",
        ),
    ];
    for (table, text) in cases {
        let e = err(load("1.5.0", table.clone()));
        assert!(
            e.contains("table demo.items") && e.contains(text),
            "{table}: {e}"
        );
    }
    let e = err(load("1.4.0", json!({"identity": "id", "id_key": id_key})));
    assert!(e.contains("id_key") && e.contains("1.5.0"), "{e}");
}

/// An `id_key` whose key is the doc_key of a field of an inline sub-record (one without a doc_key of its own, at any
/// depth) is refused: that field lands on the level of the entry. A sub-record with its own doc_key still loads.
#[test]
fn an_id_key_equal_to_a_doc_key_of_an_inline_sub_record_is_refused() {
    // `outer_doc_key`: the doc_key of the field that holds `demo.mid` in the table record (None: inline);
    // `mid_doc_key`: the same for `demo.inner` in `demo.mid`.
    let load = |outer_doc_key: Option<&str>, mid_doc_key: Option<&str>| {
        build(with(with_rules(), "fields.json", |f| {
            f["schema_version"] = json!("1.5.0");
            let t = f["tables"][0].as_object_mut().unwrap();
            t.remove("sort");
            t.insert("identity".into(), json!("id"));
            t.insert("id_key".into(), json!({"key": "slot", "min": 1, "max": 6}));
            f["records"][1]["size"] = json!(4);
            f["records"].as_array_mut().unwrap().extend([
                marks(json!({"key": "demo.mid", "name": "Mid", "size": 2})),
                marks(json!({"key": "demo.inner", "name": "Inner", "size": 1})),
            ]);
            let sub = |key: &str,
                       record: &str,
                       offset: u32,
                       size: u32,
                       element: &str,
                       dk: Option<&str>| {
                let mut v = marks(json!({"key": key, "record": record, "offset": offset,
                    "size": size, "type": "record", "element": element, "kind": "decoded"}));
                if let Some(dk) = dk {
                    v["doc_key"] = json!(dk);
                }
                v
            };
            let fields = f["fields"].as_array_mut().unwrap();
            fields.push(sub(
                "demo.item.mid",
                "demo.item",
                2,
                2,
                "demo.mid",
                outer_doc_key,
            ));
            fields.push(sub(
                "demo.mid.inner",
                "demo.mid",
                0,
                1,
                "demo.inner",
                mid_doc_key,
            ));
            fields.push(marks(
                json!({"key": "demo.inner.s", "record": "demo.inner", "offset": 0,
                "size": 1, "type": "u8", "kind": "decoded", "doc_key": "slot"}),
            ));
        }))
    };
    // two levels of inlining: the field lands on the level of the entry
    let e = err(load(None, None));
    assert!(
        e.contains("table demo.items")
            && e.contains("id_key")
            && e.contains("slot")
            && e.contains("demo.inner.s"),
        "{e}"
    );
    // a doc_key on either sub-record field keeps the field inside a named sub-record
    load(None, Some("in")).expect("an inner sub-record with its own doc_key loads");
    load(Some("m"), None).expect("a sub-record with its own doc_key loads");
}

// ------------------------------------------------------------------------------------ defaults, fill, conversion

fn conversion(rule: Value) -> Value {
    json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "rules": [rule]})
}

fn rule() -> Value {
    json!({"key": "from_other", "source": {"pack": "other", "format": "o_image"}, "target": "demo_image",
        "fields": [{"from": "head.count", "to": "demo.head.count", "to_path": "count"}]})
}

fn with_conversion(rule: Value) -> Vec<(&'static str, Value)> {
    let mut files = demo();
    files.push(("conversion.json", conversion(rule)));
    files
}

#[test]
fn defaults_fill_and_build_from_defaults_load() {
    let files = with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.0.0");
        f["formats"][0]["build_from_defaults"] = json!(true);
        f["regions"][1]["fill"] = json!("0x5a");
        f["fields"][3]["default"] = json!(4);
        f["fields"][0]["default"] = json!(null);
        f["fields"][1]["default_param"] = json!("mode_param");
    });
    let spec = build(files).unwrap();
    assert!(spec.format("demo_image").unwrap().build_from_defaults);
    assert_eq!(spec.region_fill("demo_image.body"), Some((0x5A, "0x5a")));
    assert_eq!(spec.region_fill("demo_image.head"), None);
    assert_eq!(
        spec.field("demo.head.count").unwrap().default,
        Some(json!(4))
    );
    assert_eq!(
        spec.field("demo.head.magic").unwrap().default,
        Some(Value::Null)
    );
    assert_eq!(
        spec.field("demo.head.mode")
            .unwrap()
            .default_param
            .as_deref(),
        Some("mode_param")
    );
    assert!(
        !build(demo())
            .unwrap()
            .format("demo_image")
            .unwrap()
            .build_from_defaults
    );
}

#[test]
fn every_rule_of_the_edit_sections_is_checked_and_the_refusal_names_the_key() {
    type Mutation = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, Mutation, &str)> = vec![
        (
            "demo.items",
            Box::new(|f| f["references"][0]["key"] = json!("demo.items")),
            "defined twice",
        ),
        (
            "demo.items",
            Box::new(|f| f["tables"][0]["record"] = json!("demo.nope")),
            "unknown record",
        ),
        (
            "demo.items",
            Box::new(|f| f["tables"][0]["identity"] = json!("id")),
            "needs id_field",
        ),
        (
            "demo.items",
            Box::new(|f| {
                f["tables"][0]["identity"] = json!("id");
                f["tables"][0]["id_field"] = json!("demo.head.magic");
            }),
            "not an integer field of the record",
        ),
        (
            "demo.items",
            Box::new(|f| f["tables"][0]["identity"] = json!("slot")),
            "needs a live bitmap path",
        ),
        (
            "demo.items",
            Box::new(|f| f["tables"][0]["live"] = json!("a.b")),
            "only for identity slot",
        ),
        (
            "demo.items",
            Box::new(|f| f["tables"][0]["sort"]["key"] = json!("nope")),
            "sort key nope",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["field"] = json!("demo.nope")),
            "unknown field",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["path"] = json!("head.other")),
            "last segment of path",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["table"] = json!("demo.nope")),
            "unknown table",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["none"] = json!([300])),
            "does not fit the field",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["keep"] = json!([-1])),
            "does not fit the field",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["on_delete"] = json!("drop")),
            "drop needs a counted list or a bitmap",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["on_delete"] = json!("gap")),
            "gap needs a list and a none value",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["none"] = json!([])),
            "clear needs a none value",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["on_delete"] = json!("fallback")),
            "fallback needs a fallback target",
        ),
        (
            "demo.r_count",
            Box::new(|f| f["references"][0]["fallback"] = json!(1)),
            "only for on_delete fallback",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["field"] = json!("demo.head.count")),
            "also a reference field",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["field"] = json!("demo.nope")),
            "unknown field",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["target"] = json!("head.other")),
            "last segment of target",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["of_table"] = json!("demo.nope")),
            "unknown table",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["of"] = json!("a.b")),
            "exactly one of of_table and of",
        ),
        (
            "demo.d_mode",
            Box::new(|f| {
                f["derived"][0]["kind"] = json!("compare");
                f["derived"][0]["left"] = json!("a");
            }),
            "exactly one of right and constant",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["kind"] = json!("copy")),
            "from is missing",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["kind"] = json!("member_at")),
            "list is missing",
        ),
        (
            "demo.d_mode",
            Box::new(|f| f["derived"][0]["kind"] = json!("referenced")),
            "needs a reference",
        ),
        (
            "demo.d_mode",
            Box::new(|f| {
                f["derived"][0]["kind"] = json!("class_bitmap");
                f["derived"][0]["value"] = json!("items.*.v");
                f["derived"][0]["classes"] =
                    json!([{"field": "demo.head.mode", "path": "a", "min": 5, "max": 1}]);
            }),
            "min is above max",
        ),
    ];
    for (key, mutate, what) in cases {
        let m = rules_err(|f| mutate(f));
        assert!(m.contains(key), "{key}: {m}");
        assert!(m.contains(what), "{what}: {m}");
    }
}

/// A reference path ends with the whole doc_key of a settings field (ADR 0057), but a field of a table record keeps
/// the rule of the last segment: its prefixed doc_key is no path end.
#[test]
fn the_settings_prefix_counts_for_a_settings_field_only() {
    // a settings field: the prefixed and the bare doc_key give the same result
    for key in ["settings.count", "count"] {
        let files = with(with_rules(), "fields.json", |f| {
            f["fields"][3]["doc_key"] = json!(key);
            f["references"][0]["path"] = json!("settings.count");
        });
        assert!(build(files).is_ok(), "{key}");
    }
    // a field of a table record: the full doc_key is not the last segment of the path
    let table_row = |key: &str, path: &str| {
        err(build(with(with_rules(), "fields.json", |f| {
            f["fields"][4]["doc_key"] = json!(key);
            f["tables"][0]["sort"]["key"] = json!(key);
            f["references"][0] = marks(json!({
                "key": "demo.r_count", "field": "demo.item.v", "path": path, "table": "demo.items",
                "none": [255], "on_delete": "clear"}));
        })))
    };
    let e = table_row("settings.v", "items.*.settings.v");
    assert!(e.contains("last segment of path"), "{e}");
}

#[test]
fn a_field_with_a_default_and_a_default_param_or_a_bad_fill_is_refused() {
    let both = with(demo(), "fields.json", |f| {
        f["fields"][3]["default"] = json!(4);
        f["fields"][3]["default_param"] = json!("p");
    });
    assert!(err(build(both)).contains("does not follow fields.schema.json"));
    for bad in ["5A", "0x5", "0x5AA"] {
        let files = with(demo(), "fields.json", |f| {
            f["regions"][1]["fill"] = json!(bad)
        });
        assert!(
            err(build(files)).contains("does not follow fields.schema.json"),
            "{bad}"
        );
    }
}

#[test]
fn an_unknown_policy_or_kind_fails_the_schema_and_names_the_path() {
    let m = rules_err(|f| f["references"][0]["on_delete"] = json!("explode"));
    assert!(m.contains("on_delete"), "{m}");
    let m = rules_err(|f| f["derived"][0]["kind"] = json!("magic"));
    assert!(m.contains("kind"), "{m}");
    let m = rules_err(|f| f["tables"][0]["identity"] = json!("name"));
    assert!(m.contains("identity"), "{m}");
}

#[test]
fn a_conversion_rule_loads_and_its_lookups_answer() {
    let spec = build(with_conversion(rule())).unwrap();
    assert_eq!(spec.conversions.len(), 1);
    let r = spec.conversion("from_other").unwrap();
    assert_eq!(
        (r.source.pack.as_str(), r.target.as_str()),
        ("other", "demo_image")
    );
    assert!(spec.conversion("nope").is_none());
    assert!(build(demo()).unwrap().conversions.is_empty());
}

#[test]
fn a_conversion_rule_that_names_nothing_real_is_refused_by_rule_and_key() {
    let mut r = rule();
    r["fields"][0]["to"] = json!("demo.head.nope");
    let e = err(build(with_conversion(r)));
    assert!(
        e.contains("from_other") && e.contains("demo.head.nope"),
        "{e}"
    );
    let mut r = rule();
    r["target"] = json!("nope_image");
    let e = err(build(with_conversion(r)));
    assert!(e.contains("from_other") && e.contains("nope_image"), "{e}");
    let mut r = rule();
    r["fields"][0]["to_path"] = json!("head.other");
    let e = err(build(with_conversion(r)));
    assert!(e.contains("from_other") && e.contains("doc_key"), "{e}");
    let mut files = with_conversion(rule());
    files[3].1["rules"].as_array_mut().unwrap().push(rule());
    assert!(err(build(files)).contains("from_other"));
    let mut r = rule();
    r["fields"][0]["from"] = json!("bad path");
    assert!(err(build(with_conversion(r))).contains("does not follow conversion.schema.json"));
}

/// Rule parts of schema 1.1.0 in a file that declares 1.0.x are refused, by rule and name; under 1.1.0 they load.
#[test]
fn a_new_conversion_part_in_a_file_of_schema_1_0_is_refused_by_rule_and_name() {
    let load = |version: &str, rule: Value| {
        let mut files = with_conversion(rule);
        files.last_mut().unwrap().1["schema_version"] = json!(version);
        build(files)
    };
    let range = json!({"from": 1, "count": 2, "to": 5});
    let source = json!({"from": "a", "plus": "b", "sign_by": "c", "sign_map": {"-": "minus"}});
    let target = |more: Value| {
        let mut v = json!({"to": "demo.head.count", "to_path": "count"});
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    // where the part stands, the name in the error, the members
    let cases = [
        (
            "",
            "number_map",
            json!({"number_map": [
            {"list": "items", "source_key": "n", "target_key": "n", "ranges": [range]}]}),
        ),
        (
            "",
            "constants",
            json!({"constants": [target(json!({"value": 1}))]}),
        ),
        (
            "",
            "fixed_entries",
            json!({"fixed_entries": [{"list": "items", "entry": {"n": 1}}]}),
        ),
        (
            "",
            "calculated",
            json!({"calculated": [target(json!({"sources": [source]}))]}),
        ),
        ("fields", "enum_fallback", json!({"enum_fallback": "off"})),
        ("fields", "text", json!({"text": {"upper": true}})),
        ("filters", "min", json!({"min": 1})),
        ("filters", "max", json!({"max": 1})),
        ("filters", "in", json!({"in": ["a"]})),
        (
            "filters",
            "note",
            json!({"equals": "a", "note": "left out"}),
        ),
    ];
    // the parts of schema 1.0.0 load as before
    let mut old = rule();
    old["filters"] = json!([{"path": "items[].mode", "equals": "a"}]);
    assert!(load("1.0.0", old).is_ok());
    for (at, name, members) in &cases {
        let mut r = rule();
        r["filters"] = json!([{"path": "items[].mode"}]);
        if *at != "filters" {
            r["filters"][0]["equals"] = json!("a");
        }
        let place = if at.is_empty() {
            &mut r
        } else {
            &mut r[*at][0]
        };
        place
            .as_object_mut()
            .unwrap()
            .extend(members.as_object().unwrap().clone());
        let e = err(load("1.0.0", r));
        let at = if at.is_empty() {
            String::new()
        } else {
            format!("{at}: ")
        };
        let want = format!("rule from_other: {at}{name} needs conversion schema 1.1.0");
        assert!(e.contains(&want), "{e}");
    }
}

/// The inconsistent parts of a 1.1.0 rule are refused at load, with the rule key and the property, and without a value.
#[test]
fn inconsistent_new_conversion_parts_are_refused_by_rule_key() {
    let load = |rule: Value| {
        let mut files = with_conversion(rule);
        files.last_mut().unwrap().1["schema_version"] = json!("1.1.0");
        build(files)
    };
    let list_rule = || {
        let mut r = rule();
        r["fields"] = json!([{"from": "items[].v", "to": "demo.item.v", "to_path": "items[].v"}]);
        r
    };
    let map = |ranges: Value| json!({"list": "items", "source_key": "n", "target_key": "index", "ranges": ranges});
    let with_part = |key: &str, v: Value| {
        let mut r = list_rule();
        r[key] = v;
        r
    };
    // a good one loads
    let good = with_part(
        "number_map",
        json!([map(
            json!([{"from": 1, "count": 2, "to": 0}, {"from": 9, "count": 2, "to": 2}])
        )]),
    );
    assert!(load(good).is_ok());
    let cases = [
        (
            "number_map",
            json!([map(
                json!([{"from": 1, "count": 3, "to": 0}, {"from": 3, "count": 2, "to": 8}])
            )]),
            "overlap in the source numbers",
        ),
        (
            "number_map",
            json!([map(
                json!([{"from": 1, "count": 3, "to": 0}, {"from": 9, "count": 2, "to": 2}])
            )]),
            "overlap in the target numbers",
        ),
        (
            "number_map",
            json!([map(json!([{"from": 1, "count": 0, "to": 0}]))]),
            "count below 1",
        ),
        (
            "number_map",
            json!([
                map(json!([{"from": 1, "count": 1, "to": 0}])),
                map(json!([{"from": 5, "count": 1, "to": 5}]))
            ]),
            "two maps for the list items",
        ),
        (
            "constants",
            json!([{"to": "demo.head.nope", "to_path": "count", "value": 1}]),
            "unknown target field demo.head.nope",
        ),
        (
            "constants",
            json!([{"to": "demo.head.magic", "to_path": "magic", "value": "THREE"}]),
            "is not accepted by field demo.head.magic",
        ),
        (
            "calculated",
            json!([{"to": "demo.head.nope", "to_path": "count", "sources": [{"from": "a"}]}]),
            "unknown target field demo.head.nope",
        ),
        (
            "fixed_entries",
            json!([{"list": "items", "entry": {"index": 1}}]),
            "has no number map",
        ),
    ];
    for (key, part, what) in cases {
        let e = err(load(with_part(key, part)));
        assert!(
            e.contains("rule from_other") && e.contains(what),
            "{what}: {e}"
        );
    }
    // the fields: an empty character set, a fallback that is no enum value
    let mut r = list_rule();
    r["fields"][0]["text"] = json!({"charset": ""});
    let e = err(load(r));
    assert!(
        e.contains("rule from_other") && e.contains("charset is empty"),
        "{e}"
    );
    let mut r = rule();
    r["fields"][0]["enum_fallback"] = json!("THREE");
    assert!(err(load(r)).contains("enum_fallback"));
    let mut r = rule();
    r["fields"][0]["to"] = json!("demo.head.magic");
    r["fields"][0]["to_path"] = json!("magic");
    r["fields"][0]["enum_fallback"] = json!("TWO");
    assert!(load(r).is_ok());
    // a filter with two kinds of check
    let mut r = list_rule();
    r["filters"] = json!([{"path": "items[].v", "equals": 1, "min": 0}]);
    // the schema refuses it first
    assert!(err(load(r)).contains("conversion.schema.json"));
}

/// A conversion file of schema 1.1.0 over a demo spec whose item has an enum field and a range.
fn load_list_rule(rule: Value) -> crate::Result<Spec> {
    load_list_rule_with(rule, |_| {})
}

/// `load_list_rule` with a change of the fields file.
fn load_list_rule_with(rule: Value, change: impl Fn(&mut Value)) -> crate::Result<Spec> {
    let mut files = with(with_conversion(rule), "fields.json", |f| {
        f["records"][1]["size"] = json!(4);
        f["fields"][4]["range"] = json!({"min": 0, "max": 100});
        change(f);
        f["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.item.e", "record": "demo.item", "offset": 2, "size": 1, "type": "u8",
            "kind": "decoded", "doc_key": "e", "enum": "demo.magic"})));
    });
    files.last_mut().unwrap().1["schema_version"] = json!("1.1.0");
    build(files)
}

fn item_rule(entries: Value) -> Value {
    let mut r = rule();
    r["fields"] = json!([
        {"from": "items[].v", "to": "demo.item.v", "to_path": "items[].v"},
        {"from": "items[].e", "to": "demo.item.e", "to_path": "items[].e"}]);
    r["number_map"] = json!([{"list": "items", "source_key": "n", "target_key": "index",
        "ranges": [{"from": 1, "count": 2, "to": 0}]}]);
    r["fixed_entries"] = entries;
    r
}

#[test]
fn fixed_entries_are_checked_against_the_record_of_the_target_list() {
    let ok = json!([{"list": "items", "entry": {"index": 5, "v": 7, "e": "ONE"}},
                    {"list": "items", "entry": {"index": 6, "v": 100}}]);
    load_list_rule(item_rule(ok)).expect("good fixed entries load");
    let cases = [
        (
            json!({"index": 5, "e": "THREE"}),
            "not accepted by field demo.item.e",
        ),
        (
            json!({"index": 5, "v": 101}),
            "not accepted by field demo.item.v",
        ),
        (
            json!({"index": 5, "v": "x"}),
            "not accepted by field demo.item.v",
        ),
    ];
    for (entry, what) in cases {
        let e = err(load_list_rule(item_rule(
            json!([{"list": "items", "entry": entry}]),
        )));
        assert!(
            e.contains("rule from_other") && e.contains("fixed_entries items") && e.contains(what),
            "{what}: {e}"
        );
    }
    // a key without a spec field is left to the pack's import
    load_list_rule(item_rule(
        json!([{"list": "items", "entry": {"index": 5, "nope": 1}}]),
    ))
    .expect("an unknown key loads");
    let two = json!([{"list": "items", "entry": {"index": 5, "v": 1}},
                     {"list": "items", "entry": {"index": 5, "v": 2}}]);
    let e = err(load_list_rule(item_rule(two)));
    assert!(
        e.contains("fixed_entries items") && e.contains("same number"),
        "{e}"
    );
}

#[test]
fn a_fixed_entry_may_hold_the_unset_value_of_a_field_outside_its_range() {
    let entries = |v: i64| json!([{"list": "items", "entry": {"index": 5, "v": v}}]);
    let with_unset = |v: i64| {
        load_list_rule_with(item_rule(entries(v)), |f| {
            f["schema_version"] = json!("1.4.0");
            f["fields"][4]["unset_value"] = json!(255);
        })
    };
    with_unset(255).expect("the unset_value loads");
    with_unset(100).expect("a value in the range loads");
    let e = err(with_unset(101));
    assert!(e.contains("not accepted by field demo.item.v"), "{e}");
}

#[test]
fn calculated_values_of_one_list_or_none_load_and_other_mixes_are_refused() {
    let calc = |sources: Value, to_path: &str| {
        let mut r = item_rule(json!([]));
        r["calculated"] = json!([{"to": "demo.item.v", "to_path": to_path, "sources": sources}]);
        load_list_rule(r)
    };
    let r = calc(
        json!([{"from": "items[].a", "plus": "items[].b", "sign_by": "items[].c", "sign_map": {"x": "plus"}}]),
        "items[].v",
    );
    assert!(r.is_ok(), "{:?}", r.err());
    assert!(calc(json!([{"from": "a", "plus": "b"}]), "items[].v").is_ok());
    // one list with paths outside a list, in an operand or in a later source
    assert!(calc(json!([{"from": "items[].a", "plus": "h.b"}]), "items[].v").is_ok());
    assert!(calc(json!([{"from": "items[].a"}, {"from": "h.b"}]), "items[].v").is_ok());
    assert!(calc(json!([{"from": "items[].a", "minus": "b"}]), "items[].v").is_ok());
    for (sources, to_path) in [
        (
            json!([{"from": "items[].a"}, {"from": "other[].a"}]),
            "items[].v",
        ),
        (
            json!([{"from": "items[].a", "plus": "other[].b"}]),
            "items[].v",
        ),
        (
            json!([{"from": "items[].a", "plus": 1, "sign_by": "other[].c", "sign_map": {"x": "plus"}}]),
            "items[].v",
        ),
        // a first source outside a list with a later source in a list
        (json!([{"from": "a"}, {"from": "items[].a"}]), "items[].v"),
        // a list source with a target path outside a list that passes the target checks
        (json!([{"from": "items[].a"}]), "v"),
    ] {
        let e = err(calc(sources, to_path));
        assert!(
            e.contains("rule from_other") && e.contains("calculated"),
            "{e}"
        );
    }
}

/// A constant and a fixed entry take every form that a document can hold for the target field.
#[test]
fn constants_and_fixed_entries_take_the_value_forms_of_a_document() {
    // (changes of the field demo.item.v, good values, refused values)
    let cases: Vec<(Value, Vec<Value>, Vec<Value>)> = vec![
        (
            json!({"type": "s16le", "scale": 0.5, "range": {"min": 0, "max": 20}}),
            vec![json!(10.5), json!(3), json!(20)],
            vec![json!(20.5), json!("x")],
        ),
        (
            json!({"type": "u8", "size": 1, "count": 2, "range": {"min": 0, "max": 9}}),
            vec![json!([1, 9]), json!([])],
            vec![json!([1, 10]), json!(1), json!("x")],
        ),
        (
            json!({"zero_value": "none", "range": {"min": 1, "max": 9}}),
            vec![json!("none"), json!(5)],
            vec![json!(0), json!("other")],
        ),
        (
            json!({"unset_value": 255, "range": {"min": 0, "max": 9}}),
            vec![json!(255), json!(9)],
            vec![json!(10)],
        ),
        (
            json!({"type": "ascii", "empty_text": "-"}),
            vec![json!("ab"), json!({"hex": "4142"}), Value::Null],
            vec![json!(1), json!({"hex": "zz"}), json!({"hex": "41", "x": 1})],
        ),
        (
            json!({"type": "ascii"}),
            vec![json!("ab"), json!({"hex": "4142"})],
            vec![Value::Null],
        ),
        (
            json!({"enum": "demo.magic", "range": {"min": 0, "max": 9}}),
            vec![json!("ONE"), json!(3)],
            vec![json!("THREE"), json!(10)],
        ),
        (
            json!({"range": {"min": 0, "max": 9}}),
            vec![json!(1)],
            vec![json!(true), json!("x")],
        ),
        (
            json!({"type": "bytes", "size": 2}),
            vec![json!("4142")],
            vec![json!(true), json!(12), json!("zz"), json!("414")],
        ),
        (
            json!({"type": "flag"}),
            vec![json!(true)],
            vec![json!("x"), json!(1)],
        ),
    ];
    for (n, (change, good, bad)) in cases.iter().enumerate() {
        let edit = |f: &mut Value| {
            f["schema_version"] = json!("1.4.0");
            let v = &mut f["fields"][4];
            for (k, x) in change.as_object().unwrap() {
                v[k] = x.clone();
            }
            if change.get("type").is_some_and(|t| t == "flag") {
                v.as_object_mut().unwrap().remove("range");
            }
        };
        let constant = |x: &Value| {
            let mut r = item_rule(json!([]));
            r["constants"] = json!([{"to": "demo.item.v", "to_path": "items[].v", "value": x}]);
            load_list_rule_with(r, edit)
        };
        let fixed = |x: &Value| {
            load_list_rule_with(
                item_rule(json!([{"list": "items", "entry": {"index": 5, "v": x}}])),
                edit,
            )
        };
        for x in good {
            constant(x).unwrap_or_else(|e| panic!("case {n}: constant {x}: {e}"));
            fixed(x).unwrap_or_else(|e| panic!("case {n}: fixed {x}: {e}"));
        }
        for x in bad {
            for (what, r) in [("constant", constant(x)), ("fixed", fixed(x))] {
                let e = r.err().map(|e| e.to_string()).unwrap_or_default();
                assert!(
                    e.contains("rule from_other")
                        && e.contains("not accepted by field demo.item.v"),
                    "case {n}: {what} {x}: {e}"
                );
            }
        }
    }
}

#[test]
fn a_number_map_range_that_overflows_is_refused_by_rule_and_list() {
    let load = |range: Value| {
        let mut r = item_rule(json!([]));
        r["number_map"][0]["ranges"] = json!([range]);
        load_list_rule(r)
    };
    // the last number of a range that fits loads
    assert!(load(json!({"from": i64::MAX - 5, "count": 5, "to": 0})).is_ok());
    assert!(load(json!({"from": 0, "count": 5, "to": i64::MAX - 5})).is_ok());
    for range in [
        json!({"from": i64::MAX - 1, "count": 5, "to": 0}),
        json!({"from": i64::MAX, "count": i64::MAX, "to": 0}),
        json!({"from": 0, "count": 5, "to": i64::MAX - 1}),
    ] {
        let e = err(load(range));
        assert!(
            e.contains("rule from_other") && e.contains("number_map items"),
            "{e}"
        );
    }
}

// ---------------------------------------------------------------------------------------------- container items (0.1.6)

/// The demo spec with a checksum of the image (stored in `demo.head.magic`), a `length_of` field and a
/// `regenerate` field.
fn container_files(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.0.0");
        f["formats"][0]["checksums"] = json!([marks(json!({
            "key": "sum", "kind": "sum16", "field": "demo.head.magic", "start": 4,
            "end": -2, "suffix_hex": "a55a"
        }))]);
        f["fields"][3]["length_of"] = json!(["demo_image.body", "demo_image.body_big"]);
        f["fields"][1]["default"] = json!(3);
        f["fields"][1]["value_policy"] = json!("regenerate");
        edit(f);
    })
}

fn container_err(edit: impl FnOnce(&mut Value)) -> String {
    err(build(container_files(edit)))
}

#[test]
fn container_items_load_and_are_read_back() {
    let s = build(container_files(|_| {})).expect("loads");
    let c = &s.format("demo_image").unwrap().checksums;
    assert_eq!(c.len(), 1);
    assert_eq!(
        (c[0].key.as_str(), c[0].kind.as_str(), c[0].field.as_str()),
        ("sum", "sum16", "demo.head.magic")
    );
    assert_eq!((c[0].start, c[0].end), (4, -2));
    assert_eq!(c[0].suffix_hex.as_deref(), Some("a55a"));
    let n = s.field("demo.head.count").unwrap();
    assert_eq!(n.length_of, ["demo_image.body", "demo_image.body_big"]);
    assert_eq!(
        s.length_of_region(n, "demo_image", "big").unwrap().key,
        "demo_image.body_big"
    );
    let m = s.field("demo.head.mode").unwrap();
    assert_eq!(m.value_policy.as_deref(), Some("regenerate"));
    assert!(s.field("demo.head.magic").unwrap().value_policy.is_none());
    assert!(build(demo())
        .unwrap()
        .format("demo_image")
        .unwrap()
        .checksums
        .is_empty());
}

#[test]
fn the_schema_refuses_bad_container_shapes() {
    for (what, edit) in [
        (
            "kind",
            (|f: &mut Value| f["formats"][0]["checksums"][0]["kind"] = json!("crc16"))
                as fn(&mut Value),
        ),
        ("stored_as", |f| {
            f["formats"][0]["checksums"][0]["stored_as"] = json!("hex")
        }),
        ("length", |f| {
            f["formats"][0]["checksums"][0]["length"] = json!(0)
        }),
        ("scale", |f| f["fields"][3]["scale"] = json!(0.25)),
        ("zero_value", |f| f["fields"][3]["zero_value"] = json!(3)),
        ("end", |f| f["formats"][0]["checksums"][0]["end"] = json!(2)),
        ("value_policy", |f| {
            f["fields"][1]["value_policy"] = json!("increment")
        }),
    ] {
        let m = container_err(edit);
        assert!(
            m.contains("does not follow fields.schema.json"),
            "{what}: {m}"
        );
    }
}

#[test]
fn a_bad_checksum_is_refused_and_names_the_checksum() {
    let m = container_err(|f| f["formats"][0]["checksums"][0]["field"] = json!("demo.head.nope"));
    assert!(m.contains("sum") && m.contains("unknown field"), "{m}");
    let m = container_err(|f| f["formats"][0]["checksums"][0]["field"] = json!("demo.head.count"));
    assert!(m.contains("sum") && m.contains("2 bytes"), "{m}");
    let m = container_err(|f| f["formats"][0]["checksums"][0]["field"] = json!("demo.item.v"));
    assert!(
        m.contains("sum") && m.contains("demo.item.v") && m.contains("places"),
        "{m}"
    );
    let m = container_err(|f| {
        let c = f["formats"][0]["checksums"][0].clone();
        f["formats"][0]["checksums"].as_array_mut().unwrap().push(c);
    });
    assert!(m.contains("sum") && m.contains("twice"), "{m}");
    let m = container_err(|f| f["formats"][0]["checksums"][0]["start"] = json!(17));
    assert!(m.contains("sum") && m.contains("start 17"), "{m}");
    let m = container_err(|f| {
        f["formats"][0]["checksums"][0]["start"] = json!(15);
        f["formats"][0]["checksums"][0]["end"] = json!(-4);
    });
    assert!(m.contains("start 15"), "{m}");
}

#[test]
fn a_bad_length_of_is_refused_and_names_the_field() {
    let m = container_err(|f| {
        f["fields"][3]["length_of"] = json!(["demo_image.body", "demo_image.nope"])
    });
    assert!(
        m.contains("demo.head.count") && m.contains("demo_image.nope"),
        "{m}"
    );
    let m = container_err(|f| {
        f["fields"][3]["type"] = json!("bits");
        f["fields"][3]["mask"] = json!("0x0F");
    });
    assert!(
        m.contains("demo.head.count") && m.contains("not an integer"),
        "{m}"
    );
    let m = container_err(|f| {
        f["formats"].as_array_mut().unwrap().push(marks(json!({
            "key": "other", "name": "Other", "radio": "Demo", "layouts": [{"name": "o", "size": 4}]})));
        f["regions"].as_array_mut().unwrap().push(marks(json!({
            "key": "other.all", "format": "other", "layouts": ["o"], "offset": 0, "size": 4,
            "kind": "unknown", "name": "All"})));
        f["fields"][3]["length_of"] = json!(["demo_image.body", "other.all"]);
    });
    assert!(
        m.contains("demo.head.count") && m.contains("other.all") && m.contains("format other"),
        "{m}"
    );
    // no region is placed in layout `big`
    let m = container_err(|f| f["fields"][3]["length_of"] = json!(["demo_image.body"]));
    assert!(
        m.contains("demo.head.count") && m.contains("layout big"),
        "{m}"
    );
    // two listed regions are placed in one layout (a child region of the first)
    let m = container_err(|f| {
        f["regions"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo_image.part", "format": "demo_image", "layouts": ["image"], "offset": 4,
            "size": 4, "kind": "unknown", "name": "Part", "parent": "demo_image.body"})));
        f["fields"][3]["length_of"] =
            json!(["demo_image.body", "demo_image.part", "demo_image.body_big"]);
    });
    assert!(
        m.contains("demo.head.count") && m.contains("exactly one"),
        "{m}"
    );
    // a region of 300 bytes does not fit a u8
    let m = container_err(|f| {
        f["regions"][2]["size"] = json!(300);
        f["formats"][0]["layouts"][1]["size"] = json!(304);
    });
    assert!(
        m.contains("demo.head.count") && m.contains("does not fit"),
        "{m}"
    );
}

#[test]
fn a_bad_value_policy_is_refused_and_names_the_field() {
    let m = container_err(|f| {
        f["fields"][1].as_object_mut().unwrap().remove("default");
    });
    assert!(
        m.contains("demo.head.mode") && m.contains("needs a default"),
        "{m}"
    );
    let m = container_err(|f| {
        f["fields"][3]["value_policy"] = json!("accept");
    });
    assert!(
        m.contains("demo.head.count") && m.contains("together with length_of"),
        "{m}"
    );
    let m = container_err(|f| f["fields"][1]["kind"] = json!("zero"));
    assert!(
        m.contains("demo.head.mode") && m.contains("zero or unused"),
        "{m}"
    );
    let m = container_err(|f| f["fields"][3]["derived"] = json!(true));
    assert!(
        m.contains("demo.head.count") && m.contains("derived"),
        "{m}"
    );
}

// ---------------------------------------------------------------------------------------------- record order (0.1.7)

/// The demo spec whose body is six two-byte items, the first `n` stored in reverse.
fn order_files(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.0.0");
        f["regions"][1]["kind"] = json!("decoded");
        f["regions"][1]["record"] = json!("demo.item");
        f["regions"][1]["count"] = json!(6);
        f["regions"][1]["record_order"] = marks(json!({"reverse_first": 3}));
        edit(f);
    })
}

fn order_err(edit: impl FnOnce(&mut Value)) -> String {
    err(build(order_files(edit)))
}

#[test]
fn a_record_order_loads_and_maps_logical_to_stored_positions() {
    let s = build(order_files(|_| {})).expect("loads");
    let r = s.region("demo_image.body").unwrap();
    assert_eq!(r.record_order.as_ref().unwrap().reverse_first, 3);
    let stored: Vec<usize> = (0..6).map(|i| r.stored_index(i)).collect();
    assert_eq!(stored, [2, 1, 0, 3, 4, 5]);
    // the mapping is its own inverse
    assert!((0..6).all(|i| r.stored_index(r.stored_index(i)) == i));
    // a region without a record order maps every position to itself
    let head = s.region("demo_image.head").unwrap();
    assert!(head.record_order.is_none() && (0..4).all(|i| head.stored_index(i) == i));
    // reverse_first equal to the count loads
    build(order_files(|f| {
        f["regions"][1]["record_order"]["reverse_first"] = json!(6)
    }))
    .expect("the whole region may be reversed");
}

#[test]
fn an_invalid_record_order_is_refused_and_names_the_region() {
    let e = order_err(|f| {
        f["regions"][1].as_object_mut().unwrap().remove("count");
    });
    assert!(e.contains("demo_image.body") && e.contains("count"), "{e}");
    let e = order_err(|f| {
        f["regions"][1]["record_order"]["reverse_first"] = json!(7);
    });
    assert!(
        e.contains("demo_image.body") && e.contains("reverse_first"),
        "{e}"
    );
    let e = order_err(|f| {
        f["regions"][2]["record_order"] = marks(json!({"reverse_first": 2}));
    });
    assert!(
        e.contains("demo_image.body_big") && e.contains("record"),
        "{e}"
    );
    let e = order_err(|f| {
        f["tables"] = json!([marks(json!({
            "key": "demo.items", "path": "items", "record": "demo.item", "identity": "slot",
            "live": "slots.used"
        }))]);
    });
    assert!(
        e.contains("demo_image.body") && e.contains("slot-identity"),
        "{e}"
    );
    // the schema refuses a bad shape
    for bad in [
        json!({"reverse_first": 1}),
        json!({"reverse_first": 2.5}),
        json!({"reverse_first": 2, "x": 1}),
        json!({}),
    ] {
        let e = order_err(|f| f["regions"][1]["record_order"] = marks(bad));
        assert!(e.contains("fields.schema.json"), "{e}");
    }
}

// ---------------------------------------------------------------------------------------------- conversion params (0.1.1)

fn param_rule() -> Value {
    let mut r = rule();
    r["params"] =
        json!([{"key": "factor", "type": "integer", "min": 1, "max": 10, "doc": "made up"}]);
    r["fields"][0]["multiply_param"] = json!("factor");
    r
}

fn param_files(r: Value) -> Vec<(&'static str, Value)> {
    let mut files = with_conversion(r);
    files[3].1["schema_version"] = json!("1.0.0");
    files
}

#[test]
fn a_conversion_rule_with_params_loads_and_reads_back() {
    let s = build(param_files(param_rule())).expect("loads");
    let r = s.conversion("from_other").unwrap();
    assert_eq!(r.params.len(), 1);
    let p = &r.params[0];
    assert_eq!(
        (p.key.as_str(), p.ty.as_str(), p.min, p.max),
        ("factor", "integer", Some(1), Some(10))
    );
    assert_eq!(r.fields[0].multiply_param.as_deref(), Some("factor"));
    assert!(build(with_conversion(rule())).unwrap().conversions[0]
        .params
        .is_empty());
}

#[test]
fn an_invalid_param_declaration_is_refused_and_names_the_rule() {
    type Edit = fn(&mut Value);
    let cases: [(&str, Edit); 5] = [
        ("twice", |r| {
            let p = r["params"][0].clone();
            r["params"].as_array_mut().unwrap().push(p);
        }),
        ("names no param", |r| {
            r["fields"][0]["multiply_param"] = json!("other")
        }),
        ("both multiply and multiply_param", |r| {
            r["fields"][0]["multiply"] = json!(2)
        }),
        ("used by no mapping", |r| {
            r["params"]
                .as_array_mut()
                .unwrap()
                .push(json!({"key": "spare", "type": "integer"}));
        }),
        ("min is greater than max", |r| {
            r["params"][0]["min"] = json!(11)
        }),
    ];
    for (want, edit) in cases {
        let mut r = param_rule();
        edit(&mut r);
        let e = err(build(param_files(r)));
        assert!(e.contains("from_other") && e.contains(want), "{want}: {e}");
    }
    // the schema refuses a param without key or type, another type and an unknown property
    for bad in [
        json!({"type": "integer"}),
        json!({"key": "factor"}),
        json!({"key": "factor", "type": "string"}),
        json!({"key": "factor", "type": "integer", "x": 1}),
    ] {
        let mut r = param_rule();
        r["params"] = json!([bad]);
        let e = err(build(param_files(r)));
        assert!(e.contains("conversion.schema.json"), "{e}");
    }
}

// ------------------------------------------------------------------------- firmware ranges of layouts (0.1.8)

/// The demo spec with model D1 split in two layouts at the firmware 2.0.
fn split(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        let layouts = f["formats"][0]["layouts"].as_array_mut().unwrap();
        layouts[0]["firmware"] = json!({"until": "2.0"});
        layouts.push(
            json!({"name": "image2", "size": 16, "models": ["D1"], "firmware": {"from": "2.0"}}),
        );
        for r in ["demo_image.head", "demo_image.body"] {
            let region = f["regions"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|x| x["key"] == r)
                .unwrap();
            region["layouts"]
                .as_array_mut()
                .unwrap()
                .push(json!("image2"));
        }
        edit(f);
    })
}

fn chosen(s: &Spec, model: &str, firmware: &str) -> Option<Vec<String>> {
    match s
        .format("demo_image")
        .unwrap()
        .choose_layouts(model, firmware)
    {
        crate::spec::LayoutChoice::Chosen(v) => Some(v.iter().map(|l| l.name.clone()).collect()),
        crate::spec::LayoutChoice::Unknown => None,
    }
}

#[test]
fn without_a_range_the_choice_is_the_choice_by_model_for_any_firmware() {
    let s = build(demo()).unwrap();
    let f = s.format("demo_image").unwrap();
    for model in ["D1", "D2", "D3"] {
        let by_model: Vec<String> = f.layouts_for_model(model).map(|l| l.name.clone()).collect();
        for fw in ["", "1.0", "99", "garbage"] {
            assert_eq!(
                chosen(&s, model, fw),
                Some(by_model.clone()),
                "{model} {fw:?}"
            );
        }
    }
}

#[test]
fn a_firmware_threshold_splits_the_layouts_of_a_model_and_an_empty_firmware_is_unknown() {
    let s = build(split(|_| {})).unwrap();
    assert_eq!(chosen(&s, "D1", "1.9"), Some(vec!["image".to_string()]));
    assert_eq!(chosen(&s, "D1", "1.99.9"), Some(vec!["image".to_string()]));
    assert_eq!(chosen(&s, "D1", "2.0"), Some(vec!["image2".to_string()]));
    assert_eq!(chosen(&s, "D1", "2"), Some(vec!["image2".to_string()]));
    assert_eq!(chosen(&s, "D1", "10.1"), Some(vec!["image2".to_string()]));
    assert_eq!(chosen(&s, "D1", ""), None);
    assert_eq!(chosen(&s, "D1", "x"), None);
    // a model whose layouts have no range is not affected
    assert_eq!(chosen(&s, "D2", ""), Some(vec!["big".to_string()]));
    assert!(crate::spec::FirmwareVersion::parse("1.x").is_none());
    assert!(crate::spec::FirmwareVersion::parse("").is_none());
    assert!(
        crate::spec::FirmwareVersion::parse("1.2") == crate::spec::FirmwareVersion::parse("1.2.0")
    );
}

#[test]
fn the_loader_refuses_a_bad_firmware_range() {
    let bad = |edit: fn(&mut Value)| err(build(split(edit)));
    assert!(
        bad(|f| f["formats"][0]["layouts"][0]["firmware"] = json!({"until": "2.x"}))
            .contains("does not parse")
    );
    assert!(bad(
        |f| f["formats"][0]["layouts"][2]["firmware"] = json!({"from": "2.0", "until": "2.0"})
    )
    .contains("not below"));
    assert!(bad(
        |f| f["formats"][0]["layouts"][2]["firmware"] = json!({"from": "3.0", "until": "2.0"})
    )
    .contains("not below"));
    assert!(
        bad(|f| f["formats"][0]["layouts"][2]["firmware"] = json!({"from": "1.5"}))
            .contains("overlapping")
    );
    assert!(
        bad(|f| f["formats"][0]["layouts"][0]["firmware"] = json!({"until": "2.1"}))
            .contains("overlapping")
    );
    // an empty range object is refused by the schema (and by the loader's own rule)
    assert!(build(split(
        |f| f["formats"][0]["layouts"][2]["firmware"] = json!({})
    ))
    .is_err());
    // an adjacent range is not an overlap, and a range without models counts for every model
    assert!(build(split(
        |f| f["formats"][0]["layouts"][2]["firmware"] = json!({"from": "2.0.0"})
    ))
    .is_ok());
    let any = |f: &mut Value| {
        f["formats"][0]["layouts"][2]["models"] = json!([]);
        f["formats"][0]["layouts"][2]["firmware"] = json!({"from": "1.0"});
    };
    assert!(err(build(split(any))).contains("overlapping"));
}

// ---------------------------------------------------------------------------------------------- checksums and scales (0.1.9)

/// The demo spec at schema 0.1.9 with the sum16 checksum of `container_files` and a second format `other` of 24 bytes
/// whose first 12 bytes are a record with one text field of `size` bytes (and the rest unknown), for the hex storage.
fn new_forms(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    container_files(|f| {
        f["schema_version"] = json!("1.0.0");
        f["formats"].as_array_mut().unwrap().push(marks(json!({
            "key": "other", "name": "Other", "radio": "Demo", "layouts": [{"name": "o", "size": 24}]})));
        f["regions"].as_array_mut().unwrap().extend([
            marks(json!({"key": "other.rec", "format": "other", "layouts": ["o"], "offset": 0, "size": 12,
                "kind": "structure", "name": "Rec", "record": "demo.txt"})),
            marks(json!({"key": "other.body", "format": "other", "layouts": ["o"], "offset": 12, "size": 12,
                "kind": "unknown", "name": "Body"})),
        ]);
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(marks(json!({"key": "demo.txt", "name": "Txt", "size": 12})));
        f["fields"].as_array_mut().unwrap().extend([
            marks(
                json!({"key": "demo.txt.t", "record": "demo.txt", "offset": 0, "size": 8,
                "type": "ascii", "kind": "decoded", "doc_key": "t"}),
            ),
            marks(
                json!({"key": "demo.txt.rest", "record": "demo.txt", "offset": 8, "size": 4,
                "type": "bytes", "kind": "unknown"}),
            ),
        ]);
        f["formats"][1]["checksums"] = json!([marks(json!({
            "key": "text", "kind": "crc32", "field": "demo.txt.t", "start": 12, "stored_as": "hex_upper",
            "suffix_hex": "a55a"}))]);
        edit(f);
    })
}

#[test]
fn the_new_checksum_and_scale_forms_load_and_are_read_back() {
    let s = build(new_forms(|f| {
        f["formats"][0]["checksums"] = json!([marks(json!({
            "key": "s8", "kind": "sum8", "field": "demo.head.count", "start": 4, "length": 8}))]);
        f["fields"][0].as_object_mut().unwrap().remove("enum");
        f["fields"][3]["type"] = json!("s8");
        f["fields"][3]["scale"] = json!(0.5);
        f["fields"][0]["scale"] = json!(10);
        f["fields"][0]["zero_value"] = json!("off");
    }))
    .expect("loads");
    let c = &s.format("demo_image").unwrap().checksums;
    assert_eq!(
        (c[0].kind.as_str(), c[0].length, c[0].end),
        ("sum8", Some(8), 0)
    );
    assert_eq!(c[0].hex_upper(), None);
    let t = &s.format("other").unwrap().checksums[0];
    assert_eq!(
        (t.hex_upper(), t.value_width(), t.stored_as.as_deref()),
        (Some(true), Some(4), Some("hex_upper"))
    );
    assert_eq!(
        s.field("demo.head.count").unwrap().scale,
        Some(crate::Scale::Half)
    );
    let m = s.field("demo.head.magic").unwrap();
    assert_eq!(
        (m.scale, m.zero_value.as_deref()),
        (Some(crate::Scale::Int(10)), Some("off"))
    );
}

#[test]
fn a_bad_new_checksum_is_refused_and_names_the_format_and_the_checksum() {
    type Edit = fn(&mut Value);
    let cases: [(&str, Edit, &str); 11] = [
        (
            "sum8 in a 2-byte field",
            |f| f["formats"][0]["checksums"][0]["kind"] = json!("sum8"),
            "exactly 1 bytes",
        ),
        (
            "crc32 in a 2-byte field",
            |f| f["formats"][0]["checksums"][0]["kind"] = json!("crc32"),
            "exactly 4 bytes",
        ),
        (
            "hex crc32 in 6 ascii bytes",
            |f| f["fields"][5]["size"] = json!(6),
            "exactly 8 bytes",
        ),
        (
            "hex in a field that is not ascii",
            |f| f["fields"][5]["type"] = json!("u64le"),
            "ascii field",
        ),
        (
            "length with end",
            |f| f["formats"][0]["checksums"][0]["length"] = json!(4),
            "length together with end",
        ),
        (
            "length beyond the layout",
            |f| {
                f["formats"][0]["checksums"][0]["end"] = json!(0);
                f["formats"][0]["checksums"][0]["length"] = json!(13);
            },
            "reach beyond",
        ),
        (
            "stored field inside the range",
            |f| {
                f["formats"][0]["checksums"][0] = marks(json!({
                "key": "sum", "kind": "sum8", "field": "demo.head.count", "start": 0, "length": 8}));
            },
            "inside the range",
        ),
        (
            "odd suffix on crc32",
            |f| {
                f["formats"][1]["checksums"][0]["suffix_hex"] = json!("a5a");
            },
            "suffix_hex",
        ),
        (
            "empty suffix",
            |f| {
                f["formats"][1]["checksums"][0]["suffix_hex"] = json!("");
            },
            "suffix_hex",
        ),
        (
            "odd suffix on sum16",
            |f| {
                f["formats"][0]["checksums"][0]["suffix_hex"] = json!("a5a");
            },
            "suffix_hex",
        ),
        (
            "non-hex suffix",
            |f| {
                f["formats"][1]["checksums"][0]["suffix_hex"] = json!("zz");
            },
            "suffix_hex",
        ),
    ];
    for (what, edit, text) in cases {
        let m = err(build(new_forms(edit)));
        assert!(m.contains(text), "{what}: {m}");
        assert!(
            m.contains("format ") && m.contains("checksum "),
            "{what}: {m}"
        );
    }
}

#[test]
fn a_bad_scale_form_is_refused_and_names_the_field() {
    type Edit = fn(&mut Value);
    // fields[4] is demo.item.v (u16le, in the record demo.item of 2 bytes); the record grows with the type
    let cases: [(&str, Edit, &str); 9] = [
        ("scale 0", |f| f["fields"][4]["scale"] = json!(0), "scale 0"),
        (
            "half on u8",
            |f| {
                f["fields"][3]["scale"] = json!(0.5);
            },
            "signed integer",
        ),
        (
            "half on s64le",
            |f| {
                f["records"][1]["size"] = json!(8);
                f["fields"][4]["size"] = json!(8);
                f["fields"][4]["type"] = json!("s64le");
                f["fields"][4]["scale"] = json!(0.5);
            },
            "at most 4 bytes",
        ),
        (
            "half on bcd",
            |f| {
                f["fields"][4]["type"] = json!("bcd_le");
                f["fields"][4]["scale"] = json!(0.5);
            },
            "signed integer",
        ),
        (
            "half with bias",
            |f| {
                f["fields"][4]["type"] = json!("s16le");
                f["fields"][4]["scale"] = json!(0.5);
                f["fields"][4]["bias"] = json!(1);
            },
            "bias, enum or zero_value",
        ),
        (
            "zero_value with half",
            |f| {
                f["fields"][4]["type"] = json!("s16le");
                f["fields"][4]["scale"] = json!(0.5);
                f["fields"][4]["zero_value"] = json!("off");
            },
            "bias, enum or zero_value",
        ),
        (
            "zero_value with bias",
            |f| {
                f["fields"][4]["zero_value"] = json!("off");
                f["fields"][4]["bias"] = json!(2);
            },
            "zero_value together with bias or enum",
        ),
        (
            "zero_value with enum",
            |f| {
                f["fields"][0]["zero_value"] = json!("off");
            },
            "zero_value together with bias or enum",
        ),
        (
            "zero_value on ascii",
            |f| {
                f["fields"][4]["type"] = json!("ascii");
                f["fields"][4]["zero_value"] = json!("off");
            },
            "zero_value needs an integer type",
        ),
    ];
    for (what, edit, text) in cases {
        let m = err(build(container_files(|f| {
            f["schema_version"] = json!("1.0.0");
            edit(f);
        })));
        assert!(m.contains(text), "{what}: {m}");
        let key = if what.contains("enum") {
            "demo.head.magic"
        } else if what == "half on u8" {
            "demo.head.count"
        } else {
            "demo.item.v"
        };
        assert!(m.contains(&format!("field {key}")), "{what}: {m}");
    }
}

// ---------------------------------------------------------------------------------------------- copies and links (0.1.10)

/// The demo spec at schema 0.1.10 with a format `lk` (72 bytes, models M1 and M2): a word record stored twice (the copy
/// is authoritative, byte order reversed, width 4), a block with a prefix copy, four slots with a ring and a self
/// index (M1 regenerates), and four tags that hold the first character of each slot label.
fn linked(edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.0.0");
        f["formats"].as_array_mut().unwrap().push(marks(json!({
            "key": "lk", "name": "Linked", "radio": "Demo",
            "layouts": [{"name": "l", "size": 72, "models": ["M1", "M2"]}]})));
        let region = |key: &str, offset: usize, size: usize, extra: Value| {
            let mut r = marks(
                json!({"key": key, "format": "lk", "layouts": ["l"], "offset": offset,
                "size": size, "kind": "structure", "name": key}),
            );
            for (k, v) in extra.as_object().unwrap() {
                r[k] = v.clone();
            }
            r
        };
        f["regions"].as_array_mut().unwrap().extend([
            region("lk.words", 0, 12, json!({"record": "lk.w"})),
            region(
                "lk.words_copy",
                12,
                12,
                json!({"record": "lk.w", "copy_of": "lk.words", "authority": "copy",
                    "copy_transform": {"kind": "byte_order", "width": 4}}),
            ),
            region("lk.block", 24, 8, json!({"kind": "unknown"})),
            region(
                "lk.head",
                32,
                4,
                json!({"copy_of": "lk.block", "copy_transform": {"kind": "prefix", "length": 4}}),
            ),
            region(
                "lk.slots",
                36,
                32,
                json!({"record": "lk.s", "count": 4, "links": {"base": 1, "regenerate": ["M1"],
                    "ring": {"next": "lk.s.next", "previous": "lk.s.prev", "non_live": 0, "in_use": "lk.s.use"},
                    "self_index": "lk.s.own"}}),
            ),
            region("lk.tags", 68, 4, json!({"record": "lk.t", "count": 4})),
        ]);
        f["records"].as_array_mut().unwrap().extend([
            marks(json!({"key": "lk.w", "name": "W", "size": 12})),
            marks(json!({"key": "lk.s", "name": "S", "size": 8})),
            marks(json!({"key": "lk.t", "name": "T", "size": 1})),
        ]);
        let field = |rec: &str, name: &str, offset: usize, size: usize, ty: &str| {
            marks(
                json!({"key": format!("{rec}.{name}"), "record": rec, "offset": offset, "size": size,
                "type": ty, "kind": "decoded", "doc_key": name}),
            )
        };
        let mut tag = field("lk.t", "tag", 0, 1, "ascii");
        tag["text_copy"] = json!({"of": "lk.s.label", "kind": "first_chars", "chars": 1});
        f["fields"].as_array_mut().unwrap().extend([
            field("lk.w", "gain", 0, 4, "u32le"),
            field("lk.w", "step", 4, 4, "u32le"),
            field("lk.w", "aux", 8, 4, "u32le"),
            field("lk.s", "use", 0, 1, "u8"),
            field("lk.s", "next", 1, 1, "u8"),
            field("lk.s", "prev", 2, 1, "u8"),
            field("lk.s", "own", 3, 1, "u8"),
            field("lk.s", "label", 4, 4, "ascii"),
            tag,
        ]);
        edit(f);
    })
}

fn region_of<'a>(f: &'a mut Value, key: &str) -> &'a mut Value {
    f["regions"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["key"] == key)
        .unwrap()
}

fn field_of<'a>(f: &'a mut Value, key: &str) -> &'a mut Value {
    f["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|r| r["key"] == key)
        .unwrap()
}

#[test]
fn the_copy_and_link_declarations_load_and_are_read_back() {
    let s = build(linked(|_| {})).expect("loads");
    let c = s.region("lk.words_copy").unwrap();
    assert!(c.authority_is_copy());
    let t = c.copy_transform.as_ref().unwrap();
    assert_eq!((t.kind.as_str(), t.width), ("byte_order", Some(4)));
    let h = s.region("lk.head").unwrap();
    assert!(!h.authority_is_copy());
    assert_eq!(h.copy_transform.as_ref().unwrap().length, Some(4));
    let l = s.region("lk.slots").unwrap().links.as_ref().unwrap();
    assert_eq!(
        (l.base, l.regenerate.as_slice()),
        (1, ["M1".to_owned()].as_slice())
    );
    let g = l.ring.as_ref().unwrap();
    assert_eq!(
        (g.next.as_str(), g.non_live, g.in_use.as_deref()),
        ("lk.s.next", 0, Some("lk.s.use"))
    );
    assert_eq!(l.self_index.as_deref(), Some("lk.s.own"));
    let tc = s.field("lk.t.tag").unwrap().text_copy.as_ref().unwrap();
    assert_eq!((tc.of.as_str(), tc.chars), ("lk.s.label", 1));
    // a region without the declarations is as before
    assert!(s.region("lk.block").unwrap().links.is_none());
    assert!(build(demo()).is_ok());
}

#[test]
fn an_inconsistent_copy_or_link_declaration_is_refused_and_names_the_region_or_field() {
    type Mutation = Box<dyn Fn(&mut Value)>;
    let cases: Vec<(&str, &str, Mutation)> = vec![
        (
            "prefix size",
            "lk.head: a prefix copy has size 4, not the declared length 3",
            Box::new(|f| {
                region_of(f, "lk.head")["copy_transform"]["length"] = json!(3);
            }),
        ),
        (
            "prefix not smaller",
            "lk.head: a prefix copy's length 8 is not smaller",
            Box::new(|f| {
                let r = region_of(f, "lk.head");
                r["size"] = json!(8);
                r["copy_transform"]["length"] = json!(8);
            }),
        ),
        (
            "byte order size",
            "lk.words_copy: a byte_order copy has size 8, the original 12",
            Box::new(|f| {
                region_of(f, "lk.words_copy")["size"] = json!(8);
            }),
        ),
        (
            "byte order multiple",
            "lk.words_copy: a byte_order copy of 12 bytes is not a multiple of the width 8",
            Box::new(|f| {
                region_of(f, "lk.words_copy")["copy_transform"]["width"] = json!(8);
            }),
        ),
        (
            "byte order width",
            "lk.words_copy: byte_order width 0 is not 2, 4 or 8",
            Box::new(|f| {
                region_of(f, "lk.words_copy")["copy_transform"]
                    .as_object_mut()
                    .unwrap()
                    .remove("width");
            }),
        ),
        (
            "text copy of a number",
            "field lk.t.tag: a text_copy pairs two text fields",
            Box::new(|f| {
                field_of(f, "lk.t.tag")["text_copy"]["of"] = json!("lk.s.use");
            }),
        ),
        (
            "text copy too long",
            "field lk.t.tag: text_copy of 2 characters does not fit",
            Box::new(|f| {
                field_of(f, "lk.t.tag")["text_copy"]["chars"] = json!(2);
            }),
        ),
        (
            "text copy counts",
            "text_copy: the regions lk.tags and lk.slots have different counts",
            Box::new(|f| {
                region_of(f, "lk.slots")["count"] = json!(3);
            }),
        ),
        (
            "truncated copy authoritative",
            "lk.head: a truncated copy cannot be authoritative",
            Box::new(|f| {
                region_of(f, "lk.head")["authority"] = json!("copy");
            }),
        ),
        (
            "unknown authority",
            "/regions/",
            Box::new(|f| {
                region_of(f, "lk.head")["authority"] = json!("both");
            }),
        ),
        (
            "ring field not an integer",
            "region lk.slots: ring next lk.s.label is not an integer field of the record lk.s",
            Box::new(|f| {
                region_of(f, "lk.slots")["links"]["ring"]["next"] = json!("lk.s.label");
            }),
        ),
        (
            "self index not an integer",
            "region lk.slots: self_index lk.t.tag is not an integer field of the record lk.s",
            Box::new(|f| {
                region_of(f, "lk.slots")["links"]["self_index"] = json!("lk.t.tag");
            }),
        ),
        (
            "links without a count",
            "region lk.words: links need a counted region",
            Box::new(|f| {
                region_of(f, "lk.words")["links"] =
                    json!({"regenerate": [], "self_index": "lk.w.gain"});
            }),
        ),
        (
            "regenerate model not listed",
            "region lk.slots: regenerate lists model M9, which no layout of lk lists",
            Box::new(|f| {
                region_of(f, "lk.slots")["links"]["regenerate"] = json!(["M1", "M9"]);
            }),
        ),
    ];
    for (name, want, edit) in cases {
        let e = err(build(linked(|f| edit(f))));
        assert!(e.contains(want), "{name}: {e}");
    }
}

// ------------------------------------------------------------------------------ copy_of across an embedded format

/// The demo spec with a second format `demo_outer` that embeds `demo_image`: a head (4), the embedded image (16, layout
/// `image`) and a mirror (12) that repeats the body of the image.
fn outer(mirror: Value) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |v| {
        v["formats"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo_outer", "name": "Demo outer", "radio": "Demo", "embeds": "demo_image",
            "layouts": [{"name": "image", "size": 32}]
        })));
        v["regions"].as_array_mut().unwrap().extend([
            marks(
                json!({"key": "demo_outer.head", "format": "demo_outer", "layouts": ["image"],
                "offset": 0, "size": 4, "kind": "unknown", "name": "Head"}),
            ),
            marks(
                json!({"key": "demo_outer.image", "format": "demo_outer", "layouts": ["image"],
                "offset": 4, "size": 16, "kind": "structure", "name": "Image"}),
            ),
            marks(
                json!({"key": "demo_outer.mirror", "format": "demo_outer", "layouts": ["image"],
                "offset": 20, "size": 12, "kind": "structure", "name": "Mirror"}),
            ),
        ]);
        let m = &mut v["regions"][5];
        for (k, x) in mirror.as_object().unwrap() {
            m[k] = x.clone();
        }
    })
}

fn mirror_of(original: &str) -> Value {
    json!({"copy_of": original})
}

#[test]
fn a_copy_of_a_region_of_the_embedded_format_of_equal_size_loads() {
    let s = build(outer(mirror_of("demo_image.body"))).expect("loads");
    assert_eq!(s.embedded_offset("demo_outer", "image"), Some(4));
    assert_eq!(
        s.embedded_slot("demo_outer", "image").unwrap().0,
        "demo_image"
    );
    assert_eq!(s.embedded_offset("demo_image", "image"), None);
    assert_eq!(s.embedded_offset("demo_outer", "nope"), None);
    // a byte order transform of a width that divides the size is allowed
    let files = outer(json!({"copy_of": "demo_image.body",
        "copy_transform": {"kind": "byte_order", "width": 4}}));
    build(files).expect("a byte_order copy loads");
}

#[test]
fn every_other_cross_format_copy_is_refused_with_the_key_and_the_reason() {
    let key = "demo_outer.mirror";
    let cases: Vec<(&str, Vec<(&'static str, Value)>)> = vec![
        ("not a region of the spec", outer(mirror_of("nope"))),
        ("size", outer(mirror_of("demo_image.head"))),
        (
            "authority",
            outer(json!({"copy_of": "demo_image.body", "authority": "copy"})),
        ),
        (
            "not in layout",
            with(
                outer(json!({"copy_of": "demo_image.body_big", "size": 28})),
                "fields.json",
                |v| v["formats"][1]["layouts"][0]["size"] = json!(48),
            ),
        ),
        (
            "embedded part",
            with(outer(mirror_of("demo_image.body")), "fields.json", |v| {
                v["regions"][4]["kind"] = json!("unknown");
            }),
        ),
    ];
    for (why, files) in cases {
        let e = err(build(files));
        assert!(e.contains(key) && e.contains(why), "{why}: {e}");
    }
}

#[test]
fn a_copy_across_the_embedding_in_the_wrong_direction_or_deeper_is_refused() {
    // the embedded format copies a region of the format that embeds it
    let e = err(build(with(outer(json!({})), "fields.json", |v| {
        v["regions"][1]["copy_of"] = json!("demo_outer.head")
    })));
    assert!(
        e.contains("demo_image.body") && e.contains("not embed"),
        "{e}"
    );
    // an embedding two levels deep
    let e = err(build(with(outer(json!({})), "fields.json", |v| {
        v["formats"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo_top", "name": "Demo top", "radio": "Demo", "embeds": "demo_outer",
            "layouts": [{"name": "image", "size": 44}]
        })));
        v["regions"].as_array_mut().unwrap().extend([
            marks(
                json!({"key": "demo_top.outer", "format": "demo_top", "layouts": ["image"],
                    "offset": 0, "size": 32, "kind": "structure", "name": "Outer"}),
            ),
            marks(
                json!({"key": "demo_top.mirror", "format": "demo_top", "layouts": ["image"],
                    "offset": 32, "size": 12, "kind": "structure", "name": "Mirror",
                    "copy_of": "demo_image.body"}),
            ),
        ]);
    })));
    assert!(
        e.contains("demo_top.mirror") && e.contains("not embed"),
        "{e}"
    );
}

/// A block of 16 bytes that is larger than the 4-byte region it copies, declared as two adjacent regions: the copy
/// of `demo_image.head` and 12 own bytes, in the given order. The layout is 36 bytes: head (4), image (16), block (16).
fn split_block(own_first: bool) -> Vec<(&'static str, Value)> {
    with(outer(json!({})), "fields.json", |v| {
        v["formats"][1]["layouts"][0]["size"] = json!(36);
        let (copy_at, own_at) = if own_first { (32, 20) } else { (20, 24) };
        let regions = v["regions"].as_array_mut().unwrap();
        regions.pop();
        regions.extend([
            marks(
                json!({"key": "demo_outer.block_copy", "format": "demo_outer", "layouts": ["image"],
                "offset": copy_at, "size": 4, "kind": "structure", "name": "Block copy",
                "copy_of": "demo_image.head"}),
            ),
            marks(
                json!({"key": "demo_outer.block_own", "format": "demo_outer", "layouts": ["image"],
                "offset": own_at, "size": 12, "kind": "unknown", "name": "Block own"}),
            ),
        ]);
    })
}

#[test]
fn a_block_larger_than_its_original_loads_as_a_copy_region_and_an_own_region_in_either_order() {
    for own_first in [false, true] {
        let s = build(split_block(own_first)).expect("the split block loads");
        // the own region is not taken for the embedded part
        assert_eq!(s.embedded_offset("demo_outer", "image"), Some(4));
        let (e, slot) = s.embedded_slot("demo_outer", "image").unwrap();
        assert_eq!((e, slot.key.as_str()), ("demo_image", "demo_outer.image"));
        let copy = s.region("demo_outer.block_copy").unwrap();
        assert_eq!(copy.copy_of.as_deref(), Some("demo_image.head"));
        assert!(copy.copy_transform.is_none() && !copy.authority_is_copy());
    }
}

#[test]
fn the_one_region_form_of_a_larger_block_is_refused_with_the_advice_to_split() {
    let one = with(outer(json!({})), "fields.json", |v| {
        v["formats"][1]["layouts"][0]["size"] = json!(36);
        let m = &mut v["regions"][5];
        m["size"] = json!(16);
        m["copy_of"] = json!("demo_image.head");
    });
    let e = err(build(one));
    for want in [
        "demo_outer.mirror",
        "demo_image.head",
        "must have equal size",
        "the copy has 16 bytes, the original 4",
        "split the region",
    ] {
        assert!(e.contains(want), "{want}: {e}");
    }
    // a copy that is smaller than its original has no advice to split
    let small = with(outer(json!({})), "fields.json", |v| {
        v["regions"][5]["size"] = json!(2);
        v["regions"][5]["copy_of"] = json!("demo_image.body");
        v["formats"][1]["layouts"][0]["size"] = json!(34);
    });
    let e = err(build(small));
    assert!(
        e.contains("must have equal size") && !e.contains("split"),
        "{e}"
    );
}

// ---------------------------------------------------------------------------------------------- in_use (0.1.15)

/// The demo spec whose body is six two-byte items (a value byte and a live byte), a bitmap in the head, and `edit`.
fn in_use_files(declaration: Value, edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(demo(), "fields.json", |f| {
        f["schema_version"] = json!("1.0.0");
        f["regions"][1]["kind"] = json!("decoded");
        f["regions"][1]["record"] = json!("demo.item");
        f["regions"][1]["count"] = json!(6);
        f["fields"][4]["type"] = json!("u8");
        f["fields"][4]["size"] = json!(1);
        let fields = f["fields"].as_array_mut().unwrap();
        fields.push(marks(
            json!({"key": "demo.item.live", "record": "demo.item", "offset": 1, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "live"}),
        ));
        fields.push(marks(
            json!({"key": "demo.head.used", "record": "demo.head", "offset": 2, "size": 2,
            "type": "bitmap", "kind": "decoded", "doc_key": "used"}),
        ));
        f["regions"][1]["in_use"] = marks(declaration);
        edit(f);
    })
}

fn in_use_err(declaration: Value, edit: impl FnOnce(&mut Value)) -> String {
    err(build(in_use_files(declaration, edit)))
}

#[test]
fn a_valid_in_use_declaration_loads() {
    for d in [
        json!({"bitmap": "demo.head.used"}),
        json!({"field": "demo.item.live"}),
    ] {
        let s = build(in_use_files(d.clone(), |_| {})).expect("loads");
        let u = s.region("demo_image.body").unwrap().in_use.clone().unwrap();
        assert_eq!(u.bitmap.is_some(), d.get("bitmap").is_some());
        assert_eq!(u.field.is_some(), d.get("field").is_some());
    }
    // a slot table whose live path ends in the doc_key of the bitmap, a ring that names the same field
    build(in_use_files(json!({"bitmap": "demo.head.used"}), |f| {
        f["tables"] = json!([marks(json!({
            "key": "demo.items", "path": "items", "record": "demo.item", "identity": "slot",
            "live": "slots.used"
        }))]);
    }))
    .expect("the bitmap matches the live path");
    build(in_use_files(json!({"field": "demo.item.live"}), |f| {
        f["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.item.next", "record": "demo.item", "offset": 0, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "next"})));
        f["regions"][1]["links"] = json!({"regenerate": [], "ring":
            {"next": "demo.item.next", "previous": "demo.item.next", "non_live": 0, "in_use": "demo.item.live"}});
    }))
    .expect("the field is the ring's in_use");
}

#[test]
fn a_wrong_in_use_declaration_is_refused_and_names_the_region() {
    let bad =
        |m: String, what: &str| assert!(m.contains("demo_image.body") && m.contains(what), "{m}");
    // no count
    bad(
        in_use_err(json!({"field": "demo.item.live"}), |f| {
            f["regions"][1].as_object_mut().unwrap().remove("count");
        }),
        "counted",
    );
    // not a bitmap field
    bad(
        in_use_err(json!({"bitmap": "demo.head.count"}), |_| {}),
        "not a bitmap",
    );
    // a bitmap whose record no region holds without a count
    bad(
        in_use_err(json!({"bitmap": "demo.item.map"}), |f| {
            f["fields"].as_array_mut().unwrap().push(marks(json!({
                "key": "demo.item.map", "record": "demo.item", "offset": 0, "size": 1,
                "type": "bitmap", "kind": "decoded", "doc_key": "map"})));
        }),
        "no region",
    );
    // fewer bits than the count
    bad(
        in_use_err(json!({"bitmap": "demo.head.used"}), |f| {
            f["regions"][1]["count"] = json!(17);
        }),
        "fewer than the count",
    );
    // a field of another record, and a field that is no integer
    bad(
        in_use_err(json!({"field": "demo.head.count"}), |_| {}),
        "not an integer or bits field",
    );
    bad(
        in_use_err(json!({"field": "demo.item.txt"}), |f| {
            f["fields"].as_array_mut().unwrap().push(marks(json!({
                "key": "demo.item.txt", "record": "demo.item", "offset": 0, "size": 1,
                "type": "ascii", "kind": "decoded", "doc_key": "txt"})));
        }),
        "not an integer or bits field",
    );
    // the bitmap against the live path of the slot table
    bad(
        in_use_err(json!({"bitmap": "demo.head.used"}), |f| {
            f["tables"] = json!([marks(json!({
                "key": "demo.items", "path": "items", "record": "demo.item", "identity": "slot",
                "live": "slots.other"
            }))]);
        }),
        "live path",
    );
    // the field against the ring's in_use field
    bad(
        in_use_err(json!({"field": "demo.item.live"}), |f| {
            f["fields"].as_array_mut().unwrap().push(marks(json!({
                "key": "demo.item.other", "record": "demo.item", "offset": 0, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "other"})));
            f["regions"][1]["links"] = json!({"regenerate": [], "ring":
                {"next": "demo.item.other", "previous": "demo.item.other", "non_live": 0, "in_use": "demo.item.other"}});
        }),
        "links.ring",
    );
    // the schema refuses both, neither and an unknown property
    for d in [
        json!({"bitmap": "demo.head.used", "field": "demo.item.live"}),
        json!({}),
        json!({"field": "demo.item.live", "x": 1}),
    ] {
        let e = in_use_err(d, |_| {});
        assert!(e.contains("fields.schema.json"), "{e}");
    }
}

// ---------------------------------------------------------------------------------------------- value_select (0.1.16)

/// The demo spec at `version`, with the enums `demo.sel_a` and `demo.sel_b`, `demo.head.count` selected by the mode
/// nibble of the head, and `edit`.
fn select_files(
    version: &str,
    vs: Value,
    edit: impl FnOnce(&mut Value),
) -> Vec<(&'static str, Value)> {
    let version = version.to_owned();
    let mut files = with(demo(), "fields.json", |f| {
        f["schema_version"] = json!(version);
        f["fields"][3]["value_select"] = vs;
        edit(f);
    });
    files = with(files, "enums.json", |e| {
        let list = e["enums"].as_array_mut().unwrap();
        list.push(marks(
            json!({"key": "demo.sel_a", "name": "A", "values": [{"value": 1, "name": "A1"}]}),
        ));
        list.push(marks(
            json!({"key": "demo.sel_b", "name": "B", "values": [{"value": 5, "name": "B5"}]}),
        ));
    });
    files
}

fn good_select() -> Value {
    json!({"selector": "demo.head.mode", "cases": [
        {"value": 0, "enum": "demo.sel_a"},
        {"value": 1, "offset": 4},
        {"value": 2, "enum": "demo.sel_b", "offset": -3, "name": "shifted"}]})
}

fn select_err(vs: Value, edit: impl FnOnce(&mut Value)) -> String {
    err(build(select_files("1.0.0", vs, edit)))
}

#[test]
fn a_value_select_with_three_kinds_of_case_loads() {
    let s = build(select_files("1.0.0", good_select(), |_| {})).expect("loads");
    let vs = s
        .field("demo.head.count")
        .unwrap()
        .value_select
        .clone()
        .unwrap();
    assert_eq!(vs.cases.len(), 3);
    assert_eq!(vs.case(2).unwrap().offset, Some(-3));
    assert!(vs.case(7).is_none());
    // below 0.1.16 the property is refused and says what it needs
    let e = crate::schema::check_property_version(
        "fields.json",
        "0.1.15",
        (0, 1, 16),
        "value_select",
        Some("demo.head.count"),
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("value_select") && e.contains("0.1.16"), "{e}");
}

#[test]
fn a_value_select_with_a_fault_is_refused_with_the_field_named() {
    let with_cases = |c: Value| json!({"selector": "demo.head.mode", "cases": c});
    for (vs, needle) in [
        (
            json!({"selector": "demo.nope", "cases": [{"value": 0, "offset": 1}]}),
            "unknown selector",
        ),
        (
            json!({"selector": "demo.head.count", "cases": [{"value": 0, "offset": 1}]}),
            "cycle",
        ),
        (
            with_cases(json!([{"value": 0, "enum": "demo.nope"}])),
            "unknown enum",
        ),
        (
            with_cases(json!([{"value": 0, "offset": 1}, {"value": 0, "offset": 2}])),
            "two cases",
        ),
    ] {
        let e = select_err(vs, |_| {});
        assert!(
            e.contains("demo.head.count") && e.contains(needle),
            "{needle}: {e}"
        );
    }
    // a case with neither enum nor offset, with the schema check bypassed
    let mut s = build(select_files("1.0.0", good_select(), |_| {})).unwrap();
    let ix = s
        .fields
        .iter()
        .position(|f| f.key == "demo.head.count")
        .unwrap();
    s.fields[ix].value_select.as_mut().unwrap().cases[1].offset = None;
    let e = s.check_value_select(&s.fields[ix]).unwrap_err().to_string();
    assert!(
        e.contains("demo.head.count") && e.contains("neither enum nor offset"),
        "{e}"
    );
    // enum together with value_select
    let e = select_err(good_select(), |f| {
        f["fields"][3]["enum"] = json!("demo.magic")
    });
    assert!(e.contains("demo.head.count") && e.contains("enum"), "{e}");
    // the selected field is no integer
    let e = select_err(good_select(), |f| {
        f["fields"][3]["type"] = json!("bytes");
    });
    assert!(e.contains("demo.head.count"), "{e}");
    // a selector with a count is no stored integer
    let e = select_err(
        json!({"selector": "demo.item.v", "cases": [{"value": 0, "offset": 1}]}),
        |f| f["fields"][4]["count"] = json!(1),
    );
    assert!(e.contains("not a stored integer"), "{e}");
}

#[test]
fn selector_chains_end_and_cycles_are_refused() {
    // count (selected by mode) is the selector of rest? rest is a plain bits field, so build the chain on mode itself
    let chain = |edit: fn(&mut Value)| {
        build(select_files(
            "1.0.0",
            json!({"selector": "demo.head.rest", "cases": [{"value": 0, "offset": 1}]}),
            edit,
        ))
    };
    // count <- rest <- mode: acyclic
    chain(|f| {
        f["fields"][2]["value_select"] =
            json!({"selector": "demo.head.mode", "cases": [{"value": 0, "offset": 2}]});
    })
    .expect("a chain of two selectors loads");
    // count <- rest <- mode <- count: three-field cycle
    let e = err(chain(|f| {
        f["fields"][2]["value_select"] =
            json!({"selector": "demo.head.mode", "cases": [{"value": 0, "offset": 2}]});
        f["fields"][1]["value_select"] =
            json!({"selector": "demo.head.count", "cases": [{"value": 0, "offset": 2}]});
    }));
    assert!(e.contains("cycle"), "{e}");
    // count <- rest <- count: two-field cycle
    let e = err(chain(|f| {
        f["fields"][2]["value_select"] =
            json!({"selector": "demo.head.count", "cases": [{"value": 0, "offset": 2}]});
    }));
    assert!(e.contains("cycle"), "{e}");
}

#[test]
fn a_selector_in_another_record_must_be_placed_once() {
    // the item record sits in the body of layout image, six times; its field v is selected by the head's mode
    let placed = |edit: fn(&mut Value)| {
        build(select_files("1.0.0", Value::Null, |f| {
            f["fields"][3]
                .as_object_mut()
                .unwrap()
                .remove("value_select");
            f["regions"][1]["kind"] = json!("decoded");
            f["regions"][1]["record"] = json!("demo.item");
            f["regions"][1]["count"] = json!(6);
            f["fields"][4]["value_select"] =
                json!({"selector": "demo.head.mode", "cases": [{"value": 0, "offset": 1}]});
            edit(f);
        }))
    };
    placed(|_| {}).expect("a selector placed once loads");
    // the head is placed twice in layout image
    let e = err(placed(|f| {
        let mut again = f["regions"][0].clone();
        again["key"] = json!("demo_image.head2");
        f["regions"].as_array_mut().unwrap().push(again);
    }));
    assert!(
        e.contains("demo.item.v") && e.contains("exactly once"),
        "{e}"
    );
    // the head carries a count
    let e = err(placed(|f| f["regions"][0]["count"] = json!(1)));
    assert!(e.contains("exactly once"), "{e}");
}

// ------------------------------------------------------------------------------------- list rules of schema 1.2.0

/// [`with_rules`] at `version`, with a counted field `members` that a second reference reads.
fn with_list(version: &'static str) -> Vec<(&'static str, Value)> {
    with(with_rules(), "fields.json", |f| {
        f["schema_version"] = json!(version);
        f["records"].as_array_mut().unwrap().push(marks(
            json!({"key": "demo.list", "name": "List", "size": 2}),
        ));
        f["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.list.members", "record": "demo.list", "offset": 0, "size": 1, "count": 2,
            "type": "u8", "kind": "decoded", "doc_key": "members"
        })));
        f["references"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.r_members", "field": "demo.list.members", "path": "lists.*.members",
            "table": "demo.items", "none": [255], "on_delete": "clear"
        })));
    })
}

/// The key that uses a property, the property, and the change that adds it.
type ListRule = (&'static str, &'static str, fn(&mut Value));

/// The five uses of the four properties. Each is on an entry that is not the first of its list, except the table (see
/// the test of the second table).
fn list_rules() -> Vec<ListRule> {
    vec![
        ("demo.items", "capacity", |f| {
            f["tables"][0]["capacity"] = json!(6)
        }),
        ("demo.items", "capacity", |f| {
            f["tables"][0]["capacity"] = json!([{"models": ["D1"], "capacity": 6}])
        }),
        ("demo.list.members", "min_members", |f| {
            f["fields"][5]["min_members"] = json!({"count": 1, "below": "refuse"})
        }),
        ("demo.r_members", "tag", |f| {
            f["references"][1]["tag"] = json!({"field": "demo.head.count", "value": 1})
        }),
        ("demo.r_members", "eligible", |f| {
            f["references"][1]["eligible"] =
                json!([{"field": "demo.item.v", "op": "eq", "value": 1}])
        }),
    ]
}

fn list_err(version: &'static str, edit: impl FnOnce(&mut Value)) -> String {
    err(build(with(with_list(version), "fields.json", edit)))
}

#[test]
fn list_rules_below_1_2_0_name_the_version_they_need() {
    for version in ["1.0.0", "1.1.0"] {
        for (key, property, edit) in list_rules() {
            let e = list_err(version, edit);
            let want = format!(
                "fields.json: {key} uses {property}, which needs schema_version 1.2.0 (the file declares {version})"
            );
            assert!(e.ends_with(&want), "{e}");
        }
    }
}

/// [`with_list`] at 1.2.0 whose member list takes only targets that meet `eligible`.
fn eligible(eligible: Value) -> Vec<(&'static str, Value)> {
    with(with_list("1.2.0"), "fields.json", |f| {
        f["references"][1]["eligible"] = eligible
    })
}

#[test]
fn every_operator_loads_on_an_untagged_and_a_tagged_reference() {
    for version in ["1.2.0", "1.2.7"] {
        for (op, key, value) in [
            ("eq", "value", json!(1)),
            ("ne", "value", json!(1)),
            ("in", "values", json!([1, 2])),
            ("not_in", "values", json!([1])),
        ] {
            let condition = json!([{"field": "demo.item.v", "op": op, key: value}]);
            for tagged in [false, true] {
                let spec = build(with(with_list(version), "fields.json", |f| {
                    f["references"][1]["eligible"] = condition.clone();
                    if tagged {
                        f["references"][1]["tag"] = json!({"field": "demo.head.count", "value": 1});
                    }
                }));
                // the tag field must sit beside the value; a refusal of the tag is not one of the condition
                match spec {
                    Ok(s) => {
                        let c = &s.references[1].eligible[0];
                        assert_eq!(
                            (c.field.as_str(), c.comparison.op.as_str()),
                            ("demo.item.v", op)
                        );
                    }
                    Err(e) => assert!(tagged && !e.to_string().contains("eligible"), "{e}"),
                }
            }
        }
    }
}

#[test]
fn a_condition_that_no_target_can_be_judged_by_is_refused_with_both_keys() {
    let eq = |field: &str, value: Value| json!([{"field": field, "op": "eq", "value": value}]);
    for (condition, why) in [
        (eq("demo.item.nope", json!(1)), "unknown field"),
        (
            eq("demo.head.count", json!(1)),
            "not a field of the record of the target table",
        ),
        (eq("demo.item.v", json!("x")), "not a number"),
    ] {
        let field = condition[0]["field"].as_str().unwrap().to_owned();
        let e = err(build(eligible(condition)));
        assert!(
            e.contains(&format!(
                "reference demo.r_members: eligible field {field}: "
            )) && e.contains(why),
            "{e}"
        );
    }
    for (property, value, why) in [
        ("secret", json!(true), "secret"),
        ("doc_key", Value::Null, "no document key"),
        ("count", json!(1), "count"),
        ("doc_part", json!(1), "part of a value"),
        (
            "value_select",
            json!({"selector": "demo.head.count", "cases": [{"value": 0, "offset": 0}]}),
            "value_select",
        ),
    ] {
        let docs = with(eligible(eq("demo.item.v", json!(1))), "fields.json", |f| {
            let field = f["fields"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|x| x["key"] == "demo.item.v")
                .unwrap();
            if value.is_null() {
                field.as_object_mut().unwrap().remove(property);
                // the sort rule of the table would be refused first
                f["tables"][0].as_object_mut().unwrap().remove("sort");
            } else {
                field[property] = value.clone();
            }
        });
        let e = err(build(docs));
        assert!(
            e.contains("reference demo.r_members: eligible field demo.item.v: ") && e.contains(why),
            "{e}"
        );
    }
}

#[test]
fn the_schema_check_comes_before_the_list_rules() {
    let e = list_err("1.2.0", |f| f["tables"][0]["capacity"] = json!(0));
    assert!(e.contains("does not follow fields.schema.json"), "{e}");
}

#[test]
fn a_dictionary_without_the_list_rules_loads_as_before() {
    for version in ["1.1.0", "1.2.0"] {
        build(with_list(version)).expect("tables, references and a counted field load");
        // the `tag` of a union and of its cases is another property
        build(with(demo(), "fields.json", |f| {
            f["schema_version"] = json!(version);
            f["fields"][0]["type"] = json!("union");
            f["fields"][0]["union"] =
                json!({"tag": "demo.head.count", "cases": [{"tag": 1, "record": "demo.item"}]});
        }))
        .expect("a union loads");
    }
}

#[path = "list_rule_tests.rs"]
mod list_rule_tests;

#[path = "table_name_tests.rs"]
mod table_name_tests;

#[path = "tests/unset.rs"]
mod unset;

/// A constant and a fixed entry hold only a number that the field stores exactly.
#[test]
fn a_constant_or_fixed_number_must_be_a_step_of_the_field() {
    // (changes of the field demo.item.v, good values, refused values)
    let cases: Vec<(Value, Vec<Value>, Vec<Value>)> = vec![
        (
            json!({"type": "s16le", "scale": 0.5, "range": {"min": 0, "max": 20}}),
            vec![json!(10.5), json!(10)],
            vec![json!(10.3)],
        ),
        (
            json!({"scale": 5, "bias": 2, "default": 2, "range": {"min": 2, "max": 200}}),
            vec![json!(12), json!(7)],
            vec![json!(10), json!(13)],
        ),
        (
            json!({"zero_value": "none", "scale": 5, "default": 5, "range": {"min": 5, "max": 50}}),
            vec![json!("none"), json!(10)],
            vec![json!(11)],
        ),
    ];
    for (n, (change, good, bad)) in cases.iter().enumerate() {
        let edit = |f: &mut Value| {
            for (k, x) in change.as_object().unwrap() {
                f["fields"][4][k] = x.clone();
            }
        };
        let constant = |x: &Value| {
            let mut r = item_rule(json!([]));
            r["constants"] = json!([{"to": "demo.item.v", "to_path": "items[].v", "value": x}]);
            load_list_rule_with(r, edit)
        };
        let fixed = |x: &Value| {
            load_list_rule_with(
                item_rule(json!([{"list": "items", "entry": {"index": 5, "v": x}}])),
                edit,
            )
        };
        for x in good {
            constant(x).unwrap_or_else(|e| panic!("case {n}: constant {x}: {e}"));
            fixed(x).unwrap_or_else(|e| panic!("case {n}: fixed {x}: {e}"));
        }
        for x in bad {
            for (what, r) in [("constant", constant(x)), ("fixed", fixed(x))] {
                let e = r.err().map(|e| e.to_string()).unwrap_or_default();
                assert!(
                    e.contains("rule from_other") && e.contains("not accepted by field"),
                    "case {n}: {what} {x}: {e}"
                );
            }
        }
    }
}

/// A fixed entry takes the value forms of a field with an enum, of a text in parts and of a key of the pack.
#[test]
fn a_fixed_entry_takes_flags_texts_parts_and_keys_of_the_pack() {
    let entry = |e: Value, ty: &str, size: u64| {
        let mut e = e;
        e["index"] = json!(5);
        load_list_rule_with(
            item_rule(json!([{"list": "items", "entry": e}])),
            |f: &mut Value| {
                if ty != "u8" {
                    f["fields"][4]["type"] = json!(ty);
                    f["fields"][4]["size"] = json!(size);
                    f["fields"][4]["enum"] = json!("demo.magic");
                    f["fields"][4].as_object_mut().unwrap().remove("range");
                }
            },
        )
    };
    // a flag with an enum: true and false, and an enum name
    entry(json!({"v": true}), "flag", 1).expect("true for a flag with an enum");
    entry(json!({"v": false}), "flag", 1).expect("false for a flag with an enum");
    // a text and a bytes value for a field with an enum
    entry(json!({"v": "plain text"}), "ascii", 2).expect("a text for a field with an enum");
    entry(json!({"v": "ONE"}), "ascii", 2).expect("an enum name");
    entry(json!({"v": "4142"}), "bytes", 2).expect("a bytes value for a field with an enum");
    // the enum field of the list keeps its enum names, and a key that no field has goes to the pack
    entry(json!({"e": "ONE"}), "u8", 1).expect("an enum name");
    entry(json!({"nope": "x"}), "u8", 1).expect("a key of the pack");
    let e = err(entry(json!({"v": "zz"}), "bytes", 2));
    assert!(e.contains("not accepted by field demo.item.v"), "{e}");
}

#[test]
fn a_fixed_entry_takes_a_text_that_the_file_stores_in_parts() {
    let parts = |f: &mut Value| {
        for (n, mask) in ["0x0F", "0xF0"].into_iter().enumerate() {
            f["fields"].as_array_mut().unwrap().push(marks(json!({
                "key": format!("demo.item.p{n}"), "record": "demo.item", "offset": 3, "size": 1,
                "mask": mask, "type": "bits", "kind": "decoded", "doc_key": "nm", "doc_part": n,
                "doc_join": ""})));
        }
    };
    let entry = |v: Value| {
        load_list_rule_with(
            item_rule(json!([{"list": "items", "entry": {"index": 5, "nm": v}}])),
            parts,
        )
    };
    entry(json!("ab")).unwrap_or_else(|e| panic!("{e}"));
}
