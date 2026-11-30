//! The record read by id and sub-selector (SPEC G3, R10; schema 0.3.20, capability P46), against the recorded
//! scenarios of `conformance/toypacket/record/`: `Driver::read_record_packets` over the packet fake returns the bytes of
//! one record and saves nothing, with or without a backup folder in the options. An id or a sub-selector the pack
//! does not declare, and a pack without a record read, end with `read-not-declared` before anything is opened. No
//! stream pack of the repository declares a record read, so the stream link is covered by the refusal of toyclone's
//! pack.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::{Driver, DriverError, DriverOptions, FakeOpener, FakePacketOpener, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, GatePath, Identity};
use sha2::{Digest, Sha256};

use super::driver::Counted;
use super::root;

struct Scenario {
    doc: Value,
    transcript: Transcript,
    identity: Identity,
}

fn scenario(name: &str) -> Scenario {
    let text = fs::read_to_string(
        root()
            .join("toypacket/record")
            .join(name)
            .join("01-record.json"),
    )
    .unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
    Scenario {
        transcript: Transcript::from_json(&doc).unwrap(),
        identity: TpGate::identity(&image).unwrap(),
        doc,
    }
}

impl Scenario {
    fn id(&self) -> u32 {
        self.doc["driver"]["id"].as_u64().unwrap() as u32
    }

    fn sub(&self) -> u32 {
        self.doc["driver"]["sub"].as_u64().unwrap() as u32
    }

    /// The record bytes the scenario recorded.
    fn record(&self) -> Vec<u8> {
        let hex = self.doc["driver"]["record"].as_str().unwrap();
        (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect()
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-record-it-{}-{name}", std::process::id()));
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
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn read(
    s: &Scenario,
    options: DriverOptions,
) -> (
    Result<rigpack_io::RecordBytes, DriverError>,
    FakePacketOpener,
) {
    let mut opener = FakePacketOpener::new(vec![s.transcript.clone()]);
    let result = Driver::<TpGate>::new(options).read_record_packets(
        &s.identity,
        s.id(),
        s.sub(),
        &mut opener,
        &mut Counted(0),
    );
    (result, opener)
}

#[test]
fn a_record_is_read_by_id_and_sub_selector() {
    for name in ["record_1_0", "record_2_1"] {
        let s = scenario(name);
        assert_eq!(s.doc["driver"]["expect"], "ok");
        let (result, opener) = read(&s, DriverOptions::default());
        let r = result.unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(r.data, s.record(), "{name}");
        assert_eq!((r.id, r.sub), (s.id(), s.sub()), "{name}");
        assert_eq!(r.identity, s.identity, "{name}");
        let sha: String = Sha256::digest(&r.data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(r.sha256, sha, "{name}");
        // one session on the read path: one request, one answer, replayed to the end
        assert_eq!(opener.attempts(), 1, "{name}");
        let fake = opener.links()[0].borrow();
        assert_eq!(fake.sent().len(), 1, "{name}");
        assert_eq!(fake.sent()[0].entry, "rd_entry", "{name}");
        assert!(
            fake.sent().iter().all(|f| f.path == GatePath::Read),
            "{name}"
        );
        assert_eq!(fake.unconsumed_sends(), 0, "{name}");
    }
    // the two records differ in id and sub-selector, and in size
    let (a, b) = (scenario("record_1_0"), scenario("record_2_1"));
    assert_ne!((a.id(), a.sub()), (b.id(), b.sub()));
    assert_ne!(a.record().len(), b.record().len());
}

#[test]
fn a_declared_record_is_read_and_nothing_is_saved() {
    let dir = folder("nothing-saved");
    for name in ["record_1_0", "record_2_1"] {
        let s = scenario(name);
        let (result, _) = read(&s, options(&dir));
        assert_eq!(result.unwrap().data, s.record(), "{name}");
        assert!(
            files(&dir).is_empty(),
            "{name}: the backup folder is untouched"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn an_undeclared_id_or_sub_selector_is_read_not_declared_and_nothing_is_opened() {
    for (name, said) in [
        ("undeclared_id", "record id 9"),
        ("undeclared_sub", "sub-selector 7"),
    ] {
        let s = scenario(name);
        assert_eq!(s.doc["driver"]["expect"], "read-not-declared");
        assert!(s.transcript.events.is_empty(), "{name}");
        let dir = folder(name);
        for options in [options(&dir), DriverOptions::default()] {
            let (result, opener) = read(&s, options);
            let e = result.unwrap_err();
            assert_eq!(e.code(), "read-not-declared", "{name}: {e}");
            assert!(e.to_string().contains(said), "{name}: {e}");
            assert_eq!(opener.attempts(), 0, "{name}");
        }
        assert!(files(&dir).is_empty(), "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_pack_without_a_record_read_is_read_not_declared_over_the_stream_link_and_opens_nothing() {
    let image = fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap();
    let identity = TcGate::identity(&image).unwrap();
    let mut opener = FakeOpener::new(Vec::new());
    let e = Driver::<TcGate>::new(DriverOptions::default())
        .read_record(&identity, 1, 0, &mut opener, &mut Counted(0))
        .unwrap_err();
    assert_eq!(e.code(), "read-not-declared", "{e}");
    assert!(e.to_string().contains("no record read"), "{e}");
    assert_eq!(opener.attempts(), 0);
}
