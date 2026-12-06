//! The radio-owned parts of the driver (SPEC G3, R10, R16; capability P44, ADR 0033 approval (d)): the toyclone
//! scenarios `preserve_merge`, `preserve_clone` and `preserve_readback_mismatch` of `conformance/toyclone/driver/`,
//! replayed through the public driver entry and checked in detail, and the refusal of the clone option for a pack
//! that declares no clone parts.
//!
//! The write session sends the merged bytes: the user's image with the chosen set's parts (and, for a clone, the
//! write kind's parts) taken from the radio's backup. The read-back compares against the merged image, so a radio that
//! still holds the unmerged user image fails it with `readback-mismatch`. The merge changes no byte outside the
//! declared parts.

use std::fs;

use rigpack_io::report::{error_json, report_json};
use rigpack_io::{Driver, DriverError, DriverOptions, FakeOpener, Report, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::GatePath;
use serde_json::{json, Value};

use super::driver::{all_scenarios, Counted};
use super::root;
use rigpack_spec::schema::validate_def;

/// The write-path blocks that the fake received, as (address, data), in order.
fn written_image(opener: &FakeOpener, backup: &[u8]) -> Vec<u8> {
    let mut out = backup.to_vec();
    for link in opener.links() {
        for f in link.borrow().sent() {
            if f.path == GatePath::Write && f.bytes.first() == Some(&0x57) {
                let addr = usize::from(f.bytes[1]) << 8 | usize::from(f.bytes[2]);
                let n = usize::from(f.bytes[3]) << 8 | usize::from(f.bytes[4]);
                out[addr..addr + n].copy_from_slice(&f.bytes[5..5 + n]);
            }
        }
    }
    out
}

struct Run {
    result: Result<Report, DriverError>,
    sent: Vec<u8>,
    user: Vec<u8>,
    scenario: Value,
}

fn run(name: &str) -> Run {
    let files = all_scenarios().remove(name).unwrap();
    let first = files[0].1["driver"].clone();
    let user = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    // the radio's backup is what the first transcript's reads answer: replay the recorded session to get it
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakeOpener::new(transcripts);
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "rigpack-preserve-it-{}-{seq}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let driver = Driver::<TcGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        clone: first["clone"] == true,
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    });
    let mut clock = Counted(0);
    let result = driver.write(user.clone(), &mut opener, &mut clock);
    // the backup file the driver saved holds the radio's bytes
    let backup = fs::read_dir(&dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "img"))
        .filter_map(|p| fs::read(p).ok())
        .find(|b| b.len() == user.len())
        .unwrap_or_else(|| user.clone());
    let sent = written_image(&opener, &backup);
    fs::remove_dir_all(&dir).unwrap();
    Run {
        result,
        sent,
        user,
        scenario: first,
    }
}

fn differing(a: &[u8], b: &[u8]) -> Vec<usize> {
    (0..a.len()).filter(|i| a[*i] != b[*i]).collect()
}

fn in_parts(i: usize, parts: &Value) -> bool {
    parts.as_array().unwrap().iter().any(|p| {
        let s = p["start"].as_u64().unwrap() as usize;
        let n = p["length"].as_u64().unwrap() as usize;
        (s..s + n).contains(&i)
    })
}

#[test]
fn a_marker_chosen_set_is_laid_in_and_the_read_back_equals_the_merged_image() {
    let r = run("preserve_merge");
    let report = r.result.as_ref().unwrap();
    let json = report_json(report, &[]);
    validate_def(
        "machine_results.schema.json",
        "report",
        &json,
        "preserve_merge",
    )
    .unwrap();
    assert_eq!(json["kind"], "written");
    assert_eq!(json["preserve"], r.scenario["preserve"]);
    assert_eq!(json["preserve"]["set"], "marked");
    assert!(json["preserve"]["kind"].is_null());
    // the bytes sent differ from the user's image only inside the declared parts, and they differ there
    let changed = differing(&r.user, &r.sent);
    assert!(!changed.is_empty());
    assert!(changed
        .iter()
        .all(|i| in_parts(*i, &json["preserve"]["parts"])));
}

#[test]
fn the_clone_option_adds_the_clone_parts_and_the_report_names_the_kind() {
    let plain = run("preserve_merge");
    let clone = run("preserve_clone");
    let json = report_json(clone.result.as_ref().unwrap(), &[]);
    validate_def(
        "machine_results.schema.json",
        "report",
        &json,
        "preserve_clone",
    )
    .unwrap();
    assert_eq!(json["preserve"]["kind"], "clone");
    assert_eq!(json["preserve"], clone.scenario["preserve"]);
    let ids: Vec<&str> = json["preserve"]["parts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["id"].as_str().unwrap())
        .collect();
    assert_eq!(
        ids,
        [
            "marked_reserved",
            "marked_first_channel",
            "clone_spare",
            "clone_second_channel"
        ]
    );
    assert_ne!(plain.sent, clone.sent);
    assert!(differing(&clone.user, &clone.sent)
        .iter()
        .all(|i| in_parts(*i, &json["preserve"]["parts"])));
}

#[test]
fn a_radio_that_holds_the_unmerged_image_fails_the_read_back() {
    let r = run("preserve_readback_mismatch");
    let e = r.result.unwrap_err();
    assert_eq!(e.code(), "readback-mismatch");
    let at = r.scenario["corrupt_at"].as_u64().unwrap();
    assert!(e.to_string().contains(&format!("{at:#06x}")), "{e}");
    validate_def(
        "machine_results.schema.json",
        "driver_error",
        &error_json(&e),
        "preserve_readback_mismatch",
    )
    .unwrap();
}

#[test]
fn the_error_json_of_the_preserve_refusals_follows_the_schema() {
    for e in [
        DriverError::PreserveRefused {
            item: "range r".into(),
            message: "it leaves the image".into(),
        },
        DriverError::CloneNotDeclared { kind: "clone" },
    ] {
        let j = error_json(&e);
        validate_def("machine_results.schema.json", "driver_error", &j, e.code()).unwrap();
        assert_eq!(j["code"], e.code());
    }
    let _ = json!(null);
}
