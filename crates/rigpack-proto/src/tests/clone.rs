use crate::testkit::{approved, demo_protocol, drive, DemoHooks, DemoRadio, Fault};
use crate::{Action, BlockClone, Failure, Machine, Outcome, Reason};

const IMG: [u8; 10] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
// the demo policy preserves bytes 0 and 1 (the header) and lets 2..10 change
const NEW: [u8; 10] = [1, 2, 9, 9, 8, 8, 8, 8, 7, 7];

fn read(fault: Fault, chunk: usize) -> Vec<Action> {
    let mut m = BlockClone::read(&demo_protocol(), "demo_read", DemoHooks).unwrap();
    drive(&mut m, &mut DemoRadio::new(IMG.to_vec(), fault), chunk)
}

fn write(seq: &str, image: Vec<u8>, fault: Fault) -> (Vec<Action>, DemoRadio) {
    let backup = if image.len() == IMG.len() {
        IMG.to_vec()
    } else {
        image.clone()
    };
    let mut m =
        BlockClone::write(&demo_protocol(), seq, DemoHooks, approved(&backup, &image)).unwrap();
    let mut r = DemoRadio::new(IMG.to_vec(), fault);
    (drive(&mut m, &mut r, 0), r)
}

fn failed(a: &[Action]) -> &Failure {
    match a.last() {
        Some(Action::Failed(f)) => f,
        o => panic!("not failed: {o:?}"),
    }
}

fn sends(a: &[Action]) -> usize {
    a.iter().filter(|x| matches!(x, Action::Send(_))).count()
}

#[test]
fn a_read_produces_the_image_with_progress_from_one_to_the_block_count() {
    let a = read(Fault::None, 0);
    assert_eq!(a.last(), Some(&Action::Done(Outcome::Image(IMG.to_vec()))));
    let progress: Vec<(usize, usize)> = a
        .iter()
        .filter_map(|x| match x {
            Action::Progress { done, total, .. } => Some((*done, *total)),
            _ => None,
        })
        .collect();
    assert_eq!(progress, vec![(1, 3), (2, 3), (3, 3)]);
}

#[test]
fn the_same_inputs_give_the_same_actions_in_any_chunking() {
    assert_eq!(read(Fault::None, 0), read(Fault::None, 0));
    // the clock moves with every chunk in `drive`, so only the deadlines differ
    let untimed = |a: Vec<Action>| -> Vec<Action> {
        a.into_iter()
            .filter(|x| !matches!(x, Action::Wait(_)))
            .collect()
    };
    assert_eq!(untimed(read(Fault::None, 0)), untimed(read(Fault::None, 1)));
    assert_eq!(untimed(read(Fault::None, 0)), untimed(read(Fault::None, 3)));
}

#[test]
fn configure_comes_first_and_every_send_is_followed_by_its_wait() {
    let a = read(Fault::None, 0);
    assert!(matches!(a[0], Action::Configure(ref t) if t.rate == 9600 && t.inter_frame_ms == 5));
    assert_eq!(
        a.iter()
            .filter(|x| matches!(x, Action::Configure(_)))
            .count(),
        1
    );
    for (i, x) in a.iter().enumerate() {
        if matches!(x, Action::Send(_)) {
            // ident answers within 100 ms, a block within 200 ms; the clock is 0 at start and moves 1 ms a call
            assert!(
                matches!(a[i + 1], Action::Wait(d) if d == 100 || d >= 200),
                "{:?}",
                a[i + 1]
            );
        }
    }
    assert_eq!(a[2], Action::Wait(100));
}

#[test]
fn a_write_saves_the_backup_before_the_first_block_write() {
    let (a, radio) = write("demo_write", NEW.to_vec(), Fault::None);
    assert_eq!(a.last(), Some(&Action::Done(Outcome::Completed)));
    let save = a
        .iter()
        .position(|x| *x == Action::SaveBackup(IMG.to_vec()))
        .expect("backup");
    let first_write = a
        .iter()
        .position(|x| matches!(x, Action::Send(f) if f[0] == 0x57))
        .unwrap();
    assert!(save < first_write);
    assert!(a[..save]
        .iter()
        .all(|x| !matches!(x, Action::Send(f) if f[0] == 0x57)));
    assert_eq!(radio.image, NEW);
    assert_eq!(radio.seen.last().unwrap(), b"END\n");
    assert_eq!(sends(&a), 1 + 3 + 3 + 1);
}

