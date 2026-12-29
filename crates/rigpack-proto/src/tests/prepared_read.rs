//! The read whose size comes from a prepare answer (schema 0.3.20, capability P41).

use serde_json::{json, Value};

use super::diagnostic_read::{base, failed, line, proto, refusal, run};
use crate::action::{Action, Outcome, Reason};
use crate::machine::Mode;
use crate::prepared_read::{PreparedHooks, PreparedRead, SIZE_SOURCE};
use crate::{AnswerError, Machine};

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
fn the_announced_size_is_none_until_an_accepted_prepare_answer() {
    let mut m = machine();
    assert_eq!(m.announced_size(), None);
    let (_, end) = run(&mut m, radio(40, Some(1)));
    assert!(matches!(end, Action::Done(Outcome::Image(_))));
    assert_eq!(m.announced_size(), Some(40));
    for size in [7u16, 61] {
        let mut m = machine();
        let _ = run(&mut m, radio(size, Some(1)));
        assert_eq!(m.announced_size(), None);
    }
    let mut m = machine();
    let _ = run(&mut m, radio(40, None));
    assert_eq!(m.announced_size(), None);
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

/// The hooks of `Hooks`, with a named session bound for the size (R10.22).
struct Bounded;

impl PreparedHooks for Bounded {
    fn size_bound(&self) -> Option<&'static str> {
        Some("image_length")
    }
    fn prepare_frame(&self) -> Vec<u8> {
        Hooks.prepare_frame()
    }
    fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Hooks.prepare_answer(f)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        Hooks.block_frame(address, length)
    }
    fn block_answer(&self, address: u32, length: usize, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Hooks.block_answer(address, length, f)
    }
}

fn prepare_answer(size: u16) -> Vec<u8> {
    let mut a = vec![b'p'];
    a.extend_from_slice(&size.to_le_bytes());
    line(&a)
}

#[test]
fn an_accepted_prepare_answer_reports_its_size_under_the_named_bound_once() {
    let mut m = PreparedRead::read(&proto(), Bounded).unwrap();
    m.start(0);
    assert_eq!(m.take_answer_bound(), None, "nothing before the answer");
    let batch = m.feed(&prepare_answer(40), 1);
    assert!(batch.iter().any(|a| matches!(a, Action::Send(_))));
    // reported with the batch that holds the first block request, and taken once
    assert_eq!(m.take_answer_bound(), Some(("image_length", 40)));
    assert_eq!(m.take_answer_bound(), None);
}

#[test]
fn two_reports_of_one_bound_keep_the_smaller_value_in_either_order() {
    for (first, second) in [(30, 50), (50, 30)] {
        let mut core = crate::machine::Core::new(proto());
        core.report_answer_bound("image_length", first);
        core.report_answer_bound("image_length", second);
        assert_eq!(core.take_answer_bound(), Some(("image_length", 30)));
        assert_eq!(core.take_answer_bound(), None);
    }
}

#[test]
fn a_report_of_another_bound_replaces_the_first() {
    let mut core = crate::machine::Core::new(proto());
    core.report_answer_bound("image_length", 30);
    core.report_answer_bound("other", 50);
    assert_eq!(core.take_answer_bound(), Some(("other", 50)));
}

#[test]
fn hooks_that_name_no_bound_report_nothing() {
    let mut m = machine();
    m.start(0);
    m.feed(&prepare_answer(40), 1);
    assert_eq!(m.take_answer_bound(), None);
    let (_, end) = run(&mut machine(), radio(40, Some(1)));
    assert!(matches!(end, Action::Done(Outcome::Image(_))));
}

