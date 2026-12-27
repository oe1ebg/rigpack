//! The radio-owned parts in the driver (SPEC G3, R10; schema 0.3.26, capability P44, ADR 0033 approval (d)) against
//! the toyclone fake radio on the bench. After the backup read, the model and compatibility checks, the model access
//! and the model-string transfer of P45, the driver lays the pack's radio-owned parts into the image from the backup;
//! then it saves the backup, the policy approves, the write session sends and the read-back compares against the
//! merged image. A merge refusal comes before the backup is saved and before any write-path frame. The `clone` option
//! needs the pack's clone entry, refused before any line opens, also in a dry run. The merge never widens the image
//! policy: a change outside every declared part and every writable range is still refused.

use std::cell::RefCell;
use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{
    ApprovedImage, CompatSet, Identity, KindParts, Machine, Marker, MarkerSource, ModelAccess,
    OwnedMerge, OwnedRange, OwnedSet, PartKind, PolicyRefusal, PreserveRecord, ProtoError,
    RadioOwned, WriteKind,
};

use serde_json::{json, Value};

use super::{run_variant, PackFns, Report};
use crate::tests::bench::{held, Bench};
use crate::tests::doubles::TcPairAsIs;
use crate::{Driver, DriverError, DriverOptions};

fn dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-preserve-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(d: &Path, live: bool, clone: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(d.to_path_buf()),
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        all_blocks: true,
        clone,
        ..DriverOptions::default()
    }
}

fn range(id: &str, start: usize, length: usize) -> OwnedRange {
    OwnedRange {
        id: id.into(),
        start,
        length,
    }
}

/// One default set: the whole byte 200 of the channels and the high nibble of byte 210; a clone entry takes byte 220.
fn owned() -> RadioOwned {
    RadioOwned::new(
        vec![OwnedSet {
            id: "own".into(),
            markers: vec![],
            ranges: vec![range("own_byte", 200, 1)],
            merges: vec![OwnedMerge {
                id: "own_nibble".into(),
                start: 210,
                length: 1,
                mask: vec![0xf0],
            }],
        }],
        vec![KindParts {
            kind: WriteKind::Clone,
            ranges: vec![range("clone_byte", 220, 1)],
            merges: vec![],
        }],
    )
}

/// The same set without a clone entry.
fn owned_without_clone() -> RadioOwned {
    RadioOwned::new(owned().sets().to_vec(), vec![])
}

/// A declaration whose range covers non-writable bytes (30..40, between the header and the channels).
fn owned_outside() -> RadioOwned {
    RadioOwned::new(
        vec![OwnedSet {
            id: "outside".into(),
            markers: vec![],
            ranges: vec![range("outside_bytes", 30, 10)],
            merges: vec![],
        }],
        vec![],
    )
}

/// A declaration whose marker is built in code and never resolved: the hook and the dictionary declare it alike, but
/// the declaration check refuses the unresolved marker (R10.18).
fn owned_unplaced() -> RadioOwned {
    RadioOwned::new(
        vec![
            OwnedSet {
                id: "far".into(),
                markers: vec![Marker::new(
                    MarkerSource::Radio,
                    "tc.header.build",
                    vec![0x39, 0x05],
                )],
                ranges: vec![range("far_bytes", 300, 1)],
                merges: vec![],
            },
            OwnedSet {
                id: "rest".into(),
                markers: vec![],
                ranges: vec![],
                merges: vec![],
            },
        ],
        vec![],
    )
}

