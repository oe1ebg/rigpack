//! The restore declaration of the toyclone pack (schema 0.3.17, P31): the entry of the made-up model `TC1C`, the
//! backup-file hook (F25) through the container, and the restart mode of the fake radio.

use rigpack_codec::defaults::Params;
use rigpack_codec::Kit;
use rigpack_proto::{Action, BlockHooks, DriverPack, Identity, Outcome};
use serde_json::json;

use crate::fake_radio::FakeRadio;
use crate::gate::TcGate;
use crate::proto::TcHooks;
use crate::{CONTAINER, CONTAINER_STATE_AT, IMAGE, TOYCLONE};

static KIT: Kit = Kit::new(&[&TOYCLONE]);

fn id(model: &str) -> Identity {
    Identity {
        model: model.to_string(),
        firmware: String::new(),
        size: 0,
    }
}

fn default_of(format: &str, model: &str) -> Vec<u8> {
    let params = Params::from([("model".to_owned(), json!(model))]);
    KIT.build_from_defaults("toyclone", format, model, &params, &json!({}))
        .unwrap()
        .0
}

#[test]
fn tc1c_declares_the_order_and_the_restart_bounds_and_no_other_model_declares_one() {
    let r = TcGate::restore(&id("TC1C")).unwrap();
    assert_eq!(r.items, ["squelch".to_string(), "backlight".to_string()]);
    assert_eq!((r.limit_ms, r.poll_ms), (2000, 100));
    for model in ["TC1A", "TC1B", "TC1D", "NOPE"] {
        assert!(TcGate::restore(&id(model)).is_none(), "{model}");
    }
    let o = TcGate::live_set_options(&id("TC1C"));
    assert!(o.is_temporary(&r.items[0]));
    assert_eq!(o.link()[0].item, r.items[1]);
}

#[test]
fn the_declared_models_are_models_of_the_pack() {
    let p = crate::proto::protocol();
    for m in p.restore().models() {
        assert!(crate::driver::expected_identity(&m).is_some(), "{m}");
    }
}

#[test]
fn a_container_tells_its_embedded_image_and_whether_its_state_is_radio_read() {
    let mut c = default_of(CONTAINER, "TC1A");
    let (image, radio_read) = TcGate::backup_state(&c).unwrap();
    assert!(!radio_read, "a new file");
    assert_eq!(image, default_of(IMAGE, "TC1A"));
    c[CONTAINER_STATE_AT] = 1;
    assert!(TcGate::backup_state(&c).unwrap().1);
    c[CONTAINER_STATE_AT] = 9;
    assert!(!TcGate::backup_state(&c).unwrap().1, "outside the enum");
    c.truncate(5);
    let (image, radio_read) = TcGate::backup_state(&c).unwrap();
    assert!(image.is_empty() && !radio_read);
}

#[test]
fn a_raw_image_has_no_state_marker() {
    assert!(TcGate::backup_state(&default_of(IMAGE, "TC1A")).is_none());
    assert!(TcGate::backup_state(&[]).is_none());
}

fn probe(radio: &mut FakeRadio) -> Option<String> {
    let mut m = TcGate::identify_machine().unwrap();
    let mut actions = m.start(0);
    loop {
        let mut next = Vec::new();
        for a in actions {
            match a {
                Action::Send(f) => {
                    next = m.feed(&radio.answer(&f)?, 1);
                }
                Action::Done(Outcome::Identity(i)) => return Some(i.model),
                Action::Failed(e) => panic!("{e:?}"),
                _ => {}
            }
        }
        actions = next;
    }
}

fn finish_write_and_read_back(radio: &mut FakeRadio, model: &str) {
    assert!(radio.answer(&TcHooks.end_frame().unwrap()).is_some());
    let mut m = TcGate::read_machine(&id(model)).unwrap();
    let mut actions = m.start(0);
    loop {
        let mut next = Vec::new();
        for a in actions {
            match a {
                Action::Send(f) => next = m.feed(&radio.answer(&f).unwrap(), 1),
                Action::Done(_) => return,
                Action::Failed(e) => panic!("{e:?}"),
                _ => {}
            }
        }
        actions = next;
    }
}

fn tc1c_image() -> Vec<u8> {
    let mut b = default_of(IMAGE, "TC1A");
    b[4..8].copy_from_slice(b"TC1C");
    b
}

#[test]
fn a_restarting_radio_is_silent_after_the_read_back_for_the_set_probes_and_then_answers_with_its_model(
) {
    let mut radio = FakeRadio::new(tc1c_image()).restarts_after(2);
    finish_write_and_read_back(&mut radio, "TC1C");
    assert_eq!(probe(&mut radio), None);
    assert_eq!(probe(&mut radio), None);
    assert_eq!(probe(&mut radio).as_deref(), Some("TC1C"));
    // the restart is over: the plain ident answer of generation 1 is back, and live sets work
    assert_eq!(probe(&mut radio).as_deref(), Some("TC1A"));
    assert!(radio.answer(b"SQL 4\r").is_some());
}

#[test]
fn a_radio_that_restarts_with_no_silence_answers_the_first_probe_and_one_that_never_restarts_never_does(
) {
    let mut radio = FakeRadio::new(tc1c_image()).restarts_after(0);
    finish_write_and_read_back(&mut radio, "TC1C");
    assert_eq!(probe(&mut radio).as_deref(), Some("TC1C"));
    let mut radio = FakeRadio::new(tc1c_image()).never_restarts();
    finish_write_and_read_back(&mut radio, "TC1C");
    for _ in 0..5 {
        assert_eq!(probe(&mut radio), None);
    }
}

#[test]
fn a_radio_without_restart_mode_answers_the_probe_at_once() {
    let mut radio = FakeRadio::new(tc1c_image());
    finish_write_and_read_back(&mut radio, "TC1C");
    assert_eq!(probe(&mut radio).as_deref(), Some("TC1A"));
}
