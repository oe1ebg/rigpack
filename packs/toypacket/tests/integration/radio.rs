//! The radio side of toypacket in the integration tier (SPEC R16): the recorded sequences of
//! `conformance/toypacket/proto/` (made by `tools/make_fixtures.py` from its own facts) are replayed through the
//! machines through the kit's one session loop, `rigpack_io::run_session`, over a `PacketLink` to rigpack-io's
//! `PacketFake` (and a chunking link that hands the answers on in pieces): every frame passes the kit's gate of its
//! path and reaches the fake as a `GatedFrame`; the fake checks the frames against the recording. The gate corpus of
//! `conformance/toypacket/gate/` is replayed against the Rust gate through the shared replay of `rigpack-conformance`.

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
    announce_message, cmd, diagnostic_read, message, mode, protocol, read_entries, read_fixed,
    read_image, read_sized, record_read, request_framing, write_image, write_padded, IMAGE_LENGTH,
    PASSWORD, TRANSFER_LENGTH,
};
use rigpack_pack_toypacket::seal::compress;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, Gate, GatePath, GatedFrame, ImagePolicy, Machine, Millis,
    Outcome, PolicyRefusal, ProtoError, Refusal, Session,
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
        "read_sized" => read(Box::new(read_sized().unwrap())),
        "read_fixed" => read(Box::new(read_fixed().unwrap())),
        "diagnostic_read" => read(Box::new(
            diagnostic_read(inputs["region"].as_u64().unwrap() as u32).unwrap(),
        )),
        "record_read" => read(Box::new(
            record_read(
                inputs["id"].as_u64().unwrap() as u32,
                inputs["sub"].as_u64().unwrap() as u32,
            )
            .unwrap(),
        )),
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
        "read_sized",
        "read_sized_over",
        "read_sized_under",
        "read_fixed",
        "error_fixed_checksum",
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
fn the_sized_read_reaches_the_recorded_image_with_the_recorded_frames() {
    let all: Vec<(String, Value)> = sequences();
    let (_, seq) = all.iter().find(|(n, _)| n == "read_sized").unwrap();
    // enter, ident, three block reads, leave
    let recorded = 6;
    for chunk in [0, 1] {
        let r = replay(seq, chunk);
        assert_eq!(r.outcome, expected(seq), "chunk {chunk}");
        assert_eq!(r.sent, recorded, "chunk {chunk}");
        assert!(
            matches!(&r.outcome, Action::Done(Outcome::Image(i)) if i.len() == 172),
            "chunk {chunk}"
        );
    }
    // the recording has an answer without padding and a padding receive of its own
    let recvs: Vec<Vec<u8>> = seq["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.get("recv").and_then(Value::as_str).map(unhex))
        .collect();
    let packet_len = |b: &[u8]| 4 + u16::from_be_bytes([b[1], b[2]]) as usize;
    assert!(recvs
        .iter()
        .any(|b| b[0] == 0xA5 && b.len() == packet_len(b)));
    assert!(recvs.iter().any(|b| b.len() > packet_len(b)));
    assert!(
        recvs.iter().any(|b| b[0] != 0xA5),
        "a receive that is only padding"
    );
}

#[test]
fn the_fixed_padded_read_replays_to_the_recorded_image_and_the_bad_checksum_to_its_failure() {
    let all = sequences();
    let get = |n: &str| all.iter().find(|(name, _)| name == n).unwrap().1.clone();
    let seq = get("read_fixed");
    // enter, ident, three block reads, leave
    let recorded = 6;
    let frame = protocol().framing("packet_answer_fixed_padded").unwrap();
    let rigpack_proto::FramingKind::FixedPadded(d) = frame.kind else {
        panic!("not fixed padded")
    };
    let recvs: Vec<Vec<u8>> = seq["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.get("recv").and_then(Value::as_str).map(unhex))
        .collect();
    let blocks: Vec<&Vec<u8>> = recvs.iter().filter(|b| b.len() == d.size).collect();
    assert_eq!(blocks.len(), 3, "every block answer has the declared size");
    let f = rigpack_proto::FixedPadded::new("packet_answer_fixed_padded", d);
    let variants: Vec<_> = blocks.iter().map(|b| f.parse(b).unwrap().variant).collect();
    assert!(variants.contains(&rigpack_proto::Coverage::Padded));
    assert!(variants.contains(&rigpack_proto::Coverage::Unpadded));
    for chunk in [0, 1] {
        let r = replay(&seq, chunk);
        assert_eq!(r.outcome, expected(&seq), "chunk {chunk}");
        assert_eq!(r.sent, recorded, "chunk {chunk}");
        assert!(
            matches!(&r.outcome, Action::Done(Outcome::Image(i)) if i.len() == 172),
            "chunk {chunk}"
        );
    }
    let seq = get("error_fixed_checksum");
    for chunk in [0, 1] {
        let r = replay(&seq, chunk);
        let Action::Failed(fail) = &r.outcome else {
            panic!("{:?}", r.outcome)
        };
        assert_eq!(
            (fail.reason, fail.step.as_str(), fail.address),
            (
                rigpack_proto::Reason::Checksum,
                "read_block_fixed",
                Some(64)
            )
        );
        // enter, ident, two block reads
        assert_eq!(r.sent, 4, "chunk {chunk}");
    }
}

#[test]
fn a_header_outside_the_limits_fails_at_the_first_block_after_three_frames() {
    for name in ["read_sized_over", "read_sized_under"] {
        let all = sequences();
        let (_, seq) = all.iter().find(|(n, _)| n == name).unwrap();
        for chunk in [0, 1] {
            let r = replay(seq, chunk);
            let Action::Failed(f) = &r.outcome else {
                panic!("{name}: {:?}", r.outcome)
            };
            assert_eq!(
                (f.reason, f.step.as_str(), f.address),
                (
                    rigpack_proto::Reason::ImageSize,
                    "read_block_sized",
                    Some(0)
                ),
                "{name}"
            );
            assert_eq!(r.sent, 3, "{name} (chunk {chunk})");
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
            (cmd::ENTER, mode::PROGRAMMING)
                | (
                    cmd::IDENT | cmd::LEAVE | cmd::FILE_COUNT | cmd::FILE_ENTRY | cmd::FILE_CLOSE,
                    mode::NORMAL
                )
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

/// The gate corpus `conformance/toypacket/gate/corpus.json` against the toypacket gate through the shared replay. No
/// refinement is registered, so no twin admit rests on one and every case is exact; the entries whose match is a
/// nested payload predicate each admit at least one case.
#[test]
fn the_gate_corpus_replays_against_the_toypacket_gate() {
    let n =
        rigpack_conformance::replay::<TpGate>(&conformance().join("toypacket/gate/corpus.json"));
    assert!(n.cases > 1000, "the corpus has {} cases", n.cases);
    assert_eq!(n.refined_admits, 0, "{n:?}");
    assert_eq!(n.exact, n.cases, "{n:?}");
    for e in [
        "rd_enter",
        "rd_ident",
        "rd_block",
        "rd_entry",
        "rd_leave",
        "wr_announce",
        "wr_block",
        "wr_clock",
        "cr_unlock",
        "cr_relock",
        // the checksum kinds of schema 1.2.0 (issue 473)
        "rd_ones16_be",
        "rd_ones16_le",
        "rd_invsum",
    ] {
        assert!(
            n.admitting_entries.contains(e),
            "{e} admits at least one case"
        );
    }
}

// ---------------------------------------------------------------------------------------------- the request-driven write

/// The recorded request-driven write sessions of `conformance/toypacket/request_write/` (schema 0.3.15, P26) against
/// the request-driven machine of the pack: the machine sends the recorded frames, in the recorded order, answering the
/// radio's recorded requests with exactly the recorded slices of the approved image. Every data frame is the action
/// `Serve`, never a plain `Send`. (The kit's driver check and gate on top of this have their own replay in rigpack-io.)
fn replay_request_write(scenario: &str) -> (Vec<Vec<u8>>, Vec<Action>) {
    let dir = conformance().join("toypacket/request_write").join(scenario);
    let backup_doc = json_file(&dir.join("01-backup.json"));
    let write_doc = json_file(&dir.join("02-write.json"));
    let image_name = backup_doc["driver"]["image"]
        .as_str()
        .unwrap()
        .trim_start_matches("toypacket/");
    let image = image_at(image_name);
    // the radio holds the matching `_normal` image of the edited one
    let backup = image_at(&image_name.replace("_edit", "_normal"));
    let identity = rigpack_pack_toypacket::driver::identity(&backup).unwrap();
    let decl = protocol()
        .request_write()
        .for_identity(&identity)
        .expect("the identity is in the scope of the declaration");
    let approved = approve(&backup, image).unwrap();
    let mut m = rigpack_pack_toypacket::proto::write_requested(decl, approved).unwrap();
    let mut queue: VecDeque<Vec<u8>> = VecDeque::new();
    let mut acts: Vec<Action> = Vec::new();
    let take = |actions: Vec<Action>, queue: &mut VecDeque<Vec<u8>>, acts: &mut Vec<Action>| {
        for a in actions {
            match &a {
                Action::Send(f) => queue.push_back(f.clone()),
                Action::Serve(s) => queue.push_back(s.frame.clone()),
                _ => {}
            }
            acts.push(a);
        }
    };
    take(m.start(0), &mut queue, &mut acts);
    let mut sent = Vec::new();
    for e in write_doc["events"].as_array().unwrap() {
        if let Some(h) = e.get("send").and_then(Value::as_str) {
            let want = unhex(h);
            let got = queue.pop_front().expect("the machine sends a frame");
            assert_eq!(got, want, "{scenario}: the frame the recording sends");
            sent.push(got);
        } else if let Some(h) = e.get("recv").and_then(Value::as_str) {
            take(m.feed(&unhex(h), 1), &mut queue, &mut acts);
        }
    }
    // what the machine still wants to send after the last recorded event
    (queue.into_iter().collect(), acts)
}

#[test]
fn the_request_driven_write_serves_exactly_the_recorded_slices() {
    let (left, acts) = replay_request_write("success");
    assert!(left.is_empty(), "no frame beyond the recording");
    assert!(matches!(
        acts.last(),
        Some(Action::Done(Outcome::Completed))
    ));
    let served: Vec<&rigpack_proto::Served> = acts
        .iter()
        .filter_map(|a| match a {
            Action::Serve(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(served.len(), 4, "four requests, one of them repeated");
    assert_eq!(served[1].frame, served[2].frame);
    // a data frame is never a plain Send: no Send of the session carries the write command
    let writes = |f: &Vec<u8>| f[3..5] == cmd::WRITE.to_be_bytes();
    assert!(!acts
        .iter()
        .any(|a| matches!(a, Action::Send(f) if writes(f))));
    assert!(acts.iter().any(|a| matches!(a, Action::SaveBackup(_))));
}

#[test]
fn a_request_outside_the_image_is_served_as_no_data_frame() {
    let (left, acts) = replay_request_write("out_of_image");
    let served: Vec<&rigpack_proto::Served> = acts
        .iter()
        .filter_map(|a| match a {
            Action::Serve(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(served.len(), 1);
    assert!(served[0].frame.is_empty());
    assert_eq!(left, vec![Vec::<u8>::new()], "only the empty serve is left");
}

/// Schema 0.3.30: the radio's requests carry the address, the flag bits and the count in MSB-first bit fields and come in a
/// short and a long form (`conformance/toypacket/request_write/forms/`). The machine serves the recorded slices for both
/// forms, and the decoder reads exactly the address and the count of each recorded request.
#[test]
fn the_forms_scenario_serves_the_recorded_slices_for_a_short_and_a_long_request() {
    let (left, acts) = replay_request_write("forms");
    assert!(left.is_empty(), "no frame beyond the recording");
    assert!(matches!(
        acts.last(),
        Some(Action::Done(Outcome::Completed))
    ));
    let served: Vec<&rigpack_proto::Served> = acts
        .iter()
        .filter_map(|a| match a {
            Action::Serve(s) => Some(s),
            _ => None,
        })
        .collect();
    assert_eq!(served.len(), 4);
    // the recorded requests: inner message of 4 bytes (long form) and of 3 bytes (short form)
    let dir = conformance().join("toypacket/request_write/forms");
    let write_doc = json_file(&dir.join("02-write.json"));
    let backup = image_at("request_write/radio_rq2_normal.tpimg");
    let identity = rigpack_pack_toypacket::driver::identity(&backup).unwrap();
    let decl = protocol()
        .request_write()
        .for_identity(&identity)
        .expect("RQ-2.0 is in scope");
    assert_eq!(decl.key, "tp_request_write_forms");
    let mut lens = Vec::new();
    for s in &served {
        let req = decl
            .decode_request(&s.request)
            .expect("a request of the declaration");
        let data = decl.decode_data(&s.frame).expect("a data frame");
        assert_eq!((req.address, req.count), (data.address, data.count));
        assert_eq!(data.payload.len() as u32, req.count);
        lens.push(s.request.len() - 4);
    }
    assert_eq!(lens, [4, 3, 4, 3], "long and short forms alternate");
    // the closing request for zero bytes is a request of the declaration too
    let last = write_doc["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.get("recv").and_then(Value::as_str))
        .map(unhex)
        .find(|f| decl.decode_request(f).is_some_and(|r| r.count == 0))
        .expect("the closing request");
    assert_eq!(decl.decode_request(&last).unwrap().count, 0);
}

// ---------------------------------------------------------------------------------------------- the padded write

/// The recorded padded write of `conformance/toypacket/padded_write/` (schema 0.3.22, P38) against the padded machine of
/// the pack: it sends the recorded frames in the recorded order, every stream block as a frame of the padded request
/// framing that passes the strict check, and every frame is admitted on the write path by the entry of its kind, the
/// padded blocks by `wr_block_padded`.
#[test]
fn the_padded_write_sends_the_recorded_frames_and_the_gate_admits_each_on_its_entry() {
    let dir = conformance().join("toypacket/padded_write/success");
    let write_doc = json_file(&dir.join("02-write.json"));
    let backup = image_at("padded_write/radio_pd_normal.tpimg");
    let image = image_at("padded_write/radio_pd_edit.tpimg");
    let g = session_gate(
        GatePath::Write,
        &[],
        Some("TP1A"),
        Some(compress(&image).len() as u64),
    )
    .unwrap();
    let mut m = write_padded(approve(&backup, image).unwrap()).unwrap();
    let mut queue: VecDeque<Vec<u8>> = VecDeque::new();
    let take = |actions: Vec<Action>, queue: &mut VecDeque<Vec<u8>>| {
        for a in actions {
            if let Action::Send(f) = a {
                queue.push_back(f);
            }
        }
    };
    take(m.start(0), &mut queue);
    let framing = request_framing();
    let (mut padded, mut plain) = (0, 0);
    for e in write_doc["events"].as_array().unwrap() {
        if let Some(h) = e.get("send").and_then(Value::as_str) {
            let want = unhex(h);
            let got = queue.pop_front().expect("the machine sends a frame");
            assert_eq!(got, want, "the frame the recording sends");
            let admitted = g.check(&got).unwrap_or_else(|r| panic!("{h}: {r}"));
            if got.len() == framing.size() {
                let valid = framing.strict_valid(&got).expect("a strict padded frame");
                assert_eq!(valid[3..5], cmd::WRITE.to_be_bytes());
                assert_eq!(admitted.entry(), "wr_block_padded");
                assert_eq!(
                    admitted.bytes(),
                    &got[..],
                    "the whole padded frame is gated"
                );
                padded += 1;
            } else {
                assert_ne!(admitted.entry(), "wr_block_padded");
                plain += 1;
            }
        } else if let Some(h) = e.get("recv").and_then(Value::as_str) {
            take(m.feed(&unhex(h), 1), &mut queue);
        }
    }
    assert!(queue.is_empty(), "no frame beyond the recording");
    assert!(padded > 0 && plain == 7, "{padded} padded, {plain} plain");
}

/// The scenarios of a folder of `conformance/toypacket/` (one document per scenario folder, `01-<session>.json`).
fn scenario_docs(folder: &str, session: &str) -> Vec<(String, Value)> {
    let dir = conformance().join("toypacket").join(folder);
    let mut v: Vec<(String, Value)> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .map(|p| {
            (
                p.file_name().unwrap().to_string_lossy().into_owned(),
                json_file(&p.join(format!("01-{session}.json"))),
            )
        })
        .collect();
    v.sort_by(|a, b| a.0.cmp(&b.0));
    v
}

#[test]
fn the_diagnostic_scenarios_replay_through_the_machine_with_the_recorded_frames() {
    let docs = scenario_docs("diagnostic", "diagnostic");
    assert_eq!(docs.len(), 5);
    for (name, doc) in &docs {
        let d = &doc["driver"];
        if d["expect"] == "read-not-declared" {
            // nothing is opened: the pack has no machine for the region and the transcript has no event
            assert!(doc["events"].as_array().unwrap().is_empty(), "{name}");
            assert!(diagnostic_read(d["region"].as_u64().unwrap() as u32).is_err());
            continue;
        }
        let region = d["region"].as_u64().unwrap();
        let outcome = if d["expect"] == "ok" {
            json!({"done": {"image": d["blob"].as_str().unwrap().trim_start_matches("toypacket/")}})
        } else {
            let size = if name == "size_zero" { 0 } else { 129 };
            json!({"failed": {"reason": "unexpected-answer", "step": "diagnostic_read", "address": null,
                              "key": format!("size {size} of region {region} (1 to 128)")}})
        };
        let seq = json!({"machine": "diagnostic_read", "inputs": {"region": region},
                         "events": doc["events"], "outcome": outcome});
        let sends = doc["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e.get("send").is_some())
            .count();
        for chunk in [0, 1] {
            let r = replay(&seq, chunk);
            assert_eq!(r.outcome, expected(&seq), "{name} (chunk {chunk})");
            assert_eq!(r.sent, sends, "{name} (chunk {chunk})");
            assert!(
                r.backup.is_none(),
                "{name}: a diagnostic read saves no backup action"
            );
        }
    }
}

#[test]
fn the_record_scenarios_replay_through_the_machine_with_the_recorded_frames() {
    let docs = scenario_docs("record", "record");
    assert_eq!(docs.len(), 4);
    for (name, doc) in &docs {
        let d = &doc["driver"];
        if d["expect"] == "read-not-declared" {
            assert!(doc["events"].as_array().unwrap().is_empty(), "{name}");
            let (id, sub) = (d["id"].as_u64().unwrap(), d["sub"].as_u64().unwrap());
            assert!(record_read(id as u32, sub as u32).is_err(), "{name}");
            continue;
        }
        let seq = json!({"machine": "record_read", "inputs": {"id": d["id"], "sub": d["sub"]},
                         "events": doc["events"]});
        for chunk in [0, 1] {
            let r = replay(&seq, chunk);
            assert_eq!(
                r.outcome,
                Action::Done(Outcome::Image(unhex(d["record"].as_str().unwrap()))),
                "{name} (chunk {chunk})"
            );
            assert_eq!(r.sent, 1, "{name}");
        }
    }
}

#[test]
fn a_password_request_ends_the_machine_at_the_enter_step_after_one_frame() {
    // P5 (ADR 0033, WP14): the pack has no password mode, so the machine refuses and sends no second enter frame
    let seq = json_file(&proto_dir().join("error_password_request.json"));
    for chunk in [0, 1] {
        let r = replay(&seq, chunk);
        assert_eq!(r.sent, 1, "chunk {chunk}");
        assert!(
            matches!(&r.outcome, Action::Failed(f) if f.reason.code() == "nak"
                && f.step == "enter" && f.key.as_deref() == Some("password-requested")),
            "{:?}",
            r.outcome
        );
    }
}

#[test]
fn the_live_transcripts_replay_with_the_live_machines_on_their_paths() {
    let identity = rigpack_pack_toypacket::driver::identity(&image_at("proto/radio_normal.tpimg"))
        .expect("the TP1A identity");
    let mut replayed = 0;
    for scenario in fs::read_dir(conformance().join("toypacket/live")).unwrap() {
        let scenario = scenario.unwrap().path();
        for file in fs::read_dir(&scenario).unwrap() {
            let file = file.unwrap().path();
            let doc: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let session = doc["driver"]["session"].as_str().unwrap();
            if session == "backup" || doc["events"] == json!([]) {
                continue;
            }
            let pairs: Vec<(&str, Value)> = doc["driver"]["pairs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| (p[0].as_str().unwrap(), p[1].clone()))
                .collect();
            let keys: Vec<&str> = pairs.iter().map(|p| p.0).collect();
            let (mut machine, path) = if session == "live-set" {
                let m = TpGate::live_set_machine(&identity, &pairs).unwrap();
                (m, GatePath::Write)
            } else {
                let m = TpGate::live_get_machine(&identity, &keys).unwrap();
                (m, GatePath::Read)
            };
            let dir = backup_dir();
            let saved = (path == GatePath::Write).then(|| {
                let image = image_at("proto/radio_normal.tpimg");
                save_backup::<TpGate>(&dir, &identity, &image).unwrap()
            });
            let on = match &saved {
                Some(s) => SessionPath::Write(s),
                None => SessionPath::Read,
            };
            let mut fake = Transcript::from_json(&doc).unwrap().packet_fake();
            // the end of a failed session is checked by its scenario in the driver tier; here every frame counts
            let _ = {
                let mut link = PacketLink::new(&mut fake, 4096);
                run_session::<TpGate>(
                    "replay",
                    on,
                    &identity,
                    &mut *machine,
                    &mut link,
                    &mut NoWait,
                )
            };
            fs::remove_dir_all(&dir).unwrap();
            assert_eq!(fake.unconsumed_sends(), 0, "{}", file.display());
            assert!(
                fake.sent().iter().all(|f| f.path == path),
                "{}",
                file.display()
            );
            replayed += 1;
        }
    }
    assert!(replayed > 0);
}

#[test]
fn the_restore_transcripts_replay_with_the_pack_machines_on_their_paths() {
    let radio = |input: &str| match input.ends_with("radio_id_edit.tpimg") {
        true => image_at("operator_value/radio_id_normal.tpimg"),
        false => image_at("proto/radio_normal.tpimg"),
    };
    let mut replayed = 0;
    for scenario in fs::read_dir(conformance().join("toypacket/restore")).unwrap() {
        let scenario = scenario.unwrap().path();
        if scenario.ends_with("inputs") {
            continue;
        }
        for file in fs::read_dir(&scenario).unwrap() {
            let file = file.unwrap().path();
            let doc: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            let what = file.display().to_string();
            // no device: a scenario without a transcript, or a device open that fails
            if doc.get("events").is_none() || doc["events"][0].get("disconnect").is_some() {
                continue;
            }
            let d = &doc["driver"];
            let input = d["input"].as_str().unwrap();
            let image = fs::read(conformance().join(input)).unwrap();
            let identity = TpGate::identity(&image).expect("the TP1A identity");
            let pairs: Vec<(&str, Value)> = d["items"]
                .as_array()
                .unwrap()
                .iter()
                .rev()
                .map(|p| (p[0].as_str().unwrap(), p[1].clone()))
                .collect();
            let keys: Vec<&str> = pairs.iter().map(|p| p.0).collect();
            let path = match d["path"].as_str().unwrap() {
                "write" => GatePath::Write,
                _ => GatePath::Read,
            };
            let mut machine = match d["session"].as_str().unwrap() {
                "backup" | "read-back" | "live-backup" => TpGate::read_machine(&identity),
                "write" => {
                    let supplied = d["operator_values"]
                        .as_object()
                        .map(|m| {
                            m.iter()
                                .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let values = rigpack_proto::operator_value::check(
                        &TpGate::operator_slots(&identity),
                        &supplied,
                    )
                    .unwrap();
                    let approved = approve(&radio(input), image.clone()).unwrap();
                    TpGate::write_machine_with(&identity, approved, &values)
                }
                "restart-probe" => TpGate::identify_machine(),
                "live-get" | "live-read-back" => TpGate::live_get_machine(&identity, &keys),
                "live-set" => TpGate::live_set_machine(&identity, &pairs),
                other => panic!("{what}: unknown session {other}"),
            }
            .unwrap();
            let dir = backup_dir();
            let saved = (path == GatePath::Write)
                .then(|| save_backup::<TpGate>(&dir, &identity, &radio(input)).unwrap());
            let on = match &saved {
                Some(s) => SessionPath::Write(s),
                None => SessionPath::Read,
            };
            let transcript = Transcript::from_json(&doc).unwrap();
            let sends: Vec<Vec<u8>> = transcript
                .events
                .iter()
                .filter_map(|e| match e {
                    Event::Send(frame) => Some(frame.clone()),
                    _ => None,
                })
                .collect();
            let mut fake = transcript.packet_fake();
            // the end of a failed session is checked by its scenario in the driver tier; here every frame counts
            let _ = {
                let mut link = PacketLink::new(&mut fake, 4096);
                run_session::<TpGate>(
                    "replay",
                    on,
                    &identity,
                    &mut *machine,
                    &mut link,
                    &mut NoWait,
                )
            };
            fs::remove_dir_all(&dir).unwrap();
            assert_eq!(fake.unconsumed_sends(), 0, "{what}");
            let sent: Vec<Vec<u8>> = fake.sent().iter().map(|f| f.bytes.clone()).collect();
            assert_eq!(sent, sends, "{what}");
            assert!(fake.sent().iter().all(|f| f.path == path), "{what}");
            replayed += 1;
        }
    }
    assert!(replayed > 0);
}
