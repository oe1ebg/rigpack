//! The file-management session (schema 0.3.21, capability P42).

use serde_json::{json, Value};

use super::diagnostic_read::{failed, line, refusal, run};
use crate::action::{Action, Outcome, Reason};
use crate::file_session::{ChunkAddress, FileEntry, FileHooks, FileSession};
use crate::testkit::demo_json;
use crate::{AnswerError, ProtoError, Protocol};

const STEPS: [&str; 6] = [
    "f_open", "f_count", "f_entry", "f_select", "f_chunk", "f_close",
];

fn base(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = Value::from("0.3.21");
    for f in v["framings"].as_array_mut().unwrap() {
        if f["key"] == "line" {
            f["max_length"] = Value::from(80);
        }
    }
    for k in STEPS {
        v["steps"].as_array_mut().unwrap().push(json!({
            "key": k, "framing": "line", "timeout_ms": 100, "evidence": "?", "source": ["capture"]
        }));
    }
    v["file_session"] = json!({
        "open_step": "f_open", "count_step": "f_count", "entry_step": "f_entry",
        "select_step": "f_select", "chunk_step": "f_chunk", "close_step": "f_close",
        "chunk_size": 32, "chunk_address": "index", "max_entries": 4, "max_name_length": 8,
        "max_file_size": 200, "evidence": "?", "source": ["capture"]
    });
    edit(&mut v);
    Protocol::from_value(&v)
}

fn proto() -> Protocol {
    base(|_| {}).unwrap()
}

struct Hooks;

fn text(f: &[u8]) -> Result<&str, AnswerError> {
    let s = f.strip_suffix(b"\n").ok_or(AnswerError::Unexpected)?;
    std::str::from_utf8(s).map_err(|_| AnswerError::Unexpected)
}

fn num(s: &str) -> Result<usize, AnswerError> {
    s.parse().map_err(|_| AnswerError::Unexpected)
}

impl FileHooks for Hooks {
    fn open_frame(&self) -> Vec<u8> {
        line(b"O r")
    }
    fn open_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        (text(f)? == "o")
            .then_some(())
            .ok_or(AnswerError::Unexpected)
    }
    fn count_frame(&self) -> Vec<u8> {
        line(b"C")
    }
    fn count_answer(&self, f: &[u8]) -> Result<usize, AnswerError> {
        match text(f)? {
            "N" => Err(AnswerError::Nak),
            s => num(s.strip_prefix('c').ok_or(AnswerError::Unexpected)?),
        }
    }
    fn entry_frame(&self, index: usize) -> Vec<u8> {
        line(format!("E {index}").as_bytes())
    }
    fn entry_answer(&self, f: &[u8]) -> Result<FileEntry, AnswerError> {
        let t = text(f)?.strip_prefix("e ").ok_or(AnswerError::Unexpected)?;
        let p: Vec<&str> = t.split(' ').collect();
        match p[..] {
            [i, name, size] => Ok(FileEntry {
                index: num(i)?,
                name: name.to_string(),
                size: num(size)?,
            }),
            _ => Err(AnswerError::Unexpected),
        }
    }
    fn select_frame(&self, name: &str) -> Vec<u8> {
        line(format!("S {name}").as_bytes())
    }
    fn select_answer(&self, f: &[u8]) -> Result<usize, AnswerError> {
        num(text(f)?.strip_prefix("s ").ok_or(AnswerError::Unexpected)?)
    }
    fn chunk_frame(&self, address: usize, length: usize) -> Vec<u8> {
        line(format!("R {address} {length}").as_bytes())
    }
    fn chunk_answer(&self, f: &[u8]) -> Result<(usize, Vec<u8>), AnswerError> {
        let t = text(f)?.strip_prefix("r ").ok_or(AnswerError::Unexpected)?;
        let (a, d) = t.split_once(' ').unwrap_or((t, ""));
        Ok((num(a)?, d.as_bytes().to_vec()))
    }
    fn close_frame(&self) -> Vec<u8> {
        line(b"X")
    }
    fn close_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        (text(f)? == "x")
            .then_some(())
            .ok_or(AnswerError::Unexpected)
    }
}

/// The content of an entry of `size` bytes.
fn content(size: usize) -> Vec<u8> {
    (0..size).map(|i| b'a' + (i % 26) as u8).collect()
}

