//! The soft model mismatch (P34, ADR 0027): the split model comparison of step 5, the per-write confirmation, the
//! dry run and the complete confirmed write with its read-back. Data-free: the images are built here.

use std::fs;
use std::path::PathBuf;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, Identity, PlannedVariant, VariantPair, VariantSet};

use super::bench::{edited, held, image, Bench, SIZE_A, SIZE_B};
use crate::driver::{check_identity_variants, run_variant};
use crate::{Driver, DriverError, DriverOptions, Report};

const FIELDS: [&str; 2] = ["output_stage", "front_panel"];

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-variant-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn live(d: &std::path::Path) -> DriverOptions {
    DriverOptions {
        live: true,
        backup_dir: Some(d.to_path_buf()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        all_blocks: true,
        allow_unverified: false,
        clone: false,
        allow_secret_change: false,
        operator_values: Default::default(),
        expected_plan: None,
        sources: None,
    }
}

fn write(
    radio: FakeRadio,
    image: Vec<u8>,
    d: &std::path::Path,
    confirmed: bool,
) -> (Bench, Result<Report, DriverError>) {
    let b = Bench::new(radio);
    let r = Driver::<TcGate>::new(live(d))
        .confirm_variant(confirmed)
        .write(image, &mut b.clone(), &mut b.clock());
    (b, r)
}

fn id(model: &str, firmware: &str, size: usize) -> Identity {
    Identity {
        model: model.into(),
        firmware: firmware.into(),
        size,
    }
}

fn set() -> VariantSet {
    VariantSet::new(
        vec!["f".into()],
        vec![VariantPair {
            models: ["A".into(), "B".into()],
            fields: vec!["f".into()],
        }],
    )
}

#[test]
fn the_split_check_passes_equal_models_and_a_confirmed_pair_only() {
    let v = set();
    let ok = |c, a: &str, b: &str| {
        check_identity_variants(&v, c, &id(a, "1", 4), Some(id(b, "1", 4)), 4)
    };
    ok(false, "A", "A").unwrap();
    ok(true, "A", "A").unwrap();
    ok(true, "A", "B").unwrap();
    ok(true, "B", "A").unwrap();
    for (img, radio) in [("A", "B"), ("B", "A")] {
        let e = ok(false, img, radio).unwrap_err();
        assert_eq!(e.code(), "variant-confirmation-required");
        let t = e.to_string();
        assert!(
            t.contains(img) && t.contains(radio) && t.contains(" f"),
            "{t}"
        );
    }
    // a pair outside the set is a model mismatch, confirmed or not
    for c in [false, true] {
        assert_eq!(ok(c, "A", "C").unwrap_err().code(), "model-mismatch");
        assert_eq!(ok(c, "C", "B").unwrap_err().code(), "model-mismatch");
    }
    // the firmware and size checks follow, also for a declared pair
    for c in [false, true] {
        let fw = check_identity_variants(&v, c, &id("A", "1", 4), Some(id("A", "2", 4)), 4);
        assert_eq!(fw.unwrap_err().code(), "firmware-mismatch");
    }
    let fw = check_identity_variants(&v, true, &id("A", "1", 4), Some(id("B", "2", 4)), 4);
    assert_eq!(fw.unwrap_err().code(), "firmware-mismatch");
    let size = check_identity_variants(&v, true, &id("A", "1", 4), Some(id("B", "1", 5)), 4);
    assert_eq!(size.unwrap_err().code(), "size-mismatch");
    let unknown = check_identity_variants(&v, true, &id("A", "1", 4), None, 4);
    assert_eq!(unknown.unwrap_err().code(), "backup-unknown");
}

#[test]
fn an_unconfirmed_variant_write_names_both_models_and_the_fields_and_sends_no_write_frame() {
    let d = dir("unconfirmed");
    for (radio_model, image_model) in [("TC1D", "TC1A"), ("TC1A", "TC1D")] {
        let mut img = edited();
        img[4..8].copy_from_slice(image_model.as_bytes());
        let radio = FakeRadio::new(image(radio_model, "1.01", SIZE_A));
        let (b, r) = write(radio, img, &d, false);
        let e = r.unwrap_err();
        assert_eq!(e.code(), "variant-confirmation-required", "{e}");
        let t = e.to_string();
        assert!(t.contains(radio_model) && t.contains(image_model), "{t}");
        assert!(FIELDS.iter().all(|f| t.contains(f)), "{t}");
        assert_eq!(b.write_frames(), 0);
        assert!(!b.sent().is_empty());
    }
    assert_eq!(fs::read_dir(&d).unwrap().count(), 0, "no backup was saved");
}

#[test]
fn a_confirmed_variant_write_saves_the_backup_and_is_refused_before_any_write_frame() {
    let d = dir("confirmed");
    let radio = FakeRadio::new(image("TC1D", "1.01", SIZE_A));
    let (b, r) = write(radio, edited(), &d, true);
    let e = r.unwrap_err();
    assert_eq!(e.code(), "policy-refused", "{e}");
    assert_eq!(b.write_frames(), 0, "before any write-path frame");
    assert_eq!(fs::read_dir(&d).unwrap().count(), 2, "backup and sidecar");
}

#[test]
fn a_confirmation_never_turns_another_refusal_into_a_pass() {
    let d = dir("others");
    for confirmed in [false, true] {
        let cases: Vec<(FakeRadio, &str)> = vec![
            (FakeRadio::new(held()).with_model("TC1B"), "model-mismatch"),
            (
                FakeRadio::new(image("TC1D", "1.02", SIZE_A)),
                "firmware-mismatch",
            ),
            (FakeRadio::new(held()).with_model("TC9Z"), "backup-unknown"),
            (
                FakeRadio::new(image("TC1D", "0.50", SIZE_A)),
                "firmware-below-minimum",
            ),
        ];
        for (radio, code) in cases {
            let (b, r) = write(radio, edited(), &d, confirmed);
            assert_eq!(r.unwrap_err().code(), code, "{confirmed}");
            assert_eq!(b.write_frames(), 0);
        }
    }
    let radio = FakeRadio::new(image("TC1B", "1.01", SIZE_B));
    for confirmed in [false, true] {
        let (_, r) = write(
            FakeRadio::new(radio.image().to_vec()),
            edited(),
            &d,
            confirmed,
        );
        assert!(matches!(
            r.unwrap_err().code(),
            "model-mismatch" | "size-mismatch"
        ));
    }
}

#[test]
fn the_dry_run_lists_the_variants_of_the_image_model_and_whether_it_is_confirmed() {
    for confirmed in [false, true] {
        let b = Bench::new(FakeRadio::new(held()));
        let r = Driver::<TcGate>::new(DriverOptions::default())
            .confirm_variant(confirmed)
            .write(edited(), &mut b.clone(), &mut b.clock())
            .unwrap();
        let Report::DryRun(p) = r else { panic!() };
        assert_eq!(
            p.variants,
            vec![PlannedVariant {
                model: "TC1D".into(),
                fields: FIELDS.map(String::from).to_vec()
            }]
        );
        assert_eq!(p.variant_confirmed, confirmed);
    }
    // the variant model sees the base model; a model without a pair lists none
    let mut img = edited();
    img[4..8].copy_from_slice(b"TC1D");
    let b = Bench::new(FakeRadio::new(held()));
    let Report::DryRun(p) = Driver::<TcGate>::new(DriverOptions::default())
        .write(img, &mut b.clone(), &mut b.clock())
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(p.variants[0].model, "TC1A");
    let b = Bench::new(FakeRadio::new(image("TC1B", "1.01", SIZE_B)));
    let Report::DryRun(p) = Driver::<TcGate>::new(DriverOptions::default())
        .write(
            image("TC1B", "1.01", SIZE_B),
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap()
    else {
        panic!()
    };
    assert!(p.variants.is_empty() && !p.variant_confirmed);
}

#[test]
fn the_driver_is_unconfirmed_by_default_and_a_second_write_is_not_confirmed_by_the_first() {
    let d = dir("default");
    let driver = Driver::<TcGate>::new(live(&d));
    let confirmed = Driver::<TcGate>::new(live(&d)).confirm_variant(true);
    let b = Bench::new(FakeRadio::new(image("TC1D", "1.01", SIZE_A)));
    let e = confirmed
        .write(edited(), &mut b.clone(), &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "policy-refused");
    let b = Bench::new(FakeRadio::new(image("TC1D", "1.01", SIZE_A)));
    let e = driver
        .write(edited(), &mut b.clone(), &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "variant-confirmation-required");
    let b = Bench::new(FakeRadio::new(image("TC1D", "1.01", SIZE_A)));
    let e = Driver::<TcGate>::new(live(&d))
        .confirm_variant(true)
        .confirm_variant(false)
        .write(edited(), &mut b.clone(), &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "variant-confirmation-required");
}

/// The identity of the backup: a radio whose byte 200 holds `0x77` reports the variant model (the image policy lets
/// that byte change), every other image the base model.
fn marked_identity(image: &[u8]) -> Option<Identity> {
    let mut id = TcGate::identity(image)?;
    if image.get(200) == Some(&0x77) {
        id.model = "TC1D".into();
    }
    Some(id)
}

#[test]
fn a_confirmed_write_runs_the_backup_the_write_session_and_the_full_read_back() {
    let d = dir("complete");
    let mut radio_image = held();
    radio_image[200] = 0x77;
    let mut pack = Driver::<TcGate>::fns();
    pack.identity = marked_identity;
    // the stub reports TC1D while the header holds TC1A: no model-string position applies to this stub
    pack.compat = rigpack_proto::CompatSet::default;
    // R10.17: the protocol text declares what the hooks return for the stub's identities
    let pack = crate::driver::declared_tests::matching(
        pack,
        &["TC1A", "TC1D"].map(crate::driver::declared_tests::tc),
    );
    let run = |confirmed: bool| {
        let b = Bench::new(FakeRadio::new(radio_image.clone()));
        let r = run_variant(
            &pack,
            &live(&d),
            confirmed,
            edited(),
            &mut b.clone(),
            &mut b.clock(),
        );
        (b, r)
    };
    let (b, r) = run(false);
    assert_eq!(r.unwrap_err().code(), "variant-confirmation-required");
    assert_eq!(b.write_frames(), 0);
    let (b, r) = run(true);
    let Report::Written(w) = r.unwrap() else {
        panic!("expected a live write")
    };
    assert!(w.blocks_written > 0 && w.reconnect_attempts >= 1);
    assert!(b.write_frames() > 0);
    assert_eq!(w.identity.model, "TC1A");
    assert_eq!(fs::read(&w.backup).unwrap(), radio_image);
}
