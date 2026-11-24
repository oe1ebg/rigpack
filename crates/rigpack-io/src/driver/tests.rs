//! A disconnect ends a driver session in the driver (G3, R10): whatever the machine answers, nothing more is sent on
//! that link. The misbehaving machines of the test doubles (`crate::tests::doubles`) answer a disconnect with frames
//! instead of a failure. The links of the bench (`crate::tests::bench`) run on a virtual clock and stop the test after
//! a fixed number of calls, so a loop on a dead link fails instead of hanging.

use std::fs;
use std::path::PathBuf;

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, GatePath, Reason};

use crate::tests::bench::{edited, held, Bench, Cut};
use crate::tests::doubles::{disconnected_calls, TcSendAfterDisconnect};
use crate::{Driver, DriverError, DriverOptions, Report};

/// The bench of these tests: the radio holds the TC-1 image, and the link goes away at `cut`.
fn bench(cut: Option<Cut>) -> Bench {
    let b = Bench::new(FakeRadio::new(held()));
    match cut {
        Some(c) => b.cut(c),
        None => b,
    }
}

fn run<P: DriverPack + 'static>(bench: &Bench, name: &str) -> Result<Report, DriverError> {
    let dir: PathBuf = std::env::temp_dir().join(format!(
        "rigpack-driver-cut-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let options = DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        // these tests count the frames of a full write
        all_blocks: true,
    };
    let mut opener = bench.clone();
    let r = Driver::<P>::new(options).write(edited(), &mut opener, &mut bench.clock());
    fs::remove_dir_all(&dir).unwrap();
    r
}

/// The backup session sends 8 frames; the write session reads 8 before its first block write.
const WRITE_SEND: usize = 8 + 3;

#[test]
fn a_write_machine_that_answers_a_disconnect_with_frames_still_ends_the_write() {
    for (i, cut) in [
        Cut::Send {
            open: 2,
            send: WRITE_SEND,
        },
        Cut::Recv {
            open: 2,
            send: WRITE_SEND,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let calls = disconnected_calls();
        let b = bench(Some(cut));
        let e = run::<TcSendAfterDisconnect>(&b, &format!("write-{i}")).unwrap_err();
        assert_eq!(e.code(), "write-disconnected", "{e}");
        assert!(
            matches!(&e, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected && failure.step == "write"),
            "{e:?}"
        );
        assert_eq!(disconnected_calls(), calls + 1);
        b.nothing_after_cut();
        assert!(b.write_frames() > 0);
        assert_eq!(b.opens().len(), 2);
    }
}

#[test]
fn a_well_behaved_write_machine_keeps_its_failure_as_the_detail() {
    for (i, cut) in [
        Cut::Send {
            open: 2,
            send: WRITE_SEND,
        },
        Cut::Recv {
            open: 2,
            send: WRITE_SEND,
        },
    ]
    .into_iter()
    .enumerate()
    {
        let b = bench(Some(cut));
        let e = run::<TcGate>(&b, &format!("write-ok-{i}")).unwrap_err();
        assert!(
            matches!(&e, DriverError::WriteDisconnected { failure } if failure.reason == Reason::Disconnected && failure.address.is_some()),
            "{e:?}"
        );
        b.nothing_after_cut();
        assert_eq!(b.opens().len(), 2);
    }
}

#[test]
fn a_read_machine_that_answers_a_disconnect_with_frames_ends_with_send_after_disconnect() {
    // (cut, session, opens)
    let cases = [
        (Cut::Send { open: 1, send: 3 }, "backup", 1),
        (Cut::Recv { open: 1, send: 3 }, "backup", 1),
        (Cut::Send { open: 3, send: 3 }, "read-back", 3),
        (Cut::Recv { open: 3, send: 3 }, "read-back", 3),
    ];
    for (i, (cut, name, opens)) in cases.into_iter().enumerate() {
        let calls = disconnected_calls();
        let b = bench(Some(cut));
        let e = run::<TcSendAfterDisconnect>(&b, &format!("read-{i}")).unwrap_err();
        assert_eq!(e.code(), "send-after-disconnect", "{e}");
        assert!(
            matches!(&e, DriverError::SendAfterDisconnect { session, frames: 2 } if *session == name),
            "{e:?}"
        );
        assert!(e.to_string().starts_with("send-after-disconnect"));
        assert_eq!(disconnected_calls(), calls + 1);
        b.nothing_after_cut();
        assert_eq!(b.opens().len(), opens);
        if name == "backup" {
            assert_eq!(b.write_frames(), 0);
        }
    }
}

#[test]
fn a_well_behaved_read_machine_ends_with_its_failure() {
    let b = bench(Some(Cut::Recv { open: 1, send: 3 }));
    let e = run::<TcGate>(&b, "read-ok").unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "backup", failure } if failure.reason == Reason::Disconnected),
        "{e:?}"
    );
    b.nothing_after_cut();
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn without_a_disconnect_the_read_back_follows_the_reconnect_as_before() {
    for (i, report) in [
        run::<TcGate>(&bench(None), "clean-0"),
        run::<TcSendAfterDisconnect>(&bench(None), "clean-1"),
    ]
    .into_iter()
    .enumerate()
    {
        match report {
            Ok(Report::Written(w)) => assert_eq!(w.reconnect_attempts, 1, "{i}"),
            other => panic!("{i}: {other:?}"),
        }
    }
    let b = bench(None);
    run::<TcGate>(&b, "clean-2").unwrap();
    assert_eq!(b.opens().len(), 3);
    let lines: Vec<usize> = b.received().iter().map(|(l, _)| *l).collect();
    assert_eq!(lines.last(), Some(&3));
    assert_eq!(b.radio.borrow().image(), edited().as_slice());
}

