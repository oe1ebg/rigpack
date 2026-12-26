//! The JSON forms of the driver results follow `machine_results.schema.json` (SPEC R3, R10).

use std::collections::BTreeSet;
use std::path::PathBuf;

use rigpack_proto::{
    AppliedPart, CompatKind, CompatResult, Failure, GatePath, Identity, KindParts, Marker,
    MarkerSource, OwnedMerge, OwnedRange, OwnedSet, PartKind, PlannedCompat, PlannedPreserve,
    PlannedVariant, PolicyRefusal, PreserveRecord, ProtoError, Reason, Refusal, WriteKind,
};
use rigpack_spec::schema::{schema, validate_def};
use serde_json::{json, Value};

use crate::driver::LiveOutcome;
use crate::driver::{
    DryRunPlan, LivePlan, LiveReport, LiveSet, LiveValues, PlannedSecretView, PlannedSession,
    ReadImage, Report, SecretDiff, SecretGuardRecord, Unchanged, Written,
};
use crate::report::{
    diagnostic_json, error_json, exit_of_code, file_export_json, files_json, identify_json,
    live_detail_json, live_report_json, live_set_detail_json, live_values_json, read_json,
    record_json, report_json, DiagnosticBlob, FileExport, FileItem, FileList, LiveDetail,
    LiveItemStatus, RecordBytes,
};
use crate::report::{
    restore_error_json, restore_json, RestartWait, RestoreDone, RestorePlan, RestoreReport,
};
use crate::{DriverError, IoError, LeaveOutcome, RestoreError, RestoreStep};
use rigpack_proto::Span;

const SHA: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn id() -> Identity {
    Identity {
        model: "TC-1".into(),
        firmware: "1.0".into(),
        size: 64,
    }
}

fn session(name: &'static str, path: GatePath) -> PlannedSession {
    PlannedSession {
        name,
        path,
        read_blocks: 2,
        write_blocks: 1,
    }
}

fn ok(def: &str, v: &Value) {
    validate_def("machine_results.schema.json", def, v, def).unwrap();
}

fn stored() -> crate::driver::StoredPayload {
    crate::driver::StoredPayload {
        payload: PathBuf::from("dir/payload.bin"),
        sha256: SHA.into(),
        size: 16,
        plan: PathBuf::from("dir/plan.json"),
        plan_sha256: SHA.into(),
    }
}

fn same() -> CompatResult {
    CompatResult {
        image_model: "TC-1".into(),
        radio_model: "TC-1".into(),
        kind: CompatKind::SameModel,
        conversion: None,
    }
}

fn planned_preserve() -> PlannedPreserve {
    let range = OwnedRange {
        id: "c1".into(),
        start: 8,
        length: 2,
    };
    let merge = OwnedMerge {
        id: "m1".into(),
        start: 4,
        length: 2,
        mask: vec![0xff, 0x0f],
    };
    PlannedPreserve {
        kind: Some(WriteKind::Clone),
        sets: vec![OwnedSet {
            id: "marked".into(),
            markers: vec![Marker {
                source: MarkerSource::Radio,
                field: "f".into(),
                value: vec![0x39, 0x05],
                at: Some((22, 2)),
            }],
            ranges: vec![range.clone()],
            merges: vec![merge.clone()],
        }],
        kind_parts: Some(KindParts {
            kind: WriteKind::Clone,
            ranges: vec![range],
            merges: vec![merge],
        }),
    }
}

fn applied() -> PreserveRecord {
    PreserveRecord {
        set: Some("marked".into()),
        kind: Some(WriteKind::Clone),
        parts: vec![
            AppliedPart {
                id: "c1".into(),
                kind: PartKind::Range,
                start: 8,
                length: 2,
                changed: 2,
            },
            AppliedPart {
                id: "m1".into(),
                kind: PartKind::Merge,
                start: 4,
                length: 2,
                changed: 0,
            },
        ],
    }
}

fn pairs() -> Vec<(String, Value)> {
    vec![("tc.a".into(), json!(1)), ("tc.b".into(), json!("x"))]
}

