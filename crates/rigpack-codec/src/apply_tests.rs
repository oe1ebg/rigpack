//! Unit tests of `Kit::apply` against the demo pack of the testkit (data-free). The conformance cases of
//! `conformance/<pack>/apply/` hold the byte-exact cases of both synthetic packs.

use serde_json::{json, Value};

use super::*;
use crate::testkit::{demo_image, DEMO};
use crate::{ExportMode, ExportOptions};

static KIT: Kit = Kit::new(&[&DEMO]);

fn base() -> Parsed {
    KIT.parse(&demo_image()).unwrap()
}

fn config(p: &Parsed) -> Value {
    KIT.export(
        p,
        ExportOptions {
            mode: ExportMode::Plain,
        },
        &Default::default(),
    )
    .unwrap()
}

fn run(cfg: &Value) -> Result<ApplyOutcome> {
    KIT.apply(&base(), cfg, &ApplyOptions::default())
}

fn bytes(cfg: &Value) -> Vec<u8> {
    match run(cfg).unwrap() {
        ApplyOutcome::Applied { bytes, .. } => bytes,
        ApplyOutcome::Refused(f) => panic!("refused: {f:?}"),
    }
}

fn error(cfg: &Value) -> String {
    match run(cfg) {
        Err(e) => e.to_string(),
        Ok(ApplyOutcome::Refused(f)) => format!("{f:?}"),
        Ok(ApplyOutcome::Applied { .. }) => panic!("expected a refusal"),
    }
}

#[test]
fn the_plain_export_is_the_configuration_form() {
    let p = base();
    let cfg = config(&p);
    assert!(cfg.pointer("/source/file").is_none());
    assert_eq!(cfg["source"]["format"], "demo_image");
    let full = p
        .export(ExportOptions {
            mode: ExportMode::Plain,
        })
        .unwrap();
    assert!(full.pointer("/source/file").is_some());
    let lossless = p.export(ExportOptions::default()).unwrap();
    assert!(lossless.pointer("/source/file").is_some());
}

#[test]
fn a_configuration_that_changes_nothing_gives_the_bytes_of_the_base() {
    let p = base();
    let out = KIT
        .apply(&p, &config(&p), &ApplyOptions::default())
        .unwrap();
    match out {
        ApplyOutcome::Applied { bytes, notes } => {
            assert_eq!(bytes, demo_image());
            // the demo's plain export holds its undecoded bytes; apply ignores them, each with a note
            assert!(notes.iter().all(|n| n.code == "ignored"), "{notes:?}");
        }
        ApplyOutcome::Refused(f) => panic!("{f:?}"),
    }
}

#[test]
fn an_entry_is_set_in_place_and_an_absent_key_keeps_the_base_value() {
    let mut cfg = config(&base());
    cfg["channels"][1] = json!({"name": "Zed"});
    let out = bytes(&cfg);
    assert_ne!(out, demo_image());
    let after = KIT.parse(&out).unwrap();
    let doc = after.export(ExportOptions::default()).unwrap();
    assert_eq!(doc["channels"][1]["name"], "Zed");
    assert_eq!(doc["channels"][1]["freq_hz"], 145750000);
    assert_eq!(doc["channels"][0]["name"], "CH0");
}

