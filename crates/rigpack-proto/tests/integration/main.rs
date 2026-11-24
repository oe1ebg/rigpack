//! Run with `cargo test -p rigpack-proto --features integration`.
//!
//! Integration tier of the toyclone protocol (SPEC R8, R11, R16): every recorded frame sequence in
//! `conformance/toyclone/proto/` (made by `tools/make_fixtures.py`, from its own facts) is replayed against the
//! pack's machines. A machine must send the recorded frames exactly (no extra, none missing, each only after the
//! recorded input before it) and reach the recorded outcome, whatever the chunking of the received bytes. The gate
//! corpus `conformance/toyclone/gate/corpus.json` is replayed against the toyclone gate by the pack's integration tier
//! (through the shared replay of `rigpack-conformance`).

#![cfg(feature = "integration")]

use std::fs;

use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{
    clone_read, clone_read_rate, clone_write, live_get, live_set, probe,
};
use rigpack_proto::{Action, ImagePolicy, Machine, Outcome};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

fn json_file(p: &Path) -> Value {
    serde_json::from_slice(&fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn file(rel: &str) -> Vec<u8> {
    fs::read(root().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

fn machine(seq: &Value) -> Box<dyn Machine> {
    let inputs = &seq["inputs"];
    match seq["machine"].as_str().unwrap() {
        "clone_read" => Box::new(clone_read().unwrap()),
        "clone_read_rate" => Box::new(clone_read_rate().unwrap()),
        "probe" => Box::new(probe().unwrap()),
        "clone_write" => {
            // the only way to a write machine: the pack's image policy approves the image against the backup
            let approved = ImagePolicy::<TcGate>::load()
                .unwrap()
                .approve(
                    &file(inputs["radio_holds"].as_str().unwrap()),
                    file(inputs["image"].as_str().unwrap()),
                )
                .unwrap();
            let approved = if inputs["all_blocks"] == true {
                approved.all_blocks()
            } else {
                approved
            };
            Box::new(clone_write(approved).unwrap())
        }
        "live_get" => {
            let keys: Vec<&str> = inputs["keys"]
                .as_array()
                .unwrap()
                .iter()
                .map(|k| k.as_str().unwrap())
                .collect();
            Box::new(live_get(&keys).unwrap())
        }
        "live_set" => {
            let pairs: Vec<(&str, Value)> = inputs["pairs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap(), p[1].clone()))
                .collect();
            Box::new(live_set(&pairs).unwrap())
        }
        other => panic!("unknown machine {other}"),
    }
}

fn sends(actions: &[Action]) -> Vec<Vec<u8>> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Send(f) => Some(f.clone()),
            _ => None,
        })
        .collect()
}

/// Replay the events; `by_byte` feeds every received chunk one byte at a time (at the chunk's time).
fn replay(name: &str, seq: &Value, by_byte: bool) -> Vec<Action> {
    let mut m = machine(seq);
    let mut actions = m.start(0);
    let mut recorded: Vec<Vec<u8>> = Vec::new();
    for ev in seq["events"].as_array().unwrap() {
        if let Some(s) = ev.get("send") {
            recorded.push(unhex(s.as_str().unwrap()));
            continue;
        }
        // the machine has sent exactly what was recorded before this input
        assert_eq!(sends(&actions), recorded, "{name}: sent frames before {ev}");
        if let Some(r) = ev.get("recv") {
            let at = ev["at"].as_u64().unwrap();
            let bytes = unhex(r.as_str().unwrap());
            if by_byte {
                for b in &bytes {
                    actions.extend(m.feed(std::slice::from_ref(b), at));
                }
            } else {
                actions.extend(m.feed(&bytes, at));
            }
        } else if let Some(t) = ev.get("tick") {
            actions.extend(m.tick(t.as_u64().unwrap()));
        } else if ev.get("disconnect").is_some() {
            actions.extend(m.disconnected());
        } else {
            panic!("{name}: unknown event {ev}");
        }
    }
    assert_eq!(sends(&actions), recorded, "{name}: sent frames at the end");
    actions
}

fn check_outcome(name: &str, seq: &Value, actions: &[Action]) {
    let out = &seq["outcome"];
    let terminal: Vec<&Action> = actions
        .iter()
        .filter(|a| matches!(a, Action::Done(_) | Action::Failed(_)))
        .collect();
    assert_eq!(terminal.len(), 1, "{name}: exactly one terminal action");
    assert!(
        matches!(actions.last(), Some(Action::Done(_) | Action::Failed(_))),
        "{name}: nothing after the terminal action"
    );
    if let Some(backup) = out.get("save_backup") {
        let want = file(backup.as_str().unwrap());
        let saved = actions
            .iter()
            .position(|a| *a == Action::SaveBackup(want.clone()));
        let first_write = actions
            .iter()
            .position(|a| matches!(a, Action::Send(f) if f[0] == 0x57));
        assert!(
            saved.is_some() && saved < first_write,
            "{name}: backup before the first write"
        );
    }
    match (terminal[0], out.get("done"), out.get("failed")) {
        (Action::Done(o), Some(d), None) => {
            if let Some(img) = d.get("image") {
                assert_eq!(*o, Outcome::Image(file(img.as_str().unwrap())), "{name}");
            } else if let Some(vals) = d.get("values") {
                let want: Vec<(String, Value)> = vals
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|p| (p[0].as_str().unwrap().to_string(), p[1].clone()))
                    .collect();
                assert_eq!(*o, Outcome::Values(want), "{name}");
            } else {
                assert_eq!(*o, Outcome::Completed, "{name}");
            }
        }
        (Action::Failed(f), None, Some(w)) => {
            assert_eq!(f.reason.code(), w["reason"].as_str().unwrap(), "{name}");
            assert_eq!(f.step, w["step"].as_str().unwrap(), "{name}");
            assert_eq!(f.address.map(u64::from), w["address"].as_u64(), "{name}");
            assert_eq!(f.key.as_deref(), w["key"].as_str(), "{name}");
        }
        (got, ..) => panic!("{name}: outcome {got:?} is not the recorded one {out}"),
    }
}

/// The sequence files named by `conformance/MANIFEST.json` (the manifest is the list, not the directory).
fn manifest_names() -> Vec<String> {
    let m = json_file(&root().join("../MANIFEST.json"));
    let files = m.get("files").unwrap_or(&m).as_object().unwrap();
    let mut names: Vec<String> = files
        .keys()
        .filter_map(|k| k.strip_prefix("toyclone/proto/"))
        .filter_map(|k| k.strip_suffix(".json"))
        .map(str::to_string)
        .collect();
    names.sort();
    names
}

fn sequences() -> Vec<(String, Value)> {
    manifest_names()
        .into_iter()
        .map(|n| {
            let seq = json_file(&root().join(format!("proto/{n}.json")));
            (n, seq)
        })
        .collect()
}

#[test]
fn every_recorded_sequence_is_reproduced_whatever_the_chunking() {
    let all = sequences();
    assert!(!all.is_empty(), "the manifest lists no sequences");
    let on_disk = fs::read_dir(root().join("proto")).unwrap().count();
    assert_eq!(all.len(), on_disk, "the manifest and the directory agree");
    for (name, seq) in &all {
        let recorded_chunks = replay(name, seq, false);
        check_outcome(name, seq, &recorded_chunks);
        let by_byte = replay(name, seq, true);
        assert_eq!(
            recorded_chunks, by_byte,
            "{name}: the chunking changes the actions"
        );
    }
}

#[test]
fn the_error_sequences_end_in_their_recorded_failure() {
    let all = sequences();
    let mut codes: Vec<String> = all
        .iter()
        .filter(|(n, _)| n.starts_with("error_"))
        .map(|(_, s)| {
            s["outcome"]["failed"]["reason"]
                .as_str()
                .unwrap()
                .to_string()
        })
        .collect();
    codes.sort();
    assert_eq!(
        codes,
        [
            "checksum",
            "disconnected",
            "nak",
            "short-answer",
            "timeout",
            "timeout"
        ]
    );
}

#[test]
fn the_clone_sequences_cover_the_whole_image() {
    let all = sequences();
    let read = &all.iter().find(|(n, _)| n == "clone_read").unwrap().1;
    // ident plus 7 blocks of 256 bytes (the last one 198)
    let n = read["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e.get("send").is_some())
        .count();
    assert_eq!(n, 1 + 7);
    assert_eq!(file("files/image_a_basic.tcimg").len(), 1734);
}

#[test]
fn a_changed_byte_in_an_expected_frame_fails_the_replay() {
    let all = sequences();
    let mut seq = all
        .iter()
        .find(|(n, _)| n == "clone_read")
        .unwrap()
        .1
        .clone();
    let ev = seq["events"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e.get("send").is_some())
        .unwrap();
    let mut hex = ev["send"].as_str().unwrap().to_string();
    let first = if hex.starts_with('0') { "1" } else { "0" };
    hex.replace_range(0..1, first);
    ev["send"] = Value::String(hex);
    let broken = std::panic::catch_unwind(|| replay("mutant", &seq, false));
    assert!(broken.is_err(), "a changed frame must fail the comparison");
}

#[test]
fn the_clone_sequences_carry_operator_hints() {
    let spec = json_file(&root().join("../../packs/toyclone/spec/protocol.json"));
    for key in [
        "clone_read",
        "clone_write",
        "probe",
        "clone_read_rate",
        "clone_write_rate",
    ] {
        let seq = spec["sequences"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == key)
            .unwrap();
        let hints = seq["hints"].as_array().unwrap();
        assert!(!hints.is_empty(), "{key}: operator hints");
        assert!(hints
            .iter()
            .all(|h| h.as_str().is_some_and(|t| !t.is_empty())));
    }
}
