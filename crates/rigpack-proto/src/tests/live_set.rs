//! The live-set options (schema 0.3.16, capability P30): the loader refusals, the scope per model, and the tolerant
//! live-memory machines (a refused item continues, a stray answer is skipped, an unanswered item continues).

use serde_json::{json, Value};

use crate::testkit::{demo_json, demo_protocol, DemoHooks};
use crate::{Action, ItemResult, LiveMemory, Machine, Outcome, ProtoError, Protocol};

fn doc(edit: impl FnOnce(&mut Value)) -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.16");
    v["live_set"] = json!([{
        "key": "opts", "models": ["DEMO1"],
        "temporary": [{"item": "gain", "restore": "set"}],
        "link": [{"item": "mode", "opt_in": true}],
        "doc": "d", "evidence": "?", "source": ["capture"]
    }]);
    edit(&mut v["live_set"][0]);
    v
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    Protocol::from_value(&doc(edit))
}

fn refusal(edit: impl FnOnce(&mut Value)) -> String {
    load(edit).expect_err("refused").to_string()
}

#[test]
fn the_options_load_per_model_and_an_undeclared_model_has_none() {
    let p = load(|_| {}).unwrap();
    let o = p.live_set().for_model("DEMO1");
    assert_eq!(o.temporary(), ["gain".to_string()]);
    assert!(o.is_temporary("gain") && !o.is_temporary("mode"));
    assert!(o.link_item("mode").unwrap().opt_in);
    assert_eq!(o.link().len(), 1);
    assert!(!o.is_empty());
    assert!(p.live_set().for_model("OTHER").is_empty());
    assert_eq!(p.live_set().models(), vec!["DEMO1".to_string()]);
    // a dictionary without options declares nothing for every model
    let p = demo_protocol();
    assert!(p.live_set().is_empty() && p.live_set().for_model("DEMO1").is_empty());
}

#[test]
fn a_dictionary_below_0_3_16_that_carries_the_options_is_refused_naming_0_3_16() {
    let mut v = doc(|_| {});
    v["schema_version"] = json!("0.3.15");
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("0.3.16") && e.contains("opts"), "{e}");
}

#[test]
fn each_malformed_entry_is_refused_and_named() {
    let e = refusal(|d| d["temporary"][0]["item"] = json!("volume"));
    assert!(e.contains("opts") && e.contains("volume"), "{e}");
    let e = refusal(|d| d["link"] = json!([{"item": "gain", "opt_in": false}]));
    assert!(
        e.contains("both temporary and link-changing") && e.contains("gain"),
        "{e}"
    );
    let e = refusal(|d| {
        d["temporary"] =
            json!([{"item": "gain", "restore": "set"}, {"item": "gain", "restore": "set"}])
    });
    assert!(e.contains("listed twice") && e.contains("gain"), "{e}");
    let e = refusal(|d| d["models"] = json!(["DEMO1", "DEMO1"]));
    assert!(e.contains("/live_set/0/models"), "{e}");
    let e = refusal(|d| d["models"] = json!([]));
    assert!(e.contains("/live_set/0/models"), "{e}");
    let e = refusal(|d| d["temporary"][0]["restore"] = json!("reset"));
    assert!(e.contains("/live_set/0/temporary/0/restore"), "{e}");
    // an item without a set command is refused by the schema, before the loader
    let mut v = doc(|_| {});
    v["items"][0]["set"] = json!("");
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("/items/0/set"), "{e}");
}

#[test]
fn an_unknown_or_duplicate_model_scope_is_refused() {
    let mut v = doc(|_| {});
    let mut second = v["live_set"][0].clone();
    second["key"] = json!("opts2");
    v["live_set"].as_array_mut().unwrap().push(second);
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("opts2") && e.contains("DEMO1"), "{e}");
    let mut v = doc(|_| {});
    let same = v["live_set"][0].clone();
    v["live_set"].as_array_mut().unwrap().push(same);
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("listed twice"), "{e}");
}

// ---- the tolerant machines

fn sends(a: &[Action]) -> Vec<Vec<u8>> {
    a.iter()
        .filter_map(|x| match x {
            Action::Send(f) => Some(f.clone()),
            _ => None,
        })
        .collect()
}

fn get(keys: &[&str]) -> Box<LiveMemory<DemoHooks>> {
    Box::new(
        LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, keys)
            .unwrap()
            .tolerant(),
    )
}

