//! The read whose size comes from a prepare answer (schema 0.3.20, capability P41).

use serde_json::{json, Value};

use super::diagnostic_read::{base, failed, line, proto, refusal, run};
use crate::action::{Action, Outcome, Reason};
use crate::prepared_read::{PreparedHooks, PreparedRead, SIZE_SOURCE};
use crate::AnswerError;

struct Hooks;

impl PreparedHooks for Hooks {
    fn prepare_frame(&self) -> Vec<u8> {
        line(b"P")
    }
    fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        match f.strip_suffix(b"\n") {
            Some(b) if b.first() == Some(&b'p') => Ok(b.to_vec()),
            _ => Err(AnswerError::Unexpected),
        }
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        line(&[b'B', address as u8, length as u8])
    }
    fn block_answer(&self, address: u32, length: usize, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        match f.strip_suffix(b"\n") {
            Some(d) if d.len() == length && d.first() == Some(&(0x40 + address as u8)) => {
                Ok(d.to_vec())
            }
            Some([b'N']) => Err(AnswerError::Nak),
            _ => Err(AnswerError::Unexpected),
        }
    }
}

fn image(total: usize) -> Vec<u8> {
    vec![0x41; total]
}

/// A radio whose prepare answer carries `size` (little endian, 2 bytes after the `p`) after `delay` ms; `None`: silent.
fn radio(size: u16, delay: Option<u64>) -> impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)> {
    move |f: &[u8]| match f[0] {
        b'P' => delay.map(|d| {
            let mut a = vec![b'p'];
            a.extend_from_slice(&size.to_le_bytes());
            (line(&a), d)
        }),
        _ => {
            let (at, n) = (f[1] as usize, f[2] as usize);
            let data = image(size as usize);
            let mut d = data[at..at + n].to_vec();
            d[0] = 0x40 + at as u8;
            Some((line(&d), 1))
        }
    }
}

fn machine() -> PreparedRead<Hooks> {
    PreparedRead::read(&proto(), Hooks).unwrap()
}

#[test]
fn an_answer_inside_the_wait_gives_the_declared_size() {
    for delay in [0u64, 700, 1500] {
        let (sent, end) = run(&mut machine(), radio(40, Some(delay)));
        let Action::Done(Outcome::Image(img)) = end else {
            panic!("{end:?}")
        };
        assert_eq!(img.len(), 40);
        // the prepare frame first, then 16 + 16 + 8 bytes by block
        assert_eq!(sent[0], line(b"P"));
        assert_eq!(sent.len(), 4);
    }
}

#[test]
fn a_missing_or_late_answer_is_a_timeout_at_the_prepare_step_without_block_requests() {
    for delay in [None, Some(1501u64)] {
        let (sent, end) = run(&mut machine(), radio(40, delay));
        let (reason, step, _) = failed(&end);
        assert_eq!((reason, step.as_str()), (Reason::Timeout, "p_prepare"));
        assert_eq!(sent, vec![line(b"P")]);
    }
}

#[test]
fn a_size_outside_the_limits_names_the_size_source_without_block_requests() {
    for size in [7u16, 61] {
        let (sent, end) = run(&mut machine(), radio(size, Some(1)));
        let (reason, step, key) = failed(&end);
        assert_eq!(
            (reason, step.as_str()),
            (Reason::UnexpectedAnswer, SIZE_SOURCE)
        );
        assert!(key.unwrap().contains(&format!("size {size}")));
        assert_eq!(sent.len(), 1);
    }
}

#[test]
fn a_short_size_field_or_a_bad_answer_fails() {
    let mut r = |_: &[u8]| Some((line(b"p"), 1));
    let (_, end) = run(&mut machine(), &mut r);
    assert!(failed(&end).2.unwrap().contains("size missing"));
    let mut r = |_: &[u8]| Some((line(b"x"), 1));
    let (_, end) = run(&mut machine(), &mut r);
    assert_eq!(failed(&end).0, Reason::UnexpectedAnswer);
}

