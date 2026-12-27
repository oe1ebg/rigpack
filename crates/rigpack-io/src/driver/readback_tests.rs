//! The read-back refinements of the driver (P32; SPEC G3, R10): per-bit masks and commit-rewritten ranges that the
//! read-back compare tolerates and counts, the privileged read of a model with a secret view and the drift check
//! between the backup and the write. The declarations are made up and built in code; the toyclone fake radio holds the
//! image, and wrapped toyclone machines change what a read returns. Data-free: the images are built by the test bench.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::readback::gather;
use rigpack_proto::{
    Action, ApprovedImage, DriftCheck, DriverPack, GatePack, GatePath, Identity, Machine, Mask,
    Millis, Outcome, ProtoError, ReadMode, Readback, Rewritten, SecretView, Span, Tolerance,
    ToleranceKind,
};
use serde_json::Value;

use super::exchange::GateFn;
use super::link::Streams;
use super::session::{pump, StreamLines};
use super::step::Core;
use super::{flow, PackFns};
use crate::tests::bench::{edited, held, Bench};
use crate::{Driver, DriverError, DriverOptions, Report, SentFrame, Written};

/// The made-up diagnostic request of toyclone (its read-allowlist entry `rd_diagnostics`, opt-in `tc_diagnostics`).
const DIAGNOSTICS: &[u8] = b"TCDIAG?\r\n";
const OPT_IN: &str = "tc_diagnostics";
const ENTRY: &str = "rd_diagnostics";

thread_local! {
    static DECLS: RefCell<Readback> = RefCell::new(Readback::default());
    /// XOR changes of the second plan read of a run (the read-back of a write).
    static READ_FLIPS: RefCell<Vec<(usize, u8)>> = const { RefCell::new(Vec::new()) };
    /// XOR changes of the second privileged read of a run.
    static PRIVILEGED_FLIPS: RefCell<Vec<(usize, u8)>> = const { RefCell::new(Vec::new()) };
    /// What the drift machine returns: 0 equal reads, 1 a changed third byte after the command, 2 too few bytes.
    static DRIFT: Cell<u8> = const { Cell::new(0) };
    static READS: Cell<usize> = const { Cell::new(0) };
    static PRIVILEGED: Cell<usize> = const { Cell::new(0) };
    static DRIFTS: Cell<usize> = const { Cell::new(0) };
}

/// The test's declarations, counters reset.
fn declare(decls: Readback) {
    DECLS.with(|d| *d.borrow_mut() = decls);
    READ_FLIPS.with(|f| f.borrow_mut().clear());
    PRIVILEGED_FLIPS.with(|f| f.borrow_mut().clear());
    DRIFT.with(|d| d.set(0));
    READS.with(|c| c.set(0));
    PRIVILEGED.with(|c| c.set(0));
    DRIFTS.with(|c| c.set(0));
}

fn decls_of(_: &Identity) -> Readback {
    DECLS.with(|d| d.borrow().clone())
}

/// A toyclone read machine that may send the diagnostic request before its first frame and whose image outcome is
/// changed by `map`.
struct Wrapped {
    inner: Box<dyn Machine>,
    prefix: bool,
    map: Box<dyn Fn(Vec<u8>) -> Vec<u8>>,
}

impl Wrapped {
    fn out(&self, actions: Vec<Action>) -> Vec<Action> {
        actions
            .into_iter()
            .map(|a| match a {
                Action::Done(Outcome::Image(image)) => {
                    Action::Done(Outcome::Image((self.map)(image)))
                }
                a => a,
            })
            .collect()
    }
}

impl Machine for Wrapped {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        let mut actions = self.inner.start(now);
        if self.prefix {
            let first = actions
                .iter()
                .position(|a| matches!(a, Action::Send(_)))
                .unwrap_or(actions.len());
            actions.insert(first, Action::Send(DIAGNOSTICS.to_vec()));
        }
        self.out(actions)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let a = self.inner.feed(bytes, now);
        self.out(a)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let a = self.inner.tick(now);
        self.out(a)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        let a = self.inner.disconnected();
        self.out(a)
    }
}

fn flipped(flips: Vec<(usize, u8)>) -> Box<dyn Fn(Vec<u8>) -> Vec<u8>> {
    Box::new(move |mut image| {
        for (at, x) in &flips {
            image[*at] ^= x;
        }
        image
    })
}

