use serde_json::{json, Value};

use crate::testkit::{demo_protocol, drive, DemoHooks, DemoRadio, Fault};
use crate::{Action, Failure, LiveMemory, Machine, Outcome, ProtoError, Reason};

fn radio(fault: Fault) -> DemoRadio {
    DemoRadio::new(Vec::new(), fault)
}

fn get(keys: &[&str], fault: Fault, chunk: usize) -> (Vec<Action>, DemoRadio) {
    let mut m = LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, keys).unwrap();
    let mut r = radio(fault);
    (drive(&mut m, &mut r, chunk), r)
}

fn set(pairs: &[(&str, Value)], fault: Fault) -> (Vec<Action>, DemoRadio) {
    let mut m = LiveMemory::set(&demo_protocol(), "demo_set", DemoHooks, pairs).unwrap();
    let mut r = radio(fault);
    (drive(&mut m, &mut r, 0), r)
}

fn failed(a: &[Action]) -> &Failure {
    match a.last() {
        Some(Action::Failed(f)) => f,
        o => panic!("not failed: {o:?}"),
    }
}

#[test]
fn a_get_of_three_items_sends_three_frames_in_order() {
    let (a, r) = get(&["mode", "gain", "mode"], Fault::None, 0);
    assert_eq!(
        r.seen,
        vec![b"M?\n".to_vec(), b"G?\n".to_vec(), b"M?\n".to_vec()]
    );
    let want = Outcome::Values(vec![
        ("mode".into(), json!(3)),
        ("gain".into(), json!(7)),
        ("mode".into(), json!(3)),
    ]);
    assert_eq!(a.last(), Some(&Action::Done(want)));
    assert_eq!(
        get(&["gain"], Fault::None, 1).0,
        get(&["gain"], Fault::None, 0).0
    );
}

#[test]
fn a_set_of_two_items_sends_two_frames_and_completes() {
    let (a, r) = set(&[("gain", json!(5)), ("mode", json!(2))], Fault::None);
    assert_eq!(r.seen, vec![b"G 5\n".to_vec(), b"M 2\n".to_vec()]);
    assert_eq!(a.last(), Some(&Action::Done(Outcome::Completed)));
}

#[test]
fn only_one_command_is_in_flight() {
    let mut m =
        LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, &["gain", "mode"]).unwrap();
    let a = m.start(0);
    assert_eq!(a.iter().filter(|x| matches!(x, Action::Send(_))).count(), 1);
    // half of an answer: nothing is sent
    assert!(m.feed(b"G=", 1).is_empty());
    let a = m.feed(b"7\n", 2);
    assert_eq!(a.iter().filter(|x| matches!(x, Action::Send(_))).count(), 1);
}

#[test]
fn an_unknown_key_or_an_unencodable_value_is_refused_before_any_send() {
    let p = demo_protocol();
    let e = LiveMemory::get(&p, "demo_get", DemoHooks, &["gain", "volume"])
        .err()
        .unwrap();
    assert_eq!(
        e,
        ProtoError::UnknownItem {
            step: "demo_get".into(),
            key: "volume".into()
        }
    );
    assert!(e.to_string().contains("volume"));
    let e = LiveMemory::set(&p, "demo_set", DemoHooks, &[("volume", json!(1))])
        .err()
        .unwrap();
    assert!(matches!(e, ProtoError::UnknownItem { .. }));
    let e = LiveMemory::set(&p, "demo_set", DemoHooks, &[("gain", json!("x"))])
        .err()
        .unwrap();
    assert!(matches!(&e, ProtoError::Value { key, .. } if key == "gain"));
    assert!(LiveMemory::get(&p, "demo_read", DemoHooks, &["gain"]).is_err());
}

#[test]
fn failures_name_the_step_and_the_item() {
    let cases = [
        (Fault::Silent(1), Reason::Timeout),
        (Fault::Nak(1), Reason::Nak),
        (Fault::Short(1), Reason::ShortAnswer),
        (Fault::Wrong(1), Reason::UnexpectedAnswer),
    ];
    for (fault, reason) in cases {
        let (a, _) = get(&["gain", "mode"], fault, 0);
        let f = failed(&a);
        assert_eq!(
            (f.reason, f.step.as_str(), f.key.as_deref(), f.address),
            (reason, "live_get", Some("mode"), None),
            "{fault:?}"
        );
    }
    let (a, _) = set(&[("gain", json!(1))], Fault::Wrong(0));
    assert_eq!(
        (failed(&a).reason, failed(&a).step.as_str()),
        (Reason::UnexpectedAnswer, "live_set")
    );
    let (a, _) = set(&[("mode", json!(1))], Fault::Nak(0));
    assert_eq!(failed(&a).reason, Reason::Nak);
}

#[test]
fn an_answer_that_does_not_decode_is_unexpected() {
    let mut m = LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, &["gain"]).unwrap();
    m.start(0);
    assert_eq!(
        failed(&m.feed(b"G=x\n", 1)).reason,
        Reason::UnexpectedAnswer
    );
    let mut m = LiveMemory::get(&demo_protocol(), "demo_get", DemoHooks, &["gain"]).unwrap();
    m.start(0);
    assert_eq!(failed(&m.disconnected()).reason, Reason::Disconnected);
}

mod driver_pack_defaults {
    use serde_json::json;

    use crate::{ApprovedImage, DriverPack, GatePack, Identity, Machine, ProtoError, Session};

    struct Bare;

    impl GatePack for Bare {
        const ID: &'static str = "bare";
        const PROTOCOL: &'static str = "";
        const REFINEMENTS: &'static [crate::gate::Refinement] = &[];
        const RESOLVERS: &'static [crate::Resolver] = &[];
    }

    impl DriverPack for Bare {
        fn model_access(_: &str) -> crate::ModelAccess {
            crate::ModelAccess {
                status: rigpack_spec::ModelStatus::Unknown,
                read: true,
                write: true,
            }
        }
        fn spec() -> &'static rigpack_spec::Spec {
            unreachable!("the live tests never read the spec")
        }
        fn identity(_: &[u8]) -> Option<Identity> {
            None
        }
        fn read_machine(_: &Identity) -> crate::Result<Box<dyn Machine>> {
            unreachable!()
        }
        fn write_machine(_: &Identity, _: ApprovedImage) -> crate::Result<Box<dyn Machine>> {
            unreachable!()
        }
        fn session(_: &Identity) -> Session<'_> {
            Session::default()
        }
        fn regions(_: &Identity) -> &'static [rigpack_spec::Region] {
            &[]
        }
    }

    #[test]
    fn the_live_factories_default_to_a_pack_error() {
        let id = Identity {
            model: "m".into(),
            firmware: "f".into(),
            size: 1,
        };
        assert!(matches!(
            Bare::live_get_machine(&id, &["volume"]),
            Err(ProtoError::Spec { step, message }) if step == "live" && message.contains("no live items")
        ));
        assert!(matches!(
            Bare::live_set_machine(&id, &[("volume", json!(1))]),
            Err(ProtoError::Spec { step, .. }) if step == "live"
        ));
    }

    #[test]
    fn the_identify_factory_defaults_to_a_pack_error() {
        assert!(matches!(
            Bare::identify_machine(),
            Err(ProtoError::Spec { step, message }) if step == "identify" && message.contains("no identify machine")
        ));
    }

    #[test]
    fn an_identity_outcome_carries_the_identity() {
        let id = Identity {
            model: "m".into(),
            firmware: String::new(),
            size: 0,
        };
        assert_eq!(
            crate::Outcome::Identity(id.clone()),
            crate::Outcome::Identity(id)
        );
    }
}
