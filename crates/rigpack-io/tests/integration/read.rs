//! The read entry (SPEC G3, R10) against the backup transcripts of `conformance/toyclone/driver/` and
//! `conformance/toypacket/driver/`, with no fixture change: `Driver::read` over the stream fake (every delivery mode)
//! and `Driver::read_packets` over the packet fake. The expected identity is the one of the scenario's image; the
//! firmware is reported, not compared, so a firmware-mismatch scenario reads fine, while a radio of another model or
//! size ends with `model-mismatch` or `size-mismatch`, and a radio whose identity the pack cannot tell with
//! `backup-unknown`; a radio that answers the ident with the maintenance identity ends the read machine
//! (`machine-failed`). The scenario of the rate change is read with the pack variant whose read machine changes the
//! rate (`TcRateChange`), the rate searches have no backup. A read saves the image under the backup rules: `<pack id>-<sha256>.img` and its sidecar.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use rigpack_io::{
    Delivery, Driver, DriverError, DriverOptions, FakeOpener, FakePacketOpener, ReadImage,
    Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, GatePath, Identity};
use sha2::{Digest, Sha256};

use super::doubles::TcRateChange;
use super::driver::Counted;
use super::root;

/// The backup transcript (the first one) of every scenario of `pack` with a backup session, and the scenario's
/// image and expected result.
fn backups(pack: &str) -> BTreeMap<String, (Value, Vec<u8>, String)> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut out = BTreeMap::new();
    for key in manifest["files"].as_object().unwrap().keys() {
        let Some(rest) = key.strip_prefix(&format!("{pack}/driver/")) else {
            continue;
        };
        let (scenario, file) = rest.split_once('/').unwrap();
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        if !file.starts_with("01-") || doc["driver"]["session"] != "backup" {
            continue;
        }
        let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
        let expect = doc["driver"]["expect"].as_str().unwrap().to_string();
        out.insert(scenario.to_string(), (doc, image, expect));
    }
    out
}

/// What a read of the scenario's radio ends with: the write's checks on model and size stay, the firmware is not
/// compared, and every later step of a write is not part of a read.
fn read_expect<'a>(doc: &Value, write_expect: &'a str) -> &'a str {
    // the confirmation of a variant difference and a declared model compatibility (P45) apply to a write only: a read
    // of such a radio is a model mismatch
    let scenario = doc["driver"]["scenario"].as_str().unwrap();
    if scenario.starts_with("variant_")
        || scenario.starts_with("compat_")
        || scenario.starts_with("secret_")
    {
        return "model-mismatch";
    }
    match write_expect {
        "model-mismatch" | "size-mismatch" | "backup-unknown" | "machine-failed" => write_expect,
        _ => "ok",
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-read-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(dir: &std::path::Path) -> DriverOptions {
    DriverOptions {
        live: false,
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

/// The checks of a read: the result's code, and for a read that ended well its image and both files.
fn check<P: DriverPack>(
    what: &str,
    id: &str,
    expected: &Identity,
    result: &Result<ReadImage, DriverError>,
    expect: &str,
) {
    let got = match result {
        Ok(_) => "ok",
        Err(e) => e.code(),
    };
    assert_eq!(got, expect, "{what}: {result:?}");
    let Ok(read) = result else { return };
    assert_eq!(read.identity.model, expected.model, "{what}");
    assert_eq!(read.image.len(), expected.size, "{what}");
    assert_eq!(P::identity(&read.image).as_ref(), Some(&read.identity));
    let sha: String = Sha256::digest(&read.image)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    assert_eq!(read.sha256, sha, "{what}");
    assert_eq!(
        read.backup.file_name().unwrap().to_str().unwrap(),
        format!("{id}-{sha}.img")
    );
    assert_eq!(
        read.sidecar.file_name().unwrap().to_str().unwrap(),
        format!("{id}-{sha}.json")
    );
    assert_eq!(fs::read(&read.backup).unwrap(), read.image, "{what}");
    let meta: Value = serde_json::from_slice(&fs::read(&read.sidecar).unwrap()).unwrap();
    assert_eq!(meta["pack"], id);
    assert_eq!(meta["model"], read.identity.model.as_str());
    assert_eq!(meta["firmware"], read.identity.firmware.as_str());
    assert_eq!(meta["size"], read.image.len());
    assert_eq!(meta["sha256"], sha.as_str());
}

#[test]
fn every_toyclone_backup_transcript_reads_through_the_read_entry_in_every_delivery_mode() {
    let all = backups("toyclone");
    assert!(
        ["success", "model_mismatch", "size_mismatch", "rate_change"]
            .iter()
            .all(|k| all.contains_key(*k))
    );
    for (name, (doc, image, expect)) in all {
        let expected = TcGate::identity(&image).unwrap();
        let want = read_expect(&doc, &expect);
        for delivery in [Delivery::AsRecorded, Delivery::ByByte, Delivery::Chunks(7)] {
            let what = format!("{name} {delivery:?}");
            let dir = temp_dir(&name);
            let t = Transcript::from_json(&doc).unwrap();
            let mut opener = FakeOpener::new(vec![t]).with_delivery(delivery);
            let result = if name.starts_with("rate_") {
                Driver::<TcRateChange>::new(options(&dir)).read(
                    &expected,
                    &mut opener,
                    &mut Counted(0),
                )
            } else {
                Driver::<TcGate>::new(options(&dir)).read(&expected, &mut opener, &mut Counted(0))
            };
            check::<TcGate>(&what, "toyclone", &expected, &result, want);
            assert_eq!(opener.attempts(), 1, "{what}: opened once");
            let fake = opener.links()[0].borrow();
            assert!(
                fake.sent().iter().all(|f| f.path == GatePath::Read),
                "{what}"
            );
            if want == "ok" {
                assert_eq!(fake.unconsumed_sends(), 0, "{what}");
            }
            drop(fake);
            fs::remove_dir_all(&dir).unwrap();
        }
    }
}

#[test]
fn every_toypacket_backup_transcript_reads_through_the_packet_read_entry() {
    let all = backups("toypacket");
    assert!(all.contains_key("success") && all.contains_key("maintenance_identity"));
    for (name, (doc, image, expect)) in all {
        let Some(expected) = TpGate::identity(&image) else {
            // the image of the maintenance scenario has no identity to expect
            continue;
        };
        let dir = temp_dir(&format!("tp-{name}"));
        let t = Transcript::from_json(&doc).unwrap();
        let mut opener = FakePacketOpener::new(vec![t]);
        let result = Driver::<TpGate>::new(options(&dir)).read_packets(
            &expected,
            &mut opener,
            &mut Counted(0),
        );
        check::<TpGate>(
            &name,
            "toypacket",
            &expected,
            &result,
            read_expect(&doc, &expect),
        );
        assert_eq!(opener.attempts(), 1, "{name}: opened once");
        let fake = opener.links()[0].borrow();
        assert!(
            fake.sent().iter().all(|f| f.path == GatePath::Read),
            "{name}"
        );
        drop(fake);
        fs::remove_dir_all(&dir).unwrap();
    }
}
