//! The model access of the driver (SPEC G3, R10; schema 0.3.24, capability P43, ADR 0033 approval (c)) against the
//! toyclone fake radio on the bench. The pack table is toyclone's with a fixed model access, so every status and every
//! allowance is proven on the same radio: a forbidden write is refused before any line opens, flag or not; an
//! unverified model is refused after the backup identity checks without the explicit flag and written with it; an
//! unknown model is refused on the write path, flag or not; a forbidden read is refused before any frame, and again on
//! the identity that was read before anything is saved; an unverified or unknown model is read without a flag. The live
//! set follows the same rule after its backup identity check.

use std::cell::Cell;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{
    ApprovedImage, DriverPack, Identity, Machine, ModelAccess, ProtoError, ReadMode,
};
use rigpack_spec::ModelStatus;
use serde_json::json;

use super::flow;
use super::live::{self, LiveReport};
use super::rules::{MISSING_FLAG, MISSING_MODEL};
use super::session::{pump, StreamLines};
use super::step::Core;
use super::{run, run_variant, PackFns, ReadImage, Report};
use crate::tests::bench::{edited, held, image, Bench, SIZE_A};
use crate::{Driver, DriverError, DriverOptions};

fn access(status: ModelStatus, read: bool, write: bool) -> ModelAccess {
    ModelAccess {
        status,
        read,
        write,
    }
}

fn verified(_: &str) -> ModelAccess {
    access(ModelStatus::Verified, true, true)
}

fn unverified(_: &str) -> ModelAccess {
    access(ModelStatus::Unverified, true, true)
}

fn unknown(_: &str) -> ModelAccess {
    access(ModelStatus::Unknown, true, true)
}

fn write_forbidden(_: &str) -> ModelAccess {
    access(ModelStatus::Verified, true, false)
}

fn read_forbidden(_: &str) -> ModelAccess {
    access(ModelStatus::Verified, false, false)
}

/// Only the variant model TC1D is unverified.
fn variant_unverified(model: &str) -> ModelAccess {
    match model {
        "TC1D" => unverified(model),
        _ => verified(model),
    }
}

thread_local! {
    static ASKED: Cell<u32> = const { Cell::new(0) };
}

/// The read is allowed when first asked (the expected identity) and forbidden after (the identity that was read).
fn read_forbidden_after_first(_: &str) -> ModelAccess {
    let n = ASKED.with(|c| c.replace(c.get() + 1));
    access(ModelStatus::Verified, n == 0, false)
}

fn no_write(
    _: &Identity,
    _: ApprovedImage,
    _: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a refused model never reaches the write factory")
}

/// toyclone's pack table with `model_access`; the write factory panics unless `factory` is set.
fn pack(model_access: fn(&str) -> ModelAccess, factory: bool) -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.model_access = model_access;
    // the double's version dictionary declares every model verified, so no hook status is better and only the hook's
    // status, the allowances and the flag decide here (the status comparison of ADR 0056 has its own tests below)
    pack.declared_status = |_| ModelStatus::Verified;
    if !factory {
        pack.write = no_write;
    }
    pack
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-access-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(d: &Path, live: bool, allow_unverified: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        allow_unverified,
        ..DriverOptions::default()
    }
}

fn files(d: &Path) -> usize {
    fs::read_dir(d).unwrap().count()
}

/// `pack` with a protocol text that declares the allowances of its hook (R10.16). The protocol text is written for the
/// allowances only; the pack keeps its declared status, so a better hook status is still refused (ADR 0056).
fn declared(pack: &PackFns) -> PackFns {
    let base = PackFns {
        declared_status: declared_verified,
        ..*pack
    };
    PackFns {
        declared_status: pack.declared_status,
        ..super::declared_tests::matching(base, &["TC1A", "TC1D"].map(super::declared_tests::tc))
    }
}

/// A write of `img` to a radio holding `radio`, with the variant confirmation set.
fn write_to(
    pack: &PackFns,
    radio: Vec<u8>,
    img: Vec<u8>,
    name: &str,
    live: bool,
    flag: bool,
) -> (Result<Report, DriverError>, Bench, usize) {
    let d = dir(name);
    let b = Bench::new(FakeRadio::new(radio));
    let mut opener = b.clone();
    let r = run_variant(
        &declared(pack),
        &options(&d, live, flag),
        true,
        img,
        &mut opener,
        &mut b.clock(),
    );
    let saved = files(&d);
    fs::remove_dir_all(&d).unwrap();
    (r, b, saved)
}

