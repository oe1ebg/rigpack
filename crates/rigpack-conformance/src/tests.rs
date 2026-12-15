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
        "outcome": {"kind": "bytes", "file": "zed.tcimg"}, "covers": ["add"], "schema_version": "1.0.0"});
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

/// A scratch folder with one api edit case (a delete of nothing but a refusal is not possible on a blank image, so the
/// case sets a setting): the expected bytes are made by the code under test and corrupted on request.
fn api_scratch(tag: &str, corrupt: bool, refused: bool) -> std::path::PathBuf {
    use rigpack_codec::Pack;
    use rigpack_pack_toyclone::TOYCLONE;
    let root = std::env::temp_dir().join(format!("rigpack-api-edits-{tag}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("files")).unwrap();
    fs::create_dir_all(root.join("api_edits")).unwrap();
    let size = TOYCLONE
        .spec()
        .format("tc_image")
        .unwrap()
        .layout("a")
        .unwrap()
        .size;
    let mut img = vec![0u8; size];
    img[..4].copy_from_slice(b"TCIM");
    img[4..8].copy_from_slice(b"TC1A");
    img[8..16].copy_from_slice(b"1.00    ");
    fs::write(root.join("files/base.tcimg"), &img).unwrap();
    let kit = toy_kit();
    let parsed = kit.parse(&img).unwrap();
    let call = json!({"fn": "settings_set", "setting": "squelch", "value": 5});
    let outcome = if refused {
        // nothing is live, so slot 3 is a table-full-free create; a scan list naming a free slot is refused
        let bad = json!({"fn": "settings_set", "setting": "scan_list", "value": [1]});
        let r =
            rigpack_codec::edit_api::settings_set(&kit, &parsed, "scan_list", &json!([1])).unwrap();
        assert!(!r.outcome.applied);
        let f = &r.outcome.findings[0];
        let case = json!({"name": "c", "description": "d", "base": "files/base.tcimg", "call": bad,
            "outcome": {"kind": "refused", "findings": [{"code": f.code, "severity": "error",
                "offset": f.offset.unwrap() + usize::from(corrupt), "region": f.region}]},
            "covers": ["dangling-reference"], "schema_version": "1.0.0"});
        fs::write(root.join("api_edits/c.json"), case.to_string()).unwrap();
        return root;
    } else {
        let r = rigpack_codec::edit_api::settings_set(&kit, &parsed, "squelch", &json!(5)).unwrap();
        let mut bytes = r.outcome.bytes.unwrap();
        if corrupt {
            bytes[100] ^= 0xFF;
        }
        fs::write(root.join("api_edits/c.tcimg"), bytes).unwrap();
        json!({"kind": "bytes", "file": "c.tcimg"})
    };
    let case = json!({"name": "c", "description": "d", "base": "files/base.tcimg", "call": call,
        "outcome": outcome, "covers": ["setting-range"], "schema_version": "1.0.0"});
    fs::write(root.join("api_edits/c.json"), case.to_string()).unwrap();
    root
}

#[test]
fn the_api_edit_runner_replays_cases_and_counts_them() {
    let root = api_scratch("ok", false, false);
    let s = crate::api_edits::run(&toy_kit(), &root);
    assert_eq!((s.cases, s.applied, s.refused), (1, 1, 0));
    assert_eq!(s.covers["setting-range"], 1);
    let _ = fs::remove_dir_all(root);
    let root = api_scratch("refused", false, true);
    let s = crate::api_edits::run(&toy_kit(), &root);
    assert_eq!((s.cases, s.applied, s.refused), (1, 0, 1));
    let _ = fs::remove_dir_all(root);
}

/// The scratch case of `api_scratch` with an expected `effects` list in its bytes outcome.
fn api_scratch_with_effects(tag: &str, effects: serde_json::Value) -> std::path::PathBuf {
    let root = api_scratch(tag, false, false);
    let path = root.join("api_edits/c.json");
    let mut case: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    case["outcome"]["effects"] = effects;
    case["schema_version"] = json!("1.0.0");
    fs::write(&path, case.to_string()).unwrap();
    root
}

#[test]
fn a_case_that_expects_no_effects_passes_when_none_are_reported() {
    let root = api_scratch_with_effects("noeff", json!([]));
    let s = crate::api_edits::run(&toy_kit(), &root);
    assert_eq!(s.applied, 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
#[should_panic(expected = "api edit case c: the reported side effects differ")]
fn a_case_whose_reported_effects_differ_from_its_expected_effects_fails() {
    let eff = json!([{"target": "x", "action": "set", "old": 1, "new": 2, "cause": "squelch"}]);
    let root = api_scratch_with_effects("badeff", eff);
    crate::api_edits::run(&toy_kit(), &root);
}

#[test]
#[should_panic(expected = "api edit case c: the edited bytes differ")]
fn a_corrupted_expected_file_fails_the_api_edit_runner_and_names_the_case() {
    let root = api_scratch("bad", true, false);
    crate::api_edits::run(&toy_kit(), &root);
}

#[test]
#[should_panic(expected = "api edit case c: the refusal findings differ")]
fn a_wrong_expected_finding_fails_the_api_edit_runner() {
    let root = api_scratch("badref", true, true);
    crate::api_edits::run(&toy_kit(), &root);
}

/// The scratch case of `api_scratch` with another call and an `error` outcome (schema 1.1.0).
fn api_scratch_error(tag: &str, call: serde_json::Value, error: &str) -> std::path::PathBuf {
    let root = api_scratch(tag, false, false);
    let _ = fs::remove_file(root.join("api_edits/c.tcimg"));
    let case = json!({"name": "c", "description": "d", "base": "files/base.tcimg", "call": call,
        "outcome": {"kind": "error", "error": error}, "covers": ["out-of-range"], "schema_version": "1.1.0"});
    fs::write(root.join("api_edits/c.json"), case.to_string()).unwrap();
    root
}

fn add_call(at: i64) -> serde_json::Value {
    json!({"fn": "channels_add", "list": "tc.channels", "at": at,
        "values": {"name": "A", "rx_hz": 145700000}})
}

#[test]
fn an_error_case_passes_on_the_expected_kind_and_is_counted() {
    let root = api_scratch_error("err", add_call(500), "request");
    let s = crate::api_edits::run(&toy_kit(), &root);
    assert_eq!((s.cases, s.applied, s.refused, s.errors), (1, 0, 0, 1));
    assert_eq!(s.covers["out-of-range"], 1);
    let _ = fs::remove_dir_all(root);
}

#[test]
#[should_panic(expected = "api edit case c: expected the error request, the call succeeded")]
fn an_error_case_whose_call_succeeds_fails() {
    let root = api_scratch_error("errok", add_call(1), "request");
    crate::api_edits::run(&toy_kit(), &root);
}

#[test]
#[should_panic(expected = "api edit case c: expected the error request, the call was refused")]
fn an_error_case_whose_call_is_refused_fails() {
    let call = json!({"fn": "settings_set", "setting": "scan_list", "value": [1]});
    let root = api_scratch_error("errref", call, "request");
    crate::api_edits::run(&toy_kit(), &root);
}

#[test]
#[should_panic(expected = "api edit case c: the error kind differs")]
fn an_error_case_that_ends_with_another_kind_fails() {
    let root = api_scratch_error("errkind", add_call(500), "document");
    crate::api_edits::run(&toy_kit(), &root);
}

// ------------------------------------------------------------------------------------ the convert harness

mod convert_harness {
    use std::fs;
    use std::path::PathBuf;

    use serde_json::{json, Value};

    use rigpack_codec::defaults::Params;
    use rigpack_codec::notes::notes_json;
    use rigpack_codec::Kit;
    use rigpack_pack_toyclone::TOYCLONE;
    use rigpack_pack_toypacket::TOYPACKET;

    use crate::convert::{run, run_case};

    static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

    /// A fresh temporary tree with one case written from what the kit itself builds (data-free).
    struct Tree(PathBuf);

    impl Tree {
        fn new(tag: &str) -> Tree {
            let p =
                std::env::temp_dir().join(format!("rigpack-convert-{tag}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&p);
            fs::create_dir_all(&p).unwrap();
            Tree(p)
        }

        fn case(&self, kind: &str, name: &str, spec: Value, files: &[(&str, Vec<u8>)]) -> PathBuf {
            let d = self.0.join(kind).join(name);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("case.json"), spec.to_string()).unwrap();
            for (n, b) in files {
                fs::write(d.join(n), b).unwrap();
            }
            d
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn defaults_case(t: &Tree, name: &str) -> PathBuf {
        let p = Params::from([("model".to_owned(), json!("TC1A"))]);
        let (bytes, notes) = KIT
            .build_from_defaults("toyclone", "tc_image", "TC1A", &p, &json!({}))
            .unwrap();
        let spec = json!({"op": "defaults", "pack": "toyclone", "format": "tc_image", "model": "TC1A",
            "params": {"model": "TC1A"}, "document": "document.json", "expect": "expected.bin", "notes": "expected.notes.json"});
        t.case(
            "template",
            name,
            spec,
            &[
                ("document.json", b"{}".to_vec()),
                ("expected.bin", bytes),
                (
                    "expected.notes.json",
                    notes_json(&notes).to_string().into_bytes(),
                ),
            ],
        )
    }

    #[test]
    fn a_case_passes_and_a_mutated_expected_notes_file_fails_naming_the_case() {
        let t = Tree::new("notes");
        let case = defaults_case(&t, "the_case");
        assert_eq!(run_case(&KIT, &case), Ok("defaults"));
        let s = run(&KIT, &t.0);
        assert_eq!((s.cases, s.defaults), (1, 1));
        let notes = case.join("expected.notes.json");
        let text = fs::read_to_string(&notes)
            .unwrap()
            .replacen("defaulted", "field-missing", 1);
        fs::write(&notes, text).unwrap();
        let e = run_case(&KIT, &case).unwrap_err();
        assert!(e.contains("the_case") && e.contains("notes differ"), "{e}");
        let r = std::panic::catch_unwind(|| run(&KIT, &t.0));
        assert!(r.is_err());
    }

    #[test]
    fn mutated_bytes_a_missing_refusal_and_a_bad_case_fail() {
        let t = Tree::new("bytes");
        let case = defaults_case(&t, "c");
        let mut b = fs::read(case.join("expected.bin")).unwrap();
        b[0] ^= 1;
        fs::write(case.join("expected.bin"), b).unwrap();
        assert!(run_case(&KIT, &case).unwrap_err().contains("bytes differ"));
        let spec = fs::read_to_string(case.join("case.json"))
            .unwrap()
            .replace("\"expect\"", "\"refused\": [\"x\"], \"expect\"");
        fs::write(case.join("case.json"), spec).unwrap();
        assert!(run_case(&KIT, &case)
            .unwrap_err()
            .contains("expected a refusal"));
        fs::write(case.join("case.json"), "{\"op\": \"nope\"}").unwrap();
        assert!(run_case(&KIT, &case)
            .unwrap_err()
            .contains("unknown operation"));
        fs::write(case.join("case.json"), "{}").unwrap();
        assert!(run_case(&KIT, &case).unwrap_err().contains("no op"));
    }

    #[test]
    fn merge_and_convert_cases_run_and_a_refusal_must_name_its_words() {
        let t = Tree::new("ops");
        let p = Params::from([("model".to_owned(), json!("TC1A"))]);
        let (image, _) = KIT
            .build_from_defaults("toyclone", "tc_image", "TC1A", &p, &json!({}))
            .unwrap();
        let (cont, _) = KIT
            .build_from_defaults("toyclone", "tc_container", "TC1A", &p, &json!({}))
            .unwrap();
        let merge = |name: &str, doc: Value, words: Value| {
            t.case(
                "template",
                name,
                json!({"op": "merge", "template": "t.tcimg", "document": "d.json", "refused": words}),
                &[("t.tcimg", image.clone()), ("d.json", doc.to_string().into_bytes())],
            )
        };
        let ok = merge(
            "refusal",
            json!({"layout": "b"}),
            json!(["layout variant", "b"]),
        );
        assert_eq!(run_case(&KIT, &ok), Ok("merge"));
        let bad = merge("bad_words", json!({"layout": "b"}), json!(["zebra"]));
        assert!(run_case(&KIT, &bad).unwrap_err().contains("zebra"));
        let (want, notes) = KIT
            .convert(
                &KIT.parse(&cont).unwrap(),
                "toyclone",
                "tc_image",
                &rigpack_codec::ConvertBase::Defaults {
                    model: "TC1A",
                    params: &p,
                },
            )
            .unwrap();
        let conv = |name: &str, base: Value, files: Vec<(&str, Vec<u8>)>| {
            let mut all = vec![
                ("s.tcx", cont.clone()),
                ("expected.bin", want.clone()),
                (
                    "expected.notes.json",
                    notes_json(&notes).to_string().into_bytes(),
                ),
            ];
            all.extend(files);
            t.case(
                "convert",
                name,
                json!({"op": "convert", "source": "s.tcx", "target_pack": "toyclone", "target_format": "tc_image",
                    "base": base, "expect": "expected.bin", "notes": "expected.notes.json"}),
                &all,
            )
        };
        let d = conv(
            "by_defaults",
            json!({"defaults": {"model": "TC1A", "params": {"model": "TC1A"}}}),
            vec![],
        );
        assert_eq!(run_case(&KIT, &d), Ok("convert"));
        let tpl = conv(
            "by_template",
            json!({"template": "t.tcimg"}),
            vec![("t.tcimg", image)],
        );
        assert!(run_case(&KIT, &tpl).unwrap_err().contains("by_template"));
    }

    #[test]
    #[should_panic(expected = "no convert or template cases")]
    fn a_tree_without_cases_is_an_error() {
        let t = Tree::new("empty");
        run(&KIT, &t.0);
    }
}

#[test]
fn a_result_that_follows_its_schema_passes() {
    crate::results::assert_result(
        "diff.schema.json",
        None,
        &json!({"radio": "R", "named": [], "ranges": [], "bytes_skipped": null, "differs": false}),
        "diff",
    );
}

#[test]
#[should_panic(expected = "fixture one: diff does not follow diff.schema.json")]
fn a_result_that_does_not_follow_its_schema_panics_with_the_fixture() {
    crate::results::assert_result(
        "diff.schema.json",
        None,
        &json!({"radio": "R", "named": [], "ranges": [{"offset": 0, "length": 0, "region": "r"}], "bytes_skipped": null, "differs": true}),
        "fixture one: diff",
    );
}

#[test]
#[should_panic(expected = "region_info")]
fn a_definition_that_the_value_does_not_follow_panics() {
    crate::results::assert_result(
        "dump.schema.json",
        Some("region_info"),
        &json!({"key": "k"}),
        "fixture two",
    );
}

fn two_pack_kit() -> rigpack_codec::Kit {
    static KIT: rigpack_codec::Kit = rigpack_codec::Kit::new(&[
        &rigpack_pack_toyclone::TOYCLONE,
        &rigpack_pack_toypacket::TOYPACKET,
    ]);
    KIT
}

#[test]
fn lookups_visit_the_packs_in_kit_order_and_the_pack_option_restricts() {
    use rigpack_codec::lookup::{dict_lookup, dict_search};
    let kit = two_pack_kit();
    let r = dict_lookup(&kit, "structure", Some(200), None).unwrap();
    let packs: Vec<&str> = r["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["dictionary"].as_str().unwrap().split('/').next().unwrap())
        .collect();
    let first_other = packs.iter().position(|p| *p == "toypacket").unwrap();
    assert!(packs[..first_other].iter().all(|p| *p == "toyclone"));
    assert!(packs[first_other..].iter().all(|p| *p == "toypacket"));
    let only = dict_lookup(&kit, "structure", Some(200), Some("toypacket")).unwrap();
    assert_eq!(
        only["count"].as_u64().unwrap() as usize,
        packs.len() - first_other
    );
    let by_id = dict_lookup(&kit, "rd_ident", None, None).unwrap();
    assert_eq!(by_id["count"], 2);
    assert_eq!(by_id["entries"][0]["section"], "read_allowlist");
    let s = dict_search(&kit, "ident", Some(1), None).unwrap();
    assert!(s["total"].as_u64().unwrap() > 1 && s["shown"] == 1);
}

#[test]
fn the_lookup_runner_replays_a_case_and_names_a_failing_one() {
    let root = std::env::temp_dir().join(format!("rigpack-lookup-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("lookup")).unwrap();
    let case = |expected: serde_json::Value| {
        serde_json::json!({
            "name": "c", "description": "d", "pack": "toyclone",
            "call": {"fn": "dict_lookup", "args": ["no-such-key"], "options": {"pack": "toyclone"}},
            "expect": expected, "covers": ["lookup-miss"], "schema_version": "1.0.0"})
    };
    let none = |_: &str, _: &[u8]| None;
    let kit = toy_kit();
    fs::write(
        root.join("lookup/c.json"),
        case(serde_json::json!({"kind": "result", "result": {"count": 0, "entries": []}}))
            .to_string(),
    )
    .unwrap();
    let s = crate::lookup::run(&kit, &root, &none);
    assert_eq!((s.cases, s.errors), (1, 0));
    fs::write(
        root.join("lookup/c.json"),
        case(serde_json::json!({"kind": "error", "error": "request"})).to_string(),
    )
    .unwrap();
    let failed = std::panic::catch_unwind(|| {
        crate::lookup::run(&toy_kit(), &root, &|_: &str, _: &[u8]| None)
    });
    assert!(failed.is_err());
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_ports_runner_replays_a_case_and_names_a_failing_one() {
    use rigpack_proto::LinkPack;
    let root = std::env::temp_dir().join(format!("rigpack-ports-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("ports")).unwrap();
    let packs = [LinkPack {
        id: "toyclone",
        spec: rigpack_pack_toyclone::toyclone_spec(),
    }];
    let case = |function: &str, arg: serde_json::Value, expected: serde_json::Value| {
        serde_json::json!({
            "name": "c", "description": "d", "kit": ["toyclone"],
            "call": {"fn": function, "args": [arg]},
            "expect": expected, "covers": ["unclassified"], "schema_version": "1.0.0"})
    };
    let put = |c: serde_json::Value| fs::write(root.join("ports/c.json"), c.to_string()).unwrap();
    put(case(
        "classify_ports",
        serde_json::json!([{"name": "x"}]),
        serde_json::json!({"kind": "result", "result": [{"name": "x", "class": "unclassified",
            "offered": false, "reason": rigpack_proto::link::UNCLASSIFIED_REASON, "packs": []}]}),
    ));
    let s = crate::ports::run(&packs, &root);
    assert_eq!((s.cases, s.errors, s.failures), (1, 0, 0));
    assert_eq!(s.functions["classify_ports"], 1);
    put(case(
        "link_settings",
        serde_json::json!("nope"),
        serde_json::json!({"kind": "error", "error": "request"}),
    ));
    assert_eq!(crate::ports::run(&packs, &root).errors, 1);
    for (arg, kind) in [("toyclone", "result"), ("nope", "unsupported")] {
        put(case(
            "link_settings",
            serde_json::json!(arg),
            serde_json::json!({"kind": "error", "error": kind}),
        ));
        let failed = std::panic::catch_unwind(|| crate::ports::run(&packs, &root));
        assert!(failed.is_err(), "{arg}");
    }
    // a kit that names a pack nobody offers is a panic, and an error kind of the core is named
    assert_eq!(
        crate::ports::kind(&rigpack_spec::Error::Spec("x".into())),
        "spec"
    );
    assert_eq!(
        crate::ports::kind(&rigpack_spec::Error::Unsupported("x")),
        "unsupported"
    );
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn the_path_of_a_finding_is_compared_and_a_missing_path_equals_a_missing_path() {
    use rigpack_codec::check::{Finding, Report, Severity};

    use crate::files::{expected_paths, paths};

    let finding = |path: Option<&str>| {
        let f = Finding::new("value", Severity::Error, "field_enum", Some(3), "r", "m");
        match path {
            Some(p) => f.with_path(p),
            None => f,
        }
    };
    let report = |p: &[Option<&str>]| Report {
        format: None,
        findings: p.iter().map(|x| finding(*x)).collect(),
        notes: Vec::new(),
    };
    let want = json!({"findings": [{"path": "channels.1.mode"}, {"code": "value"}]});
    assert_eq!(
        paths(&report(&[Some("channels.1.mode"), None])),
        expected_paths(&want)
    );
    // an actual path that the expectation lacks, and the reverse, differ
    assert_ne!(
        paths(&report(&[Some("channels.1.mode"), Some("x")])),
        expected_paths(&want)
    );
    assert_ne!(paths(&report(&[None, None])), expected_paths(&want));
}
