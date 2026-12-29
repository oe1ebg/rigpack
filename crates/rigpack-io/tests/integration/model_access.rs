//! The model access of the driver (SPEC G3, R10, R16; capability P43, ADR 0033 approval (c)) over the toyclone fake
//! radio, through the public driver entries.
//!
//! The toyclone scenarios `unverified_refused` and `unverified_allowed` of `conformance/toyclone/driver/` prove the
//! status rule on the pack's own unverified model (they are replayed by `driver.rs`). The paths that toyclone's own
//! protocol never forbids, and the status unknown, are proven here with the doubles of `src/tests/doubles.rs`: toyclone
//! with a fixed model access. A forbidden write is refused before any line opens, with and without the flag. An unknown
//! model is refused on the write path with and without the flag, after the backup read. A forbidden read is refused
//! before any line opens, and an unverified model is read without the flag.

use std::fs;
use std::path::PathBuf;

use rigpack_io::{Driver, DriverError, DriverOptions, FakeOpener, Report, Transcript};
use rigpack_proto::{DriverPack, GatePath};

use super::doubles::{
    TcAccessLess, TcAccessMore, TcReadWriteForbidden, TcStatusBetter, TcStatusUnknown,
    TcStatusUnverified, TcWriteForbidden,
};
use super::driver::{all_scenarios, Counted};
use super::root;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-access-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The transcripts and the image of the driver scenario `name`.
fn scenario(name: &str) -> (Vec<Transcript>, Vec<u8>) {
    let files = all_scenarios().remove(name).unwrap();
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    let transcripts = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    (transcripts, image)
}

fn options(d: &std::path::Path, live: bool, allow: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        allow_unverified: allow,
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    }
}

fn write<P: DriverPack + 'static>(
    name: &str,
    live: bool,
    allow: bool,
) -> (Result<Report, DriverError>, FakeOpener) {
    let (transcripts, image) = scenario("success");
    let mut opener = FakeOpener::new(transcripts);
    let d = dir(name);
    let result =
        Driver::<P>::new(options(&d, live, allow)).write(image, &mut opener, &mut Counted(0));
    (result, opener)
}

fn refused(r: &Result<Report, DriverError>) -> (&'static str, String) {
    match r {
        Err(e) => (e.code(), e.to_string()),
        Ok(r) => panic!("expected a refusal, got {r:?}"),
    }
}

fn no_write_frame(opener: &FakeOpener) {
    for link in opener.links() {
        assert!(link
            .borrow()
            .sent()
            .iter()
            .all(|f| f.path == GatePath::Read));
    }
}

