//! The radio-started clone read (schema 0.3.10, capability P25).

use serde_json::{json, Value};

use crate::action::{Action, Outcome, Reason};
use crate::radio_clone::{RadioStarted, RadioStartedHooks, MAX_FIRST_FRAME_MS, WAIT_STEP};
use crate::testkit::{demo_json, sum};
use crate::{AnswerError, Block, Machine, ProtoError, Protocol};

fn sequence() -> Value {
    json!({
        "key": "demo_rs",
        "kind": "radio_started_clone",
        "steps": ["read_block"],
        "radio_started": {
            "first_frame_ms": 1000,
            "data_step": "read_block",
            "evidence": "?",
            "source": ["capture"]
        },
        "evidence": "?",
        "source": ["capture"]
    })
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = Value::from("0.3.10");
    v["sequences"].as_array_mut().unwrap().push(sequence());
    edit(&mut v);
    Protocol::from_value(&v)
}

fn last(v: &mut Value) -> &mut Value {
    v["sequences"].as_array_mut().unwrap().last_mut().unwrap()
}

fn refusal(r: Result<Protocol, ProtoError>) -> String {
    match r {
        Err(ProtoError::Spec { step, message }) => format!("{step}: {message}"),
        other => panic!("expected a spec error, got {:?}", other.map(|_| ())),
    }
}

/// Data frame `41 len+1 addr data.. chk`, acknowledgement `06 addr`.
struct Hooks;

impl RadioStartedHooks for Hooks {
    fn data_answer(&self, b: &Block, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        let (body, chk) = f.split_at(f.len() - 1);
        if body[0] != 0x41 {
            return Err(AnswerError::Unexpected);
        }
        if sum(body) != chk[0] {
            return Err(AnswerError::Checksum);
        }
        if body[2] != b.address as u8 {
            return Err(AnswerError::Unexpected);
        }
        Ok(body[3..].to_vec())
    }

    fn acknowledgement(&self, b: &Block) -> Vec<u8> {
        vec![0x06, b.address as u8]
    }
}

fn frame(addr: u8, data: &[u8]) -> Vec<u8> {
    let mut f = vec![0x41, data.len() as u8 + 1, addr];
    f.extend_from_slice(data);
    f.push(sum(&f));
    f
}

fn image() -> Vec<u8> {
    (0..10u8).map(|i| i * 3 + 1).collect()
}

fn frames(img: &[u8]) -> Vec<Vec<u8>> {
    [(0usize, 4usize), (4, 4), (8, 2)]
        .iter()
        .map(|&(a, l)| frame(a as u8, &img[a..a + l]))
        .collect()
}

fn machine() -> RadioStarted<Hooks> {
    RadioStarted::read(&with(|_| {}).unwrap(), "demo_rs", Hooks).unwrap()
}

fn sends(actions: &[Action]) -> Vec<Vec<u8>> {
    actions
        .iter()
        .filter_map(|a| match a {
            Action::Send(f) => Some(f.clone()),
            _ => None,
        })
        .collect()
}

/// Run the machine against a radio that sends its frames by itself, `chunk` bytes at a time.
fn run(chunk: usize) -> (Vec<Action>, Vec<Vec<u8>>) {
    let img = image();
    let mut m = machine();
    let mut all = m.start(0);
    let mut acks = Vec::new();
    for (i, f) in frames(&img).iter().enumerate() {
        for part in f.chunks(chunk) {
            let out = m.feed(part, 10 + i as u64);
            acks.extend(sends(&out));
            all.extend(out);
        }
    }
    (all, acks)
}

#[test]
fn a_radio_started_sequence_loads_and_the_declaration_is_readable() {
    let p = with(|_| {}).unwrap();
    let q = p
        .sequence("demo_rs", crate::plan::SequenceKind::RadioStartedClone)
        .unwrap();
    let d = q.radio_started.as_ref().unwrap();
    assert_eq!(
        (d.first_frame_ms, d.data_step.as_str()),
        (1000, "read_block")
    );
}

#[test]
fn the_loader_refuses_each_bad_declaration_and_names_the_sequence() {
    let old = refusal(with(|v| v["schema_version"] = Value::from("0.3.9")));
    assert!(
        old.starts_with("demo_rs:") && old.contains("0.3.10"),
        "{old}"
    );
    let missing = refusal(with(|v| {
        last(v).as_object_mut().unwrap().remove("radio_started");
    }));
    assert!(missing.starts_with("demo_rs:") && missing.contains("radio_started"));
    for ms in [0u64, MAX_FIRST_FRAME_MS + 1] {
        let m = refusal(with(|v| {
            last(v)["radio_started"]["first_frame_ms"] = Value::from(ms)
        }));
        assert!(
            m.starts_with("demo_rs:") && m.contains("first_frame_ms"),
            "{m}"
        );
    }
    let other = refusal(with(|v| last(v)["kind"] = Value::from("block_clone")));
    assert!(other.starts_with("demo_rs:") && other.contains("radio_started_clone"));
    let step = refusal(with(|v| {
        last(v)["radio_started"]["data_step"] = Value::from("nope")
    }));
    assert!(step.starts_with("demo_rs:") && step.contains("nope"));
    assert!(
        with(|v| last(v)["radio_started"]["first_frame_ms"] = Value::from(MAX_FIRST_FRAME_MS))
            .is_ok()
    );
}

