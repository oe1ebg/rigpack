//! The JSON forms of the driver results follow `machine_results.schema.json` (SPEC R3, R10).

use std::collections::BTreeSet;
use std::path::PathBuf;

use rigpack_proto::{
    Failure, GatePath, Identity, PlannedVariant, PolicyRefusal, ProtoError, Reason, Refusal,
};
use rigpack_spec::schema::{schema, validate_def};
use serde_json::{json, Value};

use crate::driver::{
    DryRunPlan, LivePlan, LiveReport, LiveSet, LiveValues, PlannedSession, ReadImage, Report,
    Unchanged, Written,
};
use crate::report::{
    error_json, identify_json, live_report_json, live_values_json, read_json, report_json,
};
use crate::{DriverError, IoError};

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

fn pairs() -> Vec<(String, Value)> {
    vec![("tc.a".into(), json!(1)), ("tc.b".into(), json!("x"))]
}

#[test]
fn every_kind_follows_its_definition() {
    let plan = DryRunPlan {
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
    };
    let j = report_json(&Report::DryRun(plan));
    assert_eq!(j["kind"], "dry-run");
    assert_eq!(j["variants"][0]["model"], "B");
    assert_eq!(j["variants"][0]["fields"], json!(["f", "g"]));
    assert_eq!(j["variant_confirmed"], true);
    ok("dry_run", &j);
    ok("report", &j);

    let w = report_json(&Report::Written(Written {
        identity: id(),
        backup: PathBuf::from("dir/backup.bin"),
        sidecar: PathBuf::from("dir/backup.json"),
        sha256: SHA.into(),
        reconnect_attempts: 1,
        blocks_written: 3,
        readback_tolerance: Vec::new(),
        generated: Vec::new(),
    }));
    assert_eq!(w["readback_tolerance"], json!([]));
    assert_eq!(w["generated"], json!([]));
    ok("written", &w);
    ok("report", &w);
    assert_eq!(w["backup"], "dir/backup.bin");

    let u = report_json(&Report::Unchanged(Unchanged {
        identity: id(),
        backup: PathBuf::from("dir/backup.bin"),
        sidecar: PathBuf::from("dir/backup.json"),
        sha256: SHA.into(),
    }));
    ok("unchanged", &u);
    ok("report", &u);

    let r = read_json(&ReadImage {
        identity: id(),
        image: vec![0; 64],
        backup: PathBuf::from("r.bin"),
        sidecar: PathBuf::from("r.json"),
        sha256: SHA.into(),
    });
    ok("read", &r);
    assert_eq!(r["bytes"], 64);
    assert!(r.get("image").is_none());

    let i = identify_json(&id());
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
fn a_value_of_the_wrong_kind_or_shape_is_refused() {
    let w = report_json(&Report::Unchanged(Unchanged {
        identity: id(),
        backup: PathBuf::from("b"),
        sidecar: PathBuf::from("s"),
        sha256: SHA.into(),
    }));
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
        DriverError::DriftDetected {
            offset: 7,
            before: 1,
            after: 2,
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
        DriverError::ReconnectExhausted { attempts: 3 },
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
        DriverError::Pack(ProtoError::Spec {
            step: "s".into(),
            message: "m".into(),
        }),
        DriverError::Io(IoError::Timeout),
        DriverError::BackupIo {
            path: PathBuf::from("b.bin"),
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
            | DriverError::DriftDetected { .. }
            | DriverError::FirmwareMismatch { .. }
            | DriverError::FirmwareBelowMinimum { .. }
            | DriverError::SizeMismatch { .. }
            | DriverError::BackupUnknown
            | DriverError::BackupExistsDifferent { .. }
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
            | DriverError::Pack(_)
            | DriverError::Io(_)
            | DriverError::BackupIo { .. } => {}
        }
        let j = error_json(e);
        ok("driver_error", &j);
        assert_eq!(j["code"], e.code());
        assert!(!j["message"].as_str().unwrap().is_empty());
    }
    let codes: BTreeSet<String> = all.iter().map(|e| e.code().to_string()).collect();
    assert_eq!(codes.len(), all.len(), "one value per variant");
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
