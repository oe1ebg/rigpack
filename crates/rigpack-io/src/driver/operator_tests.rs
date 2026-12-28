//! The operator values of a write in the driver (SPEC G3, R10; schema 0.3.27, capability P52, ADR 0033 WP20) against
//! the toyclone fake radio. The slot is the made-up `tp_unit_id` (uint 1 to 9999, required), put on toyclone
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
    Action, ApprovedImage, GatePack, GatePath, Identity, Machine, OperatorSlot, OperatorValues,
    ProtoError,
};
use serde_json::{json, Value};

use super::step::Core;
use super::step_tests::Hand;
use super::{flow, pack_gate, restore, run_variant, PackFns, Report};
use crate::error::{RestoreError, RestoreStep};
use crate::operator::UsedOperatorValue;
use crate::report::RestoreReport;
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

/// The toyclone models.
const MODELS: [&str; 6] = ["TC1A", "TC1B", "TC1C", "TC1D", "TC1E", "TC1F"];

/// `base` (a toyclone `protocol.json`) with a made-up write rule `wr_unit` of the made-up layout `tc_unit` and the
/// slot `tp_unit_id` (uint 1 to 9999, required) on `models`: the dictionary that a pack whose slot hook returns that
/// slot carries (R10.16). Only the test's text has them; the gate is built from the pack's own protocol.
fn with_unit_slot(base: &str, models: &[&str]) -> &'static str {
    super::declared_tests::protocol_with(base, |o| {
        let layouts = o["frame_layouts"].as_array_mut().unwrap();
        if !layouts.iter().any(|l| l["key"] == "tc_unit") {
            layouts.push(json!({"key": "tc_unit", "kind": "binary",
                "fields": [{"name": "tag", "offset": 0, "width": 1},
                           {"name": "unit", "offset": 1, "width": 2, "byte_order": "be"}],
                "doc": "Made up.", "evidence": "?", "source": ["capture"]}));
        }
        let rules = o["write_set"].as_array_mut().unwrap();
        if !rules.iter().any(|r| r["id"] == "wr_unit") {
            rules.push(json!({"id": "wr_unit",
                "match": {"kind": "structured", "layout": "tc_unit", "where": [{"field": "tag", "equals": 85}]},
                "doc": "Made up.", "evidence": "?", "source": ["capture"]}));
        }
        o.insert("operator_values".into(), json!([{"key": "tp_unit_id", "models": models,
            "step": "write_block", "rule": "wr_unit", "layout": "tc_unit", "field": "unit", "type": "uint",
            "min": 1, "max": 9999, "required": true,
            "doc": "Made up. The unit number the operator supplies for one write.",
            "evidence": "?", "source": ["capture"]}]));
    })
}

thread_local! {
    static EVERY: &'static str = with_unit_slot(TcGate::PROTOCOL, &MODELS);
    static ONLY_TC1A: &'static str = with_unit_slot(TcGate::PROTOCOL, &["TC1A"]);
    static ONLY_TC1E: &'static str = with_unit_slot(TcGate::PROTOCOL, &["TC1E"]);
}

fn slots_in(text: &str, identity: &Identity) -> Vec<OperatorSlot> {
    super::rules::protocol_of(text)
        .expect("the test's protocol text loads")
        .operator_values()
        .for_identity(identity)
}

/// The made-up slot `tp_unit_id`, for every identity.
fn slots(identity: &Identity) -> Vec<OperatorSlot> {
    EVERY.with(|t| slots_in(t, identity))
}

/// The slot only for the toyclone model TC1A.
fn slots_of_tc1a(identity: &Identity) -> Vec<OperatorSlot> {
    ONLY_TC1A.with(|t| slots_in(t, identity))
}

/// The slot only for the toyclone model TC1E.
fn slots_of_tc1e(identity: &Identity) -> Vec<OperatorSlot> {
    ONLY_TC1E.with(|t| slots_in(t, identity))
}

