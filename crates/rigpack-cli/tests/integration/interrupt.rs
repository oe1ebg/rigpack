//! The interrupt handle of the shell's run I/O on the recorded leave scenarios of `conformance/toypacket/leave/` (ADR 0033
//! WP14; SPEC R13, R14). Without a handle (the CLI binary and the MCP server) a read and a write are never interrupted;
//! with one raised at the scenario's ask they end with `interrupted`, exit code 1, the leave frame once, and a write runs
//! no read-back. The frames are exactly those of the transcripts.

use super::common::{leave_scenario, root, Dir, Rig};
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
