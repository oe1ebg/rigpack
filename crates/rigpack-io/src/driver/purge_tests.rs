//! The purge points and the port reset of the session core (SPEC G3, R10; schema 0.3.8, capabilities P21 and P22),
//! driven by hand: no transport, no clock. A test-side hand answers every step from the toyclone fake radio, delivers
//! made-up stray bytes at their time and records the steps in order.

use std::collections::VecDeque;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{clone_read, clone_read_purge, clone_read_rate};
use rigpack_proto::{
    Action, DriverPack, GatePath, Machine, Millis, Outcome, PurgeDecl, ResetDecl, VendorRequest,
};

use super::step::{self, Event, Output, Step};
use super::{SessionEnd, SessionPath};
use crate::tests::bench::held;
use crate::tests::doubles::{tc_bridge_modem, TC_BRIDGE_UNLISTED};
use crate::{Control, DriverError, IoError};

/// Made-up stray bytes of a noisy line.
const STRAY: [u8; 4] = [0xDE, 0xAD, 0x00, 0x7F];

/// A machine with the purge declaration `decl` in place of its own.
struct Declared<M: Machine>(M, Option<PurgeDecl>);

impl<M: Machine> Machine for Declared<M> {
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
        self.1
    }
}

fn decl(after_open: bool, after_rate_change: bool, before_send: bool) -> PurgeDecl {
    PurgeDecl {
        after_open,
        after_rate_change,
        before_send,
        window_ms: 20,
        reset: None,
    }
}

