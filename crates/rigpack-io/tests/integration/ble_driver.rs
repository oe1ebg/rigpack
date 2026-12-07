//! The driver over a GATT opener against the scenarios of `conformance/toypacket/ble_driver/` (SPEC R10, R16): each
//! scenario's transcripts, in order, are the fake GATT peers the opener hands out, each offering what toypacket declares
//! at the recorded MTU.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use rigpack_io::{
    declared_layout, Clock, Driver, DriverError, DriverOptions, GattBackend, GattOpener,
    GattPeerOpener, GattService, Report, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{BleSettings, GatePack, GatePath, Millis, Protocol};

use super::root;

struct NoWait;

impl Clock for NoWait {
    fn sleep(&mut self, _ms: Millis) {}
}

/// The scenarios named by the manifest: scenario -> its transcript documents in file order.
fn scenarios() -> BTreeMap<String, Vec<Value>> {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let mut keys: Vec<&String> = manifest["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| k.starts_with("toypacket/ble_driver/"))
        .collect();
    keys.sort();
    let mut out: BTreeMap<String, Vec<Value>> = BTreeMap::new();
    for key in keys {
        let doc: Value = serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
        let name = key.split('/').nth(2).unwrap().to_string();
        out.entry(name).or_default().push(doc);
    }
    out
}

fn ble() -> BleSettings {
    let v: Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    Protocol::from_value(&v).unwrap().ble().unwrap().clone()
}

fn transcripts(docs: &[Value]) -> Vec<Transcript> {
    docs.iter()
        .map(|d| Transcript::from_json(d).unwrap())
        .collect()
}

fn peers(docs: &[Value]) -> GattPeerOpener {
    GattPeerOpener::new(transcripts(docs), declared_layout(&ble()), 23)
}

fn temp(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-ble-driver-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(live: bool, backup_dir: Option<PathBuf>) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir,
        reconnect_attempts: 3,
        reconnect_delay_ms: 100,
        sources: Some(rigpack_proto::Snapshot::fixed()),
        ..DriverOptions::default()
    }
}

fn image(doc: &Value) -> Vec<u8> {
    fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap()
}

/// Every opened peer got exactly the values of its session's send events, in order, each on the session's path.
fn written_exactly(name: &str, docs: &[Value], opener: &GattPeerOpener) {
    let live: Vec<&Value> = docs
        .iter()
        .filter(|d| d["driver"]["session"] != "reopen")
        .collect();
    assert_eq!(opener.attempts(), docs.len(), "{name}");
    assert_eq!(opener.links().len(), live.len(), "{name}");
    for (link, doc) in opener.links().iter().zip(live) {
        let path = match doc["driver"]["path"].as_str() {
            Some("write") => GatePath::Write,
            _ => GatePath::Read,
        };
        let peer = link.borrow();
        let want: String = doc["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|e| e["send"].as_str())
            .collect();
        let got: String = peer
            .written()
            .iter()
            .flat_map(|f| f.bytes.iter().map(|b| format!("{b:02x}")))
            .collect();
        assert_eq!(got, want, "{name}");
        assert!(peer.written().iter().all(|f| f.path == path), "{name}");
        assert_eq!(peer.unconsumed_sends(), 0, "{name}");
    }
}

#[test]
fn every_ble_driver_transcript_validates_and_names_its_scenario() {
    let all = scenarios();
    let names: Vec<&str> = all.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "disconnect_during_write",
            "firmware_mismatch",
            "identify",
            "maintenance_identity",
            "read",
            "read_back_mismatch",
            "reconnect_then_read_back",
            "success"
        ]
    );
    for (name, docs) in &all {
        for d in docs {
            Transcript::from_json(d).unwrap();
            assert_eq!(d["driver"]["scenario"], name.as_str());
            assert_eq!(d["driver"]["mtu"], 23);
        }
    }
}

#[test]
fn identify() {
    let docs = &scenarios()["identify"];
    let mut opener = peers(docs);
    let got = Driver::<TpGate>::new(DriverOptions::default())
        .identify_gatt(&mut opener, &mut NoWait)
        .unwrap();
    let want = &docs[0]["driver"]["identity"];
    assert_eq!(got.model, want["model"].as_str().unwrap());
    assert_eq!(got.firmware, want["firmware"].as_str().unwrap());
    assert_eq!(got.size as u64, want["size"].as_u64().unwrap());
    assert_eq!(opener.links().len(), 1);
    written_exactly("identify", docs, &opener);
}

#[test]
fn read_saves_the_backup() {
    let docs = &scenarios()["read"];
    let want = image(&docs[0]);
    let model = String::from_utf8(want[4..8].to_vec()).unwrap();
    let identity = rigpack_pack_toypacket::driver::expected_identity(&model).unwrap();
    let dir = temp("read");
    let mut opener = peers(docs);
    let got = Driver::<TpGate>::new(options(false, Some(dir.clone())))
        .read_gatt(&identity, &mut opener, &mut NoWait)
        .unwrap();
    assert_eq!(got.image, want);
    assert!(got.backup.starts_with(&dir));
    assert_eq!(fs::read(&got.backup).unwrap(), want);
    written_exactly("read", docs, &opener);
    fs::remove_dir_all(&dir).unwrap();
}