fn write(
    pack: &PackFns,
    name: &str,
    live: bool,
    flag: bool,
) -> (Result<Report, DriverError>, Bench, usize) {
    write_to(pack, held(), edited(), name, live, flag)
}

fn refusal(r: Result<Report, DriverError>) -> DriverError {
    match r {
        Err(e) => e,
        Ok(r) => panic!("expected a refusal, got {r:?}"),
    }
}

#[test]
fn a_forbidden_write_is_refused_before_any_line_opens_live_or_dry_flag_or_not() {
    for (access, name) in [
        (write_forbidden as fn(&str) -> ModelAccess, "write"),
        (read_forbidden, "both"),
    ] {
        for live in [false, true] {
            for flag in [false, true] {
                let (r, b, saved) = write(&pack(access, false), name, live, flag);
                let e = refusal(r);
                assert_eq!(e.code(), "model-write-not-allowed", "{live} {flag}");
                let text = e.to_string();
                assert!(text.contains("TC1A") && text.contains("verified"), "{text}");
                assert!(b.opens().is_empty() && b.sent().is_empty());
                assert_eq!(saved, 0);
            }
        }
    }
}

#[test]
fn an_unverified_model_is_refused_after_the_backup_checks_without_the_flag_and_written_with_it() {
    let (r, b, saved) = write(&pack(unverified, false), "unverified", true, false);
    let e = refusal(r);
    assert_eq!(e.code(), "model-unverified");
    assert!(e.to_string().contains("TC1A") && e.to_string().contains("unverified"));
    // the backup was read on one line; nothing was saved and nothing went out on the write path
    assert_eq!(b.opens().len(), 1);
    assert!(!b.sent().is_empty());
    assert_eq!(b.write_frames(), 0);
    assert_eq!(saved, 0);
    let j = crate::report::error_json(&e);
    assert_eq!(
        (&j["code"], &j["model"], &j["status"]),
        (
            &json!("model-unverified"),
            &json!("TC1A"),
            &json!("unverified")
        )
    );

    let (r, b, saved) = write(&pack(unverified, true), "unverified-flag", true, true);
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
    assert!(b.write_frames() > 0);
    // the backup and its sidecar, the payload and the plan (P49)
    assert_eq!(saved, 4);
}

#[test]
fn a_verified_model_is_written_without_the_flag() {
    let (r, _, saved) = write(&pack(verified, true), "verified", true, false);
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
    assert_eq!(saved, 4);
}

#[test]
fn an_unknown_model_is_refused_on_the_write_path_with_and_without_the_flag() {
    for flag in [false, true] {
        let (r, b, saved) = write(&pack(unknown, false), "unknown", true, flag);
        let e = refusal(r);
        assert_eq!(e.code(), "model-unknown", "{flag}");
        assert!(e.to_string().contains("TC1A") && e.to_string().contains("unknown"));
        assert_eq!(b.opens().len(), 1);
        assert_eq!(b.write_frames(), 0);
        assert_eq!(saved, 0);
    }
}

#[test]
fn a_confirmed_variant_pair_still_needs_the_flag_when_either_model_is_unverified() {
    let tc1d = |base: Vec<u8>| {
        let mut v = base;
        v[4..8].copy_from_slice(b"TC1D");
        v
    };
    // the radio's model is the unverified one, then the image's
    for (radio, img) in [
        (image("TC1D", "1.01", SIZE_A), edited()),
        (held(), tc1d(edited())),
    ] {
        let p = pack(variant_unverified, false);
        let (r, b, saved) = write_to(&p, radio.clone(), img.clone(), "variant", true, false);
        let e = refusal(r);
        assert_eq!(e.code(), "model-unverified");
        assert!(e.to_string().contains("TC1D"), "{e}");
        assert_eq!((b.write_frames(), saved), (0, 0));
        // with the flag the run goes on to the backup save; the image policy then decides (it refuses the model bytes)
        let p = pack(variant_unverified, true);
        let (r, b, saved) = write_to(&p, radio, img, "variant-flag", true, true);
        assert_ne!(refusal(r).code(), "model-unverified");
        assert_eq!((b.write_frames(), saved), (0, 2));
    }
}

