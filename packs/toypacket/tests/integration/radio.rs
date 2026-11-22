//! The radio side of toypacket in the integration tier (SPEC R16): the recorded sequences of
//! `conformance/toypacket/proto/` (made by `tools/make_fixtures.py` from its own facts) are replayed through the
//! machines. Every machine is behind the gate of its path, and every frame goes to rigpack-io's `PacketFake` as a
//! `GatedFrame`; the fake checks the frames against the recording. The gate corpus of
//! `conformance/toypacket/gate/` is replayed against the Rust gate.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_io::{Event, IoError, Kind, PacketFake, PacketTransport, Transcript};
use rigpack_pack_toypacket::driver::{approve, gate as session_gate, worst_case_stream};
use rigpack_pack_toypacket::proto::{
    announce_message, cmd, message, mode, read_entries, read_image, write_image, PASSWORD,
};
use rigpack_pack_toypacket::seal::compress;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, Gate, GatePath, GatedAction, Machine, Outcome, PolicyRefusal, ProtoError, Refusal,
    Session,
};

fn proto_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toypacket/proto")
}

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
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

fn sequences() -> Vec<(String, Value)> {
    let mut v: Vec<(String, Value)> = fs::read_dir(proto_dir())
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "json"))
        .map(|p| {
            (
                p.file_stem().unwrap().to_string_lossy().into_owned(),
                json_file(&p),
            )
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

fn image_at(rel: &str) -> Vec<u8> {
    fs::read(conformance().join("toypacket").join(rel)).unwrap()
}

fn transcript(seq: &Value) -> Transcript {
    let events = seq["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            if let Some(h) = e.get("send").and_then(Value::as_str) {
                Event::Send(unhex(h))
            } else if let Some(h) = e.get("recv").and_then(Value::as_str) {
                Event::Recv {
                    at: e["at"].as_u64().unwrap(),
                    bytes: unhex(h),
                }
            } else if let Some(t) = e.get("tick").and_then(Value::as_u64) {
                Event::Tick(t)
            } else {
                assert_eq!(e["disconnect"], true);
                Event::Disconnect
            }
        })
        .collect();
    Transcript::new(Kind::Packet, events)
}

/// The machine and its gate path of a recorded sequence.
fn build(seq: &Value) -> (Box<dyn Machine>, GatePath, Option<u64>) {
    let inputs = &seq["inputs"];
    match seq["machine"].as_str().unwrap() {
        "read_image" => (Box::new(read_image().unwrap()), GatePath::Read, None),
        "read_entries" => {
            let list: Vec<(u8, u16)> = inputs["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_u64().unwrap() as u8, p[1].as_u64().unwrap() as u16))
                .collect();
            (Box::new(read_entries(&list).unwrap()), GatePath::Read, None)
        }
        "write_image" => {
            let image = image_at(inputs["image"].as_str().unwrap());
            let backup = image_at(inputs["radio_holds"].as_str().unwrap());
            let approved = approve(&backup, image.clone()).unwrap();
            let announced = compress(&image).len() as u64;
            (
                Box::new(write_image(approved).unwrap()),
                GatePath::Write,
                Some(announced),
            )
        }
        other => panic!("unknown machine {other}"),
    }
}

struct Replayed {
    outcome: Action,
    backup: Option<Vec<u8>>,
    sent: usize,
}

/// Drive `m` behind `gate` against the packet fake of `seq`; answers are fed in chunks of `chunk` bytes (0: as
/// recorded, one packet at a time).
fn replay(seq: &Value, chunk: usize) -> Replayed {
    let (mut m, path, announced) = build(seq);
    let gate = session_gate(path, &[], Some("TP1A"), announced).unwrap();
    let mut fake: PacketFake = transcript(seq).packet_fake();
    let (mut backup, mut sent) = (None, 0);
    let mut deadline = 0;
    let mut actions = m.start(0);
    for _ in 0..500 {
        let mut end = None;
        for g in gate
            .gate_actions(actions)
            .unwrap_or_else(|r| panic!("refused: {r}"))
        {
            match g {
                GatedAction::Send(frame) => {
                    fake.send(frame).unwrap();
                    sent += 1;
                }
                GatedAction::Other(Action::Wait(d)) => deadline = d,
                GatedAction::Other(Action::SaveBackup(b)) => backup = Some(b),
                GatedAction::Other(a @ (Action::Done(_) | Action::Failed(_))) => end = Some(a),
                GatedAction::Other(_) => {}
            }
        }
        if let Some(outcome) = end {
            assert_eq!(fake.unconsumed_sends(), 0, "every recorded frame was sent");
            return Replayed {
                outcome,
                backup,
                sent,
            };
        }
        let wait = deadline.saturating_sub(fake.now());
        actions = match fake.recv(wait, 4096) {
            Ok(bytes) => {
                let size = if chunk == 0 {
                    bytes.len().max(1)
                } else {
                    chunk
                };
                bytes
                    .chunks(size)
                    .flat_map(|c| m.feed(c, fake.now()))
                    .collect()
            }
            Err(IoError::Timeout) => m.tick(deadline),
            Err(IoError::Disconnected) => m.disconnected(),
            Err(e) => panic!("{e}"),
        };
    }
    panic!("the run does not end");
}

fn expected(seq: &Value) -> Action {
    let o = &seq["outcome"];
    if let Some(f) = o.get("failed") {
        return Action::Failed(rigpack_proto::Failure {
            reason: *rigpack_proto::Reason::ALL
                .iter()
                .find(|r| r.code() == f["reason"].as_str().unwrap())
                .unwrap(),
            step: f["step"].as_str().unwrap().to_string(),
            address: f["address"].as_u64().map(|a| a as u32),
            key: f["key"].as_str().map(str::to_string),
        });
    }
    let d = &o["done"];
    Action::Done(if let Some(p) = d.get("image") {
        Outcome::Image(image_at(p.as_str().unwrap()))
    } else if let Some(v) = d.get("values") {
        Outcome::Values(
            v.as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap().to_string(), json!(p[1])))
                .collect(),
        )
    } else {
        assert_eq!(d["completed"], true);
        Outcome::Completed
    })
}