/// The plan read: its second build of a run returns the image with [`READ_FLIPS`].
fn plan_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    let n = READS.with(|c| c.replace(c.get() + 1) + 1);
    let flips = match n {
        2 => READ_FLIPS.with(|f| f.borrow().clone()),
        _ => Vec::new(),
    };
    Ok(Box::new(Wrapped {
        inner: TcGate::read_machine(identity)?,
        prefix: false,
        map: flipped(flips),
    }))
}

/// The privileged read: the diagnostic request, then the plan read; its second build returns [`PRIVILEGED_FLIPS`].
fn privileged_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    let n = PRIVILEGED.with(|c| c.replace(c.get() + 1) + 1);
    let flips = match n {
        2 => PRIVILEGED_FLIPS.with(|f| f.borrow().clone()),
        _ => Vec::new(),
    };
    Ok(Box::new(Wrapped {
        inner: TcGate::read_machine(identity)?,
        prefix: true,
        map: flipped(flips),
    }))
}

/// The drift machine: the diagnostic request and a read; its image is the declared ranges twice, as [`DRIFT`] says.
fn drift_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    DRIFTS.with(|c| c.set(c.get() + 1));
    let ranges = decls_of(identity).drift_check().unwrap().ranges.clone();
    let mode = DRIFT.with(Cell::get);
    Ok(Box::new(Wrapped {
        inner: TcGate::read_machine(identity)?,
        prefix: true,
        map: Box::new(move |image| {
            let before = gather(&image, &ranges);
            let mut after = before.clone();
            match mode {
                0 => {}
                1 => after[2] ^= 0x01,
                _ => after.truncate(1),
            }
            [before, after].concat()
        }),
    }))
}

fn no_read(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a model with a secret view never runs the plan read")
}

