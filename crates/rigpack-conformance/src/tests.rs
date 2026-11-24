//! Unit tests of the harness's helpers. Data-free: documents are written inline, directories are made in a fresh
//! temporary directory.

use std::fs;

use serde_json::{json, Value};

use rigpack_codec::format::walker::b64z_encode;
use rigpack_proto::{GatePath, Refusal};

use crate::files::{b64z_normalised, count_files, first_diff, same};
use crate::gate::decision;

#[test]
fn b64z_entries_compare_by_their_decoded_bytes() {
    let raw = [0u8, 1, 2, 0xfe, 0xff];
    let doc = json!({"unknown_hex": [{"name": "blob", "b64z": b64z_encode(&raw)}], "n": [1, {"b64z": b64z_encode(&[])}]});
    let want = json!({"unknown_hex": [{"name": "blob", "decoded_hex": "000102feff"}], "n": [1, {"decoded_hex": ""}]});
    assert_eq!(b64z_normalised(&doc), want);
    // a key named b64z that holds no text is compared as it is
    let odd = json!({"b64z": 3});
    assert_eq!(b64z_normalised(&odd), odd);
}

#[test]
#[should_panic(expected = "b64z")]
fn a_b64z_entry_that_does_not_decode_fails() {
    b64z_normalised(&json!({"b64z": "not a stream"}));
}

#[test]
fn the_first_difference_is_named_by_its_path() {
    let a = json!({"channels": [{"name": "A"}, {"name": "B"}], "x": 1});
    assert_eq!(first_diff(&a, &a.clone(), ""), None);
    let mut b = a.clone();
    b["channels"][1]["name"] = json!("C");
    assert_eq!(
        first_diff(&a, &b, "").as_deref(),
        Some(".channels[1].name: \"B\" against \"C\"")
    );
    // a missing key and a list of another length
    let mut c = a.clone();
    c.as_object_mut().unwrap().remove("x");
    assert_eq!(
        first_diff(&a, &c, "").as_deref(),
        Some(".x: Some(Number(1)) against None")
    );
    let mut d = a.clone();
    d["channels"].as_array_mut().unwrap().pop();
    assert!(first_diff(&a, &d, "").unwrap().starts_with(".channels: "));
}

#[test]
fn a_changed_document_fails_the_comparison_with_the_path_of_its_first_difference() {
    let want = json!({"settings": {"volume": 3, "label": "Base"}});
    let mut got: Value = want.clone();
    assert_eq!(same(&got, &want, "doc"), Ok(()));
    got["settings"]["volume"] = json!(4);
    let e = same(&got, &want, "doc").unwrap_err();
    assert!(e.starts_with("doc: .settings.volume: 4 against 3"), "{e}");
    let r = std::panic::catch_unwind(|| crate::assert_same(&got, &want, "doc"));
    assert!(r.is_err());
}

#[test]
fn the_file_count_walks_every_subdirectory() {
    let dir =
        std::env::temp_dir().join(format!("rigpack-conformance-count-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(dir.join("a/b")).unwrap();
    fs::create_dir_all(dir.join("empty")).unwrap();
    for f in ["one", "a/two", "a/b/three", "a/b/four"] {
        fs::write(dir.join(f), b"x").unwrap();
    }
    assert_eq!(count_files(&dir), 4);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_rust_decision_takes_the_form_of_the_corpus() {
    let cases = [
        (
            Refusal::Denied { deny: "d1".into() },
            json!({"decision": "refuse", "refusal": "denied", "deny": "d1"}),
        ),
        (
            Refusal::NotAdmitted {
                path: GatePath::Write,
            },
            json!({"decision": "refuse", "refusal": "not_admitted", "path": "write"}),
        ),
        (
            Refusal::OptInDisabled {
                entry: "e".into(),
                opt_in: "o".into(),
            },
            json!({"decision": "refuse", "refusal": "opt_in_disabled", "entry": "e", "opt_in": "o"}),
        ),
        (
            Refusal::BoundExceeded {
                entry: "e".into(),
                bound: "b".into(),
            },
            json!({"decision": "refuse", "refusal": "bound_exceeded", "entry": "e", "bound": "b"}),
        ),
    ];
    for (refusal, want) in cases {
        assert_eq!(crate::gate::vendor_decision(Err(refusal.clone())), want);
        assert_eq!(decision(Err(refusal)), want);
    }
}

fn toy_kit() -> rigpack_codec::Kit {
    static KIT: rigpack_codec::Kit = rigpack_codec::Kit::new(&[&rigpack_pack_toyclone::TOYCLONE]);
    KIT
}

/// A scratch pack directory with one edit case on a made-up fixture (the toyclone blank image is written here).
fn edit_scratch(tag: &str, corrupt: bool) -> std::path::PathBuf {
    use rigpack_codec::Pack;
    use rigpack_pack_toyclone::TOYCLONE;
    let root = std::env::temp_dir().join(format!("rigpack-edits-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("files")).unwrap();
    fs::create_dir_all(root.join("edits")).unwrap();
    let spec = TOYCLONE.spec();
    let size = spec.format("tc_image").unwrap().layout("a").unwrap().size;
    let mut img = vec![0u8; size];
    img[..4].copy_from_slice(b"TCIM");
    img[4..8].copy_from_slice(b"TC1A");
    img[8..16].copy_from_slice(b"1.00    ");
    fs::write(root.join("files/base.tcimg"), &img).unwrap();
    // the edit: delete nothing live is invalid, so add an entry to slot 0 and expect the result
    let kit = toy_kit();
    let parsed = kit.parse(&img).unwrap();
    let mut entry = parsed
        .export(rigpack_codec::ExportOptions::default())
        .unwrap()["channels"][0]
        .clone();
    entry["name"] = json!("Zed");
    let edits = vec![json!({"op": "add", "table": "tc.channels", "at": 0, "entry": entry})];
    let out = match kit
        .edit(
            &parsed,
            &[rigpack_codec::Edit::from_json(&edits[0]).unwrap()],
        )
        .unwrap()
    {
        rigpack_codec::EditOutcome::Applied(a) => a.bytes,
        _ => panic!("applied"),
    };
    let mut expected = out;
    if corrupt {
        expected[100] ^= 0xFF;
    }
    fs::write(root.join("edits/zed.tcimg"), expected).unwrap();
    let case = json!({"name": "zed", "description": "d", "base": "files/base.tcimg", "edits": edits,
        "outcome": {"kind": "bytes", "file": "zed.tcimg"}, "covers": ["add"], "schema_version": "0.1.0"});
    fs::write(root.join("edits/zed.json"), case.to_string()).unwrap();
    root
}

#[test]
fn the_edit_runner_replays_a_case_and_counts_it() {
    let root = edit_scratch("ok", false);
    let s = crate::edits::run(&toy_kit(), &root);
    assert_eq!((s.cases, s.applied, s.refused), (1, 1, 0));
    assert_eq!(s.covers["add"], 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
#[should_panic(expected = "edit case zed: the edited bytes differ")]
fn a_corrupted_expected_file_fails_the_edit_runner_and_names_the_case() {
    let root = edit_scratch("bad", true);
    crate::edits::run(&toy_kit(), &root);
}