#[test]
fn a_broken_block_answer_fails() {
    let mut inner = radio(40, Some(1));
    // a refusal, then a block of the wrong length
    let mut nak = |f: &[u8]| {
        if f[0] == b'B' {
            Some((line(b"N"), 1))
        } else {
            inner(f)
        }
    };
    let (_, end) = run(&mut machine(), &mut nak);
    assert_eq!(failed(&end), (Reason::Nak, "p_block".to_string(), None));
    let mut inner = radio(40, Some(1));
    let mut odd = |f: &[u8]| {
        if f[0] == b'B' {
            Some((line(b"\x40ab"), 1))
        } else {
            inner(f)
        }
    };
    let (_, end) = run(&mut machine(), &mut odd);
    assert_eq!(failed(&end).0, Reason::UnexpectedAnswer);
    // a hook that returns the wrong number of bytes
    struct Short;
    impl PreparedHooks for Short {
        fn prepare_frame(&self) -> Vec<u8> {
            Hooks.prepare_frame()
        }
        fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
            Hooks.prepare_answer(f)
        }
        fn block_frame(&self, a: u32, l: usize) -> Vec<u8> {
            Hooks.block_frame(a, l)
        }
        fn block_answer(&self, _: u32, _: usize, _: &[u8]) -> Result<Vec<u8>, AnswerError> {
            Ok(vec![1])
        }
    }
    let mut m = PreparedRead::read(&proto(), Short).unwrap();
    let (_, end) = run(&mut m, radio(40, Some(1)));
    assert_eq!(failed(&end).0, Reason::UnexpectedAnswer);
}

#[test]
fn a_protocol_without_the_declaration_has_no_prepared_read() {
    let none = base(|v| {
        v.as_object_mut().unwrap().remove("prepared_read");
    })
    .unwrap();
    assert!(PreparedRead::read(&none, Hooks).is_err());
}

fn prep(edit: impl FnOnce(&mut Value)) -> String {
    refusal(base(|v| edit(&mut v["prepared_read"])))
}

#[test]
fn the_loader_refuses_a_wrong_prepared_declaration() {
    let m = prep(|d| d["prepare_step"] = Value::from("nope"));
    assert!(
        m.starts_with("prepared_read:") && m.contains("\"nope\""),
        "{m}"
    );
    let m = prep(|d| d["block_step"] = Value::from("nope"));
    assert!(m.contains("\"nope\""), "{m}");
    let m = prep(|d| d["wait_ms"] = Value::from(0));
    assert!(m.contains("wait_ms is 0"), "{m}");
    let m = prep(|d| d["size_offset"] = Value::from(31));
    assert!(m.contains("does not end inside the answer"), "{m}");
    let m = prep(|d| d["min_size"] = Value::from(61));
    assert!(
        m.contains("min_size 61") && m.contains("max_size 60"),
        "{m}"
    );
    let m = prep(|d| d["min_size"] = Value::from(0));
    assert!(m.contains("min_size 0"), "{m}");
    let m = prep(|d| d["max_size"] = Value::from(0));
    assert!(m.contains("max_size 0"), "{m}");
    let m = prep(|d| d["block_size"] = Value::from(0));
    assert!(m.contains("block_size is 0"), "{m}");
    let m = refusal(base(|v| {
        v["schema_version"] = Value::from("0.3.19");
        v.as_object_mut().unwrap().remove("diagnostic_read");
    }));
    assert!(
        m.starts_with("prepared_read:") && m.contains("0.3.20"),
        "{m}"
    );
}

/// Schema 1.1.0 admits a mode and a block retry that the machine does not run yet (issue 474): they are refused at
/// load, never ignored.
#[test]
fn the_loader_refuses_the_members_that_the_machine_does_not_run() {
    let retry = json!({"limit": 2, "window_ms": 50});
    for version in ["1.0.0", "1.1.0"] {
        let load = |members: &Value| {
            base(|v| {
                v["schema_version"] = Value::from(version);
                let d = v["prepared_read"].as_object_mut().unwrap();
                d.extend(members.as_object().unwrap().clone());
            })
        };
        assert!(load(&json!({})).is_ok(), "{version}");
        // enter_step and leave_step come together: the schema refuses one without the other
        for (members, named) in [
            (json!({"enter_step": "s", "leave_step": "s"}), "enter_step"),
            (json!({"block_retry": retry}), "block_retry"),
            (
                json!({"enter_step": "s", "leave_step": "s", "block_retry": retry}),
                "enter_step",
            ),
        ] {
            let m = refusal(load(&members));
            assert!(
                m.starts_with(&format!("prepared_read: {named} is declared"))
                    && m.contains("does not run")
                    && m.contains("issue 474"),
                "{version}: {m}"
            );
        }
        for alone in ["enter_step", "leave_step"] {
            let m = refusal(load(&json!({alone: "s"})));
            assert!(m.contains("does not follow protocol.schema.json"), "{m}");
        }
    }
}
