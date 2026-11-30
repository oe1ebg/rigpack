//! The live-set options (SPEC G3, R10, R16; schema 0.3.16, capability P30) against the generated scenarios of
//! `conformance/toyclone/live_set/`: every live session of every scenario replays through the session core
//! (`run_session`) with the made-up model `TC1C`'s tolerant machines, behind the toyclone gate of the session's path.
//! The recorded frames are the only frames the machines send (the fake leaves none unconsumed), the restore frames
//! are the gated set frames of the declared items with their old values, and the link item is the last frame of its
//! scenario. The driver's own rule order for the scenarios is the unit tier's (`src/driver/live_set_tests.rs`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use rigpack_io::{
    run_session, save_backup, Clock, SessionPath, StreamFake, StreamLink, Transcript,
};
use rigpack_pack_toyclone::driver::identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath, Identity, ItemResult, Machine, Outcome};

use super::root;

/// A clock that sleeps never.
struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: rigpack_proto::Millis) {}
}

const SCENARIOS: [&str; 9] = [
    "refused",
    "stray_answer",
    "unchanged",
    "unanswered_in_backup",
    "link_last",
    "restore_after_error",
    "interrupt",
    "interrupt_before_set",
    "unverified_refused",
];

fn dir_of(scenario: &str) -> PathBuf {
    root().join("toyclone/live_set").join(scenario)
}

/// The sessions of a scenario in order: the file name, the document and its transcript.
fn sessions(scenario: &str) -> Vec<(String, Value, Transcript)> {
    let mut names: Vec<String> = fs::read_dir(dir_of(scenario))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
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

fn radio_identity() -> Identity {
    let mut image = fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap();
    image[4..8].copy_from_slice(b"TC1C");
    identity(&image).unwrap()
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
        "VOL" => "volume",
        "SQL" => "squelch",
        "BL" => "backlight",
        other => panic!("no item {other}"),
    }
}

/// The keys of a recorded get session.
fn keys(frames: &[String]) -> Vec<&'static str> {
    frames
        .iter()
        .map(|f| key_of(f.strip_suffix("?\r").unwrap()))
        .collect()
}

/// The pairs of a recorded set session.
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
        "rigpack-live-set-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let saved = (path == GatePath::Write).then(|| {
        let mut image = fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap();
        image[4..8].copy_from_slice(b"TC1C");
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

fn items_of(ran: &Ran) -> Vec<(String, ItemResult)> {
    match ran.result.as_ref().unwrap().outcome.clone() {
        Ok(Outcome::Items(items)) => items,
        other => panic!("not done with items: {other:?}"),
    }
}

#[test]
fn the_scenarios_are_listed_in_the_manifest_and_follow_the_transcript_schema() {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    for scenario in SCENARIOS {
        let all = sessions(scenario);
        // the unverified model is refused after its backup read: one session
        let least = if scenario == "unverified_refused" {
            1
        } else {
            2
        };
        assert!(all.len() >= least, "{scenario}");
        for (name, doc, _) in &all {
            let file = format!("toyclone/live_set/{scenario}/{name}");
            assert!(manifest["files"].get(&file).is_some(), "{file}");
            assert_eq!(doc["live_set"]["scenario"], scenario);
        }
    }
}