type Quirk = Box<dyn FnMut(&str) -> Option<String>>;

/// A radio with the given entries; `quirk` may replace a reply (it gets the request text).
fn radio(
    entries: Vec<(&'static str, usize)>,
    offset: bool,
    mut quirk: Quirk,
) -> impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)> {
    move |f: &[u8]| {
        let req = std::str::from_utf8(f).unwrap().trim_end().to_string();
        if let Some(r) = quirk(&req) {
            return Some((line(r.as_bytes()), 1));
        }
        let p: Vec<&str> = req.split(' ').collect();
        let reply = match p[0] {
            "O" => "o".to_string(),
            "C" => format!("c{}", entries.len()),
            "E" => {
                let i: usize = p[1].parse().unwrap();
                format!("e {i} {} {}", entries[i].0, entries[i].1)
            }
            "S" => format!("s {}", entries.iter().find(|e| e.0 == p[1]).unwrap().1),
            "R" => {
                let (a, l): (usize, usize) = (p[1].parse().unwrap(), p[2].parse().unwrap());
                let start = if offset { a } else { a * 32 };
                let data = content(1000);
                format!(
                    "r {a} {}",
                    String::from_utf8(data[start..start + l].to_vec()).unwrap()
                )
            }
            _ => "x".to_string(),
        };
        Some((line(reply.as_bytes()), 1))
    }
}

fn plain() -> Quirk {
    Box::new(|_| None)
}

fn three() -> Vec<(&'static str, usize)> {
    vec![("a.bin", 100), ("b.bin", 64), ("c.bin", 0)]
}

fn sent_names(sent: &[Vec<u8>]) -> Vec<String> {
    sent.iter()
        .map(|f| String::from_utf8(f.clone()).unwrap().trim_end().to_string())
        .collect()
}

#[test]
fn the_list_sends_open_count_each_entry_and_close_in_order() {
    let mut m = FileSession::list(&proto(), Hooks).unwrap();
    let (sent, end) = run(&mut m, radio(three(), false, plain()));
    assert_eq!(sent_names(&sent), ["O r", "C", "E 0", "E 1", "E 2", "X"]);
    let Action::Done(Outcome::Values(items)) = end else {
        panic!("{end:?}")
    };
    let got: Vec<(String, Value)> = items;
    assert_eq!(
        got,
        vec![
            ("0".to_string(), json!({"name": "a.bin", "size": 100})),
            ("1".to_string(), json!({"name": "b.bin", "size": 64})),
            ("2".to_string(), json!({"name": "c.bin", "size": 0})),
        ]
    );
}

#[test]
fn an_empty_list_sends_open_count_and_close() {
    let mut m = FileSession::list(&proto(), Hooks).unwrap();
    let (sent, end) = run(&mut m, radio(vec![], false, plain()));
    assert_eq!(sent_names(&sent), ["O r", "C", "X"]);
    assert_eq!(end, Action::Done(Outcome::Values(vec![])));
}

#[test]
fn a_count_above_the_maximum_fails_at_the_count_step_before_any_entry() {
    let mut m = FileSession::list(&proto(), Hooks).unwrap();
    let many = vec![("a", 1); 5];
    let (sent, end) = run(&mut m, radio(many, false, plain()));
    assert_eq!(sent.len(), 2);
    assert_eq!(failed(&end).0, Reason::UnexpectedAnswer);
    assert_eq!(failed(&end).1, "f_count");
}

#[test]
fn a_wrong_entry_answer_fails_at_the_entry_step_and_sends_no_close() {
    let quirks: Vec<(&str, &str)> = vec![
        ("E 1", "e 0 b.bin 64"),
        ("E 1", "e 1  64"),
        ("E 1", "e 1 waytoolongname 64"),
        ("E 1", "e 1 b.bin 201"),
    ];
    for (req, reply) in quirks {
        let (req, reply) = (req.to_string(), reply.to_string());
        let q: Quirk = Box::new(move |r| (r == req).then(|| reply.clone()));
        let mut m = FileSession::list(&proto(), Hooks).unwrap();
        let (sent, end) = run(&mut m, radio(three(), false, q));
        assert_eq!(
            (failed(&end).0, failed(&end).1.as_str()),
            (Reason::UnexpectedAnswer, "f_entry")
        );
        assert!(sent_names(&sent).iter().all(|s| s != "X"));
    }
}

