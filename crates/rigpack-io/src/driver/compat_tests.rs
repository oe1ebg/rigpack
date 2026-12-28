//! The model compatibility of the driver (SPEC G3, R10; schema 0.3.25, capability P45, ADR 0033 approval (e)) against
//! the toyclone fake radio on the bench. Step 5 decides after the backup read: `model-string-mismatch`, the declared
//! pairs in their direction, `model-mismatch` for every other pair; then the firmware and size checks, the model access
//! of P43 (radio, then image), and the conversion or the model-string transfer. Every refusal comes before the backup is
//! saved and before any write-path frame. The image that comes out is what the policy approves, what the write sends
//! and what the read-back compares. The live set keeps strict model equality.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{ApprovedImage, CompatKind, CompatResult, DriverPack, PlannedCompat};
use serde_json::json;

use super::declared_tests::{matching, tc};
use super::live::{self, LiveReport};
use super::{run_variant, PackFns, Report};
use crate::tests::bench::{held, image, Bench, SIZE_A, SIZE_B};
use crate::tests::doubles::{
    TcConvertFails, TcConvertKeepsImage, TcConvertWrongSize, TcPairAcrossSize, TcPairAsIs,
    TcPairToUnverified, TcPairWrongText,
};
use crate::{Driver, DriverError, DriverOptions};

/// The double's hooks with a protocol text that declares the same (R10.17): the compat doubles keep the kit's default
/// hooks and their own pairs, so their dictionary is toyclone's with the sections their hooks return.
fn fns_of(pack: PackFns) -> PackFns {
    matching(pack, &[tc("TC1A"), tc("TC1B"), tc("TC1E"), tc("TC1F")])
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-compat-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(d: &Path, live: bool, flag: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        allow_unverified: flag,
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        all_blocks: true,
        ..DriverOptions::default()
    }
}

/// An image of `model` with one channel byte changed.
fn edit(model: &str) -> Vec<u8> {
    let mut v = image(model, "1.01", SIZE_A);
    v[200] = 0x5a;
    v
}

/// A run of `img` to a radio holding `radio`, confirmed: the result, the bench and the files saved.
struct Run {
    result: Result<Report, DriverError>,
    bench: Bench,
    saved: usize,
}

fn write(pack: &PackFns, radio: Vec<u8>, img: Vec<u8>, name: &str, live: bool, flag: bool) -> Run {
    let d = dir(name);
    let bench = Bench::new(FakeRadio::new(radio));
    let result = run_variant(
        pack,
        &options(&d, live, flag),
        true,
        img,
        &mut bench.clone(),
        &mut bench.clock(),
    );
    let saved = fs::read_dir(&d).unwrap().count();
    fs::remove_dir_all(&d).unwrap();
    Run {
        result,
        bench,
        saved,
    }
}

/// The refusal of a run that saved nothing and sent no write-path frame.
fn refused_early(r: Run) -> DriverError {
    assert_eq!((r.bench.write_frames(), r.saved), (0, 0), "{:?}", r.result);
    r.result.unwrap_err()
}

fn written(r: &Run) -> &crate::driver::Written {
    match &r.result {
        Ok(Report::Written(w)) => w,
        other => panic!("expected a live write, got {other:?}"),
    }
}

thread_local! {
    static APPROVED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
}

/// toyclone's image policy, recording the image it is asked to approve.
fn recording_approve(backup: &[u8], image: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    APPROVED.with(|a| a.borrow_mut().push(image.clone()));
    (Driver::<TcGate>::fns().approve)(backup, image)
}

fn recorded() -> Vec<Vec<u8>> {
    APPROVED.with(|a| std::mem::take(&mut *a.borrow_mut()))
}

#[test]
fn an_undeclared_pair_and_the_reverse_of_a_declared_one_are_model_mismatch_naming_both_models() {
    let pack = Driver::<TcGate>::fns();
    // the reverse of the convert pair (TC1F to TC1A) and of the write-as-is pair (TC1E to TC1A)
    for (img, radio) in [("TC1A", "TC1F"), ("TC1A", "TC1E")] {
        let r = write(
            &pack,
            image(radio, "1.01", SIZE_A),
            edit(img),
            "undeclared",
            true,
            true,
        );
        assert_eq!(r.bench.opens().len(), 1);
        let e = refused_early(r);
        assert!(
            matches!(&e, DriverError::ModelMismatch { radio: r, image: i } if r == radio && i == img),
            "{e:?}"
        );
    }
}