#[test]
fn a_forbidden_write_is_refused_before_any_line_opens_with_and_without_the_flag_live_or_not() {
    for (live, allow) in [(false, false), (false, true), (true, false), (true, true)] {
        let (r, opener) = write::<TcWriteForbidden>("forbidden-write", live, allow);
        let (code, text) = refused(&r);
        assert_eq!(code, "model-write-not-allowed", "{live} {allow}");
        assert!(text.contains("TC1A") && text.contains("verified"), "{text}");
        assert_eq!(opener.attempts(), 0, "{live} {allow}");
    }
    let (r, opener) = write::<TcReadWriteForbidden>("forbidden-both", true, true);
    assert_eq!(refused(&r).0, "model-write-not-allowed");
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_hook_that_allows_more_or_less_than_the_dictionary_is_refused_before_any_line_opens() {
    for live in [false, true] {
        for (r, opener) in [
            write::<TcAccessMore>("access-more", live, true),
            write::<TcAccessLess>("access-less", live, true),
        ] {
            let (code, text) = refused(&r);
            assert_eq!(code, "pack", "{live}");
            assert!(text.contains("model_access"), "{text}");
            assert_eq!(opener.attempts(), 0, "{live}");
        }
    }
}

#[test]
fn a_hook_status_better_than_the_declared_one_is_refused_before_any_line_opens() {
    // the image is TC1F: the dictionary lists it as unverified, the hook says verified
    let (transcripts, image) = scenario("unverified_refused");
    for live in [false, true] {
        for allow in [false, true] {
            let mut opener = FakeOpener::new(transcripts.clone());
            let d = dir("better-status");
            let r = Driver::<TcStatusBetter>::new(options(&d, live, allow)).write(
                image.clone(),
                &mut opener,
                &mut Counted(0),
            );
            let (code, text) = refused(&r);
            assert_eq!(code, "pack", "{live} {allow}");
            assert!(text.contains("model_access"), "{text}");
            assert_eq!(opener.attempts(), 0, "{live} {allow}");
        }
    }
}

#[test]
fn an_unknown_model_is_refused_after_the_backup_read_with_and_without_the_flag() {
    for allow in [false, true] {
        let (r, opener) = write::<TcStatusUnknown>("unknown", true, allow);
        let (code, text) = refused(&r);
        assert_eq!(code, "model-unknown", "{allow}");
        assert!(text.contains("TC1A") && text.contains("unknown"), "{text}");
        // the backup session ran and nothing went out on the write path
        assert!(opener.attempts() >= 1);
        no_write_frame(&opener);
    }
}

#[test]
fn an_unverified_model_needs_the_flag_and_the_flag_alone_lets_it_through() {
    let (r, opener) = write::<TcStatusUnverified>("unverified-refused", true, false);
    let (code, text) = refused(&r);
    assert_eq!(code, "model-unverified");
    assert!(
        text.contains("TC1A") && text.contains("unverified"),
        "{text}"
    );
    assert_eq!(opener.attempts(), 1);
    no_write_frame(&opener);
    let (r, _) = write::<TcStatusUnverified>("unverified-allowed", true, true);
    assert!(matches!(r, Ok(Report::Written(_))), "{r:?}");
}

#[test]
fn a_dry_run_reports_the_status_and_lists_the_missing_flag() {
    for (allow, listed) in [(false, true), (true, false)] {
        let (r, opener) = write::<TcStatusUnverified>("dry", false, allow);
        let Ok(Report::DryRun(plan)) = r else {
            panic!("expected a plan, got {r:?}");
        };
        assert_eq!(plan.model_status, rigpack_spec::ModelStatus::Unverified);
        assert_eq!(plan.allow_unverified, allow);
        assert_eq!(
            plan.missing.iter().any(|m| m.contains("allow-unverified")),
            listed
        );
        assert_eq!(opener.attempts(), 0);
    }
}

fn read<P: DriverPack + 'static>(
    name: &str,
) -> (
    Result<rigpack_io::ReadImage, DriverError>,
    FakeOpener,
    PathBuf,
) {
    let (transcripts, image) = scenario("success");
    let id = P::identity(&image).unwrap();
    let mut opener = FakeOpener::new(transcripts.into_iter().take(1).collect());
    let d = dir(name);
    let result =
        Driver::<P>::new(options(&d, false, false)).read(&id, &mut opener, &mut Counted(0));
    (result, opener, d)
}

#[test]
fn a_forbidden_read_is_refused_before_any_frame_and_an_unverified_read_needs_no_flag() {
    let (r, opener, d) = read::<TcReadWriteForbidden>("read-forbidden");
    let e = r.unwrap_err();
    assert_eq!(e.code(), "model-read-not-allowed");
    assert!(e.to_string().contains("TC1A"), "{e}");
    assert_eq!(opener.attempts(), 0);
    assert_eq!(fs::read_dir(&d).unwrap().count(), 0);
    // an unverified model whose read is allowed is read without any flag
    let (r, _, _) = read::<TcStatusUnverified>("read-unverified");
    assert!(r.is_ok(), "{r:?}");
    let (r, _, _) = read::<TcStatusUnknown>("read-unknown");
    assert!(r.is_ok(), "{r:?}");
}
