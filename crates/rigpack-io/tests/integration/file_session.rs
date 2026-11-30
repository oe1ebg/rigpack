//! The read-only file-management session (SPEC G3, R10; schema 0.3.23, capability P42), against the recorded scenarios of
//! `conformance/toypacket/files/`: `Driver::files_packets` lists the files and exports one into an output folder on one
//! read-path session; a delete or a write is refused before anything is opened, and a failed export stores nothing.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_io::{
    Driver, DriverError, DriverOptions, FakePacketOpener, FileRequest, FileResult, Transcript,
};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, GatePath, Identity};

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
            .join("toypacket/files")
            .join(name)
            .join("01-files.json"),
    )
    .unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    assert_eq!(doc["driver"]["session"], "files", "{name}");
    let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
    Scenario {
        transcript: Transcript::from_json(&doc).unwrap(),
        identity: TpGate::identity(&image).unwrap(),
        doc,
    }
}

impl Scenario {
    fn index(&self) -> usize {
        self.doc["driver"]["index"].as_u64().unwrap() as usize
    }

    fn expect(&self) -> &str {
        self.doc["driver"]["expect"].as_str().unwrap()
    }

    fn bytes(&self) -> Vec<u8> {
        fs::read(root().join(self.doc["driver"]["bytes"].as_str().unwrap())).unwrap()
    }
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("rigpack-files-it-{}-{name}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect()
}

fn run(s: &Scenario, request: &FileRequest) -> (Result<FileResult, DriverError>, FakePacketOpener) {
    let mut opener = FakePacketOpener::new(vec![s.transcript.clone()]);
    let result = Driver::<TpGate>::new(DriverOptions::default()).files_packets(
        &s.identity,
        request,
        &mut opener,
        &mut Counted(0),
    );
    (result, opener)
}

fn export_of(s: &Scenario, dir: &Path) -> FileRequest {
    FileRequest::Export {
        index: s.index(),
        out_dir: dir.to_path_buf(),
    }
}

#[test]
fn the_list_returns_the_identity_and_every_entry_on_the_read_path() {
    let s = scenario("list");
    let (result, opener) = run(&s, &FileRequest::List);
    let Ok(FileResult::List(list)) = result else {
        panic!("{result:?}")
    };
    assert_eq!(list.identity, s.identity);
    let want = s.doc["driver"]["entries"].as_array().unwrap();
    assert_eq!(list.entries.len(), want.len());
    for (e, w) in list.entries.iter().zip(want) {
        assert_eq!(e.index as u64, w["index"].as_u64().unwrap());
        assert_eq!(e.name, w["name"].as_str().unwrap());
        assert_eq!(e.size as u64, w["size"].as_u64().unwrap());
    }
    assert_eq!(opener.attempts(), 1);
    let fake = opener.links()[0].borrow();
    assert!(fake.sent().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(fake.sent().len(), 6);
    assert_eq!(fake.unconsumed_sends(), 0);
}

#[test]
fn an_export_stores_the_file_under_its_name_and_reports_it() {
    for name in ["export_0", "export_1", "export_2"] {
        let s = scenario(name);
        let dir = folder(name);
        let (result, opener) = run(&s, &export_of(&s, &dir));
        let Ok(FileResult::Export(x)) = result else {
            panic!("{name}: {result:?}")
        };
        assert_eq!(x.index, s.index(), "{name}");
        assert_eq!(x.size, s.bytes().len(), "{name}");
        assert_eq!(fs::read(&x.path).unwrap(), s.bytes(), "{name}");
        assert_eq!(x.path, dir.join(&x.name), "{name}");
        assert!(!x.already_present, "{name}");
        assert_eq!(x.sha256.len(), 64, "{name}");
        assert_eq!(names(&dir), vec![x.name.clone()], "{name}");
        assert_eq!(opener.attempts(), 1, "{name}");
        assert_eq!(opener.links()[0].borrow().unconsumed_sends(), 0, "{name}");
        // the same export again finds the identical file and does not rewrite it
        let (again, _) = run(&s, &export_of(&s, &dir));
        let Ok(FileResult::Export(y)) = again else {
            panic!("{name}: {again:?}")
        };
        assert!(y.already_present, "{name}");
        assert_eq!(fs::read(&y.path).unwrap(), s.bytes(), "{name}");
        // a different file of that name is never overwritten
        fs::write(&x.path, b"other").unwrap();
        let (clash, _) = run(&s, &export_of(&s, &dir));
        assert_eq!(
            clash.unwrap_err().code(),
            "export-exists-different",
            "{name}"
        );
        assert_eq!(fs::read(&x.path).unwrap(), b"other", "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_failed_session_stores_nothing_and_ends_with_the_machine_failure() {
    for name in [
        "index_out_of_range",
        "select_size_over_max",
        "chunk_ends_early",
    ] {
        let s = scenario(name);
        assert_eq!(s.expect(), "machine-failed", "{name}");
        let dir = folder(name);
        let (result, _) = run(&s, &export_of(&s, &dir));
        let e = result.unwrap_err();
        assert_eq!(e.code(), "machine-failed", "{name}: {e}");
        assert!(e.to_string().contains("files"), "{name}: {e}");
        assert!(names(&dir).is_empty(), "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_delete_or_a_write_is_refused_and_nothing_is_opened() {
    for (name, request) in [
        ("refused_delete", FileRequest::Delete),
        ("refused_write", FileRequest::Write),
    ] {
        let s = scenario(name);
        assert_eq!(s.expect(), "file-change-refused", "{name}");
        assert!(s.transcript.events.is_empty(), "{name}");
        let (result, opener) = run(&s, &request);
        let e = result.unwrap_err();
        assert_eq!(e.code(), "file-change-refused", "{name}: {e}");
        assert!(e.to_string().contains("read-only"), "{name}: {e}");
        assert_eq!(opener.attempts(), 0, "{name}");
    }
}

#[test]
fn the_transcripts_contain_no_frame_of_the_image_read_or_write_paths() {
    for name in ["list", "export_0", "export_1", "export_2"] {
        let s = scenario(name);
        for event in s.doc["events"].as_array().unwrap() {
            let Some(hex) = event["send"].as_str() else {
                continue;
            };
            let command = u16::from_str_radix(&hex[6..10], 16).unwrap();
            assert!(
                (0x5501..=0x5506).contains(&command),
                "{name}: {command:#06x}"
            );
        }
    }
}

#[test]
fn a_missing_output_folder_is_refused_before_anything_is_opened() {
    let s = scenario("export_0");
    let dir = std::env::temp_dir().join(format!("rigpack-files-it-{}-missing", std::process::id()));
    let (result, opener) = run(&s, &export_of(&s, &dir));
    assert_eq!(result.unwrap_err().code(), "export-dir-missing");
    assert_eq!(opener.attempts(), 0);
}
