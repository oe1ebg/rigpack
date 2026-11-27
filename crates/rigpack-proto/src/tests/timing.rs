//! The timing and retry declarations of a sequence (schema 0.3.9, capabilities P23 and P24): the loader and the machines.

use serde_json::{json, Value};

use crate::machine::Core;
use crate::plan::SequenceKind;
use crate::testkit::{approved, demo_json, DemoHooks, DemoRadio, Fault};
use crate::timing::{line_time_ms, MAX_RETRY};
use crate::{
    Action, BlockClone, LiveMemory, Machine, Millis, ProtoError, Protocol, Reason, Repeat,
    RepeatedStart, RetryDecl,
};

const IMG: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
const NEW: [u8; 10] = [1, 2, 9, 9, 8, 8, 8, 8, 7, 7];
const DECL: [&str; 2] = ["capture", "capture"];

fn base(extra: Value) -> Value {
    let mut p = json!({"evidence": "?", "source": [DECL[0]]});
    for (k, v) in extra.as_object().unwrap() {
        p[k] = v.clone();
    }
    p
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.9");
    edit(&mut v);
    Protocol::from_value(&v)
}

fn timing(index: usize, t: Value) -> impl FnOnce(&mut Value) {
    move |v: &mut Value| v["sequences"][index]["timing"] = base(t)
}

fn retry(index: usize, t: Value) -> impl FnOnce(&mut Value) {
    move |v: &mut Value| v["sequences"][index]["retry"] = base(t)
}

fn refused(r: Result<Protocol, ProtoError>, who: &str, text: &str) {
    let e = r.err().unwrap_or_else(|| panic!("{who} {text}: loaded"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message } if step == who && message.contains(text)),
        "{who} {text}: {e}"
    );
}

#[test]
fn valid_declarations_load_and_a_plain_sequence_has_none() {
    let p = with(|v| {
        timing(
            1,
            json!({"first_answer_ms": 300, "scale_timeouts": true, "before_end_ms": 30}),
        )(v);
        retry(
            0,
            json!({"block_read": {"limit": 2, "window_ms": 20, "pause_ms": 50}, "repeated_start": {"limit": 3}}),
        )(v);
        timing(4, json!({"between_sets_ms": 20}))(v);
    })
    .unwrap();
    let q = p.sequence("demo_write", SequenceKind::BlockClone).unwrap();
    let t = q.timing.unwrap();
    assert_eq!(t.first_answer_ms, Some(300));
    assert!(t.scale_timeouts);
    assert_eq!((t.before_end_ms, t.between_sets_ms), (Some(30), None));
    let q = p.sequence("demo_read", SequenceKind::BlockClone).unwrap();
    let r = q.retry.unwrap();
    let b = r.block_read.unwrap();
    assert_eq!((b.limit, b.window_ms, b.pause_ms), (2, 20, Some(50)));
    assert_eq!(r.repeated_start, Some(RepeatedStart { limit: 3 }));
    let q = p.sequence("demo_set", SequenceKind::LiveMemory).unwrap();
    assert_eq!(q.timing.unwrap().between_sets_ms, Some(20));
    let q = p
        .sequence("demo_write_plain", SequenceKind::BlockClone)
        .unwrap();
    assert!(q.timing.is_none() && q.retry.is_none());
}

