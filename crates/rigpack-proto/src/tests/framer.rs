use crate::framer::{FixedFramer, Framer, LengthFramer, PaddedFramer, TerminatorFramer};
use crate::plan::ByteOrder;
use crate::testkit::{demo_json, sum, DemoHooks};
use crate::{Action, BlockClone, Machine, ProtoError, Protocol, Reason};
use serde_json::json;

fn run(mut f: Box<dyn Framer>, stream: &[u8], split: &[usize]) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    for &s in split.iter().chain(std::iter::once(&stream.len())) {
        out.extend(f.push(&stream[at..s]).unwrap());
        at = s;
    }
    out
}

/// The frames are the same for a split at every position and for one byte at a time.
fn every_split(make: impl Fn() -> Box<dyn Framer>, stream: &[u8], want: &[&[u8]]) {
    let want: Vec<Vec<u8>> = want.iter().map(|w| w.to_vec()).collect();
    assert_eq!(run(make(), stream, &[]), want);
    for i in 0..=stream.len() {
        assert_eq!(run(make(), stream, &[i]), want, "split at {i}");
    }
    let each: Vec<usize> = (1..stream.len()).collect();
    assert_eq!(run(make(), stream, &each), want);
}

#[test]
fn terminator_frames_do_not_depend_on_the_split() {
    let make = || Box::new(TerminatorFramer::new("t", b"\r\n".to_vec(), 16)) as Box<dyn Framer>;
    every_split(make, b"AB\r\nC\r\n\r\n", &[b"AB\r\n", b"C\r\n", b"\r\n"]);
}

#[test]
fn a_multi_byte_terminator_split_across_pushes_is_found() {
    let mut f = TerminatorFramer::new("t", b"\r\n".to_vec(), 16);
    assert!(f.push(b"AB\r").unwrap().is_empty());
    assert_eq!(f.pending(), b"AB\r");
    assert_eq!(f.push(b"\nX").unwrap(), vec![b"AB\r\n".to_vec()]);
    assert_eq!((f.pending(), f.pending_len()), (&b"X"[..], 1));
}

#[test]
fn length_frames_in_every_width_and_order() {
    for (width, order, len) in [
        (1, ByteOrder::Be, vec![2u8]),
        (2, ByteOrder::Be, vec![0, 2]),
        (2, ByteOrder::Le, vec![2, 0]),
        (4, ByteOrder::Be, vec![0, 0, 0, 2]),
        (4, ByteOrder::Le, vec![2, 0, 0, 0]),
    ] {
        // header byte, length field, `value` data bytes, one trailer byte: adjust = 1 + width + 1 - ... = total - value
        let mut frame = vec![0x41];
        frame.extend(&len);
        frame.extend([9, 8, 0x55]);
        let adjust = (frame.len() - 2) as i64;
        let mut two = frame.clone();
        two.extend(&frame);
        let make = move || {
            Box::new(LengthFramer::new("l", 1, width, order, adjust, 32)) as Box<dyn Framer>
        };
        every_split(make, &two, &[&frame, &frame]);
    }
}

#[test]
fn fixed_frames() {
    let make = || Box::new(FixedFramer::new("f", 3)) as Box<dyn Framer>;
    every_split(make, &[1, 2, 3, 4, 5, 6], &[&[1, 2, 3], &[4, 5, 6]]);
}

#[test]
fn an_overlong_frame_is_an_error_with_the_stream_offset() {
    let mut t = TerminatorFramer::new("t", vec![b'\n'], 4);
    assert_eq!(t.push(b"ab\n").unwrap().len(), 1);
    let e = t.push(b"abcdef").unwrap_err();
    assert_eq!(
        e,
        ProtoError::Framing {
            step: "t".into(),
            offset: 3,
            message: "frame longer than 4 bytes".into()
        }
    );
    assert!(e.to_string().contains("offset 3"));
    assert_eq!(t.pending_len(), 0);
    // a terminator found too late is just as long
    let mut t = TerminatorFramer::new("t", vec![b'\n'], 3);
    assert!(t.push(b"abcd\n").is_err());

    let mut l = LengthFramer::new("l", 0, 1, ByteOrder::Be, 1, 8);
    let e = l.push(&[200, 1]).unwrap_err();
    assert!(matches!(e, ProtoError::Framing { offset: 0, .. }));
    // a length that does not even cover the header
    let mut l = LengthFramer::new("l", 0, 2, ByteOrder::Be, 0, 8);
    assert!(l.push(&[0, 1]).is_err());
    let mut l = LengthFramer::new("l", 0, 4, ByteOrder::Be, 0, 8);
    assert!(l.push(&[255, 255, 255, 255]).is_err());
}

#[test]
fn an_incomplete_frame_is_buffered_and_reported() {
    let mut l = LengthFramer::new("l", 1, 1, ByteOrder::Be, 3, 16);
    assert!(l.push(&[0x41]).unwrap().is_empty());
    assert!(l.push(&[2, 7]).unwrap().is_empty());
    assert_eq!((l.pending(), l.pending_len()), (&[0x41, 2, 7][..], 3));
}

