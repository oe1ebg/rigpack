//! Protocol generations, the minimum firmware and the variant query (SPEC R8, R10, G3; schema 0.3.11, capability
//! P29) against the generated scenarios of `conformance/toyclone/generation/`: a read of generation 1 and of
//! generation 2, an identify that names the firmware, an identify that detects the variant from the declared error
//! reply, and the sessions below the minimum firmware (an identify, a read, a live write), which end with
//! `firmware-below-minimum` before any write-path frame. Every session runs through the driver and the session core.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::{Driver, DriverError, DriverOptions, FakeOpener, Report, SystemClock, Transcript};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{GatePath, Identity};

use super::root;

const NAMES: [&str; 6] = [
    "read_g1",
    "read_g2",
    "identify_g2",
    "identify_variant",
    "identify_below_minimum",
    "write_below_minimum",
];

fn scenario(name: &str) -> (Value, Transcript) {
    let text = fs::read_to_string(root().join(format!("toyclone/generation/{name}.json"))).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    assert_eq!(doc["generation"]["scenario"], name);
    let t = Transcript::from_json(&doc).unwrap();
    (doc, t)
}

fn identity(doc: &Value) -> Identity {
    let i = &doc["generation"]["identity"];
    Identity {
        model: i["model"].as_str().unwrap().to_string(),
        firmware: i["firmware"].as_str().unwrap().to_string(),
        size: i["size"].as_u64().unwrap() as usize,
    }
}

fn file(doc: &Value, key: &str) -> Vec<u8> {
    fs::read(root().join(doc["generation"][key].as_str().unwrap())).unwrap()
}

/// The image of the scenario with the firmware its radio holds (the scenario's image has the firmware 1.01).
fn held(doc: &Value) -> Vec<u8> {
    let mut image = file(doc, "image");
    let mut fw = doc["generation"]["firmware"]
        .as_str()
        .unwrap()
        .as_bytes()
        .to_vec();
    fw.resize(8, b' ');
    image[8..16].copy_from_slice(&fw);
    image
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-generation-it-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn options(dir: &Path, live: bool) -> DriverOptions {
    DriverOptions {
        live,
        backup_dir: Some(dir.to_path_buf()),
        ..DriverOptions::default()
    }
}

fn read_path_only(opener: &FakeOpener) -> Vec<Vec<u8>> {
    let link = opener.links()[0].borrow();
    assert_eq!(link.unconsumed_sends(), 0);
    assert!(link.sent().iter().all(|f| f.path == GatePath::Read));
    link.sent().iter().map(|f| f.bytes.clone()).collect()
}

#[test]
fn the_generation_scenarios_follow_the_schema_and_the_manifest_lists_them() {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    for name in NAMES {
        assert!(
            manifest["files"]
                .get(format!("toyclone/generation/{name}.json"))
                .is_some(),
            "{name}"
        );
        scenario(name);
    }
}

#[test]
fn the_generation_scenarios_replay_through_the_driver() {
    // a read of each generation sends only the frames of its generation and returns the radio's image
    for (name, ident) in [
        ("read_g1", b"TC?\r\n".as_slice()),
        ("read_g2", b"TC2?\r\n".as_slice()),
    ] {
        let (doc, t) = scenario(name);
        let dir = temp(name);
        let mut opener = FakeOpener::new(vec![t]);
        let read = Driver::<TcGate>::new(options(&dir, false))
            .read(&identity(&doc), &mut opener, &mut SystemClock)
            .unwrap();
        assert_eq!(read.image, held(&doc), "{name}");
        assert_eq!(
            read.identity.firmware,
            doc["generation"]["firmware"].as_str().unwrap()
        );
        let sent = read_path_only(&opener);
        assert_eq!(sent[0], ident, "{name}");
        let other: &[u8] = if name == "read_g1" {
            b"TC2?\r\n"
        } else {
            b"TC?\r\n"
        };
        assert!(sent.iter().all(|f| f.as_slice() != other), "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
    // an identify names the firmware of a generation 2 radio, and the variant query selects the sub-model
    for name in ["identify_g2", "identify_variant"] {
        let (doc, t) = scenario(name);
        let mut opener = FakeOpener::new(vec![t]);
        let got = Driver::<TcGate>::new(DriverOptions::default())
            .identify(&mut opener, &mut SystemClock)
            .unwrap();
        assert_eq!(got, identity(&doc), "{name}");
        let sent = read_path_only(&opener);
        assert_eq!(
            sent.len(),
            if name == "identify_g2" { 1 } else { 2 },
            "{name}"
        );
        if name == "identify_variant" {
            assert_eq!(sent[1], b"TCVAR?\r\n");
            assert_eq!(opener.links()[0].borrow().sent()[1].entry, "rd_variant");
        }
    }
}

#[test]
fn the_sessions_below_the_minimum_are_refused_before_any_write_path_frame() {
    // an identify whose answer names the firmware
    let (doc, t) = scenario("identify_below_minimum");
    let mut opener = FakeOpener::new(vec![t]);
    let e = Driver::<TcGate>::new(DriverOptions::default())
        .identify(&mut opener, &mut SystemClock)
        .unwrap_err();
    assert_eq!(e.code(), "firmware-below-minimum");
    assert!(
        matches!(&e, DriverError::FirmwareBelowMinimum { firmware, minimum }
            if firmware == "0.50" && minimum == doc["generation"]["minimum"].as_str().unwrap()),
        "{e:?}"
    );
    read_path_only(&opener);
    // a read whose given identity names it: no line is opened
    let dir = temp("read-low");
    let (doc, t) = scenario("write_below_minimum");
    let mut opener = FakeOpener::new(vec![t]);
    let e = Driver::<TcGate>::new(options(&dir, false))
        .read(&identity(&doc), &mut opener, &mut SystemClock)
        .unwrap_err();
    assert_eq!(e.code(), "firmware-below-minimum");
    assert_eq!(opener.attempts(), 0);
    // a live write whose backup identity names it: the backup read, then the refusal; nothing is written
    let (doc, t) = scenario("write_below_minimum");
    let mut opener = FakeOpener::new(vec![t]);
    let r: Result<Report, DriverError> = Driver::<TcGate>::new(options(&dir, true)).write(
        file(&doc, "edit"),
        &mut opener,
        &mut SystemClock,
    );
    assert_eq!(r.unwrap_err().code(), "firmware-below-minimum");
    assert_eq!(opener.attempts(), 1);
    read_path_only(&opener);
    fs::remove_dir_all(&dir).unwrap();
}
