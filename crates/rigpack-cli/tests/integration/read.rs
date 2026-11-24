//! detect, check, info, dump and diff over the fixtures.

use serde_json::Value;

use rigpack_conformance::{assert_result, expected_rows, fixtures, sidecar};

use crate::common::{cli, files, root, s, Out, PACKS};

type Row = (String, String, String, Option<usize>, String);

fn rows_of(report: &Value) -> Vec<Row> {
    report["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["code"].as_str().unwrap().to_owned(),
                f["severity"].as_str().unwrap().to_owned(),
                f["rule"].as_str().unwrap().to_owned(),
                f["offset"].as_u64().map(|n| n as usize),
                f["region"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn detect_prints_the_kit_result_of_every_fixture() {
    for (pack, exts) in PACKS {
        let list = files(pack, exts);
        let paths: Vec<String> = list.iter().map(|(_, p)| s(p)).collect();
        let mut args = vec!["detect", "--json"];
        args.extend(paths.iter().map(String::as_str));
        let o = cli(&args);
        assert_eq!(o.code, 0, "{pack}: {}", o.err);
        let lines = o.json_lines();
        assert_eq!(lines.len(), list.len());
        for (line, (name, path)) in lines.iter().zip(&list) {
            assert_result("detect.schema.json", None, line, &format!("{name}: detect"));
            let want = sidecar(path, "detect.json");
            for (k, v) in want.as_object().unwrap() {
                assert_eq!(&line[k], v, "{name}: detect key {k}");
            }
        }
    }
}

#[test]
fn detect_and_check_keep_the_argument_order_and_print_null_for_a_missing_file() {
    let fixture = s(&files("toyclone", &["tcimg"])[0].1);
    for cmd in ["detect", "check"] {
        let o = cli(&[cmd, "--json", &fixture, "/no/such/file.bin", &fixture]);
        assert_eq!(o.code, 1, "{cmd}");
        let lines = o.json_lines();
        assert_eq!(lines.len(), 3);
        assert!(lines[1].is_null() && lines[0] == lines[2], "{cmd}");
        assert!(o.err.contains("/no/such/file.bin"), "{}", o.err);
    }
}

#[test]
fn check_matches_the_findings_of_every_fixture_and_mutant() {
    let mut warning_only = 0;
    for (pack, exts) in PACKS {
        let mut all = files(pack, exts);
        all.extend(fixtures(&root(pack).join("check"), exts));
        for (name, path) in all {
            let want = expected_rows(&sidecar(&path, "findings.json"));
            let o = cli(&["check", "--json", &s(&path)]);
            let lines = o.json_lines();
            assert_eq!(lines.len(), 1, "{name}");
            assert_result("check_report.schema.json", None, &lines[0], &name);
            assert_eq!(rows_of(&lines[0]), want, "{pack}/{name}");
            let has_error = want.iter().any(|r| r.1 == "error");
            assert_eq!(o.code, u8::from(has_error), "{pack}/{name}");
            let strict = cli(&["check", "--strict", &s(&path)]);
            assert_eq!(strict.code, u8::from(!want.is_empty()), "{pack}/{name}");
            if !want.is_empty() && !has_error {
                warning_only += 1;
                assert_eq!(cli(&["check", &s(&path)]).code, 0);
            }
        }
    }
    assert!(warning_only > 0);
}

fn region_keys(path: &str) -> Vec<String> {
    // the dump of an unknown region lists the region keys on stderr
    let o = cli(&["dump", path, "no_such_region"]);
    assert_eq!(o.code, 1);
    let list = o.err.split("are: ").nth(1).expect("the keys are listed");
    list.trim().split(", ").map(str::to_owned).collect()
}

#[test]
fn info_and_dump_validate_for_every_fixture_and_region() {
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            let p = s(&path);
            let o = cli(&["info", "--json", &p]);
            assert_eq!(o.code, 0, "{name}: {}", o.err);
            assert_result("info.schema.json", None, &o.json_lines()[0], &name);
            assert_eq!(cli(&["info", &p]).code, 0);
            let keys = region_keys(&p);
            assert!(!keys.is_empty());
            for key in keys {
                let o = cli(&["dump", "--json", &p, &key]);
                assert_eq!(o.code, 0, "{name} {key}: {}", o.err);
                assert_result(
                    "dump.schema.json",
                    Some("region_dump"),
                    &o.json_lines()[0],
                    &key,
                );
                assert_eq!(cli(&["dump", &p, &key]).code, 0, "{name} {key}");
                let d = cli(&["dump", "--decoded", "--json", &p, &key]);
                match d.code {
                    0 => assert_result(
                        "dump.schema.json",
                        Some("region_decoded"),
                        &d.json_lines()[0],
                        &format!("{name} {key} decoded"),
                    ),
                    // a region without decoded fields is refused with the reason
                    code => assert_eq!((code, d.out.is_empty()), (1, true), "{name} {key}"),
                }
                let t: Out = cli(&["dump", "--decoded", &p, &key]);
                assert_eq!(t.code, d.code, "{name} {key}");
            }
        }
    }
}

#[test]
fn diff_validates_for_every_fixture_and_for_differing_pairs() {
    for (pack, exts) in PACKS {
        let list = files(pack, exts);
        for (name, path) in &list {
            let p = s(path);
            let o = cli(&["diff", "--json", &p, &p]);
            assert_eq!(o.code, 0, "{name}");
            let v = &o.json_lines()[0];
            assert_result("diff.schema.json", None, v, name);
            assert_eq!(v["differs"], false);
            assert_eq!(cli(&["diff", &p, &p]).out, "no differences\n");
        }
        let mut differing = 0;
        for pair in list.windows(2) {
            let (a, b) = (s(&pair[0].1), s(&pair[1].1));
            let o = cli(&["diff", "--json", &a, &b]);
            // files of different formats are an error, not a difference
            if o.out.is_empty() {
                assert_eq!(o.code, 1);
                continue;
            }
            let v = &o.json_lines()[0];
            assert_result("diff.schema.json", None, v, "diff");
            if v["differs"] == true {
                assert_eq!(o.code, 1);
                assert_ne!(cli(&["diff", &a, &b]).out, "no differences\n");
                differing += 1;
            }
        }
        assert!(differing > 0, "{pack}");
    }
}

#[test]
fn an_unknown_region_lists_the_real_keys() {
    let p = s(&files("toyclone", &["tcimg"])[0].1);
    let keys = region_keys(&p);
    assert!(keys.iter().any(|k| k.contains('.')), "{keys:?}");
}