#[test]
fn the_dry_run_reports_the_status_and_the_flag_and_lists_what_is_missing() {
    for (access, flag, status, label) in [
        (
            verified as fn(&str) -> ModelAccess,
            false,
            ModelStatus::Verified,
            None,
        ),
        (
            unverified,
            false,
            ModelStatus::Unverified,
            Some(MISSING_FLAG),
        ),
        (unverified, true, ModelStatus::Unverified, None),
        (unknown, true, ModelStatus::Unknown, Some(MISSING_MODEL)),
    ] {
        let (r, b, saved) = write(&pack(access, false), "dry", false, flag);
        let Ok(Report::DryRun(plan)) = r else {
            panic!("{r:?}")
        };
        assert_eq!((plan.model_status, plan.allow_unverified), (status, flag));
        assert_eq!(plan.missing.first(), Some(&"live flag"));
        assert_eq!(plan.missing.get(1).copied(), label);
        assert!(MISSING_FLAG.contains("allow-unverified"));
        assert!(b.opens().is_empty() && saved == 0);
    }
}

#[test]
fn the_plain_write_entry_carries_the_flag_of_its_options() {
    let d = dir("entry");
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let r = run(
        &pack(unverified, false),
        &options(&d, true, false),
        edited(),
        &mut opener,
        &mut b.clock(),
    );
    assert_eq!(refusal(r).code(), "model-unverified");
    fs::remove_dir_all(&d).unwrap();
}

// ------------------------------------------------------------------ read

fn read(pack: &PackFns, name: &str) -> (Result<ReadImage, DriverError>, Bench, usize) {
    let d = dir(name);
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let id = TcGate::identity(&held()).unwrap();
    let core = Core::new(flow::read(
        *pack,
        options(&d, false, false),
        id,
        None,
        ReadMode::Plan,
    ));
    let r = pump(core, &mut StreamLines(&mut opener), &mut b.clock());
    let saved = files(&d);
    fs::remove_dir_all(&d).unwrap();
    (r, b, saved)
}

#[test]
fn a_forbidden_read_is_refused_before_any_frame() {
    let (r, b, saved) = read(&pack(read_forbidden, false), "read-forbidden");
    let e = r.unwrap_err();
    assert_eq!(e.code(), "model-read-not-allowed");
    assert!(e.to_string().contains("TC1A") && e.to_string().contains("verified"));
    assert!(b.opens().is_empty() && b.sent().is_empty());
    assert_eq!(saved, 0);
}

#[test]
fn a_forbidden_read_of_the_identity_that_was_read_saves_nothing() {
    ASKED.with(|c| c.set(0));
    let (r, b, saved) = read(&pack(read_forbidden_after_first, false), "read-after");
    assert_eq!(r.unwrap_err().code(), "model-read-not-allowed");
    assert_eq!(b.opens().len(), 1);
    assert_eq!(saved, 0);
}

#[test]
fn an_unverified_or_unknown_model_is_read_without_a_flag() {
    for access in [unverified as fn(&str) -> ModelAccess, unknown] {
        let (r, _, saved) = read(&pack(access, false), "read-ok");
        assert_eq!(r.unwrap().image, held());
        assert_eq!(saved, 2);
    }
}

// ------------------------------------------------------------------ live set

fn live_set(
    pack: &PackFns,
    name: &str,
    live: bool,
    flag: bool,
) -> (Result<LiveReport, DriverError>, Bench, usize) {
    let d = dir(name);
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let id = TcGate::identity(&held()).unwrap();
    let r = live::set(
        &declared(pack),
        &options(&d, live, flag),
        &id,
        &[("volume", json!(7))],
        &mut opener,
        &mut b.clock(),
    );
    let saved = files(&d);
    fs::remove_dir_all(&d).unwrap();
    (r, b, saved)
}

#[test]
fn a_live_set_follows_the_same_rule_after_its_backup_identity_check() {
    for flag in [false, true] {
        let (r, b, _) = live_set(&pack(write_forbidden, false), "live-forbidden", true, flag);
        assert_eq!(r.unwrap_err().code(), "model-write-not-allowed");
        assert!(b.opens().is_empty());
        let (r, b, saved) = live_set(&pack(unknown, false), "live-unknown", true, flag);
        assert_eq!(r.unwrap_err().code(), "model-unknown");
        assert_eq!((b.opens().len(), b.write_frames(), saved), (1, 0, 0));
    }
    let (r, b, saved) = live_set(&pack(unverified, false), "live-unverified", true, false);
    assert_eq!(r.unwrap_err().code(), "model-unverified");
    assert_eq!((b.opens().len(), b.write_frames(), saved), (1, 0, 0));
    let (r, b, _) = live_set(&pack(unverified, false), "live-unverified-flag", true, true);
    assert!(matches!(r, Ok(LiveReport::Set(_))), "{r:?}");
    assert!(b.write_frames() > 0);
    // a dry run opens nothing, whatever the status
    let (r, b, _) = live_set(&pack(unverified, false), "live-dry", false, false);
    assert!(matches!(r, Ok(LiveReport::DryRun(_))), "{r:?}");
    assert!(b.opens().is_empty());
}