fn read_gate_only(
    path: GatePath,
    identity: &Identity,
    narrowed: &[(&'static str, u64)],
) -> Result<GateFn, ProtoError> {
    assert_eq!(path, GatePath::Read, "a read builds no write-path gate");
    (Driver::<TcGate>::fns().gate)(path, identity, narrowed)
}

fn no_write(
    _: &Identity,
    _: ApprovedImage,
    _: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a read never calls the write factory")
}

/// The toyclone table with the test's declarations and machines.
fn hooks() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.readback = decls_of;
    pack.read = plan_read;
    pack.privileged_read = privileged_read;
    pack.drift = drift_read;
    pack
}

/// [`hooks`] with a protocol text that declares what its hooks return (R10.17).
fn pack() -> PackFns {
    super::declared_tests::matching(hooks(), &[super::declared_tests::tc("TC1A")])
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-readback-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(dir: &Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(dir.to_path_buf()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        all_blocks: false,
        sources: None,
        allow_unverified: false,
        clone: false,
        allow_secret_change: false,
        operator_values: Default::default(),
        expected_plan: None,
    }
}

/// A write of the edited image through the session core and its native pump.
fn write_on(pack: PackFns, b: &Bench, name: &str, live: bool) -> Result<Report, DriverError> {
    let dir = folder(name);
    let core = Core::new(flow::write(pack, options(&dir, live), edited(), None));
    let mut opener = b.clone();
    let r = pump(
        core,
        &mut StreamLines(&mut Streams(&mut opener)),
        &mut b.clock(),
    );
    let images = fs::read_dir(&dir)
        .unwrap()
        .filter(|e| e.as_ref().unwrap().path().extension().unwrap() == "img")
        .count();
    if live && !matches!(&r, Err(DriverError::Pack(_))) {
        assert_eq!(images, 1, "the backup was stored: {r:?}");
    }
    fs::remove_dir_all(&dir).unwrap();
    r
}

fn written(r: Result<Report, DriverError>) -> Written {
    match r {
        Ok(Report::Written(w)) => w,
        other => panic!("{other:?}"),
    }
}

fn bench() -> Bench {
    Bench::new(FakeRadio::new(held()))
}

fn mask(key: &str, offset: usize, mask: &[u8]) -> Mask {
    Mask {
        key: key.into(),
        offset,
        mask: mask.to_vec(),
    }
}

fn range(key: &str, offset: usize, size: usize) -> Rewritten {
    Rewritten {
        key: key.into(),
        span: Span { offset, size },
    }
}

fn tolerance(
    kind: ToleranceKind,
    key: &str,
    offset: usize,
    size: usize,
    count: usize,
) -> Tolerance {
    Tolerance {
        kind,
        key: key.into(),
        offset,
        size,
        count,
    }
}

/// A mask at 120 (`[0x0F, 0x80]`) and two rewritten ranges, 1698+4 and 1702+2.
fn masks_and_ranges() -> Readback {
    Readback::new(
        vec![mask("m", 120, &[0x0F, 0x80])],
        vec![range("stamp", 1698, 4), range("spare", 1702, 2)],
        None,
        None,
    )
}

fn drift_check(opt_in: &str) -> Readback {
    Readback::new(
        Vec::new(),
        Vec::new(),
        None,
        Some(DriftCheck {
            key: "drift".into(),
            ranges: vec![Span {
                offset: 64,
                size: 8,
            }],
            opt_in: opt_in.into(),
            entry: ENTRY.into(),
        }),
    )
}

fn secret_view() -> Readback {
    Readback::new(
        Vec::new(),
        Vec::new(),
        Some(SecretView {
            key: "secret".into(),
            ranges: vec![Span {
                offset: 300,
                size: 4,
            }],
            fill: 0xFF,
            opt_in: OPT_IN.into(),
            entries: vec![ENTRY.into()],
        }),
        None,
    )
}

fn read_allowlist() -> BTreeSet<String> {
    let v: Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
    v["read_allowlist"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["id"].as_str().unwrap().to_string())
        .collect()
}

/// The frames sent on line `n` (from 1).
fn on_line(b: &Bench, n: usize) -> Vec<SentFrame> {
    let mut line = 0;
    let mut out = Vec::new();
    for e in b.events.borrow().iter() {
        match e {
            crate::tests::bench::Ev::Open(_) => line += 1,
            crate::tests::bench::Ev::Send(_, f) if line == n => out.push(f.clone()),
            _ => {}
        }
    }
    out
}

fn mismatch(e: DriverError) -> (usize, u8, u8) {
    match e {
        DriverError::ReadbackMismatch {
            offset,
            expected,
            read,
            ..
        } => (offset, expected, read),
        other => panic!("{other:?}"),
    }
}

// ------------------------------------------------------------------ masks and rewritten ranges

#[test]
fn a_masked_bit_and_a_rewritten_byte_are_tolerated_and_counted() {
    declare(masks_and_ranges());
    READ_FLIPS.with(|f| *f.borrow_mut() = vec![(120, 0x05), (1699, 0xFF)]);
    let w = written(write_on(pack(), &bench(), "tolerated", true));
    assert_eq!(
        w.readback_tolerance,
        vec![
            tolerance(ToleranceKind::Mask, "m", 120, 2, 1),
            tolerance(ToleranceKind::CommitRewritten, "stamp", 1698, 4, 1),
            tolerance(ToleranceKind::CommitRewritten, "spare", 1702, 2, 0),
        ]
    );
    assert_eq!(READS.with(Cell::get), 2);
}

#[test]
fn a_declared_range_the_radio_did_not_rewrite_counts_zero() {
    declare(masks_and_ranges());
    let w = written(write_on(pack(), &bench(), "zero", true));
    assert!(w.readback_tolerance.iter().all(|t| t.count == 0));
    assert_eq!(w.readback_tolerance.len(), 3);
}

#[test]
fn a_differing_bit_outside_a_mask_fails_the_read_back() {
    declare(masks_and_ranges());
    // the mask byte at 121 is 0x80: bit 0 lies outside it
    READ_FLIPS.with(|f| *f.borrow_mut() = vec![(121, 0x81)]);
    let e = write_on(pack(), &bench(), "outside-mask", true).unwrap_err();
    assert_eq!(e.code(), "readback-mismatch");
    let x = edited()[121];
    assert_eq!(mismatch(e), (121, x, x ^ 0x81));
}

#[test]
fn a_byte_just_outside_a_rewritten_range_fails_the_read_back() {
    for at in [1697, 1704] {
        declare(masks_and_ranges());
        READ_FLIPS.with(|f| *f.borrow_mut() = vec![(at, 0x10)]);
        let e = write_on(pack(), &bench(), &format!("outside-range-{at}"), true).unwrap_err();
        let x = edited()[at];
        assert_eq!(mismatch(e), (at, x, x ^ 0x10));
    }
}

#[test]
fn a_volatile_byte_is_never_counted_as_a_tolerance() {
    let volatile = FakeRadio::new(held()).volatile_offset().unwrap();
    declare(Readback::new(
        vec![mask("m", volatile, &[0xFF])],
        vec![range("r", volatile + 1, 1)],
        None,
        None,
    ));
    READ_FLIPS.with(|f| *f.borrow_mut() = vec![(volatile, 0xFF), (volatile + 1, 0xFF)]);
    let w = written(write_on(pack(), &bench(), "volatile", true));
    assert_eq!(
        w.readback_tolerance,
        vec![
            tolerance(ToleranceKind::Mask, "m", volatile, 1, 0),
            tolerance(ToleranceKind::CommitRewritten, "r", volatile + 1, 1, 0),
        ]
    );
}

#[test]
fn a_pack_without_declarations_reports_an_empty_list_and_runs_as_before() {
    declare(Readback::default());
    let b = bench();
    let w = written(write_on(pack(), &b, "none", true));
    assert!(w.readback_tolerance.is_empty());
    assert_eq!(b.opens().len(), 3);
    assert_eq!(PRIVILEGED.with(Cell::get) + DRIFTS.with(Cell::get), 0);
    // the kit default declares nothing (the compat doubles keep the default readback hook)
    let id = TcGate::identity(&held()).unwrap();
    assert!(crate::tests::doubles::TcPairAsIs::readback(&id).is_empty());
    assert!(Readback::default().is_empty());
}

// ------------------------------------------------------------------ the drift check

#[test]
fn a_drift_check_that_sees_a_change_refuses_before_any_write_path_frame() {
    declare(drift_check(OPT_IN));
    DRIFT.with(|d| d.set(1));
    let b = bench();
    let e = write_on(pack(), &b, "drift", true).unwrap_err();
    assert_eq!(e.code(), "drift-detected");
    assert_eq!(crate::report::exit_of_code(e.code()), 4);
    let x = held()[66];
    assert!(
        matches!(e, DriverError::DriftDetected { offset: 66, before, after } if before == x && after == x ^ 1),
        "{e:?}"
    );
    assert_eq!(b.write_frames(), 0);
    // the backup line and the drift-check line; no write session
    assert_eq!(b.opens().len(), 2);
    let drift = on_line(&b, 2);
    assert!(drift.iter().all(|f| f.path == GatePath::Read));
    assert_eq!(drift[0].entry, ENTRY);
}

#[test]
fn equal_drift_reads_let_the_write_go_on() {
    declare(drift_check(OPT_IN));
    let b = bench();
    let w = written(write_on(pack(), &b, "no-drift", true));
    assert!(w.readback_tolerance.is_empty());
    assert_eq!(DRIFTS.with(Cell::get), 1);
    // backup, drift check, write, read-back
    assert_eq!(b.opens().len(), 4);
    let allowlist = read_allowlist();
    for f in on_line(&b, 2) {
        assert_eq!(f.path, GatePath::Read);
        assert!(allowlist.contains(&f.entry), "{}", f.entry);
    }
    assert!(on_line(&b, 3).iter().any(|f| f.path == GatePath::Write));
    assert!(on_line(&b, 1)
        .iter()
        .chain(&on_line(&b, 4))
        .all(|f| f.entry != ENTRY));
}

#[test]
fn a_drift_machine_with_another_outcome_is_a_pack_error_before_the_write() {
    declare(drift_check(OPT_IN));
    DRIFT.with(|d| d.set(2));
    let b = bench();
    let e = write_on(pack(), &b, "drift-short", true).unwrap_err();
    assert!(
        matches!(&e, DriverError::Pack(ProtoError::Spec { step, .. }) if step == "drift-check"),
        "{e:?}"
    );
    assert_eq!(b.write_frames(), 0);
}

#[test]
fn a_pack_without_a_drift_machine_or_with_an_undeclared_opt_in_is_a_pack_error() {
    declare(drift_check(OPT_IN));
    let mut p = pack();
    p.drift = TcGate::drift_machine;
    let b = bench();
    let e = write_on(p, &b, "drift-none", true).unwrap_err();
    assert_eq!(e.code(), "pack", "{e:?}");
    assert_eq!(b.write_frames(), 0);

    // an undeclared opt-in cannot be in a dictionary that loads: the declaration check refuses the hook before any
    // line opens (R10.16)
    declare(drift_check("tc_undeclared"));
    let b = bench();
    let e = write_on(hooks(), &b, "drift-opt-in", true).unwrap_err();
    assert_eq!(e.code(), "pack", "{e:?}");
    assert!(e.to_string().contains("readback"), "{e}");
    assert_eq!(DRIFTS.with(Cell::get), 0);
    assert!(b.opens().is_empty());
}

#[test]
fn a_failed_drift_check_session_ends_the_run_before_the_write() {
    declare(drift_check(OPT_IN));
    let b = bench().knobs(|k| k.silent_opens = vec![2]);
    let e = write_on(pack(), &b, "drift-silent", true).unwrap_err();
    assert!(
        matches!(
            &e,
            DriverError::MachineFailed {
                session: "drift-check",
                ..
            }
        ),
        "{e:?}"
    );
    assert_eq!(b.write_frames(), 0);
    assert_eq!(b.opens().len(), 2);
}

#[test]
fn the_dry_run_of_a_drift_check_model_plans_the_drift_check_session_and_opens_nothing() {
    declare(drift_check(OPT_IN));
    let b = bench();
    let plan = match write_on(pack(), &b, "drift-dry", false) {
        Ok(Report::DryRun(p)) => p,
        other => panic!("{other:?}"),
    };
    let names: Vec<&str> = plan.sessions.iter().map(|s| s.name).collect();
    assert_eq!(names, ["backup", "drift-check", "write", "read-back"]);
    let blocks = super::block_plan_of(TcGate::PROTOCOL).unwrap();
    let holding = blocks
        .read
        .iter()
        .filter(|k| (k.address as usize) < 72 && 64 < k.address as usize + k.length)
        .count();
    assert!(holding > 0 && holding < blocks.read.len());
    assert_eq!(plan.sessions[1].path, GatePath::Read);
    assert_eq!(plan.sessions[1].read_blocks, 2 * holding);
    assert_eq!(plan.sessions[1].write_blocks, 0);
    assert!(b.opens().is_empty());

    declare(Readback::default());
    let plan = match write_on(pack(), &b, "drift-dry-none", false) {
        Ok(Report::DryRun(p)) => p,
        other => panic!("{other:?}"),
    };
    let names: Vec<&str> = plan.sessions.iter().map(|s| s.name).collect();
    assert_eq!(names, ["backup", "write", "read-back"]);
    assert!(b.opens().is_empty());
}

// ------------------------------------------------------------------ the secret view

#[test]
fn the_privileged_read_uses_only_read_path_entries_and_no_write_path_gate() {
    declare(secret_view());
    let mut p = pack();
    p.read = no_read;
    p.write = no_write;
    p.gate = read_gate_only;
    let dir = folder("privileged-read");
    let identity = TcGate::identity(&held()).unwrap();
    let core = Core::new(flow::read(
        p,
        options(&dir, false),
        identity,
        None,
        ReadMode::Plan,
    ));
    let b = bench();
    let read = pump(
        core,
        &mut StreamLines(&mut Streams(&mut b.clone())),
        &mut b.clock(),
    )
    .unwrap();
    fs::remove_dir_all(&dir).unwrap();
    assert_eq!(read.image, held());
    assert_eq!(PRIVILEGED.with(Cell::get), 1);
    let allowlist = read_allowlist();
    let sent = b.sent();
    assert_eq!(sent[0].entry, ENTRY);
    for f in &sent {
        assert_eq!(f.path, GatePath::Read);
        assert!(allowlist.contains(&f.entry), "{}", f.entry);
    }
}

#[test]
fn a_write_of_a_secret_view_model_backs_up_and_reads_back_with_the_privileged_read() {
    declare(secret_view());
    let mut p = pack();
    p.read = no_read;
    let b = bench();
    let w = written(write_on(p, &b, "privileged-write", true));
    assert!(w.readback_tolerance.is_empty());
    assert_eq!(PRIVILEGED.with(Cell::get), 2);
    let diagnostics: Vec<SentFrame> = b.sent().into_iter().filter(|f| f.entry == ENTRY).collect();
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics.iter().all(|f| f.path == GatePath::Read));
    assert!(on_line(&b, 2).iter().all(|f| f.entry != ENTRY));
}

#[test]
fn a_secret_range_difference_fails_the_read_back() {
    declare(secret_view());
    PRIVILEGED_FLIPS.with(|f| *f.borrow_mut() = vec![(301, 0x01)]);
    let e = write_on(pack(), &bench(), "secret-differs", true).unwrap_err();
    let x = edited()[301];
    assert_eq!(mismatch(e), (301, x, x ^ 0x01));
}

#[test]
fn a_privileged_read_whose_opt_in_gate_cannot_be_built_is_a_pack_error() {
    let mut view = secret_view();
    view = Readback::new(
        Vec::new(),
        Vec::new(),
        view.secret_view().cloned().map(|s| SecretView {
            opt_in: "tc_undeclared".into(),
            ..s
        }),
        None,
    );
    declare(view);
    // the declaration check refuses the hook before any line opens: no dictionary that loads declares it (R10.16)
    let b = bench();
    let e = write_on(hooks(), &b, "secret-opt-in", true).unwrap_err();
    assert_eq!(e.code(), "pack", "{e:?}");
    assert!(e.to_string().contains("readback"), "{e}");
    assert!(b.sent().is_empty());
    assert!(b.opens().is_empty());
}