/// An opener that notes, at each open, how many files the backup folder holds.
struct Watching {
    inner: GattPeerOpener,
    dir: PathBuf,
    files: Vec<usize>,
}

impl GattOpener for Watching {
    fn open(&mut self) -> rigpack_io::Result<Box<dyn GattBackend>> {
        self.files.push(fs::read_dir(&self.dir).unwrap().count());
        self.inner.open()
    }
}

/// Run the write of a scenario and check the result code and every written value.
fn write(name: &str) -> (Result<Report, DriverError>, Watching) {
    let docs = &scenarios()[name];
    let dir = temp(name);
    let mut opener = Watching {
        inner: peers(docs),
        dir: dir.clone(),
        files: Vec::new(),
    };
    let result = Driver::<TpGate>::new(options(true, Some(dir.clone()))).write_gatt(
        image(&docs[0]),
        &mut opener,
        &mut NoWait,
    );
    let got = match &result {
        Ok(Report::Written(_)) => "ok",
        Ok(other) => panic!("{name}: {other:?}"),
        Err(e) => e.code(),
    };
    assert_eq!(
        got,
        docs[0]["driver"]["expect"].as_str().unwrap(),
        "{name}: {result:?}"
    );
    written_exactly(name, docs, &opener.inner);
    fs::remove_dir_all(&dir).unwrap();
    (result, opener)
}

#[test]
fn success_saves_the_backup_before_the_write_and_reads_back_on_a_new_link() {
    let (_, opener) = write("success");
    assert_eq!(opener.inner.links().len(), 3);
    assert_eq!(opener.files[0], 0);
    assert!(
        opener.files[1] > 0,
        "no backup before the write link opened"
    );
}

#[test]
fn reconnect_then_read_back() {
    let (result, opener) = write("reconnect_then_read_back");
    let Ok(Report::Written(w)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(w.reconnect_attempts, 3);
    assert_eq!(opener.inner.attempts(), 5);
}

#[test]
fn firmware_mismatch_writes_nothing_on_the_write_path() {
    let (_, opener) = write("firmware_mismatch");
    assert_eq!(opener.inner.attempts(), 1);
}

#[test]
fn maintenance_identity_ends_after_the_ident() {
    let (_, opener) = write("maintenance_identity");
    assert_eq!(opener.inner.attempts(), 1);
}

#[test]
fn disconnect_during_write_retries_nothing() {
    let (_, opener) = write("disconnect_during_write");
    assert_eq!(opener.inner.attempts(), 2);
}

#[test]
fn read_back_mismatch_names_the_offset() {
    let (result, _) = write("read_back_mismatch");
    let at = scenarios()["read_back_mismatch"][0]["driver"]["corrupt_at"]
        .as_u64()
        .unwrap();
    let message = result.unwrap_err().to_string();
    assert!(message.contains(&format!("{at:#06x}")), "{message}");
}

#[test]
fn a_dry_run_and_a_live_write_without_a_backup_folder_open_nothing() {
    let docs = &scenarios()["success"];
    let mut opener = peers(docs);
    let dry = Driver::<TpGate>::new(options(false, None)).write_gatt(
        image(&docs[0]),
        &mut opener,
        &mut NoWait,
    );
    assert!(matches!(dry, Ok(Report::DryRun(_))), "{dry:?}");
    let missing = temp("missing").join("absent");
    for dir in [None, Some(missing)] {
        let e = Driver::<TpGate>::new(options(true, dir))
            .write_gatt(image(&docs[0]), &mut opener, &mut NoWait)
            .unwrap_err();
        assert_eq!(e.code(), "backup-dir-missing");
    }
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_pack_without_ble_settings_opens_nothing() {
    let mut opener = peers(&scenarios()["identify"]);
    let driver = Driver::<TcGate>::new(DriverOptions::default());
    let identity = rigpack_pack_toyclone::driver::expected_identity("TC1A").unwrap();
    let errors = [
        driver
            .identify_gatt(&mut opener, &mut NoWait)
            .map(drop)
            .unwrap_err(),
        driver
            .read_gatt(&identity, &mut opener, &mut NoWait)
            .map(drop)
            .unwrap_err(),
        driver
            .write_gatt(Vec::new(), &mut opener, &mut NoWait)
            .map(drop)
            .unwrap_err(),
    ];
    for e in errors {
        assert_eq!(e.code(), "pack", "{e}");
    }
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_peer_without_the_layout_or_below_the_mtu_gets_no_write() {
    let docs = &scenarios()["identify"];
    let settings = ble();
    let mut lacking: Vec<GattService> = declared_layout(&settings);
    lacking[0]
        .characteristics
        .retain(|c| c.uuid != settings.reply_characteristic);
    let cases = [
        (lacking, 23, vec![settings.reply_characteristic.clone()]),
        (
            declared_layout(&settings),
            22,
            vec!["22".to_string(), "23".to_string()],
        ),
    ];
    for (services, mtu, named) in cases {
        let mut opener = GattPeerOpener::new(transcripts(docs), services, mtu);
        let message = Driver::<TpGate>::new(DriverOptions::default())
            .identify_gatt(&mut opener, &mut NoWait)
            .unwrap_err()
            .to_string();
        for n in named {
            assert!(message.contains(&n), "{message}");
        }
        assert!(opener
            .links()
            .iter()
            .all(|l| l.borrow().written().is_empty()));
    }
}