#[test]
fn the_loader_refuses_what_does_not_fit() {
    let old = with(|v| {
        v["schema_version"] = json!("0.3.8");
        timing(0, json!({"first_answer_ms": 300}))(v);
    });
    refused(old, "demo_read", "0.3.9");
    let old = with(|v| {
        v["schema_version"] = json!("0.3.8");
        retry(0, json!({"repeated_start": {"limit": 1}}))(v);
    });
    refused(old, "demo_read", "0.3.9");
    refused(
        with(timing(0, json!({"first_answer_ms": 0}))),
        "demo_read",
        "first_answer_ms",
    );
    refused(
        with(timing(0, json!({"first_answer_ms": 99}))),
        "demo_read",
        "timeout_ms 100",
    );
    refused(
        with(timing(0, json!({"before_end_ms": 5}))),
        "demo_read",
        "end step",
    );
    refused(
        with(timing(0, json!({"between_sets_ms": 5}))),
        "demo_read",
        "live_memory",
    );
    refused(with(timing(0, json!({}))), "demo_read", "declares none");
    refused(
        with(timing(0, json!({"scale_timeouts": false}))),
        "demo_read",
        "declares none",
    );
    refused(with(retry(0, json!({}))), "demo_read", "neither");
    refused(
        with(retry(
            3,
            json!({"block_read": {"limit": 1, "window_ms": 5}}),
        )),
        "demo_get",
        "read_block",
    );
    for limit in [0, MAX_RETRY + 1] {
        refused(
            with(retry(
                0,
                json!({"block_read": {"limit": limit, "window_ms": 5}}),
            )),
            "demo_read",
            "limit",
        );
        refused(
            with(retry(0, json!({"repeated_start": {"limit": limit}}))),
            "demo_read",
            "limit",
        );
    }
    refused(
        with(retry(
            0,
            json!({"block_read": {"limit": 1, "window_ms": 0}}),
        )),
        "demo_read",
        "window_ms",
    );
    refused(
        with(|v| {
            v["sequences"][0]["kind"] = json!("packet");
            timing(0, json!({"first_answer_ms": 300}))(v);
        }),
        "demo_read",
        "packet",
    );
    refused(
        with(|v| {
            v.as_object_mut().unwrap().remove("transport");
            timing(0, json!({"scale_timeouts": true}))(v);
            v["usb"] = Value::Null;
        }),
        "protocol.json",
        "",
    );
}

