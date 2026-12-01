//! The operator values of a write in the driver (SPEC G3, R10; schema 0.3.27, capability P52, ADR 0033 WP20) against
//! the toyclone fake radio. The slot is toypacket's made-up `tp_unit_id` (uint 1 to 9999, required), put on toyclone
//! identities by the test's pack table. The driver checks the supplied values against the slots of the image's
//! identity before any line opens (a dry run too), and again for the identity the write session runs under, before
//! the backup is saved and before any write-path frame. The checked values reach only the write factory; the
//! approved image and the stored payload do not depend on them, and nothing is remembered across runs.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_pack_toypacket::proto::{cmd, message, mode};
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, GatePath, Identity, Machine, OperatorSlot, OperatorValues,
    ProtoError,
};
use serde_json::{json, Value};

use super::step::Core;
use super::step_tests::Hand;
use super::{flow, pack_gate, restore, run_variant, PackFns, Report};
use crate::operator::UsedOperatorValue;
use crate::tests::bench::{edited, held, image, Bench, SIZE_A};
use crate::tests::doubles::TcPairAsIs;
use crate::{Driver, DriverError, DriverOptions, Written};

/// The made-up identity of toypacket that declares the slot.
fn stamped() -> Identity {
    Identity {
        model: "TP1A".into(),
        firmware: "ID-1.0".into(),
        size: 172,
    }
}

/// The made-up slot `tp_unit_id`, for every identity.
fn slots(_: &Identity) -> Vec<OperatorSlot> {
    TpGate::operator_slots(&stamped())
}

/// The slot only for the toyclone model TC1A.
fn slots_of_tc1a(identity: &Identity) -> Vec<OperatorSlot> {
    match identity.model.as_str() {
        "TC1A" => slots(identity),
        _ => Vec::new(),
    }
}

/// The slot only for the toyclone model TC1E.
fn slots_of_tc1e(identity: &Identity) -> Vec<OperatorSlot> {
    match identity.model.as_str() {
        "TC1E" => slots(identity),
        _ => Vec::new(),
    }
}

thread_local! {
    static GIVEN: RefCell<Vec<Option<u64>>> = const { RefCell::new(Vec::new()) };
}

/// toyclone's write factory, recording the value of `tp_unit_id` it is given.
fn recording_write(
    identity: &Identity,
    image: ApprovedImage,
    values: &OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    GIVEN.with(|g| g.borrow_mut().push(values.get("tp_unit_id")));
    (Driver::<TcGate>::fns().write)(identity, image, values)
}

fn given() -> Vec<Option<u64>> {
    GIVEN.with(|g| std::mem::take(&mut *g.borrow_mut()))
}

fn no_write(
    _: &Identity,
    _: ApprovedImage,
    _: &OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    panic!("a refused run never calls the write factory")
}

fn no_approve(_: &[u8], _: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    panic!("a refused run never calls the image policy")
}

/// The toyclone table with the slot on every identity and the recording write factory.
fn pack() -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.operator_slots = slots;
    pack.write = recording_write;
    pack
}

fn values(v: &[(&str, &str)]) -> BTreeMap<String, String> {
    v.iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

fn folder(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-operator-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(d: &Path, live: bool, supplied: &[(&str, &str)]) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        all_blocks: true,
        operator_values: values(supplied),
        ..DriverOptions::default()
    }
}

/// A run of `img` to a radio holding `radio`: the result, the bench and the files saved with their contents.
struct Run {
    result: Result<Report, DriverError>,
    bench: Bench,
    files: Vec<(String, Vec<u8>)>,
}

fn write_to(
    pack: &PackFns,
    radio: Vec<u8>,
    img: Vec<u8>,
    name: &str,
    live: bool,
    supplied: &[(&str, &str)],
) -> Run {
    let d = folder(name);
    let bench = Bench::new(FakeRadio::new(radio));
    let result = run_variant(
        pack,
        &options(&d, live, supplied),
        true,
        img,
        &mut bench.clone(),
        &mut bench.clock(),
    );
    let mut files: Vec<(String, Vec<u8>)> = fs::read_dir(&d)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect();
    files.sort();
    fs::remove_dir_all(&d).unwrap();
    Run {
        result,
        bench,
        files,
    }
}

fn write(pack: &PackFns, name: &str, live: bool, supplied: &[(&str, &str)]) -> Run {
    write_to(pack, held(), edited(), name, live, supplied)
}

fn written(r: &Run) -> &Written {
    match &r.result {
        Ok(Report::Written(w)) => w,
        other => panic!("expected a live write, got {other:?}"),
    }
}

