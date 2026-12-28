//! The leave rule of the session core (SPEC G3, R10; ADR 0033 WP14, P39), every branch: the machine's mode (none, not
//! entered, entered, leaving, left), the end (an error, an interrupt, a disconnect, the machine's failure), the
//! outcome (answered, unanswered, unsent, refused) and the path (read, write). A scripted machine runs one session of
//! the core with the real toypacket gate; the test answers each step itself, so every frame the core hands out is seen.

use std::collections::VecDeque;
use std::fs;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::proto::{cmd, message, mode};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, DriverPack, Failure, GatePath, Identity, LeaveFrame, Machine, Millis, Mode, Outcome,
    Reason,
};

use super::exchange::Held;
use super::step::{Core, Event, Output, Step};
use super::{flow, Driver, PackFns, SessionEnd};
use crate::error::{DriverError, IoError, LeaveOutcome};
use crate::tests::bench::{edited, held, Bench};
use crate::DriverOptions;

const TIMEOUT: Millis = 300;

fn ident() -> Vec<u8> {
    message(cmd::IDENT, mode::NORMAL, 0, 0, &[])
}

fn leave_frame() -> Vec<u8> {
    message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])
}

fn failure(reason: Reason) -> Failure {
    Failure {
        reason,
        step: "read_block".to_string(),
        address: None,
        key: None,
    }
}

/// A machine that sends the ident frame at its start and answers what follows as it is told.
struct Script {
    mode: Mode,
    /// The mode after the start.
    started: Mode,
    /// The answer to the first bytes.
    fed: Vec<Action>,
    /// The mode after the first bytes (unchanged when none).
    fed_mode: Option<Mode>,
    /// The answer to the first tick (a failure by timeout when empty).
    ticked: Vec<Action>,
    /// The answer to a disconnect, and the mode after it.
    gone: Vec<Action>,
    gone_mode: Mode,
    leave: Option<LeaveFrame>,
    /// The frame sent at the start.
    first: Vec<u8>,
}

impl Script {
    fn new(started: Mode, fed: Vec<Action>) -> Script {
        Script {
            mode: Mode::None,
            started,
            fed,
            fed_mode: None,
            ticked: Vec::new(),
            gone: vec![Action::Failed(failure(Reason::Disconnected))],
            gone_mode: started,
            leave: Some(LeaveFrame {
                frame: leave_frame(),
                step: "leave".to_string(),
                timeout_ms: TIMEOUT,
            }),
            first: ident(),
        }
    }
}

impl Machine for Script {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        self.mode = self.started;
        vec![Action::Send(self.first.clone()), Action::Wait(now + 100)]
    }

    fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
        if let Some(mode) = self.fed_mode.take() {
            self.mode = mode;
            self.gone_mode = mode;
        }
        std::mem::take(&mut self.fed)
    }

    fn tick(&mut self, _now: Millis) -> Vec<Action> {
        match std::mem::take(&mut self.ticked) {
            none if none.is_empty() => vec![Action::Failed(failure(Reason::Timeout))],
            ticked => ticked,
        }
    }

    fn disconnected(&mut self) -> Vec<Action> {
        self.mode = self.gone_mode;
        std::mem::take(&mut self.gone)
    }

    fn mode(&self) -> Mode {
        self.mode
    }

    fn leave_frame(&self) -> Option<LeaveFrame> {
        self.leave.clone()
    }

    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        bytes == b"ok"
    }
}

/// The test's side of the link: the clock, the replies to the receives, the interrupt handle, and what was sent.
#[derive(Default)]
struct Link {
    now: Millis,
    gone: bool,
    replies: VecDeque<Event>,
    /// The error of the first send, which is then not in `sent`.
    first_send: Option<IoError>,
    interrupt: bool,
    sent: Vec<(GatePath, Vec<u8>)>,
    refused: usize,
    asks: usize,
}

impl Link {
    fn replying(replies: Vec<Event>) -> Link {
        Link {
            replies: replies.into(),
            ..Link::default()
        }
    }

    fn answer(&mut self, step: Step) -> Event {
        match step {
            Step::Clock => Event::Tick { now: self.now },
            Step::Send { frame, .. } if self.gone => {
                drop(frame);
                self.refused += 1;
                Event::Failed(IoError::Disconnected)
            }
            Step::Send { .. } if self.first_send.is_some() => {
                self.refused += 1;
                Event::Failed(self.first_send.take().unwrap())
            }
            Step::Send { frame, .. } => {
                self.sent.push((frame.path(), frame.bytes().to_vec()));
                self.now += 1;
                Event::Sent { now: self.now }
            }
            Step::Receive { .. } => {
                let e = self
                    .replies
                    .pop_front()
                    .unwrap_or(Event::Failed(IoError::Timeout));
                match &e {
                    Event::Failed(IoError::Disconnected) => self.gone = true,
                    Event::Received { now, .. } => self.now = *now,
                    _ => {}
                }
                e
            }
            Step::Progress(_) => {
                self.asks += 1;
                match self.interrupt {
                    true => Event::Interrupted,
                    false => Event::Noted,
                }
            }
            Step::Open { .. } => Event::Opened,
            other => panic!("unexpected step {other:?}"),
        }
    }
}

