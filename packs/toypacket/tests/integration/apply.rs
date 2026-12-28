//! The apply cases (SPEC R5.10, ADR 0053): a configuration over a base file, replayed from
//! `conformance/toypacket/apply/` by the shared harness of `rigpack-conformance`.

use std::path::{Path, PathBuf};

use rigpack_codec::Kit;
use rigpack_pack_toypacket::TOYPACKET;

static KIT: Kit = Kit::new(&[&TOYPACKET]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toypacket")
}

#[test]
fn every_apply_case_passes_through_the_shared_harness() {
    let s = rigpack_conformance::apply::run(&KIT, &root());
    for name in [
        "t02_7a_reference_to_new_entry",
        "t03_7b_delete_with_referrer_changed",
        "t06_7c_derived_field",
        "t08_7d_zone_value",
        "t09a_7e_header_magic",
        "t12a_7g_sealed_file",
        "t12b_7g_container_file",
        "t10_7h_firmware_differs",
    ] {
        assert!(s.names.iter().any(|n| n == name), "no case {name}: {s:?}");
    }
    assert!(s.applied >= 10 && s.refused >= 5, "{s:?}");
}

// ---------------------------------------------------------------------------------------------- declared effects
// Apply does not run the declared side effects (ADR 0053). A set value that would fire one on a target that the
// configuration does not name gives a note with the path of the target and no value.

use rigpack_codec::{ApplyOptions, ApplyOutcome, ExportMode, ExportOptions, Note};
use serde_json::{json, Value};

fn base_bytes() -> Vec<u8> {
    std::fs::read(root().join("files/image_a_basic.tpimg")).unwrap()
}