#[test]
fn every_recorded_sequence_replays_as_recorded_and_one_byte_at_a_time() {
    let all = sequences();
    let names: BTreeSet<&str> = all.iter().map(|(n, _)| n.as_str()).collect();
    for want in [
        "read_image",
        "read_entries",
        "write_image",
        "maintenance_read",
        "maintenance_write",
        "error_password",
        "error_timeout",
        "error_short_answer",
        "error_checksum",
        "error_nak",
        "error_disconnect",
    ] {
        assert!(names.contains(want), "{want}");
    }
    for (name, seq) in &all {
        let sends = seq["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e.get("send").is_some())
            .count();
        for chunk in [0, 1] {
            let r = replay(seq, chunk);
            assert_eq!(r.outcome, expected(seq), "{name} (chunk {chunk})");
            assert_eq!(
                r.sent, sends,
                "{name} (chunk {chunk}): the recorded frames, in the recorded order"
            );
            match seq["outcome"].get("save_backup").and_then(Value::as_str) {
                Some(p) => assert_eq!(r.backup, Some(image_at(p)), "{name}"),
                None => assert!(r.backup.is_none(), "{name}"),
            }
        }
    }
}

#[test]
fn every_recorded_frame_is_admitted_on_its_path_by_the_entry_of_its_kind() {
    let mut n = 0;
    for (name, seq) in sequences() {
        let (_, path, announced) = build(&seq);
        let g = session_gate(path, &[], Some("TP1A"), announced).unwrap();
        for e in seq["events"].as_array().unwrap() {
            let Some(h) = e.get("send").and_then(Value::as_str) else {
                continue;
            };
            let frame = unhex(h);
            let command = u16::from_be_bytes([frame[3], frame[4]]);
            let want = match command {
                cmd::ENTER => "rd_enter",
                cmd::IDENT => "rd_ident",
                cmd::READ => "rd_block",
                cmd::READ_ENTRY => "rd_entry",
                cmd::LEAVE => "rd_leave",
                cmd::ANNOUNCE => "wr_announce",
                cmd::WRITE => "wr_block",
                other => panic!("{name}: {other:#x}"),
            };
            let got = g
                .check(&frame)
                .unwrap_or_else(|r| panic!("{name}: {h}: {r}"));
            assert_eq!((got.entry(), got.path()), (want, path), "{name}: {h}");
            n += 1;
        }
    }
    assert!(n > 30, "{n} recorded frames");
}

fn empty_fake() -> PacketFake {
    Transcript::new(Kind::Packet, vec![]).packet_fake()
}

/// Send `frame` through `gate` to `fake` when the gate admits it; the refusal otherwise. The fake records every
/// frame that reaches it.
fn through(gate: &Gate<TpGate>, fake: &mut PacketFake, frame: &[u8]) -> Result<(), Refusal> {
    let gated = gate.check(frame)?;
    let _ = fake.send(gated);
    Ok(())
}

#[test]
fn a_command_outside_the_allowlist_never_reaches_the_transport() {
    let read = session_gate(GatePath::Read, &[], Some("TP1A"), None).unwrap();
    let mut fake = empty_fake();
    let listed = |c: u16, m: u8| {
        matches!(
            (c, m),
            (cmd::ENTER, mode::PROGRAMMING) | (cmd::IDENT | cmd::LEAVE, mode::NORMAL)
        )
    };
    let mut refused = 0;
    for c in (0..=u16::MAX).step_by(7).chain([
        cmd::READ,
        cmd::READ_ENTRY,
        cmd::ANNOUNCE,
        cmd::WRITE,
        cmd::CLOCK,
    ]) {
        for m in [
            mode::NORMAL,
            mode::PROGRAMMING,
            mode::MAINTENANCE,
            mode::UNSAFE_LEAVE,
            0x7F,
        ] {
            if listed(c, m) {
                continue;
            }
            assert!(
                through(&read, &mut fake, &message(c, m, 0, 0, &[])).is_err(),
                "{c:#06x} {m:#04x}"
            );
            refused += 1;
        }
    }
    // every write-set form on the read path
    for f in [
        message(cmd::WRITE, mode::NORMAL, 0, 4, &[1, 2, 3, 4]),
        announce_message(10, 20),
        message(cmd::CLOCK, mode::NORMAL, 100, 0, &[]),
    ] {
        assert_eq!(
            through(&read, &mut fake, &f).err(),
            Some(Refusal::NotAdmitted {
                path: GatePath::Read
            })
        );
        refused += 1;
    }
    assert!(refused > 40_000);
    assert!(fake.sent().is_empty(), "the transport saw no frame");
}

#[test]
fn the_maintenance_identity_is_refused_on_both_paths_and_by_the_machines() {
    for path in [GatePath::Read, GatePath::Write] {
        let g = session_gate(path, &[], Some("TP1A"), Some(100)).unwrap();
        let mut fake = empty_fake();
        let enter = message(
            cmd::ENTER,
            mode::MAINTENANCE,
            0,
            PASSWORD.len() as u16,
            PASSWORD,
        );
        assert_eq!(
            through(&g, &mut fake, &enter).err(),
            Some(Refusal::Denied {
                deny: "dn_enter_other".into()
            })
        );
        assert!(fake.sent().is_empty());
    }
    // the machines: only the enter and the ident frame are sent, then Failed(unexpected-answer) at the ident step
    for name in ["maintenance_read", "maintenance_write"] {
        let seq = json_file(&proto_dir().join(format!("{name}.json")));
        for chunk in [0, 1] {
            let r = replay(&seq, chunk);
            assert_eq!(r.sent, 2, "{name}");
            assert!(
                matches!(&r.outcome, Action::Failed(f) if f.reason.code() == "unexpected-answer" && f.step == "ident"),
                "{name}: {:?}",
                r.outcome
            );
        }
    }
}

#[test]
fn a_write_block_beyond_the_announced_length_is_refused_before_the_transport() {
    let image = image_at("proto/radio_edit.tpimg");
    let announced = compress(&image).len() as u64;
    assert!(announced <= worst_case_stream(image.len()) as u64);
    let g = session_gate(GatePath::Write, &[], Some("TP1A"), Some(announced)).unwrap();
    let mut fake = empty_fake();
    // the last block that fits, and the first one that does not
    let at = (announced as u16).saturating_sub(10);
    assert!(g
        .check(&message(cmd::WRITE, mode::NORMAL, at, 10, &[0; 10]))
        .is_ok());
    let beyond = message(cmd::WRITE, mode::NORMAL, at, 11, &[0; 11]);
    assert_eq!(
        through(&g, &mut fake, &beyond).err(),
        Some(Refusal::BoundExceeded {
            entry: "wr_block".into(),
            bound: "transfer_length".into()
        })
    );
    // a read beyond the session's image length
    let g = Gate::<TpGate>::new(
        GatePath::Read,
        &Session {
            opt_ins: &[],
            target: None,
            bounds: &[("image_length", 100)],
        },
    )
    .unwrap();
    let f = message(cmd::READ, mode::NORMAL, 64, 64, &[]);
    assert_eq!(
        through(&g, &mut fake, &f).err(),
        Some(Refusal::BoundExceeded {
            entry: "rd_block".into(),
            bound: "image_length".into()
        })
    );
    assert!(fake.sent().is_empty());
}

#[test]
fn an_image_change_outside_the_writable_ranges_is_refused_before_any_machine_or_frame() {
    let backup = image_at("proto/radio_normal.tpimg");
    let fake = empty_fake();
    let refuse = |at: usize| {
        let mut changed = backup.clone();
        changed[at] ^= 0x01;
        match approve(&backup, changed) {
            Err(ProtoError::Policy(PolicyRefusal::Changed { offset, region })) => (offset, region),
            other => panic!("{:?}", other.map(|_| ())),
        }
    };
    assert_eq!(refuse(6), (6, "identity_header".to_string()));
    assert_eq!(refuse(33), (33, "directory".to_string()));
    assert_eq!(refuse(145), (145, "locked_zones".to_string()));
    let mut long = backup.clone();
    long.extend_from_slice(&[0; 4]);
    let mut longer = long.clone();
    longer[173] = 1;
    assert!(matches!(
        approve(&long, longer),
        Err(ProtoError::Policy(PolicyRefusal::Changed {
            offset: 173,
            ..
        }))
    ));
    assert!(approve(&backup, image_at("proto/radio_edit.tpimg")).is_ok());
    assert!(fake.sent().is_empty());
}

// ---------------------------------------------------------------------------------------------- the gate corpus

fn corpus() -> Value {
    json_file(&conformance().join("toypacket/gate/corpus.json"))
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect()
}

fn corpus_gate(config: &Value) -> Gate<TpGate> {
    let path = match config["path"].as_str().unwrap() {
        "read" => GatePath::Read,
        _ => GatePath::Write,
    };
    let opt_ins = strings(&config["opt_ins"]);
    let bounds: Vec<(&str, u64)> = config["bounds"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_u64().unwrap()))
        .collect();
    Gate::new(
        path,
        &Session {
            opt_ins: &opt_ins,
            target: config["target"].as_str(),
            bounds: &bounds,
        },
    )
    .unwrap()
}