fn set(pairs: &[(&str, Value)]) -> Box<LiveMemory<DemoHooks>> {
    Box::new(
        LiveMemory::set(&demo_protocol(), "demo_set", DemoHooks, pairs)
            .unwrap()
            .tolerant(),
    )
}

fn done(a: &[Action]) -> Vec<(String, ItemResult)> {
    match a.last() {
        Some(Action::Done(Outcome::Items(items))) => items.clone(),
        o => panic!("not done with items: {o:?}"),
    }
}

#[test]
fn a_refused_item_is_reported_and_the_next_items_are_sent() {
    let mut m = set(&[("gain", json!(5)), ("mode", json!(2)), ("gain", json!(6))]);
    assert_eq!(sends(&m.start(0)), vec![b"G 5\n".to_vec()]);
    assert_eq!(sends(&m.feed(b"ERR\n", 1)), vec![b"M 2\n".to_vec()]);
    assert_eq!(sends(&m.feed(b"OK\n", 2)), vec![b"G 6\n".to_vec()]);
    let end = m.feed(b"G 6\n", 3);
    assert_eq!(
        done(&end),
        vec![
            ("gain".into(), ItemResult::Refused),
            ("mode".into(), ItemResult::Set),
            ("gain".into(), ItemResult::Set),
        ]
    );
}

#[test]
fn a_refused_get_continues_and_a_machine_that_is_not_tolerant_still_fails() {
    let mut m = get(&["gain", "mode"]);
    m.start(0);
    m.feed(b"ERR\n", 1);
    let end = m.feed(b"M=3\n", 2);
    assert_eq!(
        done(&end),
        vec![
            ("gain".into(), ItemResult::Refused),
            ("mode".into(), ItemResult::Value(json!(3)))
        ]
    );
    let mut m =
        LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, &["gain", "mode"]).unwrap();
    m.start(0);
    assert!(matches!(
        m.feed(b"ERR\n", 1).last(),
        Some(Action::Failed(_))
    ));
}

#[test]
fn a_late_or_stray_answer_is_skipped_and_no_value_shifts() {
    let mut m = get(&["gain", "mode"]);
    m.start(0);
    // the answer of the first item, then a late repeat of it while the second is awaited, then a stray line
    assert_eq!(sends(&m.feed(b"G=7\n", 1)), vec![b"M?\n".to_vec()]);
    assert!(m.feed(b"G=7\n", 2).is_empty());
    assert!(m.feed(b"junk\n", 3).is_empty());
    let end = m.feed(b"M=3\n", 4);
    assert_eq!(
        done(&end),
        vec![
            ("gain".into(), ItemResult::Value(json!(7))),
            ("mode".into(), ItemResult::Value(json!(3)))
        ]
    );
    // a set: a stray line before the right answer
    let mut m = set(&[("mode", json!(2))]);
    m.start(0);
    assert!(m.feed(b"G 5\n", 1).is_empty());
    assert_eq!(
        done(&m.feed(b"OK\n", 2)),
        vec![("mode".into(), ItemResult::Set)]
    );
}

#[test]
fn an_item_without_the_right_answer_in_its_timeout_is_unanswered_never_a_stray_value() {
    let mut m = get(&["gain", "mode"]);
    m.start(0);
    assert!(
        m.feed(b"M=3\n", 1).is_empty(),
        "a value of another item is a stray"
    );
    // the timeout of the first item (50 ms) passes
    let a = m.tick(1000);
    assert_eq!(sends(&a), vec![b"M?\n".to_vec()]);
    let end = m.feed(b"M=3\n", 1001);
    assert_eq!(
        done(&end),
        vec![
            ("gain".into(), ItemResult::Unanswered),
            ("mode".into(), ItemResult::Value(json!(3)))
        ]
    );
    // the last item unanswered ends the run with its result
    let mut m = get(&["gain"]);
    m.start(0);
    assert_eq!(
        done(&m.tick(1000)),
        vec![("gain".into(), ItemResult::Unanswered)]
    );
}

#[test]
fn a_stray_answer_and_the_right_one_in_one_push_give_the_right_value() {
    let mut m = get(&["mode"]);
    m.start(0);
    let end = m.feed(b"G=7\nM=3\n", 1);
    assert_eq!(
        done(&end),
        vec![("mode".into(), ItemResult::Value(json!(3)))]
    );
    // a machine that is not tolerant still hands over the first frame only
    let mut m = LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, &["mode"]).unwrap();
    m.start(0);
    assert!(matches!(
        m.feed(b"G=7\nM=3\n", 1).last(),
        Some(Action::Failed(_))
    ));
}
