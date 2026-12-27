//! The read modes of the driver (ADR 0032; SPEC G3, R10): a radio-started read against the toyclone fake radio that
//! starts its send (or never does), and a grown read against the toypacket fake radio whose header declares a made-up
//! total. The acknowledgements of a radio-started read go through the read-path gate only; no mode builds a write-path
//! gate or calls the write factory or the image policy. Data-free: the images are built by the test bench.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rigpack_codec::format::walker::sha256_hex;
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Who};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, GatePath, GatedAction, GatedFrame, GatedVendorRequest,
    Identity, Millis, ProtoError, ReadMode, Reason, Refusal, VendorRequest,
};
use serde_json::Value;

use super::exchange::{GateFn, PathGate};
use super::link::Streams;
use super::session::{pump, StreamLines};
use super::step::Core;
use super::{flow, read_packets_in, PackFns};
use crate::tests::bench::{held, PacketBench, LATENCY};
use crate::{
    Clock, Control, Driver, DriverError, DriverOptions, IoError, LeaveOutcome, Opener, ReadImage,
    SentFrame, StreamTransport,
};

/// The made-up `first_frame_ms` of the toyclone radio-started sequence.
const FIRST_FRAME_MS: Millis = 30_000;

// ------------------------------------------------------------------ a stream line to a radio that may send first

/// A send (`true`, with its frame) or a receive that brought bytes.
type LineEvent = (bool, Option<SentFrame>);

/// A toyclone fake radio behind stream lines on a virtual clock: what the radio sends at open arrives without a request.
#[derive(Clone)]
struct Line {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    opens: Rc<Cell<usize>>,
    /// Every send and receive, in order: `true` for a send.
    events: Rc<RefCell<Vec<LineEvent>>>,
}

impl Line {
    fn new(radio: FakeRadio) -> Line {
        Line {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::default(),
            opens: Rc::default(),
            events: Rc::default(),
        }
    }

    fn sent(&self) -> Vec<SentFrame> {
        self.events
            .borrow()
            .iter()
            .filter_map(|(_, f)| f.clone())
            .collect()
    }

    /// The index of the first receive that brought bytes, and of the first send.
    fn first_receive_and_send(&self) -> (Option<usize>, Option<usize>) {
        let e = self.events.borrow();
        (
            e.iter().position(|(send, f)| !send && f.is_none()),
            e.iter().position(|(send, _)| *send),
        )
    }

    fn clock(&self) -> LineClock {
        LineClock(Rc::clone(&self.now))
    }
}

struct LineClock(Rc<Cell<Millis>>);

impl Clock for LineClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.set(self.0.get() + ms);
    }
}

struct LineLink {
    line: Line,
    pending: Option<(Millis, Vec<u8>)>,
    calls: usize,
}

impl Opener for Line {
    fn open(&mut self) -> crate::Result<Box<dyn StreamTransport>> {
        self.opens.set(self.opens.get() + 1);
        let mut radio = self.radio.borrow_mut();
        radio.reopen();
        let first = radio.open_bytes();
        let now = self.now.get();
        Ok(Box::new(LineLink {
            line: self.clone(),
            pending: (!first.is_empty()).then(|| (now + LATENCY, first)),
            calls: 0,
        }))
    }
}

impl LineLink {
    fn step(&mut self) {
        self.calls += 1;
        assert!(self.calls < 10_000, "the driver keeps using the line");
    }
}

impl StreamTransport for LineLink {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        self.step();
        let f = SentFrame {
            path: frame.path(),
            entry: frame.entry().to_string(),
            bytes: frame.into_send(),
        };
        let answer = self.line.radio.borrow_mut().answer(&f.bytes);
        let now = self.line.now.get();
        self.line.events.borrow_mut().push((true, Some(f)));
        self.pending = answer.map(|a| (now + LATENCY, a));
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
        self.step();
        let now = &self.line.now;
        if let Some((at, bytes)) = self.pending.take().filter(|(at, _)| *at <= deadline) {
            now.set(now.get().max(at));
            self.line.events.borrow_mut().push((false, None));
            return Ok(bytes);
        }
        now.set(now.get().max(deadline));
        Err(IoError::Timeout)
    }

    fn now(&self) -> Millis {
        self.line.now.get()
    }

    fn apply(&mut self, _control: Control) -> crate::Result<()> {
        Ok(())
    }
}

