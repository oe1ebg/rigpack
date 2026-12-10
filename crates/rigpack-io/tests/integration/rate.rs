//! The serial rate search and the rate change inside a session (SPEC G3, R10; schema 0.3.2) against the recorded
//! driver scenarios of `conformance/toyclone/driver/`: `rate_search_found` and `rate_search_none` (one transcript per
//! line the search opens) and `rate_change` (backup, write and read-back, each changing the line rate after the
//! ident). The misbehaving pack doubles (`src/tests/doubles.rs`) end the search or the session before their frame is sent,
//! and a `Configure` with a rate the pack does not declare ends the session before anything of its batch is sent or
//! applied (`configure-rate`).

use std::fs;

use serde_json::{json, Value};

use rigpack_io::{
    Control, Delivery, Driver, DriverError, DriverOptions, FakeOpener, RateFound, Report,
    Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_proto::{DriverPack, GatePath, Reason};

use super::doubles::{
    TcOddRate, TcProbeConfigure, TcProbeWrite, TcRateChange, TcUndeclaredRate, ODD_RATE,
};
use super::driver::{all_scenarios, path_of, Counted};
use super::root;

const DELIVERIES: [Delivery; 3] = [Delivery::AsRecorded, Delivery::ByByte, Delivery::Chunks(7)];

/// The transcripts of a scenario, in order, and the metadata of its first one.
fn scenario(name: &str) -> (Vec<Transcript>, Value) {
    let files = all_scenarios().remove(name).unwrap();
    let meta = files[0].1["driver"].clone();
    let transcripts = files
        .iter()
        .map(|(_, d)| Transcript::from_json(d).unwrap())
        .collect();
    (transcripts, meta)
}

fn options(dir: Option<std::path::PathBuf>) -> DriverOptions {
    DriverOptions {
        live: dir.is_some(),
        backup_dir: dir,
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        ..DriverOptions::default()
    }
}

fn search<P: DriverPack + 'static>(
    opener: &mut FakeOpener,
) -> (Result<RateFound, DriverError>, Millis) {
    let mut clock = Counted(0);
    let r = Driver::<P>::new(options(None)).search_rate(opener, &mut clock);
    (r, clock.0)
}

type Millis = rigpack_proto::Millis;

/// The line rates applied on each opened line, in order.
fn rates(opener: &FakeOpener) -> Vec<Vec<u32>> {
    opener
        .links()
        .iter()
        .map(|l| {
            l.borrow()
                .applied()
                .iter()
                .filter_map(|c| match c {
                    Control::Line(s) => Some(s.rate),
                    _ => None,
                })
                .collect()
        })
        .collect()
}

