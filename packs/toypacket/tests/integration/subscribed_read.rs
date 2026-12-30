//! A subscribed read through the public driver (schema 0.3.32, P59; SPEC R16): toypacket behind its own protocol
//! extended with two made-up subscriptions (the fixture of the driver's unit tests), a made-up packet link that
//! answers the made-up one-byte frames itself, and the pack's own fake radio for everything else. A read sends the
//! subscribe frames after the enter and the cancel frames before the leave; an identify and a write send none; a
//! failed subscribe or cancel frame is only a warning of the run; a failed read keeps its code and cancels first.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::rc::Rc;

use serde_json::{json, Value};

use rigpack_io::report::{exit_of_code, read_json, run_error_json};
use rigpack_io::{
    Clock, Control, Driver, DriverOptions, IoError, PacketOpener, PacketTransport, RadioEvent,
    SubscriptionFrameKind, SubscriptionOutcome,
};
use rigpack_pack_toypacket::fake_radio::{FakeRadio, Fault, Reply, Who};
use rigpack_pack_toypacket::proto::{cmd, message, mode};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, GatePack, GatedFrame, Identity, LeaveFrame, Machine, Millis,
    Mode, ProtoError, Refinement, Resolver, Session, StepFrame, SubscriptionFrames,
};
use rigpack_spec::Region;

const SUB_ALERT: u8 = 0x71;
const UNSUB_ALERT: u8 = 0x72;
const SUB_NOTE: u8 = 0x73;
const UNSUB_NOTE: u8 = 0x74;
const WAIT: Millis = 500;
const ACK: [u8; 2] = [0x06, 0x06];
const REFUSE: [u8; 2] = [0x15, 0x15];

struct TpSubs;

impl GatePack for TpSubs {
    const ID: &'static str = TpGate::ID;
    const PROTOCOL: &'static str =
        include_str!("../../../../crates/rigpack-io/src/driver/subscription_tests.json");
    const REFINEMENTS: &'static [Refinement] = TpGate::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = TpGate::RESOLVERS;
}

fn frame(step: &str, byte: u8) -> StepFrame {
    StepFrame {
        frame: vec![byte],
        step: step.to_string(),
        timeout_ms: WAIT,
    }
}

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
    fn mode(&self) -> Mode {
        self.0.mode()
    }
    fn leave_frame(&self) -> Option<LeaveFrame> {
        self.0.leave_frame()
    }
    fn take_events(&mut self) -> Vec<rigpack_proto::Event> {
        self.0.take_events()
    }
    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        self.0.accepts_leave_answer(bytes)
    }
    fn subscriptions(&self) -> Vec<SubscriptionFrames> {
        vec![
            SubscriptionFrames {
                event: "link_alert".to_string(),
                subscribe: frame("tp_sub_step", SUB_ALERT),
                cancel: frame("tp_unsub_step", UNSUB_ALERT),
            },
            SubscriptionFrames {
                event: "level_note".to_string(),
                subscribe: frame("tp_sub_step", SUB_NOTE),
                cancel: frame("tp_unsub_step", UNSUB_NOTE),
            },
        ]
    }
    fn accepts_subscription_answer(&self, step: &str, bytes: &[u8]) -> bool {
        (step == "tp_sub_step" || step == "tp_unsub_step") && bytes == ACK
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
    fn readback(identity: &Identity) -> rigpack_proto::Readback {
        TpGate::readback(identity)
    }
    fn read_machine(identity: &Identity) -> Built {
        wrap(TpGate::read_machine(identity))
    }
    fn write_machine(identity: &Identity, image: ApprovedImage) -> Built {
        wrap(TpGate::write_machine(identity, image))
    }
    fn identify_machine() -> Built {
        wrap(TpGate::identify_machine())
    }
    fn operator_slots(identity: &Identity) -> Vec<rigpack_proto::operator_value::OperatorSlot> {
        TpGate::operator_slots(identity)
    }
    fn live_set_options(identity: &Identity) -> rigpack_proto::LiveSetOptions {
        TpGate::live_set_options(identity)
    }
    fn restore(identity: &Identity) -> Option<rigpack_proto::Restore> {
        TpGate::restore(identity)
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
    fn session(identity: &Identity) -> Session<'_> {
        TpGate::session(identity)
    }
    fn regions(identity: &Identity) -> &'static [Region] {
        TpGate::regions(identity)
    }
}

#[derive(Clone)]
struct Bench {
    radio: Rc<RefCell<FakeRadio>>,
    now: Rc<Cell<Millis>>,
    sent: Rc<RefCell<Vec<Vec<u8>>>>,
    replies: Rc<RefCell<BTreeMap<u8, Option<Vec<u8>>>>>,
}

impl Bench {
    fn new(fault: Option<Fault>) -> Bench {
        let radio = FakeRadio::new(tp_image(), Who::Normal);
        let radio = match fault {
            Some(f) => radio.with_fault(f),
            None => radio,
        };
        Bench {
            radio: Rc::new(RefCell::new(radio)),
            now: Rc::default(),
            sent: Rc::default(),
            replies: Rc::default(),
        }
    }

