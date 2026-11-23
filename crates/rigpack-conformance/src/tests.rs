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
