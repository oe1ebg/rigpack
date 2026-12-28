//! A session bound that an accepted answer narrows on the read path (SPEC G3, R10.22, ADR 0055): a machine reports
//! `(bound, value)` after an answer, and the session core rebuilds the read gate of that session with the bound at
//! the smaller of the bound in force and the value. The runs go through the public session loop
//! ([`rigpack_io::run_session`]) behind the toyclone gate, with a scripted machine and a link that records what it
//! was given.

use std::collections::VecDeque;
use std::fs;

use rigpack_io::{
    run_session, save_backup, Clock, Control, DriverError, IoError, SessionEnd, SessionLink,
    SessionPath,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{TcHooks, IMAGE_LENGTH};
use rigpack_proto::{
    Action, Block, BlockHooks, GatePath, GatedFrame, Machine, Millis, Outcome, Refusal,
};

use super::harness::radio_identity;

/// A machine that sends the frames of its script one batch at a time. After each answer it reports the next
/// scripted bound, if any, and sends its next frame; after the last frame it ends with `Done`.
struct Announcer {
    frames: VecDeque<Vec<u8>>,
    announces: VecDeque<Option<(&'static str, u64)>>,
    pending: Option<(&'static str, u64)>,
}

impl Announcer {
    fn new(frames: Vec<Vec<u8>>, announces: Vec<Option<(&'static str, u64)>>) -> Announcer {
        Announcer {
            frames: frames.into(),
            announces: announces.into(),
            pending: None,
        }
    }

    fn next(&mut self) -> Vec<Action> {
        match self.frames.pop_front() {
            Some(f) => vec![Action::Send(f)],
            None => vec![Action::Done(Outcome::Completed)],
        }
    }
}

impl Machine for Announcer {
    fn start(&mut self, _now: Millis) -> Vec<Action> {
        self.next()
    }
    fn feed(&mut self, _bytes: &[u8], _now: Millis) -> Vec<Action> {
        self.pending = self.announces.pop_front().flatten();
        self.next()
    }
    fn tick(&mut self, _now: Millis) -> Vec<Action> {
        vec![Action::Done(Outcome::Completed)]
    }
    fn disconnected(&mut self) -> Vec<Action> {
        vec![Action::Done(Outcome::Completed)]
    }
    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.pending.take()
    }
}

/// A link that answers every frame with one byte and records the frames it was given.
#[derive(Default)]
struct Answering {
    sent: Vec<Vec<u8>>,
    unanswered: usize,
}

impl SessionLink for Answering {
    fn send(&mut self, frame: GatedFrame) -> Result<(), IoError> {
        self.sent.push(frame.bytes().to_vec());
        self.unanswered += 1;
        Ok(())
    }
    fn recv(&mut self, _deadline: Millis) -> Result<Vec<u8>, IoError> {
        if self.unanswered == 0 {
            return Err(IoError::Timeout);
        }
        self.unanswered -= 1;
        Ok(vec![0xAA])
    }
    fn now(&self) -> Millis {
        0
    }
    fn apply(&mut self, _control: Control) -> Result<(), IoError> {
        Ok(())
    }
}

struct NoClock;

impl Clock for NoClock {
    fn sleep(&mut self, _ms: Millis) {}
}

fn read_frame(address: u32, length: usize) -> Vec<u8> {
    TcHooks.read_request(&Block { address, length })
}

/// The static `image_length` of the recorded radio.
fn static_bound() -> u64 {
    radio_identity().size as u64
}

fn run_read(
    frames: Vec<Vec<u8>>,
    announces: Vec<Option<(&'static str, u64)>>,
) -> (Result<SessionEnd, DriverError>, Vec<Vec<u8>>) {
    let mut link = Answering::default();
    let result = run_session::<TcGate>(
        "read",
        SessionPath::Read,
        &radio_identity(),
        &mut Announcer::new(frames, announces),
        &mut link,
        &mut NoClock,
    );
    (result, link.sent)
}

fn refused_on_bound(e: &DriverError) -> bool {
    matches!(
        e,
        DriverError::GateRefused {
            path: GatePath::Read,
            refusal: Refusal::BoundExceeded { bound, .. }
        } if bound == IMAGE_LENGTH
    )
}

fn completed(r: &Result<SessionEnd, DriverError>) -> bool {
    matches!(r, Ok(end) if end.outcome == Ok(Outcome::Completed))
}

#[test]
fn an_answer_narrows_the_bound_and_a_block_read_past_it_is_refused_and_never_sent() {
    assert!(static_bound() > 768);
    // a block that ends at the announced value is admitted; one that ends a block later is refused
    let frames = vec![
        read_frame(0, 256),
        read_frame(256, 256),
        read_frame(512, 256),
    ];
    let (result, sent) = run_read(frames.clone(), vec![Some((IMAGE_LENGTH, 512)), None]);
    let e = result.unwrap_err();
    assert!(refused_on_bound(&e), "{e:?}");
    assert_eq!(sent, frames[..2], "the frame past the bound never left");
    // the same script without the announcement reads on
    let (result, sent) = run_read(frames.clone(), vec![None, None]);
    assert!(completed(&result), "{result:?}");
    assert_eq!(sent, frames);
}

#[test]
fn an_announced_value_above_the_bound_in_force_changes_nothing() {
    let n = static_bound();
    let last = n as u32 - 256;
    let (result, sent) = run_read(
        vec![read_frame(0, 256), read_frame(last, 256)],
        vec![Some((IMAGE_LENGTH, n + 1000))],
    );
    assert!(completed(&result), "{result:?}");
    assert_eq!(sent.len(), 2);
    // one byte past the static bound is still refused
    let (result, sent) = run_read(
        vec![read_frame(0, 256), read_frame(last + 1, 256)],
        vec![Some((IMAGE_LENGTH, n + 1000))],
    );
    // (the dictionary's own range ends there too, so the gate refuses it whatever the bound says)
    assert_eq!(result.unwrap_err().code(), "gate-refused");
    assert_eq!(sent.len(), 1);
}

#[test]
fn a_second_announcement_only_narrows_further() {
    // 512, then 1024: the bound stays 512
    let (result, sent) = run_read(
        vec![
            read_frame(0, 256),
            read_frame(256, 256),
            read_frame(512, 256),
        ],
        vec![Some((IMAGE_LENGTH, 512)), Some((IMAGE_LENGTH, 1024))],
    );
    assert!(refused_on_bound(&result.unwrap_err()));
    assert_eq!(sent.len(), 2);
    // 1024, then 512: the bound is 512
    let (result, sent) = run_read(
        vec![
            read_frame(0, 256),
            read_frame(768, 256),
            read_frame(512, 256),
        ],
        vec![Some((IMAGE_LENGTH, 1024)), Some((IMAGE_LENGTH, 512))],
    );
    assert!(refused_on_bound(&result.unwrap_err()));
    assert_eq!(sent.len(), 2);
}

#[test]
fn a_bound_the_static_session_lacks_is_not_added() {
    let n = static_bound();
    let (result, sent) = run_read(
        vec![read_frame(0, 256), read_frame(n as u32 - 256, 256)],
        vec![Some(("no_such_bound", 10))],
    );
    assert!(completed(&result), "{result:?}");
    assert_eq!(sent.len(), 2);
}

#[test]
fn the_narrowing_lasts_for_one_session() {
    let n = static_bound();
    let last = read_frame(n as u32 - 256, 256);
    let (result, _) = run_read(
        vec![read_frame(0, 256), last.clone()],
        vec![Some((IMAGE_LENGTH, 512))],
    );
    assert!(refused_on_bound(&result.unwrap_err()));
    // the next session of the run runs behind the static session again
    let (result, sent) = run_read(vec![read_frame(0, 256), last.clone()], vec![None]);
    assert!(completed(&result), "{result:?}");
    assert_eq!(sent[1], last);
}

#[test]
fn a_narrowing_keeps_every_other_rule_of_the_read_gate() {
    // a write frame stays refused on the read path, and for the same reason as without a narrowing
    let write = TcHooks.write_frame(
        &Block {
            address: 0,
            length: 256,
        },
        &[0; 256],
    );
    let plain = run_read(vec![write.clone()], vec![]).0.unwrap_err();
    let (result, sent) = run_read(
        vec![read_frame(0, 256), write],
        vec![Some((IMAGE_LENGTH, 512))],
    );
    let e = result.unwrap_err();
    assert_eq!(e.to_string(), plain.to_string());
    assert_eq!(sent.len(), 1);
}

#[test]
fn an_answer_report_narrows_nothing_on_the_write_path() {
    let identity = radio_identity();
    let dir = std::env::temp_dir().join(format!("rigpack-answer-bound-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let image = fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toyclone/files/image_a_basic.tcimg"),
    )
    .unwrap();
    let saved = save_backup::<TcGate>(&dir, &identity, &image).unwrap();
    let write = TcHooks.write_frame(
        &Block {
            address: 512,
            length: 256,
        },
        &[0; 256],
    );
    let mut link = Answering::default();
    let result = run_session::<TcGate>(
        "write",
        SessionPath::Write(&saved),
        &identity,
        &mut Announcer::new(
            vec![read_frame(0, 256), write.clone()],
            vec![Some((IMAGE_LENGTH, 256))],
        ),
        &mut link,
        &mut NoClock,
    );
    fs::remove_dir_all(&dir).unwrap();
    assert!(completed(&result), "{result:?}");
    assert_eq!(link.sent[1], write);
}