#[test]
fn a_refused_prepare_answer_or_a_size_outside_the_limits_reports_nothing() {
    for answer in [
        prepare_answer(7),
        prepare_answer(61),
        line(b"x"),
        line(b"p"),
    ] {
        let mut m = PreparedRead::read(&proto(), Bounded).unwrap();
        m.start(0);
        let batch = m.feed(&answer, 1);
        assert!(batch.iter().any(|a| matches!(a, Action::Failed(_))));
        assert_eq!(m.take_answer_bound(), None);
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

/// A protocol at `version` whose `prepared_read` has the members of `members` merged in.
fn load(version: &str, members: &Value) -> Result<crate::Protocol, crate::ProtoError> {
    base(|v| {
        v["schema_version"] = Value::from(version);
        let d = v["prepared_read"].as_object_mut().unwrap();
        d.extend(members.as_object().unwrap().clone());
    })
}

fn moded() -> Value {
    json!({"enter_step": "d_enter", "leave_step": "d_leave",
        "block_retry": {"limit": 2, "window_ms": 50, "pause_ms": 20}})
}

#[test]
fn the_loader_accepts_the_mode_and_the_block_retry_and_keeps_their_values() {
    let p = load("1.1.0", &moded()).unwrap();
    let d = p.prepared_read().unwrap();
    assert_eq!(d.enter_step.as_deref(), Some("d_enter"));
    assert_eq!(d.leave_step.as_deref(), Some("d_leave"));
    let r = d.block_retry.unwrap();
    assert_eq!((r.limit, r.window_ms, r.pause_ms), (2, 50, Some(20)));
    let p = load("1.1.0", &json!({})).unwrap();
    let d = p.prepared_read().unwrap();
    assert!(d.enter_step.is_none() && d.leave_step.is_none() && d.block_retry.is_none());
}

#[test]
fn the_loader_refuses_a_wrong_mode_or_block_retry() {
    let m = refusal(load(
        "1.1.0",
        &json!({"enter_step": "nope", "leave_step": "d_leave"}),
    ));
    assert!(
        m.starts_with("prepared_read:") && m.contains("\"nope\""),
        "{m}"
    );
    let m = refusal(load(
        "1.1.0",
        &json!({"enter_step": "d_enter", "leave_step": "nope"}),
    ));
    assert!(m.contains("\"nope\""), "{m}");
    for limit in [0, 9] {
        let m = refusal(load(
            "1.1.0",
            &json!({"block_retry": {"limit": limit, "window_ms": 5}}),
        ));
        assert!(
            m.starts_with("prepared_read:") && m.contains("from 1 to 8"),
            "{m}"
        );
    }
    let m = refusal(load(
        "1.1.0",
        &json!({"block_retry": {"limit": 1, "window_ms": 0}}),
    ));
    assert!(
        m.starts_with("prepared_read:") && m.contains("block_retry window_ms must not be 0"),
        "{m}"
    );
    for alone in ["enter_step", "leave_step"] {
        let m = refusal(load("1.1.0", &json!({alone: "d_enter"})));
        assert!(m.contains("does not follow protocol.schema.json"), "{m}");
    }
}

#[test]
fn the_loader_refuses_each_member_below_schema_1_1_0() {
    let members = [
        json!({"enter_step": "d_enter", "leave_step": "d_leave"}),
        json!({"block_retry": {"limit": 2, "window_ms": 50}}),
    ];
    for m in &members {
        let msg = refusal(load("1.0.0", m));
        assert!(
            msg.starts_with("prepared_read:") && msg.contains("1.1.0"),
            "{msg}"
        );
        assert!(!msg.contains("474") && !msg.contains("yet"), "{msg}");
    }
}

/// Schema 1.3.0 admits a connect step and a discard window (issue 492); a lower version refuses them.
#[test]
fn the_loader_accepts_the_connect_step_and_the_discard_window_from_schema_1_3_0() {
    for members in [
        json!({"connect_step": "d_enter"}),
        json!({"discard_ms": 1}),
        json!({"discard_ms": 1000}),
        json!({"connect_step": "d_enter", "discard_ms": 50}),
    ] {
        let mut with_mode = moded();
        with_mode
            .as_object_mut()
            .unwrap()
            .extend(members.as_object().unwrap().clone());
        for d in [&members, &with_mode] {
            let p = load("1.3.0", d).unwrap();
            let decl = p.prepared_read().unwrap();
            assert_eq!(decl.connect_step.as_deref(), d["connect_step"].as_str());
            assert_eq!(decl.discard_ms, d["discard_ms"].as_u64());
        }
    }
    // a declaration without them loads as before
    let p = load("1.3.0", &json!({})).unwrap();
    let decl = p.prepared_read().unwrap();
    assert!(decl.connect_step.is_none() && decl.discard_ms.is_none());
}

#[test]
fn the_loader_refuses_the_connect_step_and_the_discard_window_below_schema_1_3_0() {
    for version in ["1.2.0", "1.1.0"] {
        for members in [
            json!({"connect_step": "d_enter"}),
            json!({"discard_ms": 1}),
            json!({"connect_step": "d_enter", "discard_ms": 50}),
        ] {
            let m = refusal(load(version, &members));
            assert!(
                m.starts_with("prepared_read:")
                    && m.contains("1.3.0")
                    && !m.contains("yet")
                    && !m.contains("issue 492"),
                "{version}: {m}"
            );
        }
    }
    let m = refusal(load("1.3.0", &json!({"connect_step": "nope"})));
    assert!(
        m.starts_with("prepared_read:") && m.contains("\"nope\""),
        "{m}"
    );
    for wrong in [json!({"discard_ms": 0}), json!({"discard_ms": 1001})] {
        let m = refusal(load("1.3.0", &wrong));
        assert!(m.contains("does not follow protocol.schema.json"), "{m}");
    }
}

/// Hooks with an enter frame and a leave frame.
struct Moded;

impl PreparedHooks for Moded {
    fn prepare_frame(&self) -> Vec<u8> {
        Hooks.prepare_frame()
    }
    fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Hooks.prepare_answer(f)
    }
    fn block_frame(&self, a: u32, l: usize) -> Vec<u8> {
        Hooks.block_frame(a, l)
    }
    fn block_answer(&self, a: u32, l: usize, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        match f.strip_suffix(b"\n") {
            Some([b'C']) => Err(AnswerError::Checksum),
            _ => Hooks.block_answer(a, l, f),
        }
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        Some(line(b"E"))
    }
    fn enter_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        match f {
            b"e\n" => Ok(()),
            b"c\n" => Err(AnswerError::Checksum),
            b"u\n" => Err(AnswerError::Unexpected),
            _ => Err(AnswerError::Nak),
        }
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        Some(line(b"L"))
    }
    fn leave_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        (f == b"l\n").then_some(()).ok_or(AnswerError::Nak)
    }
}

