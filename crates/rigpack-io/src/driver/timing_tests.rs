//! The declared timing and the bounded block-read retry of the session core (SPEC G3, R10; schema 0.3.9, capabilities
//! P23 and P24), driven by hand: no transport, no wall clock. A test-side hand answers every step from the toyclone
//! fake radio on a virtual clock, lets answers come late or get lost, and records every send with its time.

use std::collections::VecDeque;
use std::path::PathBuf;

use serde_json::json;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{
    clone_read, clone_read_timed, clone_write, clone_write_timed, live_set, live_set_paced,
};
use rigpack_proto::{
    Action, DriverPack, GatePath, ImagePolicy, Machine, Millis, Outcome, PurgeDecl, Reason, Repeat,
};

use super::step::{self, Event, Output, Step};
use super::{SessionEnd, SessionPath};
use crate::tests::bench::{edited, held};
use crate::{Control, DriverError, IoError};

/// Made-up stray bytes of a noisy line.
const STRAY: [u8; 3] = [0xDE, 0xAD, 0x7F];

/// A send the hand saw: when it went out, its bytes and path, and when the answer before it arrived.
#[derive(Debug, Clone)]
struct Sent {
    at: Millis,
    bytes: Vec<u8>,
    path: GatePath,
    after_answer: Millis,
}

/// The test-side answers.
struct Hand {
    radio: FakeRadio,
    now: Millis,
    /// Answers on their way: at this time on the clock.
    pending: VecDeque<(Millis, Vec<u8>)>,
    /// Copies of the start answer that travel with the next answer.
    carry: Vec<u8>,
    /// Bytes the line delivers by themselves.
    inbound: VecDeque<(Millis, Vec<u8>)>,
    /// The sends (1 for the first) whose answers are lost.
    lose: Vec<usize>,
    last_answer: Millis,
    sends: Vec<Sent>,
    log: Vec<String>,
}

impl Hand {
    fn new(radio: FakeRadio) -> Hand {
        Hand {
            radio,
            now: 0,
            pending: VecDeque::new(),
            carry: Vec::new(),
            inbound: VecDeque::new(),
            lose: Vec::new(),
            last_answer: 0,
            sends: Vec::new(),
            log: Vec::new(),
        }
    }

    fn losing(mut self, sends: &[usize]) -> Hand {
        self.lose = sends.to_vec();
        self
    }

