//! The live set of a model with live-set options (schema 0.3.16, capability P30, SPEC G3, R10), against the toyclone
//! fake radio on the bench: the toyclone declaration makes `squelch` temporary and `backlight` a link item with the
//! opt-in. The radio on the bench is a TC-1 of the plan's size, and the pack table carries the declared model's options
//! and its tolerant machines (`declared_pack`). The radio holds volume 5, squelch 2 and backlight 1. Each rule of `super::live` for such a model has a test
//! here: a refused item goes on, a stray answer is skipped, unchanged and unanswered items are skipped, a link item
//! without its opt-in is refused and with it goes last with no read-back, and the restore runs on success, after an
//! error and after an interrupt.

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use rigpack_pack_toyclone::fake_radio::{DropAt, FakeRadio};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{
    Action, DriverPack, GatePath, GatedAction, GatedVendorRequest, Identity, LinkItem,
    LiveSetOptions, Machine, ProtoError, Refusal, VendorRequest,
};
use serde_json::{json, Value};

use super::exchange::PathGate;
use super::live::{self, LiveOutcome, LiveReport, LiveSet};
use super::step::{Core, Event, Output};
use super::{GateFn, PackFns};
use crate::fake::SentFrame;
use crate::report::LiveItemStatus::{self, Refused, Set, UnansweredInBackup, Unchanged};
use crate::tests::bench::{held, Bench};
use crate::{Driver, DriverError, DriverOptions};

fn tc1a() -> Identity {
    TcGate::identity(&held()).unwrap()
}

/// The identity of the toyclone model that declares live-set options.
fn declared() -> Identity {
    ["TC1A", "TC1B", "TC1C", "TC1D"]
        .into_iter()
        .map(|model| Identity {
            model: model.to_string(),
            ..tc1a()
        })
        .find(|id| !TcGate::live_set_options(id).is_empty())
        .expect("toyclone declares live-set options for a model")
}

fn declared_options(_: &Identity) -> LiveSetOptions {
    TcGate::live_set_options(&declared())
}

fn declared_get(_: &Identity, keys: &[&str]) -> Result<Box<dyn Machine>, ProtoError> {
    TcGate::live_get_machine(&declared(), keys)
}

fn declared_set(_: &Identity, pairs: &[(&str, Value)]) -> Result<Box<dyn Machine>, ProtoError> {
    TcGate::live_set_machine(&declared(), pairs)
}

/// The toyclone pack table with the declared model's live-set options and tolerant machines.
fn declared_pack() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.live_set_options = declared_options;
    pack.live_get = declared_get;
    pack.live_set = declared_set;
    // R10.17: a protocol text that declares the options for the TC1A images of the tests
    super::declared_tests::matching(pack, &[super::declared_tests::tc("TC1A")])
}

fn bench(radio: impl FnOnce(FakeRadio) -> FakeRadio) -> Bench {
    Bench::new(radio(FakeRadio::new(held())))
}

fn plain() -> Bench {
    bench(|r| r)
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-live-set-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(d: &std::path::Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        ..DriverOptions::default()
    }
}

/// A live set of `pairs` through `pack`, with the fake radio's interrupt flag as the caller's handle.
fn run_with(
    pack: &PackFns,
    b: &Bench,
    name: &str,
    live_flag: bool,
    pairs: &[(&str, Value)],
) -> Result<LiveOutcome, DriverError> {
    let d = dir(name);
    let mut flag = b.radio.borrow().interrupt_flag();
    let mut opener = b.clone();
    let r = live::set_interruptible(
        pack,
        &options(&d, live_flag),
        &tc1a(),
        pairs,
        &mut opener,
        &mut b.clock(),
        &mut flag,
    );
    fs::remove_dir_all(&d).unwrap();
    r
}

/// A live set of `pairs` of the declared model, live.
fn run(b: &Bench, name: &str, pairs: &[(&str, Value)]) -> Result<LiveOutcome, DriverError> {
    run_with(&declared_pack(), b, name, true, pairs)
}

fn set_of(o: LiveOutcome) -> (LiveSet, crate::report::LiveDetail) {
    match o.report {
        LiveReport::Set(s) => (s, o.detail),
        other => panic!("{other:?}"),
    }
}

fn text(f: &SentFrame) -> String {
    String::from_utf8_lossy(&f.bytes).into_owned()
}

