//! The diagnostic read (schema 0.3.20, capability P40), and the helpers the other two read tests share.

use serde_json::{json, Value};

use crate::action::{Action, Outcome, Reason};
use crate::diagnostic_read::{DiagnosticHooks, DiagnosticRead};
use crate::testkit::demo_json;
use crate::{AnswerError, Machine, ProtoError, Protocol};

const EV: [&str; 2] = ["?", "capture"];

fn marks(mut v: Value) -> Value {
    v["evidence"] = Value::from(EV[0]);
    v["source"] = json!([EV[1]]);
    v
}

fn step(key: &str) -> Value {
    marks(json!({"key": key, "framing": "line", "timeout_ms": 100}))
}

/// The demo protocol at schema 0.3.20 with the line steps the three reads use, edited by `edit`.
pub(super) fn base(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = Value::from("0.3.20");
    for k in [
        "d_enter",
        "d_size",
        "d_read",
        "d_leave",
        "p_prepare",
        "p_block",
        "r_read",
    ] {
        v["steps"].as_array_mut().unwrap().push(step(k));
    }
    v["diagnostic_read"] = marks(json!({
        "enter_step": "d_enter", "size_step": "d_size", "size_offset": 0, "size_width": 1,
        "size_byte_order": "be", "read_step": "d_read", "chunk_size": 16, "leave_step": "d_leave",
        "regions": [{"number": 1, "max_size": 100}, {"number": 2, "max_size": 40}]
    }));
    v["prepared_read"] = marks(json!({
        "prepare_step": "p_prepare", "wait_ms": 1500, "size_offset": 1, "size_width": 2,
        "size_byte_order": "le", "min_size": 8, "max_size": 60, "block_step": "p_block",
        "block_size": 16
    }));
    v["record_read"] = marks(json!({
        "step": "r_read",
        "records": [
            {"id": 1, "sub_selectors": [0, 1], "max_length": 8},
            {"id": 2, "sub_selectors": [5], "max_length": 4}
        ]
    }));
    edit(&mut v);
    Protocol::from_value(&v)
}

pub(super) fn proto() -> Protocol {
    base(|_| {}).unwrap()
}

/// The message of the spec error of a refused protocol.
pub(super) fn refusal(r: Result<Protocol, ProtoError>) -> String {
    match r {
        Err(ProtoError::Spec { step, message }) => format!("{step}: {message}"),
        other => panic!("expected a spec error, got {:?}", other.map(|_| ())),
    }
}

/// Run a machine against `radio`: it gets each frame and answers `Some((bytes, delay_ms))` or `None` (silence). Returns
/// the frames sent and the action that ended the run.
pub(super) fn run(
    m: &mut dyn Machine,
    mut radio: impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)>,
) -> (Vec<Vec<u8>>, Action) {
    let mut now = 0;
    let mut batch = m.start(now);
    let mut sent = Vec::new();
    loop {
        if let Some(end) = batch
            .iter()
            .find(|a| matches!(a, Action::Done(_) | Action::Failed(_)))
        {
            return (sent, end.clone());
        }
        let frame = batch
            .iter()
            .rev()
            .find_map(|a| match a {
                Action::Send(f) => Some(f.clone()),
                _ => None,
            })
            .expect("the machine sends or ends");
        sent.push(frame.clone());
        batch = match radio(&frame) {
            Some((bytes, delay)) => {
                now += delay;
                m.feed(&bytes, now)
            }
            None => {
                now += 100_000;
                m.tick(now)
            }
        };
    }
}

pub(super) fn line(body: &[u8]) -> Vec<u8> {
    let mut v = body.to_vec();
    v.push(0x0A);
    v
}

pub(super) fn failed(a: &Action) -> (Reason, String, Option<String>) {
    match a {
        Action::Failed(f) => (f.reason, f.step.clone(), f.key.clone()),
        other => panic!("not failed: {other:?}"),
    }
}

/// The made-up region: `len` printable bytes.
fn region(len: usize) -> Vec<u8> {
    (0..len).map(|i| 0x30 + (i % 40) as u8).collect()
}

struct Hooks;

impl DiagnosticHooks for Hooks {
    fn enter_frame(&self) -> Vec<u8> {
        line(b"E")
    }
    fn enter_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        (f == b"e\n").then_some(()).ok_or(AnswerError::Unexpected)
    }
    fn size_frame(&self, region: u32) -> Vec<u8> {
        line(&[b'S', region as u8 + b'0'])
    }
    fn size_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        f.strip_suffix(b"\n")
            .map(<[u8]>::to_vec)
            .ok_or(AnswerError::Unexpected)
    }
    fn chunk_frame(&self, region: u32, offset: usize, length: usize) -> Vec<u8> {
        line(&[b'R', region as u8 + b'0', offset as u8, length as u8])
    }
    fn chunk_answer(
        &self,
        f: &[u8],
        _offset: usize,
        _length: usize,
    ) -> Result<Vec<u8>, AnswerError> {
        match f.strip_suffix(b"\n") {
            Some([b'N']) => Err(AnswerError::Nak),
            Some(d) => Ok(d.to_vec()),
            None => Err(AnswerError::Unexpected),
        }
    }
    fn leave_frame(&self) -> Vec<u8> {
        line(b"L")
    }
    fn leave_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        (f == b"l\n").then_some(()).ok_or(AnswerError::Unexpected)
    }
}