/// `base` (a `protocol.json`) with its `radio_owned` section replaced by the dictionary form of `owned`, or removed
/// when `owned` is empty: the dictionary that a pack whose hook returns `owned` carries (R10.16).
fn dictionary_of(base: &str, owned: &RadioOwned) -> &'static str {
    fn ranges(r: &[OwnedRange]) -> Value {
        r.iter()
            .map(|r| json!({"id": r.id, "start": r.start, "length": r.length}))
            .collect()
    }
    fn merges(m: &[OwnedMerge]) -> Value {
        m.iter()
            .map(|m| {
                let mask: String = m.mask.iter().map(|b| format!("{b:02x}")).collect();
                json!({"id": m.id, "start": m.start, "length": m.length, "mask": mask})
            })
            .collect()
    }
    let mut v: Value = serde_json::from_str(base).unwrap();
    let section = v.as_object_mut().unwrap();
    section.remove("radio_owned");
    if !owned.is_empty() {
        let sets: Vec<Value> = owned
            .sets()
            .iter()
            .map(|s| {
                let markers: Vec<Value> = s
                    .markers
                    .iter()
                    .map(|m| {
                        let value: String = m.value().iter().map(|b| format!("{b:02x}")).collect();
                        json!({"source": m.source().name(), "field": m.field(), "value": value})
                    })
                    .collect();
                json!({"id": s.id, "markers": markers, "ranges": ranges(&s.ranges),
                       "merges": merges(&s.merges), "evidence": "?", "source": ["capture"], "doc": "Made up."})
            })
            .collect();
        let kinds: Vec<Value> = owned
            .kinds()
            .iter()
            .map(|k| {
                json!({"kind": k.kind.name(), "ranges": ranges(&k.ranges), "merges": merges(&k.merges),
                       "evidence": "?", "source": ["capture"], "doc": "Made up."})
            })
            .collect();
        section.insert(
            "radio_owned".into(),
            json!({"sets": sets, "write_kinds": kinds, "evidence": "?", "source": ["capture"],
                   "doc": "Made up."}),
        );
    }
    Box::leak(v.to_string().into_boxed_str())
}

/// The user's image: three channel bytes changed from the radio's.
fn user() -> Vec<u8> {
    let mut v = held();
    v[200] = 0x5a;
    v[210] = 0xa5;
    v[220] = 0x3c;
    v[230] = 0x77;
    v
}

/// The user's image with the radio's byte 200 and the radio's high nibble of byte 210 (the default set).
fn merged() -> Vec<u8> {
    let (mut v, radio) = (user(), held());
    v[200] = radio[200];
    v[210] = (v[210] & 0x0f) | (radio[210] & 0xf0);
    v
}

struct Run {
    result: Result<Report, DriverError>,
    bench: Bench,
    saved: usize,
}

fn write(pack: &PackFns, radio: Vec<u8>, img: Vec<u8>, name: &str, opts: DriverOptions) -> Run {
    let d = dir(name);
    let bench = Bench::new(FakeRadio::new(radio));
    let result = run_variant(
        pack,
        &DriverOptions {
            backup_dir: Some(d.clone()),
            ..opts
        },
        true,
        img,
        &mut bench.clone(),
        &mut bench.clock(),
    );
    let saved = fs::read_dir(&d).unwrap().count();
    fs::remove_dir_all(&d).unwrap();
    Run {
        result,
        bench,
        saved,
    }
}

fn live(pack: &PackFns, img: Vec<u8>, name: &str, clone: bool) -> Run {
    write(
        pack,
        held(),
        img,
        name,
        options(Path::new("."), true, clone),
    )
}

fn pack_with(owned: fn() -> RadioOwned) -> PackFns {
    let mut pack = Driver::<TcGate>::fns();
    pack.radio_owned = owned;
    pack.protocol = dictionary_of(pack.protocol, &owned());
    pack
}

fn written(r: &Run) -> &crate::driver::Written {
    match &r.result {
        Ok(Report::Written(w)) => w,
        other => panic!("expected a live write, got {other:?}"),
    }
}

fn parts(r: &PreserveRecord) -> Vec<(&str, PartKind, usize, usize, usize)> {
    r.parts
        .iter()
        .map(|p| (p.id.as_str(), p.kind, p.start, p.length, p.changed))
        .collect()
}

// ------------------------------------------------------------------ the order of the steps

thread_local! {
    static STEPS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
    static FOLDER: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
}

