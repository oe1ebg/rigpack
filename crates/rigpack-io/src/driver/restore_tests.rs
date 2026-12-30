//! The restore run (schema 0.3.17, capability P31, F25; SPEC G3, R10) against the toyclone fake radio on the bench.
//! The radio on the bench is a TC-1 of the plan's size, and the pack table carries the restore declaration, the
//! live-set options and the tolerant live machines of the toyclone model that declares them (`declared_pack`): squelch,
//! a temporary item, then backlight, the opted-in link item; restart limit 2000 ms, poll 100 ms. In restart mode the
//! radio stays silent to a number of ident probes after the read-back, then answers with its image's identity.

use std::cell::{Cell, RefCell};
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::Ordering;

use rigpack_pack_toyclone::driver::expected_identity;
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::{CONTAINER_STATE_AT, STATE_RADIO_READ};
use rigpack_proto::{
    Action, DriverPack, GatePath, GatedAction, GatedVendorRequest, Identity, LinkItem,
    LiveSetOptions, Machine, ProtoError, Refusal, Restore, VendorRequest,
};
use serde_json::{json, Value};

use super::exchange::PathGate;
use super::{restore, GateFn, PackFns, Report};
use crate::error::{RestoreError, RestoreStep};
use crate::fake::SentFrame;
use crate::report::{LiveItemStatus, RestoreReport};
use crate::tests::bench::{edited, held, Bench};
use crate::{Driver, DriverError, DriverOptions};

/// The identity of the toyclone model that declares a restore.
fn declared() -> Identity {
    Identity {
        model: "TC1C".to_string(),
        ..expected_identity("TC1C").unwrap()
    }
}

fn declared_restore(_: &Identity) -> Option<Restore> {
    TcGate::restore(&declared())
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

/// The toyclone pack table with the declared model's restore declaration, live-set options and live machines.
pub(super) fn declared_pack() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.restore = declared_restore;
    pack.live_set_options = declared_options;
    pack.live_get = declared_get;
    pack.live_set = declared_set;
    // R10.17: a protocol text that declares the options for the TC1A images of the tests
    super::declared_tests::matching(pack, &[super::declared_tests::tc("TC1A")])
}

/// What the radio holds before the restore.
fn held_c() -> Vec<u8> {
    held()
}

/// The backup to restore: one channel byte differs.
pub(super) fn backup_c() -> Vec<u8> {
    edited()
}

/// A toyclone container of `image` with the state byte `state`.
fn container(image: &[u8], state: u8) -> Vec<u8> {
    let base = rigpack_pack_toyclone::image_base(&rigpack_pack_toyclone::toyclone_codec());
    let mut c = vec![0u8; base];
    c[..4].copy_from_slice(b"TOYC");
    c.extend_from_slice(image);
    c.extend_from_slice(&[0, 0]);
    c[CONTAINER_STATE_AT] = state;
    c
}

pub(super) fn bench(radio: impl FnOnce(FakeRadio) -> FakeRadio) -> Bench {
    Bench::new(radio(FakeRadio::new(held_c())))
}

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-restore-unit-{}-{name}",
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

pub(super) fn items() -> Vec<(&'static str, Value)> {
    vec![("squelch", json!(4)), ("backlight", json!("high"))]
}

/// A restore of `file` with `pairs` through `pack`, with the fake radio's interrupt flag as the caller's handle.
fn run_with(
    pack: &PackFns,
    b: &Bench,
    name: &str,
    live: bool,
    file: &[u8],
    pairs: &[(&str, Value)],
) -> Result<RestoreReport, RestoreError> {
    let d = dir(name);
    let mut flag = b.radio.borrow().interrupt_flag();
    let mut opener = b.clone();
    let r = restore::run(
        pack,
        &options(&d, live),
        false,
        file,
        pairs,
        &mut opener,
        &mut b.clock(),
        &mut flag,
    );
    fs::remove_dir_all(&d).unwrap();
    r
}

fn run(b: &Bench, name: &str, file: &[u8]) -> Result<RestoreReport, RestoreError> {
    run_with(&declared_pack(), b, name, true, file, &items())
}

pub(super) fn done_of(r: RestoreReport) -> crate::report::RestoreDone {
    match r {
        RestoreReport::Done(d) => *d,
        other => panic!("{other:?}"),
    }
}

fn text(f: &SentFrame) -> String {
    String::from_utf8_lossy(&f.bytes).into_owned()
}

/// Every frame, in order.
fn all(b: &Bench) -> Vec<String> {
    b.sent().iter().map(text).collect()
}

/// The set frames of the live items, in order.
fn live_frames(b: &Bench) -> Vec<String> {
    all(b)
        .into_iter()
        .filter(|f| f.starts_with("SQL ") || f.starts_with("BL "))
        .collect()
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

/// The ident frame of the toyclone read and identify machines.
fn ident() -> String {
    let b = bench(|r| r);
    let mut opener = b.clone();
    Driver::<TcGate>::new(DriverOptions::default())
        .identify(&mut opener, &mut b.clock())
        .unwrap();
    all(&b)[0].clone()
}

/// The lines that carried only an ident frame: the restart probes (the read sessions send more).
fn probe_lines(b: &Bench) -> Vec<usize> {
    let ident = ident();
    (1..=b.opens().len())
        .filter(|&n| on_line(b, n) == [ident.clone()])
        .collect()
}

fn failed_step(e: &RestoreError) -> Option<&'static str> {
    e.step.map(RestoreStep::name)
}