#[test]
fn a_text_at_a_declared_position_that_is_not_the_model_is_refused_first() {
    // the double's position holds the firmware: the image's text disagrees with its model before any pair is looked up
    let r = write(
        &fns_of(Driver::<TcPairWrongText>::fns()),
        held(),
        edit("TC1E"),
        "text",
        true,
        true,
    );
    let e = refused_early(r);
    assert_eq!(e.code(), "model-string-mismatch");
    assert!(
        matches!(
            &e,
            DriverError::ModelStringMismatch { side: "image", model, offset: 8, size: 4, text }
                if model == "TC1E" && text == "1.01"
        ),
        "{e:?}"
    );
}

#[test]
fn a_declared_pair_keeps_the_firmware_and_size_checks_and_their_codes() {
    let fw = write(
        &fns_of(Driver::<TcPairAsIs>::fns()),
        image("TC1A", "1.02", SIZE_A),
        edit("TC1E"),
        "firmware",
        true,
        true,
    );
    assert_eq!(refused_early(fw).code(), "firmware-mismatch");
    let size = write(
        &fns_of(Driver::<TcPairAcrossSize>::fns()),
        image("TC1B", "1.01", SIZE_B),
        edit("TC1A"),
        "size",
        true,
        true,
    );
    assert_eq!(refused_early(size).code(), "size-mismatch");
}

#[test]
fn a_declared_pair_to_an_unverified_radio_model_needs_the_flag() {
    let pack = fns_of(Driver::<TcPairToUnverified>::fns());
    let radio = image("TC1F", "1.01", SIZE_A);
    let r = write(
        &pack,
        radio.clone(),
        edit("TC1A"),
        "unverified",
        true,
        false,
    );
    let e = refused_early(r);
    assert_eq!(e.code(), "model-unverified");
    assert!(e.to_string().contains("TC1F"), "{e}");
    let r = write(&pack, radio, edit("TC1A"), "unverified-flag", true, true);
    let w = written(&r);
    assert_eq!(w.identity.model, "TC1F");
    assert_eq!(w.compatibility.kind, CompatKind::WriteAsIs);
}

#[test]
fn a_write_as_is_pair_writes_the_users_image_with_the_radios_model_string() {
    let mut pack = fns_of(Driver::<TcPairAsIs>::fns());
    pack.approve = recording_approve;
    let user = edit("TC1E");
    recorded();
    let r = write(&pack, held(), user.clone(), "as-is", true, false);
    let w = written(&r);
    assert_eq!(
        w.compatibility,
        CompatResult {
            image_model: "TC1E".into(),
            radio_model: "TC1A".into(),
            kind: CompatKind::WriteAsIs,
            conversion: None,
        }
    );
    assert_eq!(w.identity, TcGate::identity(&held()).unwrap());
    // the policy, the write and the read-back saw the user's image with the radio's bytes at offset 4..8 only
    let mut want = user.clone();
    want[4..8].copy_from_slice(b"TC1A");
    assert_eq!(recorded(), vec![want.clone()]);
    let diff: Vec<usize> = (0..user.len()).filter(|&i| user[i] != want[i]).collect();
    assert!(
        !diff.is_empty() && diff.iter().all(|i| (4..8).contains(i)),
        "{diff:?}"
    );
    assert_eq!(r.bench.radio.borrow().image(), want.as_slice());
    assert!(r.bench.write_frames() > 0);
    assert_eq!(r.saved, 4, "backup, sidecar, payload and plan");
}

#[test]
fn a_write_as_is_image_that_changes_a_preserved_byte_outside_the_positions_is_still_refused() {
    let mut user = edit("TC1E");
    user[20] = 0x33; // the header, outside the model-string position
    let r = write(
        &fns_of(Driver::<TcPairAsIs>::fns()),
        held(),
        user,
        "as-is-policy",
        true,
        false,
    );
    assert_eq!(r.bench.write_frames(), 0);
    match r.result {
        Err(DriverError::PolicyRefused(rigpack_proto::PolicyRefusal::Changed {
            offset,
            region,
        })) => {
            assert_eq!((offset, region.as_str()), (20, "header"))
        }
        other => panic!("expected a policy refusal, got {other:?}"),
    }
}

