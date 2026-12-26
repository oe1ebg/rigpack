//! The driver against every recorded driver scenario of `conformance/toyclone/driver/` (SPEC R10, R16): each
//! scenario's transcripts, in order, are the lines a fake opener hands out; the driver writes the scenario's image
//! with the toyclone driver pack and ends with the scenario's expected result, in every delivery mode. The scenarios
//! of the rate search and the rate change (`rate_*`) need their own entry point or pack variant: `rate.rs` replays
//! them.

use std::collections::BTreeMap;
use std::fs;

use serde_json::Value;

use rigpack_io::report::{error_json, report_json};
use rigpack_io::{Clock, Delivery, Driver, DriverOptions, FakeOpener, Report, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{GatePath, Millis};
use rigpack_spec::schema::validate_def;

use super::root;

/// A virtual clock: it only counts.
pub(crate) struct Counted(pub(crate) Millis);

impl Clock for Counted {
    fn sleep(&mut self, ms: Millis) {
        self.0 += ms;
    }
}

/// The scenarios named by the manifest: scenario -> its transcripts in file order (name, document). Without the
/// scenarios of the rate search, the rate change and the identity read, which [`all_scenarios`] includes.
fn scenarios() -> BTreeMap<String, Vec<(String, Value)>> {
    let mut all = all_scenarios();
    all.retain(|name, _| !name.starts_with("rate_") && name != "identify");
    all
}

/// Every scenario named by the manifest.
pub(crate) fn all_scenarios() -> BTreeMap<String, Vec<(String, Value)>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix("toyclone/driver/") else {
            continue;
        };
        let (scenario, file) = rest.split_once('/').unwrap();
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

/// Every driver scenario of the pack `pack` named by the manifest: scenario -> its transcripts in file order.
pub(crate) fn pack_scenarios(pack: &str) -> BTreeMap<String, Vec<(String, Value)>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let prefix = format!("{pack}/driver/");
    let mut out: BTreeMap<String, Vec<(String, Value)>> = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix(prefix.as_str()) else {
            continue;
        };
        let (scenario, file) = rest.split_once('/').unwrap();
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        out.entry(scenario.to_string())
            .or_default()
            .push((file.to_string(), doc));
    }
    for v in out.values_mut() {
        v.sort_by(|a, b| a.0.cmp(&b.0));
    }
    out
}

pub(crate) fn path_of(doc: &Value) -> GatePath {
    match doc["driver"]["path"].as_str() {
        Some("write") => GatePath::Write,
        _ => GatePath::Read,
    }
}

#[test]
fn every_driver_transcript_validates_and_names_its_scenario() {
    let all = scenarios();
    let names: Vec<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "all_blocks",
            "compat_as_is",
            "compat_convert",
            "compat_refused",
            "disconnect_during_write",
            "drift_refused",
            "firmware_mismatch",
            "model_mismatch",
            "partial_read_back_mismatch",
            "payload_second",
            "payload_stored",
            "preserve_clone",
            "preserve_merge",
            "preserve_readback_mismatch",
            "read_back_mismatch",
            "readback_outside_mask",
            "readback_outside_range",
            "readback_tolerated",
            "reconnect_then_read_back",
            "secret_allowed",
            "secret_refused",
            "size_mismatch",
            "success",
            "unchanged",
            "unverified_allowed",
            "unverified_refused",
            "variant_confirmed",
            "variant_unconfirmed",
            "verify_accepted",
            "verify_mismatch",
            "volatile_difference"
        ]
    );
    for (name, files) in &all {
        for (i, (file, doc)) in files.iter().enumerate() {
            assert!(file.starts_with(&format!("{:02}-", i + 1)), "{name}/{file}");
            Transcript::from_json(doc).unwrap_or_else(|e| panic!("{name}/{file}: {e}"));
            assert_eq!(doc["driver"]["scenario"], name.as_str());
            assert_eq!(doc["driver"]["expect"], files[0].1["driver"]["expect"]);
        }
    }
}

