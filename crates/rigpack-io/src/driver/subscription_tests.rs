//! The subscriptions of a read run (ADR 0040 WP-E2; SPEC G3, R10): only the own session of a read run subscribes after
//! the mode was entered and cancels before leave, behind the protocol's read-only subscription opt-in; every failed
//! subscribe or cancel frame is only a warning.
//!
//! The pack of these tests is toypacket with a made-up extended protocol (`subscription_tests.json`: the pack's own
//! protocol at 1.2.0 with two made-up subscriptions of its two declared events, their made-up one-byte layouts and
//! steps, read entries and the opt-in; the first test checks that it is exactly that). Every machine of the pack is
//! wrapped so that it offers the made-up subscribe and cancel frames: only a read session may send them. The pack's
//! own protocol, its fixtures and the conformance tree are unchanged.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Fault, Reply, Who};
use rigpack_pack_toypacket::proto::{cmd, message, mode, LOCKED_FIRMWARE, LOCK_PHRASE};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, Failure, Gate, GatePack, GatePath, GatedFrame,
    GeneratedValues, Identity, LeaveFrame, Machine, Millis, Mode, OperatorSlot, OperatorValues,
    Outcome, ProtoError, PurgeDecl, Readback, Reason, Refinement, Refusal, Repeat, RequestWrite,
    Resolver, Restore, Session, StepFrame, SubscriptionFrames,
};
use rigpack_spec::Region;
use serde_json::{json, Value};

use super::exchange::Held;
use super::step::{Core, Event, Output, Step};
use super::{flow, Clock, Driver, Interrupt, PackFns, SessionEnd};
use crate::error::{
    DriverError, IoError, LeaveOutcome, RadioEvent, SubscriptionFrameKind, SubscriptionOutcome,
};
use crate::transport::{Control, PacketOpener, PacketTransport};
use crate::{DriverOptions, ReadImage};

// ------------------------------------------------------------------ the made-up pack

const SUB_ALERT: u8 = 0x71;
const UNSUB_ALERT: u8 = 0x72;
const SUB_NOTE: u8 = 0x73;
const UNSUB_NOTE: u8 = 0x74;
/// A made-up frame no read entry admits.
const STRAY: u8 = 0x75;
const SUB_STEP: &str = "tp_sub_step";
const UNSUB_STEP: &str = "tp_unsub_step";
const WAIT: Millis = 500;
/// The made-up answer the pack accepts after a subscribe or cancel frame.
const ACK: [u8; 2] = [0x06, 0x06];
/// A made-up answer it does not accept.
const REFUSE: [u8; 2] = [0x15, 0x15];

/// toypacket behind the made-up extended protocol.
struct TpSubs;

impl GatePack for TpSubs {
    const ID: &'static str = TpGate::ID;
    const PROTOCOL: &'static str = include_str!("subscription_tests.json");
    const REFINEMENTS: &'static [Refinement] = TpGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TpGate::RESOLVERS;
}

thread_local! {
    /// Every machine of this thread sets one made-up event aside.
    static NOISY: Cell<bool> = const { Cell::new(false) };
    /// The second subscribe frame is one no entry admits.
    static STRAY_SUBSCRIBE: Cell<bool> = const { Cell::new(false) };
    /// Every machine of this thread reports its mode entered (the side-read machines of toypacket have no mode).
    static ENTERED: Cell<bool> = const { Cell::new(false) };
    /// Every machine of this thread reports its mode entering (R10.23).
    static ENTERING: Cell<bool> = const { Cell::new(false) };
    /// The first cancel frame is one no entry admits.
    static STRAY_CANCEL: Cell<bool> = const { Cell::new(false) };
}

fn step_frame(step: &str, byte: u8) -> StepFrame {
    StepFrame {
        frame: vec![byte],
        step: step.to_string(),
        timeout_ms: WAIT,
    }
}

/// The made-up subscribe and cancel frames, in declaration order.
fn offered() -> Vec<SubscriptionFrames> {
    let cancel_alert = match STRAY_CANCEL.get() {
        true => STRAY,
        false => UNSUB_ALERT,
    };
    let subscribe_note = match STRAY_SUBSCRIBE.get() {
        true => STRAY,
        false => SUB_NOTE,
    };
    vec![
        SubscriptionFrames {
            event: "link_alert".to_string(),
            subscribe: step_frame(SUB_STEP, SUB_ALERT),
            cancel: step_frame(UNSUB_STEP, cancel_alert),
        },
        SubscriptionFrames {
            event: "level_note".to_string(),
            subscribe: step_frame(SUB_STEP, subscribe_note),
            cancel: step_frame(UNSUB_STEP, UNSUB_NOTE),
        },
    ]
}

/// A machine of the pack that offers the made-up subscriptions; everything else is the inner machine's.
struct Subscribed(Box<dyn Machine>);

impl Machine for Subscribed {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        self.0.start(now)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        self.0.feed(bytes, now)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        self.0.tick(now)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        self.0.disconnected()
    }
    fn purge(&self) -> Option<PurgeDecl> {
        self.0.purge()
    }
    fn pause_before_send(&mut self) -> Millis {
        self.0.pause_before_send()
    }
    fn take_repeat(&mut self) -> Option<Repeat> {
        self.0.take_repeat()
    }
    fn take_events(&mut self) -> Vec<rigpack_proto::Event> {
        let mut events = self.0.take_events();
        if NOISY.get() {
            events.push(rigpack_proto::Event {
                id: "level_note".to_string(),
                at: 1,
                frame: vec![0xAA],
            });
        }
        events
    }
    fn mode(&self) -> Mode {
        match (ENTERED.get(), ENTERING.get()) {
            (true, _) => Mode::Entered,
            (false, true) => Mode::Entering,
            (false, false) => self.0.mode(),
        }
    }
    fn leave_frame(&self) -> Option<LeaveFrame> {
        self.0.leave_frame()
    }
    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        self.0.accepts_leave_answer(bytes)
    }
    fn subscriptions(&self) -> Vec<SubscriptionFrames> {
        offered()
    }
    fn accepts_subscription_answer(&self, step: &str, bytes: &[u8]) -> bool {
        (step == SUB_STEP || step == UNSUB_STEP) && bytes == ACK
    }
}

type Built = Result<Box<dyn Machine>, ProtoError>;

fn wrap(m: Built) -> Built {
    m.map(|m| Box::new(Subscribed(m)) as Box<dyn Machine>)
}

impl DriverPack for TpSubs {
    fn identity(image: &[u8]) -> Option<Identity> {
        TpGate::identity(image)
    }
    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        TpGate::model_access(model)
    }
    fn spec() -> &'static rigpack_spec::Spec {
        <TpGate as DriverPack>::spec()
    }
    fn readback(identity: &Identity) -> Readback {
        TpGate::readback(identity)
    }
    fn generated(identity: &Identity) -> GeneratedValues {
        TpGate::generated(identity)
    }
    fn read_machine(identity: &Identity) -> Built {
        wrap(TpGate::read_machine(identity))
    }
    fn growing_machine(identity: &Identity) -> Built {
        wrap(TpGate::growing_machine(identity))
    }
    fn diagnostic_machine(region: u32) -> Built {
        wrap(TpGate::diagnostic_machine(region))
    }
    fn record_machine(id: u32, sub: u32) -> Built {
        wrap(TpGate::record_machine(id, sub))
    }
    fn diagnostic_decl() -> Option<rigpack_proto::DiagnosticDecl> {
        TpGate::diagnostic_decl()
    }
    fn record_decl() -> Option<rigpack_proto::RecordDecl> {
        TpGate::record_decl()
    }
    fn grown_identity(image: &[u8]) -> Option<Identity> {
        TpGate::grown_identity(image)
    }
    fn request_write(identity: &Identity) -> Option<RequestWrite> {
        TpGate::request_write(identity)
    }
    fn operator_slots(identity: &Identity) -> Vec<OperatorSlot> {
        TpGate::operator_slots(identity)
    }
    fn write_machine_with(
        identity: &Identity,
        image: ApprovedImage,
        values: &OperatorValues,
    ) -> Built {
        wrap(TpGate::write_machine_with(identity, image, values))
    }
    fn write_machine(identity: &Identity, image: ApprovedImage) -> Built {
        wrap(TpGate::write_machine(identity, image))
    }
    fn session(identity: &Identity) -> Session<'_> {
        TpGate::session(identity)
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TpGate::regions(identity)
    }
    fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
        TpGate::announced(frame)
    }
    fn live_get_machine(identity: &Identity, keys: &[&str]) -> Built {
        wrap(TpGate::live_get_machine(identity, keys))
    }
    fn live_set_machine(identity: &Identity, pairs: &[(&str, Value)]) -> Built {
        wrap(TpGate::live_set_machine(identity, pairs))
    }
    fn live_set_frames(
        identity: &Identity,
        pairs: &[(&str, Value)],
    ) -> Result<Vec<Vec<u8>>, ProtoError> {
        TpGate::live_set_frames(identity, pairs)
    }
    fn identify_machine() -> Built {
        wrap(TpGate::identify_machine())
    }
    fn restore(identity: &Identity) -> Option<Restore> {
        TpGate::restore(identity)
    }
    fn unlock_frame(identity: &Identity, entry: &rigpack_proto::UnlockEntry) -> Option<Vec<u8>> {
        TpGate::unlock_frame(identity, entry)
    }
    fn relock_frame(identity: &Identity, entry: &rigpack_proto::UnlockEntry) -> Option<Vec<u8>> {
        TpGate::relock_frame(identity, entry)
    }
    fn accepts_unlock_answer(entry: &rigpack_proto::UnlockEntry, answer: &[u8]) -> bool {
        TpGate::accepts_unlock_answer(entry, answer)
    }
    fn accepts_relock_answer(entry: &rigpack_proto::UnlockEntry, answer: &[u8]) -> bool {
        TpGate::accepts_relock_answer(entry, answer)
    }
}