fn moded_machine(members: &Value) -> PreparedRead<Moded> {
    PreparedRead::read(&load("1.1.0", members).unwrap(), Moded).unwrap()
}

/// A radio for the moded machine; `enter` and `leave` are the answers to the two mode frames.
fn moded_radio(
    enter: &'static [u8],
    leave: &'static [u8],
    prepare_delay: u64,
) -> impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)> {
    let mut inner = radio(40, Some(prepare_delay));
    move |f: &[u8]| match f[0] {
        b'E' => Some((line(enter), 1)),
        b'L' => Some((line(leave), 1)),
        _ => inner(f),
    }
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

#[test]
fn the_enter_frame_comes_first_and_the_modes_follow_the_run() {
    let mut m = moded_machine(&json!({"enter_step": "d_enter", "leave_step": "d_leave"}));
    assert_eq!(m.mode(), Mode::NotEntered);
    let first = m.start(0);
    assert!(matches!(first[0], Action::Configure(_)));
    assert_eq!(sends(&first), vec![line(b"E")]);
    assert_eq!(m.mode(), Mode::Entering);
    let second = m.feed(&line(b"e"), 10);
    assert_eq!(sends(&second), vec![line(b"P")]);
    assert_eq!(m.mode(), Mode::Entered);
    // 16 + 16 + 8 bytes by block, then the leave frame once
    let mut now = 10;
    let mut a = m.feed(&line(&[b'p', 40, 0]), now);
    for _ in 0..3 {
        let f = sends(&a).pop().unwrap();
        assert_eq!(f[0], b'B');
        assert_eq!(m.mode(), Mode::Entered);
        now += 1;
        let data = image(40);
        let (at, n) = (f[1] as usize, f[2] as usize);
        let mut d = data[at..at + n].to_vec();
        d[0] = 0x40 + at as u8;
        a = m.feed(&line(&d), now);
    }
    assert_eq!(sends(&a), vec![line(b"L")]);
    // the leave frame comes before the last progress: an interrupt taken there finds it sent
    assert!(
        matches!(
            a[..],
            [
                Action::Send(_),
                Action::Wait(_),
                Action::Progress {
                    done: 3,
                    total: 3,
                    ..
                }
            ]
        ),
        "{a:?}"
    );
    assert_eq!(m.mode(), Mode::Leaving);
    assert!(!a.iter().any(|x| matches!(x, Action::Done(_))));
    let end = m.feed(&line(b"l"), now + 1);
    let Some(Action::Done(Outcome::Image(img))) = end.last() else {
        panic!("{end:?}")
    };
    assert_eq!(img.len(), 40);
    assert_eq!(m.mode(), Mode::Left);
}

#[test]
fn a_refused_enter_answer_ends_the_run_without_prepare_or_blocks() {
    let mut m = moded_machine(&moded());
    let (sent, end) = run(&mut m, moded_radio(b"x", b"l", 1));
    assert_eq!(sent, vec![line(b"E")]);
    assert_eq!(failed(&end), (Reason::Nak, "d_enter".to_string(), None));
    assert_eq!(m.mode(), Mode::NotEntered);
}

#[test]
fn an_uncertain_enter_ending_leaves_the_mode_at_entering_and_sends_nothing_more() {
    // R10.23: a checksum error, an unexpected answer, a silent radio: the mode stays entering
    for (answer, reason) in [
        (&b"c"[..], Reason::Checksum),
        (&b"u"[..], Reason::UnexpectedAnswer),
    ] {
        let mut m = moded_machine(&moded());
        let (sent, end) = run(&mut m, moded_radio(answer, b"l", 1));
        assert_eq!(sent, vec![line(b"E")]);
        assert_eq!(failed(&end), (reason, "d_enter".to_string(), None));
        assert_eq!(m.mode(), Mode::Entering);
    }
    let mut m = moded_machine(&moded());
    let (sent, end) = run(&mut m, |_: &[u8]| None);
    assert_eq!(sent, vec![line(b"E")]);
    assert_eq!(failed(&end), (Reason::Timeout, "d_enter".to_string(), None));
    assert_eq!(m.mode(), Mode::Entering);
}

#[test]
fn the_wait_for_the_prepare_answer_starts_at_the_prepare_frame() {
    // the enter answer takes 1400 ms; the prepare answer comes 1500 ms after the prepare frame
    let mut m = moded_machine(&json!({"enter_step": "d_enter", "leave_step": "d_leave"}));
    let mut now = 0;
    m.start(now);
    now += 1400;
    m.feed(&line(b"e"), now);
    now += 1500;
    let a = m.feed(&line(&[b'p', 40, 0]), now);
    assert!(sends(&a)[0][0] == b'B', "{a:?}");
    // one millisecond later is too late
    let mut m = moded_machine(&json!({"enter_step": "d_enter", "leave_step": "d_leave"}));
    m.start(0);
    m.feed(&line(b"e"), 1400);
    let a = m.feed(&line(&[b'p', 40, 0]), 1400 + 1501);
    assert!(a.iter().any(|x| matches!(x, Action::Failed(_))), "{a:?}");
}

#[test]
fn the_leave_frame_ends_the_run_and_a_refused_leave_answer_fails_at_the_leave_step() {
    let mut m = moded_machine(&moded());
    let (sent, end) = run(&mut m, moded_radio(b"e", b"l", 1));
    assert!(matches!(end, Action::Done(Outcome::Image(ref i)) if i.len() == 40));
    assert_eq!(sent.iter().filter(|f| f[0] == b'L').count(), 1);
    assert_eq!(sent.last().unwrap(), &line(b"L"));
    let mut m = moded_machine(&moded());
    let (_, end) = run(&mut m, moded_radio(b"e", b"x", 1));
    assert_eq!(failed(&end), (Reason::Nak, "d_leave".to_string(), None));
    assert_eq!(m.mode(), Mode::Leaving);
}

#[test]
fn the_machine_reports_its_leave_frame_and_checks_the_leave_answer() {
    let m = moded_machine(&moded());
    let l = m.leave_frame().unwrap();
    assert_eq!(l.frame, line(b"L"));
    assert_eq!(l.step, "d_leave");
    assert_eq!(l.timeout_ms, 100);
    assert!(m.accepts_leave_answer(&line(b"l")));
    assert!(!m.accepts_leave_answer(&line(b"x")));
    // without a declared mode there is nothing to leave
    let m = machine();
    assert_eq!(m.mode(), Mode::None);
    assert!(m.leave_frame().is_none());
    assert!(!m.accepts_leave_answer(&line(b"l")));
}

#[test]
fn a_declared_mode_without_hook_frames_is_refused_before_any_frame() {
    let p = load(
        "1.1.0",
        &json!({"enter_step": "d_enter", "leave_step": "d_leave"}),
    )
    .unwrap();
    assert!(PreparedRead::read(&p, Hooks).is_err());
    struct NoLeave;
    impl PreparedHooks for NoLeave {
        fn prepare_frame(&self) -> Vec<u8> {
            Hooks.prepare_frame()
        }
        fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
            Hooks.prepare_answer(f)
        }
        fn block_frame(&self, a: u32, l: usize) -> Vec<u8> {
            Hooks.block_frame(a, l)
        }
        fn block_answer(&self, a: u32, l: usize, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
            Hooks.block_answer(a, l, f)
        }
        fn enter_frame(&self) -> Option<Vec<u8>> {
            Some(line(b"E"))
        }
    }
    assert!(PreparedRead::read(&p, NoLeave).is_err());
    // the provided answers of the hooks refuse everything
    assert_eq!(Hooks.enter_answer(b"e\n"), Err(AnswerError::Unexpected));
    assert_eq!(Hooks.leave_answer(b"l\n"), Err(AnswerError::Unexpected));
    assert!(Hooks.enter_frame().is_none() && Hooks.leave_frame().is_none());
}