#[test]
fn every_live_session_replays_with_the_recorded_frames_and_the_gate_of_its_path() {
    let id = radio_identity();
    let mut write_frames = 0;
    for scenario in SCENARIOS {
        for (name, doc, t) in sessions(scenario) {
            let frames = sends(&t);
            let session = doc["live_set"]["session"].as_str().unwrap();
            let (mut machine, path) = match session {
                "live-get" | "live-read-back" => (
                    TcGate::live_get_machine(&id, &keys(&frames)).unwrap(),
                    GatePath::Read,
                ),
                "live-set" | "live-restore" | "live-link" => (
                    TcGate::live_set_machine(&id, &pairs(&frames)).unwrap(),
                    GatePath::Write,
                ),
                "backup" => continue,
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
            if path == GatePath::Write {
                write_frames += sent.len();
            }
        }
    }
    assert!(write_frames > 0);
}

#[test]
fn a_refused_item_and_a_set_item_are_each_reported_in_their_place() {
    let all = sessions("refused");
    let (_, _, t) = &all[2];
    let frames = sends(t);
    let mut m = TcGate::live_set_machine(&radio_identity(), &pairs(&frames)).unwrap();
    // the recorded set session is the refused volume and the squelch
    let ran = replay(&mut *m, t, GatePath::Write);
    assert_eq!(
        items_of(&ran),
        vec![
            ("volume".to_string(), ItemResult::Refused),
            ("squelch".to_string(), ItemResult::Set),
        ]
    );
}

#[test]
fn a_late_answer_and_an_unanswered_item_never_shift_a_value() {
    let id = radio_identity();
    let all = sessions("stray_answer");
    let (_, _, t) = &all[1];
    let mut m = TcGate::live_get_machine(&id, &keys(&sends(t))).unwrap();
    let ran = replay(&mut *m, t, GatePath::Read);
    assert_eq!(
        items_of(&ran),
        vec![
            ("volume".to_string(), ItemResult::Value(json!(5))),
            ("squelch".to_string(), ItemResult::Value(json!(2))),
        ]
    );
    let all = sessions("unanswered_in_backup");
    let (_, _, t) = &all[1];
    let mut m = TcGate::live_get_machine(&id, &keys(&sends(t))).unwrap();
    let ran = replay(&mut *m, t, GatePath::Read);
    assert_eq!(
        items_of(&ran),
        vec![
            ("volume".to_string(), ItemResult::Unanswered),
            ("squelch".to_string(), ItemResult::Value(json!(2))),
        ]
    );
}

#[test]
fn the_restore_frames_are_the_set_frames_of_the_declared_items_with_their_old_values() {
    for scenario in ["refused", "interrupt", "restore_after_error"] {
        let all = sessions(scenario);
        let restore = all
            .iter()
            .find(|(_, d, _)| d["live_set"]["session"] == "live-restore")
            .unwrap();
        assert_eq!(sends(&restore.2), vec!["SQL 2\r".to_string()], "{scenario}");
        // the old value is the one the get session read before the set
        let get = all
            .iter()
            .find(|(_, d, _)| d["live_set"]["session"] == "live-get")
            .unwrap();
        assert!(sends(&get.2).contains(&"SQL?\r".to_string()));
    }
}

#[test]
fn the_link_item_is_the_last_frame_of_its_scenario_and_is_never_read_back() {
    for scenario in ["refused", "link_last"] {
        let all = sessions(scenario);
        let (_, last_doc, last) = all.last().unwrap();
        assert_eq!(last_doc["live_set"]["session"], "live-link", "{scenario}");
        assert_eq!(sends(last), vec!["BL 2\r".to_string()]);
        for (_, doc, t) in &all {
            if doc["live_set"]["session"] == "live-read-back" {
                assert!(!sends(t).iter().any(|f| f.starts_with("BL")));
            }
        }
    }
    // an interrupt or an error before the link session: the link item is never sent
    for scenario in ["interrupt", "interrupt_before_set", "restore_after_error"] {
        for (_, _, t) in sessions(scenario) {
            assert!(
                !sends(&t).iter().any(|f| f.starts_with("BL ")),
                "{scenario}"
            );
        }
    }
}

#[test]
fn an_interrupt_restores_only_the_changed_temporary_item_and_sends_no_later_set_frame() {
    let all = sessions("interrupt");
    let set_frames: Vec<String> = all
        .iter()
        .filter(|(_, d, _)| d["live_set"]["session"] == "live-set")
        .flat_map(|(_, _, t)| sends(t))
        .collect();
    assert_eq!(set_frames, vec!["SQL 4\r".to_string()]);
    assert_eq!(all[0].1["live_set"]["expect"], "live-interrupted");
    assert_eq!(all[0].1["live_set"]["interrupt"]["after_set_frames"], 1);
    // an interrupt before any set frame: no write-path session at all
    let early = sessions("interrupt_before_set");
    assert!(early
        .iter()
        .all(|(_, d, _)| d["live_set"]["path"] == "read"));
}