/// The pack's own protocol, extended in the test exactly as the fixture is.
fn extended() -> Value {
    let mut v: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    v["schema_version"] = json!("1.2.0");
    let layouts = [
        ("tp_sub_alert_on", SUB_ALERT, "rd_sub_alert"),
        ("tp_sub_alert_off", UNSUB_ALERT, "rd_unsub_alert"),
        ("tp_sub_note_on", SUB_NOTE, "rd_sub_note"),
        ("tp_sub_note_off", UNSUB_NOTE, "rd_unsub_note"),
    ];
    for (key, _, _) in layouts {
        v["frame_layouts"].as_array_mut().unwrap().push(json!({
            "key": key, "kind": "binary", "fields": [{"name": "sync", "offset": 0, "width": 1}],
            "doc": "Made up. A subscribe or cancel frame of the subscription tests.",
            "evidence": "?", "source": ["capture"]}));
    }
    for key in [SUB_STEP, UNSUB_STEP] {
        v["steps"].as_array_mut().unwrap().push(json!({
            "key": key, "framing": "packet_answer", "timeout_ms": WAIT,
            "evidence": "?", "source": ["capture"]}));
    }
    v["opt_ins"].as_array_mut().unwrap().push(json!({
        "id": "tp_subs", "description": "Made up. The subscribe and cancel frames of the toy events.",
        "paths": ["read"], "evidence": "?", "source": ["capture"]}));
    for (key, byte, id) in layouts {
        v["read_allowlist"].as_array_mut().unwrap().push(json!({
            "id": id, "opt_in": "tp_subs", "doc": "Made up.",
            "match": {"kind": "structured", "layout": key, "where": [{"field": "sync", "equals": byte}]},
            "evidence": "?", "source": ["capture"]}));
    }
    v["subscriptions"] = json!([
        {"event": "link_alert",
         "subscribe": {"step": SUB_STEP, "layout": "tp_sub_alert_on"},
         "cancel": {"step": UNSUB_STEP, "layout": "tp_sub_alert_off"},
         "doc": "Made up.", "evidence": "?", "source": ["capture"]},
        {"event": "level_note",
         "subscribe": {"step": SUB_STEP, "layout": "tp_sub_note_on"},
         "cancel": {"step": UNSUB_STEP, "layout": "tp_sub_note_off"},
         "doc": "Made up.", "evidence": "?", "source": ["capture"]}]);
    v
}

// ------------------------------------------------------------------ the bench

/// A frame sent: its path, its admitting entry and its bytes.
type SentFrame = (GatePath, String, Vec<u8>);

/// The toypacket fake radio behind a packet link that answers the made-up one-byte frames itself (each with its
/// reply, [`ACK`] unless set), a virtual clock, and every send the core handed over.
#[derive(Clone)]
struct Bench {
    radio: Rc<RefCell<PacketRadio>>,
    now: Rc<Cell<Millis>>,
    opens: Rc<Cell<usize>>,
    /// Every frame handed to a link, sent or not.
    tries: Rc<RefCell<Vec<Vec<u8>>>>,
    /// The frames sent: path, admitting entry, bytes.
    sent: Rc<RefCell<Vec<SentFrame>>>,
    /// The reply to a one-byte frame (none: silence).
    replies: Rc<RefCell<BTreeMap<u8, Option<Vec<u8>>>>>,
    gone: Rc<Cell<bool>>,
    /// The one-byte frame at whose send the link drops.
    cut: Rc<Cell<Option<u8>>>,
}

impl Bench {
    fn new(radio: PacketRadio) -> Bench {
        Bench {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::default(),
            opens: Rc::default(),
            tries: Rc::default(),
            sent: Rc::default(),
            replies: Rc::default(),
            gone: Rc::default(),
            cut: Rc::default(),
        }
    }

    fn holding() -> Bench {
        Bench::new(PacketRadio::new(tp_image(), Who::Normal))
    }

    /// The fake radio locked with its made-up phrase, holding the image of the made-up locked firmware.
    fn locked(fault: Option<Fault>) -> Bench {
        let radio =
            PacketRadio::new(tp_image_on(LOCKED_FIRMWARE, 11), Who::Normal).locked(LOCK_PHRASE);
        Bench::new(match fault {
            Some(fault) => radio.with_fault(fault),
            None => radio,
        })
    }

    /// The link drops when the one-byte frame `byte` is handed to it.
    fn cut_at(self, byte: u8) -> Bench {
        self.cut.set(Some(byte));
        self
    }

    fn faulty(fault: Fault) -> Bench {
        Bench::new(PacketRadio::new(tp_image(), Who::Normal).with_fault(fault))
    }

    fn reply(self, byte: u8, reply: Option<&[u8]>) -> Bench {
        self.replies
            .borrow_mut()
            .insert(byte, reply.map(<[u8]>::to_vec));
        self
    }

    fn frames(&self) -> Vec<Vec<u8>> {
        self.sent
            .borrow()
            .iter()
            .map(|(_, _, f)| f.clone())
            .collect()
    }

    /// The frames sent, the made-up one-byte frames as their byte and the radio's frames as `0`.
    fn shape(&self) -> Vec<u8> {
        self.frames()
            .iter()
            .map(|f| match f.as_slice() {
                [b] => *b,
                _ => 0,
            })
            .collect()
    }

    /// The radio's frames sent, without the made-up ones.
    fn radio_frames(&self) -> Vec<Vec<u8>> {
        self.frames().into_iter().filter(|f| f.len() > 1).collect()
    }

    fn clock(&self) -> BenchClock {
        BenchClock(self.clone())
    }
}

struct BenchClock(Bench);

impl Clock for BenchClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.now.set(self.0.now.get() + ms);
    }
}

struct BenchLink {
    bench: Bench,
    pending: Option<Vec<u8>>,
}

impl PacketOpener for Bench {
    fn open(&mut self) -> crate::Result<Box<dyn PacketTransport>> {
        self.opens.set(self.opens.get() + 1);
        Ok(Box::new(BenchLink {
            bench: self.clone(),
            pending: None,
        }))
    }
}

