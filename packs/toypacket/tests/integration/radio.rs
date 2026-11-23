//! The radio side of toypacket in the integration tier (SPEC R16): the recorded sequences of
//! `conformance/toypacket/proto/` (made by `tools/make_fixtures.py` from its own facts) are replayed through the
//! machines through the kit's one session loop, `rigpack_io::run_session`, over a `PacketLink` to rigpack-io's
//! `PacketFake` (and a chunking link that hands the answers on in pieces): every frame passes the kit's gate of its
//! path and reaches the fake as a `GatedFrame`; the fake checks the frames against the recording. The gate corpus of
//! `conformance/toypacket/gate/` is replayed against the Rust gate.

use std::collections::{BTreeSet, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use serde_json::{json, Value};

use rigpack_io::{
    run_session, save_backup, Clock, Control, DriverError, Event, Kind, PacketFake, PacketLink,
    PacketTransport, SessionLink, SessionPath, Transcript,
};
use rigpack_pack_toypacket::driver::worst_case_stream;
use rigpack_pack_toypacket::proto::{
    announce_message, cmd, message, mode, protocol, read_entries, read_image, write_image,
    IMAGE_LENGTH, PASSWORD, TRANSFER_LENGTH,
};
use rigpack_pack_toypacket::seal::compress;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, ApprovedImage, Gate, GatePath, GatedFrame, ImagePolicy, Machine, Millis, Outcome,
    PolicyRefusal, ProtoError, Refusal, Session,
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

/// The gate of `path` for a session other than the driver's: target TP1A, `image_length` the plan's image size and,
/// when given, `transfer_length`. Built with the gate's own constructor.
fn session_gate(
    path: GatePath,
    opt_ins: &[&str],
    target: Option<&str>,
    transfer_length: Option<u64>,
) -> Result<Gate<TpGate>, ProtoError> {
    let size = protocol().block_plan()?.image_size as u64;
    let mut bounds = vec![(IMAGE_LENGTH, size)];
    bounds.extend(transfer_length.map(|t| (TRANSFER_LENGTH, t)));
    Gate::<TpGate>::new(
        path,
        &Session {
            opt_ins,
            target,
            bounds: &bounds,
        },
    )
}

/// The image policy of the pack, applied: the only way to an approved image.
fn approve(backup: &[u8], image: Vec<u8>) -> Result<ApprovedImage, ProtoError> {
    Ok(ImagePolicy::<TpGate>::load()?.approve(backup, image)?)
}

/// A recorded sequence's machine: its gate path, the transfer length it announces (writes) and the backup the
/// write path saves first (the recorded backup, else the image the radio holds).
struct Built {
    machine: Box<dyn Machine>,
    path: GatePath,
    announced: Option<u64>,
    backup: Option<Vec<u8>>,
}

fn build(seq: &Value) -> Built {
    let inputs = &seq["inputs"];
    let read = |machine: Box<dyn Machine>| Built {
        machine,
        path: GatePath::Read,
        announced: None,
        backup: None,
    };
    match seq["machine"].as_str().unwrap() {
        "read_image" => read(Box::new(read_image().unwrap())),
        "read_entries" => {
            let list: Vec<(u8, u16)> = inputs["entries"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_u64().unwrap() as u8, p[1].as_u64().unwrap() as u16))
                .collect();
            read(Box::new(read_entries(&list).unwrap()))
        }
        "write_image" => {
            let image = image_at(inputs["image"].as_str().unwrap());
            let holds = image_at(inputs["radio_holds"].as_str().unwrap());
            let approved = approve(&holds, image.clone()).unwrap();
            let recorded = seq["outcome"]
                .get("save_backup")
                .and_then(Value::as_str)
                .map(image_at);
            Built {
                machine: Box::new(write_image(approved).unwrap()),
                path: GatePath::Write,
                announced: Some(compress(&image).len() as u64),
                backup: Some(recorded.unwrap_or(holds)),
            }
        }
        other => panic!("unknown machine {other}"),
    }
}

struct Replayed {
    outcome: Action,
    backup: Option<Vec<u8>>,
    sent: usize,
}

/// A machine whose `SaveBackup` is kept for the test (the session checks it against the saved backup).
struct Keep<'a> {
    inner: &'a mut dyn Machine,
    backup: Option<Vec<u8>>,
}