/// The write-path frames, in order.
fn writes(b: &Bench) -> Vec<String> {
    b.sent()
        .iter()
        .filter(|f| f.path == GatePath::Write)
        .map(text)
        .collect()
}

/// Every frame, in order.
fn all(b: &Bench) -> Vec<String> {
    b.sent().iter().map(text).collect()
}

/// The frames that came on line `n` (from 1).
fn on_line(b: &Bench, n: usize) -> Vec<String> {
    b.received()
        .iter()
        .zip(b.sent())
        .filter(|((line, _), _)| *line == n)
        .map(|(_, f)| text(&f))
        .collect()
}

fn values(b: &Bench) -> [String; 3] {
    let r = b.radio.borrow();
    ["volume", "squelch", "backlight"].map(|k| r.live_value(k).unwrap().to_string())
}

fn pairs_of(v: &[(&str, Value)]) -> Vec<(String, Value)> {
    v.iter().map(|(k, v)| (k.to_string(), v.clone())).collect()
}

fn statuses(items: &[(String, LiveItemStatus)]) -> Vec<LiveItemStatus> {
    items.iter().map(|(_, s)| *s).collect()
}

/// The radio on the bench changes as `change` says when `frame` is sent, before it answers that frame.
fn change_on(b: &Bench, frame: &'static [u8], change: fn(FakeRadio) -> FakeRadio) {
    let radio = Rc::clone(&b.radio);
    *b.hook.borrow_mut() = Some(Box::new(move |f: &SentFrame| {
        if f.bytes == frame {
            let was = std::mem::replace(&mut *radio.borrow_mut(), FakeRadio::new(held()));
            *radio.borrow_mut() = change(was);
        }
    }));
}

#[test]
fn a_refused_item_is_reported_and_the_next_items_are_sent_and_set() {
    let b = bench(|r| r.nak_set("volume"));
    let pairs = [
        ("volume", json!(9)),
        ("squelch", json!(4)),
        ("backlight", json!("high")),
    ];
    let (s, d) = set_of(run(&b, "refused", &pairs).unwrap());
    assert_eq!(statuses(&d.items), [Refused, Set, Set]);
    assert_eq!(d.restored, pairs_of(&[("squelch", json!(2))]));
    assert_eq!(d.not_read_back, ["backlight"]);
    // the set session sends every item but the link item; the restore, then the link item last
    assert_eq!(writes(&b), ["VOL 9\r", "SQL 4\r", "SQL 2\r", "BL 2\r"]);
    assert_eq!(on_line(&b, 3), ["VOL 9\r", "SQL 4\r"]);
    assert_eq!(on_line(&b, 4), ["SQL 2\r"]);
    // the refused item and the link item are not read back
    assert_eq!(on_line(&b, 5), ["SQL?\r"]);
    assert_eq!(on_line(&b, 6), ["BL 2\r"]);
    assert_eq!(all(&b).last().unwrap(), "BL 2\r");
    assert_eq!(s.read_back, pairs_of(&[("squelch", json!(2))]));
    assert_eq!(
        s.old,
        pairs_of(&[
            ("volume", json!(5)),
            ("squelch", json!(2)),
            ("backlight", json!("low"))
        ])
    );
    assert_eq!(values(&b), ["5", "2", "2"]);
    assert_eq!(b.opens().len(), 6);
}

#[test]
fn a_model_without_options_still_ends_with_machine_failed_on_a_refused_item() {
    let b = Bench::new(FakeRadio::new(held()).nak_set("volume"));
    let d = dir("plain-refused");
    let mut opener = b.clone();
    let id = TcGate::identity(&held()).unwrap();
    let e = Driver::<TcGate>::new(options(&d, true))
        .live_set(
            &id,
            &[("volume", json!(9)), ("squelch", json!(4))],
            &mut opener,
            &mut b.clock(),
        )
        .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(e.code(), "machine-failed", "{e}");
    assert_eq!(writes(&b), ["VOL 9\r"]);
}

#[test]
fn a_stray_answer_is_skipped_and_no_value_shifts_to_another_item() {
    let b = bench(|r| r.late_answer_before("squelch", b"VOL=5\r"));
    let pairs = [("volume", json!(9)), ("squelch", json!(4))];
    let (s, d) = set_of(run(&b, "stray", &pairs).unwrap());
    assert_eq!(
        s.old,
        pairs_of(&[("volume", json!(5)), ("squelch", json!(2))])
    );
    assert_eq!(
        s.read_back,
        pairs_of(&[("volume", json!(9)), ("squelch", json!(2))])
    );
    assert_eq!(statuses(&d.items), [Set, Set]);
    assert_eq!(writes(&b), ["VOL 9\r", "SQL 4\r", "SQL 2\r"]);
}