#[test]
fn the_limits_of_a_table_hold_for_the_result_of_the_batch() {
    // the demo table holds two entries at least and at most
    let mut cfg = config(&base());
    cfg["channels"].as_array_mut().unwrap().pop();
    match run(&cfg).unwrap() {
        ApplyOutcome::Refused(f) => assert!(f.iter().any(|f| f.code == "min-live"), "{f:?}"),
        other => panic!("{other:?}"),
    }
    let mut cfg = config(&base());
    let e = cfg["channels"][0].clone();
    cfg["channels"].as_array_mut().unwrap().push(e);
    match run(&cfg).unwrap() {
        ApplyOutcome::Refused(f) => assert!(f.iter().any(|f| f.code == "table-full"), "{f:?}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_new_entry_that_lacks_a_key_is_refused_and_the_error_names_the_key() {
    let mut cfg = config(&base());
    let mut e = cfg["channels"][0].clone();
    e.as_object_mut().unwrap().remove("tone_hz");
    cfg["channels"].as_array_mut().unwrap().push(e);
    assert!(error(&cfg).contains("tone_hz"), "{}", error(&cfg));
}

#[test]
fn a_table_below_min_live_is_refused_with_a_finding_and_no_bytes() {
    let mut cfg = config(&base());
    cfg["channels"] = json!([]);
    match run(&cfg).unwrap() {
        ApplyOutcome::Refused(f) => assert!(f.iter().any(|f| f.code == "min-live"), "{f:?}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn an_unknown_key_and_a_missing_or_foreign_envelope_are_refused() {
    let mut cfg = config(&base());
    cfg["channels"][0]["bogus"] = json!(1);
    assert!(error(&cfg).contains("bogus"));
    let mut cfg = config(&base());
    cfg.as_object_mut().unwrap().remove("layout");
    assert!(error(&cfg).contains("layout"));
    let mut cfg = config(&base());
    cfg.as_object_mut().unwrap().remove("pack");
    assert!(error(&cfg).contains("pack"));
    let mut cfg = config(&base());
    cfg["radio"] = json!("Other");
    assert!(error(&cfg).contains("radio"));
}

#[test]
fn a_lossless_only_key_and_the_source_file_are_ignored_with_a_note() {
    let p = base();
    let mut cfg = config(&p);
    cfg["source"]["file"] = json!({"size": 1, "sha256": "00"});
    cfg["settings"]["limits_tail_hex"] = json!("00");
    match KIT.apply(&p, &cfg, &ApplyOptions::default()).unwrap() {
        ApplyOutcome::Applied { bytes, notes } => {
            assert_eq!(bytes, demo_image());
            let paths: Vec<&str> = notes.iter().map(|n| n.path.as_str()).collect();
            assert!(paths.contains(&"settings.limits_tail_hex") && paths.contains(&"source.file"));
            assert!(notes
                .iter()
                .all(|n| n.code == "ignored" && n.from.is_null()));
        }
        ApplyOutcome::Refused(f) => panic!("{f:?}"),
    }
}

#[test]
fn a_section_value_outside_its_range_or_choices_is_refused() {
    use crate::testkit::mini;
    // the header region is decoded here, so apply may set its values
    let mut files = mini::files();
    files[0].1["regions"][0]["kind"] = json!("decoded");
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let base = kit
        .parse(&mini::image("M1", [(1000, 0, b'.'); 4], [0x5A; 4]))
        .unwrap();
    let cfg = kit
        .export(
            &base,
            ExportOptions {
                mode: ExportMode::Plain,
            },
            &Default::default(),
        )
        .unwrap();
    // a value outside the range of the field is refused
    let mut bad = cfg.clone();
    bad["header"]["level"] = json!(200);
    let e = kit
        .apply(&base, &bad, &ApplyOptions::default())
        .expect_err("a value outside the range is refused");
    assert!(e.to_string().contains("range"), "{e}");
    // a value that is not one of the choices is refused
    let mut bad = cfg;
    bad["header"]["mode"] = json!("zz");
    let e = kit
        .apply(&base, &bad, &ApplyOptions::default())
        .expect_err("a value outside the choices is refused");
    assert!(e.to_string().contains("choices"), "{e}");
}

#[test]
fn a_short_slot_table_is_found_by_its_region_count() {
    // the demo pack has no slot table
    let doc = config(&base());
    assert!(short_slot_table(DEMO_SPEC(), &doc).is_none());
}

#[allow(non_snake_case)]
fn DEMO_SPEC() -> &'static rigpack_spec::Spec {
    crate::testkit::demo_spec()
}

fn read(rel: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn sources(dir: &str, out: &mut Vec<String>) {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(dir);
    for e in std::fs::read_dir(&root).unwrap() {
        let p = e.unwrap().path();
        if p.is_dir() {
            sources(
                &format!("{dir}/{}", p.file_name().unwrap().to_string_lossy()),
                out,
            );
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(std::fs::read_to_string(&p).unwrap());
        }
    }
}

#[test]
fn apply_changes_data_only_through_the_edit_core_and_never_uses_the_template_merge_or_a_move() {
    let src = read("src/apply.rs");
    let code: String = src
        .lines()
        .filter(|l| !l.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n");
    for banned in ["merge_value", "merge_into_template", "Edit::Move"] {
        assert!(!code.contains(banned), "apply.rs names {banned}");
    }
    for needed in ["Edit::Delete", "Edit::Add", "Edit::Set"] {
        assert!(code.contains(needed), "apply.rs does not use {needed}");
    }
}

#[test]
fn the_set_edit_is_no_edit_of_the_bindings_and_the_protocol_crates_do_not_name_apply() {
    let mut all = Vec::new();
    for dir in ["../rigpack-proto/src", "../rigpack-io/src"] {
        sources(dir, &mut all);
    }
    for s in &all {
        assert!(!s.contains("Kit::apply") && !s.contains("ApplyOutcome"));
    }
    let mut shells = Vec::new();
    for dir in [
        "../rigpack-cli/src",
        "../rigpack-wasm/src",
        "../rigpack-py/src",
    ] {
        sources(dir, &mut shells);
    }
    for s in &shells {
        assert!(!s.contains("SetTarget") && !s.contains("Edit::Set"));
    }
    let dict = read("../../spec/dictionary/binding_api.json");
    assert!(!dict.contains("SetTarget"));
}

#[test]
fn a_text_that_is_too_long_is_refused_and_the_error_does_not_hold_the_text() {
    let p = base();
    let mut doc = p.export(ExportOptions::default()).unwrap();
    doc["channels"][0]["name"] = json!("QWERTYUIOPASDFGHJKLZXCVBNM");
    let e = KIT
        .import(
            &doc,
            &ImportOptions {
                secrets: crate::secrets::SecretsSource::Original(p.secrets()),
                ..ImportOptions::default()
            },
        )
        .expect_err("the text is longer than the field")
        .to_string();
    assert!(e.contains("demo.channel.name"), "{e}");
    assert!(!e.contains("QWERTY"), "{e}");
}

fn notes_of(cfg: &Value) -> Vec<Note> {
    match run(cfg).unwrap() {
        ApplyOutcome::Applied { notes, .. } => notes,
        ApplyOutcome::Refused(f) => panic!("refused: {f:?}"),
    }
}

#[test]
fn a_derived_value_gets_a_note_only_when_it_differs_from_the_result() {
    // the result holds two channels: the derived limit is 2
    let mut cfg = config(&base());
    cfg["channels"][1] = json!({"name": "Zed"});
    // equal to the result, not to the base (50): no note
    cfg["settings"]["limit"] = json!(2);
    let notes = notes_of(&cfg);
    assert!(
        notes.iter().all(|n| n.code != "derived-not-set"),
        "{notes:?}"
    );
    // equal to the base, not to the result: a note
    cfg["settings"]["limit"] = json!(50);
    let notes = notes_of(&cfg);
    assert!(
        notes.iter().any(|n| n.code == "derived-not-set"),
        "{notes:?}"
    );
}

#[test]
fn a_clear_member_value_in_a_configuration_never_matches_a_marker_of_the_base() {
    assert!(eq_config(
        &json!({"redacted": true}),
        &json!({"redacted": true})
    ));
    assert!(!eq_config(&json!({"redacted": true}), &json!("secret")));
    assert!(!eq_config(
        &json!(["a", {"redacted": true}]),
        &json!(["a", "b"])
    ));
    assert!(!eq_config(&json!({"k": "x"}), &json!({"redacted": true})));
    assert!(eq_config(&json!({"k": [1, 2]}), &json!({"k": [1, 2]})));
    assert!(!eq_config(&json!({"k": [1, 2]}), &json!({"k": [1]})));
}

/// The demo pack with a rule: the tone of a channel is editable only while the mode is FM, and a tone has a default.
struct LockedPack;

static LOCKED: LockedPack = LockedPack;
static LOCKED_KIT: Kit = Kit::new(&[&LOCKED]);

impl crate::pack::Pack for LockedPack {
    fn id(&self) -> &'static str {
        DEMO.id()
    }
    fn display_name(&self) -> &'static str {
        DEMO.display_name()
    }
    fn spec(&self) -> &'static rigpack_spec::Spec {
        static SPEC: std::sync::OnceLock<rigpack_spec::Spec> = std::sync::OnceLock::new();
        SPEC.get_or_init(|| {
            let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
            let mut fields: Value =
                serde_json::from_str(include_str!("../testdata/demo/fields.json")).unwrap();
            for f in fields["fields"].as_array_mut().unwrap() {
                if f["key"] == "demo.channel.tone" {
                    f["default"] = json!(0);
                }
            }
            fields["dependencies"] = json!([{
                "key": "demo.tone_needs_fm", "record": "demo.channel", "field": "demo.channel.tone",
                "condition": {"field": "demo.channel.mode", "op": "eq", "value": "FM"},
                "evidence": "E", "source": ["capture"]}]);
            let files: &'static [(&'static str, &'static str)] = Box::leak(
                vec![
                    ("fields.json", leak(fields.to_string())),
                    ("enums.json", include_str!("../testdata/demo/enums.json")),
                    (
                        "undecoded.json",
                        include_str!("../testdata/demo/undecoded.json"),
                    ),
                    ("check.json", include_str!("../testdata/demo/check.json")),
                    (
                        "normalisation.json",
                        include_str!("../testdata/demo/normalisation.json"),
                    ),
                    (
                        "version.json",
                        include_str!("../testdata/demo/version.json"),
                    ),
                ]
                .into_boxed_slice(),
            );
            rigpack_spec::Spec::new(files).expect("the locked demo spec is valid")
        })
    }
    fn formats(&self) -> &'static [&'static dyn crate::format::Format] {
        DEMO.formats()
    }
    fn field_types(&self) -> &'static [&'static dyn crate::field_type::FieldType] {
        DEMO.field_types()
    }
    fn check_rules(&self) -> &'static [&'static dyn crate::check::CheckRule] {
        DEMO.check_rules()
    }
}