// ------------------------------------------------------------------ status against the version dictionary (ADR 0056)
// REQ-1 (R10.16, R10.21): a better hook status ends the run with `pack` naming `model_access`; equal or worse passes.
// REQ-2 (R10.20): the comparison runs at every entry of the declaration check (write, restore, live set, the radio's
// identity before the backup is saved). REQ-4 (R7.3): the declared status comes only from `DriverPack::spec()`.

fn declared_verified(_: &str) -> ModelStatus {
    ModelStatus::Verified
}

fn declared_unverified(_: &str) -> ModelStatus {
    ModelStatus::Unverified
}

fn declared_unknown(_: &str) -> ModelStatus {
    ModelStatus::Unknown
}

/// The image's model TC1A is declared verified, the radio's variant model TC1D unverified.
fn declared_variant_unverified(model: &str) -> ModelStatus {
    match model {
        "TC1D" => ModelStatus::Unverified,
        _ => ModelStatus::Verified,
    }
}

/// `pack` whose version dictionary declares `status` for every model.
fn status_pack(
    hook: fn(&str) -> ModelAccess,
    status: fn(&str) -> ModelStatus,
    factory: bool,
) -> PackFns {
    let mut p = pack(hook, factory);
    p.declared_status = status;
    p
}

/// The pairs of a hook and a declared status where the hook's status is better.
type Hook = fn(&str) -> ModelAccess;
type Declared = fn(&str) -> ModelStatus;

fn better() -> [(Hook, Declared); 3] {
    [
        (verified, declared_unverified),
        (verified, declared_unknown),
        (unverified, declared_unknown),
    ]
}

fn names_model_access(e: &DriverError) {
    assert_eq!(e.code(), "pack", "{e}");
    let text = e.to_string();
    assert!(text.contains("model_access"), "{text}");
}

/// REQ-4 (R7.3): the driver's declared status is `DriverPack::spec()`, the pack's embedded spec, and nothing else.
#[test]
fn the_driver_takes_the_declared_status_from_the_pack_s_embedded_spec() {
    let fns = Driver::<TcGate>::fns();
    for model in ["TC1A", "TC1C", "TC1F", "TC9Z"] {
        assert_eq!(
            (fns.declared_status)(model),
            <TcGate as DriverPack>::spec().model_status(model),
            "{model}"
        );
    }
    assert_eq!((fns.declared_status)("TC1A"), ModelStatus::Verified);
    assert_eq!((fns.declared_status)("TC1C"), ModelStatus::Unverified);
    assert_eq!((fns.declared_status)("TC9Z"), ModelStatus::Unknown);
}

#[test]
fn the_status_order_refuses_only_a_better_hook_status() {
    use super::rules::{status_not_better, BETTER_STATUS};
    use ModelStatus::{Unknown, Unverified, Verified};
    for (hook, declared, refused) in [
        (Verified, Verified, false),
        (Verified, Unverified, true),
        (Verified, Unknown, true),
        (Unverified, Verified, false),
        (Unverified, Unverified, false),
        (Unverified, Unknown, true),
        (Unknown, Verified, false),
        (Unknown, Unverified, false),
        (Unknown, Unknown, false),
    ] {
        let r = status_not_better(hook, declared);
        assert_eq!(r.is_err(), refused, "{hook:?} {declared:?}");
        if refused {
            assert_eq!(r, Err(BETTER_STATUS));
        }
    }
}