#[test]
fn a_live_restore_writes_waits_for_the_restart_and_sets_the_items_in_order() {
    let b = bench(|r| r.restarts_after(2));
    let d = done_of(run(&b, "full", &backup_c()).unwrap());
    // the write step: backup, write, read-back
    assert!(matches!(d.write, Report::Written(_)), "{:?}", d.write);
    assert_eq!(b.radio.borrow().image(), &backup_c()[..]);
    // the restart wait: two silent probes and the answering one, each on its own read-path line
    assert_eq!(probe_lines(&b), [4, 5, 6]);
    assert_eq!(d.restart.probes, 3);
    assert!(d.restart.waited_ms >= 200, "{:?}", d.restart);
    for n in 4..=6 {
        assert!(b
            .received()
            .iter()
            .filter(|(l, _)| *l == n)
            .all(|(_, p)| *p == GatePath::Read));
    }
    // the live set: backup, live-get, live-set, live-restore, live-read-back, live-link
    assert_eq!(b.opens().len(), 12);
    assert_eq!(on_line(&b, 9), ["SQL 4\r"]);
    assert_eq!(on_line(&b, 10), ["SQL 2\r"]);
    assert_eq!(on_line(&b, 11), ["SQL?\r"]);
    assert_eq!(on_line(&b, 12), ["BL 2\r"]);
    assert_eq!(all(&b).last().unwrap(), "BL 2\r");
    let statuses: Vec<LiveItemStatus> = d.live_set.detail.items.iter().map(|(_, s)| *s).collect();
    assert_eq!(statuses, [LiveItemStatus::Set, LiveItemStatus::Set]);
    assert_eq!(d.live_set.detail.not_read_back, ["backlight"]);
}

#[test]
fn the_public_entry_runs_the_pack_s_own_declarations() {
    // the toyclone TC-1 of the plan's size declares no restore: refused before any line
    let b = bench(|r| r.restarts_after(0));
    let dd = dir("public");
    let mut opener = b.clone();
    let e = Driver::<TcGate>::new(options(&dd, true))
        .restore(
            &backup_c(),
            &items(),
            &mut opener,
            &mut b.clock(),
            &mut b.radio.borrow().interrupt_flag(),
        )
        .unwrap_err();
    fs::remove_dir_all(&dd).unwrap();
    assert_eq!(e.code(), "restore-not-declared", "{e}");
    assert!(b.opens().is_empty());
}

#[test]
fn the_items_go_out_in_the_declared_order_whatever_the_request_order() {
    let b = bench(|r| r.restarts_after(0));
    let reversed = [("backlight", json!("high")), ("squelch", json!(4))];
    let pack = declared_pack();
    let d = done_of(run_with(&pack, &b, "reversed", true, &backup_c(), &reversed).unwrap());
    assert_eq!(live_frames(&b), ["SQL 4\r", "SQL 2\r", "BL 2\r"]);
    assert_eq!(all(&b).last().unwrap(), "BL 2\r");
    let keys: Vec<&str> = d
        .live_set
        .detail
        .items
        .iter()
        .map(|(k, _)| k.as_str())
        .collect();
    assert_eq!(keys, ["squelch", "backlight"]);
}

thread_local! {
    static ADMITTED: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    static GATES: Cell<usize> = const { Cell::new(0) };
}

/// A gate that records every frame the wrapped toyclone gate admits.
struct Counting(GateFn);

impl PathGate for Counting {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        let gated = self.0.actions(actions)?;
        ADMITTED.with(|a| {
            a.borrow_mut().extend(gated.iter().filter_map(|g| match g {
                GatedAction::Send(f) => Some(f.bytes().to_vec()),
                GatedAction::Other(_) => None,
            }))
        });
        Ok(gated)
    }

    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        self.0.vendor(request)
    }
}

fn counting_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    GATES.with(|c| c.set(c.get() + 1));
    (Driver::<TcGate>::fns().gate)(path, identity, narrowed)
        .map(|g| Box::new(Counting(g)) as GateFn)
}

fn counting_probe_gate() -> Result<GateFn, ProtoError> {
    GATES.with(|c| c.set(c.get() + 1));
    (Driver::<TcGate>::fns().probe_gate)().map(|g| Box::new(Counting(g)) as GateFn)
}

fn counting_opt_in(identity: &Identity, opt_in: &str) -> Result<GateFn, ProtoError> {
    GATES.with(|c| c.set(c.get() + 1));
    (Driver::<TcGate>::fns().opt_in_gate)(identity, opt_in).map(|g| Box::new(Counting(g)) as GateFn)
}

#[test]
fn every_frame_of_the_run_was_admitted_by_the_gate_of_its_session() {
    ADMITTED.with(|a| a.borrow_mut().clear());
    let mut pack = declared_pack();
    pack.gate = counting_gate;
    pack.probe_gate = counting_probe_gate;
    pack.opt_in_gate = counting_opt_in;
    let b = bench(|r| r.restarts_after(2));
    done_of(run_with(&pack, &b, "counting", true, &backup_c(), &items()).unwrap());
    let mut admitted = ADMITTED.with(|a| a.borrow().clone());
    for f in b.sent() {
        let at = admitted.iter().position(|a| *a == f.bytes);
        let at = at.unwrap_or_else(|| panic!("{} was not admitted", text(&f)));
        admitted.remove(at);
    }
    // a probe gate for each of the three probes
    assert!(GATES.with(Cell::get) >= 3 + 6);
}