fn got(bytes: &[u8], now: Millis) -> Event {
    Event::Received {
        bytes: bytes.to_vec(),
        now,
    }
}

fn tp_id() -> Identity {
    Identity {
        model: "TP1A".to_string(),
        firmware: "1.01".to_string(),
        size: 172,
    }
}

fn pack(interruptible: bool) -> PackFns {
    PackFns {
        interruptible,
        ..Driver::<TpGate>::fns()
    }
}

/// One session of `machine` on `path`, with the test's link.
fn session(
    pack: PackFns,
    path: GatePath,
    machine: Script,
    link: &mut Link,
) -> Result<SessionEnd, DriverError> {
    let gate = (pack.gate)(path, &tp_id(), &[]).unwrap();
    let mut core = Core::new(flow::exchange(
        pack,
        "read",
        path,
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
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => return result,
        }
    }
}

fn read(machine: Script, link: &mut Link) -> Result<SessionEnd, DriverError> {
    session(pack(false), GatePath::Read, machine, link)
}

fn nak_after_entered() -> Script {
    Script::new(Mode::Entered, vec![Action::Failed(failure(Reason::Nak))])
}

fn frames(link: &Link) -> Vec<Vec<u8>> {
    link.sent.iter().map(|(_, f)| f.clone()).collect()
}

fn left(e: &DriverError) -> (&DriverError, LeaveOutcome) {
    match e {
        DriverError::Left { error, leave } => (error, *leave),
        other => panic!("no leave: {other:?}"),
    }
}

// ------------------------------------------------------------------ the machine's failure

#[test]
fn a_machine_that_fails_after_the_enter_gets_one_answered_leave_frame_and_keeps_its_failure() {
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    let end = read(nak_after_entered(), &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Nak)));
    assert_eq!(end.leave, Some(LeaveOutcome::Answered));
    assert_eq!(end.frames, 2);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    assert!(link.sent.iter().all(|(p, _)| *p == GatePath::Read));
    // the session's failure as the driver's error keeps its code and carries the leave
    let e = flow::failed("read", end).unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(e.leave(), Some(LeaveOutcome::Answered));
    assert!(e.to_string().contains("answered"), "{e}");
}

#[test]
fn an_answer_in_pieces_is_heard_as_a_whole_until_the_deadline() {
    let mut link = Link::replying(vec![got(b"x", 5), got(b"o", 7), got(b"k", 8)]);
    let end = read(nak_after_entered(), &mut link).unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Answered));
}

#[test]
fn a_leave_without_an_accepted_answer_by_its_deadline_is_unanswered() {
    // nothing arrives
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let end = read(nak_after_entered(), &mut link).unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Unanswered));
    assert_eq!(end.frames, 2);
    // something else arrives, the last part after the deadline
    let mut link = Link::replying(vec![got(b"x", 5), got(b"n", 7), got(b"o", 7 + TIMEOUT)]);
    let end = read(nak_after_entered(), &mut link).unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Unanswered));
    // the link fails while the answer is awaited
    let mut link = Link::replying(vec![got(b"x", 5), Event::Failed(IoError::Disconnected)]);
    let end = read(nak_after_entered(), &mut link).unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Unanswered));
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn a_leave_frame_the_gate_refuses_is_not_sent_and_the_failure_stays() {
    let mut machine = nak_after_entered();
    machine.leave = Some(LeaveFrame {
        frame: message(cmd::LEAVE, mode::UNSAFE_LEAVE, 0, 0, &[]),
        step: "leave".to_string(),
        timeout_ms: TIMEOUT,
    });
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let end = read(machine, &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Nak)));
    assert_eq!(end.leave, Some(LeaveOutcome::Refused));
    assert_eq!(end.frames, 1);
    assert_eq!(frames(&link), [ident()]);
    let e = flow::failed("read", end).unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(e.leave(), Some(LeaveOutcome::Refused));
}