fn locked_run(cfg: &Value) -> Result<ApplyOutcome> {
    let p = LOCKED_KIT.parse(&demo_image()).unwrap();
    LOCKED_KIT.apply(&p, cfg, &ApplyOptions::default())
}

fn locked_config() -> Value {
    let p = LOCKED_KIT.parse(&demo_image()).unwrap();
    LOCKED_KIT
        .export(
            &p,
            ExportOptions {
                mode: ExportMode::Plain,
            },
            &Default::default(),
        )
        .unwrap()
}

#[test]
fn a_locked_key_of_an_entry_is_refused_unless_the_condition_holds_in_the_result() {
    // channel 1 has the mode AM: its tone is locked
    let mut cfg = locked_config();
    cfg["channels"][1]["tone_hz"] = json!(1100);
    let e = locked_run(&cfg).expect_err("a locked key");
    assert!(e.to_string().contains("tone_hz"), "{e}");
    // the default does not unlock an entry of the base: its value is compared with its own value
    let mut cfg = locked_config();
    cfg["channels"][1]["tone_hz"] = json!(0);
    assert!(locked_run(&cfg).is_err());
    // a tone on a channel that has the mode FM is free
    let mut cfg = locked_config();
    cfg["channels"][0]["tone_hz"] = json!(1100);
    assert!(matches!(
        locked_run(&cfg).unwrap(),
        ApplyOutcome::Applied { .. }
    ));
    // the condition is judged on the result: the same batch sets the mode
    let mut cfg = locked_config();
    cfg["channels"][1]["mode"] = json!("FM");
    cfg["channels"][1]["tone_hz"] = json!(1100);
    match locked_run(&cfg).unwrap() {
        ApplyOutcome::Applied { bytes, .. } => {
            let doc = LOCKED_KIT
                .parse(&bytes)
                .unwrap()
                .export(ExportOptions::default())
                .unwrap();
            assert_eq!(doc["channels"][1]["tone_hz"], 1100);
        }
        other => panic!("{other:?}"),
    }
}

