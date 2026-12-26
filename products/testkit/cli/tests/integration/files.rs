//! `--version`, `--help` and the file subcommands on the built binary.

use serde_json::Value;

use rigpack_conformance::{assert_result, expected_rows, sidecar};

use crate::common::{files, run, s, Dir, PACKS};

#[test]
fn version_and_help_name_the_product() {
    let d = Dir::new("help");
    let v = run(&d, &["--version"]);
    assert_eq!(v.code, 0, "{}", v.err);
    assert_eq!(
        v.out.trim(),
        format!("rigpack-testkit {}", env!("CARGO_PKG_VERSION"))
    );

    let h = run(&d, &["--help"]);
    assert_eq!(h.code, 0, "{}", h.err);
    assert!(
        h.out.starts_with("The test product of rigpack"),
        "{}",
        h.out
    );
    let names: Vec<&str> = h
        .out
        .lines()
        .skip_while(|l| !l.starts_with("Commands:"))
        .skip(1)
        .take_while(|l| l.starts_with("  "))
        .filter_map(|l| l.split_whitespace().next())
        .collect();
    for want in [
        "detect", "check", "info", "dump", "diff", "export", "import", "convert", "ports",
        "identify", "read", "write", "restore", "report", "capture", "mcp",
    ] {
        assert!(names.contains(&want), "{want} is not in {names:?}");
    }
}

#[test]
fn every_fixture_follows_its_kit_schemas() {
    let d = Dir::new("files");
    for (pack, exts) in PACKS {
        let list = files(pack, exts);
        assert!(!list.is_empty(), "{pack}");
        for (name, path) in list {
            let p = s(&path);
            let what = format!("{pack}/{name}");

            let o = run(&d, &["detect", "--json", &p]);
            assert_eq!(o.code, 0, "{what}: {}", o.err);
            let lines = o.json_lines();
            assert_eq!(lines.len(), 1, "{what}");
            assert_result(
                "detect.schema.json",
                None,
                &lines[0],
                &format!("{what}: detect"),
            );
            assert_eq!(lines[0]["pack"], pack, "{what}");

            let o = run(&d, &["info", "--json", &p]);
            assert_eq!(o.code, 0, "{what}: {}", o.err);
            assert_result(
                "info.schema.json",
                None,
                &o.json_lines()[0],
                &format!("{what}: info"),
            );

            let want = expected_rows(&sidecar(&path, "findings.json"));
            let o = run(&d, &["check", "--json", &p]);
            let lines = o.json_lines();
            assert_eq!(lines.len(), 1, "{what}");
            assert_result("check_report.schema.json", None, &lines[0], &what);
            let has_error = want.iter().any(|r| r.1 == "error");
            assert_eq!(o.code, i32::from(has_error), "{what}: {}", o.err);

            let out = format!("export-{pack}-{name}.json");
            let o = run(&d, &["export", &p, "-o", &d.path(&out)]);
            assert_eq!(o.code, 0, "{what}: {}", o.err);
            let doc: Value =
                serde_json::from_slice(&std::fs::read(d.0.join(&out)).unwrap()).unwrap();
            assert_result(
                "document.schema.json",
                None,
                &doc,
                &format!("{what}: export"),
            );
        }
    }
}

#[test]
fn a_missing_input_file_fails_with_empty_stdout() {
    let d = Dir::new("missing");
    let o = run(&d, &["detect", &s(&d.0.join("no-such-file.bin"))]);
    assert_eq!(o.code, 1);
    assert!(o.out.is_empty(), "{}", o.out);
}