impl PacketTransport for BenchLink {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        let b = self.bench.clone();
        b.tries.borrow_mut().push(frame.bytes().to_vec());
        if let (Some(cut), [byte]) = (b.cut.get(), frame.bytes()) {
            b.gone.set(b.gone.get() | (cut == *byte));
        }
        if b.gone.get() {
            return Err(IoError::Disconnected);
        }
        let (path, entry) = (frame.path(), frame.entry().to_string());
        let bytes = frame.into_send();
        self.pending = match bytes.as_slice() {
            [byte] => b
                .replies
                .borrow()
                .get(byte)
                .cloned()
                .unwrap_or(Some(ACK.to_vec())),
            _ => match b.radio.borrow_mut().handle(&bytes) {
                Reply::Packet(p) => Some(p),
                Reply::Silence => None,
                Reply::Gone => {
                    b.gone.set(true);
                    None
                }
            },
        };
        b.sent.borrow_mut().push((path, entry, bytes));
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, _max_len: usize) -> crate::Result<Vec<u8>> {
        let b = &self.bench;
        if b.gone.get() {
            return Err(IoError::Disconnected);
        }
        match self.pending.take() {
            Some(bytes) => {
                b.now.set(b.now.get() + 3);
                Ok(bytes)
            }
            None => {
                b.now.set(b.now.get() + timeout);
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, _control: Control) -> crate::Result<()> {
        Ok(())
    }

    fn reset(&mut self) -> crate::Result<()> {
        Ok(())
    }
}

/// An interrupt raised from the `n`-th question on.
struct After(usize);

impl Interrupt for After {
    fn interrupted(&mut self) -> bool {
        self.0 = self.0.saturating_sub(1);
        self.0 == 0
    }
}

// ------------------------------------------------------------------ helpers

fn tp_image() -> Vec<u8> {
    tp_image_with(11)
}

fn tp_image_with(volume: u8) -> Vec<u8> {
    tp_image_on("1.01", volume)
}

fn tp_image_on(firmware: &str, volume: u8) -> Vec<u8> {
    let doc = json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": firmware},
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
        "settings": {"pin": 7316, "volume": volume, "language": "de", "label": "Base"},
    });
    rigpack_pack_toypacket::image::encode(&rigpack_pack_toypacket::tp_codec(), &doc).unwrap()
}

fn tp_id() -> Identity {
    TpGate::identity(&tp_image()).unwrap()
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-subscriptions-{}-{name}",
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

/// A read of `P` on `b`: its result and the run's side list.
fn read_on<P: DriverPack + 'static>(
    b: &Bench,
    name: &str,
) -> (Result<ReadImage, DriverError>, Vec<RadioEvent>) {
    let dir = folder(name);
    let driver = Driver::<P>::new(options(&dir));
    let r = driver.read_packets(&tp_id(), &mut b.clone(), &mut b.clock());
    let events = driver.take_events();
    fs::remove_dir_all(&dir).unwrap();
    (r, events)
}

fn read(b: &Bench, name: &str) -> (Result<ReadImage, DriverError>, Vec<RadioEvent>) {
    read_on::<TpSubs>(b, name)
}

/// The warnings of a side list: session, event, frame, outcome.
fn warnings(
    events: &[RadioEvent],
) -> Vec<(String, String, SubscriptionFrameKind, SubscriptionOutcome)> {
    events
        .iter()
        .filter_map(|e| {
            e.warning
                .map(|w| (e.session.clone(), e.id.clone(), w.frame, w.outcome))
        })
        .collect()
}

fn warning(
    session: &str,
    event: &str,
    frame: SubscriptionFrameKind,
    outcome: SubscriptionOutcome,
) -> (String, String, SubscriptionFrameKind, SubscriptionOutcome) {
    (session.to_string(), event.to_string(), frame, outcome)
}

fn leave_frame() -> Vec<u8> {
    message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])
}

/// The shape of a subscribed read: enter, both subscribe frames, the machine's frames, both cancel frames, leave.
fn subscribed_shape(b: &Bench) {
    let shape = b.shape();
    let n = shape.len();
    assert!(n > 6, "{shape:?}");
    assert_eq!(shape[..3], [0, SUB_ALERT, SUB_NOTE], "{shape:?}");
    assert_eq!(shape[n - 3..], [UNSUB_ALERT, UNSUB_NOTE, 0], "{shape:?}");
    assert!(shape[3..n - 3].iter().all(|&s| s == 0), "{shape:?}");
    assert_eq!(b.frames()[n - 1], leave_frame());
}

fn plain_read(name: &str) -> (ReadImage, Bench) {
    let b = Bench::holding();
    let (r, events) = read_on::<TpGate>(&b, name);
    assert!(events.is_empty());
    (r.unwrap(), b)
}

// ------------------------------------------------------------------ the protocol and the gate

#[test]
fn the_fixture_is_the_toypacket_protocol_extended_in_the_test() {
    let fixture: Value = serde_json::from_str(TpSubs::PROTOCOL).unwrap();
    assert_eq!(fixture, extended());
    let p = rigpack_proto::Protocol::from_value(&fixture).unwrap();
    assert_eq!(p.subscriptions().opt_in(), Some("tp_subs"));
    assert_eq!(p.subscriptions().entries().len(), 2);
    // the pack's own protocol declares none
    let own = rigpack_proto::Protocol::from_value(&serde_json::from_str(TpGate::PROTOCOL).unwrap())
        .unwrap();
    assert_eq!(own.subscriptions().opt_in(), None);
}

#[test]
fn the_read_gate_admits_subscribe_and_cancel_frames_only_with_the_opt_in_and_the_write_gate_never()
{
    let fns = Driver::<TpSubs>::fns();
    let plain = (fns.gate)(GatePath::Read, &tp_id(), &[]).unwrap();
    let opted = (fns.subscription_gate)(&tp_id(), None).unwrap();
    for (byte, entry) in [
        (SUB_ALERT, "rd_sub_alert"),
        (UNSUB_ALERT, "rd_unsub_alert"),
        (SUB_NOTE, "rd_sub_note"),
        (UNSUB_NOTE, "rd_unsub_note"),
    ] {
        match plain.actions(vec![Action::Send(vec![byte])]) {
            Err(Refusal::OptInDisabled { entry: e, opt_in }) => {
                assert_eq!((e.as_str(), opt_in.as_str()), (entry, "tp_subs"));
            }
            other => panic!("{byte:x}: {other:?}"),
        }
        match opted.actions(vec![Action::Send(vec![byte])]).unwrap().pop() {
            Some(rigpack_proto::GatedAction::Send(f)) => assert_eq!(f.entry(), entry),
            other => panic!("{byte:x}: {other:?}"),
        }
        let write = Gate::<TpSubs>::new(
            GatePath::Write,
            &Session {
                opt_ins: &["tp_subs"],
                ..TpSubs::session(&tp_id())
            },
        )
        .unwrap();
        assert!(write.check(&[byte]).is_err(), "{byte:x}");
    }
    // a frame no entry admits stays refused
    assert!(opted.actions(vec![Action::Send(vec![STRAY])]).is_err());
}

#[test]
fn a_subscribing_read_gate_keeps_the_other_read_only_opt_in_and_other_sessions_keep_their_gate() {
    let opt_in = "tp_clock";
    let subscribing = flow::subscribing(Driver::<TpSubs>::fns());
    // with one more read-only opt-in (the privileged read of a secret view): both are enabled
    let both = flow::read_gate(&subscribing, &tp_id(), Some(opt_in)).unwrap();
    assert!(both.actions(vec![Action::Send(vec![SUB_ALERT])]).is_ok());
    let without = flow::read_gate(&Driver::<TpSubs>::fns(), &tp_id(), Some(opt_in)).unwrap();
    assert!(matches!(
        without.actions(vec![Action::Send(vec![SUB_ALERT])]),
        Err(Refusal::OptInDisabled { .. })
    ));
    // a subscribing table of a protocol without subscriptions keeps the pack's own read gate
    let own = flow::subscribing(Driver::<TpGate>::fns());
    let gate = flow::read_gate(&own, &tp_id(), None).unwrap();
    assert!(gate.actions(vec![Action::Send(vec![SUB_ALERT])]).is_err());
}

#[test]
fn the_opt_in_changes_no_decision_for_the_frames_of_a_plain_read() {
    let (_, b) = plain_read("decisions");
    let fns = Driver::<TpSubs>::fns();
    let plain = (fns.gate)(GatePath::Read, &tp_id(), &[]).unwrap();
    let opted = (fns.subscription_gate)(&tp_id(), None).unwrap();
    let entry = |g: &super::exchange::GateFn, f: &[u8]| {
        g.actions(vec![Action::Send(f.to_vec())])
            .map(|mut a| match a.pop() {
                Some(rigpack_proto::GatedAction::Send(f)) => f.entry().to_string(),
                other => panic!("{other:?}"),
            })
            .map_err(|r| r.to_string())
    };
    let frames = b.frames();
    assert!(frames.len() > 3);
    for f in frames.iter().chain([&vec![STRAY]]) {
        assert_eq!(entry(&plain, f), entry(&opted, f), "{f:x?}");
    }
}

// ------------------------------------------------------------------ a read run