/// Record a step, with whether the backup was saved by then (files in the run's folder).
fn note(step: &str) {
    let saved = FOLDER.with(|f| {
        f.borrow()
            .as_ref()
            .is_some_and(|d| fs::read_dir(d).is_ok_and(|mut e| e.next().is_some()))
    });
    let mark = if saved { " (saved)" } else { "" };
    STEPS.with(|s| s.borrow_mut().push(format!("{step}{mark}")));
}

fn rec_read(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
    note("read");
    (Driver::<TcPairAsIs>::fns().read)(identity)
}

fn rec_compat() -> CompatSet {
    note("compat");
    (Driver::<TcPairAsIs>::fns().compat)()
}

fn rec_access(model: &str) -> ModelAccess {
    note("access");
    (Driver::<TcPairAsIs>::fns().model_access)(model)
}

fn rec_owned() -> RadioOwned {
    note("merge");
    owned()
}

fn rec_approve(backup: &[u8], image: Vec<u8>) -> Result<ApprovedImage, DriverError> {
    note("approve");
    (Driver::<TcPairAsIs>::fns().approve)(backup, image)
}

fn rec_write(
    identity: &Identity,
    image: ApprovedImage,
    values: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    note("write");
    (Driver::<TcPairAsIs>::fns().write)(identity, image, values)
}

#[test]
fn the_merge_runs_after_the_model_checks_and_the_transfer_and_before_the_save_and_the_policy() {
    let mut pack = Driver::<TcPairAsIs>::fns();
    pack.read = rec_read;
    pack.compat = rec_compat;
    pack.model_access = rec_access;
    pack.radio_owned = rec_owned;
    pack.protocol = dictionary_of(pack.protocol, &owned());
    pack.approve = rec_approve;
    pack.write = rec_write;
    // R10.17: the protocol text declares what the hooks return for the image's TC1E and the radio's TC1A
    let pack =
        super::declared_tests::matching(pack, &["TC1E", "TC1A"].map(super::declared_tests::tc));
    let d = dir("order");
    FOLDER.with(|f| *f.borrow_mut() = Some(d.clone()));
    STEPS.with(|s| s.borrow_mut().clear());
    // a write-as-is image (TC1E to the radio's TC1A): the model string is transferred before the merge
    let mut img = user();
    img[4..8].copy_from_slice(b"TC1E");
    let bench = Bench::new(FakeRadio::new(held()));
    let r = run_variant(
        &pack,
        &options(&d, true, false),
        false,
        img,
        &mut bench.clone(),
        &mut bench.clock(),
    );
    FOLDER.with(|f| *f.borrow_mut() = None);
    fs::remove_dir_all(&d).unwrap();
    let w = match r {
        Ok(Report::Written(w)) => w,
        other => panic!("expected a live write, got {other:?}"),
    };
    assert_eq!(w.preserve.set.as_deref(), Some("own"));
    let steps = STEPS.with(|s| std::mem::take(&mut *s.borrow_mut()));
    let from = steps.iter().position(|s| s == "read").unwrap();
    assert_eq!(
        steps[from..],
        [
            "read",            // the backup read
            "compat",          // the model and compatibility checks
            "merge", // the declaration check for the radio's identity (R10.16): the radio-owned hook
            "compat", // and the compatibility hook
            "access", // and the model access hook
            "access", // the model access: the radio's model
            "access", // and the image's
            "compat", // the model-string transfer of the write-as-is pair
            "merge", // the radio-owned parts
            "approve (saved)", // the backup is saved, then the policy approves
            "write (saved)", // the write session
            "read (saved)", // the read-back
        ]
    );
    // the radio holds the user's image with its own model string and its own parts
    let mut want = merged();
    want[4..8].copy_from_slice(b"TC1A");
    assert_eq!(bench.radio.borrow().image(), want.as_slice());
}

// ------------------------------------------------------------------ the merged image is written and read back