#[test]
fn no_action_of_the_machine_is_a_backup_save() {
    let mut m = FileSession::export(&proto(), 0, Hooks).unwrap();
    let mut seen = Vec::new();
    use crate::Machine;
    seen.extend(m.start(0));
    assert!(seen.iter().all(|a| !matches!(a, Action::SaveBackup(..))));
}

fn exported(
    index: usize,
    offset: bool,
    entries: Vec<(&'static str, usize)>,
) -> (Vec<String>, Action) {
    let p = if offset {
        base(|v| v["file_session"]["chunk_address"] = Value::from("offset")).unwrap()
    } else {
        proto()
    };
    let mut m = FileSession::export(&p, index, Hooks).unwrap();
    let (sent, end) = run(&mut m, radio(entries, offset, plain()));
    (sent_names(&sent), end)
}

#[test]
fn an_entry_is_read_in_chunks_by_index_or_by_offset() {
    let (sent, end) = exported(0, false, three());
    assert_eq!(
        sent,
        ["O r", "C", "E 0", "S a.bin", "R 0 32", "R 1 32", "R 2 32", "R 3 4", "X"]
    );
    assert_eq!(end, Action::Done(Outcome::Image(content(100))));
    let (sent, end) = exported(0, true, three());
    assert_eq!(
        sent,
        ["O r", "C", "E 0", "S a.bin", "R 0 32", "R 32 32", "R 64 32", "R 96 4", "X"]
    );
    assert_eq!(end, Action::Done(Outcome::Image(content(100))));
}

#[test]
fn an_exact_multiple_needs_no_extra_request_and_an_empty_entry_no_chunk() {
    let (sent, end) = exported(1, false, three());
    assert_eq!(sent.iter().filter(|s| s.starts_with("R ")).count(), 2);
    assert_eq!(end, Action::Done(Outcome::Image(content(64))));
    let (sent, end) = exported(2, false, three());
    assert_eq!(sent, ["O r", "C", "E 2", "S c.bin", "X"]);
    assert_eq!(end, Action::Done(Outcome::Image(Vec::new())));
}

#[test]
fn an_index_at_or_above_the_count_fails_before_any_entry_request() {
    let (sent, end) = exported(3, false, three());
    assert_eq!(sent, ["O r", "C"]);
    assert_eq!(
        (failed(&end).0, failed(&end).1.as_str()),
        (Reason::UnexpectedAnswer, "f_count")
    );
}

fn export_with(req: &'static str, reply: &'static str) -> (Vec<String>, Action) {
    let q: Quirk = Box::new(move |r| (r == req).then(|| reply.to_string()));
    let mut m = FileSession::export(&proto(), 0, Hooks).unwrap();
    let (sent, end) = run(&mut m, radio(three(), false, q));
    (sent_names(&sent), end)
}

#[test]
fn a_select_size_that_differs_or_is_too_large_fails_before_any_chunk() {
    for reply in ["s 99", "s 201"] {
        let (sent, end) = export_with("S a.bin", reply);
        assert_eq!(failed(&end).1, "f_select");
        assert!(sent.iter().all(|s| !s.starts_with("R ")));
    }
}

#[test]
fn a_wrong_chunk_fails_at_the_chunk_step() {
    for reply in [
        "r 5 abcdefghijklmnopqrstuvwxyzabcdef",
        "r 0",
        "r 0 abcdefghijklmnopqrstuvwxyzabcdefg",
        "r 0 abc",
    ] {
        let (_, end) = export_with("R 0 32", reply);
        assert_eq!(
            (failed(&end).0, failed(&end).1.as_str()),
            (Reason::UnexpectedAnswer, "f_chunk"),
            "{reply}"
        );
    }
    let (sent, end) = export_with("X", "bad");
    assert_eq!(failed(&end).1, "f_close");
    assert_eq!(sent.last().unwrap(), "X");
}

#[test]
fn a_refused_answer_names_its_step() {
    let q: Quirk = Box::new(|r| (r == "C").then(|| "N".to_string()));
    let mut m = FileSession::list(&proto(), Hooks).unwrap();
    let (_, end) = run(&mut m, radio(three(), false, q));
    assert_eq!(
        (failed(&end).0, failed(&end).1.as_str()),
        (Reason::Nak, "f_count")
    );
    for (req, step) in [("O r", "f_open"), ("E 0", "f_entry")] {
        let q: Quirk = Box::new(move |r| (r == req).then(|| "bad".to_string()));
        let mut m = FileSession::list(&proto(), Hooks).unwrap();
        let (_, end) = run(&mut m, radio(three(), false, q));
        assert_eq!(failed(&end).1, step);
    }
}

#[test]
fn without_a_select_step_the_chunks_follow_the_entry() {
    let p = base(|v| {
        v["file_session"]
            .as_object_mut()
            .unwrap()
            .remove("select_step");
    })
    .unwrap();
    let mut m = FileSession::export(&p, 2, Hooks).unwrap();
    let (sent, end) = run(&mut m, radio(three(), false, plain()));
    assert_eq!(sent_names(&sent), ["O r", "C", "E 2", "X"]);
    assert_eq!(end, Action::Done(Outcome::Image(Vec::new())));
    assert_eq!(p.file_session().unwrap().chunk_address, ChunkAddress::Index);
}

#[test]
fn a_protocol_without_a_file_session_has_no_machine() {
    let p = base(|v| {
        v.as_object_mut().unwrap().remove("file_session");
    })
    .unwrap();
    assert!(FileSession::list(&p, Hooks).is_err());
    assert!(p.file_session().is_none());
}

fn files(edit: impl FnOnce(&mut Value)) -> String {
    refusal(base(|v| edit(&mut v["file_session"])))
}

#[test]
fn the_loader_refuses_a_wrong_file_declaration() {
    let m = files(|d| d["chunk_step"] = Value::from("nope"));
    assert!(
        m.starts_with("file_session:") && m.contains("\"nope\""),
        "{m}"
    );
    let m = files(|d| d["close_step"] = Value::from("f_open"));
    assert!(
        m.contains("close_step") && m.contains("another field"),
        "{m}"
    );
    let m = files(|d| d["select_step"] = Value::from("f_count"));
    assert!(
        m.contains("select_step") && m.contains("another field"),
        "{m}"
    );
    let m = refusal(base(|v| v["schema_version"] = Value::from("0.3.20")));
    assert!(
        m.starts_with("file_session:") && m.contains("0.3.21"),
        "{m}"
    );
    for k in [
        "chunk_size",
        "max_entries",
        "max_name_length",
        "max_file_size",
    ] {
        let m = files(|d| d[k] = Value::from(0));
        assert!(m.contains(k) || m.contains("protocol.json"), "{m}");
    }
    let m = files(|d| d["chunk_address"] = Value::from("block"));
    assert!(m.contains("protocol.json"), "{m}");
    let m = files(|d| d["delete_step"] = Value::from("f_close"));
    assert!(m.contains("protocol.json"), "{m}");
}

#[test]
fn the_semantic_check_refuses_a_zero_limit_in_the_region() {
    let v = {
        let mut v = demo_json();
        v["schema_version"] = Value::from("0.3.21");
        v["file_session"] = json!({
            "open_step": "a", "count_step": "b", "entry_step": "c", "chunk_step": "d", "close_step": "e",
            "chunk_size": 0, "chunk_address": "index", "max_entries": 1, "max_name_length": 1, "max_file_size": 1
        });
        v
    };
    let steps = |keys: &[&str]| -> Vec<crate::plan::StepDef> {
        serde_json::from_value(Value::Array(
            keys.iter()
                .map(|k| json!({"key": k, "framing": "line", "timeout_ms": 1, "evidence": "?", "source": ["capture"]}))
                .collect(),
        ))
        .unwrap()
    };
    let e = crate::file_session::check(&v, &steps(&["a", "b", "c", "d", "e"])).unwrap_err();
    assert!(e.to_string().contains("chunk_size is 0"), "{e}");
}

#[test]
fn the_export_tells_the_name_of_its_entry() {
    let mut m = FileSession::export(&proto(), 1, Hooks).unwrap();
    let name = m.name();
    assert!(name.lock().unwrap().is_none());
    run(&mut m, radio(three(), false, plain()));
    assert_eq!(name.lock().unwrap().as_deref(), Some("b.bin"));
}
