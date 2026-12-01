//! The restore run (SPEC G3, R10, R16, F25; schema 0.3.17, capability P31) against the generated scenarios of
//! `conformance/toyclone/restore/`: every line of every scenario replays through the session core (`run_session`) with
//! the machine of its session, behind the toyclone gate of its path. The recorded frames are the only frames the
//! machines send. The restart probes are the pack's identify machine on the read path, silent until the answering one.
//! The driver's own order and step rules for the scenarios are the unit tier's (`src/driver/restore_tests.rs`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use rigpack_io::{
    run_session, save_backup, Clock, SessionPath, StreamFake, StreamLink, Transcript,
};
use rigpack_pack_toyclone::driver::identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath, Identity, Machine, Outcome};

use super::root;

/// A clock that sleeps never.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: rigpack_proto::Millis) {}
}

const SCENARIOS: [&str; 6] = [
    "full",
    "restart_timeout",
    "write_failed",
    "live_set_failed",
    "new_file_refused",
    "unverified_refused",
];

fn dir_of(scenario: &str) -> PathBuf {
    root().join("toyclone/restore").join(scenario)
}

/// The sessions of a scenario in order: the file name, the document and its transcript. A scenario without a
/// transcript line has none.
fn sessions(scenario: &str) -> Vec<(String, Value, Transcript)> {
    let mut names: Vec<String> = fs::read_dir(dir_of(scenario))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .filter(|n| n.as_bytes()[0].is_ascii_digit())
        .collect();
    names.sort();
    names
        .into_iter()
        .map(|name| {
            let text = fs::read_to_string(dir_of(scenario).join(&name)).unwrap();
            let doc: Value = serde_json::from_str(&text).unwrap();
            rigpack_spec::schema::validate("transcript.schema.json", &doc, &name).unwrap();
            let t = Transcript::from_json(&doc).unwrap();
            (name, doc, t)
        })
        .collect()
}

fn image_of(file: &str) -> Vec<u8> {
    let bytes = fs::read(root().join("toyclone/restore/inputs").join(file)).unwrap();
    TcGate::backup_state(&bytes).unwrap().0
}

fn radio_identity() -> Identity {
    identity(&image_of("container_radio_read.tcx")).unwrap()
}

fn sends(t: &Transcript) -> Vec<String> {
    t.events
        .iter()
        .filter_map(|e| match e {
            rigpack_io::Event::Send(b) => Some(String::from_utf8_lossy(b).into_owned()),
            _ => None,
        })
        .collect()
}

fn key_of(prefix: &str) -> &'static str {
    match prefix {
        "SQL" => "squelch",
        "BL" => "backlight",
        other => panic!("no item {other}"),
    }
}

fn keys(frames: &[String]) -> Vec<&'static str> {
    frames
        .iter()
        .map(|f| key_of(f.strip_suffix("?\r").unwrap()))
        .collect()
}

fn pairs(frames: &[String]) -> Vec<(&'static str, Value)> {
    frames
        .iter()
        .map(|f| {
            let (head, value) = f.trim_end().split_once(' ').unwrap();
            let key = key_of(head);
            let value = if key == "backlight" {
                json!("high")
            } else {
                json!(value.parse::<u64>().unwrap())
            };
            (key, value)
        })
        .collect()
}

struct Ran {
    result: Result<rigpack_io::SessionEnd, rigpack_io::DriverError>,
    fake: StreamFake,
}

fn replay(machine: &mut dyn Machine, t: &Transcript, path: GatePath) -> Ran {
    let id = radio_identity();
    let mut fake = t.stream_fake();
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "rigpack-restore-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let saved = (path == GatePath::Write).then(|| {
        let image = image_of("container_radio_read.tcx");
        save_backup::<TcGate>(&dir, &id, &image).unwrap()
    });
    let session_path = saved.as_ref().map_or(SessionPath::Read, SessionPath::Write);
    let result = run_session::<TcGate>(
        "replay",
        session_path,
        &id,
        machine,
        &mut StreamLink::new(&mut fake),
        &mut NoClock,
    );
    fs::remove_dir_all(&dir).unwrap();
    Ran { result, fake }
}

#[test]
fn the_scenarios_are_listed_in_the_manifest_and_follow_the_transcript_schema() {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    for scenario in SCENARIOS {
        let all = sessions(scenario);
        assert_eq!(all.is_empty(), scenario == "new_file_refused", "{scenario}");
        for (name, doc, _) in &all {
            let file = format!("toyclone/restore/{scenario}/{name}");
            assert!(manifest["files"].get(&file).is_some(), "{file}");
            assert_eq!(doc["restore"]["scenario"], scenario);
        }
    }
}