#[test]
fn the_merged_image_is_written_and_the_read_back_compares_against_it() {
    let r = live(&pack_with(owned), user(), "merged", false);
    let w = written(&r);
    assert_eq!(
        w.preserve,
        PreserveRecord {
            set: Some("own".into()),
            kind: None,
            parts: w.preserve.parts.clone(),
        }
    );
    assert_eq!(
        parts(&w.preserve),
        [
            ("own_byte", PartKind::Range, 200, 1, 1),
            ("own_nibble", PartKind::Merge, 210, 1, 1)
        ]
    );
    assert_eq!(r.bench.radio.borrow().image(), merged().as_slice());
    assert_eq!(r.saved, 4, "backup, sidecar, payload and plan");
}

/// toyclone's write machine over the user's unmerged image: a radio that ends up holding the image without the parts.
fn unmerged_write(
    identity: &Identity,
    image: ApprovedImage,
    values: &rigpack_proto::OperatorValues,
) -> Result<Box<dyn Machine>, ProtoError> {
    let tc = Driver::<TcGate>::fns();
    let approved = (tc.approve)(image.backup(), user()).unwrap().all_blocks();
    (tc.write)(identity, approved, values)
}

#[test]
fn a_radio_that_holds_the_unmerged_image_fails_the_read_back() {
    let mut pack = pack_with(owned);
    pack.write = unmerged_write;
    let r = live(&pack, user(), "unmerged", false);
    assert!(r.bench.write_frames() > 0);
    assert_eq!(r.bench.radio.borrow().image(), user().as_slice());
    match r.result {
        Err(DriverError::ReadbackMismatch {
            offset,
            expected,
            read,
            ..
        }) => assert_eq!((offset, expected, read), (200, held()[200], 0x5a)),
        other => panic!("expected readback-mismatch, got {other:?}"),
    }
}

#[test]
fn the_clone_option_adds_the_clone_parts_and_names_the_kind() {
    let r = live(&pack_with(owned), user(), "clone", true);
    let w = written(&r);
    assert_eq!(w.preserve.kind, Some(WriteKind::Clone));
    assert_eq!(
        parts(&w.preserve),
        [
            ("own_byte", PartKind::Range, 200, 1, 1),
            ("own_nibble", PartKind::Merge, 210, 1, 1),
            ("clone_byte", PartKind::Range, 220, 1, 1)
        ]
    );
    let mut want = merged();
    want[220] = held()[220];
    assert_eq!(r.bench.radio.borrow().image(), want.as_slice());
}

#[test]
fn a_pack_without_a_declaration_reports_an_empty_record() {
    let r = live(&pack_with(RadioOwned::default), user(), "empty", false);
    assert_eq!(written(&r).preserve, PreserveRecord::default());
    assert_eq!(r.bench.radio.borrow().image(), user().as_slice());
}

#[test]
fn a_partial_write_whose_merged_image_equals_the_backup_is_unchanged_and_reports_the_merge() {
    // only the declared bytes differ: the merge takes them all back
    let mut img = held();
    img[200] = 0x5a;
    img[210] ^= 0xf0;
    let r = write(
        &pack_with(owned),
        held(),
        img,
        "unchanged",
        DriverOptions {
            all_blocks: false,
            ..options(Path::new("."), true, false)
        },
    );
    match &r.result {
        Ok(Report::Unchanged(u)) => assert_eq!(
            parts(&u.preserve),
            [
                ("own_byte", PartKind::Range, 200, 1, 1),
                ("own_nibble", PartKind::Merge, 210, 1, 1)
            ]
        ),
        other => panic!("expected unchanged, got {other:?}"),
    }
    // the unchanged stop names its stored payload and plan too (P49)
    assert_eq!((r.bench.write_frames(), r.saved), (0, 4));
}

// ------------------------------------------------------------------ nothing widens the policy