    fn reply(self, byte: u8, reply: Option<&[u8]>) -> Bench {
        self.replies
            .borrow_mut()
            .insert(byte, reply.map(<[u8]>::to_vec));
        self
    }

    /// The frames sent: a made-up one-byte frame as its byte, a radio frame as `0`.
    fn shape(&self) -> Vec<u8> {
        self.sent
            .borrow()
            .iter()
            .map(|f| match f.as_slice() {
                [b] => *b,
                _ => 0,
            })
            .collect()
    }

    fn radio_frames(&self) -> Vec<Vec<u8>> {
        self.sent
            .borrow()
            .iter()
            .filter(|f| f.len() > 1)
            .cloned()
            .collect()
    }
}

impl Clock for Bench {
    fn sleep(&mut self, ms: Millis) {
        self.now.set(self.now.get() + ms);
    }
}

struct Link {
    bench: Bench,
    pending: Option<Vec<u8>>,
}

impl PacketOpener for Bench {
    fn open(&mut self) -> rigpack_io::Result<Box<dyn PacketTransport>> {
        Ok(Box::new(Link {
            bench: self.clone(),
            pending: None,
        }))
    }
}

impl PacketTransport for Link {
    fn send(&mut self, frame: GatedFrame) -> rigpack_io::Result<()> {
        let b = self.bench.clone();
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
                Reply::Silence | Reply::Gone => None,
            },
        };
        b.sent.borrow_mut().push(bytes);
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, _max_len: usize) -> rigpack_io::Result<Vec<u8>> {
        let b = &self.bench;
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

    fn apply(&mut self, _control: Control) -> rigpack_io::Result<()> {
        Ok(())
    }

    fn reset(&mut self) -> rigpack_io::Result<()> {
        Ok(())
    }
}

fn tp_image() -> Vec<u8> {
    let doc = json!({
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

fn options(name: &str) -> (DriverOptions, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-it-subscribed-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    (
        DriverOptions {
            backup_dir: Some(dir.clone()),
            live: true,
            ..DriverOptions::default()
        },
        dir,
    )
}

fn read_on<P: DriverPack + 'static>(
    b: &Bench,
    name: &str,
) -> (
    Result<rigpack_io::ReadImage, rigpack_io::DriverError>,
    Vec<RadioEvent>,
) {
    let (o, dir) = options(name);
    let d = Driver::<P>::new(o);
    let id = TpGate::identity(&tp_image()).unwrap();
    let r = d.read_packets(&id, &mut b.clone(), &mut b.clone());
    let events = d.take_events();
    std::fs::remove_dir_all(dir).unwrap();
    (r, events)
}

fn leave() -> Vec<u8> {
    message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])
}

/// Enter, both subscribe frames, the machine's frames, both cancel frames, leave.
fn subscribed_shape(b: &Bench) {
    let s = b.shape();
    let n = s.len();
    assert!(n > 6, "{s:?}");
    assert_eq!(s[..3], [0, SUB_ALERT, SUB_NOTE], "{s:?}");
    assert_eq!(s[n - 3..], [UNSUB_ALERT, UNSUB_NOTE, 0], "{s:?}");
    assert!(s[3..n - 3].iter().all(|&x| x == 0), "{s:?}");
    assert_eq!(b.sent.borrow()[n - 1], leave());
}

fn names(events: &[RadioEvent]) -> Vec<(String, SubscriptionFrameKind, SubscriptionOutcome)> {
    events
        .iter()
        .filter_map(|e| e.warning.map(|w| (e.id.clone(), w.frame, w.outcome)))
        .collect()
}

#[test]
fn a_subscribed_read_keeps_its_image_and_the_radio_frames_of_a_plain_read() {
    let plain = Bench::new(None);
    let (want, _) = read_on::<TpGate>(&plain, "plain");
    let want = want.unwrap();
    let b = Bench::new(None);
    let (r, events) = read_on::<TpSubs>(&b, "subscribed");
    let r = r.unwrap();
    assert!(read_json(&r, &events)
        .get("subscription_warnings")
        .is_none());
    assert_eq!((r.image, r.sha256), (want.image, want.sha256));
    subscribed_shape(&b);
    assert_eq!(b.radio_frames(), plain.radio_frames());
    assert!(names(&events).is_empty());
}

