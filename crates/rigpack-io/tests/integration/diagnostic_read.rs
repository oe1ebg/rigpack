//! The diagnostic region read (SPEC G3, R10; schema 0.3.20, capability P40), against the recorded scenarios of
//! `conformance/toypacket/diagnostic/`: `Driver::read_diagnostic_packets` over the packet fake replays a region read
//! of 100 bytes (four chunk reads) and of 40 bytes (two chunk reads) and saves the bytes in the backup folder as a
//! diagnostic blob (`<pack id>-diagnostic-<region>-<sha256>.bin` and a JSON sidecar, never an image backup). A region
//! the pack does not declare, and a pack without a diagnostic read, end with `read-not-declared` before anything is
//! opened; a missing backup folder ends with `backup-dir-missing` before anything is opened; a size answer of zero or
//! above the declared maximum fails the session and saves nothing. No stream pack of the repository declares a
//! diagnostic read, so the stream link is covered by the refusal of toyclone's pack.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::{
    DiagnosticBlob, Driver, DriverError, DriverOptions, FakeOpener, FakePacketOpener, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, GatePack, GatePath, Identity};
use sha2::{Digest, Sha256};

use super::driver::Counted;
use super::root;

/// A scenario: its document, its transcript, the radio's identity and the recorded blob (when it has one).
struct Scenario {
    doc: Value,
    transcript: Transcript,
    identity: Identity,
    blob: Option<Vec<u8>>,
}

fn scenario(name: &str) -> Scenario {
    let text = fs::read_to_string(
        root()
            .join("toypacket/diagnostic")
            .join(name)
            .join("01-diagnostic.json"),
    )
    .unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
    let blob = doc["driver"]["blob"]
        .as_str()
        .map(|b| fs::read(root().join(b)).unwrap());
    Scenario {
        transcript: Transcript::from_json(&doc).unwrap(),
        identity: TpGate::identity(&image).unwrap(),
        doc,
        blob,
    }
}