/// A radio whose first `fails` answers to the block at `at` are `how`.
fn flaky(at: u8, fails: usize, how: &'static str) -> impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)> {
    let mut inner = radio(40, Some(1));
    let mut left = fails;
    move |f: &[u8]| {
        if f[0] == b'B' && f[1] == at && left > 0 {
            left -= 1;
            return match how {
                "silent" => None,
                "checksum" => Some((line(b"C"), 1)),
                "nak" => Some((line(b"N"), 1)),
                _ => Some((line(b"\x40"), 1)),
            };
        }
        inner(f)
    }
}

#[test]
fn a_failed_block_read_is_repeated_up_to_the_limit() {
    let retry = json!({"block_retry": {"limit": 2, "window_ms": 50, "pause_ms": 20}});
    for how in ["silent", "checksum"] {
        let mut m = moded_machine(&retry);
        let (sent, end) = run(&mut m, flaky(16, 2, how));
        assert!(
            matches!(end, Action::Done(Outcome::Image(ref i)) if i.len() == 40),
            "{how}"
        );
        assert_eq!(
            sent.iter().filter(|f| f[0] == b'B' && f[1] == 16).count(),
            3
        );
        // a later block has its own repeats
        let mut m = moded_machine(&retry);
        let mut r = flaky(16, 2, how);
        let mut r2 = flaky(32, 2, how);
        let (_, end) = run(&mut m, |f: &[u8]| {
            if f[0] == b'B' && f[1] == 32 {
                r2(f)
            } else {
                r(f)
            }
        });
        assert!(matches!(end, Action::Done(_)), "{how}");
        let mut m = moded_machine(&retry);
        let (sent, end) = run(&mut m, flaky(16, 3, how));
        let (reason, step, _) = failed(&end);
        assert_eq!(step, "p_block");
        assert_eq!(
            reason,
            if how == "silent" {
                Reason::Timeout
            } else {
                Reason::Checksum
            }
        );
        assert_eq!(
            sent.iter().filter(|f| f[0] == b'B' && f[1] == 16).count(),
            3
        );
    }
}

