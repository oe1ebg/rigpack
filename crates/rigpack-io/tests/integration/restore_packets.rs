//! The restore run over packet transports (SPEC G3, R10, R16) against every generated scenario of
//! `conformance/toypacket/restore/`: a scenario's transcripts, in order, are the devices a fake packet opener hands
//! out (one that starts with a disconnect is a device open that fails), and `Driver::restore_packets` ends with the
//! scenario's expected result, code and failed step. Every sent frame is admitted by the gate of its session's path.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::driver::LiveReport;
use rigpack_io::{
    Clock, Driver, DriverOptions, FakePacketOpener, Report, RestoreReport, Transcript,
};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, Gate, GatePath, Millis, Session};

use super::root;

/// Every scenario folder with its expected code and failed step.
const EXPECTED: [(&str, &str, Option<&str>); 7] = [
    ("full", "ok", None),
    ("live_set_failed", "machine-failed", Some("live-set")),
    ("other_model", "model-mismatch", Some("restart")),
    (
        "restart_timeout",
        "restore-restart-timeout",
        Some("restart"),
    ),
    ("stamped", "ok", None),
    ("undeclared_model", "restore-not-declared", None),
    ("write_failed", "readback-mismatch", Some("write")),
];

/// A clock that sleeps never.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: Millis) {}
}

/// The transcripts of a scenario folder in file order.
fn scenario(name: &str) -> Vec<(String, Value)> {
    let mut files: Vec<(String, Value)> = fs::read_dir(root().join("toypacket/restore").join(name))
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            let doc = serde_json::from_slice(&fs::read(e.path()).unwrap()).unwrap();
            (e.file_name().into_string().unwrap(), doc)
        })
        .collect();
    files.sort_by(|a, b| a.0.cmp(&b.0));
    files
}

/// The transcripts the opener hands out: none for a scenario that opens no device.
fn transcripts(files: &[(String, Value)]) -> Vec<Transcript> {
    files
        .iter()
        .filter(|(name, _)| name != "scenario.json")
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect()
}

fn gone(doc: &Value) -> bool {
    doc["events"][0].get("disconnect").is_some()
}

#[test]
fn the_scenario_folders_and_the_expected_results_match_one_for_one() {
    let mut folders: Vec<String> = fs::read_dir(root().join("toypacket/restore"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n != "inputs")
        .collect();
    folders.sort();
    let expected: Vec<&str> = EXPECTED.iter().map(|(name, ..)| *name).collect();
    assert_eq!(folders, expected);
    for (name, expect, step) in EXPECTED {
        for (file, doc) in scenario(name) {
            let what = format!("{name}/{file}");
            assert_eq!(doc["driver"]["scenario"], name, "{what}");
            assert_eq!(doc["driver"]["expect"], expect, "{what}");
            assert_eq!(doc["driver"]["failed_step"].as_str(), step, "{what}");
            if file != "scenario.json" {
                rigpack_spec::schema::validate("transcript.schema.json", &doc, &what).unwrap();
            }
        }
    }
}

#[test]
fn every_restore_scenario_replays_through_the_packet_entry_to_its_expected_end() {
    for (name, expect, step) in EXPECTED {
        let files = scenario(name);
        let info = files[0].1["driver"].clone();
        let image = fs::read(root().join(info["input"].as_str().unwrap())).unwrap();
        let items: Vec<(&str, Value)> = info["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| (p[0].as_str().unwrap(), p[1].clone()))
            .collect();
        let operator_values: BTreeMap<String, String> = info["operator_values"]
            .as_object()
            .map(|m| {
                m.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                    .collect()
            })
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "rigpack-restore-packets-it-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let driver = Driver::<TpGate>::new(DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            operator_values,
            ..DriverOptions::default()
        });
        let handed = transcripts(&files);
        let count = handed.len();
        let mut opener = FakePacketOpener::new(handed);
        let mut never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let result = driver.restore_packets(&image, &items, &mut opener, &mut NoClock, &mut never);
        fs::remove_dir_all(&dir).unwrap();

        assert_eq!(opener.attempts(), count, "{name}: {result:?}");
        match &result {
            Ok(RestoreReport::Done(done)) => {
                assert_eq!(expect, "ok", "{name}");
                assert!(matches!(done.write, Report::Written(_)), "{name}");
                let probes = files
                    .iter()
                    .filter(|(f, _)| f.ends_with("restart-probe.json"))
                    .count();
                assert_eq!(done.restart.probes as usize, probes, "{name}");
                match &done.live_set.report {
                    LiveReport::Set(set) => {
                        let want: Vec<(String, Value)> = items
                            .iter()
                            .rev()
                            .map(|(k, v)| (k.to_string(), v.clone()))
                            .collect();
                        assert_eq!(set.read_back, want, "{name}");
                    }
                    other => panic!("{name}: {other:?}"),
                }
            }
            Ok(other) => panic!("{name}: {other:?}"),
            Err(e) => {
                assert_eq!(e.code(), expect, "{name}: {e}");
                assert_eq!(e.step.map(|s| s.name()), step, "{name}: {e}");
            }
        }

        // the fakes handed out: every transcript but the failed opens, each used up and on its own path
        let used: Vec<&(String, Value)> = files
            .iter()
            .filter(|(f, d)| f != "scenario.json" && !gone(d))
            .collect();
        assert_eq!(opener.links().len(), used.len(), "{name}");
        let identity = TpGate::identity(&image).unwrap();
        for (link, (file, doc)) in opener.links().iter().zip(used) {
            let what = format!("{name}/{file}");
            let fake = link.borrow();
            assert_eq!(fake.unconsumed_sends(), 0, "{what}: a send is left");
            let path = match doc["driver"]["path"].as_str().unwrap() {
                "write" => GatePath::Write,
                _ => GatePath::Read,
            };
            // a restart probe runs behind the read-path gate of the empty session
            let session = match doc["driver"]["session"].as_str() {
                Some("restart-probe") => Session::default(),
                _ => TpGate::session(&identity),
            };
            let gate = Gate::<TpGate>::new(path, &session).unwrap();
            for frame in fake.sent() {
                assert_eq!(frame.path, path, "{what}");
                assert!(gate.check(&frame.bytes).is_ok(), "{what}");
            }
        }
    }
}