/// `p` with the slot hook `slots_of` and the protocol text that declares its slot.
fn with_slots(mut p: PackFns, slots_of: fn(&Identity) -> Vec<OperatorSlot>) -> PackFns {
    let models: Vec<&str> = MODELS
        .into_iter()
        .filter(|m| {
            !slots_of(&Identity {
                model: m.to_string(),
                firmware: "1.01".into(),
                size: SIZE_A,
            })
            .is_empty()
        })
        .collect();
    p.operator_slots = slots_of;
    p.protocol = with_unit_slot(p.protocol, &models);
    p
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
    let mut pack = with_slots(Driver::<TcGate>::fns(), slots);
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
        // R10.17: the protocol text declares the double's pair for the TC1A and TC1E identities of the test
        let ids = ["TC1A", "TC1E"].map(super::declared_tests::tc);
        let pairs = super::declared_tests::matching(Driver::<TcPairAsIs>::fns(), &ids);
        let mut p = with_slots(pairs, slots_of);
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

/// A restore run of `file` to a radio holding `radio`: the result, the bench and the files saved with their contents.
struct RestoreRun {
    result: Result<RestoreReport, RestoreError>,
    bench: Bench,
    files: Vec<(String, Vec<u8>)>,
}

/// `p` with the restore declaration, live-set options and live machines of toyclone's declaring model.
fn restoring(mut p: PackFns) -> PackFns {
    let declared = super::restore_tests::declared_pack();
    p.restore = declared.restore;
    p.live_set_options = declared.live_set_options;
    p.live_get = declared.live_get;
    p.live_set = declared.live_set;
    // R10.17: the protocol text declares the restore and live-set options of the TC1A and TC1E images of the tests
    let ids = ["TC1A", "TC1E"].map(super::declared_tests::tc);
    super::declared_tests::matching(p, &ids)
}

fn restore_to(
    pack: &PackFns,
    bench: Bench,
    file: Vec<u8>,
    name: &str,
    live: bool,
    supplied: &[(&str, &str)],
) -> RestoreRun {
    let d = folder(name);
    let mut flag = bench.radio.borrow().interrupt_flag();
    let result = restore::run(
        pack,
        &DriverOptions {
            live,
            backup_dir: Some(d.clone()),
            operator_values: values(supplied),
            ..DriverOptions::default()
        },
        false,
        &file,
        &super::restore_tests::items(),
        &mut bench.clone(),
        &mut bench.clock(),
        &mut flag,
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
    RestoreRun {
        result,
        bench,
        files,
    }
}

/// A restore of the declared backup to a radio that restarts after two silent probes.
fn restore_with(pack: &PackFns, name: &str, live: bool, supplied: &[(&str, &str)]) -> RestoreRun {
    restore_to(
        pack,
        super::restore_tests::bench(|r| r.restarts_after(2)),
        super::restore_tests::backup_c(),
        name,
        live,
        supplied,
    )
}

fn restored(r: &RestoreRun) -> &crate::report::RestoreDone {
    match &r.result {
        Ok(RestoreReport::Done(d)) => d,
        other => panic!("expected a done restore, got {other:?}"),
    }
}

fn restored_write(r: &RestoreRun) -> &Written {
    match &restored(r).write {
        Report::Written(w) => w,
        other => panic!("expected a written write step, got {other:?}"),
    }
}

/// Every frame of the run, in order, with its path.
fn frames(b: &Bench) -> Vec<(GatePath, Vec<u8>)> {
    b.sent().iter().map(|f| (f.path, f.bytes.clone())).collect()
}

#[test]
fn each_restore_refusal_comes_before_any_line_opens_in_a_dry_run_and_in_a_live_run() {
    for live in [false, true] {
        for (supplied, code) in REFUSALS {
            let mut p = restoring(pack());
            p.write = no_write;
            p.approve = no_approve;
            let r = restore_with(&p, "restore-refused", live, supplied);
            let e = r.result.unwrap_err();
            assert_eq!(e.code(), code, "{supplied:?} {e:?}");
            assert_eq!(e.step, Some(RestoreStep::Write));
            assert!(r.bench.opens().is_empty(), "the opener is never called");
            assert!(r.bench.sent().is_empty());
            assert!(r.files.is_empty(), "nothing is saved");
        }
    }
    // a key that an identity without slots does not declare
    let p = restoring(Driver::<TcGate>::fns());
    let r = restore_with(&p, "restore-unknown", false, &[("tp_unit_id", "5")]);
    assert_eq!(r.result.unwrap_err().code(), "operator-value-unknown");
    assert!(r.bench.opens().is_empty());
}

#[test]
fn a_restore_dry_run_lists_the_slot_with_the_supplied_value_in_its_write_step() {
    let mut p = restoring(pack());
    p.write = no_write;
    let r = restore_with(&p, "restore-plan", false, &[("tp_unit_id", "42")]);
    let Ok(RestoreReport::DryRun(plan)) = &r.result else {
        panic!("{:?}", r.result)
    };
    assert_eq!(plan.write.operator_values.len(), 1);
    let s = &plan.write.operator_values[0];
    assert_eq!(
        (s.key.as_str(), s.required, s.supplied),
        ("tp_unit_id", true, Some(42))
    );
    assert!(r.bench.opens().is_empty());
    assert!(r.files.is_empty());
    let j = crate::report::restore_json(r.result.as_ref().unwrap(), &[]);
    assert_eq!(j["steps"][0]["step"], "write");
    let slot = &j["steps"][0]["plan"]["operator_values"][0];
    assert_eq!(
        (&slot["key"], &slot["value"]),
        (&json!("tp_unit_id"), &json!(42)),
        "{j}"
    );
    // an identity without slots plans none
    let r = restore_with(
        &restoring(Driver::<TcGate>::fns()),
        "restore-plan-none",
        false,
        &[],
    );
    let Ok(RestoreReport::DryRun(plan)) = &r.result else {
        panic!("{:?}", r.result)
    };
    assert!(plan.write.operator_values.is_empty());
}

#[test]
fn a_live_restore_with_a_valid_value_fills_it_into_the_write_step_and_reports_it() {
    given();
    let r = restore_with(
        &restoring(pack()),
        "restore-live",
        true,
        &[("tp_unit_id", "42")],
    );
    let w = restored_write(&r);
    assert_eq!(given(), [Some(42)], "the write factory got the value once");
    assert_eq!(
        w.operator_values,
        [UsedOperatorValue {
            key: "tp_unit_id".into(),
            value: 42
        }]
    );
    let j = crate::report::restore_json(r.result.as_ref().unwrap(), &[]);
    assert_eq!(
        j["steps"][0]["result"]["operator_values"],
        json!([{"key": "tp_unit_id", "value": 42}]),
        "{j}"
    );
    assert_eq!(
        r.bench.radio.borrow().image(),
        &super::restore_tests::backup_c()[..]
    );
    // an identity without slots reports an empty list
    let plain = restore_with(
        &restoring(Driver::<TcGate>::fns()),
        "restore-live-plain",
        true,
        &[],
    );
    assert!(restored_write(&plain).operator_values.is_empty());
}

#[test]
fn a_restore_with_a_value_sends_the_frames_and_stores_the_payload_of_one_without_slots() {
    let plain = restore_with(
        &restoring(Driver::<TcGate>::fns()),
        "restore-same-plain",
        true,
        &[],
    );
    let slotted = restore_with(
        &restoring(pack()),
        "restore-same-slotted",
        true,
        &[("tp_unit_id", "7")],
    );
    let other = restore_with(
        &restoring(pack()),
        "restore-same-other",
        true,
        &[("tp_unit_id", "9999")],
    );
    // the toyclone write factory carries no stamp frame: every frame of every step is the same
    assert_eq!(frames(&plain.bench), frames(&slotted.bench));
    assert_eq!(frames(&slotted.bench), frames(&other.bench));
    let (a, b, c) = (
        restored_write(&plain),
        restored_write(&slotted),
        restored_write(&other),
    );
    assert_eq!(a.stored_payload.sha256, b.stored_payload.sha256);
    assert_eq!(b.stored_payload.sha256, c.stored_payload.sha256);
    for suffix in [".bin", ".img"] {
        assert_eq!(
            file_of(&plain.files, suffix),
            file_of(&slotted.files, suffix)
        );
        assert_eq!(
            file_of(&slotted.files, suffix),
            file_of(&other.files, suffix)
        );
    }
    assert_eq!(restored(&plain).restart, restored(&slotted).restart);
    // the live-set step differs only in the folder of its files
    assert_eq!(
        restored(&plain).live_set.detail,
        restored(&slotted).live_set.detail
    );
}

/// The file in `files` whose name ends in `suffix`.
fn file_of<'f>(files: &'f [(String, Vec<u8>)], suffix: &str) -> &'f [u8] {
    &files
        .iter()
        .find(|(n, _)| n.ends_with(suffix))
        .unwrap_or_else(|| panic!("no {suffix} file"))
        .1
}