#[test]
fn a_repeat_carries_the_declared_drain_and_pause() {
    let mut m =
        moded_machine(&json!({"block_retry": {"limit": 2, "window_ms": 50, "pause_ms": 20}}));
    m.start(0);
    m.feed(&line(&[b'p', 40, 0]), 0);
    let first = m.tick(1000);
    assert_eq!(sends(&first), vec![line(&[b'B', 0, 16])]);
    let r = m.take_repeat().unwrap();
    assert_eq!((r.window_ms, r.pause_ms), (50, 20));
    // without pause_ms the pause is 0
    let mut m = moded_machine(&json!({"block_retry": {"limit": 1, "window_ms": 30}}));
    m.start(0);
    m.feed(&line(&[b'p', 40, 0]), 0);
    let first = m.tick(1000);
    assert_eq!(sends(&first), vec![line(&[b'B', 0, 16])]);
    let r = m.take_repeat().unwrap();
    assert_eq!((r.window_ms, r.pause_ms), (30, 0));
    // a normal send carries no repeat
    assert!(m.take_repeat().is_none());
}

#[test]
fn a_nak_or_an_odd_answer_is_not_repeated_and_nothing_is_repeated_without_block_retry() {
    let retry = json!({"block_retry": {"limit": 2, "window_ms": 50}});
    for how in ["nak", "odd"] {
        let mut m = moded_machine(&retry);
        let (sent, end) = run(&mut m, flaky(0, 1, how));
        assert!(matches!(end, Action::Failed(_)), "{how}");
        assert_eq!(sent.iter().filter(|f| f[0] == b'B').count(), 1);
    }
    let mut m = machine();
    let (sent, end) = run(&mut m, flaky(0, 1, "silent"));
    assert_eq!(failed(&end).0, Reason::Timeout);
    assert_eq!(sent.iter().filter(|f| f[0] == b'B').count(), 1);
}