#[test]
fn a_write_without_an_end_step_finishes_after_the_last_ack() {
    let (a, _) = write("demo_write_plain", NEW.to_vec(), Fault::None);
    assert_eq!(a.last(), Some(&Action::Done(Outcome::Completed)));
    assert_eq!(sends(&a), 1 + 3 + 3);
}

#[test]
fn a_write_of_the_wrong_size_fails_before_any_send() {
    let (a, radio) = write("demo_write", vec![0; 9], Fault::None);
    assert_eq!(a.len(), 1);
    let f = failed(&a);
    assert_eq!(
        (f.reason, f.step.as_str()),
        (Reason::ImageSize, "image_size")
    );
    assert!(radio.seen.is_empty());
}

#[test]
fn every_failure_reason_has_its_code_step_and_address() {
    let cases = [
        // (fault, reason, step, address)
        (Fault::Silent(2), Reason::Timeout, "read_block", Some(4)),
        (Fault::Silent(0), Reason::Timeout, "ident", None),
        (Fault::Nak(1), Reason::Nak, "read_block", Some(0)),
        (Fault::Short(3), Reason::ShortAnswer, "read_block", Some(8)),
        (Fault::Checksum(2), Reason::Checksum, "read_block", Some(4)),
        (Fault::Wrong(0), Reason::UnexpectedAnswer, "ident", None),
    ];
    for (fault, reason, step, address) in cases {
        let a = read(fault, 0);
        let f = failed(&a);
        assert_eq!(
            (f.reason, f.step.as_str(), f.address),
            (reason, step, address),
            "{fault:?}"
        );
        assert_eq!(f.key, None);
        // nothing follows a failure, and no send after it
        assert!(matches!(a.last(), Some(Action::Failed(_))));
        assert_eq!(
            a.iter()
                .filter(|x| matches!(x, Action::Failed(_) | Action::Done(_)))
                .count(),
            1
        );
    }
}

#[test]
fn write_failures_name_the_block_and_the_end_step() {
    let (a, _) = write("demo_write", NEW.to_vec(), Fault::Nak(5));
    let f = failed(&a);
    assert_eq!(
        (f.reason, f.step.as_str(), f.address),
        (Reason::Nak, "write_block", Some(4))
    );
    let (a, _) = write("demo_write", NEW.to_vec(), Fault::Wrong(7));
    assert_eq!(
        (failed(&a).reason, failed(&a).step.as_str()),
        (Reason::UnexpectedAnswer, "end")
    );
}

#[test]
fn a_disconnect_fails_the_run_and_the_machine_then_stays_quiet() {
    let mut m = BlockClone::read(&demo_protocol(), "demo_read", DemoHooks).unwrap();
    assert!(m.disconnected().is_empty(), "not started");
    assert!(m.feed(b"x", 0).is_empty() && m.tick(5000).is_empty());
    m.start(0);
    assert!(m.start(0).is_empty(), "start twice");
    let a = m.disconnected();
    assert_eq!(a.len(), 1);
    let f = failed(&a);
    assert_eq!((f.reason, f.step.as_str()), (Reason::Disconnected, "ident"));
    assert!(m.feed(b"DEMO1\n", 1).is_empty());
    assert!(m.tick(99999).is_empty());
    assert!(m.disconnected().is_empty());
    assert!(m.start(0).is_empty());
}

#[test]
fn a_run_that_is_done_returns_nothing_more() {
    let mut m = BlockClone::read(&demo_protocol(), "demo_read", DemoHooks).unwrap();
    let mut r = DemoRadio::new(IMG.to_vec(), Fault::None);
    drive(&mut m, &mut r, 0);
    assert!(
        m.feed(b"DEMO1\n", 1).is_empty() && m.tick(9999).is_empty() && m.disconnected().is_empty()
    );
}

#[test]
fn a_tick_before_the_deadline_changes_nothing_and_a_bad_frame_fails() {
    let mut m = BlockClone::read(&demo_protocol(), "demo_read", DemoHooks).unwrap();
    m.start(0);
    assert!(m.tick(99).is_empty());
    // a line longer than the framing allows
    let a = m.feed(&[b'x'; 40], 10);
    let f = failed(&a);
    assert_eq!(
        (f.reason, f.step.as_str()),
        (Reason::UnexpectedAnswer, "ident")
    );
}