#[test]
fn unchanged_and_unanswered_items_send_no_frame_and_are_neither_restored_nor_read_back() {
    let b = bench(|r| r.silent_get("backlight"));
    let pairs = [
        ("volume", json!(5)),
        ("backlight", json!("high")),
        ("squelch", json!(4)),
    ];
    let (s, d) = set_of(run(&b, "skipped", &pairs).unwrap());
    assert_eq!(statuses(&d.items), [Unchanged, UnansweredInBackup, Set]);
    assert_eq!(writes(&b), ["SQL 4\r", "SQL 2\r"]);
    assert_eq!(on_line(&b, 5), ["SQL?\r"]);
    assert_eq!(s.read_back, pairs_of(&[("squelch", json!(2))]));
    assert!(d.not_read_back.is_empty());
    assert_eq!(values(&b), ["5", "2", "1"]);
}

#[test]
fn with_nothing_left_to_set_no_write_path_session_is_opened() {
    let b = plain();
    let (s, d) = set_of(run(&b, "nothing", &[("volume", json!(5))]).unwrap());
    assert_eq!(statuses(&d.items), [Unchanged]);
    assert_eq!(b.write_frames(), 0);
    assert_eq!(b.opens().len(), 2, "backup and the old values only");
    assert!(s.read_back.is_empty() && d.restored.is_empty());
}

fn not_opted_in(_: &Identity) -> LiveSetOptions {
    LiveSetOptions::new(
        vec!["squelch".to_string()],
        vec![LinkItem {
            item: "backlight".to_string(),
            opt_in: false,
        }],
    )
}

#[test]
fn a_link_item_without_its_opt_in_is_refused_before_anything_is_opened_also_in_a_dry_run() {
    let mut pack = declared_pack();
    pack.live_set_options = not_opted_in;
    let pack = super::declared_tests::matching(pack, &[super::declared_tests::tc("TC1A")]);
    for live_flag in [true, false] {
        let b = plain();
        let pairs = [("volume", json!(9)), ("backlight", json!("high"))];
        let e = run_with(&pack, &b, "no-opt-in", live_flag, &pairs).unwrap_err();
        assert!(
            matches!(&e, DriverError::LiveLinkNotOptedIn { key } if key == "backlight"),
            "{e:?}"
        );
        assert_eq!(e.code(), "live-link-not-opted-in");
        assert_eq!(crate::report::exit_of_code(e.code()), 4);
        assert!(b.opens().is_empty() && b.sent().is_empty());
    }
    // a request without the link item is not refused
    let b = plain();
    run_with(&pack, &b, "no-opt-in-ok", true, &[("volume", json!(9))]).unwrap();
}

#[test]
fn the_link_item_goes_last_on_its_own_line_after_the_read_back_with_no_read_back() {
    let b = plain();
    let pairs = [("backlight", json!("high")), ("volume", json!(9))];
    let (s, d) = set_of(run(&b, "link", &pairs).unwrap());
    assert_eq!(writes(&b), ["VOL 9\r", "BL 2\r"]);
    assert_eq!(on_line(&b, 4), ["VOL?\r"], "the read-back");
    assert_eq!(on_line(&b, 5), ["BL 2\r"], "the link session");
    assert_eq!(all(&b).last().unwrap(), "BL 2\r");
    assert!(!all(&b)[..all(&b).len() - 1].contains(&"BL 2\r".to_string()));
    assert_eq!(statuses(&d.items), [Set, Set]);
    assert_eq!(d.not_read_back, ["backlight"]);
    assert_eq!(s.read_back, pairs_of(&[("volume", json!(9))]));
    assert!(d.restored.is_empty());
}

#[test]
fn a_refused_link_item_is_reported_and_not_listed_as_not_read_back() {
    let b = bench(|r| r.nak_set("backlight"));
    let (_, d) = set_of(run(&b, "link-refused", &[("backlight", json!("high"))]).unwrap());
    assert_eq!(statuses(&d.items), [Refused]);
    assert!(d.not_read_back.is_empty());
    assert_eq!(b.opens().len(), 3, "backup, old values, link");
}