#[test]
fn the_mode_and_prepare_steps_are_never_repeated() {
    let both = json!({"enter_step": "d_enter", "leave_step": "d_leave",
        "block_retry": {"limit": 2, "window_ms": 50}});
    // silent enter
    let mut m = moded_machine(&both);
    let (sent, end) = run(&mut m, |_: &[u8]| None);
    assert_eq!(failed(&end), (Reason::Timeout, "d_enter".to_string(), None));
    assert_eq!(sent.len(), 1);
    // silent prepare
    let mut m = moded_machine(&both);
    let mut r = moded_radio(b"e", b"l", 1501);
    let (sent, end) = run(&mut m, &mut r);
    assert_eq!(failed(&end).1, "p_prepare");
    assert_eq!(sent, vec![line(b"E"), line(b"P")]);
    // silent leave
    let mut m = moded_machine(&both);
    let mut inner = moded_radio(b"e", b"l", 1);
    let (sent, end) = run(
        &mut m,
        |f: &[u8]| if f[0] == b'L' { None } else { inner(f) },
    );
    assert_eq!(failed(&end), (Reason::Timeout, "d_leave".to_string(), None));
    assert_eq!(sent.iter().filter(|f| f[0] == b'L').count(), 1);
}

/// Hooks with a connect frame, and the enter and leave frames of [`Moded`].
struct Connected;

impl PreparedHooks for Connected {
    fn prepare_frame(&self) -> Vec<u8> {
        Hooks.prepare_frame()
    }
    fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Hooks.prepare_answer(f)
    }
    fn block_frame(&self, a: u32, l: usize) -> Vec<u8> {
        Hooks.block_frame(a, l)
    }
    fn block_answer(&self, a: u32, l: usize, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Hooks.block_answer(a, l, f)
    }
    fn connect_frame(&self) -> Option<Vec<u8>> {
        Some(line(b"K"))
    }
    fn connect_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        match f {
            b"k\n" => Ok(()),
            b"u\n" => Err(AnswerError::Unexpected),
            _ => Err(AnswerError::Nak),
        }
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        Moded.enter_frame()
    }
    fn enter_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        Moded.enter_answer(f)
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        Moded.leave_frame()
    }
    fn leave_answer(&self, f: &[u8]) -> Result<(), AnswerError> {
        Moded.leave_answer(f)
    }
}

fn connected(members: &Value) -> PreparedRead<Connected> {
    PreparedRead::read(&load("1.3.0", members).unwrap(), Connected).unwrap()
}

fn connect_radio(connect: &'static [u8]) -> impl FnMut(&[u8]) -> Option<(Vec<u8>, u64)> {
    let mut inner = moded_radio(b"e", b"l", 1);
    move |f: &[u8]| match f[0] {
        b'K' => Some((line(connect), 1)),
        _ => inner(f),
    }
}

#[test]
fn the_connect_frame_comes_first_and_once_then_the_enter_frame() {
    let mut m = connected(&json!({"connect_step": "d_enter", "enter_step": "d_enter",
        "leave_step": "d_leave", "block_retry": {"limit": 2, "window_ms": 50}}));
    let first = m.start(0);
    assert_eq!(sends(&first), vec![line(b"K")]);
    // the mode is not entering while the connect step runs
    assert_eq!(m.mode(), Mode::NotEntered);
    let second = m.feed(&line(b"k"), 5);
    assert_eq!(sends(&second), vec![line(b"E")]);
    assert_eq!(m.mode(), Mode::Entering);
    let mut m = connected(&json!({"connect_step": "d_enter", "enter_step": "d_enter",
        "leave_step": "d_leave"}));
    let (sent, end) = run(&mut m, connect_radio(b"k"));
    assert!(matches!(end, Action::Done(Outcome::Image(_))), "{end:?}");
    let kinds: Vec<u8> = sent.iter().map(|f| f[0]).collect();
    assert_eq!(kinds, [b'K', b'E', b'P', b'B', b'B', b'B', b'L']);
}

