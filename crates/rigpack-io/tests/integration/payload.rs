//! The stored payload and plan (SPEC R10, G3; ADR 0033 WP19, capability P49) against the scenarios `payload_stored`
//! and `payload_second` of `conformance/toyclone/driver/`: the exact payload that the write session sends and the plan
//! of the write are stored next to the backup before the first write-path frame, never overwritten, and a second
//! write into the same folder leaves the first write's files as they are. The replay of both scenarios in every
//! delivery mode is `driver.rs` and `core.rs`.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_io::report::{error_json, report_json};
use rigpack_io::{Driver, DriverError, DriverOptions, FakeOpener, Report, SystemClock, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::GatePath;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::driver::pack_scenarios;
use super::root;

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn scenario(name: &str) -> (Value, Vec<Transcript>, Vec<u8>) {
    let files = pack_scenarios("toyclone").remove(name).unwrap();
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    let transcripts = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    (files[0].1.clone(), transcripts, image)
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("rigpack-payload-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn names(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    v.sort();
    v
}

/// A live write of the scenario into `dir`: the result, the write-path frames sent and the sessions opened.
fn run(name: &str, dir: &Path, live: bool) -> (Result<Report, DriverError>, usize, usize) {
    let (_, transcripts, image) = scenario(name);
    let mut opener = FakeOpener::new(transcripts);
    let result = Driver::<TcGate>::new(DriverOptions {
        live,
        backup_dir: Some(dir.to_path_buf()),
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
    (result, write_frames, opener.attempts())
}

#[test]
fn the_scenarios_record_the_expected_payload_and_the_write_before() {
    let (a, _, edit) = scenario("payload_stored");
    let (b, _, basic) = scenario("payload_second");
    assert_eq!(a["driver"]["payload_sha256"], hex(&edit));
    assert_eq!(b["driver"]["payload_sha256"], hex(&basic));
    assert_ne!(a["driver"]["payload_sha256"], b["driver"]["payload_sha256"]);
    assert_eq!(b["driver"]["follows"], "payload_stored");
}

#[test]
fn the_stored_payload_equals_the_image_that_was_sent_and_the_plan_names_it() {
    let dir = temp("stored");
    let (result, write_frames, opened) = run("payload_stored", &dir, true);
    let report = result.unwrap();
    assert!(write_frames > 0 && opened == 3);
    let (doc, _, image) = scenario("payload_stored");
    let j = report_json(&report, &[]);
    assert_eq!(j["kind"], "written");
    let s = &j["stored_payload"];
    let payload = fs::read(s["payload"].as_str().unwrap()).unwrap();
    assert_eq!(payload, image);
    assert_eq!(s["sha256"], hex(&payload));
    assert_eq!(s["sha256"], doc["driver"]["payload_sha256"]);
    assert_eq!(s["size"], payload.len());
    let plan = fs::read(s["plan"].as_str().unwrap()).unwrap();
    assert_eq!(s["plan_sha256"], hex(&plan));
    let plan_doc: Value = serde_json::from_slice(&plan).unwrap();
    assert_eq!(plan_doc["payload"]["sha256"], s["sha256"]);
    assert_eq!(plan_doc["backup_sha256"], j["sha256"]);
    assert_eq!(
        plan_doc["blocks"].as_array().unwrap().len(),
        j["blocks_written"].as_u64().unwrap() as usize
    );
    // the backup and its sidecar, the payload and the plan, all in the one folder, none named like another
    assert_eq!(names(&dir).len(), 4);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn two_equal_runs_make_the_same_plan_and_the_same_file_names() {
    let (a, b) = (temp("equal-a"), temp("equal-b"));
    let ra = report_json(&run("payload_stored", &a, true).0.unwrap(), &[]);
    let rb = report_json(&run("payload_stored", &b, true).0.unwrap(), &[]);
    assert_eq!(
        ra["stored_payload"]["plan_sha256"],
        rb["stored_payload"]["plan_sha256"]
    );
    assert_eq!(names(&a), names(&b));
    fs::remove_dir_all(&a).unwrap();
    fs::remove_dir_all(&b).unwrap();
}

#[test]
fn a_second_write_into_the_same_folder_leaves_the_first_files_and_adds_its_own() {
    let dir = temp("second");
    let first = report_json(&run("payload_stored", &dir, true).0.unwrap(), &[]);
    let kept: Vec<(String, Vec<u8>)> = names(&dir)
        .into_iter()
        .map(|n| (n.clone(), fs::read(dir.join(n)).unwrap()))
        .collect();
    let second = report_json(&run("payload_second", &dir, true).0.unwrap(), &[]);
    for (n, bytes) in &kept {
        assert_eq!(&fs::read(dir.join(n)).unwrap(), bytes, "{n}");
    }
    let (a, b) = (&first["stored_payload"], &second["stored_payload"]);
    assert_ne!(a["sha256"], b["sha256"]);
    assert_ne!(a["payload"], b["payload"]);
    assert_ne!(a["plan"], b["plan"]);
    assert_eq!(names(&dir).len(), 2 * kept.len());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_planted_different_file_under_either_name_ends_the_run_before_the_write_session() {
    let probe = temp("plant-probe");
    let done = report_json(&run("payload_stored", &probe, true).0.unwrap(), &[]);
    for which in ["payload", "plan"] {
        let dir = temp(&format!("plant-{which}"));
        let name = Path::new(done["stored_payload"][which].as_str().unwrap())
            .file_name()
            .unwrap()
            .to_owned();
        let planted = dir.join(&name);
        fs::write(&planted, b"other content").unwrap();
        let (result, write_frames, opened) = run("payload_stored", &dir, true);
        let e = result.unwrap_err();
        assert_eq!(e.code(), "payload-exists-different", "{which}");
        assert!(
            e.to_string().contains(planted.to_str().unwrap()),
            "{which}: {e}"
        );
        assert_eq!(error_json(&e)["code"], "payload-exists-different");
        // only the backup session opened, no write-path frame went out and the planted file is as it was
        assert_eq!((write_frames, opened), (0, 1), "{which}");
        assert_eq!(fs::read(&planted).unwrap(), b"other content");
        fs::remove_dir_all(&dir).unwrap();
    }
    fs::remove_dir_all(&probe).unwrap();
}

#[test]
fn a_dry_run_stores_nothing() {
    let dir = temp("dry");
    let (_, _, image) = scenario("payload_stored");
    let mut opener = FakeOpener::new(Vec::new());
    let report = Driver::<TcGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .write(image, &mut opener, &mut SystemClock)
    .unwrap();
    assert!(matches!(report, Report::DryRun(_)));
    assert_eq!(opener.attempts(), 0);
    assert!(names(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}
