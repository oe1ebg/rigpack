//! Protocol generations, the minimum firmware and the variant query (schema 0.3.11, capability P29).

use serde_json::{json, Value};

use crate::action::{Action, Outcome, Reason};
use crate::generation::{standing, Choice, Standing};
use crate::testkit::demo_json;
use crate::{AnswerError, Identify, IdentifyHooks, Machine, ProtoError, Protocol};

const EV: [&str; 1] = ["capture"];

fn mark(mut v: Value) -> Value {
    v["evidence"] = json!("?");
    v["source"] = json!(EV);
    v
}

fn generation(key: &str, threshold: &str, sequences: &[&str]) -> Value {
    mark(json!({"key": key, "threshold": threshold, "sequences": sequences}))
}

fn query() -> Value {
    mark(json!({
        "entry": "r_var", "models": ["M1"], "step": "ident",
        "error_replies": [{"reply": "4552520a", "variant": "M2"}]
    }))
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.11");
    v["read_allowlist"].as_array_mut().unwrap().push(mark(
        json!({"id": "r_var", "match": {"kind": "literal", "bytes": "5641520a"}}),
    ));
    v["minimum_firmware"] = mark(json!({"version": "1.5"}));
    v["generations"] = json!([
        generation("old", "1.5", &["demo_read"]),
        generation("new", "2.10", &["demo_read", "demo_write"]),
        generation("newer", "10", &["demo_write"]),
    ]);
    v["variant_query"] = query();
    edit(&mut v);
    Protocol::from_value(&v)
}

fn refused(r: Result<Protocol, ProtoError>, section: &str, text: &str) {
    let e = r
        .err()
        .unwrap_or_else(|| panic!("{section} {text}: loaded"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message } if step == section && message.contains(text)),
        "{section} {text}: {e}"
    );
}

#[test]
fn a_dictionary_without_the_sections_loads_as_before_and_has_no_generation() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.11");
    let p = Protocol::from_value(&v).unwrap();
    let g = p.generations();
    assert!(g.list().is_empty() && g.minimum().is_none() && g.variant_query().is_none());
    for fw in ["", "1.0", "99"] {
        assert_eq!(g.choose(fw), Choice::None, "{fw}");
    }
    assert_eq!(g.variant_of(b"ERR\n"), None);
}

#[test]
fn the_generation_is_the_last_one_at_or_below_the_firmware() {
    let p = with(|_| {}).unwrap();
    let g = p.generations();
    let key = |fw: &str| match g.choose(fw) {
        Choice::Generation(x) => x.key.clone(),
        other => format!("{other:?}"),
    };
    // at, just below and just above each threshold; numeric order: 10 is above 9
    assert_eq!(key("1.5"), "old");
    assert_eq!(key("1.5.0"), "old");
    assert_eq!(key("1.9.9"), "old");
    assert_eq!(key("2.9"), "old");
    assert_eq!(key("2.10"), "new");
    assert_eq!(key("2.10.1"), "new");
    assert_eq!(key("9.99"), "new");
    assert_eq!(key("10"), "newer");
    assert_eq!(key("10.0.1"), "newer");
    // an unknown firmware selects the first generation and is never below the minimum
    assert_eq!(key(""), "old");
    assert_eq!(key("  "), "old");
    assert_eq!(key("x.y"), "old");
    // below the minimum, with the minimum named
    assert_eq!(g.choose("1.4.9"), Choice::BelowMinimum("1.5"));
    assert_eq!(g.choose("0"), Choice::BelowMinimum("1.5"));
    assert_eq!(g.minimum(), Some("1.5"));
}

#[test]
fn the_standing_of_a_firmware_against_a_minimum() {
    assert_eq!(standing("1.5", "1.4"), Standing::Below);
    assert_eq!(standing("1.5", "1.5"), Standing::AtOrAbove);
    assert_eq!(standing("1.5", "1.10"), Standing::AtOrAbove);
    assert_eq!(standing("1.5", ""), Standing::Unknown);
    assert_eq!(standing("1.5", "beta"), Standing::Unknown);
    assert_eq!(standing("1.5", " 1.4 "), Standing::Below);
    assert_eq!(standing("bad", "1.0"), Standing::AtOrAbove);
}