#[test]
fn without_enter_and_leave_steps_the_frames_are_connect_prepare_and_blocks() {
    let mut m = connected(&json!({"connect_step": "d_enter"}));
    assert_eq!(m.mode(), Mode::None);
    let (sent, end) = run(&mut m, connect_radio(b"k"));
    assert!(matches!(end, Action::Done(Outcome::Image(_))), "{end:?}");
    let kinds: Vec<u8> = sent.iter().map(|f| f[0]).collect();
    assert_eq!(kinds, [b'K', b'P', b'B', b'B', b'B']);
}

#[test]
fn a_failed_connect_step_ends_the_run_before_the_enter_frame() {
    for (answer, reason) in [
        (&b"x"[..], Reason::Nak),
        (&b"u"[..], Reason::UnexpectedAnswer),
    ] {
        let mut m = connected(&json!({"connect_step": "d_enter", "enter_step": "d_enter",
            "leave_step": "d_leave"}));
        let (sent, end) = run(&mut m, connect_radio(answer));
        assert_eq!(sent, vec![line(b"K")]);
        assert_eq!(failed(&end), (reason, "d_enter".to_string(), None));
        assert_eq!(m.mode(), Mode::NotEntered);
    }
    // a lost answer: the connect step is not repeated
    let mut m = connected(&json!({"connect_step": "d_enter", "enter_step": "d_enter",
        "leave_step": "d_leave", "block_retry": {"limit": 2, "window_ms": 50}}));
    let (sent, end) = run(&mut m, |_: &[u8]| None);
    assert_eq!(sent, vec![line(b"K")]);
    assert_eq!(failed(&end), (Reason::Timeout, "d_enter".to_string(), None));
    assert_eq!(m.mode(), Mode::NotEntered);
}

#[test]
fn the_wait_for_the_prepare_answer_starts_at_the_prepare_frame_after_a_connect_step() {
    let members = json!({"connect_step": "d_enter"});
    let mut m = connected(&members);
    m.start(0);
    m.feed(&line(b"k"), 1400);
    let a = m.feed(&line(&[b'p', 40, 0]), 1400 + 1500);
    assert_eq!(sends(&a)[0][0], b'B', "{a:?}");
    let mut m = connected(&members);
    m.start(0);
    m.feed(&line(b"k"), 1400);
    let a = m.feed(&line(&[b'p', 40, 0]), 1400 + 1501);
    assert!(a.iter().any(|x| matches!(x, Action::Failed(_))), "{a:?}");
}

#[test]
fn the_hooks_and_the_declaration_must_agree_on_the_connect_step() {
    // declared, no connect frame
    let p = load("1.3.0", &json!({"connect_step": "d_enter"})).unwrap();
    let Err(e) = PreparedRead::read(&p, Hooks) else {
        panic!("accepted")
    };
    assert!(e.to_string().contains("connect_step"), "{e}");
    // a connect frame, not declared
    let p = load("1.3.0", &json!({})).unwrap();
    let Err(e) = PreparedRead::read(&p, Connected) else {
        panic!("accepted")
    };
    assert!(e.to_string().contains("connect_step"), "{e}");
    assert!(Hooks.connect_frame().is_none());
    assert_eq!(Hooks.connect_answer(b"k\n"), Err(AnswerError::Unexpected));
}

fn repeat_of(a: &[Action]) -> Option<(u64, u64)> {
    a.iter().find_map(|x| match x {
        Action::Wait(d) => Some((*d, 0)),
        _ => None,
    })
}

#[test]
fn the_discard_window_comes_once_before_the_first_frame() {
    // first frame: connect
    let mut m = connected(&json!({"connect_step": "d_enter", "discard_ms": 250}));
    let a = m.start(0);
    assert_eq!(sends(&a), vec![line(b"K")]);
    let r = m.take_repeat().unwrap();
    assert_eq!((r.window_ms, r.pause_ms), (250, 0));
    // the deadline of the first answer starts after the window
    assert_eq!(repeat_of(&a), Some((250 + 100, 0)));
    let a = m.feed(&line(b"k"), 300);
    assert_eq!(sends(&a), vec![line(b"P")]);
    assert!(m.take_repeat().is_none());
    let a = m.feed(&line(&[b'p', 40, 0]), 310);
    assert_eq!(sends(&a)[0][0], b'B');
    assert!(m.take_repeat().is_none());
    // first frame: enter, then no window before the prepare frame
    let mut m = moded_machine_at(
        "1.3.0",
        &json!({"enter_step": "d_enter", "leave_step": "d_leave", "discard_ms": 40}),
    );
    m.start(0);
    assert_eq!(m.take_repeat().map(|r| r.window_ms), Some(40));
    m.feed(&line(b"e"), 50);
    assert!(m.take_repeat().is_none());
}

