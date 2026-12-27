//! The verification read of the driver (schema 0.3.29, ADR 0039; SPEC G3, R10): one more read-path session after the
//! read-back whose bytes replace the declared ranges and are compared exactly. The declarations are made up and built
//! in code; the toyclone fake radio holds the image, and a wrapped toyclone read machine plays the verification read.
//! Data-free: the images are built by the test bench.

use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::readback::gather;
use rigpack_proto::{
    Action, DriverPack, GatePack, GatePath, Identity, Machine, Mask, Millis, Outcome, ProtoError,
    Readback, Rewritten, Span, VerificationRead,
};
use serde_json::Value;

use super::link::Streams;
use super::session::{pump, StreamLines};
use super::step::Core;
use super::{flow, PackFns};
use crate::tests::bench::{edited, held, Bench, Ev};
use crate::{Driver, DriverError, DriverOptions, Report, SentFrame, Written};

/// The made-up diagnostic request of toyclone (its read-allowlist entry `rd_diagnostics`, opt-in `tc_diagnostics`).
const DIAGNOSTICS: &[u8] = b"TCDIAG?\r\n";
const OPT_IN: &str = "tc_diagnostics";
const ENTRY: &str = "rd_diagnostics";
/// The replaced range of the test's verification read; a mask and a rewritten range cover it as well.
const AT: usize = 120;
const SIZE: usize = 8;

/// What the verification machine returns.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// The declared ranges as the radio holds them.
    Clean,
    /// The declared ranges with the third byte changed.
    Changed,
    /// One byte too few.
    Short,
    /// One byte too many.
    Long,
}

thread_local! {
    static DECLS: RefCell<Readback> = RefCell::new(Readback::default());
    static MODE: Cell<Mode> = const { Cell::new(Mode::Clean) };
    /// XOR changes of the second plan read of a run (the read-back of a write).
    static READ_FLIPS: RefCell<Vec<(usize, u8)>> = const { RefCell::new(Vec::new()) };
    static READS: Cell<usize> = const { Cell::new(0) };
    static VERIFICATIONS: Cell<usize> = const { Cell::new(0) };
}

fn declare(decls: Readback, mode: Mode) {
    DECLS.with(|d| *d.borrow_mut() = decls);
    MODE.with(|m| m.set(mode));
    READ_FLIPS.with(|f| f.borrow_mut().clear());
    READS.with(|c| c.set(0));
    VERIFICATIONS.with(|c| c.set(0));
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

/// The plan read: its second build of a run (the read-back) returns the image with [`READ_FLIPS`].
fn plan_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    let n = READS.with(|c| c.replace(c.get() + 1) + 1);
    let flips = match n {
        2 => READ_FLIPS.with(|f| f.borrow().clone()),
        _ => Vec::new(),
    };
    Ok(Box::new(Wrapped {
        inner: TcGate::read_machine(identity)?,
        prefix: false,
        map: Box::new(move |mut image| {
            for (at, x) in &flips {
                image[*at] ^= x;
            }
            image
        }),
    }))
}

/// The verification read: the diagnostic request and a read; its image is the declared ranges, as [`MODE`] says.
fn verification_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    VERIFICATIONS.with(|c| c.set(c.get() + 1));
    let ranges = decls_of(identity)
        .verification_read()
        .unwrap()
        .ranges
        .clone();
    let mode = MODE.with(Cell::get);
    Ok(Box::new(Wrapped {
        inner: TcGate::read_machine(identity)?,
        prefix: true,
        map: Box::new(move |image| {
            let mut bytes = gather(&image, &ranges);
            match mode {
                Mode::Clean => {}
                Mode::Changed => bytes[2] ^= 0x01,
                Mode::Short => {
                    bytes.pop();
                }
                Mode::Long => bytes.push(0),
            }
            bytes
        }),
    }))
}

fn no_verification(_: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a model without a verification read never builds its machine")
}

/// The toyclone table with the test's declarations and machines.
fn hooks() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.readback = decls_of;
    pack.read = plan_read;
    pack.verification = verification_read;
    pack
}

/// [`hooks`] with a protocol text that declares what its hooks return (R10.17).
fn pack() -> PackFns {
    super::declared_tests::matching(hooks(), &[super::declared_tests::tc("TC1A")])
}

/// A verification read of `AT..AT+SIZE` with `opt_in`, and a mask and a rewritten range that cover the same bytes.
fn verifying(opt_in: &str) -> Readback {
    Readback::new(
        vec![Mask {
            key: "m".into(),
            offset: AT,
            mask: vec![0xFF; SIZE],
        }],
        vec![Rewritten {
            key: "r".into(),
            span: Span {
                offset: AT + SIZE,
                size: 4,
            },
        }],
        None,
        None,
    )
    .with_verification(
        Some(VerificationRead {
            key: "v".into(),
            opt_in: opt_in.into(),
            entries: vec![ENTRY.into()],
            ranges: vec![Span {
                offset: AT,
                size: SIZE,
            }],
        }),
        Vec::new(),
    )
}