/// The label of the step to fail, and its error.
type Failing = (&'static str, fn() -> IoError);

/// The test-side answers.
struct Hand {
    radio: FakeRadio,
    now: Millis,
    pending: Option<Vec<u8>>,
    /// Bytes the line delivers by themselves: at this time on the link's clock.
    inbound: VecDeque<(Millis, Vec<u8>)>,
    /// The vendor requests the link names for a control.
    requests: fn(&Control) -> Vec<VendorRequest>,
    /// Fail the first step with this label.
    fail: Option<Failing>,
    log: Vec<String>,
}

fn no_requests(_: &Control) -> Vec<VendorRequest> {
    Vec::new()
}

impl Hand {
    fn new() -> Hand {
        Hand {
            radio: FakeRadio::new(held()),
            now: 0,
            pending: None,
            inbound: VecDeque::new(),
            requests: no_requests,
            fail: None,
            log: Vec::new(),
        }
    }

    fn stray(mut self, at: Millis, bytes: &[u8]) -> Hand {
        self.inbound.push_back((at, bytes.to_vec()));
        self
    }

    fn failing(mut self, label: &'static str, error: fn() -> IoError) -> Hand {
        self.fail = Some((label, error));
        self
    }

    fn answer(&mut self, step: Step) -> Event {
        let label = match &step {
            Step::Sleep(ms) => format!("sleep {ms}"),
            Step::Clock => "clock".into(),
            Step::Send { frame, .. } => format!("send {}", frame.entry()),
            Step::Receive { .. } => "receive".into(),
            Step::Map(c) => format!("map {}", c.name()),
            Step::Control(c) => format!("control {}", c.clone().into_control().name()),
            Step::Vendor(r) => format!("vendor {}", r.entry()),
            Step::Progress(_) => "progress".into(),
            other => panic!("a session emits no {other:?}"),
        };
        self.log.push(label.clone());
        if let Some((_, error)) = self.fail.filter(|(l, _)| *l == label) {
            self.fail = None;
            return Event::Failed(error());
        }
        match step {
            Step::Sleep(ms) => {
                self.now += ms;
                Event::Slept
            }
            Step::Clock => Event::Tick { now: self.now },
            Step::Send { frame, not_before } => {
                assert_eq!(frame.path(), GatePath::Read);
                self.now = self.now.max(not_before);
                self.pending = self.radio.answer(frame.bytes());
                Event::Sent { now: self.now }
            }
            Step::Receive { deadline } => {
                if let Some(bytes) = self.pending.take() {
                    return Event::Received {
                        bytes,
                        now: self.now,
                    };
                }
                match self.inbound.front() {
                    Some((at, _)) if *at <= deadline => {
                        let (at, bytes) = self.inbound.pop_front().unwrap();
                        self.now = self.now.max(at);
                        Event::Received {
                            bytes,
                            now: self.now,
                        }
                    }
                    _ => {
                        self.now = self.now.max(deadline);
                        Event::Failed(IoError::Timeout)
                    }
                }
            }
            Step::Map(control) => Event::Requests((self.requests)(&control)),
            Step::Control(control) => {
                if let Control::Line(settings) = control.into_control() {
                    self.radio.set_line_rate(settings.rate);
                }
                Event::Applied
            }
            Step::Vendor(_) | Step::Progress(_) => Event::Applied,
            _ => unreachable!(),
        }
    }

    fn run(&mut self, machine: &mut dyn Machine) -> Result<SessionEnd, DriverError> {
        let identity = TcGate::identity(&held()).unwrap();
        let mut core = step::session::<TcGate>("read", SessionPath::Read, &identity, machine);
        let mut output = core.start();
        loop {
            match output {
                Output::End(result) => return result,
                Output::Step(Step::Progress(_)) => output = core.step(Event::Noted),
                Output::Step(step) => output = core.step(self.answer(step)),
            }
        }
    }

    /// The labels of the sends, in order.
    fn sends(&self) -> Vec<&String> {
        self.log.iter().filter(|l| l.starts_with("send")).collect()
    }
}

fn s(v: &[&str]) -> Vec<String> {
    v.iter().map(|x| x.to_string()).collect()
}

#[test]
fn a_session_without_a_purge_declaration_runs_as_before_and_discards_nothing() {
    let mut h = Hand::new();
    let end = h.run(&mut clone_read().unwrap()).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert!(end.discarded.is_empty());
    assert_eq!(
        h.log[..5],
        s(&[
            "clock",
            "map line",
            "control line",
            "send rd_ident",
            "receive"
        ])
    );
    assert!(!h
        .log
        .iter()
        .any(|l| l.contains("purge") || l.contains("modem")));
}

#[test]
fn a_reset_and_a_purge_after_open_come_before_the_first_frame_and_keep_the_stray_bytes() {
    let mut plain = Hand::new();
    let plain_end = plain.run(&mut clone_read().unwrap()).unwrap();
    let mut h = Hand::new().stray(5, &STRAY);
    let m = clone_read_purge().unwrap();
    assert_eq!(
        m.purge(),
        Some(PurgeDecl {
            after_open: true,
            after_rate_change: false,
            before_send: false,
            window_ms: 20,
            reset: Some(ResetDecl { settle_ms: 40 }),
        })
    );
    let end = h.run(&mut { m }).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert_eq!(end.discarded, [STRAY.to_vec()]);
    assert_eq!(
        h.log[..14],
        s(&[
            "map modem",
            "control modem",
            "map modem",
            "control modem",
            "sleep 40",
            "clock",
            "map line",
            "control line",
            "clock",
            "receive",
            "receive",
            "map purge",
            "control purge",
            "send rd_ident",
        ])
    );
    assert_eq!(h.log.iter().filter(|l| *l == "control purge").count(), 1);
    // a purge and a reset send no frame and add no gate verdict
    assert_eq!(h.sends(), plain.sends());
    assert_eq!(end.frames, plain_end.frames);
}

#[test]
fn a_purge_before_send_comes_before_every_frame() {
    let mut h = Hand::new();
    let end = h
        .run(&mut Declared(
            clone_read().unwrap(),
            Some(decl(false, false, true)),
        ))
        .unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert!(end.discarded.is_empty(), "a drain that times out is normal");
    let sends = h.sends().len();
    assert_eq!(
        h.log.iter().filter(|l| *l == "control purge").count(),
        sends
    );
    for (i, l) in h.log.iter().enumerate() {
        if l.starts_with("send") {
            assert_eq!(h.log[i - 1], "control purge", "{:?}", &h.log[..=i]);
        }
    }
}

#[test]
fn a_purge_after_a_rate_change_follows_the_later_line_setting_before_the_next_frame() {
    let mut plain = Hand::new();
    plain.run(&mut clone_read_rate().unwrap()).unwrap();
    let mut h = Hand::new();
    let end = h
        .run(&mut Declared(
            clone_read_rate().unwrap(),
            Some(decl(false, true, false)),
        ))
        .unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert_eq!(h.sends(), plain.sends());
    let lines: Vec<usize> = (0..h.log.len())
        .filter(|&i| h.log[i] == "control line")
        .collect();
    assert_eq!(lines.len(), 2, "{:?}", h.log);
    let purges: Vec<usize> = (0..h.log.len())
        .filter(|&i| h.log[i] == "control purge")
        .collect();
    assert_eq!(purges.len(), 1, "no purge after the initial line setting");
    assert!(purges[0] > lines[1]);
    assert!(h.log[purges[0] + 1].starts_with("send"));
}

#[test]
fn a_drain_receives_until_nothing_arrives_or_its_window_has_passed() {
    // two runs inside the window, then a timeout
    let mut h = Hand::new().stray(2, &STRAY[..2]).stray(4, &STRAY[2..]);
    let end = h
        .run(&mut Declared(
            clone_read().unwrap(),
            Some(decl(true, false, false)),
        ))
        .unwrap();
    assert_eq!(end.discarded, [STRAY[..2].to_vec(), STRAY[2..].to_vec()]);
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    // a run that arrives at the end of the window ends the drain
    let mut h = Hand::new().stray(20, &STRAY).stray(20, &[1]);
    let end = h
        .run(&mut Declared(
            clone_read().unwrap(),
            Some(decl(true, false, false)),
        ))
        .unwrap();
    assert_eq!(end.discarded, [STRAY.to_vec()]);
    // an empty receive ends the drain and keeps nothing
    let mut h = Hand::new().stray(1, &[]).stray(2, &STRAY);
    let end = h
        .run(&mut Declared(
            clone_read().unwrap(),
            Some(decl(true, false, false)),
        ))
        .unwrap();
    assert!(end.discarded.is_empty());
}

#[test]
fn the_controls_of_a_purge_and_a_reset_take_the_gated_vendor_requests_of_the_link() {
    fn bridge(control: &Control) -> Vec<VendorRequest> {
        match control {
            Control::ModemLines { dtr, rts } => vec![tc_bridge_modem(*dtr, *rts)],
            _ => Vec::new(),
        }
    }
    let mut h = Hand::new();
    h.requests = bridge;
    let end = h.run(&mut clone_read_purge().unwrap()).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    let vendor = tc_bridge_modem(true, true);
    assert_eq!(
        h.log[..5],
        s(&[
            "map modem",
            &format!("vendor {}", vendor_entry(&vendor)),
            "map modem",
            &format!("vendor {}", vendor_entry(&vendor)),
            "sleep 40",
        ])
    );

    // a vendor request the gate refuses ends the session before anything of it is performed
    fn unlisted(control: &Control) -> Vec<VendorRequest> {
        match control {
            Control::Purge => vec![VendorRequest::out(TC_BRIDGE_UNLISTED, 0, 0, Vec::new())],
            _ => Vec::new(),
        }
    }
    let mut h = Hand::new();
    h.requests = unlisted;
    let e = h.run(&mut clone_read_purge().unwrap()).unwrap_err();
    assert!(matches!(e, DriverError::GateRefused { .. }), "{e:?}");
    assert_eq!(h.log.last().unwrap(), "map purge");
    assert!(h.sends().is_empty());
}

fn vendor_entry(request: &VendorRequest) -> String {
    let gate =
        rigpack_proto::Gate::<TcGate>::new(GatePath::Read, &rigpack_proto::Session::default())
            .unwrap();
    gate.check_vendor(request).unwrap().entry().to_string()
}

#[test]
fn a_link_failure_during_a_reset_a_drain_or_a_purge_follows_the_disconnect_and_io_rules() {
    let purge = || clone_read_purge().unwrap();
    // a disconnect during the drain: the read path asks the machine for its failure
    let mut h = Hand::new().failing("receive", || IoError::Disconnected);
    let e = h.run(&mut purge()).unwrap_err();
    assert!(matches!(e, DriverError::MachineFailed { .. }), "{e:?}");
    assert!(h.sends().is_empty());
    // any other failure is io: during the drain, the purge control, its mapping and the reset's wait
    for label in ["receive", "control purge", "map purge", "control modem"] {
        let mut h = Hand::new().failing(label, || IoError::Unsupported("made up".into()));
        let e = h.run(&mut purge()).unwrap_err();
        assert!(matches!(e, DriverError::Io(_)), "{label}: {e:?}");
        assert!(h.sends().is_empty(), "{label}");
    }
}

#[test]
fn an_event_that_does_not_answer_a_chore_ends_the_session_with_io() {
    let identity = TcGate::identity(&held()).unwrap();
    let mut m = clone_read_purge().unwrap();
    let mut core = step::session::<TcGate>("read", SessionPath::Read, &identity, &mut m);
    assert!(matches!(core.start(), Output::Step(Step::Map(_))));
    assert!(matches!(
        core.step(Event::Requests(Vec::new())),
        Output::Step(Step::Control(_))
    ));
    match core.step(Event::Slept) {
        Output::End(Err(DriverError::Io(_))) => {}
        other => panic!("{other:?}"),
    }
}
