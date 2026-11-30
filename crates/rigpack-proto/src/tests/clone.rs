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

// ------------------------------------------------------------------ partial write (schema 0.3.4, P8)

mod partial {
    use super::{failed, sends, IMG};
    use crate::testkit::{approved, demo_protocol_partial, drive, DemoHooks, DemoRadio, Fault};
    use crate::{Action, BlockClone, Outcome, Reason};

    fn change(at: &[usize]) -> Vec<u8> {
        let mut v = IMG.to_vec();
        for &i in at {
            v[i] ^= 0x10;
        }
        v
    }

    fn run(image: crate::ApprovedImage, fault: Fault) -> (Vec<Action>, DemoRadio) {
        let mut m =
            BlockClone::write(&demo_protocol_partial(), "demo_write", DemoHooks, image).unwrap();
        let mut r = DemoRadio::new(IMG.to_vec(), fault);
        (drive(&mut m, &mut r, 0), r)
    }

    fn write_frames(a: &[Action]) -> usize {
        a.iter()
            .filter(|x| matches!(x, Action::Send(f) if f[0] == 0x57))
            .count()
    }

    fn write_progress(a: &[Action]) -> Vec<(usize, usize)> {
        a.iter()
            .filter_map(|x| match x {
                Action::Progress { step, done, total } if step == "write_block" => {
                    Some((*done, *total))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_one_block_change_sends_the_ident_every_backup_read_one_write_and_the_end_frame() {
        let image = change(&[5]);
        let (a, radio) = run(approved(&IMG, &image), Fault::None);
        assert_eq!(a.last(), Some(&Action::Done(Outcome::Completed)));
        assert_eq!(sends(&a), 1 + 3 + 1 + 1);
        assert_eq!(write_frames(&a), 1);
        assert_eq!(write_progress(&a), vec![(1, 1)]);
        assert!(a.contains(&Action::SaveBackup(IMG.to_vec())));
        assert_eq!(radio.image, image);
        assert_eq!(radio.seen.last().unwrap(), b"END\n");
    }

    #[test]
    fn two_changed_blocks_are_written_in_plan_order_with_their_own_progress() {
        let (a, radio) = run(approved(&IMG, &change(&[9, 2])), Fault::None);
        assert_eq!(write_frames(&a), 2);
        assert_eq!(write_progress(&a), vec![(1, 2), (2, 2)]);
        let addresses: Vec<u8> = radio
            .seen
            .iter()
            .filter(|f| f[0] == 0x57)
            .map(|f| f[1])
            .collect();
        assert_eq!(addresses, vec![0, 8]);
    }

    #[test]
    fn an_image_equal_to_the_backup_goes_from_the_save_straight_to_the_end_frame() {
        let (a, _) = run(approved(&IMG, &IMG), Fault::None);
        assert_eq!(write_frames(&a), 0);
        assert!(write_progress(&a).is_empty());
        assert_eq!(a.last(), Some(&Action::Done(Outcome::Completed)));
        assert_eq!(sends(&a), 1 + 3 + 1);
    }

    #[test]
    fn a_backup_block_that_differs_from_the_approved_one_ends_the_run_before_any_write() {
        let mut held = IMG.to_vec();
        held[5] = 0x55;
        let mut m = BlockClone::write(
            &demo_protocol_partial(),
            "demo_write",
            DemoHooks,
            approved(&IMG, &change(&[2])),
        )
        .unwrap();
        let a = drive(&mut m, &mut DemoRadio::new(held, Fault::None), 0);
        let f = failed(&a);
        assert_eq!((f.reason, f.address), (Reason::UnexpectedAnswer, Some(4)));
        assert_eq!(write_frames(&a), 0);
    }

    #[test]
    fn a_disconnect_after_the_first_of_two_writes_ends_the_run_at_that_block() {
        let mut m = BlockClone::write(
            &demo_protocol_partial(),
            "demo_write",
            DemoHooks,
            approved(&IMG, &change(&[2, 9])),
        )
        .unwrap();
        let mut r = DemoRadio::new(IMG.to_vec(), Fault::None);
        let mut a = crate::Machine::start(&mut m, 0);
        let mut now = 0;
        loop {
            let sent = a.iter().rev().find_map(|x| match x {
                Action::Send(f) => Some(f.clone()),
                _ => None,
            });
            let Some(frame) = sent else { break };
            if frame[0] == 0x57 && r.image != IMG {
                // the first block write is acked; the second one finds the radio gone
                a = crate::Machine::disconnected(&mut m);
                break;
            }
            now += 1;
            let reply = r.reply(&frame);
            a = crate::Machine::feed(&mut m, &reply, now);
        }
        let f = failed(&a);
        assert_eq!((f.reason, f.address), (Reason::Disconnected, Some(8)));
    }

    #[test]
    fn with_the_all_blocks_marker_the_frame_sequence_equals_the_full_write() {
        let image = change(&[5]);
        let (partial, _) = run(approved(&IMG, &image), Fault::None);
        let (marked, _) = run(approved(&IMG, &image).all_blocks(), Fault::None);
        let mut full = BlockClone::write(
            &crate::testkit::demo_protocol(),
            "demo_write",
            DemoHooks,
            approved(&IMG, &image),
        )
        .unwrap();
        let full = drive(&mut full, &mut DemoRadio::new(IMG.to_vec(), Fault::None), 0);
        assert_eq!(marked, full);
        assert_eq!(write_frames(&marked), 3);
        assert_eq!(write_frames(&partial), 1);
    }
}

// ------------------------------------------------------------------ rate change and probe (schema 0.3.2)

mod rate {
    use super::{approved, failed, sends, DemoHooks, DemoRadio, Fault, IMG, NEW};
    use crate::tests::plan::with_rates;
    use crate::{Action, AnswerError, Block, BlockClone, BlockHooks, Machine, Outcome, Reason};

    /// The demo hooks with a made-up rate-change request `R <rate>` and its acknowledgement `ROK`.
    struct RateHooks;

    impl BlockHooks for RateHooks {
        fn ident_request(&self) -> Vec<u8> {
            DemoHooks.ident_request()
        }
        fn check_ident(&self, answer: &[u8]) -> Result<(), AnswerError> {
            DemoHooks.check_ident(answer)
        }
        fn read_request(&self, block: &Block) -> Vec<u8> {
            DemoHooks.read_request(block)
        }
        fn read_answer(&self, block: &Block, answer: &[u8]) -> Result<Vec<u8>, AnswerError> {
            DemoHooks.read_answer(block, answer)
        }
        fn write_frame(&self, block: &Block, data: &[u8]) -> Vec<u8> {
            DemoHooks.write_frame(block, data)
        }
        fn check_write_ack(&self, block: &Block, answer: &[u8]) -> Result<(), AnswerError> {
            DemoHooks.check_write_ack(block, answer)
        }
        fn end_frame(&self) -> Option<Vec<u8>> {
            DemoHooks.end_frame()
        }
        fn check_end(&self, answer: &[u8]) -> Result<(), AnswerError> {
            DemoHooks.check_end(answer)
        }
        fn rate_change_request(&self, rate: u32) -> Option<Vec<u8>> {
            Some(format!("R {rate}\n").into_bytes())
        }
        fn check_rate_change(&self, answer: &[u8]) -> Result<(), AnswerError> {
            if answer == b"ROK\n" {
                Ok(())
            } else {
                Err(AnswerError::Unexpected)
            }
        }
    }

    fn rates(actions: &[Action]) -> Vec<u32> {
        actions
            .iter()
            .filter_map(|a| match a {
                Action::Configure(t) => Some(t.rate),
                _ => None,
            })
            .collect()
    }

    /// Feed the demo radio's answer to the last `Send` until the run ends.
    fn finish(m: &mut dyn Machine, mut batch: Vec<Action>, radio: &mut DemoRadio) -> Vec<Action> {
        let mut all = batch.clone();
        let mut now = 100;
        while !matches!(all.last(), Some(Action::Done(_) | Action::Failed(_))) {
            let frame = batch
                .iter()
                .rev()
                .find_map(|a| match a {
                    Action::Send(f) => Some(f.clone()),
                    _ => None,
                })
                .unwrap();
            now += 1;
            batch = m.feed(&radio.reply(&frame), now);
            all.extend(batch.clone());
        }
        all
    }

    fn read_rate() -> BlockClone<RateHooks> {
        BlockClone::read(&with_rates(|_| {}).unwrap(), "demo_read_rate", RateHooks).unwrap()
    }

    #[test]
    fn after_an_accepted_rate_change_the_next_batch_configures_the_new_rate_before_its_send() {
        let mut m = read_rate();
        let start = m.start(0);
        assert_eq!(rates(&start), [9600]);
        assert_eq!(start[1], Action::Send(b"ID\n".to_vec()));
        let change = m.feed(b"DEMO1\n", 1);
        assert_eq!(change[0], Action::Send(b"R 4800\n".to_vec()));
        assert!(matches!(change[1], Action::Wait(101)), "the step's timeout");
        let next = m.feed(b"ROK\n", 2);
        match &next[0] {
            Action::Configure(t) => {
                assert_eq!((t.rate, t.data_bits, t.inter_frame_ms), (4800, 8, 5))
            }
            other => panic!("not a Configure first: {other:?}"),
        }
        assert_eq!(
            next[1],
            Action::Send(DemoHooks.read_request(&Block {
                address: 0,
                length: 4
            }))
        );
        let all = finish(&mut m, next, &mut DemoRadio::new(IMG.to_vec(), Fault::None));
        assert_eq!(
            all.last(),
            Some(&Action::Done(Outcome::Image(IMG.to_vec())))
        );
        assert_eq!(rates(&all), [4800], "exactly one Configure after the start");
    }

    #[test]
    fn a_refused_or_missing_rate_change_answer_ends_the_run_in_the_step() {
        let mut m = read_rate();
        m.start(0);
        m.feed(b"DEMO1\n", 1);
        let a = m.feed(b"NO\n", 2);
        let f = failed(&a);
        assert_eq!(
            (f.reason, f.step.as_str()),
            (Reason::UnexpectedAnswer, "rate_change")
        );
        assert_eq!(rates(&a), Vec::<u32>::new());
        let mut m = read_rate();
        m.start(0);
        m.feed(b"DEMO1\n", 1);
        let a = m.tick(101);
        let f = failed(&a);
        assert_eq!(
            (f.reason, f.step.as_str()),
            (Reason::Timeout, "rate_change")
        );
    }

    #[test]
    fn a_write_changes_the_rate_before_its_backup_read_and_writes_as_before() {
        let p = with_rates(|_| {}).unwrap();
        let mut m =
            BlockClone::write(&p, "demo_write_rate", RateHooks, approved(&IMG, &NEW)).unwrap();
        let mut radio = DemoRadio::new(IMG.to_vec(), Fault::None);
        let mut all = m.start(0);
        all.extend(m.feed(b"DEMO1\n", 1));
        let next = m.feed(b"ROK\n", 2);
        all.extend(finish(&mut m, next, &mut radio));
        assert_eq!(all.last(), Some(&Action::Done(Outcome::Completed)));
        assert_eq!(rates(&all), [9600, 4800]);
        let configure = all.iter().rposition(|a| matches!(a, Action::Configure(_)));
        let backup = all.iter().position(|a| matches!(a, Action::SaveBackup(_)));
        assert!(configure < backup);
        assert_eq!(radio.image, NEW.to_vec());
        assert_eq!(sends(&all), 2 + 3 + 3 + 1);
    }

    #[test]
    fn a_probe_ends_with_done_on_an_accepted_ident_and_fails_otherwise() {
        let p = with_rates(|_| {}).unwrap();
        let mut m = BlockClone::probe(&p, "demo_probe", RateHooks).unwrap();
        assert_eq!(rates(&m.start(0)), Vec::<u32>::new());
        assert_eq!(m.feed(b"DEMO1\n", 1), [Action::Done(Outcome::Completed)]);
        let mut m = BlockClone::probe(&p, "demo_probe", RateHooks).unwrap();
        m.start(0);
        let f = failed(&m.feed(b"DEMO9\n", 1)).clone();
        assert_eq!(
            (f.reason, f.step.as_str()),
            (Reason::UnexpectedAnswer, "ident")
        );
        let mut m = BlockClone::probe(&p, "demo_probe", RateHooks).unwrap();
        m.start(0);
        assert_eq!(failed(&m.tick(100)).reason, Reason::Timeout);
        // a probe ignores the block plan: the sequence needs only the ident
        let no_plan = with_rates(|v| {
            v.as_object_mut().unwrap().remove("block_plan");
            v.as_object_mut().unwrap().remove("image_policy");
        });
        if let Ok(p) = no_plan {
            assert!(BlockClone::probe(&p, "demo_probe", RateHooks).is_ok());
        }
    }
}

#[test]
fn a_machine_without_a_mode_reports_none_and_has_no_leave_frame() {
    // ADR 0033, WP14: the default of every machine is no mode, so the session core never sends a leave after it
    use crate::Mode;
    let mut m = BlockClone::read(&demo_protocol(), "demo_read", DemoHooks).unwrap();
    assert_eq!(m.mode(), Mode::None);
    assert_eq!(Mode::default(), Mode::None);
    m.start(0);
    assert_eq!(m.mode(), Mode::None);
    assert_eq!(m.leave_frame(), None);
    assert!(!m.accepts_leave_answer(&[1, 2, 3]));
    let out = m.disconnected();
    assert!(matches!(out.last(), Some(Action::Failed(_))));
    assert_eq!(m.mode(), Mode::None);
}