#[test]
fn the_loader_refuses_each_bad_declaration_naming_its_section() {
    refused(
        with(|v| v["minimum_firmware"]["version"] = json!("1.x")),
        "minimum_firmware",
        "does not parse",
    );
    refused(
        with(|v| v["generations"][1]["key"] = json!("old")),
        "generations",
        "listed twice",
    );
    refused(
        with(|v| v["generations"][1]["threshold"] = json!("1.5")),
        "generations",
        "not above",
    );
    refused(
        with(|v| v["generations"][2]["threshold"] = json!("2.9")),
        "generations",
        "not above",
    );
    refused(
        with(|v| v["generations"][0]["threshold"] = json!("1.4")),
        "generations",
        "below the minimum",
    );
    refused(
        with(|v| v["generations"][1]["threshold"] = json!("2.x")),
        "generations",
        "does not parse",
    );
    refused(
        with(|v| v["generations"][1]["threshold"] = json!("2..1")),
        "generations",
        "does not parse",
    );
    refused(
        with(|v| v["generations"][1]["sequences"] = json!(["nope"])),
        "generations",
        "no sequence",
    );
    refused(
        with(|v| v["variant_query"]["entry"] = json!("w_block")),
        "variant_query",
        "not in read_allowlist",
    );
    refused(
        with(|v| v["variant_query"]["entry"] = json!("r_diag")),
        "variant_query",
        "opt_in",
    );
    refused(
        with(|v| v["variant_query"]["step"] = json!("nope")),
        "variant_query",
        "no step",
    );
    refused(
        with(|v| {
            v["variant_query"]["error_replies"] = json!([
                {"reply": "4552520a", "variant": "M2"},
                {"reply": "4552520a", "variant": "M3"}
            ])
        }),
        "variant_query",
        "listed twice",
    );
    refused(
        with(|v| {
            v["variant_query"]["error_replies"] = json!([
                {"reply": "4552520a", "variant": "M2"},
                {"reply": "4552530a", "variant": "M2"}
            ])
        }),
        "variant_query",
        "select the variant",
    );
    refused(
        with(|v| v["variant_query"]["error_replies"][0]["variant"] = json!("M1")),
        "variant_query",
        "one of the models",
    );
    // the schema refuses a malformed section
    assert!(with(|v| v["variant_query"]["error_replies"][0]["reply"] = json!("zz")).is_err());
    assert!(with(|v| v["generations"] = json!([])).is_err());
}

#[test]
fn a_targeted_query_entry_is_refused() {
    refused(
        with(|v| {
            let e = v["read_allowlist"]
                .as_array_mut()
                .unwrap()
                .last_mut()
                .unwrap();
            e["targets"] = json!(["M1"]);
        }),
        "variant_query",
        "targets",
    );
}

struct Hooks;

impl IdentifyHooks for Hooks {
    fn ident_request(&self) -> Vec<u8> {
        b"ID\n".to_vec()
    }

    fn check_ident(&self, answer: &[u8]) -> Result<(String, String), AnswerError> {
        let text = std::str::from_utf8(answer).map_err(|_| AnswerError::Unexpected)?;
        let mut w = text.trim_end().split(' ');
        match (w.next(), w.next(), w.next()) {
            (Some(m), Some(f), None) if m.starts_with('M') => Ok((m.into(), f.into())),
            _ => Err(AnswerError::Nak),
        }
    }

    fn size_of(&self, model: &str) -> usize {
        model.len()
    }

    fn query_request(&self) -> Vec<u8> {
        b"VAR\n".to_vec()
    }

    fn normal_answer(&self, answer: &[u8]) -> bool {
        answer == b"OK\n"
    }
}

fn machine() -> Identify<Hooks> {
    Identify::new(&with(|_| {}).unwrap(), Hooks).unwrap()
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

fn identity(actions: &[Action]) -> (String, String, usize) {
    match actions {
        [Action::Done(Outcome::Identity(i))] => (i.model.clone(), i.firmware.clone(), i.size),
        other => panic!("{other:?}"),
    }
}

#[test]
fn the_identify_machine_sends_the_query_for_its_models_and_each_declared_reply_selects_its_variant()
{
    let mut m = machine();
    let start = m.start(0);
    assert_eq!(sends(&start), [b"ID\n".to_vec()]);
    assert!(matches!(start[0], Action::Configure(_)));
    let asked = m.feed(b"M1 2.10\n", 1);
    assert_eq!(sends(&asked), [b"VAR\n".to_vec()]);
    // the declared error reply selects the variant model code, the firmware stays
    assert_eq!(
        identity(&m.feed(b"ERR\n", 2)),
        ("M2".into(), "2.10".into(), 2)
    );
    assert!(m.feed(b"OK\n", 3).is_empty());
    // the normal answer keeps the model
    let mut m = machine();
    m.start(0);
    m.feed(b"M1 1.7\n", 1);
    assert_eq!(
        identity(&m.feed(b"OK\n", 2)),
        ("M1".into(), "1.7".into(), 2)
    );
    // any other reply ends the run
    let mut m = machine();
    m.start(0);
    m.feed(b"M1 1.7\n", 1);
    let end = m.feed(b"ERX\n", 2);
    assert!(matches!(&end[..], [Action::Failed(f)] if f.reason == Reason::UnexpectedAnswer));
}

#[test]
fn a_model_outside_the_list_sends_no_query_and_a_bad_ident_answer_fails() {
    let mut m = machine();
    m.start(0);
    assert_eq!(
        identity(&m.feed(b"M3 1.0\n", 1)),
        ("M3".into(), "1.0".into(), 2)
    );
    let mut m = machine();
    m.start(0);
    let end = m.feed(b"garbage\n", 1);
    assert!(
        matches!(&end[..], [Action::Failed(f)] if f.reason == Reason::Nak && f.step == "ident")
    );
    // a protocol without a query never asks
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.11");
    let mut m = Identify::new(&Protocol::from_value(&v).unwrap(), Hooks).unwrap();
    m.start(0);
    assert_eq!(
        identity(&m.feed(b"M1 1.0\n", 1)),
        ("M1".into(), "1.0".into(), 2)
    );
}