#[test]
fn a_failed_write_step_keeps_its_code_and_no_probe_or_live_frame_follows() {
    let b = bench(|r| r.restarts_after(0).corrupt_after_write(300));
    let e = run(&b, "write-failed", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "readback-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
    assert_eq!(b.opens().len(), 3);
    assert!(probe_lines(&b).is_empty());
    assert!(live_frames(&b).is_empty());
}

#[test]
fn the_restart_wait_ends_at_its_limit_with_the_probes_poll_ms_apart() {
    let b = bench(FakeRadio::never_restarts);
    let e = run(&b, "timeout", &backup_c()).unwrap_err();
    assert_eq!(failed_step(&e), Some("restart"));
    assert!(
        matches!(
            e.error,
            DriverError::RestoreRestartTimeout {
                limit_ms: 2000,
                probes: 4
            }
        ),
        "{e:?}"
    );
    assert_eq!(e.code(), "restore-restart-timeout");
    assert_eq!(probe_lines(&b), [4, 5, 6, 7]);
    assert_eq!(b.opens().len(), 7);
    let opens = b.opens();
    let start = opens[3];
    let gaps: Vec<u64> = opens[3..].windows(2).map(|w| w[1] - w[0]).collect();
    // each probe waits out the ident answer (500 ms), then the poll pause (100 ms) on the injected clock
    assert!(gaps.iter().all(|&g| g == 600), "{gaps:?}");
    assert!(opens.iter().all(|&t| t < start + 2000));
    assert!(live_frames(&b).is_empty());
}

/// The radio on the bench changes its model to `code` when the `n`-th ident frame is sent.
fn model_on_ident(b: &Bench, n: usize, code: &'static str) {
    let radio = Rc::clone(&b.radio);
    let ident = ident().into_bytes();
    let seen = Cell::new(0);
    *b.hook.borrow_mut() = Some(Box::new(move |f: &SentFrame| {
        if f.bytes == ident {
            seen.set(seen.get() + 1);
            if seen.get() == n {
                let was = std::mem::replace(&mut *radio.borrow_mut(), FakeRadio::new(Vec::new()));
                *radio.borrow_mut() = was.with_model(code);
            }
        }
    }));
}

#[test]
fn a_probe_answer_of_another_model_is_model_mismatch_at_the_restart_step() {
    let b = bench(|r| r.restarts_after(1));
    // backup, write and read-back send one ident each; the fifth is the second probe
    model_on_ident(&b, 5, "TC1D");
    let e = run(&b, "probe-model", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "model-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("restart"));
    assert!(
        e.to_string().contains("TC1A") && e.to_string().contains("TC1D"),
        "{e}"
    );
    assert_eq!(probe_lines(&b), [4, 5]);
    assert!(live_frames(&b).is_empty());
}

#[test]
fn a_failed_probe_line_ends_the_restart_step() {
    let b = bench(|r| r.restarts_after(0)).knobs(|k| k.fail_opens = vec![4]);
    let e = run(&b, "probe-open", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "io", "{e}");
    assert_eq!(failed_step(&e), Some("restart"));
    assert!(live_frames(&b).is_empty());
}

#[test]
fn a_failed_live_set_step_is_named_and_keeps_its_code() {
    let b = bench(|r| r.restarts_after(0));
    // the answering probe is the fourth ident; the live set's backup sends the fifth
    model_on_ident(&b, 5, "TC1D");
    let e = run(&b, "live-failed", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "model-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    assert_eq!(
        b.radio.borrow().image()[200],
        0x5a,
        "the write step is done"
    );
    assert!(live_frames(&b).is_empty());
}

#[test]
fn a_new_file_container_is_refused_before_any_line_also_in_a_dry_run() {
    let pack = declared_pack();
    for (state, live) in [(0u8, true), (0, false), (9, true), (9, false)] {
        let b = bench(|r| r.restarts_after(0));
        let file = container(&backup_c(), state);
        let e = run_with(&pack, &b, "new-file", live, &file, &items()).unwrap_err();
        assert_eq!(e.code(), "backup-not-radio-read", "{e}");
        assert_eq!(failed_step(&e), None);
        assert!(b.opens().is_empty());
    }
    // the plain write of the same container's image is not affected by the marker
    let b = bench(|r| r);
    let d = dir("plain-write");
    let mut opener = b.clone();
    let r = Driver::<TcGate>::new(options(&d, true)).write(backup_c(), &mut opener, &mut b.clock());
    fs::remove_dir_all(&d).unwrap();
    assert!(matches!(r.unwrap(), Report::Written(_)));
}

#[test]
fn a_radio_read_container_writes_its_embedded_image() {
    let b = bench(|r| r.restarts_after(0));
    let file = container(&backup_c(), STATE_RADIO_READ);
    assert!(TcGate::backup_state(&file).unwrap().1);
    done_of(run(&b, "radio-read", &file).unwrap());
    assert_eq!(b.radio.borrow().image(), &backup_c()[..]);
}

#[test]
fn a_model_without_a_declaration_or_an_undeclared_item_is_refused_before_any_line() {
    let pack = Driver::<TcGate>::fns();
    let tc1a = held();
    for live in [true, false] {
        let b = bench(|r| r.restarts_after(0));
        let e = run_with(&pack, &b, "no-decl", live, &tc1a, &items()).unwrap_err();
        assert_eq!(e.code(), "restore-not-declared", "{e}");
        assert!(e.to_string().contains("TC1A"), "{e}");
        assert_eq!(failed_step(&e), None);
        assert!(b.opens().is_empty());
    }
    let b = bench(|r| r.restarts_after(0));
    let pairs = [("squelch", json!(4)), ("volume", json!(9))];
    let e = run_with(
        &declared_pack(),
        &b,
        "undeclared",
        true,
        &backup_c(),
        &pairs,
    )
    .unwrap_err();
    assert_eq!(e.code(), "restore-not-declared", "{e}");
    assert!(e.to_string().contains("volume"), "{e}");
    assert!(b.opens().is_empty());
}

#[test]
fn the_live_set_pre_checks_hold_before_any_line() {
    let pack = declared_pack();
    let cases: [(&[(&str, Value)], &str); 3] = [
        (&[("squelch", json!(4)), ("squelch", json!(3))], "live-keys"),
        (&[], "live-keys"),
        (&[("squelch", json!("loud"))], "pack"),
    ];
    for (pairs, code) in cases {
        let b = bench(|r| r.restarts_after(0));
        let e = run_with(&pack, &b, "keys", true, &backup_c(), pairs).unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        assert_eq!(failed_step(&e), None);
        assert!(b.opens().is_empty());
    }
    // a link item without its opt-in
    let mut pack = declared_pack();
    pack.live_set_options = no_opt_in;
    let pack = super::declared_tests::matching(pack, &[super::declared_tests::tc("TC1A")]);
    let b = bench(|r| r.restarts_after(0));
    let e = run_with(&pack, &b, "opt-in", false, &backup_c(), &items()).unwrap_err();
    assert_eq!(e.code(), "live-link-not-opted-in", "{e}");
    assert!(b.opens().is_empty());
}

fn no_opt_in(_: &Identity) -> LiveSetOptions {
    let o = TcGate::live_set_options(&declared());
    let link = o
        .link()
        .iter()
        .map(|l| LinkItem {
            opt_in: false,
            ..l.clone()
        })
        .collect();
    LiveSetOptions::new(o.temporary().to_vec(), link)
}

#[test]
fn an_unknown_image_is_image_unknown_at_the_write_step_and_a_bad_id_is_refused() {
    let b = bench(|r| r.restarts_after(0));
    let e = run(&b, "unknown", b"not an image").unwrap_err();
    assert_eq!(e.code(), "image-unknown", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
    let mut pack = declared_pack();
    pack.id = "Not An Id";
    let e = run_with(&pack, &b, "id", true, &backup_c(), &items()).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(b.opens().is_empty());
}

#[test]
fn a_dry_run_opens_nothing_and_plans_the_three_steps() {
    let b = bench(|r| r.restarts_after(0));
    let reversed = [("backlight", json!("high")), ("squelch", json!(4))];
    let pack = declared_pack();
    let r = run_with(&pack, &b, "dry", false, &backup_c(), &reversed).unwrap();
    assert!(b.opens().is_empty());
    assert!(b.sent().is_empty());
    let RestoreReport::DryRun(p) = r else {
        panic!("{r:?}")
    };
    let d = dir("dry-write");
    let mut opener = b.clone();
    let plain = Driver::<TcGate>::new(options(&d, false))
        .write(backup_c(), &mut opener, &mut b.clock())
        .unwrap();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(Report::DryRun(p.write.clone()), plain);
    assert_eq!((p.limit_ms, p.poll_ms), (2000, 100));
    let keys: Vec<&str> = p.live_set.pairs.iter().map(|(k, _)| k.as_str()).collect();
    assert_eq!(keys, ["squelch", "backlight"]);
    assert_eq!(p.temporary, ["squelch"]);
    let sessions: Vec<&str> = p.live_set.sessions.iter().map(|s| s.name).collect();
    assert_eq!(sessions.last(), Some(&"live-link"));
    assert_eq!(p.live_set.missing, ["live flag"]);
}

#[test]
fn an_interrupt_after_the_first_live_set_restores_and_sends_no_link_frame() {
    let b = bench(|r| r.restarts_after(0).interrupt_at_live_set(1));
    let e = run(&b, "interrupt-set", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "live-interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    assert_eq!(live_frames(&b), ["SQL 4\r", "SQL 2\r"]);
    assert_eq!(
        all(&b).last().unwrap(),
        "SQL?\r",
        "the restore is read back"
    );
    assert_eq!(
        e.error.restored(),
        Some(&[("squelch".to_string(), json!(2))][..])
    );
}

#[test]
fn an_interrupt_during_the_write_or_the_wait_sends_no_live_set_frame() {
    // raised before the run: the write and the wait go on, the live set does not start
    let b = bench(|r| r.restarts_after(0));
    b.radio
        .borrow()
        .interrupt_flag()
        .store(true, Ordering::SeqCst);
    let e = run(&b, "interrupt-early", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "live-interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    assert_eq!(e.error.restored(), Some(&[][..]));
    assert_eq!(b.radio.borrow().image(), &backup_c()[..]);
    assert!(live_frames(&b).is_empty());
    assert_eq!(b.opens().len(), 4);
    // raised during the wait, on the first probe
    let b = bench(|r| r.restarts_after(1));
    let flag = b.radio.borrow().interrupt_flag();
    let ident = ident().into_bytes();
    let seen = Cell::new(0);
    *b.hook.borrow_mut() = Some(Box::new(move |f: &SentFrame| {
        if f.bytes == ident {
            seen.set(seen.get() + 1);
            if seen.get() == 4 {
                flag.store(true, Ordering::SeqCst);
            }
        }
    }));
    let e = run(&b, "interrupt-wait", &backup_c()).unwrap_err();
    assert_eq!(e.code(), "live-interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    assert_eq!(probe_lines(&b), [4, 5]);
    assert!(live_frames(&b).is_empty());
}

fn no_write_gate(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    match path {
        GatePath::Write => Err(ProtoError::Spec {
            step: "gate".into(),
            message: "test".into(),
        }),
        _ => (Driver::<TcGate>::fns().gate)(path, identity, narrowed),
    }
}

fn no_probe_gate() -> Result<GateFn, ProtoError> {
    Err(ProtoError::Spec {
        step: "probe_gate".into(),
        message: "test".into(),
    })
}

#[test]
fn a_live_restore_whose_write_gate_cannot_be_built_is_refused_before_any_line() {
    let mut pack = declared_pack();
    pack.gate = no_write_gate;
    let b = bench(|r| r.restarts_after(0));
    let e = run_with(&pack, &b, "no-write-gate", true, &backup_c(), &items()).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert_eq!(failed_step(&e), None);
    assert!(b.opens().is_empty());
}

#[test]
fn a_probe_gate_that_cannot_be_built_ends_the_restart_step_before_a_probe() {
    let mut pack = declared_pack();
    pack.probe_gate = no_probe_gate;
    let b = bench(|r| r.restarts_after(0));
    let e = run_with(&pack, &b, "no-probe-gate", true, &backup_c(), &items()).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert_eq!(failed_step(&e), Some("restart"));
    assert_eq!(b.opens().len(), 3, "the write step is done, no probe line");
    assert!(live_frames(&b).is_empty());
}

#[test]
fn the_clock_leaf_takes_only_a_tick() {
    use super::step::{Core, Event, Output, Step};
    let mut core = Core::new(restore::tick());
    assert!(matches!(core.start(), Output::Step(Step::Clock)));
    match core.step(Event::Slept) {
        Output::End(Err(e)) => assert_eq!(e.code(), "io", "{e}"),
        _ => panic!("an answer that is not a tick ends the leaf"),
    }
    let mut core = Core::new(restore::tick());
    core.start();
    assert!(matches!(
        core.step(Event::Tick { now: 7 }),
        Output::End(Ok(7))
    ));
}

// ------------------------------------------------------------------ the interruptible restore (ADR 0033 WP14)

/// The caller's handle of the interruptible restore: raised from its `at`-th ask (from 1) on, as a caller's stays
/// raised. At each ask it notes the lines opened and the write-path frames sent so far.
struct Raise {
    bench: Bench,
    at: Option<usize>,
    asks: Vec<(usize, usize)>,
}

impl super::Interrupt for Raise {
    fn interrupted(&mut self) -> bool {
        self.asks
            .push((self.bench.opens().len(), self.bench.write_frames()));
        self.at.is_some_and(|at| self.asks.len() >= at)
    }
}

/// The declared pack with the interruptible table.
fn interruptible_pack() -> PackFns {
    PackFns {
        interruptible: true,
        ..declared_pack()
    }
}

/// What an interruptible restore left: its result, the asks, and the names of the files in the backup folder.
struct Raised {
    result: Result<RestoreReport, RestoreError>,
    asks: Vec<(usize, usize)>,
    files: Vec<String>,
}

/// An interruptible restore of the backup with the declared items, its handle raised from the `at`-th ask on.
fn run_raised(b: &Bench, name: &str, live: bool, at: Option<usize>) -> Raised {
    let d = dir(name);
    let mut raise = Raise {
        bench: b.clone(),
        at,
        asks: Vec::new(),
    };
    let mut opener = b.clone();
    let result = restore::run(
        &interruptible_pack(),
        &options(&d, live),
        false,
        &backup_c(),
        &items(),
        &mut opener,
        &mut b.clock(),
        &mut raise,
    );
    let mut files: Vec<String> = fs::read_dir(&d)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    fs::remove_dir_all(&d).unwrap();
    Raised {
        result,
        asks: raise.asks,
        files,
    }
}

/// The asks of an interruptible restore that nothing interrupts, on a radio that `radio` sets up.
fn asks_of(name: &str, radio: impl FnOnce(FakeRadio) -> FakeRadio) -> Vec<(usize, usize)> {
    let b = bench(radio);
    let r = run_raised(&b, &format!("asks-{name}"), true, None);
    done_of(r.result.unwrap());
    r.asks
}

/// The ask (from 1) that `pick` finds first among `asks`.
fn ask_where(asks: &[(usize, usize)], pick: impl Fn(usize, usize) -> bool) -> usize {
    asks.iter().position(|&(o, w)| pick(o, w)).unwrap() + 1
}

fn interrupted_at(r: &Raised, step: &str) {
    let e = r.result.as_ref().unwrap_err();
    assert_eq!(e.code(), "interrupted", "{e}");
    assert_eq!(failed_step(e), Some(step), "{e}");
}

#[test]
fn an_interruptible_restore_that_nothing_interrupts_is_the_plain_restore() {
    for restarts in [0, 2] {
        let plain_bench = bench(|r| r.restarts_after(restarts));
        let d = dir("same");
        let mut never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let mut opener = plain_bench.clone();
        let plain = restore::run(
            &declared_pack(),
            &options(&d, true),
            false,
            &backup_c(),
            &items(),
            &mut opener,
            &mut plain_bench.clock(),
            &mut never,
        );
        let mut plain_files: Vec<String> = fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        plain_files.sort();
        fs::remove_dir_all(&d).unwrap();
        let b = bench(|r| r.restarts_after(restarts));
        let r = run_raised(&b, "same", true, None);
        assert_eq!(r.result.as_ref().unwrap(), plain.as_ref().unwrap());
        assert_eq!(r.files, plain_files);
        assert_eq!(all(&b), all(&plain_bench));
        assert_eq!(b.received(), plain_bench.received());
        assert!(matches!(r.result, Ok(RestoreReport::Done(_))));
    }
    // a failed step keeps its code and its step
    let b = bench(|r| r.restarts_after(0).corrupt_after_write(300));
    let e = run_raised(&b, "same-failed", true, None)
        .result
        .unwrap_err();
    assert_eq!(e.code(), "readback-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
}

#[test]
fn an_interrupt_in_the_backup_read_ends_the_write_step_before_any_write_frame() {
    let b = bench(|r| r.restarts_after(0));
    let r = run_raised(&b, "int-backup", true, Some(1));
    interrupted_at(&r, "write");
    assert_eq!(r.asks, [(1, 0)]);
    assert_eq!(b.opens().len(), 1);
    assert_eq!(b.write_frames(), 0);
    assert!(probe_lines(&b).is_empty());
    assert_eq!(b.radio.borrow().image(), &held_c()[..]);
}

#[test]
fn an_interrupt_in_the_write_session_sends_no_further_write_frame_and_keeps_the_stored_files() {
    let asks = asks_of("2", |r| r.restarts_after(0));
    let at = ask_where(&asks, |opens, writes| opens == 2 && writes > 0);
    let b = bench(|r| r.restarts_after(0));
    let r = run_raised(&b, "int-write", true, Some(at));
    interrupted_at(&r, "write");
    assert_eq!(b.opens().len(), 2, "no read-back, no probe");
    // no write-path frame after the interrupt but the leave frame, when one is due
    assert!(b.write_frames() <= asks[at - 1].1 + 1);
    assert!(live_frames(&b).is_empty());
    assert_ne!(b.radio.borrow().image(), &backup_c()[..]);
    // the backup and the payload were stored before the write session, and stay
    let uninterrupted = {
        let b = bench(|r| r.restarts_after(0).never_restarts());
        let r = run_raised(&b, "int-write-files", true, None);
        assert_eq!(r.result.unwrap_err().code(), "restore-restart-timeout");
        r.files
    };
    assert!(!r.files.is_empty());
    assert_eq!(r.files, uninterrupted);
}

#[test]
fn after_the_last_write_frame_the_read_back_runs_and_the_restart_step_ends_before_any_probe() {
    let asks = asks_of("3", |r| r.restarts_after(0));
    // the first ask of the read-back, and the last ask of the write session (after its last block's answer)
    let read_back = ask_where(&asks, |opens, _| opens == 3);
    for at in [read_back, read_back - 1] {
        let b = bench(|r| r.restarts_after(0));
        let r = run_raised(&b, "int-after-write", true, Some(at));
        interrupted_at(&r, "restart");
        assert_eq!(b.radio.borrow().image(), &backup_c()[..]);
        assert_eq!(
            b.opens().len(),
            3,
            "backup, write, read-back; no probe line"
        );
        assert!(probe_lines(&b).is_empty());
        assert!(live_frames(&b).is_empty());
        // the read-back session ran in full: all its frames are read-path frames
        assert!(b
            .received()
            .iter()
            .filter(|(l, _)| *l == 3)
            .all(|(_, p)| *p == GatePath::Read));
        assert_eq!(on_line(&b, 3).len(), on_line(&b, 1).len());
    }
    // a read-back that differs keeps its own code
    let b = bench(|r| r.restarts_after(0).corrupt_after_write(300));
    let r = run_raised(&b, "int-mismatch", true, Some(read_back));
    let e = r.result.unwrap_err();
    assert_eq!(e.code(), "readback-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
}

#[test]
fn an_interrupt_during_the_restart_wait_starts_no_further_probe() {
    let asks = asks_of("4", |r| r.restarts_after(2));
    // the ask before the second probe: the first probe's line is open
    let at = ask_where(&asks, |opens, _| opens == 4);
    let b = bench(|r| r.restarts_after(2));
    let r = run_raised(&b, "int-wait", true, Some(at));
    interrupted_at(&r, "restart");
    assert_eq!(probe_lines(&b), [4]);
    assert_eq!(b.opens().len(), 4);
    assert!(live_frames(&b).is_empty());
}

#[test]
fn an_interrupt_at_the_start_of_the_live_set_is_live_interrupted_with_nothing_put_back() {
    let asks = asks_of("5", |r| r.restarts_after(0));
    let at = ask_where(&asks, |opens, _| opens == 4);
    let b = bench(|r| r.restarts_after(0));
    let r = run_raised(&b, "int-live-start", true, Some(at));
    let e = r.result.unwrap_err();
    assert_eq!(e.code(), "live-interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    assert_eq!(e.error.restored(), Some(&[][..]));
    assert_eq!(b.opens().len(), 4);
    assert!(live_frames(&b).is_empty());
}

#[test]
fn an_interrupt_inside_the_live_set_puts_back_and_reads_back_as_the_plain_restore() {
    let b = bench(|r| r.restarts_after(0).interrupt_at_live_set(1));
    let e = run_with(
        &interruptible_pack(),
        &b,
        "int-live-inside",
        true,
        &backup_c(),
        &items(),
    )
    .unwrap_err();
    assert_eq!(e.code(), "live-interrupted", "{e}");
    assert_eq!(failed_step(&e), Some("live-set"));
    assert_eq!(live_frames(&b), ["SQL 4\r", "SQL 2\r"]);
    assert_eq!(all(&b).last().unwrap(), "SQL?\r");
    assert_eq!(
        e.error.restored(),
        Some(&[("squelch".to_string(), json!(2))][..])
    );
}

#[test]
fn an_interruptible_dry_run_with_a_raised_handle_opens_nothing_and_plans_the_same() {
    let b = bench(|r| r.restarts_after(0));
    let raised = run_raised(&b, "int-dry", false, Some(1));
    assert!(raised.asks.is_empty(), "a dry run asks nothing");
    assert!(b.opens().is_empty());
    let b = bench(|r| r.restarts_after(0));
    let plain = run_with(
        &declared_pack(),
        &b,
        "int-dry",
        false,
        &backup_c(),
        &items(),
    );
    assert_eq!(raised.result.as_ref().unwrap(), plain.as_ref().unwrap());
    assert!(matches!(plain, Ok(RestoreReport::DryRun(_))));
}

#[test]
fn the_public_interruptible_entry_runs_the_pack_s_own_declarations_before_any_line() {
    // the toyclone TC-1 of the plan's size declares no restore: refused before any line, with the handle raised too
    let b = bench(|r| r.restarts_after(0));
    let d = dir("int-public");
    let mut up = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(true));
    let mut opener = b.clone();
    let e = Driver::<TcGate>::new(options(&d, true))
        .restore_interruptible(&backup_c(), &items(), &mut opener, &mut b.clock(), &mut up)
        .unwrap_err();
    fs::remove_dir_all(&d).unwrap();
    assert_eq!(e.code(), "restore-not-declared", "{e}");
    assert_eq!(failed_step(&e), None);
    assert!(b.opens().is_empty());
}

/// A machine double (ADR 0037): the wrapped machine, which sets one made-up event aside when it starts, as if it had
/// arrived then. Everything else is the wrapped machine's.
struct Eventful {
    inner: Box<dyn Machine>,
    pending: Vec<rigpack_proto::Event>,
}

/// The made-up event frame of the double.
const EVENT_FRAME: &[u8] = b"\x7e\x01EV\x7e";

impl Machine for Eventful {
    fn start(&mut self, now: rigpack_proto::Millis) -> Vec<Action> {
        self.pending.push(rigpack_proto::Event {
            id: "made-up".to_string(),
            frame: EVENT_FRAME.to_vec(),
            at: now,
        });
        self.inner.start(now)
    }

    fn feed(&mut self, bytes: &[u8], now: rigpack_proto::Millis) -> Vec<Action> {
        self.inner.feed(bytes, now)
    }

    fn tick(&mut self, now: rigpack_proto::Millis) -> Vec<Action> {
        self.inner.tick(now)
    }

    fn disconnected(&mut self) -> Vec<Action> {
        self.inner.disconnected()
    }

    fn purge(&self) -> Option<rigpack_proto::PurgeDecl> {
        self.inner.purge()
    }

    fn pause_before_send(&mut self) -> rigpack_proto::Millis {
        self.inner.pause_before_send()
    }

    fn take_repeat(&mut self) -> Option<rigpack_proto::Repeat> {
        self.inner.take_repeat()
    }

    fn take_events(&mut self) -> Vec<rigpack_proto::Event> {
        let mut events = self.inner.take_events();
        events.append(&mut self.pending);
        events
    }

    fn mode(&self) -> rigpack_proto::Mode {
        self.inner.mode()
    }

    fn leave_frame(&self) -> Option<rigpack_proto::LeaveFrame> {
        self.inner.leave_frame()
    }

    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        self.inner.accepts_leave_answer(bytes)
    }
}

fn eventful(inner: Result<Box<dyn Machine>, ProtoError>) -> Result<Box<dyn Machine>, ProtoError> {
    inner.map(|inner| {
        Box::new(Eventful {
            inner,
            pending: Vec::new(),
        }) as Box<dyn Machine>
    })
}

fn eventful_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    eventful((declared_pack().read)(identity))
}

fn eventful_write(
    identity: &Identity,
    image: rigpack_proto::ApprovedImage,
    values: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    eventful((declared_pack().write)(identity, image, values))
}

fn eventful_identify() -> Result<Box<dyn Machine>, ProtoError> {
    eventful((declared_pack().identify)())
}

fn eventful_get(identity: &Identity, keys: &[&str]) -> Result<Box<dyn Machine>, ProtoError> {
    eventful(declared_get(identity, keys))
}

fn eventful_set(
    identity: &Identity,
    pairs: &[(&str, Value)],
) -> Result<Box<dyn Machine>, ProtoError> {
    eventful(declared_set(identity, pairs))
}

/// The declared pack whose machines each set one event aside (the restart probes run the identify machine).
fn eventful_pack() -> PackFns {
    let mut pack = declared_pack();
    pack.read = eventful_read;
    pack.write = eventful_write;
    pack.identify = eventful_identify;
    pack.live_get = eventful_get;
    pack.live_set = eventful_set;
    pack
}

#[test]
fn a_restore_collects_the_events_of_every_session_in_order_and_changes_nothing_else() {
    let quiet = bench(|r| r.restarts_after(2));
    let plain = run_with(
        &declared_pack(),
        &quiet,
        "events",
        true,
        &backup_c(),
        &items(),
    );
    let loud = bench(|r| r.restarts_after(2));
    let (eventful, events) = super::step::collecting(|| {
        run_with(
            &eventful_pack(),
            &loud,
            "events",
            true,
            &backup_c(),
            &items(),
        )
    });
    // the steps, their results and the frames are those of the run without events
    assert_eq!(eventful.as_ref().unwrap(), plain.as_ref().unwrap());
    assert_eq!(all(&loud), all(&quiet));
    assert_eq!(loud.opens(), quiet.opens());
    // one event per session that heard the radio, in order, each with its session's name
    let sessions: Vec<&str> = events.iter().map(|e| e.session.as_str()).collect();
    assert_eq!(
        sessions,
        [
            "backup",
            "write",
            "read-back",
            "restart-probe",
            "restart-probe",
            "restart-probe",
            "backup",
            "live-get",
            "live-set",
            "live-restore",
            "live-read-back",
            "live-link",
        ]
    );
    assert!(events
        .iter()
        .all(|e| e.id == "made-up" && e.frame == EVENT_FRAME));
    let times: Vec<u64> = events.iter().map(|e| e.at_ms).collect();
    assert!(times.windows(2).all(|w| w[0] <= w[1]), "{times:?}");
}

#[test]
fn a_failed_restore_step_keeps_its_code_and_the_events_up_to_the_failure() {
    let quiet = bench(|r| r.restarts_after(0).corrupt_after_write(300));
    let plain = run(&quiet, "events-failed", &backup_c()).unwrap_err();
    let loud = bench(|r| r.restarts_after(0).corrupt_after_write(300));
    let (e, events) = super::step::collecting(|| {
        run_with(
            &eventful_pack(),
            &loud,
            "events-failed",
            true,
            &backup_c(),
            &items(),
        )
    });
    let e = e.unwrap_err();
    assert_eq!(e.code(), plain.code(), "{e}");
    assert_eq!(e.code(), "readback-mismatch", "{e}");
    assert_eq!(failed_step(&e), Some("write"));
    assert_eq!(all(&loud), all(&quiet));
    let sessions: Vec<&str> = events.iter().map(|e| e.session.as_str()).collect();
    assert_eq!(sessions, ["backup", "write", "read-back"]);
}

#[test]
fn the_driver_hands_out_the_events_of_its_last_run_and_a_refusal_has_none() {
    let b = bench(|r| r.restarts_after(0));
    let dd = dir("events-public");
    let mut opener = b.clone();
    let driver = Driver::<TcGate>::new(options(&dd, true));
    let e = driver
        .restore(
            &backup_c(),
            &items(),
            &mut opener,
            &mut b.clock(),
            &mut b.radio.borrow().interrupt_flag(),
        )
        .unwrap_err();
    fs::remove_dir_all(&dd).unwrap();
    assert_eq!(e.code(), "restore-not-declared", "{e}");
    assert!(driver.take_events().is_empty());
    // a run whose machines set nothing aside has an empty list, too
    driver.identify(&mut opener, &mut b.clock()).unwrap();
    assert!(driver.take_events().is_empty());
}

// ------------------------------------------------------------------ the radio-owned declaration check (R10.16)

/// The declared pack with a radio-owned hook left at its empty default while toyclone's dictionary declares the
/// section.
fn no_owned_hook_pack() -> PackFns {
    let mut pack = declared_pack();
    pack.radio_owned = rigpack_proto::RadioOwned::default;
    pack
}

#[test]
fn a_restore_with_a_hook_that_differs_from_the_dictionary_is_refused_at_the_write_step() {
    for live in [false, true] {
        let b = bench(|r| r.restarts_after(0));
        let before = b.radio.borrow().image().to_vec();
        let name = format!("owned-hook-{live}");
        let e = run_with(
            &no_owned_hook_pack(),
            &b,
            &name,
            live,
            &backup_c(),
            &items(),
        )
        .unwrap_err();
        assert_eq!(e.code(), "pack", "{e}");
        assert!(e.to_string().contains("radio_owned"), "{e}");
        assert_eq!(failed_step(&e), Some("write"), "live {live}");
        assert!(b.opens().is_empty(), "live {live}");
        assert!(b.sent().is_empty(), "live {live}");
        assert_eq!(b.radio.borrow().image(), &before[..], "live {live}");
    }
}

#[test]
fn a_restore_with_the_pack_s_own_hook_passes_the_check() {
    let b = bench(|r| r.restarts_after(0));
    let r = run_with(
        &declared_pack(),
        &b,
        "owned-hook-dry",
        false,
        &backup_c(),
        &items(),
    );
    assert!(matches!(r, Ok(RestoreReport::DryRun(_))), "{r:?}");
}

// ------------------------------------------------------------------ the restart probe keeps its gate (R10.22)

thread_local! {
    /// The bound the made-up probe machine of [`announcing_probe`] reports after its first answer.
    static PROBE_REPORT: Cell<Option<(&'static str, u64)>> = const { Cell::new(None) };
}

/// A toyclone block read of 32 bytes at 0.
fn block_read_frame() -> Vec<u8> {
    use rigpack_proto::BlockHooks;
    rigpack_pack_toyclone::proto::TcHooks.read_request(&rigpack_proto::Block {
        address: 0,
        length: 32,
    })
}

/// A made-up restart probe: the ident frame, then a block read; after the ident answer it reports
/// [`PROBE_REPORT`] as the bound an accepted answer announced.
struct AnnouncingProbe {
    batches: std::collections::VecDeque<Vec<Action>>,
    report: Option<(&'static str, u64)>,
    pending: Option<(&'static str, u64)>,
}

impl AnnouncingProbe {
    fn next(&mut self) -> Vec<Action> {
        self.pending = self.report.take();
        self.batches
            .pop_front()
            .unwrap_or_else(|| vec![Action::Done(rigpack_proto::Outcome::Completed)])
    }
}

impl Machine for AnnouncingProbe {
    fn start(&mut self, _: rigpack_proto::Millis) -> Vec<Action> {
        self.batches.pop_front().unwrap_or_default()
    }

    fn feed(&mut self, _: &[u8], _: rigpack_proto::Millis) -> Vec<Action> {
        self.next()
    }

    fn tick(&mut self, _: rigpack_proto::Millis) -> Vec<Action> {
        self.next()
    }

    fn disconnected(&mut self) -> Vec<Action> {
        Vec::new()
    }

    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.pending.take()
    }
}

fn announcing_probe() -> Result<Box<dyn Machine>, ProtoError> {
    let send = |frame: Vec<u8>| vec![Action::Send(frame), Action::Wait(1_000)];
    Ok(Box::new(AnnouncingProbe {
        batches: [send(ident().into_bytes()), send(block_read_frame())].into(),
        report: PROBE_REPORT.get(),
        pending: None,
    }))
}

#[test]
fn a_restart_probe_keeps_the_empty_session_gate_when_its_machine_reports_a_bound() {
    use rigpack_pack_toyclone::proto::IMAGE_LENGTH;
    // without a report and with one below the static bound: the probe's block read is refused and never sent
    for report in [None, Some((IMAGE_LENGTH, 64))] {
        PROBE_REPORT.set(report);
        let mut pack = declared_pack();
        pack.identify = announcing_probe;
        let b = bench(|r| r.restarts_after(0));
        let e = run_with(&pack, &b, "probe-bound", true, &backup_c(), &items()).unwrap_err();
        assert_eq!(e.code(), "gate-refused", "{report:?}: {e}");
        // the write ran; the last line is the probe's, on the read path, with the ident frame only
        assert_eq!(b.radio.borrow().image(), &backup_c()[..], "{report:?}");
        let last = b.opens().len();
        assert_eq!(on_line(&b, last), [ident()], "{report:?}");
        assert!(b
            .received()
            .iter()
            .filter(|(l, _)| *l == last)
            .all(|(_, p)| *p == GatePath::Read));
    }
    // the pack's read gate under the reported bound admits that block read: a rebuild into it would widen the gate
    let gate = (Driver::<TcGate>::fns().gate)(
        GatePath::Read,
        &super::flow::nobody(),
        &[(IMAGE_LENGTH, 64)],
    )
    .unwrap();
    assert!(gate.actions(vec![Action::Send(block_read_frame())]).is_ok());
}

fn declared_unknown(_: &str) -> rigpack_spec::ModelStatus {
    rigpack_spec::ModelStatus::Unknown
}

#[test]
fn a_restore_whose_hook_gives_a_better_status_than_the_version_dictionary_ends_its_write_step_with_pack(
) {
    // REQ-2 (R10.20): toyclone's hook says TC1A is verified; the double's version dictionary does not list it (ADR 0056)
    for live in [true, false] {
        let mut pack = declared_pack();
        pack.declared_status = declared_unknown;
        let b = bench(|r| r.restarts_after(0));
        let d = dir("better-status");
        let mut flag = b.radio.borrow().interrupt_flag();
        let mut opener = b.clone();
        let e = restore::run(
            &pack,
            &options(&d, live),
            false,
            &backup_c(),
            &items(),
            &mut opener,
            &mut b.clock(),
            &mut flag,
        )
        .unwrap_err();
        let saved = fs::read_dir(&d).unwrap().count();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(e.code(), "pack", "{e}");
        assert!(e.to_string().contains("model_access"), "{e}");
        assert_eq!(failed_step(&e), Some("write"));
        assert!(b.opens().is_empty() && b.sent().is_empty());
        assert_eq!(saved, 0);
    }
}