impl Scenario {
    fn region(&self) -> u32 {
        self.doc["driver"]["region"].as_u64().unwrap() as u32
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-diagnostic-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn options(dir: &Path) -> DriverOptions {
    DriverOptions {
        live: false,
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

fn files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The diagnostic read of the scenario over the packet fake, and the opener that served it.
fn read(
    s: &Scenario,
    options: DriverOptions,
) -> (Result<DiagnosticBlob, DriverError>, FakePacketOpener) {
    let mut opener = FakePacketOpener::new(vec![s.transcript.clone()]);
    let result = Driver::<TpGate>::new(options).read_diagnostic_packets(
        &s.identity,
        s.region(),
        &mut opener,
        &mut Counted(0),
    );
    (result, opener)
}

/// The entries of the frames the packet fake of `opener` saw.
fn entries(opener: &FakePacketOpener) -> Vec<String> {
    opener.links()[0]
        .borrow()
        .sent()
        .iter()
        .map(|f| f.entry.clone())
        .collect()
}

#[test]
fn a_declared_region_is_read_and_saved_as_a_diagnostic_blob() {
    for name in ["region_1", "region_2"] {
        let s = scenario(name);
        assert_eq!(s.doc["driver"]["expect"], "ok");
        let blob = s.blob.clone().unwrap();
        let dir = folder(name);
        let (result, opener) = read(&s, options(&dir));
        let d = result.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(d.data, blob, "{name}");
        assert_eq!((d.region, &d.identity), (s.region(), &s.identity), "{name}");
        let sha = sha256(&blob);
        assert_eq!(d.sha256, sha, "{name}");

        // the blob and its sidecar, under the diagnostic names and never in the form of an image backup
        let stem = format!("{}-diagnostic-{}-{sha}", TpGate::ID, s.region());
        assert_eq!(
            d.file.file_name().unwrap().to_str().unwrap(),
            format!("{stem}.bin")
        );
        assert_eq!(
            d.sidecar.file_name().unwrap().to_str().unwrap(),
            format!("{stem}.json")
        );
        assert_ne!(
            d.file.file_name().unwrap().to_str().unwrap(),
            format!("{}-{sha}.img", TpGate::ID)
        );
        assert_eq!(files(&dir), [format!("{stem}.bin"), format!("{stem}.json")]);
        assert_eq!(fs::read(&d.file).unwrap(), blob, "{name}");
        let meta: Value = serde_json::from_slice(&fs::read(&d.sidecar).unwrap()).unwrap();
        assert_eq!(meta["kind"], "diagnostic");
        assert_eq!(meta["pack"], TpGate::ID);
        assert_eq!(meta["model"], s.identity.model.as_str());
        assert_eq!(meta["firmware"], s.identity.firmware.as_str());
        assert_eq!(meta["region"], s.region());
        assert_eq!(meta["size"], blob.len());
        assert_eq!(meta["sha256"], sha.as_str());

        // one session on the read path, replayed to its last recorded request
        assert_eq!(opener.attempts(), 1, "{name}: opened once");
        let fake = opener.links()[0].borrow();
        assert!(
            fake.sent().iter().all(|f| f.path == GatePath::Read),
            "{name}"
        );
        assert_eq!(fake.unconsumed_sends(), 0, "{name}");
        drop(fake);

        // the same blob read again keeps the equal files
        let (again, _) = read(&s, options(&dir));
        assert_eq!(again.unwrap().file, d.file, "{name}");
        assert_eq!(files(&dir).len(), 2, "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_region_is_read_in_chunks() {
    // the recorded chunk is at most 32 bytes: 100 bytes are four chunk reads, 40 bytes are two
    for (name, chunks) in [("region_1", 4usize), ("region_2", 2)] {
        let s = scenario(name);
        let dir = folder(&format!("chunks-{name}"));
        let (result, opener) = read(&s, options(&dir));
        let blob = result.unwrap().data;
        assert_eq!(blob.len().div_ceil(32), chunks, "{name}");
        let entries = entries(&opener);
        // enter, the size, the chunk reads, leave
        assert_eq!(entries.len(), chunks + 3, "{name}: {entries:?}");
        assert_eq!(&entries[..2], ["rd_diag_enter", "rd_diag_size"], "{name}");
        assert!(
            entries[2..2 + chunks].iter().all(|e| e == "rd_diag_chunk"),
            "{name}: {entries:?}"
        );
        assert_eq!(
            entries.iter().filter(|e| *e == "rd_diag_chunk").count(),
            chunks,
            "{name}"
        );
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_size_of_zero_or_above_the_maximum_fails_the_session_before_any_chunk_and_saves_nothing() {
    for name in ["size_zero", "size_over_max"] {
        let s = scenario(name);
        assert_eq!(s.doc["driver"]["expect"], "machine-failed");
        let dir = folder(name);
        let (result, opener) = read(&s, options(&dir));
        let e = result.unwrap_err();
        assert!(
            matches!(
                &e,
                DriverError::MachineFailed {
                    session: "diagnostic",
                    ..
                }
            ),
            "{name}: {e:?}"
        );
        assert_eq!(e.code(), "machine-failed");
        assert!(
            !entries(&opener).iter().any(|e| e == "rd_diag_chunk"),
            "{name}: no chunk read"
        );
        assert!(files(&dir).is_empty(), "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn an_undeclared_region_is_read_not_declared_and_nothing_is_opened() {
    let s = scenario("undeclared_region");
    assert_eq!(s.doc["driver"]["expect"], "read-not-declared");
    assert!(s.transcript.events.is_empty());
    let dir = folder("undeclared");
    let (result, opener) = read(&s, options(&dir));
    let e = result.unwrap_err();
    assert_eq!(e.code(), "read-not-declared", "{e}");
    assert!(e.to_string().contains("region 9"), "{e}");
    assert_eq!(opener.attempts(), 0);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_pack_without_a_diagnostic_read_is_read_not_declared_over_the_stream_link_and_opens_nothing() {
    let image = fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap();
    let identity = TcGate::identity(&image).unwrap();
    let dir = folder("stream");
    let mut opener = FakeOpener::new(Vec::new());
    let e = Driver::<TcGate>::new(options(&dir))
        .read_diagnostic(&identity, 1, &mut opener, &mut Counted(0))
        .unwrap_err();
    assert_eq!(e.code(), "read-not-declared", "{e}");
    assert!(e.to_string().contains("no diagnostic read"), "{e}");
    assert_eq!(opener.attempts(), 0);
    assert!(files(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_backup_folder_is_backup_dir_missing_before_anything_is_opened() {
    let s = scenario("region_1");
    let absent = std::env::temp_dir().join(format!(
        "rigpack-diagnostic-it-{}-absent",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&absent);
    for options in [options(&absent), DriverOptions::default()] {
        let (result, opener) = read(&s, options);
        let e = result.unwrap_err();
        assert_eq!(e.code(), "backup-dir-missing", "{e}");
        assert_eq!(opener.attempts(), 0);
    }
    assert!(!absent.exists(), "the folder is not created");
}

#[test]
fn a_different_file_of_the_blob_name_is_never_overwritten() {
    let s = scenario("region_2");
    let blob = s.blob.clone().unwrap();
    let dir = folder("different");
    let file = dir.join(format!("{}-diagnostic-2-{}.bin", TpGate::ID, sha256(&blob)));
    fs::write(&file, b"other").unwrap();
    let (result, _) = read(&s, options(&dir));
    let e = result.unwrap_err();
    assert_eq!(e.code(), "backup-exists-different", "{e}");
    assert_eq!(fs::read(&file).unwrap(), b"other");
    fs::remove_dir_all(&dir).unwrap();
}