#[test]
fn a_link_item_without_an_answer_or_its_line_ends_the_run() {
    let pairs = [("backlight", json!("high"))];
    let b = plain().knobs(|k| k.silent_opens = vec![3]);
    let e = run(&b, "link-silent", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::MachineFailed { session: "live-link", failure } if failure.key.as_deref() == Some("backlight")),
        "{e:?}"
    );
    let b = plain().knobs(|k| k.fail_opens = vec![3]);
    assert_eq!(run(&b, "link-open", &pairs).unwrap_err().code(), "io");
}

#[test]
fn the_dry_run_plan_lists_the_restore_and_link_sessions_when_they_apply() {
    let names = |pairs: &[(&str, Value)]| {
        let b = plain();
        let o = run_with(&declared_pack(), &b, "plan", false, pairs).unwrap();
        assert!(b.opens().is_empty());
        assert_eq!(o.detail, Default::default());
        match o.report {
            LiveReport::DryRun(p) => p.sessions.iter().map(|s| s.name).collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(
        names(&[("squelch", json!(4)), ("backlight", json!("high"))]),
        [
            "backup",
            "live-get",
            "live-set",
            "live-restore",
            "live-read-back",
            "live-link"
        ]
    );
    assert_eq!(
        names(&[("volume", json!(9))]),
        ["backup", "live-get", "live-set", "live-read-back"]
    );
}

#[test]
fn after_an_error_only_the_changed_temporary_item_is_restored_and_the_original_code_kept() {
    let b = bench(|r| r.drop_at(DropAt::LiveSet(2), Some(1)));
    let pairs = [("squelch", json!(4)), ("volume", json!(9))];
    let e = run(&b, "error", &pairs).unwrap_err();
    assert_eq!(e.code(), "write-disconnected", "{e}");
    assert_eq!(e.restored().unwrap(), pairs_of(&[("squelch", json!(2))]));
    assert_eq!(writes(&b), ["SQL 4\r", "VOL 9\r", "SQL 2\r"]);
    assert_eq!(on_line(&b, 5), ["SQL?\r"], "the restored item is read back");
    assert_eq!(values(&b)[1], "2");
}

#[test]
fn an_interrupt_after_the_first_changed_temporary_item_stops_the_set_and_restores_it() {
    let b = bench(|r| r.interrupt_at_live_set(1));
    let pairs = [
        ("squelch", json!(4)),
        ("backlight", json!("high")),
        ("volume", json!(9)),
    ];
    let e = run(&b, "interrupt", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveInterrupted { restored } if *restored == pairs_of(&[("squelch", json!(2))])),
        "{e:?}"
    );
    assert_eq!(
        writes(&b),
        ["SQL 4\r", "SQL 2\r"],
        "no volume, no link item"
    );
    assert_eq!(on_line(&b, 5), ["SQL?\r"]);
    assert_eq!(values(&b), ["5", "2", "1"]);
}

#[test]
fn an_interrupt_before_any_set_frame_sends_no_write_path_frame_and_restores_nothing() {
    let b = plain();
    b.radio
        .borrow()
        .interrupt_flag()
        .store(true, Ordering::SeqCst);
    let e = run(&b, "interrupt-before", &[("squelch", json!(4))]).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveInterrupted { restored } if restored.is_empty()),
        "{e:?}"
    );
    assert_eq!(b.write_frames(), 0);
    assert_eq!(b.opens().len(), 2);
}

#[test]
fn an_interrupt_during_the_restore_takes_effect_after_it_and_the_link_item_is_never_sent() {
    let b = bench(|r| r.interrupt_at_live_set(2));
    let pairs = [("squelch", json!(4)), ("backlight", json!("high"))];
    let e = run(&b, "interrupt-restore", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveInterrupted { restored } if *restored == pairs_of(&[("squelch", json!(2))])),
        "{e:?}"
    );
    assert_eq!(writes(&b), ["SQL 4\r", "SQL 2\r"]);
    assert_eq!(on_line(&b, 5), ["SQL?\r"], "the read-back still runs");
    assert_eq!(values(&b), ["5", "2", "1"]);
}

/// The toyclone gate, which refuses the restore frame of the squelch.
struct NoRestore(GateFn);