#[test]
fn a_read_subscribes_after_enter_and_cancels_before_leave_and_keeps_its_image() {
    let (want, plain) = plain_read("plain");
    let b = Bench::holding();
    let (r, events) = read(&b, "subscribed");
    let r = r.unwrap();
    assert_eq!(r.image, want.image);
    assert_eq!(r.identity, want.identity);
    assert_eq!(r.sha256, want.sha256);
    subscribed_shape(&b);
    // the machine's own frames are those of the read without subscriptions
    assert_eq!(b.radio_frames(), plain.frames());
    // every frame on the read path; the subscribe and cancel frames admitted by their entries
    let sent = b.sent.borrow();
    assert!(sent.iter().all(|(p, _, _)| *p == GatePath::Read));
    let entries: Vec<&str> = sent
        .iter()
        .filter(|(_, _, f)| f.len() == 1)
        .map(|(_, e, _)| e.as_str())
        .collect();
    assert_eq!(
        entries,
        [
            "rd_sub_alert",
            "rd_sub_note",
            "rd_unsub_alert",
            "rd_unsub_note"
        ]
    );
    assert!(warnings(&events).is_empty());
    assert_eq!(b.opens.get(), 1);
}

/// REQ-2 (R10.20, ADR 0056): the status comparison of the declaration check is not part of a read. A subscribing
/// read whose `model_access` hook gives a better status than the version dictionary runs as before: same image, same
/// frames, the subscribe and cancel frames included.
#[test]
fn a_subscribing_read_with_a_better_hook_status_runs_as_before() {
    let (want, plain) = plain_read("better-plain");
    for declared in [
        (|_| rigpack_spec::ModelStatus::Unknown) as fn(&str) -> rigpack_spec::ModelStatus,
        |_| rigpack_spec::ModelStatus::Unverified,
    ] {
        let fns = PackFns {
            declared_status: declared,
            ..Driver::<TpSubs>::fns()
        };
        assert_eq!(
            (fns.model_access)(&tp_id().model).status,
            rigpack_spec::ModelStatus::Verified
        );
        let dir = folder("better-subscribed");
        let b = Bench::holding();
        let r = super::read_packets(
            &fns,
            &options(&dir),
            &tp_id(),
            &mut b.clone(),
            &mut b.clock(),
        );
        fs::remove_dir_all(&dir).unwrap();
        let r = r.unwrap();
        assert_eq!(
            (r.image, r.sha256),
            (want.image.clone(), want.sha256.clone())
        );
        subscribed_shape(&b);
        assert_eq!(b.radio_frames(), plain.frames());
    }
}

#[test]
fn a_read_of_a_protocol_without_subscriptions_sends_the_same_frames_as_before() {
    let (_, first) = plain_read("same-1");
    let (_, second) = plain_read("same-2");
    assert_eq!(first.frames(), second.frames());
    assert!(first.frames().iter().all(|f| f.len() > 1));
}

#[test]
fn a_refused_subscribe_frame_is_a_warning_and_its_cancel_frame_is_still_sent() {
    let (want, _) = plain_read("refused-sub-plain");
    let b = Bench::holding().reply(SUB_ALERT, Some(&REFUSE));
    let (r, events) = read(&b, "refused-sub");
    assert_eq!(r.unwrap().image, want.image);
    subscribed_shape(&b);
    assert_eq!(
        warnings(&events),
        [warning(
            "read",
            "link_alert",
            SubscriptionFrameKind::Subscribe,
            SubscriptionOutcome::Refused
        )]
    );
}

#[test]
fn an_unanswered_subscribe_frame_ends_nothing_once_its_wait_has_passed() {
    let b = Bench::holding().reply(SUB_NOTE, None);
    let (r, events) = read(&b, "silent-sub");
    r.unwrap();
    subscribed_shape(&b);
    assert!(b.now.get() >= WAIT);
    assert_eq!(
        warnings(&events),
        [warning(
            "read",
            "level_note",
            SubscriptionFrameKind::Subscribe,
            SubscriptionOutcome::Unanswered
        )]
    );
}

#[test]
fn a_failed_cancel_frame_is_a_warning_and_the_read_keeps_its_result() {
    let (want, _) = plain_read("cancel-plain");
    for (reply, outcome) in [
        (None, SubscriptionOutcome::Unanswered),
        (Some(&REFUSE[..]), SubscriptionOutcome::Refused),
    ] {
        let b = Bench::holding().reply(UNSUB_ALERT, reply);
        let (r, events) = read(&b, "cancel");
        assert_eq!(r.unwrap().image, want.image);
        subscribed_shape(&b);
        assert_eq!(
            warnings(&events),
            [warning(
                "read",
                "link_alert",
                SubscriptionFrameKind::Cancel,
                outcome
            )]
        );
    }
}

#[test]
fn the_report_json_carries_the_warnings_in_order_and_none_without_them() {
    let b = Bench::holding()
        .reply(SUB_ALERT, None)
        .reply(UNSUB_NOTE, Some(&REFUSE));
    let (r, events) = read(&b, "json");
    let r = r.unwrap();
    let v = crate::report::read_json(&r, &events);
    assert_eq!(
        v["subscription_warnings"],
        json!([
            {"session": "read", "event": "link_alert", "frame": "subscribe", "outcome": "unanswered"},
            {"session": "read", "event": "level_note", "frame": "cancel", "outcome": "refused"},
        ])
    );
    assert_eq!(v["events"], json!([]));
    let (plain, _) = plain_read("json-plain");
    assert!(crate::report::read_json(&plain, &[])
        .get("subscription_warnings")
        .is_none());
}

#[test]
fn a_subscribe_frame_the_gate_refuses_is_not_sent_and_gets_no_cancel_frame() {
    STRAY_SUBSCRIBE.set(true);
    let b = Bench::holding();
    let (r, events) = read(&b, "stray-sub");
    STRAY_SUBSCRIBE.set(false);
    r.unwrap();
    let shape = b.shape();
    let n = shape.len();
    assert_eq!(shape[..2], [0, SUB_ALERT]);
    assert_eq!(shape[n - 2..], [UNSUB_ALERT, 0]);
    assert!(!shape.contains(&STRAY));
    assert!(b.tries.borrow().iter().all(|f| f != &[STRAY]));
    assert_eq!(
        warnings(&events),
        [warning(
            "read",
            "level_note",
            SubscriptionFrameKind::Subscribe,
            SubscriptionOutcome::GateRefused
        )]
    );
}

#[test]
fn a_cancel_frame_the_gate_refuses_is_a_warning_and_the_leave_follows() {
    STRAY_CANCEL.set(true);
    let b = Bench::holding();
    let (r, events) = read(&b, "stray-cancel");
    STRAY_CANCEL.set(false);
    r.unwrap();
    let shape = b.shape();
    let n = shape.len();
    assert_eq!(shape[n - 2..], [UNSUB_NOTE, 0]);
    assert_eq!(
        warnings(&events),
        [warning(
            "read",
            "link_alert",
            SubscriptionFrameKind::Cancel,
            SubscriptionOutcome::GateRefused
        )]
    );
}

#[test]
fn events_change_nothing_but_the_events_list() {
    let quiet = Bench::holding();
    let (q, quiet_events) = read(&quiet, "quiet");
    NOISY.set(true);
    let loud = Bench::holding();
    let (l, loud_events) = read(&loud, "loud");
    NOISY.set(false);
    assert_eq!(q.unwrap().image, l.unwrap().image);
    assert_eq!(quiet.frames(), loud.frames());
    assert!(quiet_events.is_empty());
    assert_eq!(loud_events.len(), 1);
    assert_eq!(
        (loud_events[0].session.as_str(), loud_events[0].id.as_str()),
        ("read", "level_note")
    );
    assert!(loud_events[0].warning.is_none());
}

/// A made-up event frame of toypacket's declared events: the packet envelope with the command word and a level byte.
fn event_frame(word: [u8; 2], level: u8) -> Vec<u8> {
    rigpack_pack_toypacket::proto::packet(&[word[0], word[1], level])
}

const ALERT: [u8; 2] = [0x7f, 0x01];
const NOTE: [u8; 2] = [0x7f, 0x02];

