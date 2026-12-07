//! The `events` of identify, read and write over the fake GATT peer (ADR 0037): the made-up event transcripts of
//! `conformance/toypacket/ble/` through the CLI, and the same runs with the event frames taken out.

use std::cell::RefCell;
use std::rc::Rc;

use rigpack_conformance::assert_result;
use rigpack_io::{GattFakeOpener, Transcript};
use serde_json::Value;

use crate::common::{conformance, s, Dir, Out, Rig};

fn assert_machine(def: &str, value: &Value) {
    assert_result("machine_results.schema.json", Some(def), value, def);
}

/// A rig whose packet radio plays the GATT transcripts of `name`, and the events they hold; `quiet` takes the event
/// frames out.
pub(crate) fn ble_rig(name: &str, quiet: bool) -> (Rig, Vec<Value>) {
    let dir = conformance("toypacket/ble").join(name);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.to_string_lossy().ends_with("-gatt.json"))
        .collect();
    files.sort();
    let (mut scripts, mut events) = (Vec::new(), Vec::new());
    for file in files {
        let mut doc: Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
        let listed = doc["driver"]["events"].as_array().unwrap().clone();
        if quiet {
            doc["events"]
                .as_array_mut()
                .unwrap()
                .retain(|e| listed.iter().all(|l| e["recv"] != l["hex"]));
        } else {
            events.extend(listed);
        }
        scripts.push(Transcript::from_json(&doc).unwrap());
    }
    let ble = rigpack_pack_toypacket::proto::protocol().ble().unwrap();
    let mut rig = Rig::none();
    rig.gatt = Some(Rc::new(RefCell::new(GattFakeOpener::new(scripts, ble, 23))));
    (rig, events)
}

fn json(out: &Out) -> Value {
    out.json_lines().remove(0)
}

fn events_of(v: &Value) -> Vec<Value> {
    v["events"].as_array().unwrap().clone()
}

#[test]
fn identify_read_and_write_print_the_events_and_keep_their_exit_codes() {
    let image = s(&conformance("toypacket/proto/radio_edit.tpimg"));
    for quiet in [false, true] {
        let d = Dir::new(&format!("events-{quiet}"));

        let (rig, want) = ble_rig("identify_events", quiet);
        let out = rig.run(&["--json", "identify", "--radio", "toypacket"]);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_machine("identify", &json(&out));
        assert_eq!(events_of(&json(&out)), want);

        let (rig, want) = ble_rig("read_events", quiet);
        let (file, backups) = (d.path("read.img"), d.path("read-backups"));
        std::fs::create_dir(&backups).unwrap();
        let out = rig.run(&[
            "--json",
            "read",
            "--radio",
            "toypacket",
            "--model",
            "TP1A",
            "--out",
            &file,
            "--backup-dir",
            &backups,
        ]);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_machine("read", &json(&out));
        assert_eq!(events_of(&json(&out)), want);

        let (rig, want) = ble_rig("write_events", quiet);
        let backups = d.path("write-backups");
        std::fs::create_dir(&backups).unwrap();
        let out = rig.run(&[
            "--json",
            "write",
            "--radio",
            "toypacket",
            "--live",
            "--backup-dir",
            &backups,
            &image,
        ]);
        assert_eq!(out.code, 0, "{}", out.err);
        assert_eq!(json(&out)["kind"], "written");
        assert_machine("report", &json(&out));
        assert_eq!(events_of(&json(&out)), want);
        assert_eq!(want.is_empty(), quiet);
    }
}

#[test]
fn a_failed_read_prints_a_driver_error_with_the_events() {
    for quiet in [false, true] {
        let d = Dir::new(&format!("events-failed-{quiet}"));
        let (rig, want) = ble_rig("read_events_failed", quiet);
        let (file, backups) = (d.path("read.img"), d.path("backups"));
        std::fs::create_dir(&backups).unwrap();
        let out = rig.run(&[
            "--json",
            "read",
            "--radio",
            "toypacket",
            "--model",
            "TP1A",
            "--out",
            &file,
            "--backup-dir",
            &backups,
        ]);
        assert_eq!(out.code, 1, "{}", out.err);
        assert_eq!(json(&out)["code"], "machine-failed");
        assert_machine("driver_error", &json(&out));
        assert_eq!(events_of(&json(&out)), want);
    }
}

#[test]
fn the_text_output_has_one_line_per_event_and_none_without_events() {
    for quiet in [false, true] {
        let (rig, want) = ble_rig("identify_events", quiet);
        let out = rig.run(&["identify", "--radio", "toypacket"]);
        assert_eq!(out.code, 0, "{}", out.err);
        let lines = out.out.lines().filter(|l| l.starts_with("event: ")).count();
        assert_eq!(lines, want.len(), "{}", out.out);
    }
}