impl PathGate for NoRestore {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        match actions
            .iter()
            .any(|a| matches!(a, Action::Send(f) if f == b"SQL 2\r"))
        {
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

fn no_restore_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    let inner = (declared_pack().gate)(path, identity, narrowed)?;
    Ok(Box::new(NoRestore(inner)))
}

#[test]
fn a_restore_frame_the_gate_refuses_sends_nothing_and_ends_with_live_restore_failed() {
    let mut pack = declared_pack();
    pack.gate = no_restore_gate;
    let b = plain();
    let e = run_with(&pack, &b, "restore-gate", true, &[("squelch", json!(4))]).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveRestoreFailed { not_restored, original } if *not_restored == ["squelch"] && original == "gate-refused"),
        "{e:?}"
    );
    assert_eq!(writes(&b), ["SQL 4\r"]);
    assert_eq!(b.opens().len(), 3, "no restore line is opened");
}

#[test]
fn a_failed_or_unanswered_restore_ends_with_live_restore_failed() {
    let pairs = [("squelch", json!(4))];
    let b = bench(|r| r.drop_at(DropAt::LiveSet(2), Some(1)));
    let e = run(&b, "restore-gone", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveRestoreFailed { not_restored, original } if *not_restored == ["squelch"] && original == "write-disconnected"),
        "{e:?}"
    );
    let b = plain().knobs(|k| k.silent_opens = vec![4]);
    let e = run(&b, "restore-silent", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveRestoreFailed { original, .. } if original == "machine-failed"),
        "{e:?}"
    );
}

#[test]
fn a_restore_that_fails_after_an_error_names_the_original_code() {
    let b = bench(|r| r.drop_at(DropAt::LiveSet(2), Some(1))).knobs(|k| k.silent_opens = vec![4]);
    let pairs = [("squelch", json!(4)), ("volume", json!(9))];
    let e = run(&b, "error-restore-silent", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveRestoreFailed { not_restored, original } if *not_restored == ["squelch"] && original == "write-disconnected"),
        "{e:?}"
    );
    assert_eq!(e.code(), "live-restore-failed");
}

#[test]
fn a_set_acknowledged_but_not_applied_ends_with_live_readback_mismatch() {
    let b = bench(|r| r.ack_set_without_apply("volume"));
    let e = run(&b, "set-unapplied", &[("volume", json!(9))]).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveReadbackMismatch { key, expected, read } if key == "volume" && *expected == json!(9) && *read == json!(5)),
        "{e:?}"
    );
    assert!(e.restored().is_none());
}

#[test]
fn a_restore_acknowledged_but_not_applied_ends_with_live_readback_mismatch_naming_it() {
    let b = plain();
    change_on(&b, b"SQL 2\r", |r| r.ack_set_without_apply("squelch"));
    let e = run(&b, "restore-unapplied", &[("squelch", json!(4))]).unwrap_err();
    assert_eq!(e.code(), "live-readback-mismatch", "{e}");
    assert!(
        matches!(&e, DriverError::LiveRestored { error, restored } if restored.len() == 1 && matches!(&**error, DriverError::LiveReadbackMismatch { key, expected, .. } if key == "squelch" && *expected == json!(2))),
        "{e:?}"
    );
}

#[test]
fn after_an_interrupt_a_restore_that_did_not_hold_is_live_restore_failed() {
    let b = bench(|r| r.interrupt_at_live_set(1));
    change_on(&b, b"SQL 2\r", |r| r.ack_set_without_apply("squelch"));
    let pairs = [("squelch", json!(4)), ("volume", json!(9))];
    let e = run(&b, "interrupt-unapplied", &pairs).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveRestoreFailed { not_restored, original } if *not_restored == ["squelch"] && original == "live-interrupted"),
        "{e:?}"
    );
}

#[test]
fn a_read_back_the_radio_refuses_is_a_mismatch_with_no_value() {
    let b = plain();
    change_on(&b, b"VOL 9\r", |r| r.nak_get("volume"));
    let e = run(&b, "read-back-refused", &[("volume", json!(9))]).unwrap_err();
    assert!(
        matches!(&e, DriverError::LiveReadbackMismatch { read, .. } if read.is_null()),
        "{e:?}"
    );
}

#[test]
fn a_set_item_without_an_answer_ends_the_set_and_is_restored_when_temporary() {
    let b = plain().knobs(|k| k.silent_opens = vec![3]);
    let e = run(
        &b,
        "set-silent",
        &[("squelch", json!(4)), ("volume", json!(9))],
    )
    .unwrap_err();
    assert_eq!(e.code(), "machine-failed", "{e}");
    assert!(
        matches!(&e, DriverError::LiveRestored { error, restored } if restored.len() == 1 && matches!(&**error, DriverError::MachineFailed { session: "live-set", .. })),
        "{e:?}"
    );
    assert_eq!(writes(&b), ["SQL 4\r", "SQL 2\r"]);
}