#[test]
fn event_frames_around_a_subscribe_or_cancel_answer_reach_the_events_list_and_change_nothing_else()
{
    let quiet = Bench::holding();
    let (q, quiet_events) = read(&quiet, "mixed-quiet");
    // an event before the answer, the answer, an event after it: on a subscribe and on a cancel frame
    let around = |before: Vec<u8>, after: Vec<u8>| [before, ACK.to_vec(), after].concat();
    let mixed = Bench::holding()
        .reply(
            SUB_ALERT,
            Some(&around(event_frame(ALERT, 1), event_frame(NOTE, 2))),
        )
        .reply(UNSUB_NOTE, Some(&around(event_frame(ALERT, 3), Vec::new())))
        .reply(UNSUB_ALERT, Some(&around(Vec::new(), event_frame(NOTE, 4))));
    let (m, mixed_events) = read(&mixed, "mixed");
    assert_eq!(q.unwrap().image, m.unwrap().image);
    // the same frames sent, no warning
    assert_eq!(quiet.frames(), mixed.frames());
    assert!(quiet_events.is_empty());
    assert!(warnings(&mixed_events).is_empty());
    // every event frame in arrival order, with its session's name
    let got: Vec<(&str, &str, &[u8])> = mixed_events
        .iter()
        .map(|e| (e.session.as_str(), e.id.as_str(), e.frame.as_slice()))
        .collect();
    let (a1, n2, a3, n4) = (
        event_frame(ALERT, 1),
        event_frame(NOTE, 2),
        event_frame(ALERT, 3),
        event_frame(NOTE, 4),
    );
    assert_eq!(
        got,
        [
            ("read", "link_alert", a1.as_slice()),
            ("read", "level_note", n2.as_slice()),
            // the cancel frames go out in declaration order: the alert's first
            ("read", "level_note", n4.as_slice()),
            ("read", "link_alert", a3.as_slice()),
        ]
    );
}

#[test]
fn an_event_frame_without_an_answer_leaves_the_outcome_of_the_frame_as_it_was() {
    // the wait ends without an accepted answer: the bytes heard are taken as the radio's refusal, as before; they
    // never reach the machine (they are kept with the session's discarded bytes), so the read is unchanged
    let quiet = Bench::holding();
    let (q, _) = read(&quiet, "event-only-quiet");
    let b = Bench::holding().reply(SUB_ALERT, Some(&event_frame(ALERT, 1)));
    let (r, events) = read(&b, "event-only");
    assert_eq!(q.unwrap().image, r.unwrap().image);
    subscribed_shape(&b);
    assert_eq!(quiet.frames(), b.frames());
    assert_eq!(
        warnings(&events),
        [warning(
            "read",
            "link_alert",
            SubscriptionFrameKind::Subscribe,
            SubscriptionOutcome::Refused
        )]
    );
}

#[test]
fn every_read_mode_and_transport_entry_subscribes() {
    let dir = folder("modes");
    let driver = Driver::<TpSubs>::new(options(&dir));
    let b = Bench::holding();
    driver
        .read_packets_with(
            &tp_id(),
            rigpack_proto::ReadMode::Plan,
            &mut b.clone(),
            &mut b.clock(),
        )
        .unwrap();
    subscribed_shape(&b);
    let b = Bench::holding();
    driver
        .read_packets_with_interruptible(
            &tp_id(),
            rigpack_proto::ReadMode::Plan,
            &mut b.clone(),
            &mut b.clock(),
            &mut After(usize::MAX),
        )
        .unwrap();
    subscribed_shape(&b);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn the_side_reads_run_on_a_subscribing_session() {
    let dir = folder("side");
    let driver = Driver::<TpSubs>::new(options(&dir));
    for record in [false, true] {
        let radio = || Bench::new(PacketRadio::new(tp_image(), Who::Normal).with_open_records());
        let (b, plain) = (radio(), radio());
        let plain_driver = Driver::<TpGate>::new(options(&dir));
        if record {
            let (id, sub) = (1, 0);
            driver
                .read_record_packets(&tp_id(), id, sub, &mut b.clone(), &mut b.clock())
                .unwrap();
            plain_driver
                .read_record_packets(&tp_id(), id, sub, &mut plain.clone(), &mut plain.clock())
                .unwrap();
        } else {
            let region = 1;
            driver
                .read_diagnostic_packets(&tp_id(), region, &mut b.clone(), &mut b.clock())
                .unwrap();
            plain_driver
                .read_diagnostic_packets(&tp_id(), region, &mut plain.clone(), &mut plain.clock())
                .unwrap();
        }
        assert_eq!(b.radio_frames(), plain.frames(), "record {record}");
        // a side-read machine that has no mode sends what it sent before
        assert_eq!(b.frames(), plain.frames(), "record {record}");
    }
    // one whose mode is entered subscribes before its first frame and cancels before it is done
    ENTERED.set(true);
    let radio = || Bench::new(PacketRadio::new(tp_image(), Who::Normal).with_open_records());
    let (b, c) = (radio(), radio());
    let diagnostic = driver.read_diagnostic_packets(&tp_id(), 1, &mut b.clone(), &mut b.clock());
    let record = driver.read_record_packets(&tp_id(), 1, 0, &mut c.clone(), &mut c.clock());
    let events = driver.take_events();
    ENTERED.set(false);
    diagnostic.unwrap();
    record.unwrap();
    assert!(warnings(&events).is_empty());
    for bench in [b, c] {
        let shape = bench.shape();
        let n = shape.len();
        assert_eq!(shape[..2], [SUB_ALERT, SUB_NOTE], "{shape:?}");
        assert_eq!(shape[n - 2..], [UNSUB_ALERT, UNSUB_NOTE], "{shape:?}");
        assert!(shape[2..n - 2].iter().all(|&s| s == 0), "{shape:?}");
        let sent = bench.sent.borrow();
        assert!(sent.iter().all(|(p, _, _)| *p == GatePath::Read));
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_side_read_hands_its_subscription_warnings_to_the_driver_and_keeps_its_result() {
    let dir = folder("side-warn");
    let driver = Driver::<TpSubs>::new(options(&dir));
    let radio = || {
        Bench::new(PacketRadio::new(tp_image(), Who::Normal).with_open_records())
            .reply(UNSUB_NOTE, None)
    };
    let (b, c) = (radio(), radio());
    ENTERED.set(true);
    let diagnostic = driver.read_diagnostic_packets(&tp_id(), 1, &mut b.clone(), &mut b.clock());
    let diagnostic_events = driver.take_events();
    let record = driver.read_record_packets(&tp_id(), 1, 0, &mut c.clone(), &mut c.clock());
    let record_events = driver.take_events();
    ENTERED.set(false);
    diagnostic.unwrap();
    record.unwrap();
    for (session, events) in [("diagnostic", diagnostic_events), ("record", record_events)] {
        assert_eq!(
            warnings(&events),
            [warning(
                session,
                "level_note",
                SubscriptionFrameKind::Cancel,
                SubscriptionOutcome::Unanswered
            )]
        );
    }
    // each such run replaces the list of the last one
    assert!(driver.take_events().is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ failures

#[test]
fn a_nak_mid_read_cancels_before_the_leave_and_keeps_its_code() {
    let plain = Bench::new(PacketRadio::new(tp_image(), Who::Normal).with_fault(Fault::Nak(3)));
    let (p, _) = read_on::<TpGate>(&plain, "nak-plain");
    let p = p.unwrap_err();
    let b = Bench::faulty(Fault::Nak(3));
    let (r, events) = read(&b, "nak");
    let e = r.unwrap_err();
    assert_eq!(e.code(), p.code());
    assert_eq!(e.leave(), p.leave());
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered));
    subscribed_shape(&b);
    assert_eq!(b.radio_frames(), plain.frames());
    assert!(warnings(&events).is_empty());
    // with an unanswered cancel frame the error, its code and the leave outcome stay
    let b = Bench::faulty(Fault::Nak(3)).reply(UNSUB_NOTE, None);
    let (r, events) = read(&b, "nak-silent-cancel");
    let e = r.unwrap_err();
    assert_eq!(e.code(), p.code());
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered));
    subscribed_shape(&b);
    assert_eq!(
        warnings(&events),
        [warning(
            "read",
            "level_note",
            SubscriptionFrameKind::Cancel,
            SubscriptionOutcome::Unanswered
        )]
    );
    let v = crate::report::run_error_json(&e, &events);
    assert_eq!(v["subscription_warnings"][0]["frame"], "cancel");
}

#[test]
fn a_refused_enter_sends_no_subscribe_and_no_cancel_frame() {
    let b = Bench::faulty(Fault::Nak(0));
    let (r, events) = read(&b, "enter-refused");
    r.unwrap_err();
    assert!(b.frames().iter().all(|f| f.len() > 1), "{:?}", b.shape());
    assert!(warnings(&events).is_empty());
}

#[test]
fn an_interrupt_mid_read_cancels_once_and_leaves_once() {
    let dir = folder("interrupt");
    let driver = Driver::<TpSubs>::new(options(&dir));
    let b = Bench::holding();
    let e = driver
        .read_packets_with_interruptible(
            &tp_id(),
            rigpack_proto::ReadMode::Plan,
            &mut b.clone(),
            &mut b.clock(),
            &mut After(2),
        )
        .unwrap_err();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(e.code(), "interrupted");
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered));
    subscribed_shape(&b);
    let shape = b.shape();
    assert_eq!(shape.iter().filter(|&&s| s == UNSUB_ALERT).count(), 1);
    assert_eq!(shape.iter().filter(|&&s| s == UNSUB_NOTE).count(), 1);
    assert_eq!(
        b.frames().iter().filter(|f| **f == leave_frame()).count(),
        1
    );
}

