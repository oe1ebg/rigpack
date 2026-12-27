//! The leave after a failure (SPEC G3, R10; ADR 0033 WP14, capability rows P39 and P5), against the recorded scenarios
//! of `conformance/toypacket/leave/`. Once a session has entered the radio's mode, the driver sends the declared leave
//! frame once after an error, an interrupt or a disconnect, through the gate of the session's own path; the outcome is
//! recorded (`DriverError::leave`) and never changes the code.
//!
//! A scenario names its run (`read`: the plain read entry; `write`: the write entry), the failure, the expected code and
//! the expected leave record. An interrupt is raised when the pump asks for the `interrupt_ask`-th time. The scenarios
//! run through the interruptible entries (`Driver::read_packets_interruptible`, `Driver::write_packets_interruptible`),
//! which also run without an interrupt raised; the entries of the other replays never interrupt.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::{
    Clock, Driver, DriverError, DriverOptions, FakeOpener, FakePacketOpener, Interrupt,
    LeaveOutcome, Transcript,
};
use rigpack_pack_toypacket::driver::identity;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{GatePath, Millis};

use super::root;

struct Quiet;

impl Clock for Quiet {
    fn sleep(&mut self, _ms: Millis) {}
}

/// An interrupt that is raised from the `at`-th ask on (`None`: never).
struct Raise {
    asks: usize,
    at: Option<usize>,
}

impl Interrupt for Raise {
    fn interrupted(&mut self) -> bool {
        self.asks += 1;
        self.at.is_some_and(|at| self.asks >= at)
    }
}

/// The scenarios of the leave directory: name -> its transcripts in file order.
fn scenarios() -> BTreeMap<String, Vec<(String, Value)>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix("toypacket/leave/") else {
            continue;
        };
        let (scenario, file) = rest.split_once('/').unwrap();
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

fn leave_frame() -> Vec<u8> {
    rigpack_pack_toypacket::proto::message(
        rigpack_pack_toypacket::proto::cmd::LEAVE,
        rigpack_pack_toypacket::proto::mode::NORMAL,
        0,
        0,
        &[],
    )
}

fn outcome_of(name: &str) -> Option<LeaveOutcome> {
    match name {
        "answered" => Some(LeaveOutcome::Answered),
        "unanswered" => Some(LeaveOutcome::Unanswered),
        "unsent" => Some(LeaveOutcome::Unsent),
        "refused" => Some(LeaveOutcome::Refused),
        other => panic!("{other}"),
    }
}

/// Replay one scenario: the error of the run and the opener, for the scenario's own checks.
fn replay(name: &str) -> (DriverError, FakePacketOpener, Value, Raise) {
    let all = scenarios();
    let files = &all[name];
    let first = files[0].1["driver"].clone();
    let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "rigpack-leave-it-{}-{n}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakePacketOpener::new(transcripts);
    let driver = Driver::<TpGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        ..DriverOptions::default()
    });
    let mut raise = Raise {
        asks: 0,
        at: first["interrupt_ask"].as_u64().map(|n| n as usize),
    };
    let result = match first["run"].as_str().unwrap() {
        "read" => driver
            .read_packets_interruptible(
                &identity(&image).unwrap(),
                &mut opener,
                &mut Quiet,
                &mut raise,
            )
            .map(|_| ()),
        _ => driver
            .write_packets_interruptible(image, &mut opener, &mut Quiet, &mut raise)
            .map(|_| ()),
    };
    fs::remove_dir_all(&dir).unwrap();
    let error = result.expect_err(name);
    (error, opener, first, raise)
}

#[test]
fn every_leave_scenario_names_its_run_failure_code_and_leave_record() {
    let all = scenarios();
    let names: Vec<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "enter_refused",
            "leave_unanswered",
            "password_request",
            "read_disconnect",
            "read_error",
            "read_interrupt",
            "verify_disconnect",
            "verify_error",
            "verify_interrupt",
            "write_disconnect",
            "write_error",
            "write_interrupt"
        ]
    );
    for (name, files) in &all {
        for (i, (file, doc)) in files.iter().enumerate() {
            assert!(file.starts_with(&format!("{:02}-", i + 1)), "{name}/{file}");
            Transcript::from_json(doc).unwrap_or_else(|e| panic!("{name}/{file}: {e}"));
            assert_eq!(doc["driver"]["scenario"], name.as_str());
            assert_eq!(doc["driver"]["expect"], files[0].1["driver"]["expect"]);
            assert_eq!(doc["driver"]["leave"], files[0].1["driver"]["leave"]);
        }
    }
}

