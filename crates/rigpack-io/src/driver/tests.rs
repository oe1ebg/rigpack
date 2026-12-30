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
        sources: None,
        allow_unverified: false,
        clone: false,
        allow_secret_change: false,
        operator_values: Default::default(),
        expected_plan: None,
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

/// Live get and live set through the driver (ADR 0017): the rule order of `super::live`, against the toyclone fake
/// radio on the bench.
mod live {
    use std::cell::Cell;
    use std::fs;
    use std::path::{Path, PathBuf};

    use rigpack_codec::format::walker::sha256_hex;
    use rigpack_pack_toyclone::fake_radio::{DropAt, FakeRadio};
    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_pack_toypacket::gate::TpGate;
    use rigpack_proto::{DriverPack, GatePack, GatePath, Identity, ProtoError};
    use serde_json::{json, Value};

    use super::super::live::{self, LiveReport, LiveSet};
    use super::super::{GateFn, PackFns};
    use crate::tests::bench::{held, image, Bench, Cut, SIZE_B};
    use crate::{Driver, DriverError, DriverOptions};

    const BIG_DELAY: u64 = 1_000_000;

    fn tc1a() -> Identity {
        TcGate::identity(&held()).unwrap()
    }

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rigpack-driver-live-unit-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn files(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn live_options(d: &Path) -> DriverOptions {
        DriverOptions {
            live: true,
            backup_dir: Some(d.to_path_buf()),
            reconnect_delay_ms: BIG_DELAY,
            ..DriverOptions::default()
        }
    }

    fn set_on(
        bench: &Bench,
        options: DriverOptions,
        pairs: &[(&str, Value)],
    ) -> Result<LiveReport, DriverError> {
        let mut opener = bench.clone();
        Driver::<TcGate>::new(options).live_set(&tc1a(), pairs, &mut opener, &mut bench.clock())
    }

    fn set_with(
        pack: &PackFns,
        bench: &Bench,
        options: &DriverOptions,
        pairs: &[(&str, Value)],
    ) -> Result<LiveReport, DriverError> {
        let mut opener = bench.clone();
        live::set(
            pack,
            options,
            &tc1a(),
            pairs,
            &mut opener,
            &mut bench.clock(),
        )
    }

    fn get_with(
        pack: &PackFns,
        bench: &Bench,
        keys: &[&str],
    ) -> Result<live::LiveValues, DriverError> {
        let mut opener = bench.clone();
        live::get(pack, &tc1a(), keys, &mut opener, &mut bench.clock())
    }

    fn radio() -> Bench {
        Bench::new(FakeRadio::new(held()))
    }

    fn values(bench: &Bench) -> [String; 3] {
        let r = bench.radio.borrow();
        ["volume", "squelch", "backlight"].map(|k| r.live_value(k).unwrap().to_string())
    }

    fn done(report: LiveReport) -> LiveSet {
        match report {
            LiveReport::Set(s) => s,
            other => panic!("{other:?}"),
        }
    }

    thread_local! {
        static READ_GATES: Cell<usize> = const { Cell::new(0) };
        static WRITE_GATES: Cell<usize> = const { Cell::new(0) };
    }

    /// The toyclone gate, counting the builds per path.
    fn counting_gate(
        path: GatePath,
        identity: &Identity,
        narrowed: &[(&'static str, u64)],
    ) -> Result<GateFn, ProtoError> {
        let counter = match path {
            GatePath::Read => &READ_GATES,
            GatePath::Write => &WRITE_GATES,
        };
        counter.with(|c| c.set(c.get() + 1));
        (Driver::<TcGate>::fns().gate)(path, identity, narrowed)
    }

    fn gate_builds() -> (usize, usize) {
        (READ_GATES.with(Cell::get), WRITE_GATES.with(Cell::get))
    }

    fn counting() -> PackFns {
        READ_GATES.with(|c| c.set(0));
        WRITE_GATES.with(|c| c.set(0));
        let mut pack = Driver::<TcGate>::fns();
        pack.gate = counting_gate;
        pack
    }

    #[test]
    fn a_live_get_reads_the_values_in_request_order_on_one_read_path_line() {
        let b = radio();
        let pack = counting();
        let got = get_with(&pack, &b, &["volume", "backlight"]).unwrap();
        assert_eq!(got.identity, tc1a());
        assert_eq!(
            got.values,
            vec![
                ("volume".to_string(), json!(5)),
                ("backlight".to_string(), json!("low")),
            ]
        );
        assert_eq!(b.opens().len(), 1);
        assert_eq!(b.received(), vec![(1, GatePath::Read), (1, GatePath::Read)]);
        assert_eq!(gate_builds(), (1, 0), "no write-path gate is built");
        // the public entry, with the default options (no live flag, no backup directory)
        let b = radio();
        let mut opener = b.clone();
        let got = Driver::<TcGate>::new(DriverOptions::default())
            .live_get(&tc1a(), &["squelch"], &mut opener, &mut b.clock())
            .unwrap();
        assert_eq!(got.values, vec![("squelch".to_string(), json!(2))]);
    }

    #[test]
    fn a_disconnect_during_a_live_get_ends_on_the_read_path_without_a_reopen() {
        let b = radio().cut(Cut::Recv { open: 1, send: 1 });
        let e = get_with(&Driver::<TcGate>::fns(), &b, &["volume", "squelch"]).unwrap_err();
        assert!(
            matches!(
                &e,
                DriverError::MachineFailed {
                    session: "live-get",
                    ..
                }
            ),
            "{e:?}"
        );
        assert_eq!(b.opens().len(), 1);
        b.nothing_after_cut();
    }

    #[test]
    fn a_live_get_that_the_radio_refuses_is_machine_failed_naming_the_item() {
        let b = Bench::new(FakeRadio::new(held()).nak_get("squelch"));
        let e = get_with(&Driver::<TcGate>::fns(), &b, &["volume", "squelch"]).unwrap_err();
        assert!(
            matches!(&e, DriverError::MachineFailed { session: "live-get", failure } if failure.key.as_deref() == Some("squelch")),
            "{e:?}"
        );
    }

    #[test]
    fn an_empty_or_repeated_request_is_live_keys_before_anything_is_opened() {
        let b = radio();
        let d = dir("keys");
        let pack = Driver::<TcGate>::fns();
        let e = get_with(&pack, &b, &[]).unwrap_err();
        assert_eq!(e.code(), "live-keys", "{e}");
        let e = get_with(&pack, &b, &["volume", "volume"]).unwrap_err();
        assert_eq!(e.code(), "live-keys", "{e}");
        let e = set_on(&b, live_options(&d), &[]).unwrap_err();
        assert_eq!(e.code(), "live-keys", "{e}");
        let e = set_on(
            &b,
            live_options(&d),
            &[("volume", json!(7)), ("volume", json!(8))],
        )
        .unwrap_err();
        assert_eq!(e.code(), "live-keys");
        assert!(e.to_string().contains("volume"), "{e}");
        assert!(b.opens().is_empty());
        assert!(files(&d).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_pack_id_is_checked_before_the_keys() {
        let b = radio();
        let mut pack = Driver::<TcGate>::fns();
        pack.id = "Not.A.Key";
        let e = get_with(&pack, &b, &[]).unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        let e = set_with(&pack, &b, &DriverOptions::default(), &[]).unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        assert!(b.opens().is_empty());
    }

    #[test]
    fn a_pack_without_live_items_is_a_pack_error_before_anything_is_opened() {
        assert_eq!(TpGate::ID, Driver::<TpGate>::fns().id);
        let b = radio();
        let d = dir("no-live");
        let mut opener = b.clone();
        let e = Driver::<TpGate>::new(DriverOptions::default())
            .live_get(&tc1a(), &["volume"], &mut opener, &mut b.clock())
            .unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        let e = Driver::<TpGate>::new(live_options(&d))
            .live_set(
                &tc1a(),
                &[("volume", json!(7))],
                &mut opener,
                &mut b.clock(),
            )
            .unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        assert!(e.to_string().contains("no live items"), "{e}");
        assert!(b.opens().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_unknown_key_or_a_value_the_hooks_cannot_encode_is_a_pack_error_before_anything_is_opened()
    {
        let b = radio();
        let d = dir("encode");
        for pairs in [
            vec![("tone", json!(1))],
            vec![("volume", json!("loud"))],
            vec![("backlight", json!("blinding"))],
        ] {
            let e = set_on(&b, live_options(&d), &pairs).unwrap_err();
            assert_eq!(e.code(), "pack", "{e}");
        }
        let e = get_with(&Driver::<TcGate>::fns(), &b, &["tone"]).unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        assert!(b.opens().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_live_set_is_a_dry_run_by_default() {
        let b = radio();
        let pairs = [("volume", json!(7)), ("squelch", json!(3))];
        let plan = match set_on(&b, DriverOptions::default(), &pairs).unwrap() {
            LiveReport::DryRun(p) => p,
            other => panic!("{other:?}"),
        };
        assert_eq!(plan.identity, tc1a());
        assert_eq!(
            plan.pairs,
            vec![
                ("volume".to_string(), json!(7)),
                ("squelch".to_string(), json!(3)),
            ]
        );
        let sessions: Vec<(&str, GatePath)> =
            plan.sessions.iter().map(|s| (s.name, s.path)).collect();
        assert_eq!(
            sessions,
            [
                ("backup", GatePath::Read),
                ("live-get", GatePath::Read),
                ("live-set", GatePath::Write),
                ("live-read-back", GatePath::Read),
            ]
        );
        assert!(plan.sessions[0].read_blocks > 0);
        assert_eq!(plan.missing, ["live flag", "backup directory"]);
        let d = dir("dry");
        let options = DriverOptions {
            backup_dir: Some(d.clone()),
            ..DriverOptions::default()
        };
        match set_on(&b, options, &pairs).unwrap() {
            LiveReport::DryRun(p) => assert_eq!(p.missing, ["live flag"]),
            other => panic!("{other:?}"),
        }
        assert!(b.opens().is_empty());
        assert!(files(&d).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_live_set_needs_an_existing_backup_directory() {
        let b = radio();
        let d = dir("missing");
        let file = d.join("a-file");
        fs::write(&file, b"x").unwrap();
        for backup_dir in [None, Some(d.join("nowhere")), Some(file)] {
            let options = DriverOptions {
                live: true,
                backup_dir,
                ..DriverOptions::default()
            };
            let e = set_on(&b, options, &[("volume", json!(7))]).unwrap_err();
            assert_eq!(e.code(), "backup-dir-missing", "{e}");
        }
        assert!(b.opens().is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_pre_flight_gate_refuses_a_set_before_any_line_opens() {
        let b = radio();
        let d = dir("preflight");
        let e = set_on(
            &b,
            live_options(&d),
            &[("squelch", json!(3)), ("volume", json!(40))],
        )
        .unwrap_err();
        assert!(
            matches!(
                &e,
                DriverError::GateRefused {
                    path: GatePath::Write,
                    ..
                }
            ),
            "{e:?}"
        );
        assert!(b.opens().is_empty());
        assert!(files(&d).is_empty());
        assert_eq!(values(&b), ["5", "2", "1"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_live_set_backs_up_records_sets_and_reads_back() {
        let b = radio();
        let d = dir("ok");
        let pack = counting();
        let pairs = [("volume", json!(7)), ("squelch", json!(3))];
        let s = done(set_with(&pack, &b, &live_options(&d), &pairs).unwrap());
        assert_eq!(
            gate_builds(),
            (3, 2),
            "read: backup, get, read-back; write: pre-flight, set"
        );
        assert_eq!(s.identity, tc1a());
        assert_eq!(
            s.old,
            vec![
                ("volume".to_string(), json!(5)),
                ("squelch".to_string(), json!(2))
            ]
        );
        assert_eq!(
            s.read_back,
            vec![
                ("volume".to_string(), json!(7)),
                ("squelch".to_string(), json!(3))
            ]
        );
        assert_eq!(values(&b), ["7", "3", "1"]);
        assert_eq!(b.opens().len(), 4);
        assert!(b.clock().0.get() < BIG_DELAY, "no reconnect delay");
        // every set frame came on the third line and was admitted by a live write entry
        let sent = b.sent();
        let writes: Vec<&str> = sent
            .iter()
            .filter(|f| f.path == GatePath::Write)
            .map(|f| f.entry.as_str())
            .collect();
        assert_eq!(writes, ["wr_volume", "wr_squelch"]);
        assert!(b
            .received()
            .iter()
            .all(|&(line, path)| (path == GatePath::Write) == (line == 3)));
        // the backup and its sidecar, and the live record
        assert_eq!(s.sha256, sha256_hex(&held()));
        assert_eq!(fs::read(&s.backup).unwrap(), held());
        assert!(s.sidecar.is_file());
        let name = s.record.file_name().unwrap().to_string_lossy().into_owned();
        assert!(name.starts_with(&format!("{}-live-", TcGate::ID)), "{name}");
        let text = fs::read_to_string(&s.record).unwrap();
        assert!(name.contains(&sha256_hex(text.as_bytes())));
        let record: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(record["pack"], json!(TcGate::ID));
        assert_eq!(record["model"], json!(tc1a().model));
        assert_eq!(record["firmware"], json!(tc1a().firmware));
        assert_eq!(record["backup_sha256"], json!(s.sha256));
        assert_eq!(record["old"], json!([["volume", 5], ["squelch", 2]]));
        assert_eq!(record["new"], json!([["volume", 7], ["squelch", 3]]));
        assert_eq!(files(&d).len(), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn two_equal_live_sets_keep_one_record() {
        let d = dir("twice");
        let pairs = [("backlight", json!("high"))];
        let first = done(set_on(&radio(), live_options(&d), &pairs).unwrap());
        let second = done(set_on(&radio(), live_options(&d), &pairs).unwrap());
        assert_eq!(first.record, second.record);
        assert_eq!(files(&d).len(), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_backup_of_another_radio_ends_the_set_before_any_live_session() {
        let d = dir("identity");
        let cases = [
            (
                FakeRadio::new(held()).with_model("TC1B"),
                tc1a(),
                "model-mismatch",
            ),
            (
                FakeRadio::new(held()).with_firmware("1.00"),
                tc1a(),
                "firmware-mismatch",
            ),
            (
                FakeRadio::new(held()).with_model("TC9Z"),
                tc1a(),
                "backup-unknown",
            ),
            (
                FakeRadio::new(image("TC1B", "1.10", SIZE_B)),
                TcGate::identity(&image("TC1B", "1.10", SIZE_B)).unwrap(),
                "size-mismatch",
            ),
        ];
        for (radio, want, code) in cases {
            let b = Bench::new(radio);
            let mut opener = b.clone();
            let e = Driver::<TcGate>::new(live_options(&d))
                .live_set(&want, &[("volume", json!(7))], &mut opener, &mut b.clock())
                .unwrap_err();
            assert_eq!(e.code(), code, "{e}");
            assert_eq!(b.opens().len(), 1, "{code}");
            assert_eq!(b.write_frames(), 0);
            assert_eq!(b.radio.borrow().live_value("volume"), Some("5"));
        }
        assert!(files(&d).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_different_backup_file_of_the_same_name_ends_the_set_before_any_set_frame() {
        let d = dir("exists");
        let stem = format!("{}-{}", TcGate::ID, sha256_hex(&held()));
        fs::write(d.join(format!("{stem}.img")), b"other").unwrap();
        let b = radio();
        let e = set_on(&b, live_options(&d), &[("volume", json!(7))]).unwrap_err();
        assert_eq!(e.code(), "backup-exists-different", "{e}");
        assert_eq!(b.opens().len(), 1);
        assert_eq!(b.write_frames(), 0);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_failed_old_values_get_ends_the_set_before_the_record_and_any_set_frame() {
        let d = dir("old-nak");
        let b = Bench::new(FakeRadio::new(held()).nak_get("volume"));
        let e = set_on(&b, live_options(&d), &[("volume", json!(7))]).unwrap_err();
        assert!(
            matches!(
                &e,
                DriverError::MachineFailed {
                    session: "live-get",
                    ..
                }
            ),
            "{e:?}"
        );
        assert_eq!(b.opens().len(), 2);
        assert_eq!(b.write_frames(), 0);
        assert!(!files(&d).iter().any(|f| f.contains("-live-")));
        assert_eq!(files(&d).len(), 2);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_disconnect_in_the_set_session_ends_it_without_a_reopen() {
        let d = dir("drop");
        let b = Bench::new(FakeRadio::new(held()).drop_at(DropAt::LiveSet(2), None));
        let pairs = [
            ("volume", json!(7)),
            ("squelch", json!(3)),
            ("backlight", json!("high")),
        ];
        let e = set_on(&b, live_options(&d), &pairs).unwrap_err();
        assert_eq!(e.code(), "write-disconnected", "{e}");
        assert_eq!(b.opens().len(), 3);
        let sent = b.sent();
        assert_eq!(sent.last().map(|f| f.entry.as_str()), Some("wr_squelch"));
        assert_eq!(b.write_frames(), 2);
        assert_eq!(b.radio.borrow().live_value("volume"), Some("7"));
        assert!(files(&d).iter().any(|f| f.contains("-live-")));
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_refused_set_answer_is_machine_failed_naming_the_item() {
        let d = dir("set-nak");
        let b = Bench::new(FakeRadio::new(held()).nak_set("squelch"));
        let e = set_on(
            &b,
            live_options(&d),
            &[("volume", json!(7)), ("squelch", json!(3))],
        )
        .unwrap_err();
        assert!(
            matches!(&e, DriverError::MachineFailed { session: "live-set", failure } if failure.key.as_deref() == Some("squelch")),
            "{e:?}"
        );
        assert_eq!(b.opens().len(), 3);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_set_the_radio_did_not_apply_is_a_read_back_mismatch() {
        let d = dir("unapplied");
        let b = Bench::new(FakeRadio::new(held()).ack_set_without_apply("squelch"));
        let e = set_on(
            &b,
            live_options(&d),
            &[("volume", json!(7)), ("squelch", json!(3))],
        )
        .unwrap_err();
        assert_eq!(e.code(), "live-readback-mismatch");
        assert!(
            matches!(&e, DriverError::LiveReadbackMismatch { key, expected, read } if key == "squelch" && *expected == json!(3) && *read == json!(2)),
            "{e:?}"
        );
        assert_eq!(b.opens().len(), 4);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_different_live_record_of_the_same_name_is_never_overwritten() {
        let pairs = [("volume", json!(9))];
        let first = dir("record-a");
        let name = done(set_on(&radio(), live_options(&first), &pairs).unwrap())
            .record
            .file_name()
            .unwrap()
            .to_owned();
        let d = dir("record-b");
        fs::write(d.join(&name), b"other").unwrap();
        let b = radio();
        let e = set_on(&b, live_options(&d), &pairs).unwrap_err();
        assert_eq!(e.code(), "backup-exists-different", "{e}");
        assert_eq!(fs::read(d.join(&name)).unwrap(), b"other");
        assert_eq!(b.opens().len(), 2, "no set line is opened");
        assert_eq!(b.write_frames(), 0);
        assert_eq!(values(&b), ["5", "2", "1"]);
        fs::remove_dir_all(&first).unwrap();
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_read_back_line_that_does_not_open_ends_the_set_without_another_attempt() {
        let d = dir("read-back-open");
        let b = radio().knobs(|k| k.fail_opens = vec![4]);
        let e = set_on(&b, live_options(&d), &[("volume", json!(7))]).unwrap_err();
        assert_eq!(e.code(), "io", "{e}");
        assert_eq!(b.opens().len(), 4);
        assert_eq!(b.radio.borrow().live_value("volume"), Some("7"));
        let e = get_with(
            &Driver::<TcGate>::fns(),
            &radio().knobs(|k| k.fail_opens = vec![1]),
            &["volume"],
        )
        .unwrap_err();
        assert_eq!(e.code(), "io", "{e}");
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_get_outcome_of_other_keys_or_kind_is_a_pack_error() {
        fn image_reader(
            identity: &Identity,
            _: &[&str],
        ) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError> {
            TcGate::read_machine(identity)
        }
        let mut pack = Driver::<TcGate>::fns();
        pack.live_get = image_reader;
        let e = get_with(&pack, &radio(), &["volume"]).unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        assert!(e.to_string().contains("in order"), "{e}");
    }
}

/// An identify (ADR 0023) runs only the identify machine behind the empty-session read gate: a table whose write
/// factory, image policy, live factories, read factory and path gate all panic still identifies the radio, nothing
/// reaches the write path, and a directory next to it stays empty.
#[test]
fn an_identify_calls_no_write_policy_live_or_path_gate_function() {
    let mut pack = Driver::<TcGate>::fns();
    pack.write = |_, _, _| panic!("write factory");
    pack.approve = |_, _| panic!("image policy");
    pack.live_get = |_, _| panic!("live get factory");
    pack.live_set = |_, _| panic!("live set factory");
    pack.read = |_| panic!("read factory");
    pack.gate = |_, _, _| panic!("path gate");
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-identify-unit-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let b = bench(None);
    let mut opener = b.clone();
    let identity = super::identify::identify(
        &pack,
        &mut super::link::Streams(&mut opener),
        &mut b.clock(),
    )
    .unwrap();
    assert_eq!(identity.model, "TC1A");
    assert_eq!(identity.firmware, "");
    assert_eq!(b.opens().len(), 1);
    assert!(b.sent().iter().all(|s| s.path == GatePath::Read));
    assert_eq!(b.write_frames(), 0);
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    fs::remove_dir_all(&dir).unwrap();
}

/// A packet identify checks the pack's id first, before its USB settings and before anything is opened.
#[test]
fn a_packet_identify_with_an_invalid_pack_id_opens_nothing() {
    let mut pack = Driver::<TcGate>::fns();
    pack.id = "../x";
    let mut opener = crate::FakePacketOpener::new(vec![]);
    let e =
        super::identify::identify_packets(&pack, &mut opener, &mut crate::SystemClock).unwrap_err();
    assert_eq!(e.code(), "pack");
    assert!(e.to_string().contains("../x"), "{e}");
}

/// The minimum rule: nothing is refused without a minimum; a known firmware below it is refused and named; a firmware
/// that is not known is refused only where the caller asks (a write image), named `unknown` when empty and as given
/// otherwise; a firmware at or above the minimum passes.
#[test]
fn the_minimum_rule_refuses_a_known_firmware_below_it_and_an_unknown_one_only_on_request() {
    use super::rules::check_minimum;
    let min = || Some("0.90".to_string());
    check_minimum(None, "0.10", true).unwrap();
    check_minimum(None, "", true).unwrap();
    check_minimum(min(), "0.90", true).unwrap();
    check_minimum(min(), "10.0", true).unwrap();
    check_minimum(min(), "", false).unwrap();
    check_minimum(min(), "x.y", false).unwrap();
    let named = |firmware: &str, unknown: bool| match check_minimum(min(), firmware, unknown) {
        Err(DriverError::FirmwareBelowMinimum { firmware, minimum }) => {
            assert_eq!(minimum, "0.90");
            firmware
        }
        other => panic!("expected firmware-below-minimum, got {other:?}"),
    };
    assert_eq!(named("0.5", false), "0.5");
    assert_eq!(named("0.89.9", true), "0.89.9");
    assert_eq!(named("", true), "unknown");
    assert_eq!(named("  ", true), "unknown");
    assert_eq!(named("x.y", true), "x.y");
}

/// The backup rule with the minimum: an unknown backup stays `backup-unknown`, a backup below the minimum is refused
/// before the model and firmware comparison, and one at or above it is compared as before.
#[test]
fn the_backup_rule_checks_the_minimum_before_the_identity_comparison() {
    use super::rules::check_backup;
    use rigpack_proto::Identity;
    let id = |model: &str, firmware: &str| Identity {
        model: model.into(),
        firmware: firmware.into(),
        size: 10,
    };
    let min = || Some("0.90".to_string());
    let image = id("TC1A", "1.01");
    let code = |r: Result<(), DriverError>| r.unwrap_err().code();
    assert_eq!(
        code(check_backup(min(), &image, None, 10)),
        "backup-unknown"
    );
    assert_eq!(
        code(check_backup(min(), &image, Some(id("TC1B", "0.50")), 10)),
        "firmware-below-minimum"
    );
    assert_eq!(
        code(check_backup(min(), &image, Some(id("TC1A", "1.00")), 10)),
        "firmware-mismatch"
    );
    assert_eq!(
        code(check_backup(None, &image, Some(id("TC1A", "0.50")), 10)),
        "firmware-mismatch"
    );
    check_backup(min(), &image, Some(image.clone()), 10).unwrap();
    // The identity comparison on its own still names a missing backup `backup-unknown`.
    assert_eq!(
        code(super::rules::check_identity(&image, None, 10)),
        "backup-unknown"
    );
}

/// A pack without a minimum refuses no firmware: the identify, the read and the dry-run write of a firmware that
/// toyclone's minimum would refuse go on as before.
#[test]
fn a_pack_without_a_minimum_refuses_no_firmware() {
    let mut pack = Driver::<TcGate>::fns();
    pack.minimum = || None;
    // R10.17: a protocol text without a minimum, as the hook says
    let pack = super::declared_tests::matching(pack, &[super::declared_tests::tc("TC1A")]);
    let low = crate::tests::bench::image("TC1A", "0.50", crate::tests::bench::SIZE_A);
    let core = super::step::Core::new(super::flow::write(
        pack,
        DriverOptions::default(),
        low.clone(),
        None,
    ));
    let b = Bench::new(FakeRadio::new(low.clone()));
    let report = super::session::pump(
        core,
        &mut super::session::StreamLines(&mut super::link::Streams(&mut b.clone())),
        &mut b.clock(),
    )
    .unwrap();
    assert!(matches!(report, Report::DryRun(_)), "{report:?}");
    // the generation 2 identity answer names the firmware
    let b = Bench::new(FakeRadio::new(low).as_generation_2());
    let identity = super::identify::identify(
        &pack,
        &mut super::link::Streams(&mut b.clone()),
        &mut b.clock(),
    );
    assert_eq!(identity.unwrap().firmware, "0.50");
}

/// The native pump answers the folder step with a probe file (SPEC R10.11): a folder that is missing or accepts no
/// file ends every run that stores a backup with `backup-dir-missing`, before any line opens and before any frame.
mod folder {
    use std::fs;
    use std::path::{Path, PathBuf};

    use rigpack_pack_toyclone::fake_radio::FakeRadio;
    use rigpack_pack_toyclone::gate::TcGate;
    #[cfg(unix)]
    use rigpack_proto::DriverPack;
    #[cfg(unix)]
    use serde_json::json;

    use super::super::backup::{probe_dir, probe_named, PROBE_ATTEMPTS};
    use crate::tests::bench::{edited, held, Bench};
    #[cfg(unix)]
    use crate::DriverError;
    use crate::{Driver, DriverOptions};

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "rigpack-driver-folder-unit-{}-{name}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn entries(d: &Path) -> Vec<String> {
        let mut v: Vec<String> = fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    fn live(d: &Path) -> DriverOptions {
        DriverOptions {
            live: true,
            backup_dir: Some(d.to_path_buf()),
            ..DriverOptions::default()
        }
    }

    fn radio() -> Bench {
        Bench::new(FakeRadio::new(held()))
    }

    /// Make `d` read-only. `None` when the process can still write in it (a privileged user), so the test has
    /// nothing to prove there.
    #[cfg(unix)]
    fn read_only(d: &Path) -> Option<()> {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(d, fs::Permissions::from_mode(0o555)).unwrap();
        if fs::write(d.join("x"), b"").is_ok() {
            let _ = fs::remove_file(d.join("x"));
            return None;
        }
        Some(())
    }

    #[cfg(unix)]
    fn cleanup(d: &Path) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(d, fs::Permissions::from_mode(0o755)).unwrap();
        fs::remove_dir_all(d).unwrap();
    }

    #[cfg(unix)]
    fn refused(e: &DriverError, b: &Bench) {
        assert_eq!(e.code(), "backup-dir-missing", "{e}");
        assert!(b.opens().is_empty(), "no line opens");
        assert!(b.sent().is_empty(), "no frame is sent");
    }

    #[test]
    fn the_probe_accepts_a_writable_folder_and_leaves_nothing_behind() {
        let d = dir("ok");
        for _ in 0..3 {
            probe_dir(&d).unwrap();
        }
        assert!(entries(&d).is_empty());
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_probe_refuses_a_missing_folder_and_a_file() {
        let d = dir("not-a-folder");
        let file = d.join("a-file");
        fs::write(&file, b"x").unwrap();
        assert!(probe_dir(&d.join("nowhere")).is_err());
        assert!(probe_dir(&file).is_err());
        assert!(!d.join("nowhere").exists());
        assert_eq!(entries(&d), ["a-file"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn the_probe_refuses_a_read_only_folder_and_leaves_nothing_behind() {
        let d = dir("ro-probe");
        if read_only(&d).is_some() {
            assert!(probe_dir(&d).is_err());
            assert!(entries(&d).is_empty());
        }
        cleanup(&d);
    }

    #[test]
    fn the_probe_never_touches_a_file_it_did_not_create() {
        // taken probe names, as an earlier process with an equal pid could leave them
        let d = dir("stale");
        for n in 0..3 {
            fs::write(d.join(format!(".p-{n}")), b"stale").unwrap();
        }
        let mut n = 0;
        probe_named(&d, &mut || {
            n += 1;
            format!(".p-{}", n - 1)
        })
        .unwrap();
        assert_eq!(n, 4, "three taken names are skipped");
        assert_eq!(entries(&d), [".p-0", ".p-1", ".p-2"]);
        // a folder whose names are all taken is refused, and the taken file is kept
        let mut tries = 0;
        let e = probe_named(&d, &mut || {
            tries += 1;
            ".p-0".to_string()
        })
        .unwrap_err();
        assert_eq!(e.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(tries, PROBE_ATTEMPTS + 1);
        assert_eq!(fs::read(d.join(".p-0")).unwrap(), b"stale");
        assert_eq!(entries(&d), [".p-0", ".p-1", ".p-2"]);
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_probe_file_name_is_never_a_backup_name() {
        // a stored backup is `<pack id>-<sha256>.img` or `.json`; a pack id never starts with a dot
        let d = dir("name");
        let probe = d.join("not-a-folder");
        assert!(probe_dir(&probe).is_err());
        assert!(probe_dir(&d).is_ok());
        assert!(entries(&d)
            .iter()
            .all(|n| !n.ends_with(".img") && !n.ends_with(".json")));
        fs::remove_dir_all(&d).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_live_write_to_a_read_only_folder_ends_before_any_open_or_frame() {
        let b = radio();
        let d = dir("ro-write");
        if read_only(&d).is_some() {
            let mut opener = b.clone();
            let e = Driver::<TcGate>::new(live(&d))
                .write(edited(), &mut opener, &mut b.clock())
                .unwrap_err();
            refused(&e, &b);
            assert!(entries(&d).is_empty());
        }
        cleanup(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_live_set_to_a_read_only_folder_ends_before_any_open_or_frame() {
        let b = radio();
        let d = dir("ro-set");
        if read_only(&d).is_some() {
            let identity = TcGate::identity(&held()).unwrap();
            let mut opener = b.clone();
            let e = Driver::<TcGate>::new(live(&d))
                .live_set(
                    &identity,
                    &[("volume", json!(7))],
                    &mut opener,
                    &mut b.clock(),
                )
                .unwrap_err();
            refused(&e, &b);
            assert!(entries(&d).is_empty());
        }
        cleanup(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_live_restore_to_a_read_only_folder_ends_before_any_open_or_frame() {
        use super::super::restore_tests::{backup_c, bench, declared_pack, items};
        let b = bench(|r| r);
        let d = dir("ro-restore");
        if read_only(&d).is_some() {
            let mut opener = b.clone();
            let mut never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            let e = super::super::restore::run(
                &declared_pack(),
                &live(&d),
                false,
                &backup_c(),
                &items(),
                &mut opener,
                &mut b.clock(),
                &mut never,
            )
            .unwrap_err();
            assert_eq!(e.step.map(crate::error::RestoreStep::name), Some("write"));
            refused(&e.error, &b);
            assert!(entries(&d).is_empty());
        }
        cleanup(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_read_to_a_read_only_folder_ends_before_any_open_or_frame() {
        let b = radio();
        let d = dir("ro-read");
        if read_only(&d).is_some() {
            let identity = TcGate::identity(&held()).unwrap();
            let mut opener = b.clone();
            let options = DriverOptions {
                backup_dir: Some(d.clone()),
                ..DriverOptions::default()
            };
            let e = Driver::<TcGate>::new(options)
                .read(&identity, &mut opener, &mut b.clock())
                .unwrap_err();
            refused(&e, &b);
            assert!(entries(&d).is_empty());
        }
        cleanup(&d);
    }

    #[test]
    fn a_live_write_to_a_writable_folder_leaves_no_probe_file() {
        let b = radio();
        let d = dir("rw-write");
        let mut opener = b.clone();
        Driver::<TcGate>::new(live(&d))
            .write(edited(), &mut opener, &mut b.clock())
            .unwrap();
        let names = entries(&d);
        assert!(!names.is_empty(), "the backup is stored");
        assert!(
            names.iter().all(|n| !n.starts_with(".rigpack-probe")),
            "{names:?}"
        );
        fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_dry_run_without_a_folder_opens_nothing_and_succeeds() {
        let b = radio();
        let mut opener = b.clone();
        Driver::<TcGate>::new(DriverOptions::default())
            .write(edited(), &mut opener, &mut b.clock())
            .unwrap();
        assert!(b.opens().is_empty());
        assert!(b.sent().is_empty());
    }
}

/// A rebuilt read gate keeps the inputs of its session (R10.22, ADR 0055): a reported bound only lowers the bound.
mod rebuilt_read_gate {
    use rigpack_pack_toyclone::proto::{TcHooks, IMAGE_LENGTH};
    use rigpack_pack_toypacket::proto::{cmd, message, mode};
    use rigpack_pack_toypacket::TpGate;
    use rigpack_proto::{
        Action, ApprovedImage, BlockHooks, DriverPack, GatePack, GatePath, Identity, Machine,
        ProtoError, Refinement, Resolver, Session,
    };
    use rigpack_spec::Region;

    use super::super::{
        marked_gate_of, read_gate_with, side_read_tests, subscription_gate_of, GateFn,
    };
    use super::TcGate;
    use crate::Driver;

    fn admits(gate: &GateFn, frame: &[u8]) -> bool {
        gate.actions(vec![Action::Send(frame.to_vec())]).is_ok()
    }

    /// `gate` rebuilt with `narrowed`.
    fn rebuilt(
        gate: &GateFn,
        narrowed: &[(&'static str, u64)],
        secret: Option<&rigpack_proto::SecretValue>,
    ) -> GateFn {
        gate.narrowed(narrowed, secret)
            .expect("a read gate of the kit knows its inputs")
            .unwrap()
    }

    fn tc_block(address: u32) -> Vec<u8> {
        TcHooks.read_request(&rigpack_proto::Block {
            address,
            length: 32,
        })
    }

    /// The target-only status request of the toyclone protocol and its read-only diagnostics opt-in request.
    const STATUS: &[u8] = b"TCSTAT?\r\n";
    const DIAGNOSTICS: &[u8] = b"TCDIAG?\r\n";
    const DIAGNOSTICS_OPT_IN: &str = "tc_diagnostics";

    #[test]
    fn the_rebuild_keeps_the_target_and_the_opt_ins_and_lowers_only_the_bound() {
        let identity = side_read_tests::tc1a();
        let narrowed = [(IMAGE_LENGTH, 64)];
        let fns = Driver::<TcGate>::fns();
        let plain = (fns.gate)(GatePath::Read, &identity, &[]).unwrap();
        let opt_in = (fns.opt_in_gate)(&identity, DIAGNOSTICS_OPT_IN).unwrap();
        for (gate, diagnostics) in [(plain, false), (opt_in, true)] {
            let after = rebuilt(&gate, &narrowed, None);
            for g in [&gate, &after] {
                // the target of the session
                assert!(admits(g, STATUS));
                // the extra read-only opt-in, only where the session has it
                assert_eq!(admits(g, DIAGNOSTICS), diagnostics);
                // refused before the report, refused after it
                assert!(!admits(g, b"TCWRITE?\r\n"));
                assert!(admits(g, &tc_block(0)));
            }
            assert!(admits(&gate, &tc_block(64)));
            assert!(!admits(&after, &tc_block(64)));
        }
    }

    #[test]
    fn a_rebuild_with_a_larger_value_keeps_the_bound() {
        let identity = side_read_tests::tc1a();
        let gate = (Driver::<TcGate>::fns().gate)(GatePath::Read, &identity, &[(IMAGE_LENGTH, 64)])
            .unwrap();
        let after = rebuilt(&gate, &[(IMAGE_LENGTH, 64)], None);
        assert!(!admits(&after, &tc_block(64)));
        let direct =
            read_gate_with::<TcGate>(&identity, None, &[(IMAGE_LENGTH, 100_000)], false, None)
                .unwrap();
        assert!(admits(&direct, &tc_block(64)));
    }

    // ---------------------------------------------- the subscription and the secret marker (toypacket)

    /// toypacket behind the made-up extended protocol of the subscription tests (its read-only opt-in `tp_subs`
    /// admits the made-up subscribe frame).
    struct TpSubsGate;

    /// The made-up subscribe frame of that protocol.
    const SUBSCRIBE: &[u8] = &[0x71];

    impl GatePack for TpSubsGate {
        const ID: &'static str = TpGate::ID;
        const PROTOCOL: &'static str = include_str!("subscription_tests.json");
        const REFINEMENTS: &'static [Refinement] = TpGate::REFINEMENTS;
        const RESOLVERS: &'static [Resolver] = TpGate::RESOLVERS;
    }

    impl DriverPack for TpSubsGate {
        fn identity(image: &[u8]) -> Option<Identity> {
            TpGate::identity(image)
        }
        fn model_access(model: &str) -> rigpack_proto::ModelAccess {
            TpGate::model_access(model)
        }
        fn spec() -> &'static rigpack_spec::Spec {
            <TpGate as DriverPack>::spec()
        }
        fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
            TpGate::read_machine(identity)
        }
        fn write_machine(
            identity: &Identity,
            image: ApprovedImage,
        ) -> Result<Box<dyn Machine>, ProtoError> {
            TpGate::write_machine(identity, image)
        }
        fn session(identity: &Identity) -> Session<'_> {
            TpGate::session(identity)
        }
        fn regions(identity: &Identity) -> &'static [Region] {
            TpGate::regions(identity)
        }
    }

    fn tp_block(address: u16) -> Vec<u8> {
        message(cmd::READ, mode::NORMAL, address, 32, &[])
    }

    fn tp_write() -> Vec<u8> {
        message(cmd::WRITE, mode::NORMAL, 0, 16, &[0; 16])
    }

    #[test]
    fn the_rebuild_keeps_the_subscription_opt_in() {
        use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
        let identity = side_read_tests::tp_id();
        let narrowed = [(IMAGE_LENGTH, 64)];
        let subscribing = subscription_gate_of::<TpSubsGate>(&identity, None).unwrap();
        let plain = read_gate_with::<TpSubsGate>(&identity, None, &[], false, None).unwrap();
        for (gate, subscribed) in [(subscribing, true), (plain, false)] {
            let after = rebuilt(&gate, &narrowed, None);
            for g in [&gate, &after] {
                assert_eq!(admits(g, SUBSCRIBE), subscribed);
                assert!(!admits(g, &tp_write()));
                assert!(admits(g, &tp_block(0)));
            }
            assert!(admits(&gate, &tp_block(64)));
            assert!(!admits(&after, &tp_block(64)));
        }
    }

    #[test]
    fn the_rebuild_of_a_marked_gate_keeps_its_subscription_and_lowers_only_the_bound() {
        use rigpack_pack_toypacket::proto::IMAGE_LENGTH;
        let identity = side_read_tests::tp_id();
        let secret = rigpack_proto::SecretValue::new("ok");
        let narrowed = [(IMAGE_LENGTH, 64)];
        let marked =
            marked_gate_of::<TpSubsGate>(GatePath::Read, &identity, None, &[], true, &secret)
                .unwrap();
        let after = rebuilt(&marked, &narrowed, Some(&secret));
        for g in [&marked, &after] {
            assert!(admits(g, SUBSCRIBE));
            assert!(!admits(g, &tp_write()));
        }
        assert!(admits(&marked, &tp_block(64)));
        assert!(!admits(&after, &tp_block(64)));
    }
}