/// A table by id of the mini pack, whose `mode` is editable only while the `freq` of the row is 1000. The row 4000 is
/// replaced by a new row with the frequency `freq` and the mode `mode`.
fn locked_new_row(freq: i64, mode: &str) -> Result<ApplyOutcome> {
    use crate::testkit::mini;
    let kit = mini::kit(vec![mini::locked_pack_by("secid", "id")]);
    let img = mini::secret_image(
        "M1",
        [
            (1000, 0, b'a'),
            (2000, 1, b'b'),
            (3000, 0, b'c'),
            (4000, 1, b'd'),
        ],
    );
    let p = kit.parse(&img).unwrap();
    let mut cfg = kit
        .export(
            &p,
            ExportOptions {
                mode: ExportMode::Plain,
            },
            &Default::default(),
        )
        .unwrap();
    cfg["rows"][3] = json!({"freq": freq, "mode": mode, "tag": "z"});
    kit.apply(&p, &cfg, &ApplyOptions::default())
}

#[test]
fn a_new_entry_may_hold_the_default_of_a_locked_key_and_no_other_value() {
    // the condition fails for the new row (freq 5000): the default of the mode is allowed, it has no origin
    assert!(matches!(
        locked_new_row(5000, "a").unwrap(),
        ApplyOutcome::Applied { .. }
    ));
    // a mode that is not the default is refused
    let e = locked_new_row(5000, "b").expect_err("a locked key of a new entry");
    assert!(e.to_string().contains("mode"), "{e}");
}