/// Every frame sent on every line: path, entry.
fn frames(opener: &FakeOpener) -> Vec<(GatePath, String)> {
    opener
        .links()
        .iter()
        .flat_map(|l| {
            l.borrow()
                .sent()
                .iter()
                .map(|f| (f.path, f.entry.clone()))
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn the_rate_search_finds_the_third_candidate_in_every_delivery_mode() {
    let (transcripts, meta) = scenario("rate_search_found");
    assert_eq!(
        (meta["expect"].as_str(), meta["rate_found"].as_u64()),
        (Some("ok"), Some(12500))
    );
    for delivery in DELIVERIES {
        let mut opener = FakeOpener::new(transcripts.clone()).with_delivery(delivery);
        let (r, slept) = search::<TcGate>(&mut opener);
        assert_eq!(
            r.unwrap(),
            RateFound {
                rate: 12500,
                candidate: 3,
                attempt: 1
            },
            "{delivery:?}"
        );
        assert_eq!(opener.attempts(), 3);
        assert_eq!(rates(&opener), [[19200], [25000], [12500]]);
        let sent: Vec<usize> = opener
            .links()
            .iter()
            .map(|l| l.borrow().sent().len())
            .collect();
        assert_eq!(sent, [2, 2, 1], "two probes on each silent candidate");
        assert_eq!(slept, 200, "one pause of 100 ms on each silent candidate");
        for l in opener.links() {
            assert_eq!(l.borrow().unconsumed_sends(), 0);
        }
        // only read-path frames, each admitted by a read_allowlist entry (the ident)
        assert!(frames(&opener)
            .iter()
            .all(|(path, entry)| *path == GatePath::Read && entry == "rd_ident"));
    }
}

#[test]
fn a_rate_search_without_an_answer_names_the_candidates_and_the_attempts() {
    let (transcripts, meta) = scenario("rate_search_none");
    assert_eq!(meta["expect"], "rate-not-found");
    for delivery in DELIVERIES {
        let mut opener = FakeOpener::new(transcripts.clone()).with_delivery(delivery);
        let (r, slept) = search::<TcGate>(&mut opener);
        let e = r.unwrap_err();
        assert_eq!(e.code(), "rate-not-found");
        assert!(
            matches!(&e, DriverError::RateNotFound { rates, attempts: 2 } if rates == &[19200, 25000, 12500]),
            "{e}"
        );
        assert!(e.to_string().contains("[19200, 25000, 12500]"), "{e}");
        assert_eq!(opener.attempts(), 3);
        assert_eq!(frames(&opener).len(), 6);
        assert!(frames(&opener)
            .iter()
            .all(|(p, e)| *p == GatePath::Read && e == "rd_ident"));
        assert_eq!(slept, 300);
    }
}

#[test]
fn a_probe_that_sends_a_write_set_frame_is_refused_and_no_further_line_is_opened() {
    let (transcripts, _) = scenario("rate_search_found");
    let mut opener = FakeOpener::new(transcripts);
    let (r, _) = search::<TcProbeWrite>(&mut opener);
    let e = r.unwrap_err();
    assert!(
        matches!(
            e,
            DriverError::GateRefused {
                path: GatePath::Read,
                ..
            }
        ),
        "{e}"
    );
    assert_eq!(opener.attempts(), 1);
    assert!(
        frames(&opener).is_empty(),
        "the refused frame never reached the line"
    );
}

#[test]
fn a_probe_configure_ends_the_search_before_its_batch() {
    let (transcripts, _) = scenario("rate_search_found");
    let mut opener = FakeOpener::new(transcripts);
    let (r, _) = search::<TcProbeConfigure>(&mut opener);
    assert_eq!(r.unwrap_err().code(), "probe-configure");
    assert_eq!(opener.attempts(), 1);
    assert!(frames(&opener).is_empty());
    assert_eq!(
        rates(&opener),
        [[19200]],
        "only the search's own line setting"
    );
}

#[test]
fn a_disconnect_during_a_probe_ends_the_search() {
    let gone = Transcript::from_json(&json!({
        "schema_version": "1.0.0",
        "events": [{"send": "54433f0d0a"}, {"disconnect": true}]
    }))
    .unwrap();
    let (more, _) = scenario("rate_search_found");
    let mut opener = FakeOpener::new(std::iter::once(gone).chain(more).collect());
    let (r, _) = search::<TcGate>(&mut opener);
    match r.unwrap_err() {
        DriverError::MachineFailed { session, failure } => {
            assert_eq!((session, failure.reason), ("probe", Reason::Disconnected));
        }
        e => panic!("{e}"),
    }
    assert_eq!(opener.attempts(), 1, "no other candidate is opened");
}

#[test]
fn a_pack_without_a_rate_search_never_opens_a_line() {
    let mut opener = FakeOpener::new(Vec::new());
    let (r, _) = search::<TpGate>(&mut opener);
    assert_eq!(r.unwrap_err().code(), "pack");
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_live_write_with_a_rate_change_in_each_session_replays_the_scenario() {
    let (transcripts, meta) = scenario("rate_change");
    assert_eq!(meta["expect"], "ok");
    let image = fs::read(root().join(meta["image"].as_str().unwrap())).unwrap();
    let files = all_scenarios().remove("rate_change").unwrap();
    for delivery in DELIVERIES {
        let dir = std::env::temp_dir().join(format!("rigpack-rate-it-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut opener = FakeOpener::new(transcripts.clone()).with_delivery(delivery);
        let r = Driver::<TcRateChange>::new(options(Some(dir.clone()))).write(
            image.clone(),
            &mut opener,
            &mut Counted(0),
        );
        assert!(matches!(r, Ok(Report::Written(_))), "{delivery:?}: {r:?}");
        assert_eq!(opener.attempts(), 3);
        assert_eq!(
            rates(&opener),
            [[19200, 25000], [19200, 25000], [19200, 25000]]
        );
        for (link, (_, doc)) in opener.links().iter().zip(&files) {
            let fake = link.borrow();
            assert_eq!(fake.unconsumed_sends(), 0);
            assert!(fake.sent().iter().all(|f| f.path == path_of(doc)));
            assert_eq!(fake.sent()[1].entry, "rd_rate_change");
        }
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_request_for_an_undeclared_rate_is_refused_and_sends_nothing_of_its_batch() {
    let (transcripts, meta) = scenario("rate_change");
    let image = fs::read(root().join(meta["image"].as_str().unwrap())).unwrap();
    let dir = std::env::temp_dir().join(format!("rigpack-rate-odd-it-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let mut opener = FakeOpener::new(transcripts);
    let r = Driver::<TcOddRate>::new(options(Some(dir.clone()))).write(
        image,
        &mut opener,
        &mut Counted(0),
    );
    let e = r.unwrap_err();
    assert!(
        matches!(
            e,
            DriverError::GateRefused {
                path: GatePath::Read,
                ..
            }
        ),
        "{e}"
    );
    assert_eq!(opener.attempts(), 1);
    assert_eq!(frames(&opener), [(GatePath::Read, "rd_ident".to_string())]);
    assert_eq!(
        rates(&opener),
        [[19200]],
        "no line setting after the opening one"
    );
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_configure_with_an_undeclared_rate_after_an_admitted_request_ends_with_configure_rate() {
    let (transcripts, meta) = scenario("rate_change");
    let image = fs::read(root().join(meta["image"].as_str().unwrap())).unwrap();
    for delivery in DELIVERIES {
        let dir =
            std::env::temp_dir().join(format!("rigpack-rate-undeclared-it-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let mut opener = FakeOpener::new(transcripts.clone()).with_delivery(delivery);
        let r = Driver::<TcUndeclaredRate>::new(options(Some(dir.clone()))).write(
            image.clone(),
            &mut opener,
            &mut Counted(0),
        );
        let e = r.unwrap_err();
        assert_eq!(e.code(), "configure-rate", "{delivery:?}: {e}");
        match &e {
            DriverError::UndeclaredRate { rate, declared } => {
                assert_eq!(*rate, ODD_RATE);
                assert_eq!(declared, &[12500, 19200, 25000]);
            }
            other => panic!("{other}"),
        }
        assert_eq!(opener.attempts(), 1, "the backup session ended");
        // the admitted request was sent; nothing of the batch of the Configure (the first block read) was
        assert_eq!(
            frames(&opener),
            [
                (GatePath::Read, "rd_ident".to_string()),
                (GatePath::Read, "rd_rate_change".to_string())
            ]
        );
        // no line setting for the undeclared rate: only the opening one
        assert_eq!(rates(&opener), [[19200]], "{delivery:?}");
        fs::remove_dir_all(&dir).unwrap();
    }
}