#[test]
fn a_disconnect_during_a_probe_of_the_rate_search_ends_the_search_on_the_read_path() {
    // the radio ignores line rates here: the first probe would be answered, but the line goes away on its receive
    let bench = bench(Some(Cut::Recv { open: 1, send: 1 }));
    let mut opener = bench.clone();
    let e = Driver::<TcGate>::new(DriverOptions::default())
        .search_rate(&mut opener, &mut bench.clock())
        .unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "probe", failure } if failure.reason == Reason::Disconnected),
        "{e}"
    );
    assert_eq!(bench.opens().len(), 1, "no other candidate is opened");
    assert_eq!(bench.write_frames(), 0);
    bench.nothing_after_cut();
}

#[test]
fn a_probe_that_answers_on_the_first_line_ends_the_search_there() {
    let bench = bench(None);
    let mut opener = bench.clone();
    let found = Driver::<TcGate>::new(DriverOptions::default())
        .search_rate(&mut opener, &mut bench.clock())
        .unwrap();
    assert_eq!((found.rate, found.candidate, found.attempt), (19200, 1, 1));
    assert_eq!(bench.opens().len(), 1);
    assert_eq!(bench.received().as_slice(), [(1, GatePath::Read)]);
}

/// A pack whose read-path gate of the empty session cannot be built ends the rate search with `pack` on the first
/// line, before its line setting is gated or applied and before any probe (ADR 0015: the line setting of a candidate
/// is gated with that gate).
#[test]
fn a_probe_gate_that_cannot_be_built_ends_the_rate_search_before_the_line_is_set() {
    fn broken() -> Result<super::GateFn, rigpack_proto::ProtoError> {
        Err(rigpack_proto::ProtoError::Spec {
            step: "gate".into(),
            message: "test".into(),
        })
    }
    let b = bench(None);
    let mut pack = Driver::<TcGate>::fns();
    pack.probe_gate = broken;
    let mut opener = b.clone();
    let e = super::search::search(&pack, &mut opener, &mut b.clock()).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert_eq!(b.opens().len(), 1);
    assert!(b.sent().is_empty());
    assert!(!b
        .events
        .borrow()
        .iter()
        .any(|e| matches!(e, crate::tests::bench::Ev::Control(..))));
}