#[test]
fn every_kind_follows_its_definition() {
    let plan = DryRunPlan {
        image_sha256: "0".repeat(64),
        operator_values: Vec::new(),
        identity: id(),
        image_size: 64,
        sessions: vec![
            session("backup", GatePath::Read),
            session("write", GatePath::Write),
            session("read-back", GatePath::Read),
        ],
        missing: vec!["live flag", "backup directory"],
        partial_write: true,
        variants: vec![PlannedVariant {
            model: "B".into(),
            fields: vec!["f".into(), "g".into()],
        }],
        variant_confirmed: true,
        model_status: rigpack_spec::ModelStatus::Unverified,
        allow_unverified: true,
        compatibility: vec![
            PlannedCompat {
                radio: "C".into(),
                kind: CompatKind::WriteAsIs,
                conversion: None,
            },
            PlannedCompat {
                radio: "D".into(),
                kind: CompatKind::Convert,
                conversion: Some("rule".into()),
            },
        ],
        preserve: planned_preserve(),
        secret_views: vec![PlannedSecretView {
            key: "keys".into(),
            ranges: vec![Span { offset: 8, size: 4 }],
        }],
        allow_secret_change: true,
    };
    let digest = crate::plan_digest(&plan);
    let j = report_json(&Report::DryRun(plan), &[]);
    assert_eq!(j["plan_digest"], digest);
    assert_eq!(
        j["secret_views"],
        json!([{"key": "keys", "ranges": [{"offset": 8, "size": 4}]}])
    );
    assert_eq!(j["allow_secret_change"], true);
    assert_eq!(j["preserve"]["kind"], "clone");
    assert_eq!(j["preserve"]["sets"][0]["markers"][0]["value"], "3905");
    assert_eq!(j["preserve"]["sets"][0]["merges"][0]["mask"], "ff0f");
    assert_eq!(j["preserve"]["kind_parts"]["ranges"][0]["id"], "c1");
    assert_eq!(
        j["compatibility"],
        json!([
            {"radio": "C", "outcome": "write-as-is", "conversion": null},
            {"radio": "D", "outcome": "convert", "conversion": "rule"}
        ])
    );
    assert_eq!(j["kind"], "dry-run");
    assert_eq!(j["variants"][0]["model"], "B");
    assert_eq!(j["variants"][0]["fields"], json!(["f", "g"]));
    assert_eq!(j["variant_confirmed"], true);
    assert_eq!(j["model_status"], "unverified");
    assert_eq!(j["allow_unverified"], true);
    ok("dry_run", &j);
    ok("report", &j);

    let w = report_json(
        &Report::Written(Written {
            operator_values: vec![crate::operator::UsedOperatorValue {
                key: "tc.unit".into(),
                value: 7,
            }],
            identity: id(),
            backup: PathBuf::from("dir/backup.bin"),
            sidecar: PathBuf::from("dir/backup.json"),
            sha256: SHA.into(),
            reconnect_attempts: 1,
            blocks_written: 3,
            readback_tolerance: Vec::new(),
            generated: Vec::new(),
            compatibility: same(),
            preserve: applied(),
            secret_guard: SecretGuardRecord {
                checked: true,
                allow_secret_change: true,
                differing: vec![SecretDiff {
                    key: "keys".into(),
                    offset: 8,
                    size: 4,
                    region: "secrets".into(),
                }],
            },
            stored_payload: stored(),
        }),
        &[],
    );
    assert_eq!(
        w["stored_payload"],
        json!({"payload": "dir/payload.bin", "sha256": SHA, "size": 16,
               "plan": "dir/plan.json", "plan_sha256": SHA})
    );
    assert_eq!(
        w["secret_guard"],
        json!({"checked": true, "allow_secret_change": true, "differing": [
            {"key": "keys", "offset": 8, "size": 4, "region": "secrets"}
        ]})
    );
    assert_eq!(w["preserve"]["set"], "marked");
    assert_eq!(w["preserve"]["parts"][1]["kind"], "merge");
    assert_eq!(w["preserve"]["parts"][1]["changed"], 0);
    assert_eq!(w["readback_tolerance"], json!([]));
    assert_eq!(w["generated"], json!([]));
    ok("written", &w);
    ok("report", &w);
    assert_eq!(w["backup"], "dir/backup.bin");

    let u = report_json(
        &Report::Unchanged(Unchanged {
            identity: id(),
            backup: PathBuf::from("dir/backup.bin"),
            sidecar: PathBuf::from("dir/backup.json"),
            sha256: SHA.into(),
            compatibility: same(),
            preserve: PreserveRecord::default(),
            stored_payload: stored(),
        }),
        &[],
    );
    ok("unchanged", &u);
    ok("report", &u);

    let r = read_json(
        &ReadImage {
            identity: id(),
            image: vec![0; 64],
            backup: PathBuf::from("r.bin"),
            sidecar: PathBuf::from("r.json"),
            sha256: SHA.into(),
        },
        &[],
    );
    ok("read", &r);
    assert_eq!(r["bytes"], 64);
    assert!(r.get("image").is_none());

    let i = identify_json(&id(), &[]);
    assert_eq!(i["kind"], "identify");
    assert_eq!(i["identity"]["model"], "TC-1");
    ok("identify", &i);
    validate_def("machine_results.schema.json", "identify", &i, "top").unwrap();
    let mut extra = i.clone();
    extra["extra"] = json!(1);
    assert!(validate_def("machine_results.schema.json", "identify", &extra, "x").is_err());
    let mut other = i;
    other["kind"] = json!("read");
    assert!(validate_def("machine_results.schema.json", "identify", &other, "x").is_err());

    let g = live_values_json(&LiveValues {
        identity: id(),
        values: pairs(),
    });
    ok("live_get", &g);
    assert_eq!(g["values"][1], json!({"key": "tc.b", "value": "x"}));

    let lp = live_report_json(&LiveReport::DryRun(LivePlan {
        identity: id(),
        pairs: pairs(),
        sessions: vec![
            session("backup", GatePath::Read),
            session("live-get", GatePath::Read),
            session("live-set", GatePath::Write),
            session("live-read-back", GatePath::Read),
        ],
        missing: vec!["live flag"],
    }));
    ok("live_dry_run", &lp);
    ok("live_report", &lp);

    let ls = live_report_json(&LiveReport::Set(LiveSet {
        identity: id(),
        backup: PathBuf::from("b.bin"),
        sidecar: PathBuf::from("b.json"),
        sha256: SHA.into(),
        record: PathBuf::from("live.json"),
        old: pairs(),
        read_back: pairs(),
    }));
    ok("live_set", &ls);
    ok("live_report", &ls);
}

#[test]
fn backup_dir_missing_says_when_no_folder_is_given() {
    let none = DriverError::BackupDirMissing { path: None }.to_string();
    assert_eq!(none, "backup-dir-missing: no backup folder given");
    assert!(!none.contains("None"));
    let some = DriverError::BackupDirMissing {
        path: Some(std::path::PathBuf::from("backups")),
    }
    .to_string();
    assert!(some.contains("\"backups\"") && some.contains("does not accept files"));
}

#[test]
fn a_value_of_the_wrong_kind_or_shape_is_refused() {
    let w = report_json(
        &Report::Unchanged(Unchanged {
            identity: id(),
            backup: PathBuf::from("b"),
            sidecar: PathBuf::from("s"),
            sha256: SHA.into(),
            compatibility: same(),
            preserve: PreserveRecord::default(),
            stored_payload: stored(),
        }),
        &[],
    );
    assert!(validate_def("machine_results.schema.json", "written", &w, "x").is_err());
    let mut bad = w.clone();
    bad["sha256"] = json!("ABC");
    assert!(validate_def("machine_results.schema.json", "report", &bad, "x").is_err());
    let mut extra = w;
    extra["more"] = json!(1);
    assert!(validate_def("machine_results.schema.json", "unchanged", &extra, "x").is_err());
}

fn failure() -> Failure {
    Failure {
        reason: Reason::Timeout,
        step: "block_plan.read".into(),
        address: Some(0x10),
        key: None,
    }
}

