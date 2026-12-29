use serde_json::json;

use super::*;
use crate::testkit::mini;

fn params() -> Params {
    Params::from([("model".to_owned(), json!("M1"))])
}

fn default_image() -> Vec<u8> {
    mini::image("M1", [(1000, 0, b'.'); 4], [0x5A; 4])
}

fn kit_with(f: impl FnOnce(&mut Value)) -> crate::pack::Kit {
    mini::kit(vec![mini::pack(
        "mini",
        mini::edit(mini::files(), "fields.json", f),
    )])
}

fn err(r: Result<(Vec<u8>, Vec<Note>)>) -> String {
    r.expect_err("a refusal").to_string()
}

#[test]
fn a_build_from_defaults_with_an_empty_document_is_the_expected_image_with_its_notes() {
    let (kit, _) = mini::default_kit();
    let (bytes, notes) = kit
        .build_from_defaults("mini", "mini_image", "M1", &params(), &json!({}))
        .unwrap();
    assert_eq!(bytes, default_image());
    let paths: Vec<&str> = notes.iter().map(|n| n.path.as_str()).collect();
    assert_eq!(
        paths,
        [
            "mini.header.level",
            "mini.header.magic",
            "mini.header.mode",
            "mini.header.model",
            "mini.header.name",
            "mini.header.pin",
            "mini.row.freq",
            "mini.row.mode",
            "mini.row.tag",
            "mini_image.tail"
        ]
    );
    assert!(notes.iter().all(|n| n.code == code::DEFAULTED));
    let pin = &notes[5];
    assert_eq!((&pin.from, &pin.to), (&Value::Null, &Value::Null));
    assert_eq!(notes[3].to, json!("M1"));
    assert_eq!(notes[9].to, json!("0x5A"));
    // the same inputs, the same bytes and notes
    let again = kit
        .build_from_defaults("mini", "mini_image", "M1", &params(), &json!({}))
        .unwrap();
    assert_eq!((again.0, again.1), (bytes, notes));
}

#[test]
fn the_document_is_merged_over_the_defaults_and_reads_back() {
    let (kit, _) = mini::default_kit();
    let doc = json!({"header": {"name": "ab"}, "rows": [{"freq": 5, "mode": "c"}, {"tag": "z"}]});
    let (bytes, _) = kit
        .build_from_defaults("mini", "mini_image", "M1", &params(), &doc)
        .unwrap();
    let parsed = kit.parse(&bytes).unwrap();
    let out = parsed.export(ExportOptions::default()).unwrap();
    assert_eq!(out["header"]["name"], "ab");
    assert_eq!(out["rows"][0]["freq"], 5);
    assert_eq!(out["rows"][0]["mode"], "c");
    assert_eq!(out["rows"][1]["tag"], "z");
    assert_eq!(out["rows"][2]["freq"], 1000);
}

#[test]
fn a_format_that_does_not_declare_it_is_refused_by_format() {
    let kit = kit_with(|f| f["formats"][0]["build_from_defaults"] = json!(false));
    let e = err(kit.build_from_defaults("mini", "mini_image", "M1", &params(), &json!({})));
    assert!(
        e.contains("mini_image") && e.contains("build_from_defaults"),
        "{e}"
    );
    let e = err(kit.build_from_defaults("mini", "nope", "M1", &params(), &json!({})));
    assert!(e.contains("nope"), "{e}");
    let e = err(kit.build_from_defaults("nope", "mini_image", "M1", &params(), &json!({})));
    assert!(e.contains("nope"), "{e}");
}

#[test]
fn a_field_without_a_default_must_be_supplied_by_the_document_in_every_instance() {
    let kit = kit_with(|f| {
        f["fields"][6].as_object_mut().unwrap().remove("default");
    });
    let e = err(kit.build_from_defaults("mini", "mini_image", "M1", &params(), &json!({})));
    assert!(e.contains("mini.row.freq"), "{e}");
    let two = json!({"rows": [{"freq": 1}, {"freq": 2}]});
    let e = err(kit.build_from_defaults("mini", "mini_image", "M1", &params(), &two));
    assert!(e.contains("mini.row.freq"), "{e}");
    let all = json!({"rows": [{"freq": 1}, {"freq": 2}, {"freq": 3}, {"freq": 4}]});
    let (bytes, notes) = kit
        .build_from_defaults("mini", "mini_image", "M1", &params(), &all)
        .unwrap();
    assert_eq!(&bytes[10..12], 1u16.to_be_bytes());
    assert!(notes.iter().all(|n| n.path != "mini.row.freq"));
}