fn moded_machine_at(version: &str, members: &Value) -> PreparedRead<Moded> {
    PreparedRead::read(&load(version, members).unwrap(), Moded).unwrap()
}

#[test]
fn the_prepare_deadline_starts_after_the_window_when_the_prepare_frame_is_first() {
    let members = json!({"discard_ms": 200});
    let mut m = PreparedRead::read(&load("1.3.0", &members).unwrap(), Hooks).unwrap();
    let a = m.start(0);
    assert_eq!(sends(&a), vec![line(b"P")]);
    assert_eq!(m.take_repeat().map(|r| r.window_ms), Some(200));
    // 200 ms window and 1500 ms wait
    let a = m.feed(&line(&[b'p', 40, 0]), 1700);
    assert_eq!(sends(&a)[0][0], b'B', "{a:?}");
    let mut m = PreparedRead::read(&load("1.3.0", &members).unwrap(), Hooks).unwrap();
    m.start(0);
    let a = m.feed(&line(&[b'p', 40, 0]), 1701);
    assert!(a.iter().any(|x| matches!(x, Action::Failed(_))), "{a:?}");
    // the window is not repeated for a later run of the same declaration without it
    let (sent, end) = run(
        &mut PreparedRead::read(&load("1.3.0", &json!({})).unwrap(), Hooks).unwrap(),
        radio(40, Some(1)),
    );
    assert_eq!(sent.len(), 4);
    assert!(matches!(end, Action::Done(_)));
}

#[test]
fn an_accepted_connect_answer_reports_a_progress_point_before_the_next_send() {
    for members in [
        json!({"connect_step": "d_enter", "enter_step": "d_enter", "leave_step": "d_leave"}),
        json!({"connect_step": "d_enter"}),
    ] {
        let mut m = connected(&members);
        m.start(0);
        let a = m.feed(&line(b"k"), 5);
        let at = a
            .iter()
            .position(|x| matches!(x, Action::Progress { .. }))
            .unwrap_or_else(|| panic!("no progress point: {a:?}"));
        let send = a
            .iter()
            .position(|x| matches!(x, Action::Send(_)))
            .unwrap_or_else(|| panic!("no send: {a:?}"));
        assert!(at < send, "{a:?}");
    }
}

/// Hooks that give the connect frame at the build and none at the start of the run.
struct Fickle(std::cell::Cell<u32>);

impl PreparedHooks for Fickle {
    fn prepare_frame(&self) -> Vec<u8> {
        Connected.prepare_frame()
    }
    fn prepare_answer(&self, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Connected.prepare_answer(f)
    }
    fn block_frame(&self, a: u32, l: usize) -> Vec<u8> {
        Connected.block_frame(a, l)
    }
    fn block_answer(&self, a: u32, l: usize, f: &[u8]) -> Result<Vec<u8>, AnswerError> {
        Connected.block_answer(a, l, f)
    }
    fn connect_frame(&self) -> Option<Vec<u8>> {
        self.0.set(self.0.get() + 1);
        (self.0.get() == 1).then(|| line(b"K"))
    }
    fn enter_frame(&self) -> Option<Vec<u8>> {
        Connected.enter_frame()
    }
    fn leave_frame(&self) -> Option<Vec<u8>> {
        Connected.leave_frame()
    }
}

#[test]
fn a_connect_frame_that_vanishes_after_the_build_ends_the_run_before_any_frame() {
    let p = load(
        "1.3.0",
        &json!({"connect_step": "d_enter", "enter_step": "d_enter", "leave_step": "d_leave"}),
    )
    .unwrap();
    let mut m = PreparedRead::read(&p, Fickle(std::cell::Cell::new(0))).unwrap();
    let a = m.start(0);
    assert!(sends(&a).is_empty(), "{a:?}");
    let Some(Action::Failed(f)) = a.last() else {
        panic!("{a:?}")
    };
    assert_eq!(f.step, "prepared_read");
    assert_eq!(m.mode(), Mode::NotEntered);
}
