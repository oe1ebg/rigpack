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