/// The same tolerances without a verification read.
fn tolerances_only() -> Readback {
    Readback::new(
        vec![Mask {
            key: "m".into(),
            offset: AT,
            mask: vec![0xFF; SIZE],
        }],
        vec![Rewritten {
            key: "r".into(),
            span: Span {
                offset: AT + SIZE,
                size: 4,
            },
        }],
        None,
        None,
    )
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-verification-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// The live options with the run's switches; none of them reaches the verification read.
fn options(dir: &Path, switches: [bool; 3]) -> DriverOptions {
    let [all_blocks, allow_unverified, allow_secret_change] = switches;
    DriverOptions {
        live: true,
        backup_dir: Some(dir.to_path_buf()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        all_blocks,
        sources: None,
        allow_unverified,
        clone: false,
        allow_secret_change,
        operator_values: Default::default(),
        expected_plan: None,
    }
}

/// A live write of the edited image through the session core and its native pump.
fn write_with(
    pack: PackFns,
    b: &Bench,
    name: &str,
    switches: [bool; 3],
) -> Result<Report, DriverError> {
    let dir = folder(name);
    let core = Core::new(flow::write(pack, options(&dir, switches), edited(), None));
    let mut opener = b.clone();
    let r = pump(
        core,
        &mut StreamLines(&mut Streams(&mut opener)),
        &mut b.clock(),
    );
    fs::remove_dir_all(&dir).unwrap();
    r
}

fn write_on(pack: PackFns, b: &Bench, name: &str) -> Result<Report, DriverError> {
    write_with(pack, b, name, [false; 3])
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
            Ev::Open(_) => line += 1,
            Ev::Send(_, f) if line == n => out.push(f.clone()),
            _ => {}
        }
    }
    out
}

/// The read-back failed: anything but a success.
fn failed_read_back(r: Result<Report, DriverError>) -> DriverError {
    match r {
        Err(e) => e,
        Ok(report) => panic!("a failed verification read ended as {report:?}"),
    }
}

// ------------------------------------------------------------------ a clean verification read

#[test]
fn a_clean_verification_read_runs_once_after_the_read_back_on_its_own_read_path_line() {
    declare(verifying(OPT_IN), Mode::Clean);
    let b = bench();
    let w = written(write_on(pack(), &b, "clean"));
    assert_eq!(VERIFICATIONS.with(Cell::get), 1);
    assert_eq!(READS.with(Cell::get), 2);
    // backup, write, read-back, verification
    assert_eq!(b.opens().len(), 4);
    let allowlist = read_allowlist();
    let verification = on_line(&b, 4);
    assert_eq!(verification[0].entry, ENTRY);
    for f in &verification {
        assert_eq!(f.path, GatePath::Read);
        assert!(allowlist.contains(&f.entry), "{}", f.entry);
    }
    // the diagnostic request belongs to the verification read only
    for n in 1..=3 {
        assert!(on_line(&b, n).iter().all(|f| f.entry != ENTRY), "line {n}");
    }
    // the write report keeps its tolerance entries
    assert_eq!(w.readback_tolerance.len(), 2);
    assert!(w.readback_tolerance.iter().all(|t| t.count == 0));
}

#[test]
fn the_verification_bytes_replace_the_read_back_in_the_declared_ranges() {
    // the read-back differs inside the replaced range; the verification read returns the approved bytes
    declare(verifying(OPT_IN), Mode::Clean);
    READ_FLIPS.with(|f| *f.borrow_mut() = vec![(AT + 1, 0xFF)]);
    let w = written(write_on(pack(), &bench(), "replaced"));
    // the replaced byte is compared from the verification read, so no tolerance counts it
    assert!(w.readback_tolerance.iter().all(|t| t.count == 0));
}

// ------------------------------------------------------------------ a mismatch

#[test]
fn a_verification_byte_that_differs_fails_the_read_back_though_a_mask_covers_it() {
    declare(verifying(OPT_IN), Mode::Changed);
    let b = bench();
    let e = failed_read_back(write_on(pack(), &b, "changed"));
    assert_eq!(e.code(), "readback-mismatch");
    let x = edited()[AT + 2];
    assert!(
        matches!(e, DriverError::ReadbackMismatch { offset, expected, read, .. }
            if offset == AT + 2 && expected == x && read == x ^ 0x01),
        "{e:?}"
    );
    assert!(e.to_string().contains(&format!("{:#06x}", AT + 2)), "{e}");
    assert_eq!(b.opens().len(), 4);
}