#[test]
fn a_disconnect_mid_read_hands_each_cancel_frame_and_the_leave_frame_once_to_the_same_link() {
    let plain = Bench::faulty(Fault::Disconnect(3));
    let (p, _) = read_on::<TpGate>(&plain, "gone-plain");
    let p = p.unwrap_err();
    let b = Bench::faulty(Fault::Disconnect(3));
    let (r, events) = read(&b, "gone");
    let e = r.unwrap_err();
    assert_eq!(e.code(), p.code());
    assert_eq!(e.leave(), Some(LeaveOutcome::Unsent));
    assert_eq!(e.leave(), p.leave());
    assert_eq!(b.opens.get(), 1);
    let tries = b.tries.borrow();
    let n = tries.len();
    assert_eq!(
        tries[n - 3..],
        [vec![UNSUB_ALERT], vec![UNSUB_NOTE], leave_frame()]
    );
    assert_eq!(
        warnings(&events),
        [
            warning(
                "read",
                "link_alert",
                SubscriptionFrameKind::Cancel,
                SubscriptionOutcome::Unsent
            ),
            warning(
                "read",
                "level_note",
                SubscriptionFrameKind::Cancel,
                SubscriptionOutcome::Unsent
            ),
        ]
    );
}

#[test]
fn a_failure_while_the_machine_leaves_gets_no_cancel_frame_from_the_core() {
    let (_, plain) = plain_read("leaving-plain");
    let last = plain.frames().len() - 1;
    let b = Bench::faulty(Fault::Nak(last));
    let (r, _) = read(&b, "leaving");
    r.unwrap_err();
    subscribed_shape(&b);
    let shape = b.shape();
    assert_eq!(shape.iter().filter(|&&s| s == UNSUB_ALERT).count(), 1);
    assert_eq!(
        b.frames().iter().filter(|f| **f == leave_frame()).count(),
        1
    );
}

// ------------------------------------------------------------------ the nesting with the unlock and the re-lock

/// A read of the locked identity on `b` with the made-up secret: its result and the entries of the frames sent.
fn unlocked_read(b: &Bench, name: &str) -> (Result<ReadImage, DriverError>, Vec<String>) {
    let dir = folder(name);
    let driver =
        Driver::<TpSubs>::new(options(&dir)).with_secret(rigpack_proto::SecretValue::new("ok"));
    let identity = TpGate::identity(&tp_image_on(LOCKED_FIRMWARE, 11)).unwrap();
    let r = driver.read_packets(&identity, &mut b.clone(), &mut b.clock());
    fs::remove_dir_all(&dir).unwrap();
    let entries = b.sent.borrow().iter().map(|(_, e, _)| e.clone()).collect();
    (r, entries)
}

fn position(entries: &[String], entry: &str) -> usize {
    entries
        .iter()
        .position(|e| e == entry)
        .unwrap_or_else(|| panic!("{entry}: {entries:?}"))
}

#[test]
fn an_unlocked_read_nests_unlock_subscribe_data_cancel_relock_and_leave() {
    let b = Bench::locked(None);
    let (r, entries) = unlocked_read(&b, "nested");
    r.unwrap();
    // the unlock comes before every subscribe frame
    assert_eq!(entries[0], "cr_unlock", "{entries:?}");
    assert!(position(&entries, "rd_sub_alert") > 0);
    // the cancel frames come before the re-lock, the re-lock before the leave frame
    let n = entries.len();
    assert_eq!(
        entries[n - 4..],
        ["rd_unsub_alert", "rd_unsub_note", "cr_relock", "rd_leave"],
        "{entries:?}"
    );
    for (entry, count) in [
        ("cr_unlock", 1),
        ("cr_relock", 1),
        ("rd_sub_alert", 1),
        ("rd_unsub_note", 1),
    ] {
        assert_eq!(
            entries.iter().filter(|e| *e == entry).count(),
            count,
            "{entry}: {entries:?}"
        );
    }
    assert_eq!(b.radio.borrow().relocks(), 1);
    assert!(b.sent.borrow().iter().all(|(p, _, _)| *p == GatePath::Read));
}

#[test]
fn an_unlocked_read_that_fails_cancels_then_relocks_then_leaves() {
    let b = Bench::locked(Some(Fault::Nak(4)));
    let (r, entries) = unlocked_read(&b, "nested-failed");
    let e = r.unwrap_err();
    assert!(
        e.code() != "unlock-refused" && e.code() != "relock-failed",
        "{e:?}"
    );
    assert_eq!(entries[0], "cr_unlock", "{entries:?}");
    let n = entries.len();
    assert_eq!(
        entries[n - 4..],
        ["rd_unsub_alert", "rd_unsub_note", "cr_relock", "rd_leave"],
        "{entries:?}"
    );
    assert_eq!(entries.iter().filter(|e| *e == "cr_relock").count(), 1);
}

#[test]
fn a_disconnect_while_cancelling_sends_no_relock() {
    // before the machine's own leave frame, which its held batch still holds unsent: the session ends at the cut with
    // no re-lock, and the leave frame is handed once to the same link (R10.19)
    let b = Bench::locked(None).cut_at(UNSUB_ALERT);
    let (r, entries) = unlocked_read(&b, "nested-cut");
    let error = r.unwrap_err();
    assert!(error.leave().is_some(), "{error:?}");
    assert_eq!(entries[0], "cr_unlock", "{entries:?}");
    assert!(!entries.iter().any(|e| e == "cr_relock"), "{entries:?}");
    {
        let tries = b.tries.borrow();
        let n = tries.len();
        assert_eq!(tries[n - 2..], [vec![UNSUB_ALERT], leave_frame()]);
        assert_eq!(tries.iter().filter(|t| **t == leave_frame()).count(), 1);
    }
    assert_eq!(b.opens.get(), 1);
    assert_eq!(b.radio.borrow().relocks(), 0);
    // before the core's leave after a failure: the rest of the cancel frames and the leave frame are each handed
    // once to the same link, and no re-lock frame is among them
    let b = Bench::locked(Some(Fault::Nak(4))).cut_at(UNSUB_ALERT);
    let (r, entries) = unlocked_read(&b, "nested-failed-cut");
    r.unwrap_err();
    assert!(!entries.iter().any(|e| e == "cr_relock"), "{entries:?}");
    let tries = b.tries.borrow();
    let n = tries.len();
    assert_eq!(
        tries[n - 3..],
        [vec![UNSUB_ALERT], vec![UNSUB_NOTE], leave_frame()]
    );
    assert_eq!(b.opens.get(), 1);
    assert_eq!(b.radio.borrow().relocks(), 0);
}

// ------------------------------------------------------------------ the runs that never subscribe