    fn stray(mut self, at: Millis, bytes: &[u8]) -> Hand {
        self.inbound.push_back((at, bytes.to_vec()));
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
            other => panic!("a session emits no {other:?}"),
        };
        self.log.push(label);
        match step {
            Step::Sleep(ms) => {
                self.now += ms;
                Event::Slept
            }
            Step::Clock => Event::Tick { now: self.now },
            Step::Send { frame, not_before } => {
                self.now = self.now.max(not_before);
                self.sends.push(Sent {
                    at: self.now,
                    bytes: frame.bytes().to_vec(),
                    path: frame.path(),
                    after_answer: self.last_answer,
                });
                let answer = self.radio.answer(frame.bytes());
                let delay = self.radio.answer_delay();
                if let Some(answer) = answer.filter(|_| !self.lose.contains(&self.sends.len())) {
                    let mut bytes = std::mem::take(&mut self.carry);
                    bytes.extend(answer);
                    self.pending.push_back((self.now + delay, bytes));
                }
                self.carry = self.radio.take_copies().concat();
                Event::Sent { now: self.now }
            }
            Step::Receive { deadline } => {
                let next = [self.pending.front(), self.inbound.front()]
                    .into_iter()
                    .flatten()
                    .map(|(at, _)| *at)
                    .min();
                match next {
                    Some(at) if at <= deadline => {
                        let from_radio = self.pending.front().is_some_and(|(a, _)| *a == at);
                        let queue = if from_radio {
                            &mut self.pending
                        } else {
                            &mut self.inbound
                        };
                        let (_, bytes) = queue.pop_front().unwrap();
                        self.now = self.now.max(at);
                        if from_radio {
                            self.last_answer = self.now;
                        }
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
            Step::Map(_) => Event::Requests(Vec::new()),
            Step::Control(control) => {
                if let Control::Line(settings) = control.into_control() {
                    self.radio.set_line_rate(settings.rate);
                }
                Event::Applied
            }
            _ => unreachable!(),
        }
    }

    fn run(
        &mut self,
        path: SessionPath,
        machine: &mut dyn Machine,
    ) -> Result<SessionEnd, DriverError> {
        let identity = TcGate::identity(&held()).unwrap();
        let mut core = step::session::<TcGate>("timing", path, &identity, machine);
        let mut output = core.start();
        loop {
            match output {
                Output::End(result) => return result,
                Output::Step(Step::Progress(_)) => output = core.step(Event::Noted),
                Output::Step(step) => output = core.step(self.answer(step)),
            }
        }
    }

    fn read(&mut self, machine: &mut dyn Machine) -> Result<SessionEnd, DriverError> {
        self.run(SessionPath::Read, machine)
    }

    fn frames(&self) -> Vec<Vec<u8>> {
        self.sends.iter().map(|s| s.bytes.clone()).collect()
    }
}

/// A saved backup of `held()` in a scratch folder of this test, removed after `f`.
fn with_backup<T>(name: &str, f: impl FnOnce(&super::SavedBackup) -> T) -> T {
    let dir: PathBuf =
        std::env::temp_dir().join(format!("rigpack-timing-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let identity = TcGate::identity(&held()).unwrap();
    let saved = super::save_backup::<TcGate>(&dir, &identity, &held()).unwrap();
    let out = f(&saved);
    std::fs::remove_dir_all(&dir).unwrap();
    out
}

fn approved() -> rigpack_proto::ApprovedImage {
    ImagePolicy::<TcGate>::load()
        .unwrap()
        .approve(&held(), edited())
        .unwrap()
}

/// A machine with a pause and a repeat of the test's choosing in place of its own.
struct Declared<M: Machine> {
    machine: M,
    pause: Millis,
    repeat: Option<Repeat>,
}

impl<M: Machine> Machine for Declared<M> {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        self.machine.start(now)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        self.machine.feed(bytes, now)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        self.machine.tick(now)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        self.machine.disconnected()
    }
    fn purge(&self) -> Option<PurgeDecl> {
        self.machine.purge()
    }
    fn pause_before_send(&mut self) -> Millis {
        self.pause.max(self.machine.pause_before_send())
    }
    fn take_repeat(&mut self) -> Option<Repeat> {
        self.repeat.take().or_else(|| self.machine.take_repeat())
    }
}

#[test]
fn a_session_without_declarations_sleeps_drains_and_repeats_nothing() {
    let mut h = Hand::new(FakeRadio::new(held()));
    let mut m = clone_read().unwrap();
    assert_eq!(m.pause_before_send(), 0);
    assert_eq!(m.take_repeat(), None);
    let end = h.read(&mut m).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert!(end.discarded.is_empty());
    assert!(!h.log.iter().any(|l| l.starts_with("sleep")));
    let frames = h.frames();
    for (i, f) in frames.iter().enumerate() {
        assert!(!frames[..i].contains(f), "frame {i} twice");
    }
}

#[test]
fn a_slow_first_answer_is_waited_for_only_with_the_declaration() {
    let radio = || FakeRadio::new(held()).with_first_answer_delay(1000);
    let mut h = Hand::new(radio());
    let end = h.read(&mut clone_read_timed().unwrap()).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    let mut plain = Hand::new(FakeRadio::new(held()));
    plain.read(&mut clone_read().unwrap()).unwrap();
    assert_eq!(h.frames(), plain.frames());

    let mut h = Hand::new(radio());
    let failure = h
        .read(&mut clone_read().unwrap())
        .unwrap()
        .outcome
        .unwrap_err();
    assert_eq!(
        (failure.reason, failure.step.as_str()),
        (Reason::Timeout, "ident")
    );
    assert_eq!(h.sends.len(), 1);
}

#[test]
fn a_lost_block_answer_is_drained_paused_and_repeated_once_with_the_same_bytes() {
    let mut plain = Hand::new(FakeRadio::new(held()));
    plain.read(&mut clone_read().unwrap()).unwrap();
    // the answer to the third send (the second block read) is lost; a stray byte run arrives during the drain
    let mut h = Hand::new(FakeRadio::new(held()))
        .losing(&[3])
        .stray(5000, &STRAY);
    let mut m = clone_read_timed().unwrap();
    let end = h.read(&mut m).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    let frames = h.frames();
    assert_eq!(frames.len(), plain.frames().len() + 1);
    assert_eq!(frames[2], frames[3], "the repeat sends the same bytes");
    let mut once = frames.clone();
    once.remove(3);
    assert_eq!(once, plain.frames());
    assert!(h.sends.iter().all(|s| s.path == GatePath::Read));
    // between the lost answer and the repeat: the timeout, the drain and the pause, nothing else
    let sends: Vec<usize> = (0..h.log.len())
        .filter(|&i| h.log[i].starts_with("send"))
        .collect();
    assert_eq!(
        h.log[sends[2] + 1..sends[3]],
        ["receive", "clock", "clock", "receive", "sleep 50"]
    );
    assert!(h.sends[3].at >= h.sends[2].at + 50);
    assert!(end.discarded.is_empty(), "the stray run came later");
    assert_eq!(h.log.iter().filter(|l| l.starts_with("sleep")).count(), 1);

    // stray bytes that arrive during the drain (its window ends at the pause before the repeat) are kept from the
    // machine, like those of a purge drain
    let in_drain = h.sends[3].at - 50 - 10;
    let mut h = Hand::new(FakeRadio::new(held()))
        .losing(&[3])
        .stray(in_drain, &STRAY);
    let end = h.read(&mut clone_read_timed().unwrap()).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert_eq!(end.discarded, [STRAY.to_vec()]);
    assert_eq!(h.frames(), frames);
}

#[test]
fn a_block_lost_more_often_than_the_limit_ends_with_its_last_failure_after_three_sends() {
    let mut plain = Hand::new(FakeRadio::new(held())).losing(&[3]);
    let expected = plain
        .read(&mut clone_read().unwrap())
        .unwrap()
        .outcome
        .unwrap_err();
    assert_eq!(expected.reason, Reason::Timeout);
    let mut h = Hand::new(FakeRadio::new(held())).losing(&[3, 4, 5]);
    let failure = h
        .read(&mut clone_read_timed().unwrap())
        .unwrap()
        .outcome
        .unwrap_err();
    assert_eq!(failure, expected, "same reason, step and address");
    let frames = h.frames();
    assert_eq!(frames.len(), 5);
    assert_eq!(frames.iter().filter(|f| **f == frames[2]).count(), 3);
    assert_eq!(h.log.iter().filter(|l| *l == "sleep 50").count(), 2);
}

#[test]
fn a_repeated_frame_the_gate_refuses_is_never_sent_nor_drained_for() {
    struct Unlisted;
    impl Machine for Unlisted {
        fn start(&mut self, now: Millis) -> Vec<Action> {
            vec![Action::Send(vec![0xEE, 0x01]), Action::Wait(now + 10)]
        }
        fn feed(&mut self, _: &[u8], _: Millis) -> Vec<Action> {
            Vec::new()
        }
        fn tick(&mut self, _: Millis) -> Vec<Action> {
            Vec::new()
        }
        fn disconnected(&mut self) -> Vec<Action> {
            Vec::new()
        }
    }
    let mut h = Hand::new(FakeRadio::new(held()));
    let mut m = Declared {
        machine: Unlisted,
        pause: 0,
        repeat: Some(Repeat {
            window_ms: 20,
            pause_ms: 50,
        }),
    };
    let e = h.read(&mut m).unwrap_err();
    assert!(matches!(e, DriverError::GateRefused { .. }), "{e:?}");
    assert_eq!(h.log, ["clock"]);
}

#[test]
fn a_repeat_after_a_line_setting_keeps_both_the_drain_and_the_purge() {
    // a repeat and a purge before the same frame: the drain and pause of the repeat, then the purge
    let mut h = Hand::new(FakeRadio::new(held()));
    let mut m = Declared {
        machine: Purging(clone_read().unwrap()),
        pause: 0,
        repeat: Some(Repeat {
            window_ms: 20,
            pause_ms: 0,
        }),
    };
    let end = h.read(&mut m).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    let first = h.log.iter().position(|l| l.starts_with("send")).unwrap();
    assert_eq!(
        h.log[first - 6..first],
        [
            "clock",
            "receive",
            "clock",
            "receive",
            "map purge",
            "control purge"
        ]
    );
    assert!(
        !h.log.iter().any(|l| l.starts_with("sleep")),
        "no pause of 0"
    );
}

/// A machine that purges after open.
struct Purging<M: Machine>(M);

impl<M: Machine> Machine for Purging<M> {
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
        Some(PurgeDecl {
            after_open: true,
            after_rate_change: false,
            before_send: false,
            window_ms: 20,
            reset: None,
        })
    }
}

#[test]
fn a_write_session_with_a_lost_backup_answer_repeats_nothing_and_sends_no_write_frame() {
    let mut h = Hand::new(FakeRadio::new(held()).lose_block_answer(1));
    let end = with_backup("lost-backup", |saved| {
        h.run(
            SessionPath::Write(saved),
            &mut clone_write_timed(approved()).unwrap(),
        )
    })
    .unwrap();
    let failure = end.outcome.unwrap_err();
    assert_eq!(failure.reason, Reason::Timeout);
    let mut read = Hand::new(FakeRadio::new(held()));
    read.read(&mut clone_read().unwrap()).unwrap();
    assert_eq!(
        h.frames(),
        read.frames()[..2],
        "the ident and the first backup read"
    );
    assert!(!h.log.iter().any(|l| l.starts_with("sleep")));
    assert!(end.discarded.is_empty());
}

#[test]
fn a_lost_write_acknowledgement_ends_the_write_after_one_send_of_that_frame() {
    let mut read = Hand::new(FakeRadio::new(held()));
    read.read(&mut clone_read().unwrap()).unwrap();
    let first_write = read.sends.len() + 1;
    let mut h = Hand::new(FakeRadio::new(held())).losing(&[first_write]);
    let end = with_backup("lost-ack", |saved| {
        h.run(
            SessionPath::Write(saved),
            &mut clone_write_timed(approved()).unwrap(),
        )
    })
    .unwrap();
    assert_eq!(end.outcome.unwrap_err().reason, Reason::Timeout);
    let frames = h.frames();
    assert_eq!(frames.len(), first_write);
    for (i, f) in frames.iter().enumerate() {
        assert!(!frames[..i].contains(f), "frame {i} twice");
    }
    assert_eq!(h.sends[first_write - 1].path, GatePath::Write);
}

#[test]
fn the_end_frame_of_a_timed_write_keeps_its_pause_and_the_frames_stay_the_same() {
    let (timed, plain) = with_backup("end-pause", |saved| {
        let mut timed = Hand::new(FakeRadio::new(held()));
        let end = timed
            .run(
                SessionPath::Write(saved),
                &mut clone_write_timed(approved()).unwrap(),
            )
            .unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Completed));
        let mut plain = Hand::new(FakeRadio::new(held()));
        plain
            .run(
                SessionPath::Write(saved),
                &mut clone_write(approved()).unwrap(),
            )
            .unwrap();
        (timed, plain)
    });
    assert_eq!(timed.frames(), plain.frames());
    let last = timed.sends.last().unwrap();
    assert_eq!(last.bytes, b"TCEND\r\n");
    assert!(last.at >= last.after_answer + 30, "{last:?}");
    let plain_last = plain.sends.last().unwrap();
    assert!(plain_last.at < plain_last.after_answer + 30);
    // every other frame of the timed write keeps only the spacing of the line
    for pair in timed.sends[..timed.sends.len() - 1].windows(2) {
        assert!(pair[1].at < pair[1].after_answer + 30, "{pair:?}");
    }
}

