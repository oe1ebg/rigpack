//! The read-only file session of the driver (SPEC G3, R10; schema 0.3.21, P42): the toypacket fake radio's made-up
//! file store. Every frame goes through the read-path gate of the pack's session; no request builds a write-path gate
//! or calls the write factory or the image policy. A delete or a write is refused before anything is checked or
//! opened. Data-free: the image is built by the test bench and the files are made up.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::fake_radio::{file_content, FakeRadio as PacketRadio, Who, FILES};
use rigpack_pack_toypacket::proto::{cmd, message, mode, protocol, TpFiles};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    AnswerError, FileEntry, FileHooks, FileName, FileSession, GatePack, GatePath, Machine, Outcome,
    ProtoError,
};

use super::files::{self, FileRequest, FileResult};
use super::rules::{check_file_name, check_files, file_items};
use super::side_read_tests::{tc1a, tp_id, tp_image, tp_read_only, Line};
use super::PackFns;
use crate::tests::bench::PacketBench;
use crate::{Driver, DriverError, DriverOptions};

// ------------------------------------------------------------------ helpers

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-files-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn bench() -> PacketBench {
    PacketBench::new(PacketRadio::new(tp_image(), Who::Normal))
}

fn run(pack: &PackFns, b: &PacketBench, request: &FileRequest) -> Result<FileResult, DriverError> {
    files::run_packets(pack, &tp_id(), request, &mut b.clone(), &mut b.clock())
}

fn export(index: usize, dir: &Path) -> FileRequest {
    FileRequest::Export {
        index,
        out_dir: dir.to_path_buf(),
    }
}

fn exported(pack: &PackFns, b: &PacketBench, index: usize, dir: &Path) -> crate::FileExport {
    match run(pack, b, &export(index, dir)) {
        Ok(FileResult::Export(x)) => x,
        other => panic!("{index}: {other:?}"),
    }
}

fn failed_files(e: &DriverError) -> &rigpack_proto::Failure {
    match e {
        DriverError::MachineFailed {
            session: "files",
            failure,
        } => failure,
        other => panic!("{other:?}"),
    }
}

fn all_read(b: &PacketBench) {
    assert!(b.frames().iter().all(|f| f.path == GatePath::Read));
}

// ------------------------------------------------------------------ list

#[test]
fn the_list_returns_every_entry_in_order_on_one_read_path_session() {
    let b = bench();
    let mut opener = b.clone();
    let r = Driver::<TpGate>::new(DriverOptions::default())
        .files_packets(&tp_id(), &FileRequest::List, &mut opener, &mut b.clock())
        .unwrap();
    let FileResult::List(list) = r else {
        panic!("{r:?}")
    };
    assert_eq!(list.identity, tp_id());
    let got: Vec<(usize, &str, usize)> = list
        .entries
        .iter()
        .map(|e| (e.index, e.name.as_str(), e.size))
        .collect();
    let want: Vec<(usize, &str, usize)> = FILES
        .iter()
        .enumerate()
        .map(|(i, (n, s))| (i, *n, *s))
        .collect();
    assert_eq!(got, want);
    let mut entries = vec!["rd_file_open", "rd_file_count"];
    entries.extend(["rd_file_entry"; 3]);
    entries.push("rd_file_close");
    assert_eq!(b.entries(), entries);
    all_read(&b);
    assert_eq!(b.opens.get(), 1);
}

#[test]
fn the_list_through_the_read_only_table_never_builds_a_write_path_gate() {
    let b = bench();
    let r = run(&tp_read_only(), &b, &FileRequest::List).unwrap();
    assert!(matches!(r, FileResult::List(l) if l.entries.len() == FILES.len()));
    all_read(&b);
}

// ------------------------------------------------------------------ export