#[test]
fn a_block_answer_of_the_wrong_length_is_unexpected() {
    use crate::testkit::sum;
    let mut m = BlockClone::read(&demo_protocol(), "demo_read", DemoHooks).unwrap();
    m.start(0);
    m.feed(b"DEMO1\n", 1);
    let mut bad = vec![0x41, 2, 1, 2];
    bad.push(sum(&bad));
    assert_eq!(failed(&m.feed(&bad, 2)).reason, Reason::UnexpectedAnswer);
}

#[test]
fn an_ack_with_a_bad_checksum_is_a_checksum_failure() {
    let mut m = BlockClone::write(
        &demo_protocol(),
        "demo_write_plain",
        DemoHooks,
        approved(&IMG, &NEW),
    )
    .unwrap();
    let mut r = DemoRadio::new(IMG.to_vec(), Fault::None);
    let mut a = m.start(0);
    // ident, three backup blocks
    for _ in 0..4 {
        let f = match a.iter().rev().find_map(|x| {
            if let Action::Send(f) = x {
                Some(f.clone())
            } else {
                None
            }
        }) {
            Some(f) => f,
            None => panic!("no send in {a:?}"),
        };
        a = m.feed(&r.reply(&f), 1);
    }
    assert!(a.iter().any(|x| matches!(x, Action::SaveBackup(_))));
    let f = failed(&m.feed(&[0x06, 0x07], 2)).clone();
    assert_eq!(
        (f.reason, f.step.as_str(), f.address),
        (Reason::Checksum, "write_block", Some(0))
    );
}

#[test]
fn an_unexpected_ack_form_is_unexpected() {
    let mut m = BlockClone::write(
        &demo_protocol(),
        "demo_write_plain",
        DemoHooks,
        approved(&IMG, &NEW),
    )
    .unwrap();
    let mut r = DemoRadio::new(IMG.to_vec(), Fault::None);
    let mut a = m.start(0);
    for _ in 0..4 {
        let f = a
            .iter()
            .rev()
            .find_map(|x| {
                if let Action::Send(f) = x {
                    Some(f.clone())
                } else {
                    None
                }
            })
            .unwrap();
        a = m.feed(&r.reply(&f), 1);
    }
    assert_eq!(
        failed(&m.feed(&[0x07, 0x07], 2)).reason,
        Reason::UnexpectedAnswer
    );
}

#[test]
fn a_sequence_without_the_needed_steps_is_refused() {
    let p = demo_protocol();
    assert!(BlockClone::read(&p, "demo_get", DemoHooks).is_err());
    assert!(BlockClone::read(&p, "nope", DemoHooks).is_err());
    // a read sequence has no write_block step
    assert!(BlockClone::write(&p, "demo_read", DemoHooks, approved(&IMG, &IMG)).is_err());
}

#[test]
fn reasons_have_stable_codes() {
    let codes: Vec<&str> = Reason::ALL.iter().map(|r| r.code()).collect();
    assert_eq!(
        codes,
        [
            "timeout",
            "nak",
            "short-answer",
            "checksum",
            "disconnected",
            "unexpected-answer",
            "image-size"
        ]
    );
    assert_eq!(Reason::Nak.to_string(), "nak");
    let f = Failure {
        reason: Reason::Nak,
        step: "s".into(),
        address: Some(16),
        key: Some("k".into()),
    };
    assert_eq!(f.to_string(), "nak in step s at address 0x0010 (item k)");
}

#[test]
fn a_backup_that_differs_from_the_approved_one_ends_the_run_before_any_write() {
    // the image was approved against IMG, but the radio now holds something else at block 4
    let mut held = IMG.to_vec();
    held[5] = 0x55;
    let mut m = BlockClone::write(
        &demo_protocol(),
        "demo_write",
        DemoHooks,
        approved(&IMG, &NEW),
    )
    .unwrap();
    let mut r = DemoRadio::new(held, Fault::None);
    let a = drive(&mut m, &mut r, 0);
    let f = failed(&a);
    assert_eq!(
        (f.reason, f.step.as_str(), f.address),
        (Reason::UnexpectedAnswer, "read_block", Some(4))
    );
    assert!(!a
        .iter()
        .any(|x| matches!(x, Action::Send(f) if f[0] == 0x57)));
    assert!(!a.iter().any(|x| matches!(x, Action::SaveBackup(_))));
}
