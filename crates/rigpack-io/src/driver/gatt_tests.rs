//! The GATT entries of the driver (SPEC G3, R9, R10; ADR 0037) against the toypacket `ble_driver` transcripts, played
//! by fake GATT peers that offer what toypacket declares. Data-free: the transcripts are the made-up toy protocol.

use std::fs;
use std::path::{Path, PathBuf};

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{BleSettings, GatePack, GatePath, Millis, Protocol};
use serde_json::Value;

use super::rules::{gatt_settings, packet_size};
use super::{gatt, Driver};
use crate::ble::{declared_layout, GattPeerOpener, GATT_MAX_RECEIVE};
use crate::{Clock, DriverError, DriverOptions, Report, Transcript};

struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

/// The transcript documents of a `ble_driver` scenario, in file order.
fn docs(scenario: &str) -> Vec<Value> {
    let dir = conformance().join("toypacket/ble_driver").join(scenario);
    let mut names: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    names.sort();
    names
        .iter()
        .map(|p| serde_json::from_slice(&fs::read(p).unwrap()).unwrap())
        .collect()
}

fn ble() -> BleSettings {
    gatt_settings(TpGate::PROTOCOL).unwrap()
}

fn peers(docs: &[Value], mtu: u16) -> GattPeerOpener {
    let transcripts = docs
        .iter()
        .map(|d| Transcript::from_json(d).unwrap())
        .collect();
    GattPeerOpener::new(transcripts, declared_layout(&ble()), mtu)
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-gatt-unit-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(live: bool, backup_dir: Option<PathBuf>) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir,
        reconnect_attempts: 3,
        reconnect_delay_ms: 10,
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    }
}

fn image(doc: &Value) -> Vec<u8> {
    fs::read(conformance().join(doc["driver"]["image"].as_str().unwrap())).unwrap()
}

/// The hex of the values written to each opened peer, joined, and whether all carried `path`.
fn written(opener: &GattPeerOpener) -> Vec<(String, Vec<GatePath>)> {
    opener
        .links()
        .iter()
        .map(|l| {
            let peer = l.borrow();
            let hex = peer
                .written()
                .iter()
                .flat_map(|f| f.bytes.iter().map(|b| format!("{b:02x}")))
                .collect();
            (hex, peer.written().iter().map(|f| f.path).collect())
        })
        .collect()
}

fn sends(doc: &Value) -> String {
    doc["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["send"].as_str())
        .collect()
}

#[test]
fn the_settings_are_the_packs_own_and_the_receive_size_is_fixed() {
    let protocol: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    let declared = Protocol::from_value(&protocol)
        .unwrap()
        .ble()
        .unwrap()
        .clone();
    assert_eq!(ble(), declared);
    assert_eq!(GATT_MAX_RECEIVE, 514);
    // the USB receive size of the same pack plays no part in a GATT run
    assert_ne!(packet_size(TpGate::PROTOCOL).unwrap(), GATT_MAX_RECEIVE);
    let e = gatt_settings(TcGate::PROTOCOL).unwrap_err();
    assert_eq!(e.code(), "pack");
    assert!(e.to_string().contains("ble"), "{e}");
}

#[test]
fn identify_runs_one_read_path_session_on_one_link() {
    let docs = docs("identify");
    let mut opener = peers(&docs, 23);
    let got = Driver::<TpGate>::new(DriverOptions::default())
        .identify_gatt(&mut opener, &mut NoWait)
        .unwrap();
    let want = &docs[0]["driver"]["identity"];
    assert_eq!(got.model, want["model"].as_str().unwrap());
    assert_eq!(got.firmware, want["firmware"].as_str().unwrap());
    assert_eq!(got.size as u64, want["size"].as_u64().unwrap());
    assert_eq!(opener.attempts(), 1);
    let w = written(&opener);
    assert_eq!(w.len(), 1);
    assert_eq!(w[0].0, sends(&docs[0]));
    assert!(w[0].1.iter().all(|p| *p == GatePath::Read));
}

#[test]
fn read_saves_a_backup_equal_to_the_image() {
    let docs = docs("read");
    let want = image(&docs[0]);
    let model = String::from_utf8(want[4..8].to_vec()).unwrap();
    let identity = rigpack_pack_toypacket::driver::expected_identity(&model).unwrap();
    let dir = temp("read");
    let mut opener = peers(&docs, 23);
    let got = Driver::<TpGate>::new(options(false, Some(dir.clone())))
        .read_gatt(&identity, &mut opener, &mut NoWait)
        .unwrap();
    assert_eq!(got.image, want);
    assert_eq!(fs::read(&got.backup).unwrap(), want);
    assert_eq!(written(&opener)[0].0, sends(&docs[0]));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_live_write_backs_up_writes_and_reads_back_on_new_links() {
    let docs = docs("success");
    let dir = temp("success");
    let mut opener = peers(&docs, 23);
    let report = Driver::<TpGate>::new(options(true, Some(dir.clone())))
        .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
        .unwrap();
    assert!(matches!(report, Report::Written(_)), "{report:?}");
    let w = written(&opener);
    assert_eq!(w.len(), 3);
    let paths = [GatePath::Read, GatePath::Write, GatePath::Read];
    for ((hex, used), (doc, path)) in w.iter().zip(docs.iter().zip(paths)) {
        assert_eq!(*hex, sends(doc));
        assert!(used.iter().all(|p| *p == path));
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_dry_run_and_a_missing_backup_folder_open_nothing() {
    let docs = docs("success");
    let mut opener = peers(&docs, 23);
    let dry = Driver::<TpGate>::new(options(false, None))
        .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
        .unwrap();
    assert!(matches!(dry, Report::DryRun(_)), "{dry:?}");
    let e = Driver::<TpGate>::new(options(true, None))
        .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
        .unwrap_err();
    assert_eq!(e.code(), "backup-dir-missing");
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_pack_without_ble_is_refused_before_any_open_in_every_entry() {
    let mut opener = peers(&docs("identify"), 23);
    let pack = Driver::<TcGate>::fns();
    let identity = rigpack_pack_toyclone::driver::expected_identity("TC1A").unwrap();
    let errors: [DriverError; 3] = [
        gatt::identify(&pack, &mut opener, &mut NoWait).unwrap_err(),
        gatt::read(
            &pack,
            &options(false, None),
            &identity,
            &mut opener,
            &mut NoWait,
        )
        .unwrap_err(),
        gatt::write(
            &pack,
            &options(false, None),
            false,
            Vec::new(),
            &mut opener,
            &mut NoWait,
        )
        .unwrap_err(),
    ];
    for e in errors {
        assert_eq!(e.code(), "pack", "{e}");
    }
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_peer_below_the_declared_mtu_gets_no_value_and_the_message_names_both() {
    let mut opener = peers(&docs("identify"), 22);
    let e = Driver::<TpGate>::new(DriverOptions::default())
        .identify_gatt(&mut opener, &mut NoWait)
        .unwrap_err()
        .to_string();
    assert!(e.contains("22") && e.contains("23"), "{e}");
    assert!(written(&opener).iter().all(|(hex, _)| hex.is_empty()));
}

#[test]
fn a_pack_id_that_is_not_a_key_is_refused_before_any_open() {
    let mut opener = peers(&docs("identify"), 23);
    let pack = super::PackFns {
        id: "Not A Key",
        ..Driver::<TpGate>::fns()
    };
    let e = gatt::identify(&pack, &mut opener, &mut NoWait).unwrap_err();
    assert_eq!(e.code(), "pack", "{e}");
    assert!(e.to_string().contains("Not A Key"), "{e}");
    assert_eq!(opener.attempts(), 0);
}
