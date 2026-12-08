//! The restore run over packet transports (schema 0.3.17, capability P31, F25; SPEC G3, R10), against the toypacket
//! fake radio on a packet bench. The made-up model TP1A declares a restore of tone, then gain, with made-up restart
//! bounds (limit 3000 ms, poll 250 ms). The radio holds a TP1A image; the backup to restore differs in one channel
//! name. The bench's failing opens stand for a radio that is off the bus while it restarts. The rules that toypacket's
//! own declarations cannot trigger (a container state marker, USB settings, a gate refusal) override the pack's table.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rigpack_pack_toypacket::fake_radio::{FakeRadio as PacketRadio, Who};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Action, DriverPack, Gate, GatePack, GatePath, GatedAction, GatedVendorRequest, Identity,
    ProtoError, Refusal, Session, VendorRequest,
};
use serde_json::{json, Value};

use super::exchange::{GateFn, PathGate};
use super::live::LiveReport;
use super::{restore, PackFns, Report};
use crate::error::{RestoreError, RestoreStep};
use crate::report::RestoreReport;
use crate::tests::bench::PacketBench;
use crate::{Driver, DriverOptions, Interrupt};

/// A byte before toypacket's writable table area.
const POLICY_OFFSET: usize = 50;

/// The opens of a live toypacket write: backup, write, read-back.
const WRITE_OPENS: usize = 3;

/// The opens of a live set of a model without live-set options: backup, live-get, live-set, live-read-back.
const LIVE_OPENS: usize = 4;

/// A made-up TP-1 image of the plan's size, of `model` and `firmware`, whose first channel is named `name`.
fn image(model: &str, firmware: &str, name: &str) -> Vec<u8> {
    let doc = json!({
        "header": {"magic": "TPKT", "model_code": model, "firmware": firmware},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": name, "mode": "NFM", "power": 2, "dwell_ms": 300},
            {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
            {"freq_khz": 433500, "name": "Dor1", "mode": 7, "power": 3, "dwell_ms": 5000},
            {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
        "zones": [
            {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
            {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}],
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    });
    rigpack_pack_toypacket::image::encode(&rigpack_pack_toypacket::tp_codec(), &doc).unwrap()
}

/// What the radio holds before the restore.
fn held() -> Vec<u8> {
    image("TP1A", "1.01", "Home")
}

/// The backup to restore: the first channel's name differs.
fn backup() -> Vec<u8> {
    image("TP1A", "1.01", "Away")
}

fn radio_holding(image: Vec<u8>) -> PacketBench {
    PacketBench::new(PacketRadio::new(image, Who::Normal))
}

fn radio() -> PacketBench {
    radio_holding(held())
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-restore-packets-unit-{}-{name}",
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

fn options(d: &Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        ..DriverOptions::default()
    }
}

/// The request of the tests, against the declared order: gain 12, then tone 5.
fn items() -> Vec<(&'static str, Value)> {
    vec![("gain", json!(12)), ("tone", json!(5))]
}

/// toypacket's protocol without its usb object: a pack that cannot run a packet session.
fn without_usb() -> &'static str {
    let mut v: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    assert!(v.as_object_mut().unwrap().remove("usb").is_some());
    Box::leak(v.to_string().into_boxed_str())
}

fn tp() -> PackFns {
    Driver::<TpGate>::fns()
}

/// A handle that is never raised.
struct Never;

impl Interrupt for Never {
    fn interrupted(&mut self) -> bool {
        false
    }
}

/// A handle that is always raised.
struct Always;

impl Interrupt for Always {
    fn interrupted(&mut self) -> bool {
        true
    }
}

/// A handle raised once the bench has opened `at` devices (from 1).
struct RaisedAt {
    opens: Rc<Cell<usize>>,
    at: usize,
}

impl Interrupt for RaisedAt {
    fn interrupted(&mut self) -> bool {
        self.opens.get() >= self.at
    }
}

/// A restore of `file` with `pairs` through `pack` over the devices of `b`.
fn run_with(
    pack: &PackFns,
    b: &PacketBench,
    options: &DriverOptions,
    file: &[u8],
    pairs: &[(&str, Value)],
    interrupt: &mut dyn Interrupt,
) -> Result<RestoreReport, RestoreError> {
    restore::run_packets(
        pack,
        options,
        false,
        file,
        pairs,
        &mut b.clone(),
        &mut b.clock(),
        interrupt,
    )
}

/// A live restore of the backup with the tests' items through the public entry.
fn live(b: &PacketBench, name: &str) -> Result<RestoreReport, RestoreError> {
    let d = dir(name);
    let mut opener = b.clone();
    let r = Driver::<TpGate>::new(options(&d, true)).restore_packets(
        &backup(),
        &items(),
        &mut opener,
        &mut b.clock(),
        &mut Never,
    );
    fs::remove_dir_all(&d).unwrap();
    r
}

fn done_of(r: RestoreReport) -> crate::report::RestoreDone {
    match r {
        RestoreReport::Done(d) => *d,
        other => panic!("{other:?}"),
    }
}

fn failed_step(e: &RestoreError) -> Option<&'static str> {
    e.step.map(RestoreStep::name)
}

/// The lines (from 1) that carried frames, with the entries sent on each, in order.
fn lines(b: &PacketBench) -> Vec<(usize, Vec<String>)> {
    let mut out: Vec<(usize, Vec<String>)> = Vec::new();
    for (line, f) in b.sent.borrow().iter() {
        match out.last_mut() {
            Some((l, entries)) if l == line => entries.push(f.entry.clone()),
            _ => out.push((*line, vec![f.entry.clone()])),
        }
    }
    out
}

/// The frames that came on line `n` (from 1).
fn frames_on(b: &PacketBench, n: usize) -> Vec<crate::fake::SentFrame> {
    b.sent
        .borrow()
        .iter()
        .filter(|(line, _)| *line == n)
        .map(|(_, f)| f.clone())
        .collect()
}

#[test]
fn a_dry_run_plans_the_three_steps_in_the_declared_order_and_opens_nothing() {
    let b = radio();
    let d = dir("dry");
    let r = run_with(
        &tp(),
        &b,
        &options(&d, false),
        &backup(),
        &items(),
        &mut Always,
    )
    .unwrap();
    let plan = match r {
        RestoreReport::DryRun(plan) => *plan,
        other => panic!("{other:?}"),
    };
    assert_eq!(b.opens.get(), 0);
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
    let write: Vec<&str> = plan.write.sessions.iter().map(|s| s.name).collect();
    assert!(
        write.contains(&"backup") && write.contains(&"write"),
        "{write:?}"
    );
    assert_eq!((plan.limit_ms, plan.poll_ms), (3000, 250));
    let keys: Vec<&str> = plan
        .live_set
        .pairs
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys, ["tone", "gain"]);
    let live: Vec<&str> = plan.live_set.sessions.iter().map(|s| s.name).collect();
    assert_eq!(live[0], "backup");
    assert!(live.contains(&"live-set"), "{live:?}");
}