#[test]
fn an_export_stores_each_file_under_its_name_and_keeps_an_identical_one() {
    for (index, chunks) in [(0usize, 4usize), (1, 2), (2, 0)] {
        let dir = folder(&format!("export-{index}"));
        let b = bench();
        let x = exported(&tp_read_only(), &b, index, &dir);
        let want = file_content(index).unwrap();
        let (name, size) = FILES[index];
        assert_eq!((x.index, x.name.as_str(), x.size), (index, name, size));
        assert_eq!(x.identity, tp_id());
        assert_eq!(x.path, dir.join(name));
        assert_eq!(fs::read(&x.path).unwrap(), want);
        assert_eq!(x.sha256, sha256_hex(&want));
        assert!(!x.already_present);
        assert_eq!(names(&dir), [name]);
        let entries = b.entries();
        assert_eq!(
            &entries[..4],
            [
                "rd_file_open",
                "rd_file_count",
                "rd_file_entry",
                "rd_file_select"
            ]
        );
        let reads = entries.iter().filter(|e| *e == "rd_file_read").count();
        assert!(reads <= chunks.max(1), "{index}: {entries:?}");
        if chunks > 0 {
            assert_eq!(reads, chunks, "{index}: {entries:?}");
        }
        assert_eq!(entries.last().unwrap(), "rd_file_close");
        all_read(&b);
        assert_eq!(b.opens.get(), 1);
        // the same export again: the identical file is kept and reported as already present
        let again = exported(&tp_read_only(), &bench(), index, &dir);
        assert!(again.already_present);
        assert_eq!(again.sha256, x.sha256);
        assert_eq!(fs::read(&x.path).unwrap(), want);
        fs::remove_dir_all(&dir).unwrap();
    }
}