#[test]
fn toyclone_s_own_hook_agrees_with_its_version_dictionary_for_listed_and_unlisted_models() {
    let fns = Driver::<TcGate>::fns();
    for model in ["TC1A", "TC1B", "TC1C", "TC1D", "TC1E", "TC1F", "TC9Z"] {
        let id = super::declared_tests::tc(model);
        assert_eq!(
            (fns.model_access)(model).status,
            (fns.declared_status)(model),
            "{model}"
        );
        // the model_access row holds for toyclone's own pack table
        let protocol = super::rules::protocol_of(fns.protocol).unwrap();
        let row = super::rules::DECLARATION_ROWS
            .iter()
            .find(|r| r.section == "model_access")
            .unwrap();
        assert_eq!((row.check)(&fns, &protocol, &id), Ok(()), "{model}");
    }
}

#[test]
fn a_better_hook_status_is_refused_before_any_line_live_or_dry_flag_or_not() {
    for (hook, status) in better() {
        for live in [false, true] {
            for flag in [false, true] {
                let (r, b, saved) = write(&status_pack(hook, status, false), "better", live, flag);
                let e = refusal(r);
                names_model_access(&e);
                assert!(b.opens().is_empty() && b.sent().is_empty(), "{live} {flag}");
                assert_eq!((b.write_frames(), saved), (0, 0));
            }
        }
    }
}

#[test]
fn a_hook_status_for_a_model_the_dictionary_does_not_list_is_refused_with_toyclone_s_own_spec() {
    // toyclone's version dictionary does not list TC9Z: a hook that calls it verified or unverified is better
    let fns = Driver::<TcGate>::fns();
    let id = super::declared_tests::tc("TC9Z");
    for hook in [verified as fn(&str) -> ModelAccess, unverified] {
        let p = PackFns {
            model_access: hook,
            ..fns
        };
        let e = super::rules::check_declarations(&p, &id).unwrap_err();
        names_model_access(&e);
    }
    // and TC1C, listed without verified: true, may not be called verified
    let id = super::declared_tests::tc("TC1C");
    let p = PackFns {
        model_access: verified,
        ..fns
    };
    names_model_access(&super::rules::check_declarations(&p, &id).unwrap_err());
}

#[test]
fn an_equal_or_worse_hook_status_is_not_refused_for_the_status() {
    // equal: unverified on both sides still needs the flag, and is written with it
    let (r, b, saved) = write(
        &status_pack(unverified, declared_unverified, false),
        "equal",
        true,
        false,
    );
    assert_eq!(refusal(r).code(), "model-unverified");
    assert_eq!((b.write_frames(), saved), (0, 0));
    let (r, b, saved) = write(
        &status_pack(unverified, declared_unverified, true),
        "equal-flag",
        true,
        true,
    );
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
    assert!(b.write_frames() > 0);
    assert_eq!(saved, 4);
    // worse: an unverified hook for a verified model needs the flag, an unknown hook stays refused
    let (r, _, _) = write(
        &status_pack(unverified, declared_verified, false),
        "worse",
        true,
        false,
    );
    assert_eq!(refusal(r).code(), "model-unverified");
    for status in [
        declared_verified as fn(&str) -> ModelStatus,
        declared_unverified,
    ] {
        let (r, _, _) = write(
            &status_pack(unknown, status, false),
            "worse-unknown",
            true,
            true,
        );
        assert_eq!(refusal(r).code(), "model-unknown");
    }
    // equal unknown: refused as unknown, not for the status
    let (r, _, _) = write(
        &status_pack(unknown, declared_unknown, false),
        "equal-unknown",
        true,
        true,
    );
    assert_eq!(refusal(r).code(), "model-unknown");
}

#[test]
fn a_better_status_of_the_radio_s_model_is_refused_after_the_backup_read_and_before_it_is_saved() {
    let mut radio = image("TC1D", "1.01", SIZE_A);
    radio[4..8].copy_from_slice(b"TC1D");
    let p = status_pack(verified, declared_variant_unverified, false);
    let (r, b, saved) = write_to(&p, radio, edited(), "radio-better", true, true);
    let e = refusal(r);
    names_model_access(&e);
    assert!(e.to_string().contains("TC1D"), "{e}");
    // the backup was read on one line; nothing was saved and no write frame went out
    assert_eq!(b.opens().len(), 1);
    assert_eq!((b.write_frames(), saved), (0, 0));
}

#[test]
fn a_live_set_with_a_better_hook_status_is_refused_live_or_dry_and_sends_no_frame() {
    for (hook, status) in better() {
        for live in [false, true] {
            for flag in [false, true] {
                let (r, b, saved) =
                    live_set(&status_pack(hook, status, false), "live-better", live, flag);
                names_model_access(&r.unwrap_err());
                assert!(b.opens().is_empty() && b.sent().is_empty());
                assert_eq!(saved, 0);
            }
        }
    }
}