impl Keep<'_> {
    fn pass(&mut self, actions: Vec<Action>) -> Vec<Action> {
        for a in &actions {
            if let Action::SaveBackup(b) = a {
                self.backup = Some(b.clone());
            }
        }
        actions
    }
}

impl Machine for Keep<'_> {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.start(now);
        self.pass(a)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let a = self.inner.feed(bytes, now);
        self.pass(a)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.tick(now);
        self.pass(a)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        self.inner.disconnected()
    }
}

/// A session link that hands the answers of `inner` on in chunks of `chunk` bytes (0: whole), one per receive.
struct Chunked<L: SessionLink> {
    inner: L,
    chunk: usize,
    rest: VecDeque<Vec<u8>>,
}

impl<L: SessionLink> SessionLink for Chunked<L> {
    fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
        self.inner.send(frame)
    }
    fn recv(&mut self, deadline: Millis) -> rigpack_io::Result<Vec<u8>> {
        if let Some(c) = self.rest.pop_front() {
            return Ok(c);
        }
        let bytes = self.inner.recv(deadline)?;
        if self.chunk == 0 || bytes.len() <= self.chunk {
            return Ok(bytes);
        }
        self.rest
            .extend(bytes.chunks(self.chunk).map(<[u8]>::to_vec));
        Ok(self.rest.pop_front().unwrap_or_default())
    }
    fn now(&self) -> Millis {
        self.inner.now()
    }
    fn apply(&mut self, control: Control) -> rigpack_io::Result<()> {
        self.inner.apply(control)
    }
}

/// A clock nothing waits on (the fake's clock moves on its own).
struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

/// A fresh, empty backup directory.
fn backup_dir() -> PathBuf {
    static N: AtomicUsize = AtomicUsize::new(0);
    let d = std::env::temp_dir().join(format!(
        "rigpack-toypacket-replay-{}-{}",
        std::process::id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

/// Run the machine of `seq` through `run_session::<TpGate>` on its path for a TP1A run, over the packet fake of
/// `seq`; answers are handed on in chunks of `chunk` bytes (0: as recorded, one packet at a time). A write-path
/// replay first saves its recorded backup with the kit's backup save.
fn replay(seq: &Value, chunk: usize) -> Replayed {
    let Built {
        mut machine,
        path,
        backup,
        ..
    } = build(seq);
    let identity = rigpack_pack_toypacket::driver::identity(&image_at("proto/radio_normal.tpimg"))
        .expect("the TP1A identity");
    let dir = backup_dir();
    let saved = backup
        .map(|b| save_backup::<TpGate>(&dir, &identity, &b).unwrap())
        .filter(|_| path == GatePath::Write);
    let on = match &saved {
        Some(s) => SessionPath::Write(s),
        None => SessionPath::Read,
    };
    let mut fake: PacketFake = transcript(seq).packet_fake();
    let mut keep = Keep {
        inner: &mut *machine,
        backup: None,
    };
    let result = {
        let mut link = Chunked {
            inner: PacketLink::new(&mut fake, 4096),
            chunk,
            rest: VecDeque::new(),
        };
        run_session::<TpGate>("replay", on, &identity, &mut keep, &mut link, &mut NoWait)
    };
    fs::remove_dir_all(&dir).unwrap();
    let (outcome, sent) = match result {
        Ok(end) => {
            let outcome = match end.outcome {
                Ok(o) => Action::Done(o),
                Err(f) => Action::Failed(f),
            };
            (outcome, end.frames)
        }
        Err(DriverError::MachineFailed { failure, .. })
        | Err(DriverError::WriteDisconnected { failure }) => {
            (Action::Failed(failure), fake.sent().len())
        }
        Err(e) => panic!("the session ended with {}: {e}", e.code()),
    };
    assert_eq!(
        fake.sent().len(),
        sent,
        "every frame the session counts reached the fake"
    );
    assert_eq!(fake.unconsumed_sends(), 0, "every recorded frame was sent");
    Replayed {
        outcome,
        backup: keep.backup,
        sent,
    }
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
        let Built {
            path, announced, ..
        } = build(&seq);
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
