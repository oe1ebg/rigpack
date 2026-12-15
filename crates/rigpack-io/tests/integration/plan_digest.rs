//! The plan digest and the expected plan of a write (ADR 0044 S2; SPEC R10, R16, G3) over the recorded driver
//! scenarios of both synthetic packs. The digest is taken from the core's dry run; nothing here computes it again.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::report::{error_json, report_json};
use rigpack_io::{
    plan_digest, Driver, DriverError, DriverOptions, DryRunPlan, FakeOpener, FakePacketOpener,
    Report, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::gate::TpGate;

use super::driver::{pack_scenarios, Counted};
use super::root;

/// The scenarios of a write: the identity reads, the rate changes and searches and the grown reads are none.
fn writes(pack: &str) -> Vec<(String, Vec<Value>)> {
    pack_scenarios(pack)
        .into_iter()
        .filter(|(n, _)| n != "identify" && !n.starts_with("rate_") && !n.starts_with("grown_read"))
        .map(|(n, f)| (n, f.into_iter().map(|(_, d)| d).collect()))
        .collect()
}

fn scenario(pack: &str, name: &str) -> Vec<Value> {
    writes(pack)
        .into_iter()
        .find(|(n, _)| n == name)
        .unwrap_or_else(|| panic!("no scenario {pack}/{name}"))
        .1
}

fn image(files: &[Value]) -> Vec<u8> {
    let meta = &files[0]["driver"];
    let file = meta["image"]
        .as_str()
        .or(meta["write_image"].as_str())
        .unwrap();
    fs::read(root().join(file)).unwrap()
}

/// The options of the scenario's own write, as a dry run without a folder.
fn options(files: &[Value]) -> DriverOptions {
    let meta = &files[0]["driver"];
    DriverOptions {
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        all_blocks: meta["all_blocks"] == true,
        allow_unverified: meta["allow_unverified"] == true,
        clone: meta["clone"] == true,
        allow_secret_change: meta["allow_secret_change"] == true,
        operator_values: meta["operator_values"]
            .as_object()
            .map(|o| {
                o.iter()
                    .map(|(k, v)| (k.clone(), v.as_str().unwrap().to_string()))
                    .collect()
            })
            .unwrap_or_default(),
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    }
}

fn confirmed(files: &[Value]) -> bool {
    files[0]["driver"]["confirm_variant"] == true
}

fn temp() -> PathBuf {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("rigpack-plan-it-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// What one run of a write did.
#[derive(Debug, PartialEq)]
struct Run {
    outcome: Result<Value, Value>,
    frames: Vec<Vec<u8>>,
    attempts: usize,
    files: BTreeMap<String, Vec<u8>>,
}

/// The stored files by name; the folder's own path is named `<dir>` inside them.
fn stored(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| {
            let e = e.unwrap();
            (
                e.file_name().to_string_lossy().into_owned(),
                fs::read(e.path()).unwrap(),
            )
        })
        .collect()
}

fn write(
    pack: &str,
    files: &[Value],
    image: Vec<u8>,
    options: DriverOptions,
    confirm: bool,
) -> (Result<Report, DriverError>, Vec<Vec<u8>>, usize) {
    let transcripts: Vec<Transcript> = files
        .iter()
        .map(|d| Transcript::from_json(d).unwrap().restored_fixed())
        .collect();
    let mut clock = Counted(0);
    let mut stream = FakeOpener::new(transcripts.clone());
    let mut packet = FakePacketOpener::new(transcripts);
    let result = if pack == "toyclone" {
        Driver::<TcGate>::new(options)
            .confirm_variant(confirm)
            .write(image, &mut stream, &mut clock)
    } else {
        Driver::<TpGate>::new(options)
            .confirm_variant(confirm)
            .write_packets(image, &mut packet, &mut clock)
    };
    let mut frames = Vec::new();
    for link in stream.links() {
        frames.extend(link.borrow().sent().iter().map(|f| f.bytes.clone()));
    }
    for link in packet.links() {
        frames.extend(link.borrow().sent().iter().map(|f| f.bytes.clone()));
    }
    (result, frames, stream.attempts() + packet.attempts())
}

fn live(pack: &str, files: &[Value], expected: Option<String>) -> Run {
    let dir = temp();
    let o = DriverOptions {
        live: true,
        backup_dir: Some(dir.clone()),
        expected_plan: expected,
        ..options(files)
    };
    let (result, frames, attempts) = write(pack, files, image(files), o, confirmed(files));
    let name = dir.to_string_lossy().replace('\\', "\\\\");
    let text = |v: Value| -> Value {
        serde_json::from_str(&v.to_string().replace(&name, "<dir>")).unwrap()
    };
    let outcome = match &result {
        Ok(r) => Ok(text(report_json(r, &[]))),
        Err(e) => Err(text(error_json(e))),
    };
    let files = stored(&dir);
    let _ = fs::remove_dir_all(&dir);
    Run {
        outcome,
        frames,
        attempts,
        files,
    }
}

/// The dry-run plan of an image, or the refusal; a dry run opens nothing.
fn plan_of(
    pack: &str,
    files: &[Value],
    image: Vec<u8>,
    o: DriverOptions,
    confirm: bool,
) -> Result<DryRunPlan, DriverError> {
    let (result, frames, attempts) = write(pack, files, image, o, confirm);
    assert!(frames.is_empty() && attempts == 0);
    match result? {
        Report::DryRun(p) => Ok(p),
        other => panic!("{other:?}"),
    }
}

fn digest_with(pack: &str, files: &[Value], change: impl FnOnce(&mut DriverOptions)) -> String {
    let mut o = options(files);
    change(&mut o);
    plan_of(pack, files, image(files), o, confirmed(files))
        .map(|p| plan_digest(&p))
        .unwrap()
}

#[test]
fn the_digest_is_stable_and_leaves_out_the_folder_the_link_settings_and_the_host_values() {
    for pack in ["toyclone", "toypacket"] {
        let files = scenario(pack, "success");
        let base = digest_with(pack, &files, |_| {});
        assert_eq!(base.len(), 64);
        assert!(base.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')));
        assert_eq!(digest_with(pack, &files, |_| {}), base);
        let dir = temp();
        assert_eq!(
            digest_with(pack, &files, |o| o.backup_dir = Some(dir.clone())),
            base
        );
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(
            digest_with(pack, &files, |o| {
                o.reconnect_attempts = 9;
                o.reconnect_delay_ms = 7;
                o.sources = Some(
                    rigpack_proto::Snapshot::fixed()
                        .with_host(Some(b"other".to_vec()), Some(vec![2, 0, 94, 0, 0, 9])),
                );
            }),
            base
        );
        // a dry run ignores an expected plan
        assert_eq!(
            digest_with(pack, &files, |o| o.expected_plan = Some("0".repeat(64))),
            base
        );
    }
}

#[test]
fn every_change_of_the_plan_changes_the_digest() {
    let files = scenario("toyclone", "success");
    let base = digest_with("toyclone", &files, |_| {});
    let mut seen = vec![base.clone()];
    let mut differs = |what: &str, d: String| {
        assert!(!seen.contains(&d), "{what} did not change the digest");
        seen.push(d);
    };
    differs(
        "all_blocks",
        digest_with("toyclone", &files, |o| o.all_blocks = !o.all_blocks),
    );
    differs(
        "allow_unverified",
        digest_with("toyclone", &files, |o| o.allow_unverified = true),
    );
    differs("clone", digest_with("toyclone", &files, |o| o.clone = true));
    differs(
        "allow_secret_change",
        digest_with("toyclone", &files, |o| o.allow_secret_change = true),
    );
    let confirm = plan_of("toyclone", &files, image(&files), options(&files), true).unwrap();
    differs("confirm_variant", plan_digest(&confirm));
    // one byte of the image, outside the identity
    let mut edited = image(&files);
    let at = edited.len() - 1;
    edited[at] ^= 1;
    let p = plan_of("toyclone", &files, edited, options(&files), false).unwrap();
    differs("an image byte", plan_digest(&p));

    // another model or image size
    let other = scenario("toypacket", "success");
    differs("another fixture", digest_with("toypacket", &other, |_| {}));
    let valued = scenario("toypacket", "operator_value_write");
    let one = digest_with("toypacket", &valued, |_| {});
    let two = digest_with("toypacket", &valued, |o| {
        for v in o.operator_values.values_mut() {
            *v = "1".to_string();
        }
    });
    assert_ne!(one, two);
}

#[test]
fn another_expected_plan_ends_a_live_write_before_anything_opens() {
    for pack in ["toyclone", "toypacket"] {
        let files = scenario(pack, "success");
        let actual = digest_with(pack, &files, |_| {});
        let expected = "0".repeat(64);
        let dir = temp();
        let o = DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            expected_plan: Some(expected.clone()),
            ..options(&files)
        };
        let (result, frames, attempts) = write(pack, &files, image(&files), o, false);
        let e = result.unwrap_err();
        assert_eq!(e.code(), "plan-differs");
        assert!(e.to_string().contains(&expected) && e.to_string().contains(&actual));
        assert!(frames.is_empty());
        assert_eq!(attempts, 0);
        assert!(stored(&dir).is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}

/// Every write scenario, the refused ones included: the plan's own digest changes nothing, and it passes no check that
/// the same run without it refuses. A scenario whose dry run is refused keeps its code with any expected plan.
#[test]
fn the_own_digest_runs_as_without_it_and_a_failing_check_keeps_its_code() {
    let mut refused_in_the_plan = 0;
    for pack in ["toyclone", "toypacket"] {
        for (name, files) in writes(pack) {
            let without = live(pack, &files, None);
            match plan_of(
                pack,
                &files,
                image(&files),
                options(&files),
                confirmed(&files),
            ) {
                Ok(plan) => {
                    let with = live(pack, &files, Some(plan_digest(&plan)));
                    assert_eq!(with, without, "{pack}/{name}");
                }
                Err(e) => {
                    refused_in_the_plan += 1;
                    let with = live(pack, &files, Some("0".repeat(64)));
                    assert_eq!(with.outcome.unwrap_err()["code"], e.code(), "{pack}/{name}");
                    assert_eq!(with.attempts, 0, "{pack}/{name}");
                }
            }
        }
    }
    assert!(refused_in_the_plan > 0);
}