// ------------------------------------------------------------------ helpers

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-read-mode-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(dir: &Path) -> DriverOptions {
    DriverOptions {
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

fn files(dir: &Path) -> usize {
    fs::read_dir(dir).unwrap().count()
}

/// The image, the backup file and the sidecar agree: same bytes, digest and size.
fn saved_as(r: &ReadImage, image: &[u8]) {
    assert_eq!(r.image, image);
    assert_eq!(r.identity.size, image.len());
    assert_eq!(fs::read(&r.backup).unwrap(), image);
    assert_eq!(r.sha256, sha256_hex(image));
    let sidecar: Value = serde_json::from_slice(&fs::read(&r.sidecar).unwrap()).unwrap();
    assert_eq!(sidecar["size"], image.len());
    assert_eq!(sidecar["sha256"], r.sha256);
}

fn tc1a() -> Identity {
    TcGate::identity(&held()).unwrap()
}

/// A stream read of `pack` in `mode` through the session core and its native pump.
fn read_in(
    pack: PackFns,
    dir: &Path,
    mode: ReadMode,
    line: &Line,
) -> Result<ReadImage, DriverError> {
    let core = Core::new(flow::read(pack, options(dir), tc1a(), None, mode));
    let mut opener = line.clone();
    pump(
        core,
        &mut StreamLines(&mut Streams(&mut opener)),
        &mut line.clock(),
    )
}

fn no_write(
    _: &Identity,
    _: ApprovedImage,
    _: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError> {
    panic!("a read never calls the write factory")
}

fn no_policy(_: &[u8], _: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    panic!("a read never calls the image policy")
}

/// The read-path gate of the pack; a write-path gate is never built.
fn read_gate_only(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    assert_eq!(path, GatePath::Read, "a read builds no write-path gate");
    (Driver::<TcGate>::fns().gate)(path, identity, narrowed)
}

/// The toyclone table of a read: a write factory, an image policy and a write-path gate are never used.
fn read_only_pack() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.write = no_write;
    pack.approve = no_policy;
    pack.gate = read_gate_only;
    pack
}

// ------------------------------------------------------------------ radio-started

#[test]
fn a_radio_started_read_acknowledges_every_block_on_the_read_path_and_saves_the_image() {
    let dir = folder("started");
    let line = Line::new(FakeRadio::new(held()).starts_send());
    let r = read_in(read_only_pack(), &dir, ReadMode::RadioStarted, &line).unwrap();
    saved_as(&r, &held());
    assert_eq!(r.identity, tc1a());
    let sent = line.sent();
    let blocks = rigpack_pack_toyclone::proto::protocol()
        .block_plan()
        .unwrap()
        .read
        .len();
    assert_eq!(sent.len(), blocks, "one acknowledgement per block");
    assert!(sent
        .iter()
        .all(|f| f.path == GatePath::Read && f.entry == "rd_block_ack"));
    let (receive, send) = line.first_receive_and_send();
    assert!(
        receive.unwrap() < send.unwrap(),
        "nothing before the radio's first frame"
    );
    assert_eq!(line.opens.get(), 1);
    assert_eq!(line.radio.borrow().blocks_sent(), blocks);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_public_entries_run_a_radio_started_read() {
    let dir = folder("public");
    let line = Line::new(FakeRadio::new(held()).starts_send());
    let mut opener = line.clone();
    let r = Driver::<TcGate>::new(options(&dir))
        .read_with(
            &tc1a(),
            ReadMode::RadioStarted,
            &mut opener,
            &mut line.clock(),
        )
        .unwrap();
    saved_as(&r, &held());
    fs::remove_dir_all(&dir).unwrap();
    // the session core's constructor, pumped here, ends the same way
    let dir = folder("public-core");
    let line = Line::new(FakeRadio::new(held()).starts_send());
    let mut opener = line.clone();
    let core = super::step::read_with::<TcGate>(&options(&dir), &tc1a(), ReadMode::RadioStarted);
    let r2 = pump(
        core,
        &mut StreamLines(&mut Streams(&mut opener)),
        &mut line.clock(),
    )
    .unwrap();
    assert_eq!(r2.image, r.image);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_radio_that_never_starts_ends_with_a_timeout_after_the_first_frame_wait_and_saves_nothing() {
    let dir = folder("never");
    let line = Line::new(FakeRadio::new(held()).never_starts());
    let e = read_in(read_only_pack(), &dir, ReadMode::RadioStarted, &line).unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "read", failure } if failure.reason == Reason::Timeout),
        "{e:?}"
    );
    assert!(line.now.get() >= FIRST_FRAME_MS);
    assert!(line.now.get() <= FIRST_FRAME_MS + 1, "{}", line.now.get());
    assert!(line.sent().is_empty());
    assert_eq!(files(&dir), 0);
    fs::remove_dir_all(&dir).unwrap();
}

/// A read-path gate that refuses every frame: a pack table whose `read_allowlist` lacks the acknowledgement.
struct Refusing;

impl PathGate for Refusing {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        match actions.iter().any(|a| matches!(a, Action::Send(_))) {
            true => Err(Refusal::NotAdmitted {
                path: GatePath::Read,
            }),
            false => (Driver::<TcGate>::fns().gate)(GatePath::Read, &tc1a(), &[])
                .unwrap()
                .actions(actions),
        }
    }

    fn vendor(&self, _: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        Err(Refusal::NotAdmitted {
            path: GatePath::Read,
        })
    }
}