#[test]
fn every_scenario_ends_with_its_code_and_its_leave_record_and_sends_the_leave_frame_once() {
    let leave = leave_frame();
    for name in scenarios().keys() {
        let (error, opener, first, _) = replay(name);
        assert_eq!(error.code(), first["expect"].as_str().unwrap(), "{name}");
        let want = first["leave"].as_str().and_then(outcome_of);
        assert_eq!(error.leave(), want, "{name}: {error}");
        if let Some(w) = want {
            assert!(error.to_string().contains(w.name()), "{name}: {error}");
        }
        if name == "verify_interrupt" {
            // the read-back of the sent write ran in full: its own normal end sent the leave frame once, and the
            // raised handle ended the run afterwards
            let link = opener.links().last().unwrap().borrow();
            let sent = link.sent();
            assert_eq!(
                sent.iter().filter(|f| f.bytes == leave).count(),
                1,
                "{name}"
            );
            assert_eq!(sent.last().unwrap().bytes, leave, "{name}");
            assert!(sent.iter().all(|f| f.path == GatePath::Read), "{name}");
            assert_eq!(link.unconsumed_sends(), 0, "{name}");
            continue;
        }
        // the failing session is the last link: its path is its own, and a leave frame is its last frame
        let link = opener.links().last().unwrap().borrow();
        let path = match scenarios()[name].last().unwrap().1["driver"]["path"].as_str() {
            Some("write") => GatePath::Write,
            _ => GatePath::Read,
        };
        let sent = link.sent();
        let leaves = sent.iter().filter(|f| f.bytes == leave).count();
        match want {
            Some(LeaveOutcome::Answered | LeaveOutcome::Unanswered) => {
                assert_eq!(leaves, 1, "{name}");
                assert_eq!(sent.last().unwrap().bytes, leave, "{name}");
                assert!(sent.iter().all(|f| f.path == path), "{name}");
            }
            Some(LeaveOutcome::Unsent) => {
                // exactly one frame was handed to the disconnected link, and it was refused
                assert_eq!(leaves, 0, "{name}");
                assert_eq!(link.refused_sends(), 1, "{name}");
                assert!(link.is_disconnected(), "{name}");
            }
            Some(LeaveOutcome::Refused) => unreachable!("no scenario has a gate that refuses"),
            None => {
                assert_eq!(leaves, 0, "{name}");
                assert_eq!(sent.len(), 1, "{name}: only the enter frame");
            }
        }
        assert_eq!(link.unconsumed_sends(), 0, "{name}");
    }
}

#[test]
fn an_interrupt_ends_the_run_without_a_read_back_and_a_write_installs_nothing() {
    // a write that was sent is never left without its read-back: the read-back session runs in full, then the run ends
    let (error, opener, first, raise) = replay("verify_interrupt");
    assert_eq!(error.code(), "interrupted");
    assert!(raise.asks >= first["interrupt_ask"].as_u64().unwrap() as usize);
    assert_eq!(opener.attempts(), scenarios()["verify_interrupt"].len());
    for name in ["read_interrupt", "write_interrupt"] {
        let (error, opener, first, raise) = replay(name);
        assert!(matches!(
            error,
            DriverError::Left { ref error, .. } if matches!(**error, DriverError::Interrupted)
        ));
        assert_eq!(error.code(), "interrupted", "{name}");
        // the pump asked the handle up to the ask that raised it, and no later session ran
        assert_eq!(
            raise.asks,
            first["interrupt_ask"].as_u64().unwrap() as usize
        );
        let transcripts = scenarios()[name].len();
        assert_eq!(opener.attempts(), transcripts, "{name}");
    }
    // the interrupted write sent one stream block of the announced stream: the radio holds the stream cut short
    let (_, opener, _, _) = replay("write_interrupt");
    let sent: Vec<_> = opener.links().last().unwrap().borrow().sent().to_vec();
    let stream_blocks = sent
        .iter()
        .filter(|f| f.bytes.get(3..5) == Some(&0x5202u16.to_be_bytes()[..]))
        .count();
    assert_eq!(stream_blocks, 1);
}

#[test]
fn an_unanswered_leave_keeps_the_code_of_the_error() {
    let (error, _, _, _) = replay("leave_unanswered");
    assert_eq!(error.code(), "machine-failed");
    assert_eq!(error.leave(), Some(LeaveOutcome::Unanswered));
}

#[test]
fn the_password_request_sends_the_enter_frame_then_the_leave_and_nothing_else() {
    let (error, opener, _, _) = replay("password_request");
    let link = opener.links()[0].borrow();
    assert_eq!(link.sent().len(), 2);
    assert_eq!(link.sent()[1].bytes, leave_frame());
    assert_eq!(error.code(), "machine-failed");
    let text = error.to_string();
    assert!(
        text.contains("enter") && text.contains("password-requested"),
        "{text}"
    );
    assert_eq!(error.leave(), Some(LeaveOutcome::Answered));
}