#[test]
fn no_leave_is_sent_unless_the_mode_is_entered() {
    for mode in [Mode::None, Mode::NotEntered, Mode::Leaving, Mode::Left] {
        let mut link = Link::replying(vec![got(b"x", 5)]);
        let end = read(
            Script::new(mode, vec![Action::Failed(failure(Reason::Nak))]),
            &mut link,
        )
        .unwrap();
        assert_eq!(end.leave, None, "{mode:?}");
        assert_eq!(frames(&link), [ident()], "{mode:?}");
        let e = flow::failed("read", end).unwrap_err();
        assert!(matches!(e, DriverError::MachineFailed { .. }), "{mode:?}");
        assert_eq!(e.leave(), None);
    }
    // an entered machine that declares no leave frame sends none either
    let mut machine = nak_after_entered();
    machine.leave = None;
    let mut link = Link::replying(vec![got(b"x", 5)]);
    assert_eq!(read(machine, &mut link).unwrap().leave, None);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn a_session_that_ends_normally_sends_no_leave() {
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let machine = Script::new(Mode::Entered, vec![Action::Done(Outcome::Completed)]);
    let end = read(machine, &mut link).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Completed));
    assert_eq!(end.leave, None);
    assert_eq!(frames(&link), [ident()]);
}

// ------------------------------------------------------------------ the error of a rule

#[test]
fn a_later_batch_the_gate_refuses_ends_with_gate_refused_and_one_leave() {
    let maintenance = message(cmd::ENTER, mode::MAINTENANCE, 0, 0, &[]);
    let machine = Script::new(
        Mode::Entered,
        vec![Action::Send(maintenance), Action::Wait(500)],
    );
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 6)]);
    let e = read(machine, &mut link).unwrap_err();
    assert_eq!(e.code(), "gate-refused");
    let (inner, leave) = left(&e);
    assert!(
        matches!(inner, DriverError::GateRefused { .. }),
        "{inner:?}"
    );
    assert_eq!(leave, LeaveOutcome::Answered);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn a_link_fault_after_the_enter_is_io_with_one_leave() {
    let mut link = Link::replying(vec![Event::Failed(IoError::Unsupported("fault".into()))]);
    let e = read(nak_after_entered(), &mut link).unwrap_err();
    assert_eq!(e.code(), "io");
    assert_eq!(left(&e).1, LeaveOutcome::Unanswered);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn a_leave_whose_send_fails_is_unsent() {
    // the link fails the leave's send with a fault, not a disconnect: the leave is never sent again
    struct Faulty(Link);
    let mut link = Faulty(Link::replying(vec![got(b"x", 5)]));
    let gate = (pack(false).gate)(GatePath::Read, &tp_id(), &[]).unwrap();
    let mut core = Core::new(flow::exchange(
        pack(false),
        "read",
        GatePath::Read,
        String::new(),
        tp_id(),
        Held::Owned(Box::new(nak_after_entered())),
        gate,
        false,
        None,
    ));
    let mut output = core.start();
    let end = loop {
        match output {
            Output::Step(Step::Send { frame, .. }) if link.0.sent.len() == 1 => {
                assert_eq!(frame.bytes(), leave_frame());
                output = core.step(Event::Failed(IoError::Unsupported("fault".into())));
            }
            Output::Step(step) => output = core.step(link.0.answer(step)),
            Output::End(result) => break result,
        }
    };
    let end = end.unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Unsent));
    assert_eq!(end.frames, 1);
}

// ------------------------------------------------------------------ a disconnect

#[test]
fn after_a_disconnect_the_leave_is_handed_once_to_the_same_link_and_is_unsent() {
    let mut link = Link::replying(vec![Event::Failed(IoError::Disconnected)]);
    let e = read(nak_after_entered(), &mut link).unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(left(&e).1, LeaveOutcome::Unsent);
    assert_eq!(link.refused, 1);
    assert_eq!(frames(&link), [ident()]);
    // the mode before the machine was told counts: a machine that forgets it on the disconnect still gets the leave
    let mut machine = nak_after_entered();
    machine.gone_mode = Mode::NotEntered;
    let mut link = Link::replying(vec![Event::Failed(IoError::Disconnected)]);
    let e = read(machine, &mut link).unwrap_err();
    assert_eq!(left(&e).1, LeaveOutcome::Unsent);
    assert_eq!(link.refused, 1);
}

