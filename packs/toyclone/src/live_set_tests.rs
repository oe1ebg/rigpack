//! The live-set options of the toyclone pack (schema 0.3.16, P30): the declaration of the made-up model `TC1C`, the
//! tolerant live machines against the fake radio (a refused item, a late answer, an unanswered item), the interrupt
//! flag of the fake radio, and the restore frame, which is the item's own set command with the old value.

use std::sync::atomic::Ordering;

use rigpack_proto::{Action, DriverPack, Identity, ItemResult, Machine, Outcome};
use serde_json::{json, Value};

use crate::fake_radio::FakeRadio;
use crate::gate::TcGate;

fn id(model: &str) -> Identity {
    Identity {
        model: model.to_string(),
        firmware: String::new(),
        size: 0,
    }
}

fn run(m: &mut dyn Machine, radio: &mut FakeRadio) -> (Vec<Vec<u8>>, Action) {
    let mut sent = Vec::new();
    let mut actions = m.start(0);
    loop {
        let mut next = Vec::new();
        for a in actions {
            match a {
                Action::Send(f) => {
                    next = match radio.answer(&f) {
                        Some(answer) => m.feed(&answer, 1),
                        None => m.tick(u64::MAX),
                    };
                    sent.push(f);
                }
                end @ (Action::Done(_) | Action::Failed(_)) => return (sent, end),
                _ => {}
            }
        }
        actions = next;
    }
}

fn items(end: Action) -> Vec<(String, ItemResult)> {
    match end {
        Action::Done(Outcome::Items(items)) => items,
        other => panic!("not done with items: {other:?}"),
    }
}

fn set(model: &str, radio: &mut FakeRadio, pairs: &[(&str, Value)]) -> (Vec<Vec<u8>>, Action) {
    let mut m = TcGate::live_set_machine(&id(model), pairs).unwrap();
    run(&mut *m, radio)
}

fn get(model: &str, radio: &mut FakeRadio, keys: &[&str]) -> (Vec<Vec<u8>>, Action) {
    let mut m = TcGate::live_get_machine(&id(model), keys).unwrap();
    run(&mut *m, radio)
}

#[test]
fn tc1c_declares_one_temporary_and_one_link_item_and_the_other_models_declare_nothing() {
    let o = TcGate::live_set_options(&id("TC1C"));
    assert_eq!(o.temporary(), ["squelch".to_string()]);
    assert_eq!(o.link().len(), 1);
    assert_eq!(o.link()[0].item, "backlight");
    assert!(o.link()[0].opt_in);
    for model in ["TC1A", "TC1B", "TC1D", "NOPE"] {
        assert!(TcGate::live_set_options(&id(model)).is_empty(), "{model}");
    }
}

#[test]
fn a_model_without_options_keeps_the_machines_that_fail_on_a_refusal() {
    let mut radio = FakeRadio::new(vec![0; 16]).nak_set("squelch");
    let (_, end) = set(
        "TC1A",
        &mut radio,
        &[("squelch", json!(4)), ("volume", json!(7))],
    );
    assert!(matches!(end, Action::Failed(_)), "{end:?}");
    assert_eq!(radio.live_value("volume"), Some("5"));
}

#[test]
fn a_refused_item_is_reported_and_the_next_items_are_sent() {
    let mut radio = FakeRadio::new(vec![0; 16]).nak_set("volume");
    let (sent, end) = set(
        "TC1C",
        &mut radio,
        &[
            ("volume", json!(9)),
            ("squelch", json!(4)),
            ("backlight", json!(3)),
        ],
    );
    assert_eq!(sent.len(), 3);
    assert_eq!(
        items(end),
        vec![
            ("volume".into(), ItemResult::Refused),
            ("squelch".into(), ItemResult::Set),
            ("backlight".into(), ItemResult::Set),
        ]
    );
    assert_eq!(radio.live_value("volume"), Some("5"));
    assert_eq!(radio.live_value("squelch"), Some("4"));
}

#[test]
fn a_late_answer_before_the_right_one_does_not_shift_a_value() {
    let mut radio = FakeRadio::new(vec![0; 16])
        .with_live_value("volume", "8")
        .late_answer_before("squelch", b"VOL=8\r");
    let (_, end) = get("TC1C", &mut radio, &["volume", "squelch"]);
    assert_eq!(
        items(end),
        vec![
            ("volume".into(), ItemResult::Value(json!(8))),
            ("squelch".into(), ItemResult::Value(json!(2))),
        ]
    );
}

#[test]
fn an_item_the_radio_does_not_answer_is_unanswered_and_the_run_goes_on() {
    let mut radio = FakeRadio::new(vec![0; 16])
        .silent_get("volume")
        .nak_get("backlight");
    let (sent, end) = get("TC1C", &mut radio, &["volume", "squelch", "backlight"]);
    assert_eq!(sent.len(), 3);
    assert_eq!(
        items(end),
        vec![
            ("volume".into(), ItemResult::Unanswered),
            ("squelch".into(), ItemResult::Value(json!(2))),
            ("backlight".into(), ItemResult::Refused),
        ]
    );
}

#[test]
fn the_restore_frame_is_the_set_frame_of_the_item_with_the_old_value() {
    let mut radio = FakeRadio::new(vec![0; 16]);
    let (sent, _) = set("TC1C", &mut radio, &[("squelch", json!(4))]);
    let (restore, end) = set("TC1C", &mut radio, &[("squelch", json!(2))]);
    assert_eq!(restore, vec![b"SQL 2\r".to_vec()]);
    assert_eq!(sent, vec![b"SQL 4\r".to_vec()]);
    assert_eq!(items(end), vec![("squelch".into(), ItemResult::Set)]);
    assert_eq!(radio.live_value("squelch"), Some("2"));
}

#[test]
fn the_fake_radio_raises_the_interrupt_flag_at_the_chosen_live_set_frame() {
    let mut radio = FakeRadio::new(vec![0; 16]).interrupt_at_live_set(2);
    let flag = radio.interrupt_flag();
    assert!(!flag.load(Ordering::SeqCst));
    radio.answer(b"VOL 3\r");
    assert!(!flag.load(Ordering::SeqCst));
    radio.answer(b"SQL 3\r");
    assert!(flag.load(Ordering::SeqCst));
}
