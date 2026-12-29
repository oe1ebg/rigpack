//! The interrupt handle of the shell's run I/O on the recorded leave scenarios of `conformance/toypacket/leave/` (ADR 0033
//! WP14; SPEC R13, R14). Without a handle (the CLI binary and the MCP server) a read and a write are never interrupted;
//! with one raised at the scenario's ask they end with `interrupted`, exit code 1, the leave frame once, and a write runs
//! no read-back. The frames are exactly those of the transcripts.

use super::common::{leave_scenario, root, scenario, transcripts, Dir, Rig};
use rigpack_io::Transcript;

fn rig_of(name: &str) -> (Rig, serde_json::Value) {
    let docs = leave_scenario("toypacket", name);
    let first = docs[0].0["driver"].clone();
    let transcripts: Vec<Transcript> = docs.into_iter().map(|(_, t)| t).collect();
    (Rig::new(vec![], transcripts), first)
}

/// Every frame the transcripts have the host send, in order.
fn recorded(name: &str) -> Vec<Vec<u8>> {
    leave_scenario("toypacket", name)
        .iter()
        .flat_map(|(doc, _)| {
            doc["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|e| e["send"].as_str())
                .map(|h| {
                    (0..h.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
                        .collect::<Vec<u8>>()
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn image_path(first: &serde_json::Value) -> String {
    root("toypacket")
        .join("..")
        .join(first["image"].as_str().unwrap())
        .to_str()
        .unwrap()
        .to_owned()
}

#[test]
fn a_read_with_a_raised_handle_ends_with_interrupted_and_sends_the_leave_frame_once() {
    let (rig, first) = rig_of("read_interrupt");
    let d = Dir::new("interrupt-read");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let ask = first["interrupt_ask"].as_u64().unwrap() as usize;
    let o = rig.run_interrupted(
        &[
            "read",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            first["identity"]["model"].as_str().unwrap(),
            "-o",
            &d.path("img"),
            "--backup-dir",
            &d.path("bk"),
        ],
        Some(ask),
    );
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
    assert_eq!(j["code"], "interrupted");
    assert_eq!(j["leave"], "answered");
    assert!(!d.has("img"), "nothing is written for an interrupted read");
    let sent: Vec<Vec<u8>> = rig.sent().into_iter().map(|(_, b)| b).collect();
    let want = recorded("read_interrupt");
    assert_eq!(sent, want);
    let leave = want.last().unwrap();
    assert_eq!(sent.iter().filter(|f| *f == leave).count(), 1);
}

#[test]
fn a_write_with_a_raised_handle_ends_with_interrupted_and_runs_no_read_back() {
    let (rig, first) = rig_of("write_interrupt");
    let d = Dir::new("interrupt-write");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let ask = first["interrupt_ask"].as_u64().unwrap() as usize;
    let o = rig.run_interrupted(
        &[
            "write",
            "--json",
            "--live",
            "--radio",
            "toypacket",
            "--backup-dir",
            &d.path("bk"),
            &image_path(&first),
        ],
        Some(ask),
    );
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
    assert_eq!(j["code"], "interrupted");
    let sent: Vec<Vec<u8>> = rig.sent().into_iter().map(|(_, b)| b).collect();
    let want = recorded("write_interrupt");
    assert_eq!(sent, want);
    // the failing session is the last link: the leave frame is its last frame, sent once (the backup session of the
    // run ended with the same frame, normally)
    let leave = want.last().unwrap();
    let link = rig.packet.borrow().links().last().unwrap().clone();
    let frames: Vec<Vec<u8>> = link
        .borrow()
        .sent()
        .iter()
        .map(|f| f.bytes.clone())
        .collect();
    assert_eq!(frames.last().unwrap(), leave);
    assert_eq!(frames.iter().filter(|f| *f == leave).count(), 1);
    // the backup session and the write session ran, and no read-back session
    assert_eq!(rig.opens(), 2);
}

#[test]
fn without_a_handle_a_run_is_never_interrupted() {
    // the same read, no handle: it does not end with `interrupted` (the transcript stops where the interrupt was)
    let (rig, first) = rig_of("read_interrupt");
    let d = Dir::new("interrupt-none");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let o = rig.run_interrupted(
        &[
            "read",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            first["identity"]["model"].as_str().unwrap(),
            "-o",
            &d.path("img"),
            "--backup-dir",
            &d.path("bk"),
        ],
        None,
    );
    assert_ne!(o.code, 0);
    assert!(!o.out.contains("\"interrupted\""), "{}", o.out);
}

/// SPEC R13.14: an extension that opens a radio gets the handle in `run_radio` and ends with `interrupted`, with
/// exactly the recorded frames and one leave frame; without a handle it is not interrupted.
#[test]
fn an_extension_that_opens_a_radio_is_interrupted_through_its_handle_and_leaves_once() {
    let (rig, first) = rig_of("read_interrupt");
    let d = Dir::new("interrupt-ext");
    std::fs::create_dir(d.0.join("bk")).unwrap();
    let ask = first["interrupt_ask"].as_u64().unwrap() as usize;
    let model = first["identity"]["model"].as_str().unwrap();
    let o = rig.run_interrupted(
        &["hello-read", model, &d.path("img"), &d.path("bk")],
        Some(ask),
    );
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
    assert_eq!(j["code"], "interrupted");
    let sent: Vec<Vec<u8>> = rig.sent().into_iter().map(|(_, b)| b).collect();
    let want = recorded("read_interrupt");
    assert_eq!(sent, want);
    let leave = want.last().unwrap();
    assert_eq!(sent.iter().filter(|f| *f == leave).count(), 1);

    let (rig, _) = rig_of("read_interrupt");
    let o = rig.run_interrupted(&["hello-read", model, &d.path("img2"), &d.path("bk")], None);
    assert!(!o.out.contains("\"interrupted\""), "{}", o.out);
}

/// Every frame the host sends in the transcripts of a driver scenario.
fn scenario_frames(pack: &str, name: &str) -> Vec<Vec<u8>> {
    scenario(pack, name)
        .iter()
        .flat_map(|(doc, _)| {
            doc["events"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|e| e["send"].as_str())
                .map(|h| {
                    (0..h.len())
                        .step_by(2)
                        .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
                        .collect::<Vec<u8>>()
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn an_identify_with_a_raised_handle_ends_with_interrupted_and_sends_only_transcript_frames() {
    let rig = Rig::new(vec![], transcripts("toypacket", "identify"));
    let o = rig.run_interrupted(&["identify", "--json", "--radio", "toypacket"], Some(1));
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
    assert_eq!(j["code"], "interrupted");
    assert!(!o.out.contains("\"identity\""), "no identity is returned");
    let want = scenario_frames("toypacket", "identify");
    for (_, frame) in rig.sent() {
        assert!(want.contains(&frame));
    }
    // without a handle the same transcripts give the identity
    let rig = Rig::new(vec![], transcripts("toypacket", "identify"));
    let o = rig.run_interrupted(&["identify", "--json", "--radio", "toypacket"], None);
    assert_eq!(o.code, 0, "{} {}", o.out, o.err);
}

#[test]
fn a_live_restore_with_a_raised_handle_ends_with_interrupted_and_no_live_set_frame() {
    let dir = root("toyclone").join("restore").join("full");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().as_encoded_bytes()[0].is_ascii_digit())
        .collect();
    files.sort();
    let sessions: Vec<Transcript> = files
        .iter()
        .map(|p| {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            Transcript::from_json(&v).unwrap()
        })
        .collect();
    let file = root("toyclone")
        .join("restore")
        .join("inputs")
        .join("container_radio_read.tcx");
    let file = file.to_str().unwrap().to_owned();
    let rig = Rig::new(sessions, vec![]);
    let o = rig.run_interrupted(
        &[
            "restore",
            "--json",
            "--live",
            "--allow-unverified",
            "--port",
            "p",
            "--set",
            "squelch=4",
            &file,
        ],
        Some(1),
    );
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
    assert_eq!(j["code"], "interrupted");
    assert_eq!(j["step"], "write");
    for (_, frame) in rig.sent() {
        assert!(
            !frame.starts_with(b"SQL ") && !frame.starts_with(b"BL "),
            "no live-set frame"
        );
    }
}

/// The sessions of a toyclone restore scenario in file order, with their documents.
fn restore_sessions(scenario: &str) -> Vec<(serde_json::Value, Transcript)> {
    let dir = root("toyclone").join("restore").join(scenario);
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().as_encoded_bytes()[0].is_ascii_digit())
        .collect();
    files.sort();
    files
        .iter()
        .map(|p| {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            let t = Transcript::from_json(&v).unwrap();
            (v, t)
        })
        .collect()
}

/// The recorded interrupted restore scenarios: a handle raised at the scenario's ask ends the run with the recorded
/// code and step, sends exactly the frames of the transcripts and opens no line beyond them.
#[test]
fn the_interrupted_restore_scenarios_end_with_their_code_step_and_exactly_the_recorded_frames() {
    let file = root("toyclone")
        .join("restore")
        .join("inputs")
        .join("container_radio_read.tcx");
    let file = file.to_str().unwrap().to_owned();
    for scenario in [
        "write_interrupted",
        "readback_interrupted",
        "probe_interrupted",
    ] {
        let docs = restore_sessions(scenario);
        let info = docs[0].0["restore"].clone();
        let want: Vec<Vec<u8>> = docs
            .iter()
            .flat_map(|(d, _)| {
                d["events"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter_map(|e| e["send"].as_str())
                    .map(|h| {
                        (0..h.len())
                            .step_by(2)
                            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
                            .collect::<Vec<u8>>()
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        let lines = docs.len();
        let rig = Rig::new(docs.into_iter().map(|(_, t)| t).collect(), vec![]);
        let d = Dir::new(&format!("interrupt-{scenario}"));
        let o = rig.run_interrupted(
            &[
                "restore",
                "--json",
                "--live",
                "--allow-unverified",
                "--port",
                "p",
                "--backup-dir",
                d.0.to_str().unwrap(),
                "--set",
                "squelch=4",
                "--set",
                "backlight=high",
                &file,
            ],
            Some(info["interrupt_ask"].as_u64().unwrap() as usize),
        );
        assert_eq!(o.code, 1, "{scenario}: {} {}", o.out, o.err);
        let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
        assert_eq!(j["code"], info["expect"], "{scenario}");
        assert_eq!(j["step"], info["failed_step"], "{scenario}");
        let sent: Vec<Vec<u8>> = rig.sent().into_iter().map(|(_, b)| b).collect();
        assert_eq!(sent, want, "{scenario}");
        assert!(rig.opens() <= lines, "{scenario}");
    }
}

/// The recorded interrupted identify: the leave frame once after the enter, and no ident frame.
#[test]
fn the_interrupted_identify_scenario_sends_only_the_recorded_frames_and_returns_no_identity() {
    let dir = root("toypacket").join("identify").join("interrupted");
    let v: serde_json::Value =
        serde_json::from_slice(&std::fs::read(dir.join("01-identify.json")).unwrap()).unwrap();
    let ask = v["driver"]["interrupt_ask"].as_u64().unwrap() as usize;
    let rig = Rig::new(vec![], vec![Transcript::from_json(&v).unwrap()]);
    let o = rig.run_interrupted(&["identify", "--json", "--radio", "toypacket"], Some(ask));
    assert_eq!(o.code, 1, "{} {}", o.out, o.err);
    let j: serde_json::Value = serde_json::from_str(o.out.lines().next().unwrap()).unwrap();
    assert_eq!(j["code"], v["driver"]["expect"], "{j}");
    assert!(j.get("leave").is_none());
    assert!(!o.out.contains("\"identity\""), "no identity is returned");
    let want = recorded_of(&v);
    let sent: Vec<Vec<u8>> = rig.sent().into_iter().map(|(_, b)| b).collect();
    assert_eq!(sent, want);
}

/// Every frame the host sends in one transcript document.
fn recorded_of(doc: &serde_json::Value) -> Vec<Vec<u8>> {
    doc["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["send"].as_str())
        .map(|h| {
            (0..h.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
                .collect::<Vec<u8>>()
        })
        .collect()
}