#[test]
fn a_write_as_is_image_equal_to_the_backup_is_unchanged_and_reports_the_pair() {
    let d = dir("as-is-unchanged");
    let bench = Bench::new(FakeRadio::new(held()));
    let r = run_variant(
        &fns_of(Driver::<TcPairAsIs>::fns()),
        &DriverOptions {
            all_blocks: false,
            ..options(&d, true, false)
        },
        false,
        image("TC1E", "1.01", SIZE_A),
        &mut bench.clone(),
        &mut bench.clock(),
    );
    fs::remove_dir_all(&d).unwrap();
    match r {
        Ok(Report::Unchanged(u)) => assert_eq!(u.compatibility.kind, CompatKind::WriteAsIs),
        other => panic!("expected unchanged, got {other:?}"),
    }
    assert_eq!(bench.write_frames(), 0);
}

#[test]
fn a_convert_pair_writes_the_result_of_the_named_rule_over_the_backup() {
    let mut pack = Driver::<TcGate>::fns();
    pack.approve = recording_approve;
    let user = edit("TC1F");
    recorded();
    let r = write(&pack, held(), user.clone(), "convert", true, true);
    let w = written(&r);
    assert_eq!(
        w.compatibility,
        CompatResult {
            image_model: "TC1F".into(),
            radio_model: "TC1A".into(),
            kind: CompatKind::Convert,
            conversion: Some("image_scaled".into()),
        }
    );
    let params = std::collections::BTreeMap::from([("offset_scale".to_string(), 1)]);
    let converted = TcGate::convert_image("image_scaled", &params, &user, &held()).unwrap();
    assert_ne!(converted, user);
    assert_eq!(TcGate::identity(&converted), TcGate::identity(&held()));
    assert_eq!(recorded(), vec![converted.clone()]);
    assert_eq!(r.bench.radio.borrow().image(), converted.as_slice());
    // without the flag the image's unverified model is refused after the radio's
    let r = write(&pack, held(), user, "convert-noflag", true, false);
    let e = refused_early(r);
    assert_eq!(e.code(), "model-unverified");
    assert!(e.to_string().contains("TC1F"));
}

#[test]
fn a_conversion_that_fails_or_yields_another_identity_is_model_conversion_failed() {
    for (pack, name) in [
        (fns_of(Driver::<TcConvertFails>::fns()), "convert-fails"),
        (
            fns_of(Driver::<TcConvertKeepsImage>::fns()),
            "convert-keeps",
        ),
        (fns_of(Driver::<TcConvertWrongSize>::fns()), "convert-size"),
    ] {
        let r = write(&pack, held(), edit("TC1F"), name, true, true);
        let e = refused_early(r);
        assert_eq!(e.code(), "model-conversion-failed", "{name}");
        let DriverError::ModelConversionFailed {
            radio,
            image,
            conversion,
            ..
        } = &e
        else {
            unreachable!()
        };
        assert_eq!(
            (radio.as_str(), image.as_str(), conversion.as_str()),
            ("TC1A", "TC1F", "image_scaled")
        );
    }
}

#[test]
fn the_dry_run_lists_the_pairs_of_the_images_model() {
    let pack = Driver::<TcGate>::fns();
    let plan = |model: &str| match write(&pack, held(), edit(model), "dry", false, true).result {
        Ok(Report::DryRun(p)) => p.compatibility,
        other => panic!("expected a dry run, got {other:?}"),
    };
    assert_eq!(
        plan("TC1E"),
        vec![PlannedCompat {
            radio: "TC1A".into(),
            kind: CompatKind::WriteAsIs,
            conversion: None,
        }]
    );
    assert_eq!(
        plan("TC1F"),
        vec![PlannedCompat {
            radio: "TC1A".into(),
            kind: CompatKind::Convert,
            conversion: Some("image_scaled".into()),
        }]
    );
    assert!(plan("TC1A").is_empty());
}

#[test]
fn a_live_set_ignores_the_pairs_and_keeps_strict_model_equality() {
    let d = dir("live");
    // the double declares TC1A to TC1F as a write-as-is pair; a live set for TC1A on a TC1F radio is still refused
    let b = Bench::new(FakeRadio::new(image("TC1F", "1.01", SIZE_A)));
    let id = TcGate::identity(&held()).unwrap();
    let mut pack = Driver::<TcGate>::fns();
    pack.compat = TcPairToUnverified::compat;
    let pack = fns_of(pack);
    let r = live::set(
        &pack,
        &options(&d, true, true),
        &id,
        &[("volume", json!(7))],
        &mut b.clone(),
        &mut b.clock(),
    );
    fs::remove_dir_all(&d).unwrap();
    assert!(
        matches!(&r, Err(DriverError::ModelMismatch { radio, image }) if radio == "TC1F" && image == "TC1A"),
        "{r:?}"
    );
    assert!(!matches!(r, Ok(LiveReport::Set(_))));
    assert_eq!(b.write_frames(), 0);
}