/// The file of the run whose name ends in `suffix`.
fn file<'r>(r: &'r Run, suffix: &str) -> &'r [u8] {
    &r.files
        .iter()
        .find(|(n, _)| n.ends_with(suffix))
        .unwrap_or_else(|| panic!("no {suffix} file"))
        .1
}

/// The three refusals and the values that give them.
const REFUSALS: [(&[(&str, &str)], &str); 5] = [
    (&[], "operator-value-missing"),
    (&[("tp_unit_id", "0")], "operator-value-invalid"),
    (&[("tp_unit_id", "10000")], "operator-value-invalid"),
    (&[("tp_unit_id", "12a")], "operator-value-invalid"),
    (
        &[("tp_unit_id", "5"), ("other", "1")],
        "operator-value-unknown",
    ),
];

// ------------------------------------------------------------------ before any line opens

#[test]
fn each_refusal_comes_before_any_line_opens_in_a_dry_run_and_in_a_live_run() {
    for live in [false, true] {
        for (supplied, code) in REFUSALS {
            let mut p = pack();
            p.write = no_write;
            p.approve = no_approve;
            let r = write(&p, "refused", live, supplied);
            let e = r.result.unwrap_err();
            assert_eq!(e.code(), code, "{supplied:?} {e}");
            assert!(r.bench.opens().is_empty(), "the opener is never called");
            assert!(r.bench.sent().is_empty());
            assert!(r.files.is_empty(), "nothing is saved");
            assert!(matches!(e, DriverError::OperatorValue { ref key, .. } if !key.is_empty()));
        }
    }
}

#[test]
fn an_unknown_key_of_an_identity_without_slots_is_refused_and_no_value_passes_unchanged() {
    let tc = Driver::<TcGate>::fns();
    let r = write(&tc, "unknown", false, &[("tp_unit_id", "5")]);
    assert_eq!(r.result.unwrap_err().code(), "operator-value-unknown");
    assert!(r.bench.opens().is_empty());
    let r = write(&tc, "none", true, &[]);
    assert!(written(&r).operator_values.is_empty());
}

#[test]
fn the_dry_run_lists_every_slot_with_the_supplied_value_or_none() {
    let r = write(&pack(), "plan", false, &[("tp_unit_id", "42")]);
    let Ok(Report::DryRun(plan)) = &r.result else {
        panic!("{:?}", r.result)
    };
    assert_eq!(plan.operator_values.len(), 1);
    let s = &plan.operator_values[0];
    assert_eq!(
        (s.key.as_str(), s.kind, s.min, s.max, s.required, s.supplied),
        ("tp_unit_id", "uint", 1, 9999, true, Some(42))
    );
    assert!(r.bench.opens().is_empty());
    let r = write(&Driver::<TcGate>::fns(), "plan-none", false, &[]);
    let Ok(Report::DryRun(plan)) = &r.result else {
        panic!("{:?}", r.result)
    };
    assert!(plan.operator_values.is_empty());
}

// ------------------------------------------------------------------ the radio's identity

#[test]
fn a_radio_identity_whose_slots_differ_is_refused_before_the_backup_save_and_any_write_frame() {
    // the image TC1E declares no slot, the radio TC1A (a write-as-is pair) declares the required one
    for (slots_of, supplied, code) in [
        (
            slots_of_tc1a as fn(&Identity) -> Vec<OperatorSlot>,
            &[][..],
            "operator-value-missing",
        ),
        (
            slots_of_tc1e,
            &[("tp_unit_id", "7")][..],
            "operator-value-unknown",
        ),
    ] {
        let mut p = Driver::<TcPairAsIs>::fns();
        p.operator_slots = slots_of;
        p.write = no_write;
        p.approve = no_approve;
        let mut img = image("TC1E", "1.01", SIZE_A);
        img[200] = 0x5a;
        let r = write_to(
            &p,
            image("TC1A", "1.01", SIZE_A),
            img,
            "radio-slots",
            true,
            supplied,
        );
        let e = r.result.unwrap_err();
        assert_eq!(e.code(), code, "{e}");
        assert_eq!(r.bench.opens().len(), 1, "only the backup session opened");
        assert_eq!(r.bench.write_frames(), 0);
        assert!(r.bench.sent().iter().all(|f| f.path == GatePath::Read));
        assert!(r.files.is_empty(), "no backup file and no sidecar");
    }
}

// ------------------------------------------------------------------ a run that passes