fn plain_config() -> Value {
    let text = std::fs::read_to_string(root().join("files/image_a_basic.plain.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn applied(cfg: &Value) -> (Vec<u8>, Vec<Note>) {
    let base = KIT.parse(&base_bytes()).unwrap();
    match KIT.apply(&base, cfg, &ApplyOptions::default()).unwrap() {
        ApplyOutcome::Applied { bytes, notes } => (bytes, notes),
        ApplyOutcome::Refused(f) => panic!("refused: {f:?}"),
    }
}

fn document(bytes: &[u8]) -> Value {
    KIT.parse(bytes)
        .unwrap()
        .export(ExportOptions {
            mode: ExportMode::Plain,
        })
        .unwrap()
}

fn effect_notes(notes: &[Note]) -> Vec<&Note> {
    notes
        .iter()
        .filter(|n| n.code == "effect-not-run")
        .collect()
}

#[test]
fn a_mode_that_would_change_an_unnamed_power_gives_one_note_and_the_power_bytes_stay() {
    let mut cfg = plain_config();
    // the entry names its dwell, so only the power is an unnamed target
    let e = cfg["channels"][0].as_object_mut().unwrap();
    e.insert("mode".into(), json!("AM"));
    e.remove("power");
    let (bytes, notes) = applied(&cfg);
    let found = effect_notes(&notes);
    assert_eq!(found.len(), 1, "{notes:?}");
    assert_eq!(found[0].path, "channels.0.power");
    assert!(found[0].from.is_null() && found[0].to.is_null());
    let after = document(&bytes);
    assert_eq!(after["channels"][0]["mode"], "AM");
    assert_eq!(after["channels"][0]["power"], 2);
}

#[test]
fn a_setting_that_would_change_an_unnamed_setting_gives_a_note() {
    let mut cfg = plain_config();
    let s = cfg["settings"].as_object_mut().unwrap();
    s.insert("language".into(), json!("en"));
    s.remove("volume");
    let (bytes, notes) = applied(&cfg);
    let found = effect_notes(&notes);
    assert_eq!(found.len(), 1, "{notes:?}");
    assert_eq!(found[0].path, "settings.volume");
    assert!(found[0].from.is_null() && found[0].to.is_null());
    let after = document(&bytes);
    assert_eq!(after["settings"]["language"], "en");
    assert_eq!(after["settings"]["volume"], 11);
}

#[test]
fn no_note_when_the_configuration_names_the_target() {
    let mut cfg = plain_config();
    let e = cfg["channels"][0].as_object_mut().unwrap();
    e.insert("mode".into(), json!("AM"));
    // power and dwell stay in the entry: both are named
    let (_, notes) = applied(&cfg);
    assert!(effect_notes(&notes).is_empty(), "{notes:?}");
    let mut cfg = plain_config();
    cfg["settings"]["language"] = json!("en");
    let (_, notes) = applied(&cfg);
    assert!(effect_notes(&notes).is_empty(), "{notes:?}");
}

#[test]
fn no_note_when_the_effect_would_change_nothing() {
    // channel 1 has power 1 and dwell 0: the effects of AM would set the values it holds
    let mut cfg = plain_config();
    let e = cfg["channels"][1].as_object_mut().unwrap();
    e.insert("mode".into(), json!("AM"));
    e.remove("power");
    e.remove("dwell_ms");
    let (_, notes) = applied(&cfg);
    assert!(effect_notes(&notes).is_empty(), "{notes:?}");
}

// ---------------------------------------------------------------------------------------------- the repairs of apply
// The configuration's references count in the numbering of the result (ADR 0053); an added entry is checked like a
// set; apply refuses what it would otherwise drop without a word.

fn case_file(case: &str, name: &str) -> Vec<u8> {
    std::fs::read(root().join("apply").join(case).join(name)).unwrap()
}

/// The base image and the configuration of the case that deletes a list and adds another.
fn lists_case() -> (rigpack_codec::Parsed, Value) {
    let base = KIT
        .parse(&case_file("t07_id_table_delete_and_add", "base.tpimg"))
        .unwrap();
    let cfg =
        serde_json::from_slice(&case_file("t07_id_table_delete_and_add", "config.json")).unwrap();
    (base, cfg)
}

fn refusal(base: &rigpack_codec::Parsed, cfg: &Value) -> String {
    match KIT.apply(base, cfg, &ApplyOptions::default()) {
        Err(e) => e.to_string(),
        Ok(ApplyOutcome::Refused(f)) => format!("{f:?}"),
        Ok(ApplyOutcome::Applied { .. }) => panic!("expected a refusal"),
    }
}

#[test]
fn an_added_entry_whose_member_list_names_an_absent_entry_is_refused() {
    let (base, mut cfg) = lists_case();
    cfg["lists"][2]["members"] = json!([99]);
    let e = refusal(&base, &cfg);
    assert!(e.contains("dangling-reference"), "{e}");
    cfg["lists"][2]["members"] = json!([2]);
    assert!(matches!(
        KIT.apply(&base, &cfg, &ApplyOptions::default()).unwrap(),
        ApplyOutcome::Applied { .. }
    ));
}

#[test]
fn a_reference_that_still_names_a_deleted_entry_is_refused() {
    let (base, mut cfg) = lists_case();
    let n = cfg["channels"].as_array().unwrap().len();
    cfg["channels"].as_array_mut().unwrap().pop();
    // the members of the list name channels from 1: the value n names the channel that the configuration deleted
    cfg["lists"][0]["members"] = json!([1, 3, n]);
    let e = refusal(&base, &cfg);
    assert!(
        e.contains("dangling-reference") || e.contains("reference"),
        "{e}"
    );
}

#[test]
fn an_added_entry_is_checked_against_the_range_of_its_fields() {
    let base = KIT.parse(&base_bytes()).unwrap();
    let mut cfg = plain_config();
    let mut e = cfg["channels"][0].clone();
    e["power"] = json!(99);
    cfg["channels"].as_array_mut().unwrap().push(e);
    let e = refusal(&base, &cfg);
    assert!(e.contains("power"), "{e}");
}

#[test]
fn a_member_list_below_its_minimum_is_refused_and_never_filled() {
    let (base, mut cfg) = lists_case();
    cfg["lists"][2]["members"] = json!([]);
    let e = refusal(&base, &cfg);
    assert!(e.contains("member") || e.contains("min"), "{e}");
}

#[test]
fn a_configuration_of_another_model_without_its_header_record_is_refused() {
    let base = KIT.parse(&base_bytes()).unwrap();
    let mut cfg = plain_config();
    cfg.as_object_mut().unwrap().remove("header");
    let e = refusal(&base, &cfg);
    assert!(e.contains("model"), "{e}");
    // the same model still applies
    assert!(matches!(
        KIT.apply(&base, &plain_config(), &ApplyOptions::default())
            .unwrap(),
        ApplyOutcome::Applied { .. }
    ));
}

#[test]
fn edits_that_apply_would_drop_are_refused_with_the_key_and_no_value() {
    let base = KIT.parse(&base_bytes()).unwrap();
    for (section, key, value) in [
        ("settings", "model", json!("PLANTED-VALUE")),
        ("settings", "firmware", json!("PLANTED-VALUE")),
        ("settings", "label", json!({"redacted": true})),
        ("settings", "no_such_key", json!("PLANTED-VALUE")),
    ] {
        let mut cfg = plain_config();
        cfg[section][key] = value;
        let e = refusal(&base, &cfg);
        assert!(e.contains(key), "{key}: {e}");
        assert!(!e.contains("PLANTED-VALUE"), "{key}: {e}");
    }
}

#[test]
fn the_slots_of_the_index_below_their_minimum_are_refused() {
    let (base, mut cfg) = lists_case();
    cfg["index"]["slots"] = json!([0, 0, 0, 0, 0, 0, 0, 0]);
    let e = refusal(&base, &cfg);
    assert!(e.contains("min") || e.contains("member"), "{e}");
}
