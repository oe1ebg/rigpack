//! The record read (schema 0.3.20, capability P46).

use serde_json::Value;

use super::diagnostic_read::{base, failed, line, proto, refusal, run};
use crate::action::{Action, Outcome, Reason};
use crate::record_read::{RecordHooks, RecordRead};
use crate::AnswerError;

struct Hooks;

impl RecordHooks for Hooks {
    fn request_frame(&self, id: u32, sub: u32) -> Vec<u8> {
        line(&[b'Q', id as u8, sub as u8])
    }
    fn record_answer(&self, id: u32, _sub: u32, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        match f.strip_suffix(b"\n") {
            Some([b'N']) => Err(AnswerError::Nak),
            Some([i, rest @ ..]) if u32::from(*i) == id => Ok(rest.to_vec()),
            _ => Err(AnswerError::Unexpected),
        }
    }
}

fn read(id: u32, sub: u32, reply: Vec<u8>) -> (Vec<Vec<u8>>, Action) {
    let mut m = RecordRead::read(&proto(), id, sub, Hooks).unwrap();
    run(&mut m, move |_| Some((reply.clone(), 1)))
}

#[test]
fn a_record_is_read_by_id_and_sub_selector() {
    let (sent, end) = read(1, 1, line(&[1, b'a', b'b', b'c']));
    assert_eq!(end, Action::Done(Outcome::Image(b"abc".to_vec())));
    assert_eq!(sent, vec![line(&[b'Q', 1, 1])]);
}

#[test]
fn an_answer_over_the_maximum_for_another_id_or_refused_fails_at_the_step() {
    let long = line(&[2, b'1', b'2', b'3', b'4', b'5']);
    let (_, end) = read(2, 5, long);
    assert_eq!(
        failed(&end),
        (
            Reason::UnexpectedAnswer,
            "r_read".to_string(),
            Some("2/5".to_string())
        )
    );
    let (_, end) = read(1, 0, line(&[2, b'x']));
    assert_eq!(failed(&end).0, Reason::UnexpectedAnswer);
    let (_, end) = read(1, 0, line(b"N"));
    assert_eq!(failed(&end).0, Reason::Nak);
}

#[test]
fn an_undeclared_record_is_a_spec_error() {
    assert!(RecordRead::read(&proto(), 9, 0, Hooks).is_err());
    assert!(RecordRead::read(&proto(), 1, 7, Hooks).is_err());
    let none = base(|v| {
        v.as_object_mut().unwrap().remove("record_read");
    })
    .unwrap();
    assert!(RecordRead::read(&none, 1, 0, Hooks).is_err());
    let d = proto().record_read().unwrap().clone();
    assert!(d.declares(1, 0) && !d.declares(1, 7) && !d.declares(9, 0));
}

fn rec(edit: impl FnOnce(&mut Value)) -> String {
    refusal(base(|v| edit(&mut v["record_read"])))
}

#[test]
fn the_loader_refuses_a_wrong_record_declaration() {
    let m = rec(|d| d["step"] = Value::from("nope"));
    assert!(
        m.starts_with("record_read:") && m.contains("\"nope\""),
        "{m}"
    );
    let m = rec(|d| d["records"][1]["id"] = Value::from(1));
    assert!(m.contains("record id 1 is declared twice"), "{m}");
    let m = rec(|d| d["records"][1]["sub_selectors"] = Value::from(Vec::<u32>::new()));
    assert!(m.contains("record 2 has no sub-selectors"), "{m}");
    let m = rec(|d| d["records"][1]["max_length"] = Value::from(0));
    assert!(m.contains("max_length of 0"), "{m}");
    let m = refusal(base(|v| v["schema_version"] = Value::from("0.3.19")));
    assert!(m.contains("diagnostic_read") && m.contains("0.3.20"), "{m}");
    let m = refusal(base(|v| {
        v["schema_version"] = Value::from("0.3.19");
        v.as_object_mut().unwrap().remove("diagnostic_read");
        v.as_object_mut().unwrap().remove("prepared_read");
    }));
    assert!(m.starts_with("record_read:") && m.contains("0.3.20"), "{m}");
}