// ------------------------------------------------------------------ REQ-3: a hook that agrees behaves as before

/// A write of `img` to a radio holding `img` (one channel byte changed) with toyclone's own pack table, unchanged.
fn own_write(
    pack: &PackFns,
    model: &str,
    name: &str,
    live: bool,
    flag: bool,
    expected_plan: Option<String>,
) -> (Result<Report, DriverError>, Bench, usize) {
    let radio = image(model, "1.01", SIZE_A);
    let mut img = radio.clone();
    img[200] = 0x5a;
    let d = dir(name);
    let b = Bench::new(FakeRadio::new(radio));
    let mut opener = b.clone();
    let mut o = options(&d, live, flag);
    o.expected_plan = expected_plan;
    let r = run(pack, &o, img, &mut opener, &mut b.clock());
    let saved = files(&d);
    fs::remove_dir_all(&d).unwrap();
    (r, b, saved)
}

fn plan_of(r: Result<Report, DriverError>) -> super::DryRunPlan {
    match r {
        Ok(Report::DryRun(plan)) => plan,
        r => panic!("expected a dry run, got {r:?}"),
    }
}

#[test]
fn req3_toyclone_s_own_hook_writes_an_unverified_model_only_with_the_flag_as_before() {
    let own = Driver::<TcGate>::fns();
    // the comparison cannot refuse here: the same table with the declared status taken from the hook itself is the
    // behaviour before the comparison existed
    let before = PackFns {
        declared_status: |m| (Driver::<TcGate>::fns().model_access)(m).status,
        ..own
    };
    // TC1F is listed without verified: true; without the flag the write ends with model-unverified, no write frame
    let (r, b, saved) = own_write(&own, "TC1F", "own-unverified", true, false, None);
    assert_eq!(refusal(r).code(), "model-unverified");
    assert_eq!((b.write_frames(), saved), (0, 0));
    // with the flag: the same plan digest as before the change, and the write runs, is read back and is reported
    let plan = plan_of(own_write(&own, "TC1F", "own-dry", false, true, None).0);
    let old = plan_of(own_write(&before, "TC1F", "before-dry", false, true, None).0);
    assert_eq!(plan, old);
    assert_eq!(
        super::digest::plan_digest(&plan),
        super::digest::plan_digest(&old)
    );
    assert_eq!(plan.model_status, ModelStatus::Unverified);
    let digest = Some(super::digest::plan_digest(&plan));
    let (r, b, saved) = own_write(&own, "TC1F", "own-flag", true, true, digest.clone());
    let (r0, b0, _) = own_write(&before, "TC1F", "before-flag", true, true, digest);
    let (Ok(Report::Written(w)), Ok(Report::Written(w0))) = (r, r0) else {
        panic!("both writes run")
    };
    assert!(b.write_frames() > 0 && saved == 4);
    assert_eq!(b.write_frames(), b0.write_frames());
    assert_eq!(
        (w.identity, w.sha256, w.blocks_written),
        (w0.identity, w0.sha256, w0.blocks_written)
    );
}

#[test]
fn req3_toyclone_s_own_hook_writes_a_verified_model_without_the_flag() {
    let own = Driver::<TcGate>::fns();
    let (r, b, saved) = own_write(&own, "TC1A", "own-verified", true, false, None);
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
    assert!(b.write_frames() > 0);
    assert_eq!(saved, 4);
}

// ------------------------------------------------------------------ REQ-2: read, identify and live get are unchanged

#[test]
fn a_read_an_identify_and_a_live_get_with_a_better_hook_status_run_as_before() {
    for (hook, status) in better() {
        let p = status_pack(hook, status, false);
        let (r, _, saved) = read(&p, "read-better");
        assert_eq!(r.unwrap().image, held());
        assert_eq!(saved, 2);

        let b = Bench::new(FakeRadio::new(held()));
        let mut opener = b.clone();
        let id = super::identify::identify(&p, &mut opener, &mut b.clock()).unwrap();
        assert_eq!(id.model, "TC1A");

        let b = Bench::new(FakeRadio::new(held()));
        let mut opener = b.clone();
        let values = live::get(&declared(&p), &id, &["volume"], &mut opener, &mut b.clock());
        assert!(values.is_ok(), "{values:?}");
    }
}