#[test]
fn a_set_line_that_does_not_open_sends_nothing_and_restores_nothing() {
    let b = plain().knobs(|k| k.fail_opens = vec![3]);
    let e = run(&b, "set-open", &[("squelch", json!(4))]).unwrap_err();
    assert!(matches!(&e, DriverError::Io(_)), "{e:?}");
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn a_read_back_line_that_does_not_open_keeps_the_restored_items_in_the_error() {
    let b = plain().knobs(|k| k.fail_opens = vec![5]);
    let e = run(&b, "read-back-open", &[("squelch", json!(4))]).unwrap_err();
    assert_eq!(e.code(), "io", "{e}");
    assert_eq!(e.restored().unwrap().len(), 1);
    // after an interrupt the run still ends with the interrupt
    let b = bench(|r| r.interrupt_at_live_set(1)).knobs(|k| k.fail_opens = vec![5]);
    let e = run(
        &b,
        "read-back-open-interrupt",
        &[("squelch", json!(4)), ("volume", json!(9))],
    )
    .unwrap_err();
    assert_eq!(e.code(), "live-interrupted", "{e}");
}

thread_local! {
    static BUILDS: Cell<usize> = const { Cell::new(0) };
}

/// The toyclone live-set factory, which fails from its third call on (after the checked and the pre-flight builds).
fn third_fails(
    identity: &Identity,
    pairs: &[(&str, Value)],
) -> Result<Box<dyn Machine>, ProtoError> {
    BUILDS.with(|c| c.set(c.get() + 1));
    match BUILDS.with(Cell::get) {
        1 | 2 => declared_set(identity, pairs),
        _ => Err(ProtoError::Spec {
            step: "live_set".into(),
            message: "test".into(),
        }),
    }
}

#[test]
fn a_set_machine_that_cannot_be_built_ends_the_set_before_its_line_opens() {
    BUILDS.with(|c| c.set(0));
    let mut pack = declared_pack();
    pack.live_set = third_fails;
    let b = plain();
    let e = run_with(&pack, &b, "set-build", true, &[("squelch", json!(4))]).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert_eq!(b.opens().len(), 2);
}

#[test]
fn options_with_a_machine_that_is_not_tolerant_are_a_pack_error() {
    // TC1A's own machines are not tolerant: they end with values, not per-item results
    let mut pack = Driver::<TcGate>::fns();
    pack.live_set_options = declared_options;
    let pack = super::declared_tests::matching(pack, &[super::declared_tests::tc("TC1A")]);
    let b = plain();
    let e = run_with(&pack, &b, "not-tolerant", true, &[("squelch", json!(4))]).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn the_interruptible_entry_keeps_the_rules_of_a_model_without_options() {
    let b = plain();
    b.radio
        .borrow()
        .interrupt_flag()
        .store(true, Ordering::SeqCst);
    let d = dir("entry");
    let mut flag = b.radio.borrow().interrupt_flag();
    let mut opener = b.clone();
    let o = Driver::<TcGate>::new(options(&d, true))
        .live_set_interruptible(
            &tc1a(),
            &[("volume", json!(9)), ("squelch", json!(4))],
            &mut opener,
            &mut b.clock(),
            &mut flag,
        )
        .unwrap();
    fs::remove_dir_all(&d).unwrap();
    // a raised handle changes nothing for a model without options: one set session, every item read back
    assert_eq!(o.detail, Default::default());
    let (s, _) = set_of(o);
    assert_eq!(
        s.read_back,
        pairs_of(&[("volume", json!(9)), ("squelch", json!(4))])
    );
    assert_eq!(writes(&b), ["VOL 9\r", "SQL 4\r"]);
    assert_eq!(b.opens().len(), 4);
}

#[test]
fn an_event_that_does_not_answer_an_interrupt_point_ends_the_run_with_io() {
    let mut core = Core::new(super::live_declared::interrupted("live-set", 0, 1));
    assert!(matches!(core.start(), Output::Step(_)));
    match core.step(Event::Opened) {
        Output::End(Err(e)) => assert_eq!(e.code(), "io"),
        other => panic!("{other:?}"),
    }
}
