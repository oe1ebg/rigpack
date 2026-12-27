//! The secret guard of step 5 (P48, ADR 0033 WP18; SPEC G3, R10) against the toyclone fake radio on the bench. For an
//! image whose identity has a secret view, the image to be written is compared with the privileged backup in every
//! range of the view; a difference without the run's `allow_secret_change` is `secret-differs`, before the backup is
//! saved and before any write-path frame. The declarations are made up and built in code; the fake radio holds other
//! bytes in the secret range than the image. Data-free: the images are built by the bench.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::driver::expected_identity;
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{
    ApprovedImage, DriverPack, GatePath, Identity, LiveSetOptions, Machine, ProtoError, Readback,
    Restore, SecretView, Span,
};
use serde_json::{json, Value};

use super::exchange::GateFn;
use super::{readback, restore, run_variant, PackFns, Report, SecretDiff, SecretGuardRecord};
use crate::report::RestoreReport;
use crate::tests::bench::{edited, held, Bench};
use crate::{Driver, DriverError, DriverOptions, Written};

/// The secret range of the test's view.
const AT: usize = 300;
const SIZE: usize = 4;

thread_local! {
    static DECLS: RefCell<Readback> = RefCell::new(Readback::default());
}

fn declare(decls: Readback) {
    DECLS.with(|d| *d.borrow_mut() = decls);
}

fn decls_of(_: &Identity) -> Readback {
    DECLS.with(|d| d.borrow().clone())
}

fn view() -> SecretView {
    SecretView {
        key: "secret".into(),
        ranges: vec![Span {
            offset: AT,
            size: SIZE,
        }],
        fill: 0xFF,
        opt_in: "tc_diagnostics".into(),
        entries: vec!["rd_diagnostics".into()],
    }
}

fn secret() -> Readback {
    Readback::new(Vec::new(), Vec::new(), Some(view()), None)
}

/// The plan read of toyclone, as the privileged read of the test's view.
fn privileged(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    TcGate::read_machine(identity)
}

/// What the radio holds: the held image with one byte of the secret range changed, so the image to be written (the
/// edited image, whose secret range is the held one) differs from the radio's backup there.
fn changed() -> Vec<u8> {
    let mut v = held();
    v[AT + 1] ^= 0x01;
    v
}

fn no_write(
    _: &Identity,
    _: ApprovedImage,
    _: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a refused run never calls the write factory")
}

fn no_approve(_: &[u8], _: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    panic!("a refused run never calls the image policy")
}

fn no_drift(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a refused run never runs a drift check")
}

fn read_gate_only(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    assert_eq!(
        path,
        GatePath::Read,
        "a refused run builds no write-path gate"
    );
    (Driver::<TcGate>::fns().gate)(path, identity, narrowed)
}

fn refusing_policy(_: &[u8], _: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    Err(DriverError::Pack(ProtoError::Spec {
        step: "policy".into(),
        message: "refused by the test".into(),
    }))
}

/// The toyclone table with the test's declarations.
fn hooks() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.readback = decls_of;
    pack.privileged_read = privileged;
    pack
}

/// [`hooks`] with a protocol text that declares what its hooks return (R10.17).
fn pack() -> PackFns {
    super::declared_tests::matching(hooks(), &[super::declared_tests::tc("TC1A")])
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-secret-unit-{}-{name}",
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
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        allow_secret_change: flag,
        ..DriverOptions::default()
    }
}

/// A write of the edited image to a radio holding [`changed`]: the result, the bench and the files saved.
struct Run {
    result: Result<Report, DriverError>,
    bench: Bench,
    saved: usize,
}

fn write(pack: &PackFns, name: &str, live: bool, flag: bool) -> Run {
    write_to(pack, changed(), name, live, flag)
}

