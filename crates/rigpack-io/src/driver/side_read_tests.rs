//! The prepared read (P41), the diagnostic region read (P40) and the record read (P46) of the driver (SPEC G3, R10;
//! schema 0.3.20): a toyclone fake radio whose prepare answer comes late (or never), and the toypacket fake radio's
//! diagnostic regions and records. Every frame goes through a read-path gate; no read builds a write-path gate or
//! calls the write factory or the image policy. Data-free: the images are built by the test bench. A prepared read
//! with declared enter and leave steps (schema 1.1.0, R8.10) leaves once after a block failure, an interrupt or a
//! disconnect after the enter answer, once after a lost or unusable enter answer (R10.23), once on success by its own
//! frame, and never after a refused enter. A declared connect step (schema 1.3.0, R8.12) sends its frame first and once,
//! and a failed connect step sends no further frame and no leave; hooks and declaration that disagree are a pack error
//! before any line opens.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, OnceLock};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::TcPrepared;
use rigpack_pack_toypacket::fake_radio::{diagnostic_blob, FakeRadio as PacketRadio, Who};
use rigpack_pack_toypacket::{tp_spec, TpGate};
use rigpack_proto::{
    AnswerError, ApprovedImage, DriverPack, GatePack, GatePath, GatedFrame, Identity, Machine,
    Millis, PreparedHooks, PreparedRead, ProtoError, Protocol, ReadMode, Reason,
};
use serde_json::Value;

use super::exchange::GateFn;
use super::link::Streams;
use super::{side_read, PackFns};
use crate::error::LeaveOutcome;
use crate::tests::bench::{edited, held, Bench, PacketBench, LATENCY};
use crate::{
    Clock, Control, Driver, DriverError, DriverOptions, IoError, Opener, Report, SentFrame,
    StreamTransport,
};

/// The made-up `wait_ms` of the toyclone prepared read.
const WAIT_MS: Millis = 1500;

// ------------------------------------------------------------------ a stream line whose answers may come late

/// A toyclone fake radio behind stream lines on a virtual clock: each answer comes after the radio's own delay.
#[derive(Clone)]
pub(super) struct Line {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    pub(super) opens: Rc<Cell<usize>>,
    pub(super) sent: Rc<RefCell<Vec<SentFrame>>>,
}

impl Line {
    pub(super) fn new(radio: FakeRadio) -> Line {
        Line {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::default(),
            opens: Rc::default(),
            sent: Rc::default(),
        }
    }

    fn entries(&self) -> Vec<String> {
        self.sent.borrow().iter().map(|f| f.entry.clone()).collect()
    }
}