#[test]
fn the_checked_value_reaches_only_the_write_factory_and_the_reports() {
    given();
    let r = write(&pack(), "live", true, &[("tp_unit_id", "42")]);
    let w = written(&r);
    assert_eq!(given(), [Some(42)]);
    assert_eq!(
        w.operator_values,
        [UsedOperatorValue {
            key: "tp_unit_id".into(),
            value: 42
        }]
    );
    let plans: Vec<Value> = r
        .files
        .iter()
        .filter(|(n, _)| n.contains("-plan-"))
        .map(|(_, b)| serde_json::from_slice(b).unwrap())
        .collect();
    assert_eq!(plans.len(), 1);
    assert_eq!(
        plans[0]["operator_values"],
        json!([{"key": "tp_unit_id", "value": 42}])
    );
    assert_eq!(r.bench.radio.borrow().image(), &edited()[..]);
}

#[test]
fn two_runs_differing_only_in_the_value_approve_and_store_the_same_payload() {
    let a = write(&pack(), "a", true, &[("tp_unit_id", "1")]);
    let b = write(&pack(), "b", true, &[("tp_unit_id", "9999")]);
    let (wa, wb) = (written(&a), written(&b));
    assert_eq!(wa.stored_payload.sha256, wb.stored_payload.sha256);
    assert_eq!(file(&a, ".bin"), file(&b, ".bin"));
    assert_eq!(file(&a, ".img"), file(&b, ".img"));
    assert_eq!(
        a.bench.radio.borrow().image(),
        b.bench.radio.borrow().image()
    );
    // the plans differ only in the values they record
    assert_ne!(wa.stored_payload.plan_sha256, wb.stored_payload.plan_sha256);
}

#[test]
fn nothing_is_remembered_a_second_write_without_a_value_is_refused() {
    let first = write(&pack(), "first", true, &[("tp_unit_id", "42")]);
    written(&first);
    let second = write(&pack(), "second", true, &[]);
    assert_eq!(second.result.unwrap_err().code(), "operator-value-missing");
    assert!(second.bench.opens().is_empty());
}

#[test]
fn a_run_with_a_valid_value_passes_the_steps_in_the_order_of_a_run_without_slots() {
    let live = |supplied: &[(&str, &str)]| DriverOptions {
        backup_dir: Some(PathBuf::from("/f")),
        all_blocks: true,
        operator_values: values(supplied),
        ..super::step_tests::live(Path::new("/f"))
    };
    let mut plain = Hand::new();
    plain
        .drive(&mut Core::new(flow::write_variant(
            Driver::<TcGate>::fns(),
            live(&[]),
            false,
            edited(),
            None,
        )))
        .unwrap();
    let mut slotted = Hand::new();
    slotted
        .drive(&mut Core::new(flow::write_variant(
            pack(),
            live(&[("tp_unit_id", "5")]),
            false,
            edited(),
            None,
        )))
        .unwrap();
    assert_eq!(plain.log, slotted.log);
    assert!(plain.log.iter().any(|l| l.starts_with("send write")));
}

// ------------------------------------------------------------------ the gate

#[test]
fn the_write_path_gate_admits_the_filled_stamp_frame_and_refuses_a_value_outside_the_rule() {
    let gate = pack_gate::<TpGate>(GatePath::Write, &stamped()).unwrap();
    let frame = |unit: u16| {
        vec![Action::Send(message(
            cmd::STAMP,
            mode::NORMAL,
            unit,
            0,
            &[],
        ))]
    };
    for unit in [1, 1234, 9999] {
        assert!(gate.gate_actions(frame(unit)).is_ok(), "{unit}");
    }
    for unit in [0, 10_000] {
        assert!(gate.gate_actions(frame(unit)).is_err(), "{unit}");
    }
}

// ------------------------------------------------------------------ restore

#[test]
fn a_restore_of_an_identity_with_a_required_slot_is_refused_before_anything_opens() {
    for live in [false, true] {
        let mut p = super::restore_tests::declared_pack();
        p.operator_slots = slots;
        p.write = no_write;
        p.approve = no_approve;
        let b = super::restore_tests::bench(|r| r);
        let d = folder("restore");
        let mut flag = b.radio.borrow().interrupt_flag();
        let e = restore::run(
            &p,
            &DriverOptions {
                live,
                backup_dir: Some(d.clone()),
                // a caller's values never reach a restore's write step
                operator_values: values(&[("tp_unit_id", "5")]),
                ..DriverOptions::default()
            },
            false,
            &super::restore_tests::backup_c(),
            &super::restore_tests::items(),
            &mut b.clone(),
            &mut b.clock(),
            &mut flag,
        )
        .unwrap_err();
        let saved = fs::read_dir(&d).unwrap().count();
        fs::remove_dir_all(&d).unwrap();
        assert_eq!(e.code(), "operator-value-missing", "{e:?}");
        assert!(b.opens().is_empty());
        assert_eq!(saved, 0);
    }
}