#[test]
fn an_old_protocol_without_the_declaration_still_loads() {
    assert!(Protocol::from_value(&demo_json()).is_ok());
}

#[test]
fn the_machine_waits_and_sends_nothing_before_the_first_frame() {
    let mut m = machine();
    let start = m.start(5);
    assert!(sends(&start).is_empty());
    assert!(start
        .iter()
        .any(|a| matches!(a, Action::Progress { step, .. } if step == WAIT_STEP)));
    assert!(start.contains(&Action::Wait(1005)));
    let out = m.tick(1005);
    match out.as_slice() {
        [Action::Failed(f)] => {
            assert_eq!(f.reason, Reason::Timeout);
            assert_eq!(f.step, WAIT_STEP);
        }
        other => panic!("{other:?}"),
    }
    assert!(m.tick(2000).is_empty());
}

#[test]
fn whole_and_byte_wise_frames_give_the_same_image_and_acknowledgements() {
    let (whole, acks_whole) = run(64);
    let (bytes, acks_bytes) = run(1);
    assert_eq!(acks_whole, acks_bytes);
    assert_eq!(acks_whole, vec![vec![6, 0], vec![6, 4], vec![6, 8]]);
    for all in [&whole, &bytes] {
        assert_eq!(all.last(), Some(&Action::Done(Outcome::Image(image()))));
        assert!(!all.iter().any(|a| matches!(a, Action::SaveBackup(_))));
    }
}

#[test]
fn silence_after_the_first_frame_ends_with_a_timeout() {
    let mut m = machine();
    m.start(0);
    let out = m.feed(&frames(&image())[0], 10);
    assert_eq!(sends(&out).len(), 1);
    let out = m.tick(10 + 200);
    assert!(
        matches!(out.as_slice(), [Action::Failed(f)] if f.reason == Reason::Timeout && f.step == "read_block")
    );
}

#[test]
fn a_bad_frame_ends_the_run_and_is_not_acknowledged() {
    let img = image();
    let mut wrong_sum = frames(&img)[0].clone();
    *wrong_sum.last_mut().unwrap() ^= 1;
    let cases = [
        (wrong_sum, Reason::Checksum),
        (frame(4, &img[0..4]), Reason::UnexpectedAnswer),
        (
            {
                let mut f = frame(0, &img[0..4]);
                f[0] = 0x55;
                let n = f.len() - 1;
                f[n] = sum(&f[..n]);
                f
            },
            Reason::UnexpectedAnswer,
        ),
    ];
    for (bytes, reason) in cases {
        let mut m = machine();
        m.start(0);
        let out = m.feed(&bytes, 1);
        assert!(sends(&out).is_empty());
        assert!(
            matches!(out.as_slice(), [Action::Failed(f)] if f.reason == reason),
            "{out:?}"
        );
    }
}

#[test]
fn a_disconnect_ends_the_run_once() {
    let mut m = machine();
    m.start(0);
    assert!(
        matches!(m.disconnected().as_slice(), [Action::Failed(f)] if f.reason == Reason::Disconnected)
    );
    assert!(m.disconnected().is_empty());
    assert!(m.tick(100_000).is_empty());
}

#[test]
fn the_machine_refuses_a_sequence_of_another_kind() {
    let p = with(|_| {}).unwrap();
    assert!(RadioStarted::read(&p, "demo_read", Hooks).is_err());
}

#[test]
fn the_read_mode_names_round_trip() {
    use crate::ReadMode;
    for n in ReadMode::NAMES {
        assert_eq!(ReadMode::parse(n).unwrap().name(), n);
    }
    assert_eq!(
        ReadMode::NAMES,
        [
            "plan",
            "radio-started",
            "grown",
            "prepared",
            "prepared-announced"
        ]
    );
    assert_eq!(
        ReadMode::parse("prepared-announced"),
        Some(ReadMode::PreparedAnnounced)
    );
    assert_eq!(ReadMode::default(), ReadMode::Plan);
    assert!(ReadMode::parse("other").is_none());
}