impl Clock for Line {
    fn sleep(&mut self, ms: Millis) {
        self.now.set(self.now.get() + ms);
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
        self.radio.borrow_mut().reopen();
        Ok(Box::new(LineLink {
            line: self.clone(),
            pending: None,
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
        let mut radio = self.line.radio.borrow_mut();
        let answer = radio.answer(&f.bytes);
        let at = self.line.now.get() + LATENCY + radio.answer_delay();
        self.line.sent.borrow_mut().push(f);
        self.pending = answer.map(|a| (at, a));
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
        self.step();
        let now = &self.line.now;
        match self.pending.take() {
            Some((at, bytes)) if at <= deadline => {
                now.set(now.get().max(at));
                Ok(bytes)
            }
            pending => {
                self.pending = pending;
                now.set(now.get().max(deadline));
                Err(IoError::Timeout)
            }
        }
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
        "rigpack-driver-side-read-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn absent(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-side-read-{}-absent-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    dir
}

fn options(dir: &Path) -> DriverOptions {
    DriverOptions {
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn no_write(
    _: &Identity,
    _: ApprovedImage,
    _: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a read never calls the write factory")
}

fn no_policy(_: &[u8], _: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    panic!("a read never calls the image policy")
}

fn tc_read_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    assert_eq!(path, GatePath::Read, "a read builds no write-path gate");
    (Driver::<TcGate>::fns().gate)(path, identity, narrowed)
}

fn tp_read_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    assert_eq!(path, GatePath::Read, "a read builds no write-path gate");
    (Driver::<TpGate>::fns().gate)(path, identity, narrowed)
}

/// The table of a pack for a read: a write factory, an image policy and a write-path gate are never used.
fn read_only(mut pack: PackFns, gate: super::GateOf) -> PackFns {
    pack.write = no_write;
    pack.approve = no_policy;
    pack.gate = gate;
    pack
}

pub(super) fn tc_read_only() -> PackFns {
    read_only(Driver::<TcGate>::fns(), tc_read_gate)
}

pub(super) fn tp_read_only() -> PackFns {
    read_only(Driver::<TpGate>::fns(), tp_read_gate)
}

pub(super) fn tc1a() -> Identity {
    TcGate::identity(&held()).unwrap()
}

// ------------------------------------------------------------------ prepared (P41)

fn prepared(pack: PackFns, dir: &Path, line: &Line) -> Result<crate::ReadImage, DriverError> {
    let core = super::step::Core::new(super::flow::read(
        pack,
        options(dir),
        tc1a(),
        None,
        ReadMode::Prepared,
    ));
    let mut opener = line.clone();
    super::session::pump(
        core,
        &mut super::session::StreamLines(&mut Streams(&mut opener)),
        &mut line.clone(),
    )
}

#[test]
fn a_prepared_read_takes_the_size_from_the_delayed_answer_and_saves_the_image() {
    let dir = folder("prepared");
    let line = Line::new(FakeRadio::new(held()).with_prepare_delay(WAIT_MS - 100));
    let r = prepared(tc_read_only(), &dir, &line).unwrap();
    assert_eq!(r.image, held());
    assert_eq!(r.identity, tc1a());
    assert_eq!(fs::read(&r.backup).unwrap(), held());
    let sidecar: Value = serde_json::from_slice(&fs::read(&r.sidecar).unwrap()).unwrap();
    assert_eq!(sidecar["sha256"], sha256_hex(&held()));
    let entries = line.entries();
    assert_eq!(entries[0], "rd_prepare");
    assert_eq!(entries.len(), 1 + held().len().div_ceil(256));
    assert!(line.sent.borrow().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(line.opens.get(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_public_entry_runs_a_prepared_read() {
    let dir = folder("prepared-public");
    let line = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    let mut opener = line.clone();
    let r = Driver::<TcGate>::new(options(&dir))
        .read_with(&tc1a(), ReadMode::Prepared, &mut opener, &mut line.clone())
        .unwrap();
    assert_eq!(r.image, held());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_or_late_prepare_answer_ends_with_machine_failed_and_no_block_request() {
    for (name, radio) in [
        ("missing", FakeRadio::new(held()).without_prepare_answer()),
        (
            "late",
            FakeRadio::new(held()).with_prepare_delay(WAIT_MS + 1),
        ),
    ] {
        let dir = folder(name);
        let line = Line::new(radio);
        let e = prepared(tc_read_only(), &dir, &line).unwrap_err();
        match &e {
            DriverError::MachineFailed { session, failure } => {
                assert_eq!(*session, "read", "{name}");
                assert_eq!(failure.reason, Reason::Timeout, "{name}");
                assert_eq!(failure.step, "prepare", "{name}");
            }
            other => panic!("{name}: {other:?}"),
        }
        assert_eq!(line.entries(), ["rd_prepare"], "{name}: no block request");
        assert!(files(&dir).is_empty(), "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_prepared_size_that_is_not_the_identity_size_is_a_size_mismatch_and_saves_nothing() {
    let dir = folder("prepared-small");
    let line = Line::new(FakeRadio::new(held()).with_prepare_size(512));
    let e = prepared(tc_read_only(), &dir, &line).unwrap_err();
    assert_eq!(e.code(), "size-mismatch", "{e}");
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pack_without_a_prepared_read_ends_with_a_pack_error_before_any_frame() {
    let dir = folder("no-prepared");
    let b = PacketBench::holding(tp_image());
    let mut opener = b.clone();
    let e = Driver::<TpGate>::new(options(&dir))
        .read_packets_with(&tp_id(), ReadMode::Prepared, &mut opener, &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(b.frames().is_empty());
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

fn no_prepared(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a write never runs the prepared read")
}

#[test]
fn a_write_and_its_backup_read_and_read_back_never_use_the_prepared_read() {
    let dir = folder("write");
    let mut pack = Driver::<TcGate>::fns();
    pack.prepared = no_prepared;
    let bench = Bench::new(FakeRadio::new(held()));
    let options = DriverOptions {
        live: true,
        reconnect_attempts: 1,
        reconnect_delay_ms: 0,
        ..options(&dir)
    };
    let mut opener = bench.clone();
    let r = super::run(
        &pack,
        &options,
        edited(),
        &mut Streams(&mut opener),
        &mut bench.clock(),
    )
    .unwrap();
    assert!(matches!(r, Report::Written(_)), "{r:?}");
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ prepared-announced (R8.11)

/// A read in `mode` of `expected` over `line`, with the table `pack`.
fn read_mode(
    pack: PackFns,
    dir: &Path,
    line: &Line,
    expected: Identity,
    mode: ReadMode,
) -> Result<crate::ReadImage, DriverError> {
    let core = super::step::Core::new(super::flow::read(pack, options(dir), expected, None, mode));
    let mut opener = line.clone();
    super::session::pump(
        core,
        &mut super::session::StreamLines(&mut Streams(&mut opener)),
        &mut line.clone(),
    )
}

/// The expected identity of TC1A with a size that no image has.
fn tc1a_sized(size: usize) -> Identity {
    Identity { size, ..tc1a() }
}

#[test]
fn an_announced_read_ignores_the_expected_size_and_sends_the_frames_of_a_prepared_read() {
    let dir = folder("announced");
    let line = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    let r = read_mode(
        tc_read_only(),
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap();
    assert_eq!(r.image, held());
    assert_eq!(r.identity, tc1a());
    assert_eq!(fs::read(&r.backup).unwrap(), held());
    assert!(line.sent.borrow().iter().all(|f| f.path == GatePath::Read));
    // the same frames as the mode `prepared`
    let same_dir = folder("announced-same");
    let same = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    prepared(tc_read_only(), &same_dir, &same).unwrap();
    assert_eq!(line.entries(), same.entries());
    // the mode `prepared` keeps its rule against the caller's size
    let sized_dir = folder("announced-prepared-size");
    let sized = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    let e = read_mode(
        tc_read_only(),
        &sized_dir,
        &sized,
        tc1a_sized(0),
        ReadMode::Prepared,
    )
    .unwrap_err();
    assert_eq!(e.code(), "size-mismatch", "{e}");
    assert!(files(&sized_dir).is_empty());
    for d in [dir, same_dir, sized_dir] {
        fs::remove_dir_all(&d).unwrap();
    }
}

#[test]
fn the_public_entry_runs_an_announced_read() {
    let dir = folder("announced-public");
    let line = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    let mut opener = line.clone();
    let r = Driver::<TcGate>::new(options(&dir))
        .read_with(
            &tc1a_sized(0),
            ReadMode::PreparedAnnounced,
            &mut opener,
            &mut line.clone(),
        )
        .unwrap();
    assert_eq!(r.image, held());
    fs::remove_dir_all(&dir).unwrap();
}

thread_local! {
    /// The narrowed bounds of every read-path gate that [`recording_read_gate`] built on this thread.
    static NARROWED: std::cell::RefCell<Vec<Vec<(&'static str, u64)>>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A gate that keeps none of its inputs: the session core rebuilds it narrowed through the pack's gate function.
struct Inputless(GateFn);

impl super::exchange::PathGate for Inputless {
    fn actions(
        &self,
        actions: Vec<rigpack_proto::Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        self.0.actions(actions)
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.0.vendor(request)
    }
}

/// [`tc_read_gate`] that keeps the narrowed bounds it was built with.
fn recording_read_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    NARROWED.with(|n| n.borrow_mut().push(narrowed.to_vec()));
    tc_read_gate(path, identity, narrowed).map(|g| Box::new(Inputless(g)) as GateFn)
}

#[test]
fn an_announced_read_narrows_the_read_gate_to_the_size_the_answer_announces() {
    // R10.22: the size answer reports `image_length`; the wrapper of the mode `prepared-announced` hands it on, and
    // the session core rebuilds the read gate with the smaller bound before the first block read.
    const SMALL: usize = 1024;
    NARROWED.with(|n| n.borrow_mut().clear());
    let dir = folder("bound-announced");
    let line = Line::new(
        FakeRadio::new(held())
            .with_prepare_delay(10)
            .with_prepare_size(SMALL as u16),
    );
    let pack = read_only(Driver::<TcGate>::fns(), recording_read_gate);
    // the end of the run is not the point here: the gate a block read meets is
    let _ = read_mode(pack, &dir, &line, tc1a(), ReadMode::PreparedAnnounced);
    let built = NARROWED.with(|n| n.borrow().clone());
    assert_eq!(
        built.first(),
        Some(&Vec::new()),
        "the session starts unnarrowed"
    );
    assert!(
        built.contains(&vec![("image_length", SMALL as u64)]),
        "{built:?}"
    );
    assert!(
        line.entries().len() > 1,
        "a block read followed the narrowing"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn an_announced_size_outside_the_declared_limits_ends_at_the_size_step_before_any_block_read() {
    // toyclone declares min_size 256 and max_size 1734
    for size in [255u16, 1735] {
        let dir = folder(&format!("announced-out-{size}"));
        let line = Line::new(FakeRadio::new(held()).with_prepare_size(size));
        let e = read_mode(
            tc_read_only(),
            &dir,
            &line,
            tc1a_sized(0),
            ReadMode::PreparedAnnounced,
        )
        .unwrap_err();
        match &e {
            DriverError::MachineFailed { session, failure } => {
                assert_eq!(*session, "read", "{size}");
                assert_eq!(
                    failure.step,
                    rigpack_proto::prepared_read::SIZE_SOURCE,
                    "{size}"
                );
            }
            other => panic!("{size}: {other:?}"),
        }
        assert_eq!(line.entries(), ["rd_prepare"], "{size}: no block read");
        assert!(files(&dir).is_empty(), "{size}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

/// The identity of an image of any length: TC1A with the image's length as its size.
fn any_length(image: &[u8]) -> Option<Identity> {
    Some(tc1a_sized(image.len()))
}

#[test]
fn the_announced_size_rule_holds_the_image_length_inside_the_declared_limits() {
    let rule = super::rules::read_rule(TcGate::PROTOCOL, ReadMode::PreparedAnnounced).unwrap();
    assert_eq!(
        rule,
        super::rules::ReadRule::PreparedAnnounced {
            min_size: 256,
            max_size: 1734
        }
    );
    let mut pack = tc_read_only();
    pack.identity = any_length;
    // the caller's size never counts: only the model, the announced size and the declared limits
    let expected = tc1a_sized(7);
    for (len, announced, want) in [
        (255, 255, Some(256)),
        (1735, 1735, Some(1734)),
        (256, 256, None),
        (1734, 1734, None),
        (600, 600, None),
        // a length inside the limits that differs from the announced size, even with an identity of that length
        (600, 512, Some(512)),
        (512, 600, Some(600)),
    ] {
        let image = vec![0u8; len];
        let (radio, checked) = rule
            .radio(&pack, &expected, &image, Some(announced))
            .unwrap();
        let r = super::rules::check_size(&checked, &radio.unwrap(), image.len());
        match want {
            None => assert!(r.is_ok(), "{len}: {r:?}"),
            Some(limit) => match r.unwrap_err() {
                DriverError::SizeMismatch { radio, image } => {
                    assert_eq!((radio, image), (len, limit), "{len}");
                }
                other => panic!("{len}: {other:?}"),
            },
        }
    }
    // no announced size: fails closed
    let e = rule.radio(&pack, &expected, &[0u8; 600], None).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
}

/// The toyclone prepared machine with its announced size replaced by `claim`; every other call is handed on.
struct Claims(Box<dyn Machine>, Option<usize>);

impl Machine for Claims {
    fn start(&mut self, now: Millis) -> Vec<rigpack_proto::Action> {
        self.0.start(now)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<rigpack_proto::Action> {
        self.0.feed(bytes, now)
    }
    fn tick(&mut self, now: Millis) -> Vec<rigpack_proto::Action> {
        self.0.tick(now)
    }
    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        self.0.disconnected()
    }
    fn purge(&self) -> Option<rigpack_proto::PurgeDecl> {
        self.0.purge()
    }
    fn pause_before_send(&mut self) -> Millis {
        self.0.pause_before_send()
    }
    fn take_repeat(&mut self) -> Option<rigpack_proto::Repeat> {
        self.0.take_repeat()
    }
    fn mode(&self) -> rigpack_proto::Mode {
        self.0.mode()
    }
    fn leave_frame(&self) -> Option<rigpack_proto::LeaveFrame> {
        self.0.leave_frame()
    }
    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        self.0.accepts_leave_answer(bytes)
    }
    fn announced_size(&self) -> Option<usize> {
        self.1
    }
}

/// The toyclone prepared machine of `identity`, claiming `claim` as its announced size.
fn claiming(identity: &Identity, claim: Option<usize>) -> Result<Box<dyn Machine>, ProtoError> {
    (Driver::<TcGate>::fns().prepared)(identity).map(|m| Box::new(Claims(m, claim)) as _)
}

fn claims_nothing(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    claiming(identity, None)
}

/// A size inside the toyclone limits that differs from the length of the held image.
const OTHER_SIZE: usize = 300;

fn claims_other(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    claiming(identity, Some(OTHER_SIZE))
}

#[test]
fn an_announced_read_whose_machine_announces_no_size_fails_closed_and_saves_nothing() {
    let dir = folder("announced-none");
    let line = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    let mut pack = tc_read_only();
    pack.prepared = claims_nothing;
    let e = read_mode(
        pack,
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_read_whose_image_length_differs_from_the_announced_size_is_a_size_mismatch() {
    assert_ne!(held().len(), OTHER_SIZE);
    assert!((256..=1734).contains(&held().len()));
    let dir = folder("announced-differs");
    let line = Line::new(FakeRadio::new(held()).with_prepare_delay(10));
    let mut pack = tc_read_only();
    pack.prepared = claims_other;
    // the pack reports the image's length as the identity's size: the driver still compares
    pack.identity = any_length;
    let e = read_mode(
        pack,
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    match e {
        DriverError::SizeMismatch { radio, image } => {
            assert_eq!((radio, image), (held().len(), OTHER_SIZE));
        }
        other => panic!("{other:?}"),
    }
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_read_of_another_model_is_a_model_mismatch_and_saves_nothing() {
    let dir = folder("announced-model");
    let line = Line::new(FakeRadio::new(held()));
    let expected = Identity {
        model: "TC1B".to_string(),
        ..tc1a_sized(0)
    };
    let e = read_mode(
        tc_read_only(),
        &dir,
        &line,
        expected,
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    assert_eq!(e.code(), "model-mismatch", "{e}");
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_image_the_pack_cannot_tell_is_backup_unknown_and_saves_nothing() {
    fn unknown(_: &[u8]) -> Option<Identity> {
        None
    }
    let dir = folder("announced-unknown");
    let line = Line::new(FakeRadio::new(held()));
    let mut pack = tc_read_only();
    pack.identity = unknown;
    let e = read_mode(
        pack,
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup-unknown", "{e}");
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_read_of_a_pack_without_a_prepared_read_ends_with_a_pack_error_before_any_frame() {
    let dir = folder("announced-no-prepared");
    let b = PacketBench::holding(tp_image());
    let mut opener = b.clone();
    let e = Driver::<TpGate>::new(options(&dir))
        .read_packets_with(
            &tp_id(),
            ReadMode::PreparedAnnounced,
            &mut opener,
            &mut b.clock(),
        )
        .unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(b.frames().is_empty());
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_announced_read_without_a_backup_folder_that_accepts_files_opens_nothing() {
    let dir = absent("announced");
    let line = Line::new(FakeRadio::new(held()));
    let e = read_mode(
        tc_read_only(),
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing", "{e}");
    assert_eq!(line.opens.get(), 0);
    assert!(line.entries().is_empty());
    assert!(!dir.exists());
}

#[test]
fn an_announced_read_of_a_model_whose_read_is_not_allowed_is_refused_before_any_frame() {
    fn read_forbidden(_: &str) -> rigpack_proto::ModelAccess {
        rigpack_proto::ModelAccess {
            status: rigpack_spec::ModelStatus::Unverified,
            read: false,
            write: false,
        }
    }
    let dir = folder("announced-access");
    let line = Line::new(FakeRadio::new(held()));
    let mut pack = tc_read_only();
    pack.model_access = read_forbidden;
    let e = read_mode(
        pack,
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    assert_eq!(e.code(), "model-read-not-allowed", "{e}");
    assert_eq!(line.opens.get(), 0);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

/// The toyclone prepared hooks whose block read is a toyclone write frame (an entry of the write set only).
struct WritingTc;

impl PreparedHooks for WritingTc {
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        use rigpack_proto::BlockHooks;
        let block = rigpack_proto::Block { address, length };
        rigpack_pack_toyclone::proto::TcHooks.write_frame(&block, &vec![0; length])
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(a, l, frame)
    }
}

fn writing_prepared(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    PreparedRead::read(rigpack_pack_toyclone::proto::protocol(), WritingTc)
        .map(|m| Box::new(m) as _)
}

#[test]
fn an_announced_read_whose_machine_sends_a_write_frame_is_refused_by_the_read_path_gate() {
    let dir = folder("announced-gate");
    let line = Line::new(FakeRadio::new(held()));
    let mut pack = tc_read_only();
    pack.prepared = writing_prepared;
    let e = read_mode(
        pack,
        &dir,
        &line,
        tc1a_sized(0),
        ReadMode::PreparedAnnounced,
    )
    .unwrap_err();
    assert_eq!(e.code(), "gate-refused", "{e}");
    assert_eq!(
        line.entries(),
        ["rd_prepare"],
        "the write frame never reaches the line"
    );
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ toypacket

/// A made-up TP-1 image of the plan's size.
pub(super) fn tp_image() -> Vec<u8> {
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

pub(super) fn tp_id() -> Identity {
    TpGate::identity(&tp_image()).unwrap()
}

fn tp_bench() -> PacketBench {
    PacketBench::new(PacketRadio::new(tp_image(), Who::Normal).with_open_records())
}

// ------------------------------------------------------------------ diagnostic (P40)

fn diagnostic(pack: &PackFns, b: &PacketBench, dir: &Path, region: u32) -> DiagnosticResult {
    let mut opener = b.clone();
    side_read::read_diagnostic_packets(
        pack,
        &options(dir),
        &tp_id(),
        region,
        &mut opener,
        &mut b.clock(),
    )
}

type DiagnosticResult = Result<crate::DiagnosticBlob, DriverError>;

#[test]
fn a_declared_region_is_read_on_the_read_path_and_saved_as_a_diagnostic_blob() {
    for (region, chunks) in [(1u32, 4usize), (2, 2)] {
        let dir = folder(&format!("diag-{region}"));
        let b = tp_bench();
        let d = diagnostic(&tp_read_only(), &b, &dir, region).unwrap();
        let blob = diagnostic_blob(region).unwrap();
        assert_eq!(d.data, blob);
        assert_eq!((d.region, &d.identity), (region, &tp_id()));
        assert_eq!(d.sha256, sha256_hex(&blob));
        assert_eq!(fs::read(&d.file).unwrap(), blob);
        let name = d.file.file_name().unwrap().to_string_lossy().into_owned();
        let stem = format!("{}-diagnostic-{region}-{}", TpGate::ID, d.sha256);
        assert_eq!(name, format!("{stem}.bin"));
        assert_ne!(name, format!("{}-{}.img", TpGate::ID, d.sha256));
        assert_eq!(files(&dir), [format!("{stem}.bin"), format!("{stem}.json")]);
        let sidecar: Value = serde_json::from_slice(&fs::read(&d.sidecar).unwrap()).unwrap();
        assert_eq!(sidecar["kind"], "diagnostic");
        assert_eq!(sidecar["region"], region);
        assert_eq!(sidecar["size"], blob.len());
        assert_eq!(sidecar["sha256"], d.sha256);
        // enter, size, ceil(size / chunk) chunk reads, leave; all on the read path
        let entries = b.entries();
        assert_eq!(entries.len(), 3 + chunks, "{entries:?}");
        assert_eq!(&entries[..2], ["rd_diag_enter", "rd_diag_size"]);
        assert!(entries[2..2 + chunks].iter().all(|e| e == "rd_diag_chunk"));
        assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
        assert_eq!(b.opens.get(), 1);
        // the same blob again keeps the equal files
        let again = diagnostic(&tp_read_only(), &tp_bench(), &dir, region).unwrap();
        assert_eq!(again.file, d.file);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_different_blob_of_the_same_name_is_never_overwritten() {
    let dir = folder("diag-different");
    let sha = sha256_hex(&diagnostic_blob(2).unwrap());
    let file = dir.join(format!("{}-diagnostic-2-{sha}.bin", TpGate::ID));
    fs::write(&file, b"other").unwrap();
    let e = diagnostic(&tp_read_only(), &tp_bench(), &dir, 2).unwrap_err();
    assert_eq!(e.code(), "backup-exists-different", "{e}");
    assert_eq!(fs::read(&file).unwrap(), b"other");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_undeclared_region_or_a_pack_without_the_read_ends_with_read_not_declared_and_opens_nothing() {
    let dir = folder("diag-undeclared");
    let b = tp_bench();
    let e = diagnostic(&tp_read_only(), &b, &dir, 3).unwrap_err();
    assert_eq!(e.code(), "read-not-declared", "{e}");
    assert!(e.to_string().contains("region 3"), "{e}");
    assert_eq!(b.opens.get(), 0);
    // a pack without a diagnostic read, through the public stream entry
    let line = Line::new(FakeRadio::new(held()));
    let mut opener = line.clone();
    let e = Driver::<TcGate>::new(options(&dir))
        .read_diagnostic(&tc1a(), 1, &mut opener, &mut line.clone())
        .unwrap_err();
    assert_eq!(e.code(), "read-not-declared", "{e}");
    assert_eq!(line.opens.get(), 0);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_diagnostic_read_without_a_backup_folder_opens_nothing() {
    let b = tp_bench();
    let missing = absent("diag");
    let mut opener = b.clone();
    let e = Driver::<TpGate>::new(options(&missing))
        .read_diagnostic_packets(&tp_id(), 1, &mut opener, &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing", "{e}");
    assert_eq!(b.opens.get(), 0);
    // no folder at all
    let e = side_read::read_diagnostic_packets(
        &tp_read_only(),
        &DriverOptions::default(),
        &tp_id(),
        1,
        &mut b.clone(),
        &mut b.clock(),
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing", "{e}");
    assert_eq!(b.opens.get(), 0);
}

#[test]
fn a_size_answer_above_the_maximum_fails_the_session_and_saves_nothing() {
    let dir = folder("diag-oversize");
    let b =
        PacketBench::new(PacketRadio::new(tp_image(), Who::Normal).with_diagnostic_size(1, 129));
    let e = diagnostic(&tp_read_only(), &b, &dir, 1).unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "diagnostic", failure } if failure.step == "diagnostic_read"),
        "{e:?}"
    );
    assert!(!b.entries().iter().any(|e| e == "rd_diag_chunk"));
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

fn broken_diagnostic(_: u32) -> Result<Box<dyn Machine>, ProtoError> {
    Err(ProtoError::Spec {
        step: "diagnostic_read".to_string(),
        message: "test".to_string(),
    })
}

fn broken_record(_: u32, _: u32) -> Result<Box<dyn Machine>, ProtoError> {
    Err(ProtoError::Spec {
        step: "record_read".to_string(),
        message: "test".to_string(),
    })
}

#[test]
fn a_machine_the_pack_cannot_build_or_a_bad_pack_id_is_a_pack_error_before_anything_is_opened() {
    let dir = folder("diag-pack");
    let mut pack = tp_read_only();
    pack.diagnostic = broken_diagnostic;
    pack.record = broken_record;
    let b = tp_bench();
    assert_eq!(diagnostic(&pack, &b, &dir, 1).unwrap_err().code(), "pack");
    let e = side_read::read_record_packets(&pack, &tp_id(), 1, 0, &mut b.clone(), &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "pack");
    let mut pack = tp_read_only();
    pack.id = "Not A Key";
    assert_eq!(diagnostic(&pack, &b, &dir, 1).unwrap_err().code(), "pack");
    // a pack without USB settings cannot run a packet read
    let mut tc = tc_read_only();
    tc.protocol = without_usb();
    let e = side_read::read_diagnostic_packets(
        &tc,
        &options(&dir),
        &tc1a(),
        1,
        &mut b.clone(),
        &mut b.clock(),
    )
    .unwrap_err();
    assert_eq!(e.code(), "pack");
    let e = side_read::read_record_packets(&tc, &tc1a(), 1, 0, &mut b.clone(), &mut b.clock())
        .unwrap_err();
    assert_eq!(e.code(), "pack");
    assert_eq!(b.opens.get(), 0);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

/// toyclone's protocol without its usb object: a pack that cannot run a packet session.
fn without_usb() -> &'static str {
    let mut v: Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
    assert!(v.as_object_mut().unwrap().remove("usb").is_some());
    Box::leak(v.to_string().into_boxed_str())
}

// ------------------------------------------------------------------ record (P46)

/// The bytes of entry `index` of the table with id `table` in `image`.
fn table_entry(image: &[u8], table: i64, index: usize) -> Vec<u8> {
    let layout = rigpack_pack_toypacket::image::read_layout(tp_spec(), image).unwrap();
    let e = layout.entries.iter().find(|e| e.id == table).unwrap();
    let at = e.offset + index * e.record_size;
    image[at..at + e.record_size].to_vec()
}

#[test]
fn a_declared_record_is_read_on_the_read_path_and_nothing_is_saved() {
    let dir = folder("record");
    for (id, sub) in [(1u32, 0u32), (1, 1), (2, 1)] {
        let b = tp_bench();
        let mut opener = b.clone();
        let r = side_read::read_record_packets(
            &tp_read_only(),
            &tp_id(),
            id,
            sub,
            &mut opener,
            &mut b.clock(),
        )
        .unwrap();
        let want = table_entry(&tp_image(), i64::from(id), sub as usize);
        assert_eq!(r.data, want, "{id}/{sub}");
        assert_eq!((r.id, r.sub, &r.identity), (id, sub, &tp_id()));
        assert_eq!(r.sha256, sha256_hex(&want));
        assert_eq!(b.entries(), ["rd_entry"]);
        assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
        assert_eq!(b.opens.get(), 1);
    }
    // the public entry, with a backup folder in its options: the folder is left untouched
    let b = tp_bench();
    let mut opener = b.clone();
    let r = Driver::<TpGate>::new(options(&dir))
        .read_record_packets(&tp_id(), 1, 0, &mut opener, &mut b.clock())
        .unwrap();
    assert_eq!(r.data.len(), 16);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_undeclared_id_or_sub_selector_or_a_pack_without_the_read_opens_nothing() {
    for (id, sub, said) in [
        (9u32, 0u32, "record id 9"),
        (1, 9, "sub-selector 9"),
        (2, 0, "sub-selector 0"),
    ] {
        let b = tp_bench();
        let e = side_read::read_record_packets(
            &tp_read_only(),
            &tp_id(),
            id,
            sub,
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "read-not-declared", "{e}");
        assert!(e.to_string().contains(said), "{e}");
        assert_eq!(b.opens.get(), 0);
    }
    // a pack without a record read, through the public stream entry
    let line = Line::new(FakeRadio::new(held()));
    let mut opener = line.clone();
    let e = Driver::<TcGate>::new(DriverOptions::default())
        .read_record(&tc1a(), 1, 0, &mut opener, &mut line.clone())
        .unwrap_err();
    assert_eq!(e.code(), "read-not-declared", "{e}");
    assert!(e.to_string().contains("no record read"), "{e}");
    assert_eq!(line.opens.get(), 0);
}

#[test]
fn a_refused_record_read_ends_with_machine_failed_naming_the_record_session() {
    // the radio refuses a record read outside its programming mode
    let b = PacketBench::holding(tp_image());
    let e = side_read::read_record_packets(
        &tp_read_only(),
        &tp_id(),
        1,
        0,
        &mut b.clone(),
        &mut b.clock(),
    )
    .unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "record", failure } if failure.step == "read_entry"),
        "{e:?}"
    );
}

// ------------------------------------------------------------------ prepared with a declared mode (schema 1.1.0)

/// The enter frame of the moded prepared read: the toyclone ident request, which the read path admits (`rd_ident`).
const ENTER: &[u8] = b"TC?\r\n";
/// The made-up answer that accepts the enter frame.
const ENTERED: &[u8] = b"TCIN\r\n";
/// The leave frame: the toyclone variant query, which the read path admits (`rd_variant`).
const LEAVE: &[u8] = rigpack_pack_toyclone::proto::VARIANT_QUERY;
/// The made-up answer that accepts the leave frame.
const LEFT: &[u8] = b"TCOUT\r\n";

/// The toyclone prepared hooks with an enter frame and a leave frame.
struct ModedTc;

impl PreparedHooks for ModedTc {
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        TcPrepared.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(a, l, frame)
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        Some(ENTER.to_vec())
    }
    fn enter_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        (frame == ENTERED).then_some(()).ok_or(AnswerError::Nak)
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        Some(LEAVE.to_vec())
    }
    fn leave_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        (frame == LEFT).then_some(()).ok_or(AnswerError::Nak)
    }
}

/// The toyclone protocol at schema 1.1.0 whose prepared read declares the enter step `ident` and the leave step
/// `variant`, with `extra` merged into the declaration.
fn moded_protocol(extra: Value) -> Protocol {
    let mut v: Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
    v["schema_version"] = Value::from("1.1.0");
    let d = v["prepared_read"].as_object_mut().unwrap();
    d.insert("enter_step".to_string(), Value::from("ident"));
    d.insert("leave_step".to_string(), Value::from("variant"));
    d.extend(extra.as_object().unwrap().clone());
    Protocol::from_value(&v).unwrap()
}

fn moded_prepared(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    static P: OnceLock<Protocol> = OnceLock::new();
    let p = P.get_or_init(|| moded_protocol(serde_json::json!({})));
    PreparedRead::read(p, ModedTc).map(|m| Box::new(m) as _)
}

fn retrying_prepared(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    static P: OnceLock<Protocol> = OnceLock::new();
    let p = P.get_or_init(|| {
        moded_protocol(serde_json::json!({"block_retry": {"limit": 1, "window_ms": 20}}))
    });
    PreparedRead::read(p, ModedTc).map(|m| Box::new(m) as _)
}

/// The read-only toyclone table whose prepared read is `prepared`.
fn moded_pack(prepared: fn(&Identity) -> Result<Box<dyn Machine>, ProtoError>) -> PackFns {
    let mut pack = tc_read_only();
    pack.prepared = prepared;
    pack
}

/// A toyclone fake radio behind a stream line that answers the enter and leave frames itself, may leave one block
/// read unanswered and may drop the link after a number of frames.
#[derive(Clone)]
struct ModeLine {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    sent: Rc<RefCell<Vec<SentFrame>>>,
    /// Every frame handed to the link, sent or refused because the link was gone.
    handed: Rc<RefCell<Vec<Vec<u8>>>>,
    enter_answer: &'static [u8],
    /// Whether the enter frame gets no answer.
    silent_enter: bool,
    /// Whether the leave frame gets no answer.
    silent_leave: bool,
    /// The block read (counted from 0, repeats included) that gets no answer.
    silent_block: Option<usize>,
    blocks: Rc<Cell<usize>>,
    /// After this many sent frames, the next receive reports a disconnect.
    drop_after: Option<usize>,
    /// Whether the link stays gone after the disconnect (else it is back at once).
    stays_gone: bool,
    gone: Rc<Cell<bool>>,
    /// Whether the line delivers one stray byte every millisecond, without a pause, until the first frame is handed.
    chatter: bool,
    /// How many stray bytes the line delivered.
    chattered: Rc<Cell<usize>>,
    /// The clock at each sent frame.
    sent_at: Rc<RefCell<Vec<Millis>>>,
}

impl ModeLine {
    fn new() -> ModeLine {
        ModeLine {
            radio: Rc::new(RefCell::new(FakeRadio::new(held()))),
            now: Rc::default(),
            sent: Rc::default(),
            handed: Rc::default(),
            enter_answer: ENTERED,
            silent_enter: false,
            silent_leave: false,
            silent_block: None,
            blocks: Rc::default(),
            drop_after: None,
            stays_gone: true,
            gone: Rc::default(),
            chatter: false,
            chattered: Rc::default(),
            sent_at: Rc::default(),
        }
    }

    fn entries(&self) -> Vec<String> {
        self.sent.borrow().iter().map(|f| f.entry.clone()).collect()
    }

    fn leaves(&self) -> usize {
        self.handed.borrow().iter().filter(|f| *f == LEAVE).count()
    }

    fn all_read_path(&self) -> bool {
        self.sent.borrow().iter().all(|f| f.path == GatePath::Read)
    }
}

impl Clock for ModeLine {
    fn sleep(&mut self, ms: Millis) {
        self.now.set(self.now.get() + ms);
    }
}

struct ModeLink {
    line: ModeLine,
    pending: Option<(Millis, Vec<u8>)>,
}

impl Opener for ModeLine {
    fn open(&mut self) -> crate::Result<Box<dyn StreamTransport>> {
        if self.gone.get() {
            return Err(IoError::Disconnected);
        }
        self.radio.borrow_mut().reopen();
        Ok(Box::new(ModeLink {
            line: self.clone(),
            pending: None,
        }))
    }
}

impl StreamTransport for ModeLink {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        let line = &self.line;
        assert!(line.handed.borrow().len() < 100, "the driver keeps sending");
        let (path, entry, bytes) = (frame.path(), frame.entry().to_string(), frame.into_send());
        line.handed.borrow_mut().push(bytes.clone());
        if line.gone.get() {
            return Err(IoError::Disconnected);
        }
        let answer = if bytes == ENTER {
            (!line.silent_enter).then(|| line.enter_answer.to_vec())
        } else if bytes == LEAVE {
            (!line.silent_leave).then(|| LEFT.to_vec())
        } else if entry == "rd_block" {
            let n = line.blocks.get();
            line.blocks.set(n + 1);
            let answer = line.radio.borrow_mut().answer(&bytes);
            answer.filter(|_| line.silent_block != Some(n))
        } else {
            line.radio.borrow_mut().answer(&bytes)
        };
        let at = line.now.get() + LATENCY + line.radio.borrow().answer_delay();
        line.sent
            .borrow_mut()
            .push(SentFrame { path, entry, bytes });
        line.sent_at.borrow_mut().push(line.now.get());
        self.pending = answer.map(|a| (at, a));
        Ok(())
    }

    fn recv(&mut self, deadline: Millis) -> crate::Result<Vec<u8>> {
        let line = &self.line;
        let now = &line.now;
        if line.gone.get() {
            return Err(IoError::Disconnected);
        }
        if line.chatter && line.handed.borrow().is_empty() {
            // a continuous stream: the next byte is always 1 ms away
            let n = line.chattered.get();
            assert!(n < 100_000, "the drain never ends");
            let at = now.get() + 1;
            if at > deadline {
                now.set(now.get().max(deadline));
                return Err(IoError::Timeout);
            }
            now.set(at);
            line.chattered.set(n + 1);
            return Ok(vec![0x55]);
        }
        if line.drop_after == Some(line.sent.borrow().len()) && self.pending.is_some() {
            self.pending = None;
            line.gone.set(line.stays_gone);
            return Err(IoError::Disconnected);
        }
        match self.pending.take() {
            Some((at, bytes)) if at <= deadline => {
                now.set(now.get().max(at));
                Ok(bytes)
            }
            pending => {
                self.pending = pending;
                now.set(now.get().max(deadline));
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.line.now.get()
    }

    fn apply(&mut self, _control: Control) -> crate::Result<()> {
        Ok(())
    }
}

type ReadEnd = Result<crate::ReadImage, DriverError>;

/// One prepared read of `pack` on `line`, driven by `run`. The same read runs in the mode `prepared-announced` on a
/// fresh line with the same faults and must end the same way, hand over the same frames, take the same time and save
/// as many files. So what a test asserts on `line` holds for both modes.
fn in_both_modes<'a>(
    pack: PackFns,
    dir: &Path,
    line: &ModeLine,
    run: impl Fn(super::step::Core<'a, crate::ReadImage>, &ModeLine) -> (ReadEnd, usize),
) -> (ReadEnd, usize) {
    let read = |mode, dir: &Path, line: &ModeLine| {
        let core = super::flow::read(pack, options(dir), tc1a(), None, mode);
        run(super::step::Core::new(core), line)
    };
    let twin_dir = dir.with_extension("announced");
    fs::create_dir_all(&twin_dir).unwrap();
    let twin = ModeLine {
        enter_answer: line.enter_answer,
        silent_block: line.silent_block,
        drop_after: line.drop_after,
        stays_gone: line.stays_gone,
        silent_enter: line.silent_enter,
        silent_leave: line.silent_leave,
        chatter: line.chatter,
        ..ModeLine::new()
    };
    let (r, seen) = read(ReadMode::Prepared, dir, line);
    let (twin_r, twin_seen) = read(ReadMode::PreparedAnnounced, &twin_dir, &twin);
    let end = |r: &ReadEnd| match r {
        Ok(read) => Ok(read.image.clone()),
        Err(e) => Err(format!("{e:?}")),
    };
    assert_eq!(end(&twin_r), end(&r), "prepared-announced");
    assert_eq!(twin_seen, seen, "prepared-announced");
    assert_eq!(twin.entries(), line.entries(), "prepared-announced");
    assert_eq!(twin.handed, line.handed, "prepared-announced");
    assert_eq!(twin.now, line.now, "prepared-announced");
    assert!(twin.all_read_path(), "prepared-announced");
    assert_eq!(files(&twin_dir).len(), files(dir).len());
    fs::remove_dir_all(&twin_dir).unwrap();
    (r, seen)
}

/// One prepared read of `pack` on `line`, in both modes ([`in_both_modes`]); with `interrupt`, the caller's handle is
/// raised from the start.
fn moded_read(pack: PackFns, dir: &Path, line: &ModeLine, interrupt: bool) -> ReadEnd {
    let run = |core, line: &ModeLine| {
        let mut opener = line.clone();
        let mut lines = super::session::StreamLines(&mut Streams(&mut opener));
        let r = match interrupt {
            true => super::session::pump_interruptible(
                core,
                &mut lines,
                &mut line.clone(),
                &mut Arc::new(AtomicBool::new(true)),
            ),
            false => super::session::pump(core, &mut lines, &mut line.clone()),
        };
        (r, 0)
    };
    in_both_modes(pack, dir, line, run).0
}

/// The block reads of the held image.
fn block_count() -> usize {
    held().len().div_ceil(256)
}

#[test]
fn a_moded_prepared_read_sends_enter_prepare_blocks_and_its_own_leave_once() {
    let dir = folder("moded-ok");
    let line = ModeLine::new();
    let r = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap();
    assert_eq!(r.image, held());
    let entries = line.entries();
    assert_eq!(&entries[..2], ["rd_ident", "rd_prepare"]);
    assert!(entries[2..2 + block_count()]
        .iter()
        .all(|e| e == "rd_block"));
    assert_eq!(entries[2 + block_count()..], ["rd_variant"]);
    // the machine's own leave frame, and no second one from the session core
    assert_eq!(line.leaves(), 1);
    assert!(line.all_read_path());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_block_failure_after_the_enter_sends_the_leave_once_and_stays_machine_failed() {
    let dir = folder("moded-block");
    let line = ModeLine {
        silent_block: Some(1),
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(e.code(), "machine-failed", "{e:?}");
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered), "{e:?}");
    match &e {
        DriverError::Left { error, .. } => match error.as_ref() {
            DriverError::MachineFailed { session, failure } => {
                assert_eq!(*session, "read");
                assert_eq!(failure.reason, Reason::Timeout);
                assert_eq!(failure.step, "read_block");
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
    assert_eq!(
        line.entries(),
        [
            "rd_ident",
            "rd_prepare",
            "rd_block",
            "rd_block",
            "rd_variant"
        ]
    );
    assert_eq!(line.leaves(), 1);
    assert!(line.all_read_path());
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_declared_block_retry_repeats_the_block_and_the_run_leaves_once() {
    let dir = folder("moded-retry");
    let line = ModeLine {
        silent_block: Some(1),
        ..ModeLine::new()
    };
    let r = moded_read(moded_pack(retrying_prepared), &dir, &line, false).unwrap();
    assert_eq!(r.image, held());
    let sent = line.sent.borrow();
    let blocks: Vec<&SentFrame> = sent.iter().filter(|f| f.entry == "rd_block").collect();
    assert_eq!(blocks.len(), block_count() + 1);
    assert_eq!(
        blocks[1].bytes, blocks[2].bytes,
        "the same block is read again"
    );
    drop(sent);
    assert_eq!(line.leaves(), 1);
    assert!(line.all_read_path());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_interrupt_after_the_enter_sends_the_leave_once() {
    let dir = folder("moded-interrupt");
    let line = ModeLine::new();
    let mut pack = moded_pack(moded_prepared);
    pack.interruptible = true;
    let e = moded_read(pack, &dir, &line, true).unwrap_err();
    assert_eq!(e.code(), "interrupted", "{e:?}");
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered), "{e:?}");
    let entries = line.entries();
    assert_eq!(&entries[..2], ["rd_ident", "rd_prepare"]);
    assert_eq!(entries.last().map(String::as_str), Some("rd_variant"));
    assert_eq!(line.leaves(), 1);
    assert!(line.all_read_path());
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

/// An interrupt handle that is raised at the progress point `at` (counted from 0) and counts the points it saw.
struct RaisedAt {
    at: usize,
    seen: usize,
}

impl crate::Interrupt for RaisedAt {
    fn interrupted(&mut self) -> bool {
        self.seen += 1;
        self.seen > self.at
    }
}

/// One interruptible prepared read of `machine` on `line`, in both modes ([`in_both_modes`]), whose handle is raised at
/// the progress point `at`; also how many progress points the run had.
fn moded_read_raised_at(
    machine: fn(&Identity) -> Result<Box<dyn Machine>, ProtoError>,
    dir: &Path,
    line: &ModeLine,
    at: usize,
) -> (ReadEnd, usize) {
    let mut pack = moded_pack(machine);
    pack.interruptible = true;
    in_both_modes(pack, dir, line, |core, line| {
        let mut opener = line.clone();
        let mut handle = RaisedAt { at, seen: 0 };
        let r = super::session::pump_interruptible(
            core,
            &mut super::session::StreamLines(&mut Streams(&mut opener)),
            &mut line.clone(),
            &mut handle,
        );
        (r, handle.seen)
    })
}

/// Raise the handle at every progress point of a run whose block read `silent_block` gets no answer: each run sends the
/// leave frame exactly once.
fn leaves_once_at_every_point(name: &str, silent_block: Option<usize>) {
    let dir = folder(name);
    let line = || ModeLine {
        silent_block,
        ..ModeLine::new()
    };
    // one point after the prepare answer and one after each block
    let points = 1 + block_count();
    for at in 0..points {
        let line = line();
        let (r, seen) = moded_read_raised_at(retrying_prepared, &dir, &line, at);
        let e = r.unwrap_err();
        assert_eq!(e.code(), "interrupted", "point {at}: {e:?}");
        assert_eq!(seen, at + 1, "point {at}");
        assert_eq!(line.leaves(), 1, "point {at}: {:?}", line.entries());
        assert_eq!(line.entries().last().unwrap(), "rd_variant", "point {at}");
        assert!(line.all_read_path());
        assert!(files(&dir).is_empty(), "point {at}");
        // the last point lies between the machine's own leave frame and its answer: the core sends no second one
        let answered = (at + 1 < points).then_some(LeaveOutcome::Answered);
        assert_eq!(e.leave(), answered, "point {at}");
    }
    // a handle raised after the last point, while the leave answer is awaited: the run ends as usual
    let line = line();
    let (r, seen) = moded_read_raised_at(retrying_prepared, &dir, &line, points);
    assert_eq!(r.unwrap().image, held());
    assert_eq!((seen, line.leaves()), (points, 1));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_interrupt_at_every_progress_point_sends_the_leave_exactly_once() {
    leaves_once_at_every_point("moded-every-point", None);
}

#[test]
fn an_interrupt_after_a_repeat_of_the_last_block_sends_the_leave_exactly_once() {
    leaves_once_at_every_point("moded-last-repeat", Some(block_count() - 1));
}

#[test]
fn a_disconnect_after_the_enter_follows_the_leave_rule() {
    // the link stays gone: the leave frame is handed to it once and is unsent
    let dir = folder("moded-gone");
    let line = ModeLine {
        drop_after: Some(3),
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(e.leave(), Some(LeaveOutcome::Unsent), "{e:?}");
    assert_eq!(line.leaves(), 1);
    assert_eq!(line.entries(), ["rd_ident", "rd_prepare", "rd_block"]);
    assert!(line.all_read_path());
    // the link is back at once: the leave frame is sent once and answered
    let line = ModeLine {
        drop_after: Some(3),
        stays_gone: false,
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered), "{e:?}");
    assert_eq!(line.leaves(), 1);
    assert_eq!(
        line.entries(),
        ["rd_ident", "rd_prepare", "rd_block", "rd_variant"]
    );
    assert!(line.all_read_path());
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_enter_answer_sends_no_leave() {
    let dir = folder("moded-refused");
    let line = ModeLine {
        enter_answer: b"TCNO\r\n",
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(e.leave(), None, "{e:?}");
    match &e {
        DriverError::MachineFailed { failure, .. } => {
            assert_eq!(failure.step, "ident");
            assert_eq!(failure.reason, Reason::Nak);
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(line.entries(), ["rd_ident"]);
    assert_eq!(line.leaves(), 0);
    // an interrupt before the enter answer was accepted sends none either
    let line = ModeLine {
        enter_answer: b"TCNO\r\n",
        ..ModeLine::new()
    };
    let mut pack = moded_pack(moded_prepared);
    pack.interruptible = true;
    let e = moded_read(pack, &dir, &line, true).unwrap_err();
    assert_eq!(e.leave(), None, "{e:?}");
    assert_eq!(line.leaves(), 0);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ an uncertain enter outcome (R8.10, R10.23)

/// The moded hooks whose enter hook refuses every answer but the accepting one with `ERR`.
struct UncertainTc<const CHECKSUM: bool>;

impl<const CHECKSUM: bool> PreparedHooks for UncertainTc<CHECKSUM> {
    fn prepare_frame(&self) -> Vec<u8> {
        ModedTc.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        ModedTc.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        ModedTc.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        ModedTc.block_answer(a, l, frame)
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        ModedTc.enter_frame()
    }
    fn enter_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        let refusal = match CHECKSUM {
            true => AnswerError::Checksum,
            false => AnswerError::Unexpected,
        };
        (frame == ENTERED).then_some(()).ok_or(refusal)
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        ModedTc.leave_frame()
    }
    fn leave_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        ModedTc.leave_answer(frame)
    }
}

fn checksum_prepared(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    static P: OnceLock<Protocol> = OnceLock::new();
    let p = P.get_or_init(|| moded_protocol(serde_json::json!({})));
    PreparedRead::read(p, UncertainTc::<true>).map(|m| Box::new(m) as _)
}

fn unexpected_prepared(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    static P: OnceLock<Protocol> = OnceLock::new();
    let p = P.get_or_init(|| moded_protocol(serde_json::json!({})));
    PreparedRead::read(p, UncertainTc::<false>).map(|m| Box::new(m) as _)
}

/// The machine failure inside `e`, which carries `leave`.
fn enter_failure(e: &DriverError, leave: LeaveOutcome) -> Reason {
    assert_eq!(e.code(), "machine-failed", "{e:?}");
    assert_eq!(e.leave(), Some(leave), "{e:?}");
    match e {
        DriverError::Left { error, .. } => match error.as_ref() {
            DriverError::MachineFailed { session, failure } => {
                assert_eq!(*session, "read");
                assert_eq!(failure.step, "ident");
                failure.reason
            }
            other => panic!("{other:?}"),
        },
        other => panic!("{other:?}"),
    }
}

/// A machine whose answer to every call differs from the default of [`Machine`]. The repeat and the events are there to
/// be taken once, and so is the answer bound.
struct Telling {
    repeat: Option<rigpack_proto::Repeat>,
    events: Vec<rigpack_proto::events::Event>,
    bound: Option<(&'static str, u64)>,
}

impl Machine for Telling {
    fn start(&mut self, now: Millis) -> Vec<rigpack_proto::Action> {
        vec![rigpack_proto::Action::Wait(now + 1)]
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<rigpack_proto::Action> {
        vec![
            rigpack_proto::Action::Send(bytes.to_vec()),
            rigpack_proto::Action::Wait(now + 2),
        ]
    }
    fn tick(&mut self, now: Millis) -> Vec<rigpack_proto::Action> {
        vec![rigpack_proto::Action::Wait(now + 3)]
    }
    fn disconnected(&mut self) -> Vec<rigpack_proto::Action> {
        vec![rigpack_proto::Action::Wait(4)]
    }
    fn purge(&self) -> Option<rigpack_proto::PurgeDecl> {
        Some(rigpack_proto::PurgeDecl {
            after_open: true,
            after_rate_change: false,
            before_send: true,
            window_ms: 5,
            reset: None,
        })
    }
    fn pause_before_send(&mut self) -> Millis {
        6
    }
    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.bound.take()
    }
    fn take_repeat(&mut self) -> Option<rigpack_proto::Repeat> {
        self.repeat.take()
    }
    fn take_events(&mut self) -> Vec<rigpack_proto::events::Event> {
        std::mem::take(&mut self.events)
    }
    fn mode(&self) -> rigpack_proto::Mode {
        rigpack_proto::Mode::Entered
    }
    fn leave_frame(&self) -> Option<rigpack_proto::LeaveFrame> {
        Some(rigpack_proto::LeaveFrame {
            frame: LEAVE.to_vec(),
            step: "variant".to_string(),
            timeout_ms: 7,
        })
    }
    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        bytes == LEFT
    }
    fn subscriptions(&self) -> Vec<rigpack_proto::SubscriptionFrames> {
        let frame = |step: &str| rigpack_proto::StepFrame {
            frame: step.as_bytes().to_vec(),
            step: step.to_string(),
            timeout_ms: 8,
        };
        vec![rigpack_proto::SubscriptionFrames {
            event: "e".to_string(),
            subscribe: frame("on"),
            cancel: frame("off"),
        }]
    }
    fn accepts_subscription_answer(&self, step: &str, bytes: &[u8]) -> bool {
        (step, bytes) == ("s", b"x")
    }
    fn announced_size(&self) -> Option<usize> {
        Some(OTHER_SIZE)
    }
}

#[test]
fn a_lost_enter_answer_and_a_silent_leave_end_with_the_timeout_and_two_frames() {
    let dir = folder("moded-lost-enter");
    let line = ModeLine {
        silent_enter: true,
        silent_leave: true,
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(enter_failure(&e, LeaveOutcome::Unanswered), Reason::Timeout);
    // the enter frame and one leave frame, both on the read path; no second enter, no prepare, no block
    assert_eq!(line.entries(), ["rd_ident", "rd_variant"]);
    assert_eq!(*line.handed.borrow(), [ENTER.to_vec(), LEAVE.to_vec()]);
    assert!(line.all_read_path());
    assert!(files(&dir).is_empty());
    // the leave frame is answered when the radio answers it
    let line = ModeLine {
        silent_enter: true,
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(enter_failure(&e, LeaveOutcome::Answered), Reason::Timeout);
    assert_eq!(line.entries(), ["rd_ident", "rd_variant"]);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_enter_answer_that_fails_its_check_or_is_unexpected_sends_one_leave_frame() {
    let dir = folder("moded-uncertain-enter");
    for (prepared, reason) in [
        (
            checksum_prepared as fn(&Identity) -> Result<Box<dyn Machine>, ProtoError>,
            Reason::Checksum,
        ),
        (unexpected_prepared, Reason::UnexpectedAnswer),
    ] {
        let line = ModeLine {
            enter_answer: b"TCNO\r\n",
            ..ModeLine::new()
        };
        let e = moded_read(moded_pack(prepared), &dir, &line, false).unwrap_err();
        assert_eq!(enter_failure(&e, LeaveOutcome::Answered), reason);
        assert_eq!(line.entries(), ["rd_ident", "rd_variant"], "{reason:?}");
        assert_eq!(line.leaves(), 1);
        assert!(line.all_read_path());
    }
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_disconnect_while_the_enter_answer_is_awaited_leaves_once() {
    let dir = folder("moded-gone-entering");
    // the link stays gone: the leave frame is handed to it once and is unsent
    let line = ModeLine {
        drop_after: Some(1),
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(e.leave(), Some(LeaveOutcome::Unsent), "{e:?}");
    assert_eq!(line.entries(), ["rd_ident"]);
    assert_eq!(*line.handed.borrow(), [ENTER.to_vec(), LEAVE.to_vec()]);
    // the link is back at once: the leave frame is sent once and answered, nothing is entered again
    let line = ModeLine {
        drop_after: Some(1),
        stays_gone: false,
        ..ModeLine::new()
    };
    let e = moded_read(moded_pack(moded_prepared), &dir, &line, false).unwrap_err();
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered), "{e:?}");
    assert_eq!(line.entries(), ["rd_ident", "rd_variant"]);
    assert_eq!(line.leaves(), 1);
    assert!(line.all_read_path());
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_announcing_wrapper_hands_every_call_on_unchanged() {
    let build = || {
        Box::new(Telling {
            repeat: Some(rigpack_proto::Repeat {
                window_ms: 20,
                pause_ms: 30,
            }),
            events: vec![rigpack_proto::events::Event {
                id: "e".to_string(),
                frame: b"event".to_vec(),
                at: 9,
            }],
            bound: Some(("image_length", 64)),
        })
    };
    let cell = super::flow::AnnouncedCell::default();
    let mut wrapped = super::flow::Announcing {
        inner: build(),
        announced: cell.clone(),
    };
    let mut plain = build();
    let same = |a: &dyn std::fmt::Debug, b: &dyn std::fmt::Debug| {
        assert_eq!(format!("{a:?}"), format!("{b:?}"));
    };
    same(&wrapped.purge(), &plain.purge());
    same(&wrapped.start(0), &plain.start(0));
    same(&wrapped.pause_before_send(), &plain.pause_before_send());
    // the repeat with its window and pause, once; then none
    same(&wrapped.take_repeat(), &plain.take_repeat());
    assert_eq!(wrapped.take_repeat(), None);
    same(&wrapped.take_events(), &plain.take_events());
    assert!(wrapped.take_events().is_empty());
    // the answer bound reaches the driver through the wrapper, once (R10.22)
    same(&wrapped.take_answer_bound(), &plain.take_answer_bound());
    assert_eq!(wrapped.take_answer_bound(), None);
    same(&wrapped.mode(), &plain.mode());
    same(&wrapped.leave_frame(), &plain.leave_frame());
    assert!(wrapped.accepts_leave_answer(LEFT));
    assert!(!wrapped.accepts_leave_answer(b"x"));
    same(&wrapped.subscriptions(), &plain.subscriptions());
    assert!(wrapped.accepts_subscription_answer("s", b"x"));
    assert!(!wrapped.accepts_subscription_answer("s", b"y"));
    assert!(!wrapped.accepts_subscription_answer("t", b"x"));
    same(&wrapped.feed(b"\x00", 1), &plain.feed(b"\x00", 1));
    same(&wrapped.tick(60_000), &plain.tick(60_000));
    same(&wrapped.disconnected(), &plain.disconnected());
    assert_eq!(wrapped.announced_size(), plain.announced_size());
    assert_eq!(cell.get(), plain.announced_size());
}

// ------------------------------------------------------------------ a declared connect step (R8.10, R8.12; schema 1.3.0)

/// The toyclone prepared hooks with the connect frame `CONNECT` (when set) and no enter or leave frame. The connect
/// answer is accepted when it is the accepting answer of the moded line.
struct ConnectingTc<const CONNECT: u8>;

/// No connect frame.
const NO_CONNECT: u8 = 0;
/// The toyclone ident request, which the read path admits (`rd_ident`).
const IDENT_CONNECT: u8 = 1;
/// A toyclone write frame, an entry of the write set only.
const WRITE_CONNECT: u8 = 2;

impl<const CONNECT: u8> PreparedHooks for ConnectingTc<CONNECT> {
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        TcPrepared.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(a, l, frame)
    }
    fn connect_frame(&self) -> Option<Vec<u8>> {
        match CONNECT {
            IDENT_CONNECT => Some(ENTER.to_vec()),
            WRITE_CONNECT => {
                use rigpack_proto::BlockHooks;
                let block = rigpack_proto::Block {
                    address: 0,
                    length: 16,
                };
                Some(rigpack_pack_toyclone::proto::TcHooks.write_frame(&block, &[0; 16]))
            }
            _ => None,
        }
    }
    fn connect_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        (frame == ENTERED).then_some(()).ok_or(AnswerError::Nak)
    }
}

/// The toyclone protocol at schema 1.3.0 with `members` merged into its prepared read.
fn connect_protocol(members: Value) -> Protocol {
    let mut v: Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
    v["schema_version"] = Value::from("1.3.0");
    v["prepared_read"]
        .as_object_mut()
        .unwrap()
        .extend(members.as_object().unwrap().clone());
    Protocol::from_value(&v).unwrap()
}

/// The declaration with the connect step `ident`.
fn with_connect() -> &'static Protocol {
    static P: OnceLock<Protocol> = OnceLock::new();
    P.get_or_init(|| connect_protocol(serde_json::json!({"connect_step": "ident"})))
}

/// The declaration without a connect step.
fn without_connect() -> &'static Protocol {
    static P: OnceLock<Protocol> = OnceLock::new();
    P.get_or_init(|| connect_protocol(serde_json::json!({})))
}

fn connecting(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    PreparedRead::read(with_connect(), ConnectingTc::<IDENT_CONNECT>).map(|m| Box::new(m) as _)
}

fn connecting_with_a_write_frame(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    PreparedRead::read(with_connect(), ConnectingTc::<WRITE_CONNECT>).map(|m| Box::new(m) as _)
}

/// A declared connect step whose hooks supply no connect frame.
fn declared_without_hook(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    PreparedRead::read(with_connect(), ConnectingTc::<NO_CONNECT>).map(|m| Box::new(m) as _)
}

/// A connect frame of the hooks whose declaration has no connect step.
fn hook_without_declaration(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    PreparedRead::read(without_connect(), ConnectingTc::<IDENT_CONNECT>).map(|m| Box::new(m) as _)
}

/// The machine failure of `e` at the connect step, with no leave outcome.
fn connect_failure(e: &DriverError) -> Reason {
    assert_eq!(e.code(), "machine-failed", "{e:?}");
    assert_eq!(e.leave(), None, "{e:?}");
    match e {
        DriverError::MachineFailed { session, failure } => {
            assert_eq!(*session, "read");
            assert_eq!(failure.step, "ident");
            failure.reason
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_hooks_and_declaration_mismatch_is_a_pack_error_before_any_line_opens() {
    for (name, machine) in [
        (
            "declared",
            declared_without_hook as fn(&Identity) -> Result<Box<dyn Machine>, ProtoError>,
        ),
        ("hooked", hook_without_declaration),
    ] {
        let e = match machine(&tc1a()) {
            Err(e) => e,
            Ok(_) => panic!("{name}: the machine is built"),
        };
        assert!(e.to_string().contains("connect_step"), "{name}: {e}");
        for live in [false, true] {
            let dir = folder(&format!("connect-mismatch-{name}-{live}"));
            let line = Line::new(FakeRadio::new(held()));
            let mut pack = tc_read_only();
            pack.prepared = machine;
            for mode in [ReadMode::Prepared, ReadMode::PreparedAnnounced] {
                let options = DriverOptions {
                    live,
                    ..options(&dir)
                };
                let core =
                    super::step::Core::new(super::flow::read(pack, options, tc1a(), None, mode));
                let mut opener = line.clone();
                let e = super::session::pump(
                    core,
                    &mut super::session::StreamLines(&mut Streams(&mut opener)),
                    &mut line.clone(),
                )
                .unwrap_err();
                assert_eq!(e.code(), "pack", "{name} {live} {mode:?}: {e:?}");
                assert_eq!(e.leave(), None, "{name} {live} {mode:?}");
            }
            assert_eq!(line.opens.get(), 0, "{name} {live}: no line opens");
            assert!(line.entries().is_empty(), "{name} {live}: no frame");
            assert!(files(&dir).is_empty(), "{name} {live}: no backup");
            fs::remove_dir_all(&dir).unwrap();
        }
    }
}

#[test]
fn an_accepted_connect_answer_comes_first_and_the_read_saves_the_image() {
    let dir = folder("connect-ok");
    let line = ModeLine::new();
    let r = moded_read(moded_pack(connecting), &dir, &line, false).unwrap();
    assert_eq!(r.image, held());
    let entries = line.entries();
    assert_eq!(&entries[..2], ["rd_ident", "rd_prepare"]);
    assert_eq!(entries.len(), 2 + block_count());
    assert_eq!(entries.iter().filter(|e| *e == "rd_ident").count(), 1);
    assert_eq!(line.leaves(), 0);
    assert!(line.all_read_path());
    assert_eq!(files(&dir).len(), 2, "the image and its sidecar");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_refused_or_lost_connect_answer_sends_one_frame_and_no_leave() {
    let dir = folder("connect-failed");
    for (line, reason) in [
        (
            ModeLine {
                enter_answer: b"TCNO\r\n",
                ..ModeLine::new()
            },
            Reason::Nak,
        ),
        (
            ModeLine {
                silent_enter: true,
                ..ModeLine::new()
            },
            Reason::Timeout,
        ),
    ] {
        let e = moded_read(moded_pack(connecting), &dir, &line, false).unwrap_err();
        assert_eq!(connect_failure(&e), reason);
        assert_eq!(line.entries(), ["rd_ident"], "{reason:?}");
        assert_eq!(*line.handed.borrow(), [ENTER.to_vec()], "{reason:?}");
        assert_eq!(line.leaves(), 0);
        assert!(line.all_read_path());
        assert!(files(&dir).is_empty(), "{reason:?}: no backup");
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_disconnect_or_an_interrupt_while_the_connect_answer_is_awaited_sends_no_further_frame() {
    let dir = folder("connect-gone");
    for stays_gone in [true, false] {
        let line = ModeLine {
            drop_after: Some(1),
            stays_gone,
            ..ModeLine::new()
        };
        let e = moded_read(moded_pack(connecting), &dir, &line, false).unwrap_err();
        assert_eq!(e.leave(), None, "{stays_gone}: {e:?}");
        assert_eq!(*line.handed.borrow(), [ENTER.to_vec()], "{stays_gone}");
        assert!(files(&dir).is_empty());
    }
    let line = ModeLine {
        silent_enter: true,
        ..ModeLine::new()
    };
    let mut pack = moded_pack(connecting);
    pack.interruptible = true;
    let e = moded_read(pack, &dir, &line, true).unwrap_err();
    assert_eq!(e.leave(), None, "{e:?}");
    assert_eq!(*line.handed.borrow(), [ENTER.to_vec()]);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_connect_frame_outside_the_read_allowlist_is_refused_by_the_gate_and_never_sent() {
    let dir = folder("connect-gate");
    let line = ModeLine::new();
    let e = moded_read(
        moded_pack(connecting_with_a_write_frame),
        &dir,
        &line,
        false,
    )
    .unwrap_err();
    assert_eq!(e.code(), "gate-refused", "{e:?}");
    assert_eq!(e.leave(), None, "{e:?}");
    assert!(line.handed.borrow().is_empty(), "no bytes reach the line");
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

/// The toyclone prepared hooks with the connect frame and the enter and leave frames of [`ModedTc`].
struct ConnectingModedTc;

impl PreparedHooks for ConnectingModedTc {
    fn prepare_frame(&self) -> Vec<u8> {
        ModedTc.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        ModedTc.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        ModedTc.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        ModedTc.block_answer(a, l, frame)
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        ModedTc.enter_frame()
    }
    fn enter_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        ModedTc.enter_answer(frame)
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        ModedTc.leave_frame()
    }
    fn leave_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        ModedTc.leave_answer(frame)
    }
    fn connect_frame(&self) -> Option<Vec<u8>> {
        Some(ENTER.to_vec())
    }
    fn connect_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        (frame == ENTERED).then_some(()).ok_or(AnswerError::Nak)
    }
}

/// A declared connect step, then the declared enter step `ident` and leave step `variant`.
fn connecting_moded(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    static P: OnceLock<Protocol> = OnceLock::new();
    let p = P.get_or_init(|| {
        connect_protocol(serde_json::json!({
            "connect_step": "ident",
            "enter_step": "ident",
            "leave_step": "variant"
        }))
    });
    PreparedRead::read(p, ConnectingModedTc).map(|m| Box::new(m) as _)
}

#[test]
fn an_interrupt_before_a_late_connect_answer_sends_only_the_connect_frame() {
    // the handle is raised from the start; the connect answer comes after it, and the run ends at the progress point
    // after that answer, with or without an enter step
    for (name, machine) in [
        (
            "plain",
            connecting as fn(&Identity) -> Result<Box<dyn Machine>, ProtoError>,
        ),
        ("moded", connecting_moded),
    ] {
        let dir = folder(&format!("connect-late-{name}"));
        let line = ModeLine::new();
        let mut pack = moded_pack(machine);
        pack.interruptible = true;
        let e = moded_read(pack, &dir, &line, true).unwrap_err();
        assert_eq!(e.code(), "interrupted", "{name}: {e:?}");
        assert_eq!(e.leave(), None, "{name}: {e:?}");
        assert_eq!(*line.handed.borrow(), [ENTER.to_vec()], "{name}");
        assert_eq!(line.entries(), ["rd_ident"], "{name}");
        assert!(line.all_read_path());
        assert!(files(&dir).is_empty(), "{name}: no backup");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn the_connect_answer_is_a_progress_point_and_a_run_without_interrupt_keeps_the_order() {
    // a connect step adds one progress point, before the enter or prepare frame
    for (name, machine, head) in [
        (
            "plain",
            connecting as fn(&Identity) -> Result<Box<dyn Machine>, ProtoError>,
            &["rd_ident", "rd_prepare"][..],
        ),
        (
            "moded",
            connecting_moded,
            &["rd_ident", "rd_ident", "rd_prepare"][..],
        ),
    ] {
        let dir = folder(&format!("connect-order-{name}"));
        let points = 2 + block_count();
        let line = ModeLine::new();
        let (r, seen) = moded_read_raised_at(machine, &dir, &line, points);
        assert_eq!(r.unwrap().image, held(), "{name}");
        assert_eq!(seen, points, "{name}");
        let entries = line.entries();
        assert_eq!(&entries[..head.len()], head, "{name}");
        let blocks = &entries[head.len()..head.len() + block_count()];
        assert!(blocks.iter().all(|e| e == "rd_block"), "{name}");
        let tail: &[&str] = if name == "moded" {
            &["rd_variant"]
        } else {
            &[]
        };
        assert_eq!(&entries[head.len() + block_count()..], tail, "{name}");
        fs::remove_dir_all(&dir).unwrap();
        // the handle raised at the first point, the connect answer: only the connect frame went out
        let dir = folder(&format!("connect-first-point-{name}"));
        let line = ModeLine::new();
        let (r, seen) = moded_read_raised_at(machine, &dir, &line, 0);
        assert_eq!(r.unwrap_err().code(), "interrupted", "{name}");
        assert_eq!(seen, 1, "{name}");
        assert_eq!(*line.handed.borrow(), [ENTER.to_vec()], "{name}");
        assert!(files(&dir).is_empty(), "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

/// Hooks that give the connect frame at the first call (the build) and none afterwards (the run).
struct FickleTc {
    calls: Cell<usize>,
}

impl PreparedHooks for FickleTc {
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        TcPrepared.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(a, l, frame)
    }
    fn connect_frame(&self) -> Option<Vec<u8>> {
        let n = self.calls.get();
        self.calls.set(n + 1);
        (n == 0).then(|| ENTER.to_vec())
    }
    fn connect_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        (frame == ENTERED).then_some(()).ok_or(AnswerError::Nak)
    }
}

fn fickle(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    let hooks = FickleTc {
        calls: Cell::new(0),
    };
    PreparedRead::read(with_connect(), hooks).map(|m| Box::new(m) as _)
}

#[test]
fn a_connect_hook_that_vanishes_after_the_build_is_a_pack_error_before_any_frame() {
    let dir = folder("connect-fickle");
    let line = ModeLine::new();
    let e = moded_read(moded_pack(fickle), &dir, &line, false).unwrap_err();
    assert_eq!(e.code(), "pack", "{e:?}");
    assert_eq!(e.leave(), None, "{e:?}");
    match &e {
        DriverError::Pack(ProtoError::Spec { step, .. }) => {
            assert_eq!(step, rigpack_proto::prepared_read::REGION)
        }
        other => panic!("{other:?}"),
    }
    assert!(e.to_string().contains("prepared_read"), "{e}");
    assert!(line.handed.borrow().is_empty(), "no frame reaches the link");
    assert_eq!(line.leaves(), 0);
    assert!(files(&dir).is_empty(), "no backup");
    fs::remove_dir_all(&dir).unwrap();
}

/// A declared connect step `ident` after a discard window of `discard_ms`.
fn discarding(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    static P: OnceLock<Protocol> = OnceLock::new();
    let p = P.get_or_init(|| {
        connect_protocol(serde_json::json!({"connect_step": "ident", "discard_ms": DISCARD_MS}))
    });
    PreparedRead::read(p, ConnectingTc::<IDENT_CONNECT>).map(|m| Box::new(m) as _)
}

const DISCARD_MS: Millis = 50;

#[test]
fn the_discard_window_ends_on_time_under_a_continuous_stream() {
    let dir = folder("connect-chatter");
    // a quiet line: the window waits its full length
    let quiet = ModeLine::new();
    let r = moded_read(moded_pack(discarding), &dir, &quiet, false).unwrap();
    assert_eq!(r.image, held());
    let quiet_at = quiet.sent_at.borrow()[0];
    assert!(quiet_at >= DISCARD_MS, "{quiet_at}");
    fs::remove_dir_all(&dir).unwrap();
    // a line that never pauses: the window still ends after `discard_ms`, and the connect frame is the first frame
    let dir = folder("connect-chatter");
    let line = ModeLine {
        chatter: true,
        ..ModeLine::new()
    };
    let r = moded_read(moded_pack(discarding), &dir, &line, false).unwrap();
    assert_eq!(r.image, held());
    assert!(
        line.chattered.get() as u64 >= DISCARD_MS - 1,
        "the stream ran through the window: {}",
        line.chattered.get()
    );
    let at = line.sent_at.borrow()[0];
    assert!(
        at <= quiet_at,
        "the first frame at {at}, the quiet line at {quiet_at}"
    );
    assert_eq!(line.entries()[0], "rd_ident");
    assert!(line.all_read_path());
    fs::remove_dir_all(&dir).unwrap();
}