// ---------------------------------------------------------------------------------------------------- padded (0.3.6)

/// A padded answer: `0x41 len data.. sum`, the frame is `len + 3` bytes; the line idles 10 ms; 3 padding bytes at most.
fn padded() -> PaddedFramer {
    PaddedFramer::new(LengthFramer::new("p", 1, 1, ByteOrder::Be, 3, 16), 10, 3)
}

const FRAME: [u8; 6] = [0x41, 3, 1, 2, 3, 9];

#[test]
fn an_answer_of_exactly_its_length_is_released_at_the_idle_gap() {
    let mut f = padded();
    assert!(f.push_at(&FRAME, 5).unwrap().is_empty());
    assert!(f.waiting_for_gap());
    assert_eq!(f.wake_at(), Some(15));
    assert!(f.poll(14).unwrap().is_empty());
    assert_eq!(f.poll(15).unwrap(), vec![FRAME.to_vec()]);
    assert_eq!(
        (f.pending_len(), f.wake_at(), f.waiting_for_gap()),
        (0, None, false)
    );
}

#[test]
fn padding_of_any_value_is_dropped_also_when_it_arrives_in_later_pushes() {
    for pad in [&[0u8, 0, 0][..], &[0x41, 0xFF, 3], &[7]] {
        let mut f = padded();
        assert!(f.push_at(&FRAME, 5).unwrap().is_empty());
        assert!(f.push_at(&pad[..1], 8).unwrap().is_empty());
        assert!(f.push_at(&pad[1..], 9).unwrap().is_empty());
        assert_eq!(f.wake_at(), Some(if pad.len() > 1 { 19 } else { 18 }));
        assert_eq!(f.poll(19).unwrap(), vec![FRAME.to_vec()]);
        assert_eq!(f.pending_len(), 0);
    }
}

#[test]
fn a_push_at_or_after_the_idle_gap_releases_the_frame_before_it_takes_new_bytes() {
    let mut f = padded();
    f.push_at(&FRAME, 5).unwrap();
    assert_eq!(f.push_at(&[0x41, 1], 15).unwrap(), vec![FRAME.to_vec()]);
    assert_eq!(f.pending(), &[0x41, 1]);
    assert_eq!(f.wake_at(), Some(25));
}

#[test]
fn padding_beyond_the_maximum_is_a_framing_error_with_the_key_and_the_offset() {
    let mut f = padded();
    f.push_at(&FRAME, 5).unwrap();
    f.push_at(&[0, 0, 0], 6).unwrap();
    let e = f.push_at(&[0], 7).unwrap_err();
    match &e {
        ProtoError::Framing {
            step,
            offset: 0,
            message,
        } => {
            assert_eq!(step, "p");
            assert!(message.contains("missing idle gap"), "{message}");
        }
        o => panic!("{o:?}"),
    }
    assert_eq!(f.pending_len(), 0);
}

#[test]
fn an_idle_gap_with_fewer_bytes_than_declared_is_a_short_frame() {
    let mut f = padded();
    f.push_at(&FRAME[..4], 5).unwrap();
    assert!(!f.waiting_for_gap());
    let e = f.poll(15).unwrap_err();
    assert!(
        matches!(&e, ProtoError::ShortFrame { step, offset: 0, .. } if step == "p"),
        "{e:?}"
    );
    // not even the length field
    let mut f = padded();
    f.push_at(&FRAME[..1], 5).unwrap();
    assert!(matches!(
        f.push_at(&[1], 99).unwrap_err(),
        ProtoError::ShortFrame { .. }
    ));
}

#[test]
fn a_bad_length_field_is_refused_at_once() {
    let mut f = padded();
    assert!(matches!(
        f.push_at(&[0x41, 0xFF], 1).unwrap_err(),
        ProtoError::Framing { .. }
    ));
}

#[test]
fn the_frames_and_the_errors_do_not_depend_on_how_bytes_of_one_time_are_split() {
    let timed: [(u64, &[u8]); 3] = [(5, &FRAME), (8, &[1, 2]), (40, &[0x41, 0])];
    let run = |each: bool| {
        let mut f = padded();
        let mut out = Vec::new();
        for (t, bytes) in timed {
            let parts: Vec<&[u8]> = if each {
                bytes.chunks(1).collect()
            } else {
                vec![bytes]
            };
            for p in parts {
                out.push(format!("{:?}", f.push_at(p, t)));
            }
        }
        (
            out.iter()
                .filter(|x| x.contains("[["))
                .cloned()
                .collect::<Vec<_>>(),
            f.poll(99),
        )
    };
    let (whole_frames, whole_end) = run(false);
    let (each_frames, each_end) = run(true);
    assert_eq!(whole_frames, each_frames);
    assert_eq!(whole_end, each_end);
    assert!(matches!(whole_end, Err(ProtoError::ShortFrame { .. })));
}