/// One value of every variant. The match in `every_variant_is_listed` has no wildcard: a new variant does not
/// compile until it is added here.
fn every_variant() -> Vec<DriverError> {
    vec![
        DriverError::ImageUnknown,
        DriverError::ImageSizePlan {
            model: "TC-1".into(),
            image: 1,
            plan: 2,
        },
        DriverError::BackupDirMissing { path: None },
        DriverError::MachineFailed {
            session: "backup",
            failure: failure(),
        },
        DriverError::GateRefused {
            path: GatePath::Write,
            refusal: Refusal::Denied { deny: "d".into() },
        },
        DriverError::ModelMismatch {
            radio: "a".into(),
            image: "b".into(),
        },
        DriverError::VariantConfirmationRequired {
            radio: "a".into(),
            image: "b".into(),
            fields: vec!["f".into(), "g".into()],
        },
        DriverError::ModelStringMismatch {
            side: "image",
            model: "a".into(),
            offset: 8,
            size: 4,
            text: "b".into(),
        },
        DriverError::PreserveRefused {
            item: "part p".into(),
            message: "outside".into(),
        },
        DriverError::CloneNotDeclared { kind: "clone" },
        DriverError::SecretDiffers {
            view: "keys".into(),
            offset: 8,
            size: 4,
            region: "secrets".into(),
        },
        DriverError::PlanDiffers {
            expected: "aa".into(),
            actual: "bb".into(),
        },
        DriverError::ModelConversionFailed {
            radio: "a".into(),
            image: "b".into(),
            conversion: "c".into(),
            reason: "r".into(),
        },
        DriverError::DriftDetected {
            offset: 7,
            before: 1,
            after: 2,
        },
        DriverError::ModelAccessRefused {
            code: "model-unverified",
            model: "TC1A".into(),
            status: "unverified",
            message: "TC1A: unverified".into(),
        },
        DriverError::ModelAccessRefused {
            code: "model-unknown",
            model: "TC1A".into(),
            status: "unknown",
            message: "TC1A: unknown".into(),
        },
        DriverError::ModelAccessRefused {
            code: "model-write-not-allowed",
            model: "TC1A".into(),
            status: "verified",
            message: "TC1A: verified".into(),
        },
        DriverError::ModelAccessRefused {
            code: "model-read-not-allowed",
            model: "TC1A".into(),
            status: "verified",
            message: "TC1A: verified".into(),
        },
        DriverError::FirmwareMismatch {
            radio: "1".into(),
            image: "2".into(),
        },
        DriverError::FirmwareBelowMinimum {
            firmware: "0.5".into(),
            minimum: "1.0".into(),
        },
        DriverError::SizeMismatch { radio: 1, image: 2 },
        DriverError::BackupUnknown,
        DriverError::BackupExistsDifferent {
            path: PathBuf::from("b.bin"),
        },
        DriverError::PayloadExistsDifferent {
            path: PathBuf::from("p.bin"),
        },
        DriverError::PolicyRefused(PolicyRefusal::Size {
            backup: 1,
            image: 2,
        }),
        DriverError::BackupDigest {
            saved: "a".into(),
            got: "b".into(),
        },
        DriverError::WriteDisconnected { failure: failure() },
        DriverError::SendAfterDisconnect {
            session: "backup",
            frames: 1,
        },
        DriverError::AnnouncedBound {
            bound: "blocks".into(),
            announced: 9,
            limit: Some(8),
        },
        DriverError::ReconnectExhausted {
            attempts: 3,
            last: Some(crate::IoError::UsbPermissionDenied {
                operation: "open".to_string(),
            }),
        },
        DriverError::ReadbackMismatch {
            offset: 4,
            region: "tc.settings".into(),
            expected: 1,
            read: 2,
        },
        DriverError::GeneratedSourceMissing(rigpack_proto::SourceError {
            key: "stamp".to_string(),
            message: "the host name is missing".to_string(),
        }),
        DriverError::ServedBytesDiffer {
            offset: 6,
            region: "tc.settings".into(),
            detail: "the payload differs from the approved image".into(),
        },
        DriverError::RateNotFound {
            rates: vec![9600],
            attempts: 2,
        },
        DriverError::ProbeConfigure,
        DriverError::UndeclaredRate {
            rate: 1,
            declared: vec![9600],
        },
        DriverError::LiveKeys("none".into()),
        DriverError::LiveReadbackMismatch {
            key: "tc.a".into(),
            expected: json!(1),
            read: json!(2),
        },
        DriverError::LiveLinkNotOptedIn {
            key: "tc.link".into(),
        },
        DriverError::LiveInterrupted {
            restored: vec![("tc.a".into(), json!(1))],
        },
        DriverError::LiveRestoreFailed {
            not_restored: vec!["tc.a".into()],
            original: "live-interrupted".into(),
        },
        DriverError::BackupNotRadioRead {
            state: "other".into(),
        },
        DriverError::RestoreNotDeclared("the model TC1A".into()),
        DriverError::ReadNotDeclared("the diagnostic region 9".into()),
        DriverError::OperatorValue {
            code: "operator-value-missing",
            key: "tc.unit".into(),
            message: "the operator value is required".into(),
        },
        DriverError::OperatorValue {
            code: "operator-value-invalid",
            key: "tc.unit".into(),
            message: "the operator value is outside the range".into(),
        },
        DriverError::OperatorValue {
            code: "operator-value-unknown",
            key: "tc.other".into(),
            message: "no such operator value".into(),
        },
        DriverError::SecretMissing {
            slot: "tc.phrase".into(),
            min: 2,
            max: 4,
            encoding: "ascii",
        },
        DriverError::SecretInvalid {
            slot: "tc.phrase".into(),
            min: 2,
            max: 4,
            encoding: "ascii",
        },
        DriverError::UnlockRefused {
            session: "read".into(),
            step: "tc_unlock".into(),
        },
        DriverError::RelockFailed {
            session: "write".into(),
            step: "tc_relock".into(),
            sessions: vec!["write".into()],
            written: true,
        },
        DriverError::FileChangeRefused {
            action: "delete".into(),
        },
        DriverError::ExportDirMissing {
            path: PathBuf::from("out"),
        },
        DriverError::ExportExistsDifferent {
            path: PathBuf::from("out/a.dat"),
        },
        DriverError::FileNameUnsafe {
            name: "../a".into(),
        },
        DriverError::RestoreRestartTimeout {
            limit_ms: 600,
            probes: 6,
        },
        DriverError::Interrupted,
        DriverError::Left {
            error: Box::new(DriverError::ImageUnknown),
            leave: LeaveOutcome::Answered,
        },
        DriverError::Pack(ProtoError::Spec {
            step: "s".into(),
            message: "m".into(),
        }),
        DriverError::Io(IoError::Timeout),
        DriverError::BackupIo {
            path: PathBuf::from("b.bin"),
            source: std::io::Error::other("x"),
        },
        DriverError::PayloadIo {
            path: PathBuf::from("p.bin"),
            source: std::io::Error::other("x"),
        },
    ]
}