fn decision(r: Result<rigpack_proto::GatedFrame, Refusal>) -> Value {
    match r {
        Ok(g) => json!({"decision": "admit", "entry": g.entry(), "path": g.path().to_string()}),
        Err(Refusal::Denied { deny }) => {
            json!({"decision": "refuse", "refusal": "denied", "deny": deny})
        }
        Err(Refusal::NotAdmitted { path }) => {
            json!({"decision": "refuse", "refusal": "not_admitted", "path": path.to_string()})
        }
        Err(Refusal::OptInDisabled { entry, opt_in }) => {
            json!({"decision": "refuse", "refusal": "opt_in_disabled", "entry": entry, "opt_in": opt_in})
        }
        Err(Refusal::BoundExceeded { entry, bound }) => {
            json!({"decision": "refuse", "refusal": "bound_exceeded", "entry": entry, "bound": bound})
        }
    }
}

#[test]
fn the_rust_gate_decides_the_corpus_exactly_as_the_twin() {
    let c = corpus();
    let configs: Vec<(&str, Gate<TpGate>)> = c["configs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cfg| (cfg["name"].as_str().unwrap(), corpus_gate(cfg)))
        .collect();
    let cases = c["cases"].as_array().unwrap();
    assert!(cases.len() > 1000, "the corpus has {} cases", cases.len());
    for case in cases {
        let g = &configs
            .iter()
            .find(|(n, _)| *n == case["config"].as_str().unwrap())
            .unwrap()
            .1;
        let frame = unhex(case["frame"].as_str().unwrap());
        let twin = &case["twin"];
        let got = decision(g.check(&frame));
        let what = format!("{} {} {}", case["class"], case["config"], case["frame"]);
        // no refinement is registered: the decision is the twin's, entry and all
        if twin["decision"] == "admit" {
            assert_eq!(twin["refinement"], false, "{what}");
        }
        let mut want = twin.clone();
        want.as_object_mut().unwrap().remove("refinement");
        assert_eq!(got, want, "{what}");
        if got["decision"] == "admit" {
            assert_eq!(got["entry"], twin["entry"], "{what}: the admitting entry");
        }
    }
}

#[test]
fn the_corpus_covers_every_class_configuration_and_refusal_kind() {
    let c = corpus();
    let cases = c["cases"].as_array().unwrap();
    let classes: BTreeSet<&str> = cases.iter().map(|x| x["class"].as_str().unwrap()).collect();
    assert_eq!(
        classes,
        [
            "boundary",
            "broken_framing",
            "mutated",
            "random",
            "wrong_mode"
        ]
        .into_iter()
        .collect()
    );
    let configs: BTreeSet<&str> = cases
        .iter()
        .map(|x| x["config"].as_str().unwrap())
        .collect();
    assert_eq!(configs.len(), c["configs"].as_array().unwrap().len());
    let kinds: BTreeSet<&str> = cases
        .iter()
        .filter_map(|x| x["twin"]["refusal"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "bound_exceeded",
            "denied",
            "not_admitted",
            "opt_in_disabled"
        ]
        .into_iter()
        .collect()
    );
    // admits by entries whose match is a nested payload predicate
    let entries: BTreeSet<&str> = cases
        .iter()
        .filter_map(|x| x["twin"]["entry"].as_str())
        .collect();
    for e in [
        "rd_enter",
        "rd_ident",
        "rd_block",
        "rd_entry",
        "rd_leave",
        "wr_announce",
        "wr_block",
        "wr_clock",
    ] {
        assert!(
            cases
                .iter()
                .any(|x| x["twin"]["decision"] == "admit" && x["twin"]["entry"] == e),
            "{e} admits at least one case"
        );
        assert!(entries.contains(e));
    }
}