#[test]
fn the_schema_refuses_an_unknown_member() {
    refused(
        with(timing(0, json!({"first_answer_ms": 300, "extra": 1}))),
        "protocol.json",
        "extra",
    );
    refused(
        with(retry(
            0,
            json!({"block_read": {"limit": 1, "window_ms": 5, "extra": 1}}),
        )),
        "protocol.json",
        "extra",
    );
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

fn wait(actions: &[Action]) -> Option<Millis> {
    actions.iter().rev().find_map(|a| match a {
        Action::Wait(d) => Some(*d),
        _ => None,
    })
}

fn failed(actions: &[Action]) -> Option<(Reason, Option<u32>)> {
    actions.iter().find_map(|a| match a {
        Action::Failed(f) => Some((f.reason, f.address)),
        _ => None,
    })
}

fn reply(radio: &mut DemoRadio, actions: &[Action]) -> Vec<u8> {
    radio.reply(sends(actions).last().unwrap())
}

#[test]
fn the_first_answer_has_its_own_wait_and_later_frames_the_step_timeout() {
    let p = with(timing(0, json!({"first_answer_ms": 700}))).unwrap();
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    let a = m.start(10);
    assert_eq!(wait(&a), Some(710));
    // an answer after the step timeout (100) but before first_answer_ms is accepted
    let b = m.feed(b"DEMO1\n", 600);
    assert_eq!(sends(&b).len(), 1);
    assert_eq!(wait(&b), Some(800));
    // the same delay on a later frame ends the run
    let c = m.tick(1000);
    assert_eq!(failed(&c), Some((Reason::Timeout, Some(0))));

    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    m.start(0);
    assert_eq!(sends(&m.feed(b"DEMO1\n", 600)).len(), 1);
}

#[test]
fn without_a_declaration_the_deadlines_are_the_step_timeouts() {
    let p = with(|_| {}).unwrap();
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    assert_eq!(wait(&m.start(10)), Some(110));
    assert_eq!(wait(&m.feed(b"DEMO1\n", 20)), Some(220));
    let p = with(timing(0, json!({"before_end_ms": 5}))).err();
    assert!(p.is_some());
}

#[test]
fn scaled_deadlines_add_the_time_on_the_line() {
    let p = with(timing(0, json!({"scale_timeouts": true}))).unwrap();
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    // "ID\n" (3 bytes) and a line answer of at most 32 bytes: 35 bytes of 10 bits at 9600
    let extra = (35 * 10 * 1000u64).div_ceil(9600);
    assert_eq!(extra, 37);
    assert_eq!(wait(&m.start(0)), Some(100 + extra));
    // the 4-byte read request and a block answer of at most 16 bytes
    let b = m.feed(b"DEMO1\n", 0);
    assert_eq!(wait(&b), Some(200 + (20 * 10 * 1000u64).div_ceil(9600)));
    // unscaled
    let p = with(timing(0, json!({"first_answer_ms": 100}))).unwrap();
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    assert_eq!(wait(&m.start(0)), Some(100));
}

#[test]
fn the_rate_in_force_scales_the_deadline() {
    let p = with(timing(0, json!({"scale_timeouts": true}))).unwrap();
    let step = p.resolve("ident").unwrap();
    let mut core = Core::new(p.clone());
    let mut out = Vec::new();
    core.configure_rate(&mut out, 25000);
    core.send(&mut out, 0, &step, b"ID\n".to_vec(), (None, None));
    // not declared on this core: the core has no timing, so the deadline is the plain timeout
    assert_eq!(wait(&out), Some(100));
    core.set_timing(
        p.sequence("demo_read", SequenceKind::BlockClone)
            .unwrap()
            .timing,
    );
    let mut out = Vec::new();
    core.send(&mut out, 0, &step, b"ID\n".to_vec(), (None, None));
    assert_eq!(wait(&out), Some(100 + (35 * 10 * 1000u64).div_ceil(25000)));
    let settings = p.transport.clone().unwrap();
    assert_eq!(line_time_ms(&settings, 25000, 35), 14);
    // the other framings: parity, stop bits and the padding of a length-prefixed answer
    let mut even = settings;
    even.parity = crate::Parity::Even;
    even.stop_bits = 2;
    assert_eq!(line_time_ms(&even, 1000, 1), 12);
    assert_eq!(
        crate::timing::largest_answer(&crate::FramingKind::FixedSize { size: 6 }),
        6
    );
}

fn retry_protocol(limit: u32) -> Protocol {
    with(|v| {
        retry(
            0,
            json!({"block_read": {"limit": limit, "window_ms": 20, "pause_ms": 50}}),
        )(v);
        retry(
            1,
            json!({"block_read": {"limit": limit, "window_ms": 20, "pause_ms": 50}}),
        )(v);
    })
    .unwrap()
}

fn to_first_block(m: &mut dyn Machine, radio: &mut DemoRadio) -> Vec<Action> {
    let a = m.start(0);
    let r = reply(radio, &a);
    m.feed(&r, 1)
}

#[test]
fn a_lost_block_answer_is_repeated_after_a_drain() {
    let p = retry_protocol(2);
    let mut radio = DemoRadio::new((0..10).collect(), Fault::Silent(99));
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    let a = to_first_block(&mut m, &mut radio);
    let first = sends(&a)[0].clone();
    assert!(m.take_repeat().is_none());
    // the answer is lost
    let b = m.tick(1000);
    assert_eq!(sends(&b), vec![first.clone()]);
    assert_eq!(wait(&b), Some(1000 + 20 + 50 + 200));
    assert_eq!(
        m.take_repeat(),
        Some(Repeat {
            window_ms: 20,
            pause_ms: 50
        })
    );
    assert!(m.take_repeat().is_none());
    // the repeat is answered: the run goes on and completes
    let mut now = 1100;
    let mut batch = b;
    loop {
        let r = reply(&mut radio, &batch);
        batch = m.feed(&r, now);
        now += 1;
        if matches!(batch.last(), Some(Action::Done(_))) {
            break;
        }
    }
    assert!(matches!(
        batch.last(),
        Some(Action::Done(crate::Outcome::Image(img))) if *img == (0..10).collect::<Vec<u8>>()
    ));
}

#[test]
fn a_block_that_is_lost_again_and_again_fails_after_the_limit() {
    let p = retry_protocol(2);
    let mut radio = DemoRadio::new(vec![0; 10], Fault::Silent(99));
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    let a = to_first_block(&mut m, &mut radio);
    let first = sends(&a)[0].clone();
    let mut all = vec![first.clone()];
    let mut now = 1000;
    let end = loop {
        let b = m.tick(now);
        now += 2000;
        all.extend(sends(&b));
        if let Some(f) = failed(&b) {
            break f;
        }
    };
    assert_eq!(end, (Reason::Timeout, Some(0)));
    assert_eq!(all, vec![first; 3]);
}

#[test]
fn a_checksum_error_or_a_short_answer_is_repeated_but_nak_and_unexpected_are_not() {
    let p = retry_protocol(1);
    for (fault, again) in [
        (Fault::Checksum(1), true),
        (Fault::Short(1), true),
        (Fault::Nak(1), false),
        (Fault::Wrong(1), false),
    ] {
        let mut radio = DemoRadio::new(vec![0; 10], fault);
        let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
        let a = to_first_block(&mut m, &mut radio);
        let r = reply(&mut radio, &a);
        let mut b = m.feed(&r, 2);
        if b.is_empty() {
            b = m.tick(5000);
        }
        assert_eq!(!sends(&b).is_empty(), again, "{fault:?}");
        assert_eq!(m.take_repeat().is_some(), again);
    }
}

#[test]
fn nothing_on_the_write_path_is_repeated() {
    let p = retry_protocol(2);
    let image = approved(&IMG, &IMG);
    let mut m = BlockClone::write(&p, "demo_write", DemoHooks, image).unwrap();
    let mut radio = DemoRadio::new(IMG.to_vec(), Fault::Silent(99));
    let a = to_first_block(&mut m, &mut radio);
    assert!(!sends(&a).is_empty());
    // the backup block answer is lost
    let b = m.tick(5000);
    assert_eq!(failed(&b), Some((Reason::Timeout, Some(0))));
    assert!(sends(&b).is_empty());
    assert!(m.take_repeat().is_none());
    // a probe never repeats either
    let mut probe = BlockClone::probe(&p, "demo_read", DemoHooks).unwrap();
    probe.start(0);
    let b = probe.tick(5000);
    assert!(sends(&b).is_empty() && failed(&b).is_some());
}

#[test]
fn a_lost_write_acknowledgement_is_not_repeated() {
    let p = retry_protocol(2);
    let image = approved(&IMG, &NEW);
    let mut m = BlockClone::write(&p, "demo_write", DemoHooks, image).unwrap();
    let mut radio = DemoRadio::new(IMG.to_vec(), Fault::Silent(99));
    let mut batch = to_first_block(&mut m, &mut radio);
    let mut writes = 0;
    for now in 2..100u64 {
        let f = sends(&batch).last().cloned();
        match f {
            Some(f) if f[0] == 0x57 => {
                writes += 1;
                batch = m.tick(now * 1000);
                break;
            }
            Some(f) => {
                let r = radio.reply(&f);
                batch = m.feed(&r, now);
            }
            None => unreachable!(),
        }
    }
    assert_eq!(writes, 1);
    assert_eq!(failed(&batch).map(|f| f.0), Some(Reason::Timeout));
    assert!(sends(&batch).is_empty());
}

fn start_copies(limit: u32) -> Protocol {
    with(retry(0, json!({"repeated_start": {"limit": limit}}))).unwrap()
}

#[test]
fn copies_of_the_start_answer_are_dropped_up_to_the_limit() {
    let p = start_copies(2);
    let mut radio = DemoRadio::new(IMG.to_vec(), Fault::Silent(99));
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    let a = m.start(0);
    let id = reply(&mut radio, &a);
    let b = m.feed(&id, 1);
    let request = sends(&b)[0].clone();
    // two copies are dropped: nothing is sent and the deadline stays
    assert!(m.feed(&id, 2).is_empty());
    assert!(m.feed(&id, 3).is_empty());
    // a partial copy is held, the rest of it dropped
    let c = m.feed(&id, 4);
    assert_eq!(failed(&c), Some((Reason::UnexpectedAnswer, Some(0))));
    // the same run, with one copy and then the real answer
    let mut radio = DemoRadio::new(IMG.to_vec(), Fault::Silent(99));
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    let a = m.start(0);
    let id = reply(&mut radio, &a);
    let b = m.feed(&id, 1);
    assert_eq!(sends(&b)[0], request);
    let answer = radio.reply(&request);
    let mut joined = id.clone();
    joined.extend_from_slice(&answer);
    let c = m.feed(&joined, 2);
    assert_eq!(sends(&c).len(), 1);
    assert!(failed(&c).is_none());
    // a copy that arrives in two pieces
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    m.start(0);
    m.feed(&id, 1);
    assert!(m.feed(&id[..2], 2).is_empty());
    assert!(m.feed(&id[2..], 3).is_empty());
    // the held beginning turns out to be the real answer
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    m.start(0);
    m.feed(&id, 1);
    assert!(m.feed(&answer[..1], 2).is_empty());
    assert_eq!(sends(&m.feed(&answer[1..], 3)).len(), 1);
    // the copies end with the first answer of a later step
    m.feed(b"DEMO1\n", 4);
}

#[test]
fn without_the_declaration_a_repeated_start_answer_is_unexpected() {
    let p = with(|_| {}).unwrap();
    let mut radio = DemoRadio::new(IMG.to_vec(), Fault::Silent(99));
    let mut m = BlockClone::read(&p, "demo_read", DemoHooks).unwrap();
    let a = m.start(0);
    let id = reply(&mut radio, &a);
    m.feed(&id, 1);
    let c = m.feed(&id, 2);
    assert_eq!(failed(&c), Some((Reason::UnexpectedAnswer, Some(0))));
    let _ = RetryDecl {
        block_read: None,
        repeated_start: None,
    };
}

#[test]
fn a_set_run_pauses_between_sets_and_the_deadline_follows() {
    let p = with(timing(4, json!({"between_sets_ms": 20}))).unwrap();
    let pairs = [("gain", json!(3)), ("gain", json!(4))];
    let mut m = LiveMemory::set(&p, "demo_set", DemoHooks, &pairs).unwrap();
    let a = m.start(0);
    assert_eq!(m.pause_before_send(), 0);
    assert_eq!(wait(&a), Some(50));
    let b = m.feed(&sends(&a)[0], 10);
    assert_eq!(sends(&b).len(), 1);
    assert_eq!(m.pause_before_send(), 20);
    assert_eq!(wait(&b), Some(10 + 20 + 50));
    // a get run never pauses
    let mut g = LiveMemory::get(&p, "demo_get", DemoHooks, &["gain", "mode"]).unwrap();
    g.start(0);
    g.feed(b"G=7\n", 1);
    assert_eq!(g.pause_before_send(), 0);
}

#[test]
fn the_end_frame_waits_before_end_ms() {
    let p = with(timing(1, json!({"before_end_ms": 30}))).unwrap();
    let image = approved(&IMG, &IMG);
    let mut m = BlockClone::write(&p, "demo_write", DemoHooks, image).unwrap();
    let mut radio = DemoRadio::new(IMG.to_vec(), Fault::Silent(99));
    let mut batch = m.start(0);
    let mut now = 1;
    loop {
        let f = sends(&batch).last().cloned().unwrap();
        let r = radio.reply(&f);
        let paused = f == b"END\n";
        batch = m.feed(&r, now);
        now += 1;
        if batch.iter().any(|a| matches!(a, Action::Done(_))) {
            break;
        }
        if sends(&batch).last().is_some_and(|f| f == b"END\n") {
            assert_eq!(m.pause_before_send(), 30);
            assert_eq!(wait(&batch), Some(now - 1 + 30 + 100));
        } else {
            assert_eq!(m.pause_before_send(), 0);
        }
        let _ = paused;
    }
}
