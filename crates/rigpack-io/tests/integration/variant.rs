//! The soft model mismatch (SPEC R10, G3; schema 0.3.12, capability P34) against the scenarios `variant_unconfirmed`
//! and `variant_confirmed` of `conformance/toyclone/driver/`: the radio holds the base image with the declared variant
//! model code. Without the confirmation the run ends with `variant-confirmation-required` after the backup read; with it
//! the model check passes, the backup is saved and the unchanged image policy refuses before any write-path frame. A read
//! of the same radio is still a model mismatch.

use std::fs;

use rigpack_io::{Driver, DriverOptions, FakeOpener, SystemClock, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath};
use serde_json::Value;

use super::driver::pack_scenarios;
use super::root;

fn scenario(name: &str) -> (Value, Transcript, Vec<u8>) {
    let (_, doc) = pack_scenarios("toyclone").remove(name).unwrap().remove(0);
    let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
    let t = Transcript::from_json(&doc).unwrap();
    (doc, t, image)
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("rigpack-variant-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn write(name: &str, confirmed: bool) -> (rigpack_io::DriverError, usize, usize) {
    let (_, t, image) = scenario(name);
    let dir = temp(&format!("{name}-{confirmed}"));
    let mut opener = FakeOpener::new(vec![t]);
    let e = Driver::<TcGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .confirm_variant(confirmed)
    .write(image, &mut opener, &mut SystemClock)
    .unwrap_err();
    let write_frames = opener.links()[0]
        .borrow()
        .sent()
        .iter()
        .filter(|f| f.path == GatePath::Write)
        .count();
    let saved = fs::read_dir(&dir).unwrap().count();
    fs::remove_dir_all(&dir).unwrap();
    (e, write_frames, saved)
}

#[test]
fn the_scenarios_record_their_expectation_and_the_confirmation() {
    let (u, _, _) = scenario("variant_unconfirmed");
    let (c, _, _) = scenario("variant_confirmed");
    assert_eq!(u["driver"]["expect"], "variant-confirmation-required");
    assert_eq!(c["driver"]["expect"], "policy-refused");
    assert!(u["driver"].get("confirm_variant").is_none());
    assert_eq!(c["driver"]["confirm_variant"], true);
}

#[test]
fn without_the_confirmation_the_run_ends_after_the_backup_read_naming_both_models_and_the_fields() {
    // the recorded scenario is of the confirmed kind too: the same radio, the same read; only the write differs
    for name in ["variant_unconfirmed", "variant_confirmed"] {
        let (e, write_frames, saved) = write(name, false);
        assert_eq!(e.code(), "variant-confirmation-required", "{name}");
        let t = e.to_string();
        assert!(t.contains("TC1A") && t.contains("TC1D"), "{t}");
        assert!(
            t.contains("output_stage") && t.contains("front_panel"),
            "{t}"
        );
        assert_eq!((write_frames, saved), (0, 0), "{name}");
    }
}

#[test]
fn with_the_confirmation_the_backup_is_saved_and_the_image_policy_refuses_before_any_write_frame() {
    for name in ["variant_unconfirmed", "variant_confirmed"] {
        let (e, write_frames, saved) = write(name, true);
        assert_eq!(e.code(), "policy-refused", "{name}: {e}");
        assert_eq!((write_frames, saved), (0, 2), "{name}: backup and sidecar");
    }
}

#[test]
fn a_read_of_the_variant_radio_is_still_a_model_mismatch() {
    let (_, t, image) = scenario("variant_confirmed");
    let dir = temp("read");
    let expected = TcGate::identity(&image).unwrap();
    let mut opener = FakeOpener::new(vec![t]);
    let e = Driver::<TcGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .confirm_variant(true)
    .read(&expected, &mut opener, &mut SystemClock)
    .unwrap_err();
    assert_eq!(e.code(), "model-mismatch");
    fs::remove_dir_all(dir).unwrap();
}