#[test]
fn a_pack_without_usb_settings_is_pack_before_any_device_opens_in_a_dry_run_too() {
    let mut pack = tp();
    pack.protocol = without_usb();
    for live in [false, true] {
        let b = radio();
        let d = dir(&format!("no-usb-{live}"));
        let e = run_with(
            &pack,
            &b,
            &options(&d, live),
            &backup(),
            &items(),
            &mut Never,
        )
        .unwrap_err();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(e.code(), "pack", "{e}");
        assert_eq!(e.step, None, "{e}");
        assert_eq!(b.opens.get(), 0);
    }
}

#[test]
fn a_live_restore_writes_waits_out_failed_opens_and_sets_the_items_in_the_declared_order() {
    // the radio is off the bus for the first two restart probes
    let b = radio().failing([WRITE_OPENS + 1, WRITE_OPENS + 2]);
    let d = done_of(live(&b, "full").unwrap());
    assert!(matches!(d.write, Report::Written(_)), "{:?}", d.write);
    assert_eq!(b.radio.borrow().image(), &backup()[..]);
    // the failed opens count as probes, with a link time of 0 and the poll pause after each
    assert_eq!(d.restart.probes, 3);
    assert!(d.restart.waited_ms >= 500, "{:?}", d.restart);
    assert_eq!(b.opens.get(), WRITE_OPENS + 3 + LIVE_OPENS);
    assert_eq!(b.sleeps_of(250), 2);
    // the answering probe: read-path frames only, each admitted by the read-path gate of the empty session
    let probe = frames_on(&b, WRITE_OPENS + 3);
    assert!(!probe.is_empty());
    let empty = Gate::<TpGate>::new(GatePath::Read, &Session::default()).unwrap();
    for f in &probe {
        assert_eq!(f.path, GatePath::Read);
        assert!(empty.check(&f.bytes).is_ok(), "{f:?}");
    }
    // the live set put tone, then gain, and read them back with the set values
    assert_eq!(b.radio.borrow().live_value("tone"), Some(5));
    assert_eq!(b.radio.borrow().live_value("gain"), Some(12));
    match &d.live_set.report {
        LiveReport::Set(set) => {
            let keys: Vec<&str> = set.read_back.iter().map(|(k, _)| k.as_str()).collect();
            assert_eq!(keys, ["tone", "gain"]);
            assert_eq!(set.read_back[0].1, json!(5));
            assert_eq!(set.read_back[1].1, json!(12));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn every_frame_of_a_live_restore_is_admitted_by_the_gate_of_its_session_s_path() {
    let b = radio();
    done_of(live(&b, "gated").unwrap());
    let identity = TpGate::identity(&backup()).unwrap();
    let probe = WRITE_OPENS + 1;
    let mut write_lines = Vec::new();
    for (line, _) in lines(&b) {
        let session = match line == probe {
            true => Session::default(),
            false => TpGate::session(&identity),
        };
        for f in frames_on(&b, line) {
            if f.path == GatePath::Write {
                write_lines.push(line);
            }
            let gate = Gate::<TpGate>::new(f.path, &session).unwrap();
            assert!(gate.check(&f.bytes).is_ok(), "line {line}: {f:?}");
        }
    }
    write_lines.dedup();
    // write-path frames only in the write session and in the live-set session
    assert_eq!(write_lines, [2, WRITE_OPENS + 1 + 3]);
}

#[test]
fn the_items_go_out_in_the_declared_order_whatever_the_request_order() {
    let (one, two) = (radio(), radio());
    let reversed: Vec<(&str, Value)> = items().into_iter().rev().collect();
    let (d1, d2) = (dir("order-1"), dir("order-2"));
    let a = run_with(
        &tp(),
        &one,
        &options(&d1, true),
        &backup(),
        &items(),
        &mut Never,
    );
    let b = run_with(
        &tp(),
        &two,
        &options(&d2, true),
        &backup(),
        &reversed,
        &mut Never,
    );
    for d in [d1, d2] {
        fs::remove_dir_all(&d).unwrap();
    }
    assert_eq!(one.entries(), two.entries());
    assert_eq!(done_of(a.unwrap()).restart, done_of(b.unwrap()).restart);
}

#[test]
fn a_radio_that_never_comes_back_is_restore_restart_timeout_and_no_live_set_device_opens() {
    // every device open after the write fails: 250 ms per probe, the limit of 3000 ms after the twelfth
    let b = radio().failing(WRITE_OPENS + 1..WRITE_OPENS + 100);
    let e = live(&b, "timeout").unwrap_err();
    assert_eq!(e.code(), "restore-restart-timeout", "{e}");
    assert_eq!(failed_step(&e), Some("restart"));
    assert!(e.to_string().contains("3000"), "{e}");
    assert_eq!(b.opens.get(), WRITE_OPENS + 12);
    assert!(e.to_string().contains("12"), "{e}");
}

#[test]
fn a_single_failed_probe_open_is_waited_out_over_packets() {
    // over streams the same failed open ends the step (restore_tests::a_failed_probe_line_ends_the_restart_step)
    let b = radio().failing([WRITE_OPENS + 1]);
    let r = live(&b, "packet-open");
    assert!(r.is_ok(), "{r:?}");
}

#[test]
fn an_event_that_does_not_answer_a_probe_open_ends_the_step_over_both_transports() {
    use super::step::{Event, Poll, Step};
    for receive in [Some(64), None] {
        let mut flow = restore::probe_open(receive);
        assert!(matches!(flow.resume(None), Poll::Emit(Step::Open { receive: r }) if r == receive));
        match flow.resume(Some(Event::Slept)) {
            Poll::Ready(Err(e)) => assert!(e.to_string().contains("does not answer"), "{e}"),
            Poll::Ready(Ok(opened)) => panic!("an unrelated event is not an open: {opened}"),
            Poll::Emit(_) => panic!("an answered step emits nothing more"),
        }
    }
}

#[test]
fn the_write_step_keeps_the_packet_write_s_rules_and_names_the_step() {
    // a read-back that differs
    let b = PacketBench::new(PacketRadio::new(held(), Who::Normal).flip_at_commit(0x40, 0x01));
    let e = live(&b, "readback").unwrap_err();
    assert_eq!(e.code(), "readback-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
    assert_eq!(b.opens.get(), WRITE_OPENS);
    // a reconnect that never opens
    let b = radio().failing(2..100);
    let e = live(&b, "reconnect").unwrap_err();
    assert_eq!(failed_step(&e), Some("write"), "{e}");
    assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
}

/// A check before any device: the expected code, the pack table, the file and the items.
type Case = (&'static str, PackFns, Vec<u8>, Vec<(&'static str, Value)>);

#[test]
fn the_checks_before_any_device_give_the_stream_codes_and_open_nothing() {
    let d = dir("checks");
    let cases: Vec<Case> = vec![
        ("image-unknown", tp(), vec![0u8; 16], items()),
        (
            "restore-not-declared",
            tp(),
            image("TP1B", "1.01", "Away"),
            items(),
        ),
        (
            "restore-not-declared",
            tp(),
            backup(),
            vec![("squelch", json!(1))],
        ),
        ("live-keys", tp(), backup(), vec![]),
        (
            "live-keys",
            tp(),
            backup(),
            vec![("tone", json!(1)), ("tone", json!(2))],
        ),
        ("pack", tp(), backup(), vec![("tone", json!("loud"))]),
        ("backup-not-radio-read", not_radio_read(), backup(), items()),
        ("gate-refused", refusing(), backup(), items()),
    ];
    for (code, pack, file, pairs) in cases {
        let b = radio();
        let e = run_with(&pack, &b, &options(&d, true), &file, &pairs, &mut Never).unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        assert_eq!(b.opens.get(), 0, "{code}");
        assert!(b.frames().is_empty(), "{code}");
        let step = match code {
            "image-unknown" => Some("write"),
            _ => None,
        };
        assert_eq!(failed_step(&e), step, "{code}");
    }
    assert!(files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
}

#[test]
fn a_live_restore_without_a_backup_directory_is_refused_at_the_write_step_before_any_device() {
    let b = radio();
    let missing = std::env::temp_dir().join(format!(
        "rigpack-driver-restore-packets-unit-{}-missing",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&missing);
    let e = run_with(
        &tp(),
        &b,
        &options(&missing, true),
        &backup(),
        &items(),
        &mut Never,
    )
    .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
    assert_eq!(b.opens.get(), 0);
}

fn not_radio_read_state(file: &[u8]) -> Option<(Vec<u8>, bool)> {
    Some((file.to_vec(), false))
}

/// toypacket with a backup file whose state marker is not radio-read.
fn not_radio_read() -> PackFns {
    let mut pack = tp();
    pack.backup_state = not_radio_read_state;
    pack
}

/// The toypacket write-path gate, refusing every batch with a frame on the write path.
struct RefuseWrites(GateFn);

impl PathGate for RefuseWrites {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        match actions.iter().any(|a| matches!(a, Action::Send(_))) {
            true => Err(Refusal::NotAdmitted {
                path: GatePath::Write,
            }),
            false => self.0.actions(actions),
        }
    }

    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        self.0.vendor(request)
    }
}

fn refusing_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    let gate = (tp().gate)(path, identity, narrowed)?;
    Ok(match path {
        GatePath::Write => Box::new(RefuseWrites(gate)),
        GatePath::Read => gate,
    })
}

/// toypacket with a write-path gate that refuses every frame.
fn refusing() -> PackFns {
    let mut pack = tp();
    pack.gate = refusing_gate;
    pack
}

#[test]
fn an_image_outside_the_writable_ranges_is_policy_refused_at_the_write_step_and_nothing_is_written()
{
    // the bytes before the table area are no writable range of toypacket's image policy
    let mut changed = backup();
    changed[POLICY_OFFSET] ^= 0x01;
    let b = radio();
    let d = dir("policy");
    let e = run_with(
        &tp(),
        &b,
        &options(&d, true),
        &changed,
        &items(),
        &mut Never,
    )
    .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(failed_step(&e), Some("write"), "{e}");
    assert_eq!(e.code(), "policy-refused", "{e}");
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn a_handle_raised_in_the_write_session_ends_the_interruptible_run_at_step_write() {
    let b = radio();
    let d = dir("int-write");
    let mut raised = RaisedAt {
        opens: b.opens.clone(),
        at: 2,
    };
    let e = restore::run_packets(
        &Driver::<TpGate>::interruptible_fns(),
        &options(&d, true),
        false,
        &backup(),
        &items(),
        &mut b.clone(),
        &mut b.clock(),
        &mut raised,
    )
    .unwrap_err();
    // the backup stored before the interrupt stays
    assert!(!files(&d).is_empty());
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(e.code(), "interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
    // no read-back, restart probe or live-set device opens
    assert_eq!(b.opens.get(), 2);
}

#[test]
fn a_handle_raised_before_the_first_probe_ends_the_interruptible_run_at_step_restart() {
    let b = radio();
    let d = dir("int-restart");
    let mut raised = RaisedAt {
        opens: b.opens.clone(),
        at: WRITE_OPENS,
    };
    let e = restore::run_packets(
        &Driver::<TpGate>::interruptible_fns(),
        &options(&d, true),
        false,
        &backup(),
        &items(),
        &mut b.clone(),
        &mut b.clock(),
        &mut raised,
    )
    .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(e.code(), "interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("restart"));
    assert_eq!(b.radio.borrow().image(), &backup()[..]);
    assert_eq!(b.opens.get(), WRITE_OPENS);
}

#[test]
fn the_plain_entry_takes_a_raised_handle_only_at_the_start_of_the_live_set_step() {
    let b = radio();
    let d = dir("int-plain");
    let mut opener = b.clone();
    let e = Driver::<TpGate>::new(options(&d, true))
        .restore_packets(
            &backup(),
            &items(),
            &mut opener,
            &mut b.clock(),
            &mut Always,
        )
        .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(e.code(), "live-interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    // the write and one answering probe ran; no live-set device opened and no live frame was sent
    assert_eq!(b.opens.get(), WRITE_OPENS + 1);
    assert_eq!(b.radio.borrow().image(), &backup()[..]);
}

#[test]
fn a_run_that_is_not_interrupted_gives_the_same_result_files_and_frames_from_both_entries() {
    let (plain, interruptible) = (radio(), radio());
    let (d1, d2) = (dir("same-plain"), dir("same-int"));
    let mut o1 = plain.clone();
    let mut o2 = interruptible.clone();
    let a = Driver::<TpGate>::new(options(&d1, true))
        .restore_packets(&backup(), &items(), &mut o1, &mut plain.clock(), &mut Never)
        .map(|r| done_of(r).restart);
    let b = Driver::<TpGate>::new(options(&d2, true))
        .restore_packets_interruptible(
            &backup(),
            &items(),
            &mut o2,
            &mut interruptible.clock(),
            &mut Never,
        )
        .map(|r| done_of(r).restart);
    assert_eq!(files(&d1), files(&d2));
    for d in [d1, d2] {
        fs::remove_dir_all(&d).unwrap();
    }
    assert_eq!(a.unwrap(), b.unwrap());
    assert_eq!(plain.entries(), interruptible.entries());
    let bytes =
        |b: &PacketBench| -> Vec<Vec<u8>> { b.frames().into_iter().map(|f| f.bytes).collect() };
    assert_eq!(bytes(&plain), bytes(&interruptible));
}

/// A made-up TP1A image with the stamped firmware, whose identity declares the operator slot `tp_unit_id`.
fn stamped() -> Vec<u8> {
    image("TP1A", "ID-1.0", "Away")
}

fn with_unit(d: &Path, live: bool, values: &[(&str, &str)]) -> DriverOptions {
    let operator_values: BTreeMap<String, String> = values
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    DriverOptions {
        operator_values,
        ..options(d, live)
    }
}

#[test]
fn a_stamped_restore_sends_the_checked_operator_value_in_the_write_session() {
    let b = radio_holding(image("TP1A", "ID-1.0", "Home"));
    let d = dir("stamped");
    let r = run_with(
        &tp(),
        &b,
        &with_unit(&d, true, &[("tp_unit_id", "1234")]),
        &stamped(),
        &items(),
        &mut Never,
    );
    fs::remove_dir_all(&d).unwrap();
    done_of(r.unwrap());
    assert_eq!(b.radio.borrow().stamp(), Some(1234));
}

#[test]
fn a_missing_or_unknown_operator_value_is_refused_before_any_device_in_a_dry_run_too() {
    for live in [false, true] {
        for values in [vec![], vec![("tp_unit_id", "1234"), ("tp_other", "1")]] {
            let b = radio_holding(image("TP1A", "ID-1.0", "Home"));
            let d = dir(&format!("operator-{live}-{}", values.len()));
            let r = run_with(
                &tp(),
                &b,
                &with_unit(&d, live, &values),
                &stamped(),
                &items(),
                &mut Never,
            );
            fs::remove_dir_all(&d).unwrap();
            let e = r.unwrap_err();
            assert_eq!(failed_step(&e), Some("write"), "{e}");
            assert_eq!(b.opens.get(), 0, "{e}");
        }
    }
}