#[test]
fn an_untimed_push_never_releases_and_a_padding_free_framer_ignores_time() {
    let mut f = padded();
    assert!(f.push(&FRAME).unwrap().is_empty());
    assert!(f.next_frame().unwrap().is_none());
    assert_eq!(f.poll(1000).unwrap(), vec![FRAME.to_vec()]);
    let mut l = LengthFramer::new("l", 1, 1, ByteOrder::Be, 3, 16);
    assert_eq!(l.push_at(&FRAME, 5).unwrap(), vec![FRAME.to_vec()]);
    assert!(l.poll(99).unwrap().is_empty());
    assert_eq!((l.wake_at(), l.waiting_for_gap()), (None, false));
}

// ----------------------------------------------------------------------------------- the machine core and the idle gap

/// The demo protocol with a padded `blk` answer: idle 10 ms, 3 padding bytes at most; the read step waits `wait` ms.
fn padded_demo(wait: u64) -> Protocol {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.6");
    v["framings"][1]["padding"] = json!({"idle_ms": 10, "max_padding": 3});
    v["steps"][1]["timeout_ms"] = json!(wait);
    Protocol::from_value(&v).unwrap()
}

fn block0() -> Vec<u8> {
    let mut a = vec![0x41, 4, 1, 2, 3, 4];
    a.push(sum(&a));
    a
}

/// A read machine that has sent its first block request at t = 1 (the step deadline is then `1 + wait`).
fn waiting(wait: u64) -> BlockClone<DemoHooks> {
    let mut m = BlockClone::read(&padded_demo(wait), "demo_read", DemoHooks).unwrap();
    m.start(0);
    let a = m.feed(b"DEMO1\n", 1);
    assert!(a.iter().any(|x| matches!(x, Action::Send(_))), "{a:?}");
    m
}

fn failure(a: &[Action]) -> (Reason, String, Option<u32>) {
    match a.last() {
        Some(Action::Failed(f)) => (f.reason, f.step.clone(), f.address),
        o => panic!("not failed: {o:?}"),
    }
}

#[test]
fn a_padded_step_waits_for_the_idle_gap_and_delivers_the_answer_on_the_tick() {
    let mut m = waiting(200);
    assert_eq!(m.feed(&block0(), 5), vec![Action::Wait(15)]);
    assert_eq!(m.feed(&[0, 0], 8), vec![Action::Wait(18)]);
    assert_eq!(m.tick(12), vec![Action::Wait(18)]);
    let a = m.tick(18);
    assert!(a.iter().any(|x| matches!(x, Action::Send(_))), "{a:?}");
    assert!(a
        .iter()
        .any(|x| matches!(x, Action::Progress { done: 1, .. })));
}

#[test]
fn a_feed_at_the_idle_gap_hands_the_released_frame_to_the_machine() {
    let mut m = waiting(200);
    m.feed(&block0(), 5);
    let a = m.feed(&[], 15);
    assert!(a.iter().any(|x| matches!(x, Action::Send(_))), "{a:?}");
}

#[test]
fn a_missing_idle_gap_fails_as_unexpected_answer_at_the_step_in_force() {
    // padding over the maximum
    let mut m = waiting(200);
    let mut bytes = block0();
    bytes.extend_from_slice(&[0; 4]);
    let a = m.feed(&bytes, 5);
    assert_eq!(
        failure(&a),
        (Reason::UnexpectedAnswer, "read_block".to_string(), Some(0))
    );
    assert!(m.feed(&[0], 6).is_empty() && m.tick(500).is_empty());
    // the deadline (13) comes before the idle gap (15) with the complete frame still waiting
    let mut m = waiting(12);
    assert_eq!(m.feed(&block0(), 5), vec![Action::Wait(13)]);
    let a = m.tick(13);
    assert_eq!(
        failure(&a),
        (Reason::UnexpectedAnswer, "read_block".to_string(), Some(0))
    );
}

#[test]
fn a_short_frame_at_the_idle_gap_is_a_short_answer_and_silence_is_a_timeout() {
    let mut m = waiting(200);
    assert_eq!(m.feed(&block0()[..4], 5), vec![Action::Wait(15)]);
    let a = m.tick(15);
    assert_eq!(
        failure(&a),
        (Reason::ShortAnswer, "read_block".to_string(), Some(0))
    );
    let mut m = waiting(200);
    assert!(m.tick(100).is_empty());
    let a = m.tick(201);
    assert_eq!(
        failure(&a),
        (Reason::Timeout, "read_block".to_string(), Some(0))
    );
}

#[test]
fn a_step_without_padding_emits_no_extra_wait() {
    let mut m = BlockClone::read(&crate::testkit::demo_protocol(), "demo_read", DemoHooks).unwrap();
    m.start(0);
    m.feed(b"DEMO1\n", 1);
    assert!(m.feed(&block0()[..4], 5).is_empty());
    assert!(m.tick(6).is_empty());
}