#[test]
fn every_variant_is_listed() {
    let all = every_variant();
    for e in &all {
        // exhaustive on purpose
        match e {
            DriverError::ImageUnknown
            | DriverError::ImageSizePlan { .. }
            | DriverError::BackupDirMissing { .. }
            | DriverError::MachineFailed { .. }
            | DriverError::GateRefused { .. }
            | DriverError::ModelMismatch { .. }
            | DriverError::VariantConfirmationRequired { .. }
            | DriverError::ModelAccessRefused { .. }
            | DriverError::ModelStringMismatch { .. }
            | DriverError::ModelConversionFailed { .. }
            | DriverError::PreserveRefused { .. }
            | DriverError::CloneNotDeclared { .. }
            | DriverError::SecretDiffers { .. }
            | DriverError::PlanDiffers { .. }
            | DriverError::DriftDetected { .. }
            | DriverError::FirmwareMismatch { .. }
            | DriverError::FirmwareBelowMinimum { .. }
            | DriverError::SizeMismatch { .. }
            | DriverError::BackupUnknown
            | DriverError::BackupExistsDifferent { .. }
            | DriverError::PayloadExistsDifferent { .. }
            | DriverError::PolicyRefused(_)
            | DriverError::BackupDigest { .. }
            | DriverError::WriteDisconnected { .. }
            | DriverError::SendAfterDisconnect { .. }
            | DriverError::AnnouncedBound { .. }
            | DriverError::ReconnectExhausted { .. }
            | DriverError::ReadbackMismatch { .. }
            | DriverError::GeneratedSourceMissing(_)
            | DriverError::ServedBytesDiffer { .. }
            | DriverError::RateNotFound { .. }
            | DriverError::ProbeConfigure
            | DriverError::UndeclaredRate { .. }
            | DriverError::LiveKeys(_)
            | DriverError::LiveReadbackMismatch { .. }
            | DriverError::LiveLinkNotOptedIn { .. }
            | DriverError::LiveInterrupted { .. }
            | DriverError::LiveRestoreFailed { .. }
            | DriverError::LiveRestored { .. }
            | DriverError::BackupNotRadioRead { .. }
            | DriverError::RestoreNotDeclared(_)
            | DriverError::ReadNotDeclared(_)
            | DriverError::OperatorValue { .. }
            | DriverError::SecretMissing { .. }
            | DriverError::SecretInvalid { .. }
            | DriverError::UnlockRefused { .. }
            | DriverError::RelockFailed { .. }
            | DriverError::FileChangeRefused { .. }
            | DriverError::ExportDirMissing { .. }
            | DriverError::ExportExistsDifferent { .. }
            | DriverError::FileNameUnsafe { .. }
            | DriverError::RestoreRestartTimeout { .. }
            | DriverError::Interrupted
            | DriverError::Left { .. }
            | DriverError::Pack(_)
            | DriverError::Io(_)
            | DriverError::PayloadIo { .. }
            | DriverError::BackupIo { .. } => {}
        }
        let j = error_json(e);
        ok("driver_error", &j);
        assert_eq!(j["code"], e.code());
        assert!(!j["message"].as_str().unwrap().is_empty());
    }
    // a wrapper (`Left`, `LiveRestored`) carries the code of the error it wraps
    let own: Vec<&DriverError> = all
        .iter()
        .filter(|e| !matches!(e, DriverError::Left { .. }))
        .collect();
    let codes: BTreeSet<String> = own.iter().map(|e| e.code().to_string()).collect();
    assert_eq!(codes.len(), own.len(), "one value per variant");
    let def = &schema("machine_results.schema.json").unwrap()["$defs"]["driver_error"];
    let in_schema: BTreeSet<String> = def["properties"]["code"]["enum"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c.as_str().unwrap().to_string())
        .collect();
    assert_eq!(codes, in_schema);
}

#[test]
fn an_unknown_code_is_refused() {
    let bad = json!({"code": "no-such-code", "message": "m"});
    assert!(validate_def("machine_results.schema.json", "driver_error", &bad, "x").is_err());
}

#[test]
fn the_tolerance_list_is_json_in_declaration_order() {
    use rigpack_proto::{Tolerance, ToleranceKind};
    let list = [
        Tolerance {
            kind: ToleranceKind::Mask,
            key: "m".into(),
            offset: 4,
            size: 2,
            count: 1,
        },
        Tolerance {
            kind: ToleranceKind::CommitRewritten,
            key: "r".into(),
            offset: 10,
            size: 4,
            count: 0,
        },
    ];
    let v = crate::report::tolerance_json(&list);
    assert_eq!(
        v,
        serde_json::json!([
            {"kind": "mask", "key": "m", "offset": 4, "size": 2, "count": 1},
            {"kind": "commit-rewritten", "key": "r", "offset": 10, "size": 4, "count": 0},
        ])
    );
    assert_eq!(crate::report::tolerance_json(&[]), serde_json::json!([]));
}