#[test]
fn identify_write_and_restore_send_no_subscribe_or_cancel_frame() {
    let dir = folder("never");
    let live = DriverOptions {
        live: true,
        ..options(&dir)
    };
    let edited = tp_image_with(12);
    // identify
    let (s, p) = (Bench::holding(), Bench::holding());
    let a = Driver::<TpSubs>::new(live.clone()).identify_packets(&mut s.clone(), &mut s.clock());
    let b = Driver::<TpGate>::new(live.clone()).identify_packets(&mut p.clone(), &mut p.clock());
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(s.frames(), p.frames());
    // a live write with its backup and read-back
    let (s, p) = (Bench::holding(), Bench::holding());
    let a = Driver::<TpSubs>::new(live.clone()).write_packets(
        edited.clone(),
        &mut s.clone(),
        &mut s.clock(),
    );
    let b = Driver::<TpGate>::new(live.clone()).write_packets(
        edited.clone(),
        &mut p.clone(),
        &mut p.clock(),
    );
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(s.frames(), p.frames());
    assert!(s.frames().iter().all(|f| f.len() > 1));
    // a restore
    let (s, p) = (Bench::holding(), Bench::holding());
    let a = Driver::<TpSubs>::new(live.clone()).restore_packets(
        &edited,
        &[],
        &mut s.clone(),
        &mut s.clock(),
        &mut After(usize::MAX),
    );
    let b = Driver::<TpGate>::new(live).restore_packets(
        &edited,
        &[],
        &mut p.clone(),
        &mut p.clock(),
        &mut After(usize::MAX),
    );
    assert_eq!(a.map_err(|e| e.to_string()), b.map_err(|e| e.to_string()));
    assert_eq!(s.frames(), p.frames());
    assert!(s.frames().iter().all(|f| f.len() > 1));
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ the session core, step by step

/// A machine that is entered once started, sends the ident frame, and answers the first bytes as it is told.
struct Script {
    mode: Mode,
    fed: Vec<Action>,
    leave: bool,
}

fn ident() -> Vec<u8> {
    message(cmd::IDENT, mode::NORMAL, 0, 0, &[])
}

impl Machine for Script {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        self.mode = Mode::Entered;
        vec![Action::Send(ident()), Action::Wait(now + 100)]
    }
    fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
        std::mem::take(&mut self.fed)
    }
    fn tick(&mut self, _now: Millis) -> Vec<Action> {
        vec![Action::Failed(nak())]
    }
    fn disconnected(&mut self) -> Vec<Action> {
        vec![Action::Failed(nak())]
    }
    fn mode(&self) -> Mode {
        self.mode
    }
    fn leave_frame(&self) -> Option<LeaveFrame> {
        self.leave.then(|| LeaveFrame {
            frame: leave_frame(),
            step: "leave".to_string(),
            timeout_ms: 300,
        })
    }
    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        bytes == b"ok"
    }
    fn subscriptions(&self) -> Vec<SubscriptionFrames> {
        offered()
    }
    fn accepts_subscription_answer(&self, _step: &str, bytes: &[u8]) -> bool {
        bytes == ACK
    }
}

fn nak() -> Failure {
    Failure {
        reason: Reason::Nak,
        step: "read_block".to_string(),
        address: None,
        key: None,
    }
}

fn script(fed: Vec<Action>) -> Script {
    Script {
        mode: Mode::None,
        fed,
        leave: true,
    }
}

/// The test's side of one session: the answer of each send (none: sent) and of each receive, in order.
#[derive(Default)]
struct Steps {
    now: Millis,
    sends: VecDeque<Option<IoError>>,
    receives: VecDeque<Event>,
    sent: Vec<Vec<u8>>,
}

impl Steps {
    fn answer(&mut self, step: Step) -> Event {
        match step {
            Step::Clock => Event::Tick { now: self.now },
            Step::Send { frame, .. } => match self.sends.pop_front().flatten() {
                Some(e) => Event::Failed(e),
                None => {
                    self.sent.push(frame.into_send());
                    self.now += 1;
                    Event::Sent { now: self.now }
                }
            },
            Step::Receive { deadline } => match self.receives.pop_front() {
                Some(Event::Received { bytes, now }) => {
                    self.now = now;
                    Event::Received { bytes, now }
                }
                Some(e) => e,
                None => {
                    self.now = deadline;
                    Event::Failed(IoError::Timeout)
                }
            },
            Step::Progress(_) => Event::Noted,
            other => panic!("unexpected step {other:?}"),
        }
    }
}

fn got(bytes: &[u8]) -> Event {
    Event::Received {
        bytes: bytes.to_vec(),
        now: 0,
    }
}

/// One session of `machine` on a subscribing read session of the made-up pack: its end and its side list.
fn session(
    machine: Script,
    steps: &mut Steps,
    gate_opted: bool,
) -> (Result<SessionEnd, DriverError>, Vec<RadioEvent>) {
    let pack: PackFns = flow::subscribing(Driver::<TpSubs>::fns());
    let gate = match gate_opted {
        true => (pack.subscription_gate)(&tp_id(), None).unwrap(),
        false => (pack.gate)(GatePath::Read, &tp_id(), &[]).unwrap(),
    };
    {
        let mut core = Core::new(flow::exchange(
            pack,
            "read",
            GatePath::Read,
            String::new(),
            tp_id(),
            Held::Owned(Box::new(machine)),
            gate,
            false,
            None,
        ));
        let mut output = core.start();
        loop {
            match output {
                Output::Step(step) => output = core.step(steps.answer(step)),
                Output::End(result) => return (result, core.take_events()),
            }
        }
    }
}

/// The answers of a session whose subscribe and cancel frames are acknowledged: two subscribe answers, the ident
/// answer, then `rest`.
fn acked(rest: Vec<Event>) -> Steps {
    let mut receives = vec![got(&ACK), got(&ACK), got(b"x")];
    receives.extend(rest);
    Steps {
        receives: receives.into(),
        ..Steps::default()
    }
}

fn one_byte(sent: &[Vec<u8>]) -> Vec<u8> {
    sent.iter()
        .map(|f| match f.as_slice() {
            [b] => *b,
            _ => 0,
        })
        .collect()
}

#[test]
fn a_machine_done_while_entered_gets_its_cancel_frames_before_the_end() {
    let mut steps = acked(vec![got(&ACK), got(&ACK)]);
    let (end, events) = session(
        script(vec![Action::Done(Outcome::Completed)]),
        &mut steps,
        true,
    );
    let end = end.unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Completed));
    assert_eq!(end.leave, None);
    assert_eq!(end.frames, 5);
    assert_eq!(
        one_byte(&steps.sent),
        [SUB_ALERT, SUB_NOTE, 0, UNSUB_ALERT, UNSUB_NOTE]
    );
    assert!(warnings(&events).is_empty());
}

#[test]
fn bytes_of_a_wait_without_an_accepted_answer_are_kept_and_never_fed() {
    // the alert's subscribe frame is refused; the note's is answered
    let mut steps = Steps {
        receives: vec![
            got(&REFUSE),
            Event::Received {
                bytes: Vec::new(),
                now: WAIT + 10,
            },
            got(&ACK),
            got(b"x"),
            got(&ACK),
            got(&ACK),
        ]
        .into(),
        ..Steps::default()
    };
    let (end, events) = session(
        script(vec![Action::Done(Outcome::Completed)]),
        &mut steps,
        true,
    );
    let end = end.unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Completed));
    assert_eq!(end.discarded, [REFUSE.to_vec()]);
    assert_eq!(warnings(&events).len(), 1);
}

#[test]
fn bytes_held_with_a_cancel_answer_at_the_end_of_a_session_are_kept_not_dropped() {
    // done while entered: the cancel answers carry trailing bytes that no machine takes any more
    let mut steps = acked(vec![
        got(&[ACK.as_slice(), b"e1"].concat()),
        got(&[ACK.as_slice(), b"e2"].concat()),
    ]);
    let (end, events) = session(
        script(vec![Action::Done(Outcome::Completed)]),
        &mut steps,
        true,
    );
    let end = end.unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Completed));
    // held together on the line, kept as one piece at the end
    assert_eq!(end.discarded, [b"e1e2".to_vec()]);
    assert!(warnings(&events).is_empty());
    // a failure while entered: the cancel frames, then the leave; the held bytes are kept the same way
    let mut steps = acked(vec![
        got(&[ACK.as_slice(), b"f1"].concat()),
        got(&ACK),
        got(b"ok"),
    ]);
    let (end, _) = session(script(vec![Action::Failed(nak())]), &mut steps, true);
    let end = end.unwrap();
    assert_eq!(end.outcome, Err(nak()));
    assert_eq!(end.leave, Some(LeaveOutcome::Answered));
    assert_eq!(end.discarded, [b"f1".to_vec()]);
    assert_eq!(
        one_byte(&steps.sent),
        [SUB_ALERT, SUB_NOTE, 0, UNSUB_ALERT, UNSUB_NOTE, 0]
    );
}

#[test]
fn a_session_without_the_opt_in_sends_none_and_warns_of_each_refused_subscribe_frame() {
    let mut steps = Steps {
        receives: vec![got(b"x")].into(),
        ..Steps::default()
    };
    let (end, events) = session(
        script(vec![Action::Done(Outcome::Completed)]),
        &mut steps,
        false,
    );
    assert_eq!(end.unwrap().outcome, Ok(Outcome::Completed));
    assert_eq!(steps.sent, [ident()]);
    let outcomes: Vec<_> = warnings(&events).into_iter().map(|w| (w.2, w.3)).collect();
    assert_eq!(
        outcomes,
        [
            (
                SubscriptionFrameKind::Subscribe,
                SubscriptionOutcome::GateRefused
            ),
            (
                SubscriptionFrameKind::Subscribe,
                SubscriptionOutcome::GateRefused
            ),
        ]
    );
}