#[test]
fn a_different_existing_file_is_never_overwritten() {
    let dir = folder("different");
    let file = dir.join(FILES[1].0);
    fs::write(&file, b"other").unwrap();
    let e = run(&tp_read_only(), &bench(), &export(1, &dir)).unwrap_err();
    assert_eq!(e.code(), "export-exists-different", "{e}");
    assert_eq!(fs::read(&file).unwrap(), b"other");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_store_that_cannot_write_the_file_is_a_backup_io_error() {
    let dir = folder("io");
    fs::create_dir_all(dir.join(FILES[1].0)).unwrap();
    let e = run(&tp_read_only(), &bench(), &export(1, &dir)).unwrap_err();
    assert_eq!(e.code(), "backup-io", "{e}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_missing_export_folder_opens_nothing() {
    let dir = std::env::temp_dir().join(format!(
        "rigpack-driver-files-{}-absent",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    let b = bench();
    let e = run(&tp_read_only(), &b, &export(0, &dir)).unwrap_err();
    assert_eq!(e.code(), "export-dir-missing", "{e}");
    assert_eq!(b.opens.get(), 0);
    assert!(!dir.exists());
}

#[test]
fn a_failed_session_stores_nothing_and_sends_no_close() {
    let cases = [
        ("out-of-range", bench(), 3usize),
        (
            "oversize",
            PacketBench::new(PacketRadio::new(tp_image(), Who::Normal).with_file_select_size(300)),
            0,
        ),
        (
            "short",
            PacketBench::new(PacketRadio::new(tp_image(), Who::Normal).with_short_chunks()),
            0,
        ),
    ];
    for (name, b, index) in cases {
        let dir = folder(name);
        let e = run(&tp_read_only(), &b, &export(index, &dir)).unwrap_err();
        failed_files(&e);
        assert!(e.to_string().contains("files"), "{name}: {e}");
        assert!(names(&dir).is_empty(), "{name}");
        assert!(!b.entries().iter().any(|e| e == "rd_file_close"), "{name}");
        all_read(&b);
        assert_eq!(b.opens.get(), 1, "{name}");
        fs::remove_dir_all(&dir).unwrap();
    }
}

// ------------------------------------------------------------------ refusals before anything is opened

#[test]
fn a_delete_or_a_write_is_refused_before_any_check_or_open() {
    // a pack without usb settings: the refusal comes before the receive size is looked up
    let mut no_usb = tp_read_only();
    no_usb.protocol = without_usb();
    for (request, action) in [
        (FileRequest::Delete, "delete"),
        (FileRequest::Write, "write"),
    ] {
        let e = files::refuse_file_change(&request).unwrap_err();
        assert_eq!(e.code(), "file-change-refused");
        assert!(e.to_string().contains(action), "{e}");
        assert!(e.to_string().contains("read-only"), "{e}");
        let b = bench();
        let e = run(&tp_read_only(), &b, &request).unwrap_err();
        assert_eq!(e.code(), "file-change-refused", "{e}");
        assert!(b.frames().is_empty());
        assert_eq!(b.opens.get(), 0);
        let e = files::run_packets(&no_usb, &tp_id(), &request, &mut b.clone(), &mut b.clock())
            .unwrap_err();
        assert_eq!(e.code(), "file-change-refused", "{e}");
        assert_eq!(b.opens.get(), 0);
        let line = Line::new(FakeRadio::new(crate::tests::bench::held()));
        let mut opener = line.clone();
        let e = Driver::<TcGate>::new(DriverOptions::default())
            .files(&tc1a(), &request, &mut opener, &mut line.clone())
            .unwrap_err();
        assert_eq!(e.code(), "file-change-refused", "{e}");
        assert_eq!(line.opens.get(), 0);
    }
    assert!(files::refuse_file_change(&FileRequest::List).is_ok());
    assert!(files::refuse_file_change(&export(0, Path::new("."))).is_ok());
}

#[test]
fn a_pack_without_a_file_session_is_read_not_declared_and_opens_nothing() {
    let dir = folder("undeclared");
    for request in [FileRequest::List, export(0, &dir)] {
        let line = Line::new(FakeRadio::new(crate::tests::bench::held()));
        let mut opener = line.clone();
        let e = Driver::<TcGate>::new(DriverOptions::default())
            .files(&tc1a(), &request, &mut opener, &mut line.clone())
            .unwrap_err();
        assert_eq!(e.code(), "read-not-declared", "{e}");
        assert!(e.to_string().contains("no file session"), "{e}");
        assert_eq!(line.opens.get(), 0);
        assert!(line.sent.borrow().is_empty());
    }
    assert!(names(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

fn broken_list() -> Result<Box<dyn Machine>, ProtoError> {
    Err(ProtoError::Spec {
        step: "file_session".to_string(),
        message: "test".to_string(),
    })
}

fn broken_export(_: usize) -> Result<(Box<dyn Machine>, FileName), ProtoError> {
    Err(ProtoError::Spec {
        step: "file_session".to_string(),
        message: "test".to_string(),
    })
}

/// toypacket's protocol without its usb object: a pack that cannot run a packet session.
fn without_usb() -> &'static str {
    let mut v: serde_json::Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
    assert!(v.as_object_mut().unwrap().remove("usb").is_some());
    Box::leak(v.to_string().into_boxed_str())
}

#[test]
fn a_machine_the_pack_cannot_build_a_bad_id_or_no_usb_is_a_pack_error_before_anything_is_opened() {
    let dir = folder("pack");
    let b = bench();
    let mut pack = tp_read_only();
    pack.files_list = broken_list;
    pack.files_export = broken_export;
    for request in [FileRequest::List, export(0, &dir)] {
        assert_eq!(run(&pack, &b, &request).unwrap_err().code(), "pack");
    }
    let mut pack = tp_read_only();
    pack.id = "Not A Key";
    assert_eq!(
        run(&pack, &b, &FileRequest::List).unwrap_err().code(),
        "pack"
    );
    let mut pack = tp_read_only();
    pack.protocol = without_usb();
    for request in [FileRequest::List, export(0, &dir)] {
        assert_eq!(run(&pack, &b, &request).unwrap_err().code(), "pack");
    }
    assert_eq!(b.opens.get(), 0);
    assert!(names(&dir).is_empty());
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ the gate and the name

/// The toypacket hooks with one change: the open frame asks for the write mode, or the entry name is not plain.
struct Altered {
    write_open: bool,
}

impl FileHooks for Altered {
    fn open_frame(&self) -> Vec<u8> {
        match self.write_open {
            true => message(cmd::FILE_OPEN, mode::FILE_WRITE, 0, 0, &[]),
            false => TpFiles.open_frame(),
        }
    }
    fn open_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        TpFiles.open_answer(frame)
    }
    fn count_frame(&self) -> Vec<u8> {
        TpFiles.count_frame()
    }
    fn count_answer(&self, frame: &[u8]) -> Result<usize, AnswerError> {
        TpFiles.count_answer(frame)
    }
    fn entry_frame(&self, index: usize) -> Vec<u8> {
        TpFiles.entry_frame(index)
    }
    fn entry_answer(&self, frame: &[u8]) -> Result<FileEntry, AnswerError> {
        TpFiles.entry_answer(frame).map(|e| FileEntry {
            name: format!("../{}", e.name),
            ..e
        })
    }
    fn select_frame(&self, name: &str) -> Vec<u8> {
        TpFiles.select_frame(name.trim_start_matches("../"))
    }
    fn select_answer(&self, frame: &[u8]) -> Result<usize, AnswerError> {
        TpFiles.select_answer(frame)
    }
    fn chunk_frame(&self, address: usize, length: usize) -> Vec<u8> {
        TpFiles.chunk_frame(address, length)
    }
    fn chunk_answer(&self, frame: &[u8]) -> Result<(usize, Vec<u8>), AnswerError> {
        TpFiles.chunk_answer(frame)
    }
    fn close_frame(&self) -> Vec<u8> {
        TpFiles.close_frame()
    }
    fn close_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        TpFiles.close_answer(frame)
    }
}

fn write_open_list() -> Result<Box<dyn Machine>, ProtoError> {
    FileSession::list(protocol(), Altered { write_open: true }).map(|m| Box::new(m) as _)
}

fn unplain_export(index: usize) -> Result<(Box<dyn Machine>, FileName), ProtoError> {
    FileSession::export(protocol(), index, Altered { write_open: false }).map(|m| {
        let name = m.name();
        (Box::new(m) as Box<dyn Machine>, name)
    })
}

#[test]
fn an_open_in_a_write_mode_is_refused_by_the_read_path_gate_and_nothing_is_sent() {
    let mut pack = tp_read_only();
    pack.files_list = write_open_list;
    let b = bench();
    let e = run(&pack, &b, &FileRequest::List).unwrap_err();
    assert_eq!(e.code(), "gate-refused", "{e}");
    assert!(b.frames().is_empty());
}

#[test]
fn a_name_that_is_not_a_plain_file_name_is_refused_and_nothing_is_written() {
    let dir = folder("unplain");
    let mut pack = tp_read_only();
    pack.files_export = unplain_export;
    let e = run(&pack, &bench(), &export(1, &dir)).unwrap_err();
    assert_eq!(e.code(), "file-name-unsafe", "{e}");
    assert!(names(&dir).is_empty());
    assert!(!dir.parent().unwrap().join(FILES[1].0).exists());
    fs::remove_dir_all(&dir).unwrap();
}

// ------------------------------------------------------------------ the pure rules

#[test]
fn only_a_plain_file_name_passes() {
    for good in ["alpha.dat", "a", "x y.bin", ".hidden", "..x"] {
        assert!(check_file_name(good).is_ok(), "{good}");
    }
    for bad in ["", ".", "..", "a/b", "a\\b", "c:x", "a\nb", "a\0b", "../a"] {
        let e = check_file_name(bad).unwrap_err();
        assert_eq!(e.code(), "file-name-unsafe", "{bad:?}");
    }
}

#[test]
fn a_list_outcome_that_is_not_values_is_a_pack_error_and_values_keep_their_order() {
    let e = file_items(Outcome::Image(vec![1])).unwrap_err();
    assert_eq!(e.code(), "pack");
    let items = file_items(Outcome::Values(vec![
        ("0".to_string(), serde_json::json!({"name": "b", "size": 2})),
        ("1".to_string(), serde_json::json!({"name": "a", "size": 1})),
    ]))
    .unwrap();
    let got: Vec<(usize, &str, usize)> = items
        .iter()
        .map(|i| (i.index, i.name.as_str(), i.size))
        .collect();
    assert_eq!(got, [(0, "b", 2), (1, "a", 1)]);
    assert_eq!(check_files(None).unwrap_err().code(), "read-not-declared");
    assert!(check_files(protocol().file_session().cloned()).is_ok());
}

#[test]
fn the_name_handle_is_empty_until_the_machine_names_the_entry() {
    let handle: FileName = Arc::new(Mutex::new(None));
    assert_eq!(files::name_of(&handle), "");
    *handle.lock().unwrap() = Some("alpha.dat".to_string());
    assert_eq!(files::name_of(&handle), "alpha.dat");
}