#[test]
fn nothing_is_remembered_a_second_restore_without_a_value_is_refused() {
    let first = restore_with(
        &restoring(pack()),
        "restore-first",
        true,
        &[("tp_unit_id", "42")],
    );
    restored_write(&first);
    for live in [false, true] {
        let second = restore_with(&restoring(pack()), "restore-second", live, &[]);
        assert_eq!(second.result.unwrap_err().code(), "operator-value-missing");
        assert!(second.bench.opens().is_empty());
        assert!(second.files.is_empty());
    }
}

#[test]
fn a_restore_to_a_radio_identity_whose_slots_differ_is_refused_before_the_backup_save() {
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
        let mut p = with_slots(restoring(Driver::<TcPairAsIs>::fns()), slots_of);
        p.write = no_write;
        p.approve = no_approve;
        let mut img = image("TC1E", "1.01", SIZE_A);
        img[200] = 0x5a;
        let r = restore_to(
            &p,
            Bench::new(FakeRadio::new(image("TC1A", "1.01", SIZE_A))),
            img,
            "restore-radio-slots",
            true,
            supplied,
        );
        let e = r.result.unwrap_err();
        assert_eq!(e.code(), code, "{e:?}");
        assert_eq!(e.step, Some(RestoreStep::Write));
        assert_eq!(r.bench.opens().len(), 1, "only the backup session opened");
        assert_eq!(r.bench.write_frames(), 0);
        assert!(r.bench.sent().iter().all(|f| f.path == GatePath::Read));
        assert!(r.files.is_empty(), "no backup file and no sidecar");
    }
}