#[test]
fn a_write_and_an_identify_send_no_subscribe_or_cancel_frame() {
    let (o, dir) = options("write");
    let b = Bench::new(None);
    Driver::<TpSubs>::new(o.clone())
        .identify_packets(&mut b.clone(), &mut b.clone())
        .unwrap();
    assert!(b.shape().iter().all(|&x| x == 0), "{:?}", b.shape());
    let b = Bench::new(None);
    Driver::<TpSubs>::new(o)
        .write_packets(tp_image(), &mut b.clone(), &mut b.clone())
        .unwrap();
    assert!(b.shape().iter().all(|&x| x == 0), "{:?}", b.shape());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn failed_subscribe_and_cancel_frames_are_warnings_in_the_json_and_the_read_succeeds() {
    let b = Bench::new(None)
        .reply(SUB_ALERT, None)
        .reply(UNSUB_NOTE, Some(&REFUSE));
    let (r, events) = read_on::<TpSubs>(&b, "warned");
    let r = r.unwrap();
    subscribed_shape(&b);
    assert_eq!(
        names(&events),
        [
            (
                "link_alert".to_string(),
                SubscriptionFrameKind::Subscribe,
                SubscriptionOutcome::Unanswered
            ),
            (
                "level_note".to_string(),
                SubscriptionFrameKind::Cancel,
                SubscriptionOutcome::Refused
            ),
        ]
    );
    let v = read_json(&r, &events);
    assert_eq!(v["kind"], "read");
    assert_eq!(
        v["subscription_warnings"],
        json!([
            {"session": "read", "event": "link_alert", "frame": "subscribe", "outcome": "unanswered"},
            {"session": "read", "event": "level_note", "frame": "cancel", "outcome": "refused"},
        ])
    );
}

#[test]
fn a_failed_read_cancels_before_the_leave_and_keeps_its_code_and_exit() {
    let plain = Bench::new(Some(Fault::Nak(3)));
    let p = read_on::<TpGate>(&plain, "nak-plain").0.unwrap_err();
    let b = Bench::new(Some(Fault::Nak(3))).reply(UNSUB_ALERT, None);
    let (r, events) = read_on::<TpSubs>(&b, "nak");
    let e = r.unwrap_err();
    assert_eq!(e.code(), p.code());
    assert_eq!(exit_of_code(e.code()), exit_of_code(p.code()));
    subscribed_shape(&b);
    assert_eq!(b.radio_frames(), plain.radio_frames());
    let v: Value = run_error_json(&e, &events);
    assert_eq!(v["subscription_warnings"][0]["frame"], "cancel");
    assert_eq!(v["subscription_warnings"][0]["event"], "link_alert");
}

/// A made-up event frame of the fixture's declared events: the packet envelope, the command word and a level byte.
fn event_frame(word: [u8; 2], level: u8) -> Vec<u8> {
    rigpack_pack_toypacket::proto::packet(&[word[0], word[1], level])
}

const ALERT: [u8; 2] = [0x7f, 0x01];
const NOTE: [u8; 2] = [0x7f, 0x02];

#[test]
fn event_frames_mixed_into_the_answers_are_collected_in_order_and_change_nothing_else() {
    let quiet = Bench::new(None);
    let (q, quiet_events) = read_on::<TpSubs>(&quiet, "mixed-quiet");
    let around = |before: Vec<u8>, after: Vec<u8>| [before, ACK.to_vec(), after].concat();
    let mixed = Bench::new(None)
        .reply(
            SUB_ALERT,
            Some(&around(event_frame(ALERT, 1), event_frame(NOTE, 2))),
        )
        .reply(UNSUB_NOTE, Some(&around(event_frame(ALERT, 3), Vec::new())))
        .reply(UNSUB_ALERT, Some(&around(Vec::new(), event_frame(NOTE, 4))));
    let (m, events) = read_on::<TpSubs>(&mixed, "mixed");
    let (q, m) = (q.unwrap(), m.unwrap());
    // the outcome and the frames are those of the quiet read, and there is no warning
    assert_eq!((q.image, q.sha256), (m.image, m.sha256));
    assert_eq!(quiet.sent.borrow().clone(), mixed.sent.borrow().clone());
    subscribed_shape(&mixed);
    assert!(quiet_events.is_empty());
    assert!(names(&events).is_empty());
    let got: Vec<(String, Vec<u8>)> = events
        .iter()
        .map(|e| (e.id.clone(), e.frame.clone()))
        .collect();
    assert_eq!(
        got,
        [
            ("link_alert".to_string(), event_frame(ALERT, 1)),
            ("level_note".to_string(), event_frame(NOTE, 2)),
            ("level_note".to_string(), event_frame(NOTE, 4)),
            ("link_alert".to_string(), event_frame(ALERT, 3)),
        ]
    );
}

#[test]
fn a_restore_sends_no_subscribe_or_cancel_frame() {
    let (o, dir) = options("restore");
    let b = Bench::new(None);
    let d = Driver::<TpSubs>::new(o);
    let items = [("gain", json!(12)), ("tone", json!(5))];
    let mut never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let result = d.restore_packets(
        &tp_image(),
        &items,
        &mut b.clone(),
        &mut b.clone(),
        &mut never,
    );
    // whatever the run ends in, no made-up one-byte frame was sent
    assert!(b.shape().iter().all(|&x| x == 0), "{:?}", b.shape());
    assert!(!b.shape().is_empty(), "{result:?}");
    assert!(names(&d.take_events()).is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