#[test]
fn a_change_outside_every_part_and_every_writable_range_is_still_refused() {
    let pack = pack_with(owned_outside);
    // a change inside the declared non-writable range alone is taken back by the merge: the write passes
    let mut inside = user();
    inside[35] ^= 0xff;
    let r = live(&pack, inside.clone(), "outside-declared", false);
    assert_eq!(written(&r).preserve.parts[0].changed, 1);
    // one more change in an undeclared non-writable byte is refused by the policy, naming that byte's region
    inside[50] ^= 0xff;
    let alone = (Driver::<TcGate>::fns().approve)(&held(), inside.clone()).unwrap_err();
    let r = live(&pack, inside, "outside-undeclared", false);
    assert_eq!(r.bench.write_frames(), 0);
    match (r.result, alone) {
        (
            Err(DriverError::PolicyRefused(PolicyRefusal::Changed { offset, region })),
            DriverError::PolicyRefused(PolicyRefusal::Changed { region: want, .. }),
        ) => assert_eq!((offset, region), (50, want)),
        other => panic!("expected a policy refusal, got {other:?}"),
    }
}

#[test]
fn an_unresolved_marker_is_refused_by_the_declaration_check_before_any_line() {
    // R10.18: a hook whose marker has no position never reaches the merge
    let pack = pack_with(owned_unplaced);
    for live in [false, true] {
        let r = write(
            &pack,
            held(),
            user(),
            "unplaced",
            options(Path::new("."), live, false),
        );
        assert!(r.bench.opens().is_empty(), "live {live}");
        assert_eq!((r.bench.write_frames(), r.saved), (0, 0));
        let e = r.result.unwrap_err();
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("radio_owned"), "{e}");
        assert!(e.to_string().contains("resolved position"), "{e}");
    }
}

#[test]
fn a_merge_that_does_not_fit_is_preserve_refused_and_names_the_item() {
    // the declaration check runs first in a run; the merge keeps its own refusal for what it cannot lay in
    let tc = Driver::<TcGate>::fns();
    let e = super::rules::preserve_image(&tc, &user(), &held()[..10], None).unwrap_err();
    assert_eq!(e.code(), "preserve-refused");
    assert!(e.to_string().contains("image"), "{e}");
    let e = super::rules::preserve_image(&pack_with(owned_unplaced), &user(), &held(), None)
        .unwrap_err();
    assert_eq!(e.code(), "preserve-refused");
    assert!(e.to_string().contains("set far marker 1"), "{e}");
}

/// A declaration whose range lies past the end of the image; the hook and the dictionary declare it alike.
fn owned_past_the_end() -> RadioOwned {
    RadioOwned::new(
        vec![OwnedSet {
            id: "past".into(),
            markers: vec![],
            ranges: vec![range("past_bytes", 1 << 20, 1)],
            merges: vec![],
        }],
        vec![],
    )
}