/// A slot table of the mini pack, whose `mode` is editable only while the `freq` of the row is 1000. The slot 3 is
/// free and keeps leftover values (freq 4000, mode `b`); the run fills it with the frequency 5000 and the mode `mode`.
fn locked_fill_free_slot(mode: &str) -> Result<ApplyOutcome> {
    use crate::testkit::mini;
    let kit = mini::kit(vec![mini::locked_pack_by("secslot", "slot")]);
    let img = mini::secret_image(
        "M1",
        [
            (1000, 0, b'a'),
            (2000, 1, b'b'),
            (3000, 0, b'c'),
            (4000, 1, 0xFF),
        ],
    );
    let p = kit.parse(&img).unwrap();
    let mut cfg = kit
        .export(
            &p,
            ExportOptions {
                mode: ExportMode::Plain,
            },
            &Default::default(),
        )
        .unwrap();
    assert_eq!(cfg["rows"].as_array().unwrap().len(), 3, "{cfg}");
    cfg["rows"]
        .as_array_mut()
        .unwrap()
        .push(json!({"index": 3, "freq": 5000, "mode": mode, "tag": "z"}));
    kit.apply(&p, &cfg, &ApplyOptions::default())
}

#[test]
fn a_free_slot_has_no_origin_for_a_locked_key() {
    // the leftover mode of the free slot is `b`: it does not count as the value of an origin, so `b` is refused
    let e = locked_fill_free_slot("b").expect_err("a locked key of a filled free slot");
    assert!(e.to_string().contains("mode"), "{e}");
    // the default of the key is allowed
    assert!(matches!(
        locked_fill_free_slot("a").unwrap(),
        ApplyOutcome::Applied { .. }
    ));
}

#[test]
fn a_locked_value_that_equals_the_value_of_its_origin_is_no_change() {
    // the locked tone of channel 1 is named with the value of the base while another key changes
    let mut cfg = locked_config();
    cfg["channels"][1]["tone_hz"] = json!(1000);
    cfg["channels"][1]["name"] = json!("Zed");
    assert!(matches!(
        locked_run(&cfg).unwrap(),
        ApplyOutcome::Applied { .. }
    ));
}
