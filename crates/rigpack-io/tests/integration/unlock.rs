//! The unlock and the re-lock (SPEC G3, R10; ADR 0040 WP-A2, capability row P58) against the recorded scenarios of
//! `conformance/toypacket/unlock/`: the made-up locked toy radio (firmware LK-1.0) takes one unlock frame before the
//! first frame of a session and one re-lock frame before the leave. The scenarios are plain read runs with the made-up
//! secret supplied to the driver; the folder is outside the driver folders that the shells replay. The unlock frame is
//! built by the pack without the secret and filled by the kit; the recorded bytes hold the filled frame, so a replay that
//! ends as recorded proves the filled frame and its checksum.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::{Clock, Driver, DriverError, DriverOptions, FakePacketOpener, Transcript};
use rigpack_pack_toypacket::driver::identity;
use rigpack_pack_toypacket::proto::{relock_request, UNLOCK_SYNC};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{GatePath, Millis, SecretValue};

use super::root;

struct Quiet;

impl Clock for Quiet {
    fn sleep(&mut self, _ms: Millis) {}
}

/// The scenarios of the unlock directory: name -> its transcripts in file order.
fn scenarios() -> BTreeMap<String, Vec<Value>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix("toypacket/unlock/") else {
            continue;
        };
        let Some((scenario, file)) = rest.split_once('/') else {
            continue;
        };
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    out.into_iter()
        .map(|(k, mut v)| {
            v.sort_by(|a, b| a.0.cmp(&b.0));
            (k, v.into_iter().map(|(_, d)| d).collect())
        })
        .collect()
}

/// Replay one scenario: the result, the opener and the scenario's `driver` record.
fn replay(name: &str) -> (Result<(), DriverError>, FakePacketOpener, Value) {
    let files = &scenarios()[name];
    let first = files[0]["driver"].clone();
    let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    let mut opener = FakePacketOpener::new(
        files
            .iter()
            .map(|d| Transcript::from_json(d).unwrap())
            .collect(),
    );
    let dir = std::env::temp_dir().join(format!("rigpack-unlock-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let driver = Driver::<TpGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .with_secret(SecretValue::new(first["secret"].as_str().unwrap()));
    let result = driver
        .read_packets(&identity(&image).unwrap(), &mut opener, &mut Quiet)
        .map(|_| ());
    fs::remove_dir_all(&dir).unwrap();
    (result, opener, first)
}

#[test]
fn the_unlock_scenarios_are_the_four_recorded_ones_and_each_names_its_run_and_expected_code() {
    let all = scenarios();
    let names: Vec<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "relock_refused",
            "unlock_accepted",
            "unlock_refused",
            "unlock_silent"
        ]
    );
    for (name, files) in &all {
        assert_eq!(files.len(), 1, "{name}");
        Transcript::from_json(&files[0]).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(files[0]["driver"]["scenario"], name.as_str());
        assert_eq!(files[0]["driver"]["path"], "read");
    }
}

#[test]
fn an_accepted_unlock_reads_the_image_and_relocks_once_before_the_leave() {
    let (result, opener, _) = replay("unlock_accepted");
    result.unwrap();
    let link = opener.links()[0].borrow();
    let sent = link.sent();
    assert_eq!(sent[0].bytes[0], UNLOCK_SYNC);
    assert_eq!(sent[0].path, GatePath::Read);
    assert_eq!(sent[0].entry, "cr_unlock");
    let n = sent.len();
    assert_eq!(sent[n - 2].bytes, relock_request());
    assert_eq!(sent[n - 2].entry, "cr_relock");
    assert_eq!(sent[n - 1].entry, "rd_leave");
    assert_eq!(
        sent.iter().filter(|f| f.entry.starts_with("cr_")).count(),
        2
    );
    assert_eq!(link.unconsumed_sends(), 0);
}

#[test]
fn a_refused_or_silent_unlock_ends_the_run_after_exactly_one_unlock_frame() {
    for name in ["unlock_refused", "unlock_silent"] {
        let (result, opener, first) = replay(name);
        let e = result.unwrap_err();
        assert_eq!(e.code(), first["expect"].as_str().unwrap(), "{name}");
        assert!(
            matches!(&e, DriverError::UnlockRefused { session, step } if session == "read" && step == "tp_unlock_step"),
            "{name}: {e:?}"
        );
        // one session was opened and nothing but the unlock frame reached the radio, with no retry and no reopen
        assert_eq!(opener.links().len(), 1, "{name}");
        let link = opener.links()[0].borrow();
        let entries: Vec<&str> = link.sent().iter().map(|f| f.entry.as_str()).collect();
        assert_eq!(entries, ["cr_unlock"], "{name}");
        assert_eq!(link.unconsumed_sends(), 0, "{name}");
        // never the secret
        let text = format!("{e} {e:?}");
        assert!(
            !text.contains("ok  ") && !text.contains("6f6b"),
            "{name}: {text}"
        );
    }
}

#[test]
fn a_refused_relock_ends_the_run_with_relock_failed_after_one_relock_and_the_leave() {
    let (result, opener, first) = replay("relock_refused");
    let e = result.unwrap_err();
    assert_eq!(e.code(), first["expect"].as_str().unwrap());
    assert!(
        matches!(&e, DriverError::RelockFailed { session, step, sessions, written: false } if session == "read" && step == "tp_relock_step" && sessions == &["read"]),
        "{e:?}"
    );
    let link = opener.links()[0].borrow();
    let entries: Vec<&str> = link.sent().iter().map(|f| f.entry.as_str()).collect();
    assert_eq!(entries.iter().filter(|e| **e == "cr_relock").count(), 1);
    assert_eq!(entries.iter().filter(|e| **e == "cr_unlock").count(), 1);
    assert_eq!(&entries[entries.len() - 2..], ["cr_relock", "rd_leave"]);
    assert_eq!(link.unconsumed_sends(), 0);
}