#[test]
fn an_answer_in_pieces_is_heard_as_a_whole_and_a_wrong_one_is_refused_at_the_deadline() {
    let mut steps = Steps {
        receives: vec![
            got(&ACK[..1]),
            got(&ACK[1..]),
            got(&REFUSE[..1]),
            Event::Received {
                bytes: Vec::new(),
                now: WAIT + 10,
            },
            got(b"x"),
        ]
        .into(),
        ..Steps::default()
    };
    let (end, events) = session(
        script(vec![Action::Done(Outcome::Completed)]),
        &mut steps,
        true,
    );
    end.unwrap();
    let outcomes: Vec<_> = warnings(&events)
        .into_iter()
        .map(|w| (w.1, w.2, w.3))
        .collect();
    assert_eq!(
        outcomes[0],
        (
            "level_note".to_string(),
            SubscriptionFrameKind::Subscribe,
            SubscriptionOutcome::Refused
        )
    );
}

#[test]
fn a_link_fault_on_a_subscribe_frame_is_a_warning_and_the_session_goes_on() {
    let mut steps = Steps {
        sends: vec![Some(IoError::Unsupported("made up".into()))].into(),
        receives: vec![
            Event::Failed(IoError::Unsupported("made up".into())),
            got(b"x"),
        ]
        .into(),
        ..Steps::default()
    };
    let (end, events) = session(
        script(vec![Action::Done(Outcome::Completed)]),
        &mut steps,
        true,
    );
    assert_eq!(end.unwrap().outcome, Ok(Outcome::Completed));
    // the first subscribe frame was not sent: only the second one gets its cancel frame
    assert_eq!(one_byte(&steps.sent), [SUB_NOTE, 0, UNSUB_NOTE]);
    let outcomes: Vec<_> = warnings(&events).into_iter().map(|w| (w.2, w.3)).collect();
    assert_eq!(
        outcomes,
        [
            (
                SubscriptionFrameKind::Subscribe,
                SubscriptionOutcome::Unsent
            ),
            (
                SubscriptionFrameKind::Subscribe,
                SubscriptionOutcome::Unanswered
            ),
            (
                SubscriptionFrameKind::Cancel,
                SubscriptionOutcome::Unanswered
            ),
        ]
    );
}

#[test]
fn a_disconnect_while_subscribing_ends_the_session_with_cancel_frames_of_the_sent_subscribe_frames()
{
    // the first subscribe frame is sent, the link goes while its answer is awaited
    let mut steps = Steps {
        sends: vec![
            None,
            Some(IoError::Disconnected),
            Some(IoError::Disconnected),
        ]
        .into(),
        receives: vec![Event::Failed(IoError::Disconnected)].into(),
        ..Steps::default()
    };
    let (end, events) = session(script(vec![]), &mut steps, true);
    let e = end.unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(e.leave(), Some(LeaveOutcome::Unsent));
    assert_eq!(one_byte(&steps.sent), [SUB_ALERT]);
    let outcomes: Vec<_> = warnings(&events).into_iter().map(|w| (w.2, w.3)).collect();
    assert_eq!(
        outcomes,
        [
            (
                SubscriptionFrameKind::Subscribe,
                SubscriptionOutcome::Unanswered
            ),
            (SubscriptionFrameKind::Cancel, SubscriptionOutcome::Unsent),
        ]
    );
    // the send of the first subscribe frame fails with a disconnect: nothing to cancel, the leave is not sent
    let mut steps = Steps {
        sends: vec![Some(IoError::Disconnected), Some(IoError::Disconnected)].into(),
        ..Steps::default()
    };
    let (end, events) = session(script(vec![]), &mut steps, true);
    let e = end.unwrap_err();
    assert_eq!(e.leave(), Some(LeaveOutcome::Unsent));
    assert!(steps.sent.is_empty());
    let outcomes: Vec<_> = warnings(&events).into_iter().map(|w| (w.2, w.3)).collect();
    assert_eq!(
        outcomes,
        [(
            SubscriptionFrameKind::Subscribe,
            SubscriptionOutcome::Unsent
        )]
    );
}

#[test]
fn a_failure_after_the_enter_cancels_then_leaves_and_an_entered_machine_without_a_leave_frame_only_cancels(
) {
    for leave in [true, false] {
        let mut steps = acked(vec![got(&ACK), got(&ACK), got(b"ok")]);
        let mut machine = script(vec![Action::Failed(nak())]);
        machine.leave = leave;
        let (end, _) = session(machine, &mut steps, true);
        let end = end.unwrap();
        assert_eq!(end.outcome, Err(nak()));
        let mut want = vec![SUB_ALERT, SUB_NOTE, 0, UNSUB_ALERT, UNSUB_NOTE];
        match leave {
            true => {
                want.push(0);
                assert_eq!(end.leave, Some(LeaveOutcome::Answered));
            }
            false => assert_eq!(end.leave, None),
        }
        assert_eq!(one_byte(&steps.sent), want);
    }
}

#[test]
fn a_cancel_frame_after_a_rule_error_is_sent_and_the_error_keeps_its_code() {
    // the machine's answer is a frame the gate refuses: gate-refused, then the cancel frames and the leave
    let mut steps = acked(vec![
        got(&ACK),
        Event::Failed(IoError::Disconnected),
        got(b"ok"),
    ]);
    let (end, events) = session(
        script(vec![Action::Send(vec![STRAY]), Action::Wait(1000)]),
        &mut steps,
        true,
    );
    let e = end.unwrap_err();
    assert_eq!(e.code(), "gate-refused");
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered));
    assert_eq!(
        one_byte(&steps.sent),
        [SUB_ALERT, SUB_NOTE, 0, UNSUB_ALERT, UNSUB_NOTE, 0]
    );
    let outcomes: Vec<_> = warnings(&events).into_iter().map(|w| (w.2, w.3)).collect();
    assert_eq!(
        outcomes,
        [(
            SubscriptionFrameKind::Cancel,
            SubscriptionOutcome::Unanswered
        )]
    );
}

#[test]
fn a_disconnect_on_a_cancel_frame_still_hands_the_rest_and_the_leave_once_to_the_link() {
    let mut steps = acked(vec![]);
    steps.sends = vec![
        None,
        None,
        None,
        Some(IoError::Disconnected),
        Some(IoError::Disconnected),
        Some(IoError::Disconnected),
    ]
    .into();
    let (end, events) = session(script(vec![Action::Failed(nak())]), &mut steps, true);
    let end = end.unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Unsent));
    assert_eq!(one_byte(&steps.sent), [SUB_ALERT, SUB_NOTE, 0]);
    let outcomes: Vec<_> = warnings(&events).into_iter().map(|w| (w.2, w.3)).collect();
    assert_eq!(
        outcomes,
        [
            (SubscriptionFrameKind::Cancel, SubscriptionOutcome::Unsent),
            (SubscriptionFrameKind::Cancel, SubscriptionOutcome::Unsent),
        ]
    );
}

#[test]
fn an_event_that_does_not_answer_a_subscribe_or_cancel_frame_is_io_without_a_leave() {
    for at_cancel in [false, true] {
        let mut steps = match at_cancel {
            false => Steps {
                receives: vec![Event::Applied].into(),
                ..Steps::default()
            },
            true => acked(vec![Event::Applied]),
        };
        let (end, _) = session(script(vec![Action::Failed(nak())]), &mut steps, true);
        let e = end.unwrap_err();
        assert_eq!(e.code(), "io", "{at_cancel}");
        assert_eq!(e.leave(), None);
        assert!(steps.sent.iter().all(|f| *f != leave_frame()));
    }
}

#[test]
fn a_session_whose_mode_is_entering_sends_no_subscribe_or_cancel_frame() {
    // the mode is entering throughout: the radio may be in its mode, but the subscriptions wait for an entered mode
    let dir = folder("side-entering");
    let driver = Driver::<TpSubs>::new(options(&dir));
    let plain_driver = Driver::<TpGate>::new(options(&dir));
    let radio = || Bench::new(PacketRadio::new(tp_image(), Who::Normal).with_open_records());
    let (b, plain) = (radio(), radio());
    ENTERING.set(true);
    let record = driver.read_record_packets(&tp_id(), 1, 0, &mut b.clone(), &mut b.clock());
    let events = driver.take_events();
    ENTERING.set(false);
    record.unwrap();
    plain_driver
        .read_record_packets(&tp_id(), 1, 0, &mut plain.clone(), &mut plain.clock())
        .unwrap();
    assert!(warnings(&events).is_empty());
    assert_eq!(b.frames(), plain.frames());
    assert!(b.shape().iter().all(|&s| s == 0), "{:?}", b.shape());
    fs::remove_dir_all(&dir).unwrap();
}