#[test]
fn a_live_set_with_a_refused_an_unchanged_a_restored_and_a_link_item_lists_each_in_its_place() {
    let set = LiveSet {
        identity: id(),
        backup: PathBuf::from("b.bin"),
        sidecar: PathBuf::from("b.json"),
        sha256: SHA.into(),
        record: PathBuf::from("live.json"),
        old: pairs(),
        read_back: pairs(),
    };
    let detail = LiveDetail {
        items: vec![
            ("tc.a".into(), LiveItemStatus::Refused),
            ("tc.b".into(), LiveItemStatus::Unchanged),
            ("tc.c".into(), LiveItemStatus::UnansweredInBackup),
            ("tc.t".into(), LiveItemStatus::Set),
            ("tc.link".into(), LiveItemStatus::Set),
        ],
        restored: vec![("tc.t".into(), json!(2))],
        not_read_back: vec!["tc.link".into()],
    };
    let j = live_set_detail_json(&set, &detail);
    ok("live_set", &j);
    ok("live_report", &j);
    let statuses: Vec<&str> = j["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["status"].as_str().unwrap())
        .collect();
    assert_eq!(
        statuses,
        ["refused", "unchanged", "unanswered-in-backup", "set", "set"]
    );
    assert_eq!(j["restored"][0], json!({"key": "tc.t", "value": 2}));
    assert_eq!(j["not_read_back"], json!(["tc.link"]));
    assert_eq!(live_detail_json(&detail)["items"][4]["key"], "tc.link");
    // a status outside the list is refused
    let mut bad = j.clone();
    bad["items"][0]["status"] = json!("skipped");
    assert!(validate_def("machine_results.schema.json", "live_set", &bad, "x").is_err());
}

#[test]
fn the_errors_of_a_live_set_that_ran_restores_carry_the_restored_and_the_not_restored_items() {
    let restored = vec![("tc.t".to_string(), json!(2))];
    let wrapped = DriverError::LiveRestored {
        error: Box::new(DriverError::LiveKeys("x".into())),
        restored: restored.clone(),
    };
    assert_eq!(wrapped.code(), "live-keys");
    let j = error_json(&wrapped);
    ok("driver_error", &j);
    assert_eq!(j["restored"][0]["key"], "tc.t");
    let i = error_json(&DriverError::LiveInterrupted { restored });
    ok("driver_error", &i);
    assert_eq!(i["code"], "live-interrupted");
    let f = error_json(&DriverError::LiveRestoreFailed {
        not_restored: vec!["tc.t".into()],
        original: "live-interrupted".into(),
    });
    ok("driver_error", &f);
    assert_eq!(f["not_restored"], json!(["tc.t"]));
    assert_eq!(f["original_code"], "live-interrupted");
    assert!(f.get("restored").is_none());
    let n = error_json(&DriverError::LiveInterrupted { restored: vec![] });
    assert!(n["message"].as_str().unwrap().contains("none"));
}

#[test]
fn a_leave_outcome_is_in_the_error_json_and_never_changes_the_code() {
    for leave in LeaveOutcome::ALL {
        let e = DriverError::Left {
            error: Box::new(DriverError::Interrupted),
            leave,
        };
        assert_eq!(e.code(), "interrupted");
        assert_eq!(e.leave(), Some(leave));
        let j = error_json(&e);
        ok("driver_error", &j);
        assert_eq!(j["code"], "interrupted");
        assert_eq!(j["leave"], leave.name());
        assert!(j["message"].as_str().unwrap().contains(leave.name()));
    }
    let names: Vec<_> = LeaveOutcome::ALL.iter().map(|l| l.to_string()).collect();
    assert_eq!(names, ["answered", "unanswered", "unsent", "refused"]);
    // a session that never entered the mode carries no leave record
    let plain = error_json(&DriverError::Interrupted);
    ok("driver_error", &plain);
    assert!(plain.get("leave").is_none());
    assert_eq!(DriverError::ImageUnknown.leave(), None);
    // a leave behind a restored live set is still seen
    let wrapped = DriverError::LiveRestored {
        error: Box::new(DriverError::Left {
            error: Box::new(DriverError::ImageUnknown),
            leave: LeaveOutcome::Unsent,
        }),
        restored: vec![],
    };
    assert_eq!(wrapped.leave(), Some(LeaveOutcome::Unsent));
    // a leave outside the four values is refused by the schema
    let mut bad = plain.clone();
    bad["leave"] = json!("skipped");
    assert!(validate_def("machine_results.schema.json", "driver_error", &bad, "x").is_err());
}

fn restore_plan() -> RestorePlan {
    RestorePlan {
        write: DryRunPlan {
            image_sha256: "0".repeat(64),
            operator_values: Vec::new(),
            identity: id(),
            image_size: 64,
            sessions: vec![session("backup", GatePath::Read)],
            missing: vec!["live flag"],
            partial_write: false,
            variants: vec![],
            variant_confirmed: false,
            model_status: rigpack_spec::ModelStatus::Verified,
            allow_unverified: false,
            compatibility: vec![],
            preserve: PlannedPreserve::default(),
            secret_views: Vec::new(),
            allow_secret_change: false,
        },
        limit_ms: 600,
        poll_ms: 100,
        live_set: LivePlan {
            identity: id(),
            pairs: pairs(),
            sessions: vec![session("live-set", GatePath::Write)],
            missing: vec!["live flag"],
        },
        temporary: vec!["tc.a".into()],
    }
}

#[test]
fn a_restore_result_lists_the_three_steps_in_order_and_validates() {
    let j = restore_json(&RestoreReport::DryRun(Box::new(restore_plan())), &[]);
    ok("restore_report", &j);
    let names: Vec<&str> = j["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["step"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["write", "restart", "live-set"]);
    assert_eq!(j["steps"][1]["limit_ms"], 600);
    assert_eq!(j["steps"][2]["temporary"], json!(["tc.a"]));

    let set = LiveSet {
        identity: id(),
        backup: PathBuf::from("b.bin"),
        sidecar: PathBuf::from("b.json"),
        sha256: SHA.into(),
        record: PathBuf::from("live.json"),
        old: pairs(),
        read_back: pairs(),
    };
    let done = RestoreDone {
        write: Report::Unchanged(Unchanged {
            identity: id(),
            backup: PathBuf::from("b.bin"),
            sidecar: PathBuf::from("b.json"),
            sha256: SHA.into(),
            compatibility: same(),
            preserve: PreserveRecord::default(),
            stored_payload: stored(),
        }),
        restart: RestartWait {
            probes: 3,
            waited_ms: 200,
        },
        live_set: LiveOutcome {
            report: LiveReport::Set(set),
            detail: LiveDetail {
                items: vec![("tc.a".into(), LiveItemStatus::Set)],
                restored: vec![],
                not_read_back: vec![],
            },
        },
    };
    let j = restore_json(&RestoreReport::Done(Box::new(done.clone())), &[]);
    ok("restore_report", &j);
    assert_eq!(j["kind"], "restore");
    assert_eq!(
        j["steps"][1],
        json!({"step": "restart", "probes": 3, "waited_ms": 200})
    );
    let mut dry = done;
    dry.live_set.report = LiveReport::DryRun(restore_plan().live_set);
    ok(
        "restore_report",
        &restore_json(&RestoreReport::Done(Box::new(dry)), &[]),
    );
}

#[test]
fn the_restore_report_is_no_larger_than_its_plan_plus_a_pointer() {
    assert!(
        std::mem::size_of::<RestoreReport>()
            <= std::mem::size_of::<RestorePlan>() + std::mem::size_of::<usize>()
    );
}

#[test]
fn the_failure_of_each_step_is_a_driver_error_that_names_the_step() {
    let failures = [
        (
            Some(RestoreStep::Write),
            DriverError::ReadbackMismatch {
                offset: 1,
                region: "r".into(),
                expected: 1,
                read: 2,
            },
        ),
        (
            Some(RestoreStep::Restart),
            DriverError::RestoreRestartTimeout {
                limit_ms: 600,
                probes: 6,
            },
        ),
        (
            Some(RestoreStep::LiveSet),
            DriverError::LiveInterrupted { restored: vec![] },
        ),
        (
            None,
            DriverError::BackupNotRadioRead {
                state: "other".into(),
            },
        ),
    ];
    for (step, error) in failures {
        let code = error.code();
        let e = RestoreError { step, error };
        assert_eq!(e.code(), code);
        let j = restore_error_json(&e, &[]);
        ok("driver_error", &j);
        assert_eq!(j["code"], code);
        assert_eq!(
            j.get("step").and_then(Value::as_str),
            step.map(RestoreStep::name)
        );
        assert!(e.to_string().starts_with(code));
    }
}

#[test]
fn the_diagnostic_and_record_results_follow_their_definitions() {
    let d = DiagnosticBlob {
        identity: id(),
        region: 2,
        data: vec![1, 2, 3],
        file: PathBuf::from("dir/diag-blob.bin"),
        sidecar: PathBuf::from("dir/diag-blob.bin.json"),
        sha256: SHA.to_string(),
    };
    let j = diagnostic_json(&d);
    ok("diagnostic", &j);
    assert_eq!(
        (j["kind"].as_str(), j["bytes"].as_u64()),
        (Some("diagnostic"), Some(3))
    );
    assert_eq!(j["region"], 2);
    assert!(j.get("data").is_none());
    let r = RecordBytes {
        identity: id(),
        id: 1,
        sub: 4,
        data: vec![0xab, 0x01],
        sha256: SHA.to_string(),
    };
    let j = record_json(&r);
    ok("record", &j);
    assert_eq!(j["hex"], "ab01");
    assert_eq!((j["id"].as_u64(), j["sub"].as_u64()), (Some(1), Some(4)));
}

#[test]
fn the_file_results_follow_their_definitions() {
    let list = FileList {
        identity: id(),
        entries: vec![
            FileItem {
                index: 0,
                name: "a.dat".into(),
                size: 100,
            },
            FileItem {
                index: 1,
                name: "b.dat".into(),
                size: 0,
            },
        ],
    };
    let j = files_json(&list);
    ok("files", &j);
    assert_eq!(j["entries"][1]["name"], "b.dat");
    let x = FileExport {
        identity: id(),
        index: 0,
        name: "a.dat".into(),
        size: 100,
        path: PathBuf::from("out/a.dat"),
        sha256: SHA.to_string(),
        already_present: true,
    };
    let j = file_export_json(&x);
    ok("file_export", &j);
    assert_eq!(
        (j["kind"].as_str(), j["already_present"].as_bool()),
        (Some("file-export"), Some(true))
    );
    assert!(j.get("data").is_none());
}

#[test]
fn a_written_and_an_unchanged_report_name_each_of_the_four_compatibility_outcomes() {
    let cases = [
        (CompatKind::SameModel, "same-model", None),
        (CompatKind::Variant, "variant", None),
        (CompatKind::WriteAsIs, "write-as-is", None),
        (CompatKind::Convert, "convert", Some("rule")),
    ];
    for (kind, name, conversion) in cases {
        let c = CompatResult {
            image_model: "A".into(),
            radio_model: "B".into(),
            kind,
            conversion: conversion.map(str::to_string),
        };
        let want = json!({"image_model": "A", "radio_model": "B", "outcome": name, "conversion": conversion});
        let w = report_json(
            &Report::Written(Written {
                operator_values: Vec::new(),
                identity: id(),
                backup: PathBuf::from("dir/backup.bin"),
                sidecar: PathBuf::from("dir/backup.json"),
                sha256: SHA.into(),
                reconnect_attempts: 0,
                blocks_written: 1,
                readback_tolerance: Vec::new(),
                generated: Vec::new(),
                compatibility: c.clone(),
                preserve: PreserveRecord::default(),
                secret_guard: SecretGuardRecord::default(),
                stored_payload: stored(),
            }),
            &[],
        );
        assert_eq!(w["compatibility"], want, "{name}");
        ok("report", &w);
        let u = report_json(
            &Report::Unchanged(Unchanged {
                identity: id(),
                backup: PathBuf::from("dir/backup.bin"),
                sidecar: PathBuf::from("dir/backup.json"),
                sha256: SHA.into(),
                compatibility: c,
                preserve: PreserveRecord::default(),
                stored_payload: stored(),
            }),
            &[],
        );
        assert_eq!(u["compatibility"], want, "{name}");
        ok("report", &u);
    }
}

#[test]
fn the_compatibility_refusals_have_codes_that_follow_the_schema_and_exit_with_4() {
    let string = DriverError::ModelStringMismatch {
        side: "image",
        model: "A".into(),
        offset: 4,
        size: 4,
        text: "B".into(),
    };
    let convert = DriverError::ModelConversionFailed {
        radio: "B".into(),
        image: "A".into(),
        conversion: "rule".into(),
        reason: "no".into(),
    };
    for (e, code) in [
        (string, "model-string-mismatch"),
        (convert, "model-conversion-failed"),
    ] {
        let j = error_json(&e);
        assert_eq!(j["code"], code);
        assert_eq!(exit_of_code(code), 4);
        assert!(e.to_string().starts_with(code), "{e}");
        validate_def("machine_results.schema.json", "driver_error", &j, "x").unwrap();
    }
}

#[test]
fn the_preserve_errors_have_codes_messages_and_exit_four() {
    let e = DriverError::PreserveRefused {
        item: "part m1".into(),
        message: "it leaves the image".into(),
    };
    assert_eq!(e.code(), "preserve-refused");
    assert!(e.to_string().contains("part m1"));
    assert_eq!(exit_of_code(e.code()), 4);
    let c = DriverError::CloneNotDeclared { kind: "clone" };
    assert_eq!(c.code(), "clone-not-declared");
    assert!(c.to_string().contains("clone"));
    assert_eq!(exit_of_code(c.code()), 4);
    assert_eq!(error_json(&c)["code"], "clone-not-declared");
}

#[test]
fn the_secret_error_names_the_view_the_range_and_the_region_and_exits_four() {
    let e = DriverError::SecretDiffers {
        view: "keys".into(),
        offset: 8,
        size: 4,
        region: "secrets".into(),
    };
    assert_eq!(e.code(), "secret-differs");
    assert_eq!(exit_of_code(e.code()), 4);
    let text = format!("{e} {e:?}");
    for part in ["keys", "8", "4", "secrets"] {
        assert!(text.contains(part), "{part}");
    }
    let j = error_json(&e);
    assert_eq!(
        (&j["view"], &j["offset"], &j["size"], &j["region"]),
        (&json!("keys"), &json!(8), &json!(4), &json!("secrets"))
    );
    validate_def("machine_results.schema.json", "driver_error", &j, "x").unwrap();
}

#[test]
fn a_written_or_unchanged_report_needs_stored_payload() {
    let u = report_json(
        &Report::Unchanged(Unchanged {
            identity: id(),
            backup: PathBuf::from("b"),
            sidecar: PathBuf::from("s"),
            sha256: SHA.into(),
            compatibility: same(),
            preserve: PreserveRecord::default(),
            stored_payload: stored(),
        }),
        &[],
    );
    ok("unchanged", &u);
    let mut bad = u.clone();
    bad.as_object_mut().unwrap().remove("stored_payload");
    assert!(validate_def("machine_results.schema.json", "unchanged", &bad, "x").is_err());
    assert!(validate_def("machine_results.schema.json", "report", &bad, "x").is_err());
    let mut zero = u.clone();
    zero["stored_payload"]["size"] = json!(0);
    assert!(validate_def("machine_results.schema.json", "unchanged", &zero, "x").is_err());
}

#[test]
fn events_have_four_members_and_reports_require_them() {
    let ok =
        |def: &str, v: &Value| validate_def("machine_results.schema.json", def, v, def).is_ok();
    let event = crate::RadioEvent {
        session: "read".to_string(),
        id: "noted".to_string(),
        at_ms: 7,
        frame: vec![0xA5, 0x00, 0x0F],
        warning: None,
    };
    let identity = rigpack_proto::Identity {
        model: "m".to_string(),
        firmware: "f".to_string(),
        size: 4,
    };
    let none = crate::report::identify_json(&identity, &[]);
    assert_eq!(none["events"], json!([]));
    assert!(ok("identify", &none));
    let one = crate::report::identify_json(&identity, std::slice::from_ref(&event));
    assert_eq!(
        one["events"],
        json!([{"session": "read", "id": "noted", "at_ms": 7, "hex": "a5000f"}])
    );
    assert!(ok("identify", &one));
    assert_eq!(
        crate::report::event_lines(std::slice::from_ref(&event)),
        ["event: session read id noted at 7 ms: a5000f"]
    );
    let mut extra = one.clone();
    extra["events"][0]["other"] = json!(1);
    assert!(!ok("identify", &extra));
    let mut missing = one;
    missing.as_object_mut().unwrap().remove("events");
    assert!(!ok("identify", &missing));

    let error = DriverError::Interrupted;
    let plain = crate::report::error_json(&error);
    assert!(plain.get("events").is_none());
    assert!(ok("driver_error", &plain));
    let with = crate::report::run_error_json(&error, std::slice::from_ref(&event));
    assert_eq!(with["code"], plain["code"]);
    assert_eq!(with["message"], plain["message"]);
    assert_eq!(with["events"].as_array().unwrap().len(), 1);
    assert!(ok("driver_error", &with));
}

#[test]
fn relock_failed_says_whether_the_write_was_done_and_lists_every_failed_session() {
    let after_write = DriverError::RelockFailed {
        session: "write".into(),
        step: "tc_relock".into(),
        sessions: vec!["write".into(), "verify".into()],
        written: true,
    }
    .to_string();
    assert!(
        after_write.contains("write, verify sessions"),
        "{after_write}"
    );
    assert!(
        after_write.contains("the write was done and verified and is kept"),
        "{after_write}"
    );
    let before = DriverError::RelockFailed {
        session: "backup".into(),
        step: "tc_relock".into(),
        sessions: vec!["backup".into()],
        written: false,
    }
    .to_string();
    assert!(before.contains("the backup session"), "{before}");
    assert!(before.contains("nothing further was written"), "{before}");
}

#[test]
fn subscription_warnings_are_listed_only_when_there_are_some() {
    use crate::{SubscriptionFrameKind as Kind, SubscriptionOutcome as Out, SubscriptionWarning};
    let ok =
        |def: &str, v: &Value| validate_def("machine_results.schema.json", def, v, def).is_ok();
    let identity = rigpack_proto::Identity {
        model: "m".to_string(),
        firmware: "f".to_string(),
        size: 4,
    };
    let image = crate::ReadImage {
        identity: identity.clone(),
        image: vec![0; 4],
        backup: "b".into(),
        sidecar: "s".into(),
        sha256: "0".repeat(64),
    };
    let warn = |event: &str, frame, outcome| {
        crate::RadioEvent::warning("read", event, SubscriptionWarning { frame, outcome })
    };
    let note = crate::RadioEvent {
        session: "read".to_string(),
        id: "noted".to_string(),
        at_ms: 7,
        frame: vec![0xA5],
        warning: None,
    };
    let plain = crate::report::read_json(&image, std::slice::from_ref(&note));
    assert!(plain.get("subscription_warnings").is_none());
    assert!(ok("read", &plain));
    let list = [
        note,
        warn("alert", Kind::Subscribe, Out::Refused),
        warn("alert", Kind::Cancel, Out::GateRefused),
        warn("noted", Kind::Cancel, Out::Unanswered),
        warn("noted", Kind::Subscribe, Out::Unsent),
    ];
    let with = crate::report::read_json(&image, &list);
    assert_eq!(with["events"].as_array().unwrap().len(), 1);
    assert_eq!(
        with["subscription_warnings"][1],
        json!({"session": "read", "event": "alert", "frame": "cancel", "outcome": "gate-refused"})
    );
    assert_eq!(with["subscription_warnings"].as_array().unwrap().len(), 4);
    assert!(ok("read", &with));
    let error = crate::report::run_error_json(&DriverError::Io(crate::IoError::Timeout), &list);
    assert!(ok("driver_error", &error));
    assert_eq!(
        error["subscription_warnings"],
        with["subscription_warnings"]
    );
    let lines = crate::report::event_lines(&list);
    assert_eq!(lines.len(), 5);
    assert!(lines[1].contains("the subscribe frame was refused"));
    // no frame bytes
    assert!(!with["subscription_warnings"].to_string().contains("hex"));
    let mut bad = with.clone();
    bad["subscription_warnings"] = json!([]);
    assert!(!ok("read", &bad));
    bad["subscription_warnings"] =
        json!([{"session": "read", "event": "a", "frame": "x", "outcome": "refused"}]);
    assert!(!ok("read", &bad));
}

// ------------------------------------------------------------------------------ decoded event bodies (ADR 0040 WP-E3)

mod decoded {
    use rigpack_proto::{BodyBitOrder, BodyField, EventBody, EventDef, Identity};
    use serde_json::{json, Value};

    use super::{id, ok, restore_plan, ReadImage, Report, RestoreError, RestoreReport};
    use crate::report::{
        event_lines, event_lines_with, events_json, events_json_with, identify_json,
        identify_json_with, read_json, read_json_with, report_json, report_json_with,
        restore_error_json, restore_error_json_with, restore_json, restore_json_with,
        run_error_json, run_error_json_with,
    };
    use crate::{DriverError, RadioEvent};

    fn def(id: &str, with_body: bool) -> EventDef {
        EventDef {
            id: id.to_string(),
            framing: "f".to_string(),
            offset: 0,
            bytes: vec![0xA5],
            doc: String::new(),
            body: with_body.then(|| EventBody {
                record: "r".to_string(),
                offset: 1,
                bit_order: BodyBitOrder::Lsb0,
                fields: vec![
                    BodyField {
                        key: "r.mode".to_string(),
                        ty: "bits".to_string(),
                        bits: vec![0, 1, 2],
                    },
                    BodyField {
                        key: "r.on".to_string(),
                        ty: "flag".to_string(),
                        bits: vec![3],
                    },
                ],
            }),
        }
    }

    fn defs() -> Vec<EventDef> {
        vec![def("plain", false), def("state", true)]
    }

    fn event(id: &str, frame: &[u8]) -> RadioEvent {
        RadioEvent {
            session: "read".to_string(),
            id: id.to_string(),
            at_ms: 7,
            frame: frame.to_vec(),
            warning: None,
        }
    }

    /// `state` decodes (mode 5, on), `short` has a body but too short a frame, `plain` has no body, `other` no entry.
    fn list() -> Vec<RadioEvent> {
        vec![
            event("state", &[0xA5, 0x0D]),
            event("state", &[0xA5]),
            event("plain", &[0xA5, 0x0D]),
            event("other", &[0x01, 0x02]),
        ]
    }

    fn decoded_of(v: &Value) -> Vec<Option<Value>> {
        v["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e.get("decoded").cloned())
            .collect()
    }

    fn want() -> Vec<Option<Value>> {
        vec![
            Some(json!([
                {"field": "r.mode", "bits": [0, 1, 2], "value": 5},
                {"field": "r.on", "bits": [3], "value": true}
            ])),
            None,
            None,
            None,
        ]
    }

    fn image() -> ReadImage {
        ReadImage {
            identity: id(),
            image: vec![0; 4],
            backup: "b".into(),
            sidecar: "s".into(),
            sha256: "0".repeat(64),
        }
    }

    #[test]
    fn an_empty_definition_list_changes_nothing_in_any_output() {
        let events = list();
        assert_eq!(events_json_with(&events, &[]), events_json(&events));
        assert_eq!(event_lines_with(&events, &[]), event_lines(&events));
        let identity: Identity = id();
        assert_eq!(
            identify_json_with(&identity, &events, &[]),
            identify_json(&identity, &events)
        );
        assert_eq!(
            read_json_with(&image(), &events, &[]),
            read_json(&image(), &events)
        );
        let error = DriverError::Interrupted;
        assert_eq!(
            run_error_json_with(&error, &events, &[]),
            run_error_json(&error, &events)
        );
        let plan = Report::DryRun(restore_plan().write);
        assert_eq!(
            report_json_with(&plan, &events, &[]),
            report_json(&plan, &events)
        );
        let restore = RestoreReport::DryRun(Box::new(restore_plan()));
        assert_eq!(
            restore_json_with(&restore, &events, &[]),
            restore_json(&restore, &events)
        );
        let e = RestoreError {
            step: None,
            error: DriverError::Interrupted,
        };
        assert_eq!(
            restore_error_json_with(&e, &events, &[]),
            restore_error_json(&e, &events)
        );
        assert!(decoded_of(&read_json(&image(), &events))
            .iter()
            .all(Option::is_none));
    }

    #[test]
    fn every_report_and_error_decodes_the_events_that_have_a_body_and_validates() {
        let events = list();
        let defs = defs();
        let outputs = [
            ("identify", identify_json_with(&id(), &events, &defs)),
            ("read", read_json_with(&image(), &events, &defs)),
            (
                "report",
                report_json_with(&Report::DryRun(restore_plan().write), &events, &defs),
            ),
            (
                "restore_report",
                restore_json_with(
                    &RestoreReport::DryRun(Box::new(restore_plan())),
                    &events,
                    &defs,
                ),
            ),
            (
                "driver_error",
                run_error_json_with(&DriverError::Interrupted, &events, &defs),
            ),
            (
                "driver_error",
                restore_error_json_with(
                    &RestoreError {
                        step: None,
                        error: DriverError::Interrupted,
                    },
                    &events,
                    &defs,
                ),
            ),
        ];
        for (def_name, v) in outputs {
            assert_eq!(decoded_of(&v), want(), "{def_name}");
            ok(def_name, &v);
            // the other members and the other entries are as without definitions
            let mut stripped = v.clone();
            for e in stripped["events"].as_array_mut().unwrap() {
                e.as_object_mut().unwrap().remove("decoded");
            }
            assert_eq!(stripped["events"], events_json(&events));
        }
    }

    #[test]
    fn the_text_line_of_a_decoded_event_appends_the_pairs_and_other_lines_stay() {
        let events = list();
        let plain = event_lines(&events);
        let lines = event_lines_with(&events, &defs());
        assert_eq!(lines.len(), plain.len());
        assert_eq!(
            lines[0],
            format!("{}; decoded: r.mode=5, r.on=true", plain[0])
        );
        assert_eq!(lines[1..], plain[1..]);
    }

    #[test]
    fn subscription_warnings_never_get_decoded_entries() {
        use crate::{SubscriptionFrameKind, SubscriptionOutcome, SubscriptionWarning};
        let mut events = list();
        events.push(RadioEvent::warning(
            "read",
            "state",
            SubscriptionWarning {
                frame: SubscriptionFrameKind::Subscribe,
                outcome: SubscriptionOutcome::Refused,
            },
        ));
        let with = read_json_with(&image(), &events, &defs());
        let without = read_json(&image(), &events);
        assert_eq!(
            with["subscription_warnings"],
            without["subscription_warnings"]
        );
        assert!(!with["subscription_warnings"]
            .to_string()
            .contains("decoded"));
        let lines = event_lines_with(&events, &defs());
        assert_eq!(lines.last(), event_lines(&events).last());
        ok("read", &with);
    }

    fn sources(dir: &std::path::Path, out: &mut Vec<(String, String)>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push((
                    path.display().to_string(),
                    std::fs::read_to_string(&path).unwrap(),
                ));
            }
        }
    }

    /// Decoding is information only (ADR 0040): nothing that decides a run reads a decoded body or the pack's event
    /// definitions.
    #[test]
    fn no_driver_gate_write_policy_machine_or_session_source_uses_the_decode() {
        let io = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let proto = io.join("../../rigpack-proto/src");
        let mut files = Vec::new();
        sources(&io.join("driver"), &mut files);
        sources(&proto.join("gate"), &mut files);
        sources(&proto.join("write_policy"), &mut files);
        for name in [
            "machine.rs",
            "plan.rs",
            "subscriptions.rs",
            "live_memory.rs",
        ] {
            let path = proto.join(name);
            files.push((
                path.display().to_string(),
                std::fs::read_to_string(&path).unwrap(),
            ));
        }
        assert!(files.len() > 10);
        for (name, text) in files {
            for needle in ["decode_body", "event_defs", "DecodedField", "DecodedValue"] {
                assert!(!text.contains(needle), "{name} uses {needle}");
            }
        }
    }
}