#[test]
fn every_restart_probe_and_live_session_replays_with_the_recorded_frames_and_the_gate_of_its_path()
{
    let id = radio_identity();
    let (mut probes, mut answered) = (0, 0);
    for scenario in SCENARIOS {
        for (name, doc, t) in sessions(scenario) {
            let frames = sends(&t);
            let session = doc["restore"]["session"].as_str().unwrap();
            let (mut machine, path) = match session {
                "restart-probe" => (TcGate::identify_machine().unwrap(), GatePath::Read),
                "live-get" | "live-read-back" => (
                    TcGate::live_get_machine(&id, &keys(&frames)).unwrap(),
                    GatePath::Read,
                ),
                "live-set" | "live-restore" | "live-link" => (
                    TcGate::live_set_machine(&id, &pairs(&frames)).unwrap(),
                    GatePath::Write,
                ),
                // the write step's own sessions and the backup reads are the plain driver's
                "backup" | "write" | "read-back" | "live-backup" => continue,
                other => panic!("{scenario}/{name}: unknown session {other}"),
            };
            let ran = replay(&mut *machine, &t, path);
            let sent: Vec<String> = ran
                .fake
                .sent()
                .iter()
                .map(|f| String::from_utf8(f.bytes.clone()).unwrap())
                .collect();
            assert_eq!(sent, frames, "{scenario}/{name}");
            assert!(ran.fake.sent().iter().all(|f| f.path == path));
            assert_eq!(ran.fake.unconsumed_sends(), 0, "{scenario}/{name}");
            if session == "restart-probe" {
                probes += 1;
                if let Ok(Ok(Outcome::Identity(i))) = ran.result.as_ref().map(|e| e.outcome.clone())
                {
                    assert_eq!(i.model, "TC1F", "{scenario}/{name}");
                    answered += 1;
                }
            }
        }
    }
    // full: 2 silent + 1 answered; timeout: 4 silent; live_set_failed: 1 answered
    assert_eq!((probes, answered), (8, 2));
}

#[test]
fn the_items_go_out_in_the_declared_order_whatever_the_request_order() {
    let all = sessions("full");
    assert_eq!(all[0].1["restore"]["items"][0][0], "backlight");
    let order: Vec<String> = all
        .iter()
        .filter(|(_, d, _)| {
            matches!(
                d["restore"]["session"].as_str(),
                Some("live-set" | "live-link")
            )
        })
        .flat_map(|(_, _, t)| sends(t))
        .collect();
    assert_eq!(order, ["SQL 4\r", "BL 2\r"]);
    let last = &all.last().unwrap().1;
    assert_eq!(last["restore"]["session"], "live-link");
}

#[test]
fn a_failed_step_has_no_later_line() {
    for (scenario, last, none_of) in [
        ("write_failed", "read-back", "restart-probe"),
        ("restart_timeout", "restart-probe", "live-backup"),
        ("live_set_failed", "live-backup", "live-get"),
        ("unverified_refused", "backup", "write"),
    ] {
        let all = sessions(scenario);
        let names: Vec<&str> = all
            .iter()
            .map(|(_, d, _)| d["restore"]["session"].as_str().unwrap())
            .collect();
        assert_eq!(*names.last().unwrap(), last, "{scenario}");
        assert!(!names.contains(&none_of), "{scenario}");
        assert!(all
            .iter()
            .all(|(_, d, _)| d["restore"]["failed_step"].is_string()));
    }
}

#[test]
fn the_containers_tell_their_state_and_the_new_file_one_is_refused_before_any_line() {
    let read = fs::read(root().join("toyclone/restore/inputs/container_radio_read.tcx")).unwrap();
    let new = fs::read(root().join("toyclone/restore/inputs/container_new_file.tcx")).unwrap();
    let (image, radio_read) = TcGate::backup_state(&read).unwrap();
    assert!(radio_read);
    assert_eq!(image, image_of("container_new_file.tcx"));
    assert!(!TcGate::backup_state(&new).unwrap().1);
    let doc = &fs::read_to_string(dir_of("new_file_refused").join("scenario.json")).unwrap();
    let doc: Value = serde_json::from_str(doc).unwrap();
    assert_eq!(doc["restore"]["expect"], "backup-not-radio-read");
    assert!(sessions("new_file_refused").is_empty());
}