fn refusing(path: GatePath, _: &Identity, _: &[(&'static str, u64)]) -> Result<GateFn, ProtoError> {
    assert_eq!(path, GatePath::Read, "a read builds no write-path gate");
    Ok(Box::new(Refusing))
}

#[test]
fn an_acknowledgement_the_read_path_gate_refuses_never_reaches_the_line() {
    let dir = folder("refused");
    let line = Line::new(FakeRadio::new(held()).starts_send());
    let mut pack = read_only_pack();
    pack.gate = refusing;
    let e = read_in(pack, &dir, ReadMode::RadioStarted, &line).unwrap_err();
    assert!(
        matches!(
            &e,
            DriverError::GateRefused {
                path: GatePath::Read,
                ..
            }
        ),
        "{e:?}"
    );
    assert!(line.sent().is_empty(), "no byte of the acknowledgement");
    assert_eq!(line.radio.borrow().blocks_sent(), 1);
    assert_eq!(files(&dir), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pack_without_a_radio_started_read_ends_with_a_pack_error_before_any_frame() {
    let dir = folder("no-started");
    let b = PacketBench::holding(tp_image());
    let mut opener = b.clone();
    let e = Driver::<TpGate>::new(options(&dir))
        .read_packets_with(
            &tp_id(),
            ReadMode::RadioStarted,
            &mut opener,
            &mut b.clock(),
        )
        .unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(b.frames().is_empty());
    assert_eq!(files(&dir), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_radio_started_read_without_a_backup_folder_opens_nothing() {
    let line = Line::new(FakeRadio::new(held()).starts_send());
    let missing = std::env::temp_dir().join(format!(
        "rigpack-driver-read-mode-{}-absent",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&missing);
    let mut opener = line.clone();
    let e = Driver::<TcGate>::new(options(&missing))
        .read_with(
            &tc1a(),
            ReadMode::RadioStarted,
            &mut opener,
            &mut line.clock(),
        )
        .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing", "{e}");
    assert_eq!(line.opens.get(), 0);
}

// ------------------------------------------------------------------ grown

/// A made-up TP-1 image of the plan's size.
fn tp_image() -> Vec<u8> {
    let doc = serde_json::json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": "1.01"},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": "Home", "mode": "NFM", "power": 2, "dwell_ms": 300},
            {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
            {"freq_khz": 433500, "name": "Dor1", "mode": 7, "power": 3, "dwell_ms": 5000},
            {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
        "zones": [
            {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
            {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}],
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    });
    rigpack_pack_toypacket::image::encode(&rigpack_pack_toypacket::tp_codec(), &doc).unwrap()
}

fn tp_id() -> Identity {
    TpGate::identity(&tp_image()).unwrap()
}

/// The toypacket fake radio whose header declares `total`.
fn declaring(total: u32) -> PacketBench {
    PacketBench::new(PacketRadio::new(tp_image(), Who::Normal).with_declared_size(total))
}

fn grown(pack: &PackFns, b: &PacketBench, dir: &Path) -> Result<ReadImage, DriverError> {
    let mut opener = b.clone();
    read_packets_in(
        pack,
        &options(dir),
        &tp_id(),
        ReadMode::Grown,
        &mut opener,
        &mut b.clock(),
    )
}

fn tp_read_only() -> PackFns {
    fn no_write(
        _: &Identity,
        _: ApprovedImage,
        _: &rigpack_proto::OperatorValues,
    ) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError> {
        panic!("a read never calls the write factory")
    }
    fn gate(
        path: GatePath,
        identity: &Identity,
        narrowed: &[(&'static str, u64)],
    ) -> Result<GateFn, ProtoError> {
        assert_eq!(path, GatePath::Read, "a read builds no write-path gate");
        (Driver::<TpGate>::fns().gate)(path, identity, narrowed)
    }
    let mut pack = Driver::<TpGate>::fns();
    pack.write = no_write;
    pack.approve = no_policy;
    pack.gate = gate;
    pack
}

#[test]
fn a_grown_read_returns_and_saves_an_image_of_the_declared_total() {
    let dir = folder("grown");
    let b = declaring(100);
    let r = grown(&tp_read_only(), &b, &dir).unwrap();
    let want = b.radio.borrow().image()[..100].to_vec();
    saved_as(&r, &want);
    assert_eq!(r.identity.size, 100);
    assert_eq!(r.identity.model, tp_id().model);
    assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_public_packet_entry_runs_a_grown_read() {
    let dir = folder("grown-public");
    let b = declaring(64);
    let mut opener = b.clone();
    let r = Driver::<TpGate>::new(options(&dir))
        .read_packets_with(&tp_id(), ReadMode::Grown, &mut opener, &mut b.clock())
        .unwrap();
    assert_eq!(r.image.len(), 64);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_header_outside_the_limits_ends_after_the_first_block_read_and_saves_nothing() {
    for total in [173u32, 4000, 63, 0] {
        let dir = folder(&format!("outside-{total}"));
        let b = declaring(total);
        let e = grown(&tp_read_only(), &b, &dir).unwrap_err();
        assert!(
            matches!(&e, DriverError::Left { error, leave: LeaveOutcome::Answered }
                if matches!(&**error, DriverError::MachineFailed { failure, .. } if failure.reason == Reason::ImageSize)),
            "{total}: {e:?}"
        );
        // enter, ident, the first block read, then only the leave frame (ADR 0033 WP14)
        let entries = b.entries();
        assert_eq!(entries.len(), 4, "{total}: {entries:?}");
        assert_eq!(files(&dir), 0);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_grown_read_of_the_normal_image_equals_the_plan_read() {
    let dir = folder("grown-normal");
    let b = PacketBench::holding(tp_image());
    let r = grown(&tp_read_only(), &b, &dir).unwrap();
    fs::remove_dir_all(&dir).unwrap();
    let dir = folder("plan-normal");
    let b = PacketBench::holding(tp_image());
    let mut opener = b.clone();
    let plan = Driver::<TpGate>::new(options(&dir))
        .read_packets(&tp_id(), &mut opener, &mut b.clock())
        .unwrap();
    assert_eq!(
        (r.identity, r.image, r.sha256),
        (plan.identity, plan.image, plan.sha256)
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_grown_image_without_a_grown_identity_is_not_saved() {
    fn unknown(_: &[u8]) -> Option<Identity> {
        None
    }
    fn other_size(image: &[u8]) -> Option<Identity> {
        TpGate::grown_identity(image).map(|i| Identity {
            size: i.size + 1,
            ..i
        })
    }
    fn other_model(image: &[u8]) -> Option<Identity> {
        TpGate::grown_identity(image).map(|i| Identity {
            model: "TPXX".to_string(),
            ..i
        })
    }
    for (rule, code) in [
        (unknown as fn(&[u8]) -> Option<Identity>, "backup-unknown"),
        (other_size, "size-mismatch"),
        (other_model, "model-mismatch"),
    ] {
        let dir = folder(code);
        let mut pack = tp_read_only();
        pack.grown_identity = rule;
        let e = grown(&pack, &declaring(100), &dir).unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        assert_eq!(files(&dir), 0);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_grown_image_outside_the_limits_is_a_size_mismatch_even_with_an_identity() {
    // a growing machine that hands back more than the maximum, and an identity that agrees with its length
    fn long(image: &[u8]) -> Option<Identity> {
        Some(Identity {
            size: image.len(),
            ..tp_id()
        })
    }
    let dir = folder("long");
    let mut pack = tp_read_only();
    pack.growing = pack.read;
    pack.grown_identity = long;
    // the plan read of the 172-byte image is inside the limits: it is saved
    let r = grown(&pack, &PacketBench::holding(tp_image()), &dir).unwrap();
    assert_eq!(r.image.len(), 172);
    fs::remove_dir_all(&dir).unwrap();
    // the same length under limits that end below it: a size-mismatch against the maximum
    let checked = super::rules::ReadRule::Grown(rigpack_proto::ReadGrowth {
        max_size: 100,
        ..tp_growth()
    })
    .radio(&pack, &tp_id(), &tp_image(), None)
    .unwrap();
    let e = super::rules::check_size(&checked.1, &checked.0.unwrap(), 172).unwrap_err();
    assert!(
        matches!(
            e,
            DriverError::SizeMismatch {
                radio: 172,
                image: 100
            }
        ),
        "{e:?}"
    );
}

fn tp_growth() -> rigpack_proto::ReadGrowth {
    super::rules::block_plan_of(<TpGate as rigpack_proto::GatePack>::PROTOCOL)
        .unwrap()
        .growth
        .unwrap()
}

#[test]
fn a_grown_read_of_a_pack_without_read_growth_ends_with_a_pack_error_before_any_line() {
    let dir = folder("no-growth");
    let line = Line::new(FakeRadio::new(held()));
    let e = read_in(read_only_pack(), &dir, ReadMode::Grown, &line).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(e.to_string().contains("read_growth"), "{e}");
    assert_eq!(line.opens.get(), 0);
    assert_eq!(files(&dir), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_grown_read_of_a_protocol_that_does_not_load_is_a_pack_error() {
    for mode in [ReadMode::Grown, ReadMode::PreparedAnnounced] {
        let e = super::rules::read_rule("not a protocol", mode).unwrap_err();
        assert_eq!(e.code(), "pack", "{mode:?}: {e}");
        assert!(e.to_string().contains("protocol"), "{mode:?}: {e}");
    }
}

#[test]
fn a_pack_without_a_growing_machine_ends_with_a_pack_error_before_any_frame() {
    fn none(_: &Identity) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError> {
        <TcGate as DriverPack>::growing_machine(&tc1a())
    }
    let dir = folder("no-growing");
    let b = declaring(100);
    let mut pack = tp_read_only();
    pack.growing = none;
    let e = grown(&pack, &b, &dir).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(b.frames().is_empty());
    assert_eq!(files(&dir), 0);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_session_core_reads_the_normal_image_in_the_plan_and_the_grown_mode() {
    for mode in [ReadMode::Plan, ReadMode::Grown] {
        // A name of its own: tests run in parallel in one process, and a
        // shared folder name lets one test remove another's folder.
        let dir = folder(&format!("core-{}", mode.name()));
        let b = PacketBench::holding(tp_image());
        let r = grown_in(&b, &dir, mode);
        assert_eq!(r.image, tp_image());
        fs::remove_dir_all(&dir).unwrap();
    }
}

fn grown_in(b: &PacketBench, dir: &Path, mode: ReadMode) -> ReadImage {
    let core = super::step::read_packets_with::<TpGate>(&options(dir), &tp_id(), mode);
    let mut opener = b.clone();
    pump(
        core,
        &mut super::session::PacketLines(&mut opener),
        &mut b.clock(),
    )
    .unwrap()
}