/// A radio with regions 1 (70 bytes) and 2 (40 bytes); `size` overrides the size of region 1.
fn radio(size: Option<u8>, silent_from: usize) -> impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)> {
    let mut n = 0;
    move |f: &[u8]| {
        n += 1;
        if n > silent_from {
            return None;
        }
        let reply = match f[0] {
            b'E' => line(b"e"),
            b'S' => {
                let len = if f[1] == b'1' { 70 } else { 40 };
                line(&[size.unwrap_or(len)])
            }
            b'R' => {
                let blob = region(if f[1] == b'1' { 70 } else { 40 });
                let (o, l) = (f[2] as usize, f[3] as usize);
                if l == 3 {
                    line(b"N")
                } else {
                    line(&blob[o..o + l])
                }
            }
            _ => line(b"l"),
        };
        Some((reply, 1))
    }
}

fn machine(n: u32) -> DiagnosticRead<Hooks> {
    DiagnosticRead::read(&proto(), n, Hooks).unwrap()
}

#[test]
fn a_region_is_read_in_chunks() {
    for (n, len) in [(1u32, 70usize), (2, 40)] {
        let (sent, end) = run(&mut machine(n), radio(None, 99));
        assert_eq!(end, Action::Done(Outcome::Image(region(len))));
        let chunks = sent.iter().filter(|f| f[0] == b'R').count();
        assert_eq!(chunks, len.div_ceil(16));
        assert_eq!(sent.first().unwrap(), &line(b"E"));
        assert_eq!(sent.last().unwrap(), &line(b"L"));
    }
}

#[test]
fn a_size_above_the_maximum_or_zero_fails_before_any_chunk() {
    for size in [101u8, 0] {
        let (sent, end) = run(&mut machine(1), radio(Some(size), 99));
        let (reason, step, key) = failed(&end);
        assert_eq!(reason, Reason::UnexpectedAnswer);
        assert_eq!(step, "diagnostic_read");
        assert!(key.unwrap().contains(&format!("size {size}")));
        assert!(sent.iter().all(|f| f[0] != b'R'));
    }
}

#[test]
fn a_missing_size_field_fails_before_any_chunk() {
    let mut r = |f: &[u8]| match f[0] {
        b'E' => Some((line(b"e"), 1)),
        _ => Some((b"\n".to_vec(), 1)),
    };
    let (sent, end) = run(&mut machine(1), &mut r);
    assert!(failed(&end).2.unwrap().contains("size missing"));
    assert_eq!(sent.len(), 2);
}

#[test]
fn a_broken_or_missing_answer_fails_and_names_the_step() {
    // the third frame is the first chunk read: no answer
    let (_, end) = run(&mut machine(1), radio(None, 2));
    assert_eq!(failed(&end).0, Reason::Timeout);
    assert_eq!(failed(&end).1, "d_read");
    // the size is 3, so the chunk length of the second region read is 3 and the radio refuses it
    let (_, end) = run(&mut machine(2), radio(Some(3), 99));
    assert_eq!(failed(&end), (Reason::Nak, "d_read".to_string(), None));
    // a chunk answer of the wrong length
    let mut short = |f: &[u8]| match f[0] {
        b'E' => Some((line(b"e"), 1)),
        b'S' => Some((line(&[70]), 1)),
        _ => Some((line(b"ab"), 1)),
    };
    let (_, end) = run(&mut machine(1), &mut short);
    assert_eq!(failed(&end).0, Reason::UnexpectedAnswer);
    // a bad enter answer and a bad leave answer
    let mut bad_enter = |_: &[u8]| Some((line(b"x"), 1));
    let (sent, end) = run(&mut machine(1), &mut bad_enter);
    assert_eq!((failed(&end).1.as_str(), sent.len()), ("d_enter", 1));
    let mut inner = radio(None, 99);
    let mut bad_leave = move |f: &[u8]| {
        if f[0] == b'L' {
            Some((line(b"x"), 1))
        } else {
            inner(f)
        }
    };
    let (_, end) = run(&mut machine(1), &mut bad_leave);
    assert_eq!(failed(&end).1, "d_leave");
}

#[test]
fn an_undeclared_region_or_declaration_is_a_spec_error() {
    assert!(DiagnosticRead::read(&proto(), 9, Hooks).is_err());
    let none = base(|v| {
        v.as_object_mut().unwrap().remove("diagnostic_read");
    })
    .unwrap();
    assert!(none.diagnostic_read().is_none());
    assert!(DiagnosticRead::read(&none, 1, Hooks).is_err());
    assert_eq!(
        proto()
            .diagnostic_read()
            .unwrap()
            .region(2)
            .unwrap()
            .max_size,
        40
    );
}

fn diag(edit: impl FnOnce(&mut Value)) -> String {
    refusal(base(|v| edit(&mut v["diagnostic_read"])))
}

#[test]
fn the_loader_refuses_a_wrong_diagnostic_declaration() {
    let m = diag(|d| d["enter_step"] = Value::from("nope"));
    assert!(
        m.starts_with("diagnostic_read:") && m.contains("\"nope\""),
        "{m}"
    );
    let m = diag(|d| d["size_offset"] = Value::from(40));
    assert!(m.contains("does not end inside the answer"), "{m}");
    let m = diag(|d| d["chunk_size"] = Value::from(0));
    assert!(m.contains("chunk_size 0"), "{m}");
    let m = diag(|d| d["chunk_size"] = Value::from(101));
    assert!(m.contains("chunk_size 101"), "{m}");
    let m = diag(|d| d["regions"][1]["number"] = Value::from(1));
    assert!(m.contains("region number 1 is declared twice"), "{m}");
    let m = diag(|d| d["regions"][1]["max_size"] = Value::from(0));
    assert!(m.contains("max_size of 0"), "{m}");
    let m = refusal(base(|v| v["schema_version"] = Value::from("0.3.19")));
    assert!(m.contains("diagnostic_read") && m.contains("0.3.20"), "{m}");
}