#[test]
fn the_mask_alone_would_have_tolerated_the_same_byte() {
    // the same difference in the normal read-back of a model without a verification read is tolerated by the mask
    declare(tolerances_only(), Mode::Clean);
    READ_FLIPS.with(|f| *f.borrow_mut() = vec![(AT + 2, 0x01)]);
    let mut p = pack();
    p.verification = no_verification;
    let w = written(write_on(p, &bench(), "mask-only"));
    assert_eq!(w.readback_tolerance[0].count, 1);
}

// ------------------------------------------------------------------ a failed, short or interrupted read

#[test]
fn a_short_or_long_verification_read_is_a_failed_read_back() {
    for (mode, name) in [(Mode::Short, "short"), (Mode::Long, "long")] {
        declare(verifying(OPT_IN), mode);
        let e = failed_read_back(write_on(pack(), &bench(), name));
        assert!(
            matches!(&e, DriverError::Pack(ProtoError::Spec { step, .. }) if step == "verification"),
            "{e:?}"
        );
    }
}

#[test]
fn a_verification_session_that_never_answers_is_a_failed_read_back() {
    declare(verifying(OPT_IN), Mode::Clean);
    let b = bench().knobs(|k| k.silent_opens = vec![4]);
    let e = failed_read_back(write_on(pack(), &b, "silent"));
    assert!(
        matches!(
            &e,
            DriverError::MachineFailed {
                session: "verification",
                ..
            }
        ),
        "{e:?}"
    );
}

#[test]
fn a_verification_line_that_fails_to_open_is_a_failed_read_back() {
    declare(verifying(OPT_IN), Mode::Clean);
    let b = bench();
    // the write's reconnect is the third open attempt; the verification line is the fourth
    let b = b.knobs(|k| k.fail_opens = vec![4]);
    let e = failed_read_back(write_on(pack(), &b, "no-line"));
    assert_eq!(e.code(), "io", "{e:?}");
}

#[test]
fn a_verification_read_cut_off_by_a_disconnect_is_a_failed_read_back() {
    declare(verifying(OPT_IN), Mode::Clean);
    let clean = bench();
    written(write_on(pack(), &clean, "count"));
    let before: usize = (1..=3).map(|n| on_line(&clean, n).len()).sum();
    assert!(on_line(&clean, 4).len() > 1);
    // the second frame of the verification read fails with a disconnect
    declare(verifying(OPT_IN), Mode::Clean);
    let b = bench().knobs(move |k| k.disconnect_sends = vec![before + 1]);
    let e = failed_read_back(write_on(pack(), &b, "cut"));
    assert_ne!(e.code(), "readback-mismatch", "{e:?}");
    assert_eq!(VERIFICATIONS.with(Cell::get), 1);
}

#[test]
fn a_pack_without_a_verification_machine_or_with_an_undeclared_opt_in_fails_the_read_back() {
    declare(verifying(OPT_IN), Mode::Clean);
    let mut p = pack();
    p.verification = TcGate::verification_machine;
    // the identity of the held image declares no verification read in the pack itself
    let e = failed_read_back(write_on(p, &bench(), "no-machine"));
    assert_eq!(e.code(), "pack", "{e:?}");

    // an undeclared opt-in cannot be in a dictionary that loads: the declaration check refuses the hook before any
    // line opens (R10.16)
    declare(verifying("tc_undeclared"), Mode::Clean);
    let b = bench();
    let e = write_on(hooks(), &b, "opt-in").unwrap_err();
    assert_eq!(e.code(), "pack", "{e:?}");
    assert!(e.to_string().contains("readback"), "{e}");
    assert!(b.opens().is_empty());
}

// ------------------------------------------------------------------ nothing switches it off

#[test]
fn a_model_without_a_verification_read_sends_the_same_frames_as_before() {
    declare(tolerances_only(), Mode::Clean);
    let mut p = pack();
    p.verification = no_verification;
    let b = bench();
    written(write_on(p, &b, "none"));
    // backup, write, read-back: no further line
    assert_eq!(b.opens().len(), 3);
    assert_eq!(VERIFICATIONS.with(Cell::get), 0);
    assert!(b.sent().iter().all(|f| f.entry != ENTRY));

    // the toyclone pack's own default and the TC1A identity declare none
    let id = TcGate::identity(&held()).unwrap();
    assert!(TcGate::readback(&id).verification_read().is_none());
}

#[test]
fn no_option_of_the_run_switches_the_verification_read_off() {
    for bits in 0..8u8 {
        let switches = [bits & 1 != 0, bits & 2 != 0, bits & 4 != 0];
        declare(verifying(OPT_IN), Mode::Changed);
        let name = format!("switches-{bits}");
        let r = write_with(pack(), &bench(), &name, switches);
        assert_eq!(VERIFICATIONS.with(Cell::get), 1, "{switches:?}");
        let e = failed_read_back(r);
        assert_eq!(e.code(), "readback-mismatch", "{switches:?}: {e:?}");
    }
}
