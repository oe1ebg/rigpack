//! The secret guard (SPEC R10, G3; ADR 0033 WP18, capability P48) against the scenarios `secret_refused` and
//! `secret_allowed` of `conformance/toyclone/driver/`: the image is for the made-up model TC1E, whose secret view the
//! pack declares, and the radio's privileged backup holds other bytes in the declared range. Without the explicit flag
//! the run ends with `secret-differs` after the privileged backup read, before the backup is saved and before any
//! write-path frame; with it the write goes ahead and the report names the view that differed. The replay of both
//! scenarios in every delivery mode is `driver.rs` and `core.rs`.

use std::fs;

use rigpack_io::report::{error_json, report_json};
use rigpack_io::{Driver, DriverOptions, FakeOpener, Report, SystemClock, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::GatePath;
use serde_json::{json, Value};

use super::driver::pack_scenarios;
use super::root;

fn scenario(name: &str) -> (Value, Vec<Transcript>, Vec<u8>) {
    let files = pack_scenarios("toyclone").remove(name).unwrap();
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    let transcripts = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    (files[0].1.clone(), transcripts, image)
}

fn temp(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("rigpack-secret-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// A live write of the scenario: the result, the frames sent on the write path, the lines opened and the files saved.
fn run(
    name: &str,
    allow_secret_change: bool,
) -> (Result<Report, rigpack_io::DriverError>, usize, usize, usize) {
    let (_, transcripts, image) = scenario(name);
    let dir = temp(&format!("{name}-{allow_secret_change}"));
    let mut opener = FakeOpener::new(transcripts);
    let result = Driver::<TcGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        allow_secret_change,
        ..DriverOptions::default()
    })
    .write(image, &mut opener, &mut SystemClock);
    let write_frames = opener
        .links()
        .iter()
        .map(|l| {
            l.borrow()
                .sent()
                .iter()
                .filter(|f| f.path == GatePath::Write)
                .count()
        })
        .sum();
    let saved = fs::read_dir(&dir).unwrap().count();
    fs::remove_dir_all(&dir).unwrap();
    (result, write_frames, opener.attempts(), saved)
}

#[test]
fn the_scenarios_record_the_flag_and_the_view_that_differs() {
    let (r, _, _) = scenario("secret_refused");
    let (a, _, _) = scenario("secret_allowed");
    assert_eq!(r["driver"]["expect"], "secret-differs");
    assert_eq!(a["driver"]["expect"], "ok");
    assert_eq!(r["driver"]["allow_secret_change"], false);
    assert_eq!(a["driver"]["allow_secret_change"], true);
    assert_eq!(r["driver"]["secret"], a["driver"]["secret"]);
}

#[test]
fn without_the_flag_the_run_ends_after_the_privileged_backup_read_and_saves_nothing() {
    for name in ["secret_refused", "secret_allowed"] {
        let (result, write_frames, opened, saved) = run(name, false);
        let e = result.unwrap_err();
        assert_eq!(e.code(), "secret-differs", "{name}");
        // only the backup session opened: no write-path frame, no backup file and no sidecar
        assert_eq!((write_frames, opened, saved), (0, 1, 0), "{name}");
        let (doc, _, _) = scenario(name);
        let want = &doc["driver"]["secret"];
        let j = error_json(&e);
        assert_eq!(
            (&j["view"], &j["offset"], &j["size"], &j["region"]),
            (
                &want["view"],
                &want["offset"],
                &want["size"],
                &want["region"]
            ),
            "{name}"
        );
        // never a byte value of either side
        let text = format!("{e} {e:?} {j}");
        assert!(!text.contains("5ac33ca5") && !text.to_lowercase().contains("0x5a"));
    }
}

#[test]
fn with_the_flag_the_write_goes_ahead_and_the_report_names_the_view_that_differed() {
    let (result, write_frames, opened, saved) = run("secret_allowed", true);
    let report = result.unwrap();
    assert!(matches!(report, Report::Written(_)), "{report:?}");
    assert!(write_frames > 0);
    // the backup and its sidecar, the payload and the plan (P49)
    assert_eq!((opened, saved), (3, 4));
    let (doc, _, _) = scenario("secret_allowed");
    let s = &doc["driver"]["secret"];
    let j = report_json(&report, &[]);
    assert_eq!(
        j["secret_guard"],
        json!({"checked": true, "allow_secret_change": true, "differing": [
            {"key": s["view"], "offset": s["offset"], "size": s["size"], "region": s["region"]}
        ]})
    );
}

#[test]
fn a_dry_run_lists_the_declared_secret_views_and_the_flag_and_opens_nothing() {
    let (_, _, image) = scenario("secret_refused");
    for flag in [false, true] {
        let mut opener = FakeOpener::new(Vec::new());
        let report = Driver::<TcGate>::new(DriverOptions {
            allow_secret_change: flag,
            ..DriverOptions::default()
        })
        .write(image.clone(), &mut opener, &mut SystemClock)
        .unwrap();
        assert_eq!(opener.attempts(), 0);
        let j = report_json(&report, &[]);
        assert_eq!(
            j["secret_views"],
            json!([{"key": "tc_secret_keys", "ranges": [{"offset": 300, "size": 4}]}])
        );
        assert_eq!(j["allow_secret_change"], flag);
    }
    // a model without a secret view lists none
    let (_, _, plain) = scenario("success");
    let mut opener = FakeOpener::new(Vec::new());
    let report = Driver::<TcGate>::new(DriverOptions::default())
        .write(plain, &mut opener, &mut SystemClock)
        .unwrap();
    assert_eq!(report_json(&report, &[])["secret_views"], json!([]));
}