#[test]
fn a_refused_enter_sends_no_leave_and_carries_no_leave_record() {
    let (error, opener, _, _) = replay("enter_refused");
    assert_eq!(opener.links()[0].borrow().sent().len(), 1);
    assert_eq!(error.leave(), None);
    assert_eq!(rigpack_io::report::error_json(&error).get("leave"), None);
}

#[test]
fn the_json_of_a_leave_error_validates_and_names_the_outcome() {
    for name in scenarios().keys() {
        let (error, _, first, _) = replay(name);
        let json = rigpack_io::report::error_json(&error);
        rigpack_spec::schema::validate_def(
            "machine_results.schema.json",
            "driver_error",
            &json,
            name,
        )
        .unwrap();
        assert_eq!(json["code"], first["expect"], "{name}");
        match first["leave"].as_str() {
            Some(l) => assert_eq!(json["leave"], l, "{name}"),
            None => assert!(json.get("leave").is_none(), "{name}"),
        }
    }
}

/// The read scenario through the mode-taking interruptible entry; `at` is the ask from which on the handle is raised.
fn read_with_mode(
    name: &str,
    at: Option<usize>,
) -> (Result<(), DriverError>, FakePacketOpener, Vec<Vec<u8>>) {
    let all = scenarios();
    let files = &all[name];
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    static MODE_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = MODE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "rigpack-leave-mode-{}-{n}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakePacketOpener::new(transcripts);
    let driver = Driver::<TpGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    });
    let mut raise = Raise { asks: 0, at };
    let result = driver
        .read_packets_with_interruptible(
            &identity(&image).unwrap(),
            rigpack_proto::ReadMode::Plan,
            &mut opener,
            &mut Quiet,
            &mut raise,
        )
        .map(|_| ());
    fs::remove_dir_all(&dir).unwrap();
    let sent = opener
        .links()
        .iter()
        .flat_map(|l| {
            l.borrow()
                .sent()
                .iter()
                .map(|f| f.bytes.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    (result, opener, sent)
}

#[test]
fn the_mode_taking_interruptible_read_ends_like_the_plain_mode_interruptible_read() {
    let (plain, plain_opener, _, _) = replay("read_interrupt");
    let first = &scenarios()["read_interrupt"][0].1["driver"];
    let at = first["interrupt_ask"].as_u64().map(|n| n as usize);
    let (result, opener, sent) = read_with_mode("read_interrupt", at);
    let error = result.expect_err("interrupted");
    assert_eq!(error.code(), "interrupted");
    assert_eq!(error.code(), plain.code());
    assert_eq!(error.leave(), plain.leave());
    assert_eq!(error.leave(), Some(LeaveOutcome::Answered));
    assert_eq!(opener.attempts(), plain_opener.attempts());
    let leave = leave_frame();
    assert_eq!(sent.iter().filter(|f| **f == leave).count(), 1);
    assert_eq!(sent.last().unwrap(), &leave);
    assert_eq!(
        opener.links().last().unwrap().borrow().unconsumed_sends(),
        0
    );
}

#[test]
fn the_mode_taking_interruptible_read_never_raised_runs_like_the_plain_read_entry() {
    // the handle never raised: the run goes on past the interrupt point of the scenario, so its transcript is too
    // short and the run ends with the transcript's own failure, the same one the plain-mode entry ends with
    let (a, _, sent_a) = read_with_mode("read_interrupt", None);
    let all = scenarios();
    let files = &all["read_interrupt"];
    let image = fs::read(root().join(files[0].1["driver"]["image"].as_str().unwrap())).unwrap();
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    let mut opener = FakePacketOpener::new(transcripts);
    let dir = std::env::temp_dir().join(format!("rigpack-leave-plain-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let b = Driver::<TpGate>::new(DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .read_packets_with(
        &identity(&image).unwrap(),
        rigpack_proto::ReadMode::Plan,
        &mut opener,
        &mut Quiet,
    )
    .map(|_| ());
    fs::remove_dir_all(&dir).unwrap();
    let sent_b: Vec<Vec<u8>> = opener
        .links()
        .iter()
        .flat_map(|l| {
            l.borrow()
                .sent()
                .iter()
                .map(|f| f.bytes.clone())
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(a.map_err(|e| e.code()), b.map_err(|e| e.code()));
    assert_eq!(sent_a, sent_b);
}

#[test]
fn the_mode_taking_interruptible_read_over_a_stream_runs_and_a_raised_handle_ends_it() {
    let doc: Value = serde_json::from_slice(
        &fs::read(root().join("toyclone/driver/success/01-backup.json")).unwrap(),
    )
    .unwrap();
    let identity = rigpack_pack_toyclone::driver::expected_identity("TC1A").unwrap();
    for at in [None, Some(1)] {
        let dir = std::env::temp_dir().join(format!(
            "rigpack-leave-stream-{}-{}",
            std::process::id(),
            at.unwrap_or(0)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut opener = FakeOpener::new(vec![Transcript::from_json(&doc).unwrap()]);
        let driver = Driver::<rigpack_pack_toyclone::gate::TcGate>::new(DriverOptions {
            backup_dir: Some(dir.clone()),
            ..DriverOptions::default()
        });
        let result = driver.read_with_interruptible(
            &identity,
            rigpack_proto::ReadMode::Plan,
            &mut opener,
            &mut Quiet,
            &mut Raise { asks: 0, at },
        );
        fs::remove_dir_all(&dir).unwrap();
        match at {
            None => assert!(result.is_ok(), "{:?}", result.err()),
            Some(_) => assert_eq!(result.unwrap_err().code(), "interrupted"),
        }
    }
}

/// The backup read of the success scenario cut after `blocks` of its three blocks, followed by its leave step: the
/// radio's side of a session that the caller interrupts at the progress of that block (R10.19).
fn cut_backup(blocks: usize) -> Transcript {
    let mut doc: Value = serde_json::from_slice(
        &fs::read(root().join("toypacket/driver/success/01-backup.json")).unwrap(),
    )
    .unwrap();
    let events = doc["events"].as_array().unwrap().clone();
    let keep = 4 + 2 * blocks;
    let mut cut: Vec<Value> = events[..keep].to_vec();
    cut.extend_from_slice(&events[events.len() - 2..]);
    doc["events"] = Value::Array(cut);
    Transcript::from_json(&doc).unwrap()
}

fn sent_frames(opener: &FakePacketOpener) -> Vec<Vec<u8>> {
    opener
        .links()
        .iter()
        .flat_map(|l| {
            l.borrow()
                .sent()
                .iter()
                .map(|f| f.bytes.clone())
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn an_interrupt_at_every_progress_of_a_read_sends_exactly_one_leave_frame() {
    let image = fs::read(root().join("toypacket/proto/radio_edit.tpimg")).unwrap();
    let leave = leave_frame();
    for blocks in 1..=3usize {
        let mut opener = FakePacketOpener::new(vec![cut_backup(blocks)]);
        let dir = std::env::temp_dir().join(format!(
            "rigpack-leave-progress-{}-{blocks}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let driver = Driver::<TpGate>::new(DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            ..DriverOptions::default()
        });
        let result = driver.read_packets_interruptible(
            &identity(&image).unwrap(),
            &mut opener,
            &mut Quiet,
            &mut Raise {
                asks: 0,
                at: Some(blocks),
            },
        );
        fs::remove_dir_all(&dir).unwrap();
        let error = result.map(|_| ()).expect_err("interrupted");
        assert_eq!(error.code(), "interrupted", "blocks {blocks}");
        assert_eq!(
            error.leave(),
            Some(LeaveOutcome::Answered),
            "blocks {blocks}"
        );
        let sent = sent_frames(&opener);
        assert_eq!(sent.len(), 2 + blocks + 1, "blocks {blocks}");
        assert_eq!(sent.iter().filter(|f| **f == leave).count(), 1);
        assert_eq!(sent.last().unwrap(), &leave);
    }
}

#[test]
fn an_interrupt_at_every_progress_of_the_backup_read_of_a_live_write_sends_one_leave_frame_and_no_write(
) {
    let image = fs::read(root().join("toypacket/proto/radio_edit.tpimg")).unwrap();
    let leave = leave_frame();
    for blocks in 1..=3usize {
        let mut opener = FakePacketOpener::new(vec![cut_backup(blocks)]);
        let dir = std::env::temp_dir().join(format!(
            "rigpack-leave-backup-{}-{blocks}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let driver = Driver::<TpGate>::new(DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            ..DriverOptions::default()
        });
        let result = driver.write_packets_interruptible(
            image.clone(),
            &mut opener,
            &mut Quiet,
            &mut Raise {
                asks: 0,
                at: Some(blocks),
            },
        );
        fs::remove_dir_all(&dir).unwrap();
        let error = result.map(|_| ()).expect_err("interrupted");
        assert_eq!(error.code(), "interrupted", "blocks {blocks}");
        assert_eq!(
            error.leave(),
            Some(LeaveOutcome::Answered),
            "blocks {blocks}"
        );
        let sent = sent_frames(&opener);
        assert_eq!(sent.iter().filter(|f| **f == leave).count(), 1);
        assert_eq!(opener.links().len(), 1, "no write session is opened");
        assert_eq!(sent.len(), 2 + blocks + 1, "blocks {blocks}");
    }
}
