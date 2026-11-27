//! The import of foreign captures (SPEC R10, P37) against the made-up captures of `conformance/toyclone/capture_import/`:
//! the rebuilt image equals the image the generator served, the compare with the planned frames, the unexplained frame
//! and the missing answer, each as the generator computed it in Python.

use std::fs;
use std::path::PathBuf;

use rigpack_io::capture_import::{import_text, ImportReport, Verdict};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{DriverPack, Identity};
use serde_json::Value;

use super::root;

fn dir() -> PathBuf {
    root().join("toyclone/capture_import")
}

fn served() -> Vec<u8> {
    fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap()
}

fn identity() -> Identity {
    TcGate::identity(&served()).unwrap()
}

/// The captures of the directory: the name of the case, its text and its expected result.
fn cases() -> Vec<(String, String, Value)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(dir()).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        let Some(stem) = name.strip_suffix(".expected.json") else {
            continue;
        };
        let input = fs::read_dir(dir())
            .unwrap()
            .map(|e| e.unwrap().path())
            .find(|p| {
                let n = p.file_name().unwrap().to_str().unwrap();
                n.starts_with(&format!("{stem}.")) && !n.ends_with(".expected.json")
            })
            .unwrap_or_else(|| panic!("no capture for {name}"));
        let text = fs::read_to_string(input).unwrap();
        let expected = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        out.push((stem.to_string(), text, expected));
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn import(text: &str) -> ImportReport {
    import_text::<TcGate>(text, &identity()).unwrap()
}

fn by_name(name: &str) -> (ImportReport, Value) {
    let (_, text, expected) = cases().into_iter().find(|c| c.0 == name).unwrap();
    (import(&text), expected)
}

#[test]
fn every_capture_imports_to_the_expected_result() {
    let all = cases();
    assert_eq!(all.len(), 4, "the four made-up captures");
    for (name, text, expected) in all {
        let doc = import(&text).to_json("toyclone", &identity(), Some(&served()));
        assert_eq!(doc, expected, "{name}");
    }
}

#[test]
fn the_full_reads_rebuild_the_served_image_and_every_planned_frame_is_equal() {
    for name in ["full_read.usb", "full_read.wire"] {
        let (r, _) = by_name(name);
        assert_eq!(r.image.as_ref().unwrap().bytes, served(), "{name}");
        assert!(r.unexplained.is_empty(), "{name}");
        assert!(r.missing_answers.is_empty(), "{name}");
        assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal), "{name}");
        assert_eq!(r.summary.planned, r.summary.captured, "{name}");
        assert_eq!(r.pairs.len(), r.summary.planned, "{name}");
    }
}

#[test]
fn the_inserted_frame_is_unexplained_and_the_planned_frames_still_pair_and_compare_equal() {
    let (r, _) = by_name("unexplained.wire");
    assert_eq!(r.unexplained.len(), 2);
    assert!(r.unexplained.iter().all(|u| u.reason == "not_planned"));
    assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal));
    assert_eq!(r.image.as_ref().unwrap().bytes, served());
}

#[test]
fn the_capture_that_ends_after_a_request_has_a_missing_answer_and_no_image() {
    let (r, _) = by_name("missing_answer.usb");
    assert_eq!(r.missing_answers.len(), 1);
    assert_eq!(r.missing_answers[0].index, r.pairs.len() - 1);
    assert!(r.pairs[..r.pairs.len() - 1]
        .iter()
        .all(|p| p.answer.is_some()));
    assert!(r.image.is_none());
    assert!(r.image_failure.is_some());
    assert!(r.rows.iter().all(|x| x.verdict == Verdict::Equal));
    assert!(!r.summary.plan_complete);
}
