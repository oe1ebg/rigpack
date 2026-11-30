//! `schema` and `validate` (ADR 0033 WP6, capability F38) through the library entry point: the generated schema follows its
//! entry of the CLI results schema, the plain and lossless export of every fixture validates (exit 0, JSON and YAML
//! input), and every invalid case of `conformance/<pack>/schema/` is refused (exit 1) with exactly its violations and without
//! repeating the mutated value.

use std::collections::BTreeSet;

use serde_json::Value;

use rigpack_conformance::{assert_result, json_file};

use crate::common::{cli, files, root, s, Dir, PACKS};

const CLI_SCHEMA: &str = "cli_results.schema.json";

fn pairs(v: &Value) -> BTreeSet<(String, String)> {
    v["violations"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| {
            (
                x["path"].as_str().unwrap().to_owned(),
                x["keyword"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

#[test]
fn the_schema_subcommand_prints_a_schema_that_follows_its_entry() {
    for (format, lossless) in [("tc_image", false), ("tp_image", true)] {
        let mut args = vec!["schema", format];
        if lossless {
            args.push("--lossless");
        }
        let o = cli(&args);
        assert_eq!(o.code, 0, "{}", o.err);
        let v: Value = serde_json::from_str(&o.out).unwrap();
        assert_result(CLI_SCHEMA, Some("schema"), &v, format);
        assert_eq!(
            v["x-rigpack"]["mode"],
            if lossless { "lossless" } else { "plain" }
        );
    }
    let one = cli(&["schema", "tc_image", "--layout", "b", "--pack", "toyclone"]);
    assert_eq!(one.code, 0, "{}", one.err);
    let v: Value = serde_json::from_str(&one.out).unwrap();
    assert_eq!(v["x-rigpack"]["layout"], "b");
    // a request error is a usage error
    assert_eq!(cli(&["schema", "no_such_format"]).code, 2);
    assert_eq!(cli(&["schema", "tc_image", "--layout", "zz"]).code, 2);
    assert_eq!(cli(&["schema", "tc_image", "--pack", "nope"]).code, 2);
}

#[test]
fn every_fixture_export_validates_as_json_and_as_yaml() {
    let work = Dir::new("validate");
    let mut n = 0;
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            for lossless in [false, true] {
                for (format, ext) in [("json", "json"), ("yaml", "yaml")] {
                    let out = work.path(&format!("{pack}-{name}-{lossless}.{ext}"));
                    let mut args = vec!["export", s(&path).leak(), "--format", format, "-o", &out];
                    if lossless {
                        args.push("--lossless");
                    }
                    let e = cli(&args);
                    assert_eq!(e.code, 0, "{name}: {}", e.err);
                    let mut v = vec!["validate", &out];
                    if lossless {
                        v.push("--lossless");
                    }
                    let o = cli(&v);
                    assert_eq!(o.code, 0, "{name} {format}: {}{}", o.out, o.err);
                    let r: Value = serde_json::from_str(&o.out).unwrap();
                    assert_result(CLI_SCHEMA, Some("validate"), &r, name.as_str());
                    assert_eq!(r["valid"], true);
                    n += 1;
                }
            }
        }
    }
    assert!(n > 100, "{n}");
}

#[test]
fn every_invalid_case_is_refused_with_exactly_its_violations() {
    let work = Dir::new("invalid");
    let mut n = 0;
    for (pack, _) in PACKS {
        let mut cases: Vec<_> = std::fs::read_dir(root(pack).join("schema"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .collect();
        cases.sort();
        for p in cases {
            let case = json_file(&p);
            let name = p.file_stem().unwrap().to_string_lossy().into_owned();
            let doc = work.path(&format!("{pack}-{name}.json"));
            std::fs::write(&doc, serde_json::to_vec(&case["document"]).unwrap()).unwrap();
            let mut args = vec![
                "validate",
                &doc,
                "--format",
                case["format"].as_str().unwrap(),
            ];
            if case["lossless"] == true {
                args.push("--lossless");
            }
            let o = cli(&args);
            assert_eq!(o.code, 1, "{name}: {}{}", o.out, o.err);
            let r: Value = serde_json::from_str(&o.out).unwrap();
            assert_result(CLI_SCHEMA, Some("validate"), &r, &name);
            let want: BTreeSet<(String, String)> = case["violations"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| {
                    (
                        x["path"].as_str().unwrap().to_owned(),
                        x["keyword"].as_str().unwrap().to_owned(),
                    )
                })
                .collect();
            assert_eq!(pairs(&r), want, "{name}");
            let m = case["mutated"].as_str().unwrap();
            if !m.is_empty() {
                assert!(!o.out.contains(m) && !o.err.contains(m), "{name}");
            }
            n += 1;
        }
    }
    assert!(n >= 16, "{n}");
}

#[test]
fn validate_reports_usage_and_document_errors_with_the_existing_exits() {
    let work = Dir::new("validate-errors");
    let no_format = work.path("no-format.json");
    std::fs::write(&no_format, "{\"radio\": \"x\"}").unwrap();
    let o = cli(&["validate", &no_format]);
    assert_eq!(o.code, 1, "a document without a format");
    assert!(o.err.contains("document:"), "{}", o.err);
    assert_eq!(
        cli(&["validate", &no_format, "--format", "no_such_format"]).code,
        2
    );
    assert_eq!(cli(&["validate", &no_format, "--pack", "nope"]).code, 2);
    assert_eq!(cli(&["validate", &work.path("missing.json")]).code, 1);
}