#[test]
fn every_driver_scenario_ends_in_its_expected_result_in_every_delivery_mode() {
    for (name, files) in scenarios() {
        let first = &files[0].1["driver"];
        let expect = first["expect"].as_str().unwrap();
        let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
        for delivery in [Delivery::AsRecorded, Delivery::ByByte, Delivery::Chunks(7)] {
            let what = format!("{name} {delivery:?}");
            let dir = std::env::temp_dir()
                .join(format!("rigpack-driver-it-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            let transcripts: Vec<Transcript> = files
                .iter()
                .map(|(_, d)| Transcript::from_json(d).unwrap())
                .collect();
            let mut opener = FakeOpener::new(transcripts).with_delivery(delivery);
            let driver = Driver::<TcGate>::new(DriverOptions {
                live: true,
                backup_dir: Some(dir.clone()),
                reconnect_attempts: 3,
                reconnect_delay_ms: 100,
                all_blocks: first["all_blocks"] == true,
                allow_unverified: first["allow_unverified"] == true,
                clone: first["clone"] == true,
                allow_secret_change: first["allow_secret_change"] == true,
                operator_values: Default::default(),
                expected_plan: None,
                sources: Some(rigpack_proto::Snapshot::fixed()),
            })
            .confirm_variant(first["confirm_variant"] == true);
            let mut clock = Counted(0);
            let result = driver.write(image.clone(), &mut opener, &mut clock);
            let got = match &result {
                Ok(Report::Written(_)) => "ok",
                Ok(Report::Unchanged(_)) => "unchanged",
                Ok(other) => panic!("{what}: {other:?}"),
                Err(e) => e.code(),
            };
            assert_eq!(got, expect, "{what}: {result:?}");
            // the JSON form of the result follows machine_results.schema.json
            let json = match &result {
                Ok(report) => report_json(report, &[]),
                Err(e) => error_json(e),
            };
            let def = if result.is_ok() {
                "report"
            } else {
                "driver_error"
            };
            validate_def("machine_results.schema.json", def, &json, &what)
                .unwrap_or_else(|e| panic!("{e}"));
            match &result {
                Ok(Report::Written(_)) => assert_eq!(json["kind"], "written", "{what}"),
                Ok(Report::Unchanged(_)) => assert_eq!(json["kind"], "unchanged", "{what}"),
                _ => assert_eq!(json["code"], expect, "{what}"),
            }
            // every scripted line was opened, and every recorded frame was sent on the path of its session
            assert_eq!(opener.attempts(), files.len(), "{what}");
            let live: Vec<&Value> = files
                .iter()
                .map(|(_, d)| d)
                .filter(|d| d["driver"]["session"] != "reopen")
                .collect();
            assert_eq!(opener.links().len(), live.len(), "{what}");
            for (link, doc) in opener.links().iter().zip(live) {
                let fake = link.borrow();
                assert_eq!(fake.unconsumed_sends(), 0, "{what}: a send is left");
                assert!(
                    fake.sent().iter().all(|f| f.path == path_of(doc)),
                    "{what}: a frame on another path"
                );
                assert!(!fake.sent().is_empty() && fake.now() > 0, "{what}");
            }
            // P45: a written report names how the model difference was settled
            if let Ok(Report::Written(_)) = &result {
                match first.get("compatibility") {
                    Some(want) => assert_eq!(&json["compatibility"], want, "{what}"),
                    None => {
                        let c = &json["compatibility"];
                        assert_eq!(c["outcome"], "same-model", "{what}");
                        assert_eq!(c["image_model"], c["radio_model"], "{what}");
                        assert!(c["conversion"].is_null(), "{what}");
                    }
                }
            }
            // P44: a written report carries the radio-owned parts that were laid in (empty without a chosen set)
            if let Ok(Report::Written(_)) = &result {
                match first.get("preserve") {
                    Some(want) => assert_eq!(&json["preserve"], want, "{what}"),
                    None => assert_eq!(
                        json["preserve"],
                        serde_json::json!({"set": null, "kind": null, "parts": []}),
                        "{what}"
                    ),
                }
            }
            // P32: a written report lists every declared entry with the recorded count
            if let (Ok(Report::Written(_)), Some(want)) = (&result, first.get("tolerance")) {
                assert_eq!(&json["readback_tolerance"], want, "{what}");
            } else if let Ok(Report::Written(_)) = &result {
                // no recorded counts: every declared entry of the pack is listed with count 0
                let list = json["readback_tolerance"].as_array().unwrap();
                assert_eq!(list.len(), 3, "{what}");
                assert!(list.iter().all(|t| t["count"] == 0), "{what}");
            }
            if expect == "drift-detected" {
                let at = first["drift_at"].as_u64().unwrap();
                let e = result.unwrap_err();
                assert_eq!(e.code(), "drift-detected", "{what}");
                assert!(
                    e.to_string().contains(&format!("offset {at}")),
                    "{what}: {e}"
                );
                // the backup, the payload and the plan were stored (P49: before the drift check), and no frame went out on
                // the write path
                assert_eq!(fs::read_dir(&dir).unwrap().count(), 4, "{what}");
            } else if expect == "readback-mismatch" {
                let at = first["corrupt_at"].as_u64().unwrap() as usize;
                let e = result.unwrap_err().to_string();
                assert!(e.contains(&format!("{at:#06x}")), "{what}: {e}");
            }
            fs::remove_dir_all(&dir).unwrap();
        }
    }
}

/// SPEC R10.11: a backup folder that exists and accepts no file ends a live write with `backup-dir-missing`, before
/// any open and before any frame (the native pump answers the folder step with a probe).
#[cfg(unix)]
#[test]
fn a_live_write_to_a_read_only_folder_ends_before_any_open_or_frame() {
    use std::os::unix::fs::PermissionsExt;
    let (_, files) = scenarios().into_iter().next().unwrap();
    let first = &files[0].1["driver"];
    let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    let dir = std::env::temp_dir().join(format!("rigpack-driver-it-ro-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
    // a process that may write anyway (root) cannot show the refusal
    let writable = fs::write(dir.join("x"), b"x").is_ok();
    if !writable {
        let transcripts: Vec<Transcript> = files
            .iter()
            .map(|(_, d)| Transcript::from_json(d).unwrap())
            .collect();
        let mut opener = FakeOpener::new(transcripts);
        let driver = Driver::<TcGate>::new(DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            sources: Some(rigpack_proto::Snapshot::fixed()),
            ..DriverOptions::default()
        });
        let mut clock = Counted(0);
        let e = driver.write(image, &mut opener, &mut clock).unwrap_err();
        assert_eq!(e.code(), "backup-dir-missing", "{e}");
        assert!(e.to_string().contains("does not accept files"), "{e}");
        assert_eq!(opener.attempts(), 0);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
    fs::remove_dir_all(&dir).unwrap();
}

/// A dry run (the default: no live flag, no backup directory) opens nothing, and its report follows the schema.
#[test]
fn a_dry_run_report_follows_the_schema() {
    let all = scenarios();
    let first = &all["success"][0].1["driver"];
    let image = fs::read(root().join(first["image"].as_str().unwrap())).unwrap();
    let mut opener = FakeOpener::new(Vec::new());
    let driver = Driver::<TcGate>::new(DriverOptions::default());
    let report = driver
        .write(image, &mut opener, &mut Counted(0))
        .expect("a dry run succeeds");
    assert!(matches!(report, Report::DryRun(_)), "{report:?}");
    assert_eq!(opener.attempts(), 0);
    let json = report_json(&report, &[]);
    validate_def("machine_results.schema.json", "report", &json, "dry run")
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(json["kind"], "dry-run");
    assert_eq!(json["missing"].as_array().unwrap().len(), 2);
}