#[test]
fn a_read_machine_that_answers_a_disconnect_with_frames_still_sends_none_of_them() {
    let mut machine = nak_after_entered();
    machine.gone = vec![Action::Send(ident()), Action::Send(ident())];
    let mut link = Link::replying(vec![Event::Failed(IoError::Disconnected)]);
    let e = read(machine, &mut link).unwrap_err();
    let (inner, leave) = left(&e);
    assert!(
        matches!(inner, DriverError::SendAfterDisconnect { frames: 2, .. }),
        "{inner:?}"
    );
    assert_eq!(leave, LeaveOutcome::Unsent);
    // only the driver's leave frame was handed to the link
    assert_eq!(link.refused, 1);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn a_write_path_disconnect_is_write_disconnected_with_the_leave_unsent() {
    let mut link = Link::replying(vec![Event::Failed(IoError::Disconnected)]);
    let e = session(pack(false), GatePath::Write, nak_after_entered(), &mut link).unwrap_err();
    assert_eq!(e.code(), "write-disconnected");
    assert_eq!(left(&e).1, LeaveOutcome::Unsent);
    assert_eq!(link.refused, 1);
}

#[test]
fn a_disconnect_without_an_entered_mode_hands_nothing_to_the_link() {
    for mode in [Mode::None, Mode::NotEntered, Mode::Leaving, Mode::Left] {
        let mut link = Link::replying(vec![Event::Failed(IoError::Disconnected)]);
        let e = read(Script::new(mode, vec![]), &mut link).unwrap_err();
        assert!(matches!(e, DriverError::MachineFailed { .. }), "{mode:?}");
        assert_eq!(link.refused, 0, "{mode:?}");
    }
}

// ------------------------------------------------------------------ the write path

#[test]
fn on_the_write_path_the_leave_goes_through_the_write_path_gate() {
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    let end = session(pack(false), GatePath::Write, nak_after_entered(), &mut link).unwrap();
    assert_eq!(end.leave, Some(LeaveOutcome::Answered));
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    assert!(link.sent.iter().all(|(p, _)| *p == GatePath::Write));
}

// ------------------------------------------------------------------ an interrupt

fn progress_then_more() -> Script {
    Script::new(
        Mode::Entered,
        vec![
            Action::Progress {
                step: "read_block".to_string(),
                done: 1,
                total: 2,
            },
            Action::Send(ident()),
            Action::Wait(500),
        ],
    )
}

#[test]
fn an_interrupt_of_an_interruptible_run_drops_the_batch_and_leaves_once() {
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    link.interrupt = true;
    let e = session(pack(true), GatePath::Read, progress_then_more(), &mut link).unwrap_err();
    assert_eq!(e.code(), "interrupted");
    let (inner, leave) = left(&e);
    assert!(matches!(inner, DriverError::Interrupted));
    assert_eq!(leave, LeaveOutcome::Answered);
    assert_eq!(link.asks, 1);
    // the rest of the batch (the second ident) was never sent
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn an_interrupt_before_the_mode_is_entered_is_interrupted_without_a_leave() {
    let mut machine = progress_then_more();
    machine.started = Mode::NotEntered;
    let mut link = Link::replying(vec![got(b"x", 5)]);
    link.interrupt = true;
    let e = session(pack(true), GatePath::Read, machine, &mut link).unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    assert_eq!(e.leave(), None);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn a_run_that_is_not_interruptible_reads_an_interrupt_as_progress() {
    let mut link = Link::replying(vec![got(b"x", 5)]);
    link.interrupt = true;
    let end = session(pack(false), GatePath::Read, progress_then_more(), &mut link).unwrap();
    // the session went on: the second ident was sent, then its answer timed out and the leave followed
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(end.leave, Some(LeaveOutcome::Unanswered));
    assert_eq!(frames(&link), [ident(), ident(), leave_frame()]);
}

// ------------------------------------------------------------------ the machine's own leave frame (R10.19)

/// A machine that answers the first bytes with `done` of `total` and then its own leave frame in one batch, its mode
/// leaving from then on.
fn progress_then_own_leave(done: usize, total: usize) -> Script {
    let mut machine = Script::new(
        Mode::Entered,
        vec![
            Action::Progress {
                step: "read_block".to_string(),
                done,
                total,
            },
            Action::Send(leave_frame()),
            Action::Wait(500),
        ],
    );
    machine.fed_mode = Some(Mode::Leaving);
    machine
}

#[test]
fn an_interrupt_at_the_progress_before_the_machines_own_leave_frame_sends_it_once() {
    for (done, total) in [(1, 3), (2, 3), (3, 3)] {
        let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
        link.interrupt = true;
        let e = session(
            pack(true),
            GatePath::Read,
            progress_then_own_leave(done, total),
            &mut link,
        )
        .unwrap_err();
        assert_eq!(e.code(), "interrupted", "{done}");
        let (inner, leave) = left(&e);
        assert!(matches!(inner, DriverError::Interrupted), "{inner:?}");
        assert_eq!(leave, LeaveOutcome::Answered, "{done}");
        assert_eq!(link.asks, 1);
        assert_eq!(frames(&link), [ident(), leave_frame()], "{done}");
        assert!(link.sent.iter().all(|(p, _)| *p == GatePath::Read));
    }
}

#[test]
fn a_disconnect_or_a_failure_that_drops_the_machines_unsent_leave_frame_still_leaves_once() {
    // a failure ahead of the machine's own leave frame in its batch
    let mut machine = Script::new(
        Mode::Entered,
        vec![
            Action::Failed(failure(Reason::Nak)),
            Action::Send(leave_frame()),
        ],
    );
    machine.fed_mode = Some(Mode::Leaving);
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    let end = read(machine, &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Nak)));
    assert_eq!(end.leave, Some(LeaveOutcome::Answered));
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    // a mode left by an answer the core never saw sent counts the same way
    let mut machine = progress_then_own_leave(3, 3);
    machine.fed_mode = Some(Mode::Left);
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    link.interrupt = true;
    let e = session(pack(true), GatePath::Read, machine, &mut link).unwrap_err();
    assert_eq!(left(&e).1, LeaveOutcome::Answered);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn a_machines_own_leave_frame_that_was_sent_gets_no_second_one() {
    let own_leave = || {
        let mut machine = Script::new(
            Mode::Entered,
            vec![Action::Send(leave_frame()), Action::Wait(500)],
        );
        machine.fed_mode = Some(Mode::Leaving);
        machine
    };
    // its answer never comes: the machine fails by its timeout
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let end = read(own_leave(), &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(end.leave, None);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    // the link fails while its answer is awaited
    let mut link = Link::replying(vec![
        got(b"x", 5),
        Event::Failed(IoError::Unsupported("fault".into())),
    ]);
    let e = read(own_leave(), &mut link).unwrap_err();
    assert_eq!(e.code(), "io");
    assert_eq!(e.leave(), None);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    // the link fails its send: handed to the link counts as sent
    let gate = (pack(false).gate)(GatePath::Read, &tp_id(), &[]).unwrap();
    let mut core = Core::new(flow::exchange(
        pack(false),
        "read",
        GatePath::Read,
        String::new(),
        tp_id(),
        Held::Owned(Box::new(own_leave())),
        gate,
        false,
        None,
    ));
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let mut handed = 0;
    let mut output = core.start();
    let result = loop {
        match output {
            Output::Step(Step::Send { frame, .. }) if frame.bytes() == leave_frame() => {
                handed += 1;
                output = core.step(Event::Failed(IoError::Unsupported("fault".into())));
            }
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => break result,
        }
    };
    assert_eq!(result.unwrap_err().leave(), None);
    assert_eq!(handed, 1);
    // a disconnect after it was sent
    let mut link = Link::replying(vec![got(b"x", 5), Event::Failed(IoError::Disconnected)]);
    let e = read(own_leave(), &mut link).unwrap_err();
    assert_eq!(e.leave(), None, "{e:?}");
    assert_eq!(link.refused, 0);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn a_machine_that_repeats_its_own_leave_frame_behind_a_progress_gets_no_second_one() {
    let mut machine = Script::new(
        Mode::Entered,
        vec![Action::Send(leave_frame()), Action::Wait(500)],
    );
    machine.fed_mode = Some(Mode::Leaving);
    // no answer to the leave frame: the machine repeats it behind a progress, where the interrupt is taken
    machine.ticked = progress_then_own_leave(3, 3).fed;
    let mut link = Link::replying(vec![got(b"x", 5)]);
    link.interrupt = true;
    let e = session(pack(true), GatePath::Read, machine, &mut link).unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    assert_eq!(link.asks, 1);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

/// A write-path session of `machine` whose saved backup is `b"bk"`, with the test's link.
fn write_session(
    pack: PackFns,
    machine: Script,
    link: &mut Link,
) -> Result<SessionEnd, DriverError> {
    let gate = (pack.gate)(GatePath::Write, &tp_id(), &[]).unwrap();
    let mut core = Core::new(flow::exchange(
        pack,
        "write",
        GatePath::Write,
        rigpack_codec::format::walker::sha256_hex(b"bk"),
        tp_id(),
        Held::Owned(Box::new(machine)),
        gate,
        false,
        None,
    ));
    let mut output = core.start();
    loop {
        match output {
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => return result,
        }
    }
}

/// A write machine that hands over its backup (or not), reports `done` of `total`, then sends one more frame.
fn write_progress(saved: bool, done: usize, total: usize) -> Script {
    let mut fed = Vec::new();
    if saved {
        fed.push(Action::SaveBackup(b"bk".to_vec()));
    }
    fed.extend([
        Action::Progress {
            step: "write_block".to_string(),
            done,
            total,
        },
        Action::Send(ident()),
        Action::Wait(500),
    ]);
    Script::new(Mode::Entered, fed)
}

#[test]
fn the_last_progress_of_a_write_after_its_backup_does_not_take_the_interrupt() {
    // the last progress after the backup: every write frame of its count was sent, so the session goes on to its end
    let mut link = Link::replying(vec![got(b"x", 5)]);
    link.interrupt = true;
    let end = write_session(pack(true), write_progress(true, 2, 2), &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(link.asks, 1);
    assert_eq!(frames(&link), [ident(), ident(), leave_frame()]);
    // an earlier progress of the write, and any progress before the backup, take it
    for (saved, done) in [(true, 1), (false, 2)] {
        let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
        link.interrupt = true;
        let e = write_session(pack(true), write_progress(saved, done, 2), &mut link).unwrap_err();
        let (inner, leave) = left(&e);
        assert!(matches!(inner, DriverError::Interrupted), "{saved} {done}");
        assert_eq!(leave, LeaveOutcome::Answered);
        assert_eq!(frames(&link), [ident(), leave_frame()]);
        assert!(link.sent.iter().all(|(p, _)| *p == GatePath::Write));
    }
    // a progress without a total is never the last one
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    link.interrupt = true;
    let e = write_session(pack(true), write_progress(true, 0, 0), &mut link).unwrap_err();
    assert!(matches!(left(&e).0, DriverError::Interrupted));
}

fn scripted_identify() -> Result<Box<dyn Machine>, rigpack_proto::ProtoError> {
    Ok(Box::new(progress_then_more()))
}

/// The identify core of `pack` with the scripted identify machine, on the test's link.
fn identify_on(interruptible: bool, link: &mut Link) -> Result<Identity, DriverError> {
    let pack = PackFns {
        identify: scripted_identify,
        ..pack(interruptible)
    };
    let mut core = Core::new(flow::identify(pack, None));
    let mut output = core.start();
    loop {
        match output {
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => return result,
        }
    }
}

#[test]
fn an_interrupted_identify_drops_the_batch_and_leaves_once_and_a_plain_one_goes_on() {
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    link.interrupt = true;
    let e = identify_on(true, &mut link).unwrap_err();
    assert_eq!(e.code(), "interrupted");
    let (inner, leave) = left(&e);
    assert!(matches!(inner, DriverError::Interrupted));
    assert_eq!(leave, LeaveOutcome::Answered);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    assert!(link.sent.iter().all(|(p, _)| *p == GatePath::Read));
    // the plain identify reads the raised handle as noted: the batch goes on
    let mut link = Link::replying(vec![got(b"x", 5)]);
    link.interrupt = true;
    let e = identify_on(false, &mut link).unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(link.asks, 1);
    assert_eq!(frames(&link), [ident(), ident(), leave_frame()]);
}

// ------------------------------------------------------------------ the pump's contract

#[test]
fn an_event_that_does_not_answer_the_step_ends_with_io_and_no_leave() {
    let gate = (pack(false).gate)(GatePath::Read, &tp_id(), &[]).unwrap();
    let mut core = Core::new(flow::exchange(
        pack(false),
        "read",
        GatePath::Read,
        String::new(),
        tp_id(),
        Held::Owned(Box::new(nak_after_entered())),
        gate,
        false,
        None,
    ));
    let mut link = Link::default();
    let mut output = core.start();
    let result = loop {
        match output {
            Output::Step(Step::Receive { .. }) => output = core.step(Event::Slept),
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => break result,
        }
    };
    let e = result.unwrap_err();
    assert_eq!(e.code(), "io");
    assert_eq!(e.leave(), None);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn an_event_that_does_not_answer_a_leave_step_ends_with_io() {
    for at_send in [true, false] {
        let gate = (pack(false).gate)(GatePath::Read, &tp_id(), &[]).unwrap();
        let mut core = Core::new(flow::exchange(
            pack(false),
            "read",
            GatePath::Read,
            String::new(),
            tp_id(),
            Held::Owned(Box::new(nak_after_entered())),
            gate,
            false,
            None,
        ));
        let mut link = Link::replying(vec![got(b"x", 5)]);
        let mut output = core.start();
        let result = loop {
            output = match output {
                Output::Step(Step::Send { .. }) if at_send && link.sent.len() == 1 => {
                    core.step(Event::Slept)
                }
                Output::Step(Step::Receive { .. }) if !at_send && link.sent.len() == 2 => {
                    core.step(Event::Slept)
                }
                Output::Step(step) => core.step(link.answer(step)),
                Output::End(result) => break result,
            };
        };
        assert_eq!(result.unwrap_err().code(), "io", "{at_send}");
    }
}

// ------------------------------------------------------------------ the interruptible entries

fn tc_options(name: &str) -> (DriverOptions, std::path::PathBuf) {
    let dir =
        std::env::temp_dir().join(format!("rigpack-leave-unit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let options = DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        ..DriverOptions::default()
    };
    (options, dir)
}

fn tc1a() -> Identity {
    TcGate::identity(&held()).unwrap()
}

#[test]
fn the_interruptible_stream_entries_run_as_the_plain_ones_until_the_handle_is_raised() {
    let (options, dir) = tc_options("stream");
    let driver = Driver::<TcGate>::new(options);
    let mut down = Arc::new(AtomicBool::new(false));
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let read = driver
        .read_interruptible(&tc1a(), &mut opener, &mut b.clock(), &mut down)
        .unwrap();
    assert_eq!(read.image, held());
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let written = driver
        .write_interruptible(edited(), &mut opener, &mut b.clock(), &mut down)
        .unwrap();
    assert!(matches!(written, crate::Report::Written(_)));
    // raised: a machine without a mode ends with `interrupted` and no leave, and nothing is installed
    let mut up = Arc::new(AtomicBool::new(true));
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let e = driver
        .read_interruptible(&tc1a(), &mut opener, &mut b.clock(), &mut up)
        .unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let e = driver
        .write_interruptible(edited(), &mut opener, &mut b.clock(), &mut up)
        .unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    assert_eq!(e.leave(), None);
    assert_eq!(b.write_frames(), 0);
    // the identify: the same identity and frames as the plain one, and with a raised handle the same frames but no
    // identity
    let plain = Bench::new(FakeRadio::new(held()));
    let mut opener = plain.clone();
    let want = driver.identify(&mut opener, &mut plain.clock()).unwrap();
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let got = driver
        .identify_interruptible(&mut opener, &mut b.clock(), &mut down)
        .unwrap();
    assert_eq!(got, want);
    assert_eq!(b.sent(), plain.sent());
    let b = Bench::new(FakeRadio::new(held()));
    let mut opener = b.clone();
    let e = driver
        .identify_interruptible(&mut opener, &mut b.clock(), &mut up)
        .unwrap_err();
    assert!(matches!(e, DriverError::Interrupted), "{e:?}");
    assert_eq!(b.sent(), plain.sent());
    assert_eq!(b.opens().len(), 1);
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ an uncertain enter outcome (R10.23)

/// A machine whose start sends its enter frame (the ident frame here) and reports its mode entering until an answer
/// it takes; `fed` is its answer to the first bytes.
fn entering(fed: Vec<Action>) -> Script {
    Script::new(Mode::Entering, fed)
}

#[test]
fn a_lost_enter_answer_sends_one_leave_frame_on_the_read_path_and_keeps_the_timeout() {
    // nothing answers the enter frame, nor the leave frame
    let mut link = Link::replying(vec![]);
    let end = read(entering(vec![]), &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(end.leave, Some(LeaveOutcome::Unanswered));
    assert_eq!(end.frames, 2);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
    assert!(link.sent.iter().all(|(p, _)| *p == GatePath::Read));
    let e = flow::failed("read", end).unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(e.leave(), Some(LeaveOutcome::Unanswered));
    // an answered leave frame is answered
    let mut link = Link::replying(vec![Event::Failed(IoError::Timeout), got(b"ok", 7)]);
    let end = read(entering(vec![]), &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(end.leave, Some(LeaveOutcome::Answered));
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn an_enter_answer_that_fails_its_check_or_is_unexpected_sends_one_leave_frame() {
    for reason in [Reason::Checksum, Reason::UnexpectedAnswer] {
        let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
        let end = read(entering(vec![Action::Failed(failure(reason))]), &mut link).unwrap();
        assert_eq!(end.outcome, Err(failure(reason)), "{reason:?}");
        assert_eq!(end.leave, Some(LeaveOutcome::Answered), "{reason:?}");
        assert_eq!(frames(&link), [ident(), leave_frame()], "{reason:?}");
    }
}

#[test]
fn a_clear_refusal_of_the_enter_sends_no_leave_frame() {
    // the machine took the answer as a refusal: its mode is not entered
    let mut machine = entering(vec![Action::Failed(failure(Reason::Nak))]);
    machine.fed_mode = Some(Mode::NotEntered);
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let end = read(machine, &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Nak)));
    assert_eq!(end.leave, None);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn a_disconnect_while_the_enter_answer_is_awaited_hands_the_leave_frame_once_to_the_same_link() {
    let mut link = Link::replying(vec![Event::Failed(IoError::Disconnected)]);
    let e = read(entering(vec![]), &mut link).unwrap_err();
    assert_eq!(e.code(), "machine-failed");
    assert_eq!(left(&e).1, LeaveOutcome::Unsent);
    assert_eq!(link.refused, 1);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn a_failed_send_of_the_enter_frame_sends_one_leave_frame_and_keeps_the_error() {
    // the link had the enter frame in its hands: some of it may have reached the radio
    let mut link = Link::replying(vec![got(b"ok", 7)]);
    link.first_send = Some(IoError::Io {
        operation: "write".to_string(),
        source: std::io::Error::other("test"),
    });
    let e = read(entering(vec![]), &mut link).unwrap_err();
    assert_eq!(e.code(), "io");
    assert_eq!(left(&e).1, LeaveOutcome::Answered);
    assert_eq!(link.refused, 1);
    assert_eq!(frames(&link), [leave_frame()]);
}

#[test]
fn an_interrupt_while_entering_sends_one_leave_frame() {
    let mut machine = progress_then_more();
    machine.started = Mode::Entering;
    machine.gone_mode = Mode::Entering;
    let mut link = Link::replying(vec![got(b"x", 5), got(b"ok", 7)]);
    link.interrupt = true;
    let e = session(pack(true), GatePath::Read, machine, &mut link).unwrap_err();
    assert_eq!(e.code(), "interrupted");
    let (inner, leave) = left(&e);
    assert!(matches!(inner, DriverError::Interrupted), "{inner:?}");
    assert_eq!(leave, LeaveOutcome::Answered);
    assert_eq!(frames(&link), [ident(), leave_frame()]);
}

#[test]
fn an_enter_frame_the_gate_refuses_gets_no_leave_frame() {
    // a frame the read path refuses as the enter frame: nothing reaches the link
    let mut machine = entering(vec![]);
    machine.first = message(cmd::LEAVE, mode::UNSAFE_LEAVE, 0, 0, &[]);
    let mut link = Link::replying(vec![]);
    let e = read(machine, &mut link).unwrap_err();
    assert!(matches!(e, DriverError::GateRefused { .. }), "{e:?}");
    assert_eq!(e.leave(), None);
    assert!(link.sent.is_empty());
    assert_eq!(link.refused, 0);
}

#[test]
fn a_session_that_ends_before_the_enter_frame_reaches_the_link_gets_no_leave_frame() {
    // a failure of the machine in its first batch, ahead of its enter frame, ends the session before any send
    struct Early(Script);
    impl Machine for Early {
        fn start(&mut self, now: Millis) -> Vec<Action> {
            self.0.start(now);
            vec![
                Action::Failed(failure(Reason::Timeout)),
                Action::Send(ident()),
            ]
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
    }
    let mut link = Link::default();
    let gate = (pack(false).gate)(GatePath::Read, &tp_id(), &[]).unwrap();
    let mut core = Core::new(flow::exchange(
        pack(false),
        "read",
        GatePath::Read,
        String::new(),
        tp_id(),
        Held::Owned(Box::new(Early(entering(vec![])))),
        gate,
        false,
        None,
    ));
    let mut output = core.start();
    let end = loop {
        match output {
            Output::Step(step) => output = core.step(link.answer(step)),
            Output::End(result) => break result,
        }
    };
    let end = end.unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(end.leave, None);
    assert!(link.sent.is_empty());
}

#[test]
fn a_leave_frame_the_gate_refuses_after_a_lost_enter_answer_is_refused_and_the_timeout_stays() {
    let mut machine = entering(vec![]);
    machine.leave = Some(LeaveFrame {
        frame: message(cmd::LEAVE, mode::UNSAFE_LEAVE, 0, 0, &[]),
        step: "leave".to_string(),
        timeout_ms: TIMEOUT,
    });
    let mut link = Link::replying(vec![]);
    let end = read(machine, &mut link).unwrap();
    assert_eq!(end.outcome, Err(failure(Reason::Timeout)));
    assert_eq!(end.leave, Some(LeaveOutcome::Refused));
    assert_eq!(end.frames, 1);
    assert_eq!(frames(&link), [ident()]);
}

#[test]
fn a_machine_that_reports_entering_only_after_its_frame_was_sent_gets_no_leave_frame() {
    // the mode at the hand-over counts: a frame sent while not entered does not make a later entering mode count
    let mut machine = Script::new(Mode::NotEntered, vec![]);
    machine.fed_mode = Some(Mode::Entering);
    machine.fed = vec![Action::Failed(failure(Reason::Nak))];
    let mut link = Link::replying(vec![got(b"x", 5)]);
    let end = read(machine, &mut link).unwrap();
    assert_eq!(end.leave, None);
    assert_eq!(frames(&link), [ident()]);
}