#[test]
fn a_paced_live_set_keeps_its_pause_between_two_sets() {
    let pairs = [("volume", json!(3)), ("squelch", json!(4))];
    let (paced, plain) = with_backup("live-pause", |saved| {
        let mut paced = Hand::new(FakeRadio::new(held()));
        let end = paced
            .run(
                SessionPath::Write(saved),
                &mut live_set_paced(&pairs).unwrap(),
            )
            .unwrap();
        assert!(end.outcome.is_ok(), "{:?}", end.outcome);
        let mut plain = Hand::new(FakeRadio::new(held()));
        plain
            .run(SessionPath::Write(saved), &mut live_set(&pairs).unwrap())
            .unwrap();
        (paced, plain)
    });
    assert_eq!(paced.frames(), plain.frames());
    assert_eq!(paced.frames().len(), 2);
    let second = &paced.sends[1];
    assert!(second.at >= second.after_answer + 20, "{second:?}");
    let plain_second = &plain.sends[1];
    assert!(plain_second.at < plain_second.after_answer + 20);
}

#[test]
fn with_a_pause_and_the_line_spacing_the_longer_wait_is_kept() {
    // the toyclone line keeps 10 ms between two sends
    for (pause, gap) in [(5, 10), (25, 25)] {
        let mut h = Hand::new(FakeRadio::new(held()));
        let mut m = Declared {
            machine: clone_read().unwrap(),
            pause,
            repeat: None,
        };
        let end = h.read(&mut m).unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(held())));
        let mut plain = Hand::new(FakeRadio::new(held()));
        plain.read(&mut clone_read().unwrap()).unwrap();
        assert_eq!(h.frames(), plain.frames());
        for pair in h.sends.windows(2) {
            assert_eq!(pair[1].at - pair[0].at, gap, "pause {pause}: {pair:?}");
        }
    }
}

#[test]
fn copies_of_the_start_answer_are_dropped_within_the_limit_only_with_the_declaration() {
    let mut clean = Hand::new(FakeRadio::new(held()));
    clean.read(&mut clone_read().unwrap()).unwrap();
    // the two copies travel with the answer to the first block read
    let mut h = Hand::new(FakeRadio::new(held()).repeat_ident(2));
    let end = h.read(&mut clone_read_timed().unwrap()).unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert_eq!(h.frames(), clean.frames());

    let mut h = Hand::new(FakeRadio::new(held()).repeat_ident(3));
    let failure = h
        .read(&mut clone_read_timed().unwrap())
        .unwrap()
        .outcome
        .unwrap_err();
    assert_eq!(failure.reason, Reason::UnexpectedAnswer);
    assert_eq!(h.sends.len(), 2);

    let mut h = Hand::new(FakeRadio::new(held()).repeat_ident(1));
    let failure = h
        .read(&mut clone_read().unwrap())
        .unwrap()
        .outcome
        .unwrap_err();
    assert_eq!(failure.reason, Reason::UnexpectedAnswer);
}