fn write_to(pack: &PackFns, radio: Vec<u8>, name: &str, live: bool, flag: bool) -> Run {
    let d = folder(name);
    let bench = Bench::new(FakeRadio::new(radio));
    let result = run_variant(
        pack,
        &options(&d, live, flag),
        false,
        edited(),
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

fn written(r: &Run) -> &Written {
    match &r.result {
        Ok(Report::Written(w)) => w,
        other => panic!("expected a live write, got {other:?}"),
    }
}

/// The key of the toyclone region that holds `offset`.
fn region_at(offset: usize) -> String {
    let identity = TcGate::identity(&held()).unwrap();
    (Driver::<TcGate>::fns().regions)(&identity)
        .iter()
        .find(|r| (r.offset..r.offset + r.size).contains(&offset))
        .map(|r| r.key.clone())
        .unwrap()
}

fn diff() -> SecretDiff {
    SecretDiff {
        key: "secret".into(),
        offset: AT,
        size: SIZE,
        region: region_at(AT),
    }
}

// ------------------------------------------------------------------ the compare

#[test]
fn the_compare_lists_each_differing_view_once_with_its_first_differing_range_and_region() {
    let regions = (Driver::<TcGate>::fns().regions)(&TcGate::identity(&held()).unwrap());
    let image = edited();
    assert!(readback::secret_diffs(&image, &image, regions, &secret()).is_empty());
    assert!(readback::secret_diffs(&image, &held(), regions, &Readback::default()).is_empty());
    let mut radio = image.clone();
    radio[AT + 2] ^= 0x10;
    assert_eq!(
        readback::secret_diffs(&image, &radio, regions, &secret()),
        [diff()]
    );
    // the first differing range of the view, and `image` where no region holds it
    let two = Readback::new(
        Vec::new(),
        Vec::new(),
        Some(SecretView {
            ranges: vec![
                Span {
                    offset: AT,
                    size: SIZE,
                },
                Span { offset: 8, size: 2 },
            ],
            ..view()
        }),
        None,
    );
    let mut other = image.clone();
    other[9] ^= 0x01;
    assert_eq!(
        readback::secret_diffs(&image, &other, &[], &two),
        [SecretDiff {
            key: "secret".into(),
            offset: 8,
            size: 2,
            region: "image".into(),
        }]
    );
}

#[test]
fn a_range_outside_either_image_counts_as_differing() {
    let outside = |offset: usize, size: usize| {
        Readback::new(
            Vec::new(),
            Vec::new(),
            Some(SecretView {
                ranges: vec![Span { offset, size }],
                ..view()
            }),
            None,
        )
    };
    let image = edited();
    let end = image.len();
    let short = image[..end - 2].to_vec();
    for (a, b, decls) in [
        (&image, &image, outside(end - 1, 4)),
        (&image, &short, outside(end - 4, 4)),
        (&short, &image, outside(end - 4, 4)),
        (&image, &image, outside(usize::MAX, 2)),
    ] {
        let d = readback::secret_diffs(a, b, &[], &decls);
        assert_eq!(d.len(), 1, "{decls:?}");
        assert_eq!(d[0].region, "image");
    }
}

// ------------------------------------------------------------------ the flow

#[test]
fn a_secret_range_that_differs_is_refused_before_the_backup_is_saved_and_before_any_write_frame() {
    declare(secret());
    let mut p = pack();
    p.write = no_write;
    p.approve = no_approve;
    p.drift = no_drift;
    p.gate = read_gate_only;
    let r = write(&p, "refused", true, false);
    assert_eq!(r.bench.write_frames(), 0);
    assert_eq!(r.bench.opens().len(), 1, "only the backup session opened");
    assert_eq!(r.saved, 0, "no backup file and no sidecar");
    assert!(r.bench.sent().iter().all(|f| f.path == GatePath::Read));
    let e = r.result.unwrap_err();
    assert_eq!(e.code(), "secret-differs");
    let want = diff();
    assert!(
        matches!(
            &e,
            DriverError::SecretDiffers { view, offset, size, region }
                if *view == want.key && *offset == AT && *size == SIZE && *region == want.region
        ),
        "{e:?}"
    );
    // never a byte value of either side of the range
    let text = format!("{e} {e:?}");
    for b in &edited()[AT..AT + SIZE] {
        assert!(!text.contains(&format!("{b:#04x}")), "{text}");
    }
}

#[test]
fn the_flag_lets_the_write_go_ahead_and_the_report_names_the_view() {
    declare(secret());
    let r = write(&pack(), "allowed", true, true);
    let w = written(&r);
    assert!(r.bench.write_frames() > 0);
    assert_eq!(
        r.saved, 4,
        "the backup and its sidecar, the payload and the plan"
    );
    assert_eq!(
        w.secret_guard,
        SecretGuardRecord {
            checked: true,
            allow_secret_change: true,
            differing: vec![diff()],
        }
    );
    // the radio holds the image that was written, the secret range included
    assert_eq!(r.bench.radio.borrow().image(), &edited()[..]);
}

#[test]
fn equal_secret_ranges_pass_the_guard_with_or_without_the_flag() {
    for flag in [false, true] {
        declare(secret());
        let r = write_to(&pack(), held(), "equal", true, flag);
        assert_eq!(
            written(&r).secret_guard,
            SecretGuardRecord {
                checked: true,
                allow_secret_change: flag,
                differing: Vec::new(),
            }
        );
    }
}

#[test]
fn the_flag_does_not_pass_a_refusal_of_another_check() {
    declare(secret());
    let mut p = pack();
    p.approve = refusing_policy;
    let r = write(&p, "policy", true, true);
    assert_eq!(r.bench.write_frames(), 0);
    let e = r.result.unwrap_err();
    assert!(e.to_string().contains("refused by the test"), "{e}");
}

#[test]
fn a_model_without_a_secret_view_is_never_refused() {
    declare(Readback::default());
    let r = write(&pack(), "plain", true, false);
    let w = written(&r);
    assert_eq!(w.secret_guard, SecretGuardRecord::default());
}

#[test]
fn the_dry_run_plan_lists_the_secret_views_and_the_flag() {
    for flag in [false, true] {
        declare(secret());
        let r = write(&pack(), "dry", false, flag);
        let plan = match r.result {
            Ok(Report::DryRun(p)) => p,
            other => panic!("{other:?}"),
        };
        assert!(r.bench.opens().is_empty());
        assert!(r.bench.sent().is_empty());
        assert_eq!(plan.secret_views.len(), 1);
        assert_eq!(plan.secret_views[0].key, "secret");
        assert_eq!(plan.secret_views[0].ranges, view().ranges);
        assert_eq!(plan.allow_secret_change, flag);
    }
    declare(Readback::default());
    let r = write(&pack(), "dry-plain", false, true);
    match r.result {
        Ok(Report::DryRun(p)) => assert!(p.secret_views.is_empty()),
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------------------ the restore

fn declared() -> Identity {
    Identity {
        model: "TC1C".to_string(),
        ..expected_identity("TC1C").unwrap()
    }
}

fn declared_restore(_: &Identity) -> Option<Restore> {
    TcGate::restore(&declared())
}

fn declared_options(_: &Identity) -> LiveSetOptions {
    TcGate::live_set_options(&declared())
}

fn declared_get(_: &Identity, keys: &[&str]) -> Result<Box<dyn Machine>, ProtoError> {
    TcGate::live_get_machine(&declared(), keys)
}

fn declared_set(_: &Identity, pairs: &[(&str, Value)]) -> Result<Box<dyn Machine>, ProtoError> {
    TcGate::live_set_machine(&declared(), pairs)
}

/// A toyclone container of `image` marked as read from a radio.
fn container(image: &[u8]) -> Vec<u8> {
    let base = rigpack_pack_toyclone::image_base(&rigpack_pack_toyclone::toyclone_codec());
    let mut c = vec![0u8; base];
    c[..4].copy_from_slice(b"TOYC");
    c.extend_from_slice(image);
    c.extend_from_slice(&[0, 0]);
    c[rigpack_pack_toyclone::CONTAINER_STATE_AT] = rigpack_pack_toyclone::STATE_RADIO_READ;
    c
}

fn restore_run(name: &str, live: bool) -> Result<RestoreReport, crate::error::RestoreError> {
    let mut p = pack();
    p.restore = declared_restore;
    p.live_set_options = declared_options;
    p.live_get = declared_get;
    p.live_set = declared_set;
    let p = super::declared_tests::matching(p, &[super::declared_tests::tc("TC1A")]);
    let d = folder(name);
    let b = Bench::new(FakeRadio::new(changed()));
    let mut flag = b.radio.borrow().interrupt_flag();
    let r = restore::run(
        &p,
        &options(&d, live, true),
        false,
        &container(&edited()),
        &[("squelch", json!(4))],
        &mut b.clone(),
        &mut b.clock(),
        &mut flag,
    );
    fs::remove_dir_all(&d).unwrap();
    r
}

#[test]
fn a_restore_does_not_run_the_guard() {
    declare(secret());
    let done = match restore_run("restore", true).unwrap() {
        RestoreReport::Done(d) => d,
        other => panic!("{other:?}"),
    };
    match &done.write {
        Report::Written(w) => assert_eq!(w.secret_guard, SecretGuardRecord::default()),
        other => panic!("{other:?}"),
    }
    // its dry-run plan lists no secret view, and the caller's flag does not reach it
    declare(secret());
    match restore_run("restore-dry", false).unwrap() {
        RestoreReport::DryRun(p) => {
            assert!(p.write.secret_views.is_empty());
            assert!(!p.write.allow_secret_change);
        }
        other => panic!("{other:?}"),
    }
}
