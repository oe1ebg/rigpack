//! Unsolicited events (schema 0.3.28, ADR 0037): the loader and the routing in the shared machine core.

use serde_json::{json, Value};

use crate::testkit::{demo_json, DemoHooks};
use crate::{Action, LiveMemory, Machine, Outcome, Protocol, Reason};

/// The demo protocol at 0.3.28 with one event on the `line` framing: a line that starts with `21` (`!`).
fn with_events() -> Protocol {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["events"] = json!([
        {"id": "alert", "framing": "line", "offset": 0, "bytes": "21", "doc": "A made-up alert line."},
        {"id": "noted", "framing": "line", "offset": 1, "bytes": "4e54", "doc": "A made-up note."}
    ]);
    Protocol::from_value(&v).unwrap()
}

fn get(p: &Protocol) -> LiveMemory<DemoHooks> {
    LiveMemory::get(p, "demo_get", DemoHooks, &["gain"]).unwrap()
}

fn done(a: &[Action]) -> Option<&Outcome> {
    a.iter().find_map(|x| match x {
        Action::Done(o) => Some(o),
        _ => None,
    })
}

#[test]
fn a_protocol_without_events_has_none_and_take_events_is_empty() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.events().is_empty() && p.ble().is_none());
    let mut m = get(&p);
    m.start(0);
    assert!(done(&m.feed(b"G=7\n", 1)).is_some());
    assert!(m.take_events().is_empty());
}

#[test]
fn an_event_before_the_answer_is_set_aside_and_the_answer_still_counts() {
    let p = with_events();
    assert_eq!(p.events().len(), 2);
    let mut m = get(&p);
    m.start(0);
    let a = m.feed(b"!hi\n", 10);
    assert!(a.is_empty(), "{a:?}");
    let a = m.feed(b"G=7\n", 20);
    assert_eq!(
        done(&a),
        Some(&Outcome::Values(vec![("gain".into(), json!(7))]))
    );
    let e = m.take_events();
    assert_eq!(e.len(), 1);
    assert_eq!(
        (e[0].id.as_str(), e[0].frame.as_slice(), e[0].at),
        ("alert", &b"!hi\n"[..], 10)
    );
    assert!(m.take_events().is_empty());
}

#[test]
fn an_event_in_the_same_feed_as_the_answer_is_set_aside_before_or_after_it() {
    for chunk in [&b"!hi\nG=7\n"[..], &b"G=7\n!hi\n"[..]] {
        let mut m = get(&with_events());
        m.start(0);
        let a = m.feed(chunk, 5);
        assert!(done(&a).is_some(), "{a:?}");
        assert_eq!(m.take_events().len(), 1);
    }
    let mut m = get(&with_events());
    m.start(0);
    m.feed(b"xNT\n", 3);
    assert_eq!(m.take_events()[0].id, "noted");
}

#[test]
fn events_never_move_the_deadline() {
    let mut m = get(&with_events());
    m.start(0);
    for t in [10, 20, 30, 40] {
        let a = m.feed(b"!x\n", t);
        assert!(a.iter().all(|x| matches!(x, Action::Wait(50))), "{a:?}");
    }
    let a = m.tick(50);
    assert!(
        matches!(a.last(), Some(Action::Failed(f)) if f.reason == Reason::Timeout),
        "{a:?}"
    );
    assert_eq!(m.take_events().len(), 4);
}

#[test]
fn a_tolerant_run_does_not_count_an_event_as_a_stray() {
    let p = with_events();
    let mut m = LiveMemory::get(&p, "demo_get", DemoHooks, &["gain"])
        .unwrap()
        .tolerant();
    m.start(0);
    let a = m.feed(b"!x\nG=7\n", 4);
    assert!(
        matches!(done(&a), Some(Outcome::Items(items)) if items.len() == 1),
        "{a:?}"
    );
    assert_eq!(m.take_events().len(), 1);
}

#[test]
fn a_frame_of_another_framing_or_other_bytes_is_not_an_event() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["events"] = json!([{"id": "e", "framing": "blk", "offset": 0, "bytes": "21", "doc": "x"}]);
    let p = Protocol::from_value(&v).unwrap();
    let mut m = get(&p);
    m.start(0);
    let a = m.feed(b"!hi\nG=7\n", 5);
    assert!(done(&a).is_some() || a.iter().any(|x| matches!(x, Action::Failed(_))));
    assert!(m.take_events().is_empty());
    let def = &p.events()[0];
    assert!(!def.matches("line", b"!") && !def.matches("blk", b"") && def.matches("blk", b"!"));
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, String> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["events"] =
        json!([{"id": "alert", "framing": "line", "offset": 0, "bytes": "21", "doc": "x"}]);
    edit(&mut v);
    Protocol::from_value(&v).map_err(|e| e.to_string())
}

#[test]
fn a_bad_event_is_refused_and_the_error_names_its_id() {
    let e = load(|v| v["events"][0]["framing"] = json!("nope")).unwrap_err();
    assert!(e.contains("alert") && e.contains("nope"), "{e}");
    let e = load(|v| {
        let first = v["events"][0].clone();
        v["events"].as_array_mut().unwrap().push(first);
    })
    .unwrap_err();
    assert!(e.contains("alert") && e.contains("twice"), "{e}");
    let e = load(|v| v["events"][0]["bytes"] = json!("")).unwrap_err();
    assert!(e.contains("bytes"), "{e}");
    let e = load(|v| v["events"][0]["bytes"] = json!("2")).unwrap_err();
    assert!(e.contains("bytes") || e.contains("pattern"), "{e}");
}

#[test]
fn events_need_schema_0_3_28() {
    for old in ["0.3.0", "0.3.27"] {
        let e = load(|v| v["schema_version"] = json!(old)).unwrap_err();
        assert!(
            e.contains("alert")
                && e.contains("the section events needs a schema_version of 0.3.28 or above"),
            "{e}"
        );
    }
    assert!(load(|v| v["schema_version"] = json!("0.3.28")).is_ok());
}

#[test]
fn the_event_loader_reports_a_malformed_section() {
    let e = load(|v| v["events"] = json!("x")).unwrap_err();
    assert!(e.contains("events"), "{e}");
}