#[test]
fn a_parameter_the_caller_did_not_give_is_refused_by_name() {
    let (kit, _) = mini::default_kit();
    let e = err(kit.build_from_defaults("mini", "mini_image", "M1", &Params::new(), &json!({})));
    assert!(e.contains("\"model\""), "{e}");
}

#[test]
fn a_model_without_a_layout_is_refused() {
    let (kit, _) = mini::default_kit();
    let e = err(kit.build_from_defaults("mini", "mini_image", "M9", &params(), &json!({})));
    assert!(e.contains("M9") && e.contains("mini_image"), "{e}");
}

#[test]
fn an_unused_region_without_a_fill_needs_the_document() {
    let kit = kit_with(|f| {
        f["regions"][2].as_object_mut().unwrap().remove("fill");
    });
    let e = err(kit.build_from_defaults("mini", "mini_image", "M1", &params(), &json!({})));
    assert!(e.contains("mini_image.tail"), "{e}");
    let doc = json!({"unknown_hex": [{"name": "tail", "offset": 26, "length": 4, "unknown_hex": "01020304"}]});
    let (bytes, notes) = kit
        .build_from_defaults("mini", "mini_image", "M1", &params(), &doc)
        .unwrap();
    assert_eq!(&bytes[26..], [1, 2, 3, 4]);
    assert!(notes.iter().all(|n| n.path != "mini_image.tail"));
    // a part of the region is not enough
    let part = json!({"unknown_hex": [{"name": "t", "offset": 26, "length": 2, "zero": true}]});
    assert!(
        err(kit.build_from_defaults("mini", "mini_image", "M1", &params(), &part)).contains("tail")
    );
}

#[test]
fn a_document_of_another_model_is_refused_after_the_template() {
    let (kit, _) = mini::default_kit();
    let doc = json!({"header": {"model_code": "M2"}});
    let e = err(kit.build_from_defaults("mini", "mini_image", "M1", &params(), &doc));
    assert!(
        e.contains("model") && !e.contains("M2") && !e.contains("M1"),
        "{e}"
    );
}

#[test]
fn the_helpers_read_ranges_keys_and_sections() {
    let spec = mini::spec(mini::files()).unwrap();
    let doc = json!({"header": {"magic": 1, "model_code": 1, "level": 1, "mode": 1, "name": 1, "pin": 1},
                     "rows": [{"freq": 1, "mode": 1, "tag": 1}]});
    assert_eq!(section_of(spec, &doc, "mini.row"), Some("rows"));
    assert_eq!(section_of(spec, &doc, "mini.header"), Some("header"));
    assert_eq!(section_of(spec, &doc, "nope"), None);
    // two sections that hold the keys are ambiguous
    let both =
        json!({"a": {"freq": 1, "mode": 1, "tag": 1}, "b": {"freq": 1, "mode": 1, "tag": 1}});
    assert_eq!(section_of(spec, &both, "mini.row"), None);
    assert!(covered(&json!({}), 3, 3));
    assert!(!covered(&json!({}), 3, 4));
    let u = json!({"unknown_hex": [{"offset": 4, "length": 4}, {"offset": 0, "length": 4}, {"nope": 1}]});
    assert!(covered(&u, 0, 8));
    assert!(!covered(&u, 0, 9));
}

#[test]
fn the_notes_of_the_format_come_last_and_a_default_value_gives_no_rewritten_note() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PROBE: AtomicBool = AtomicBool::new(true);
    static SEEDS: crate::DeterministicSeeds = crate::DeterministicSeeds::new(3);
    let kept = Note::new(code::REWRITTEN, "header.level", json!(1), json!(5), "kept");
    let kit = mini::kit(vec![mini::pack_with_note(
        "mini",
        mini::files(),
        kept.clone(),
        &PROBE,
    )])
    .with_seed_source(&SEEDS);
    // the document does not hold the path: the note is the kit's own default, not a value of the caller
    let (_, notes) = kit
        .build_from_defaults("mini", "mini_image", "M1", &params(), &json!({}))
        .unwrap();
    assert!(notes.iter().all(|n| n.code == code::DEFAULTED));
    assert!(!PROBE.load(Ordering::SeqCst));
    // the document holds it: the note follows the defaulted notes
    let (_, notes) = kit
        .build_from_defaults(
            "mini",
            "mini_image",
            "M1",
            &params(),
            &json!({"header": {"level": 9}}),
        )
        .unwrap();
    assert_eq!(notes.last(), Some(&kept));
    assert!(notes[..notes.len() - 1]
        .iter()
        .all(|n| n.code == code::DEFAULTED));
}