thread_local! {
    static OWNED_CALLS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A hook that returns the declaration of its dictionary at the declaration check (its first call) and a range past
/// the end of the image afterwards: the merge stays a guard of its own behind the declaration check.
fn owned_then_past_the_end() -> RadioOwned {
    let n = OWNED_CALLS.with(|c| c.replace(c.get() + 1));
    match n {
        0 => owned(),
        _ => owned_past_the_end(),
    }
}

#[test]
fn a_part_that_leaves_the_image_at_the_merge_is_preserve_refused_before_the_save() {
    // the loader refuses such a part in a dictionary, so only a hook that changes after the check reaches the merge
    let mut pack = Driver::<TcGate>::fns();
    pack.radio_owned = owned_then_past_the_end;
    pack.protocol = dictionary_of(pack.protocol, &owned());
    OWNED_CALLS.with(|c| c.set(0));
    let r = write(
        &pack,
        held(),
        user(),
        "past-the-end",
        options(Path::new("."), true, false),
    );
    assert!(OWNED_CALLS.with(|c| c.get()) >= 2);
    assert_eq!((r.bench.write_frames(), r.saved), (0, 0));
    let e = r.result.unwrap_err();
    assert_eq!(e.code(), "preserve-refused");
    assert!(e.to_string().contains("past_bytes"), "{e}");
}

// ------------------------------------------------------------------ the clone option

#[test]
fn the_clone_option_without_a_clone_entry_is_refused_before_any_line_in_a_dry_run_and_a_live_run() {
    let pack = pack_with(owned_without_clone);
    for live in [false, true] {
        let r = write(
            &pack,
            held(),
            user(),
            "no-clone",
            options(Path::new("."), live, true),
        );
        assert!(r.bench.opens().is_empty(), "live {live}");
        assert_eq!(r.saved, 0);
        let e = r.result.unwrap_err();
        assert_eq!(e.code(), "clone-not-declared");
        assert!(e.to_string().contains("clone"), "{e}");
    }
}

#[test]
fn the_dry_run_lists_the_declared_sets_and_the_clone_parts() {
    let pack = pack_with(owned);
    for clone in [false, true] {
        let r = write(
            &pack,
            held(),
            user(),
            "dry",
            options(Path::new("."), false, clone),
        );
        assert!(r.bench.opens().is_empty());
        match r.result {
            Ok(Report::DryRun(p)) => {
                assert_eq!(p.preserve.sets, owned().sets());
                assert_eq!(p.preserve.kind, clone.then_some(WriteKind::Clone));
                assert_eq!(p.preserve.kind_parts.is_some(), clone, "{:?}", p.preserve);
            }
            other => panic!("expected a dry run, got {other:?}"),
        }
    }
}

#[test]
fn toyclones_own_declaration_has_a_clone_entry_and_lays_in_nothing_without_its_marker() {
    let tc = Driver::<TcGate>::fns();
    assert!((tc.radio_owned)().kind(WriteKind::Clone).is_some());
    let r = live(&tc, user(), "toyclone", false);
    assert_eq!(written(&r).preserve, PreserveRecord::default());
}

// ------------------------------------------------------------------ the declaration check (R10.16)

#[test]
fn a_hook_declaration_where_the_dictionary_declares_none_is_refused_before_any_line() {
    let mut pack = Driver::<TcGate>::fns();
    pack.protocol = dictionary_of(pack.protocol, &RadioOwned::default());
    for live in [false, true] {
        let r = write(
            &pack,
            held(),
            user(),
            "no-section",
            options(Path::new("."), live, false),
        );
        assert!(r.bench.opens().is_empty(), "live {live}");
        assert_eq!((r.bench.write_frames(), r.saved), (0, 0));
        let e = r.result.unwrap_err();
        assert_eq!(e.code(), "pack");
        assert!(e.to_string().contains("radio_owned"), "{e}");
    }
}

#[test]
fn a_hook_with_unresolved_markers_is_refused_and_the_resolved_dictionary_passes() {
    // R10.18: markers built in code have no position; the declaration is the same, but the check refuses it
    let resolved = (Driver::<TcGate>::fns().radio_owned)();
    assert!(resolved.is_resolved());
    let sets: Vec<OwnedSet> = resolved
        .sets()
        .iter()
        .cloned()
        .map(|mut s| {
            s.markers = s
                .markers
                .iter()
                .map(|m| Marker::new(m.source(), m.field(), m.value().to_vec()))
                .collect();
            s
        })
        .collect();
    let unresolved = RadioOwned::new(sets, resolved.kinds().to_vec());
    assert!(unresolved.same_declaration(&resolved));
    assert!(!unresolved.is_resolved());
    let e = super::rules::same_radio_owned(&unresolved, &resolved).unwrap_err();
    assert!(e.contains("resolved position"), "{e}");
    assert!(super::rules::same_radio_owned(&resolved, &resolved).is_ok());
    let identity = (Driver::<TcGate>::fns().identity)(&held()).unwrap();
    assert!(super::rules::check_declarations(&Driver::<TcGate>::fns(), &identity).is_ok());
}
