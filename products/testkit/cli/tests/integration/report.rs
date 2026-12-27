//! The `report` subcommand on the built binary: a support report of every synthetic fixture file follows its kit
//! schema, an existing report is kept without `--force`, and a radio report without a port opens nothing.

use std::fs;

use serde_json::{json, Value};

use rigpack_conformance::assert_result;

use crate::common::{files, run, s, Dir, PACKS};

#[test]
fn a_report_of_every_fixture_file_follows_the_schema() {
    let d = Dir::new("report-files");
    let version = run(&d, &["version", "--json"]).json_lines()[0].clone();
    let mut n = 0;
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            let out = d.path("report.json");
            let o = run(&d, &["report", "--json", &s(&path), "-o", &out, "--force"]);
            assert_eq!(o.code, 0, "{pack}/{name}: {}", o.err);
            assert_eq!(o.json_lines(), [json!({"source": "file", "output": out})]);
            let report: Value = serde_json::from_slice(&fs::read(&out).unwrap()).unwrap();
            assert_result(
                "support_report.schema.json",
                None,
                &report,
                &format!("{pack}/{name}"),
            );
            assert_eq!(report["kit_version"], version["kit_version"]);
            assert_eq!(report["pack"]["id"], pack);
            n += 1;
        }
    }
    assert!(n > 20, "{n} reports");
}

#[test]
fn an_existing_report_is_kept_without_force() {
    let d = Dir::new("report-kept");
    let (_, path) = files("toyclone", &["tcimg"]).remove(0);
    let out = d.path("report.json");
    fs::write(&out, b"mine").unwrap();
    let o = run(&d, &["report", &s(&path), "-o", &out]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert_eq!(fs::read(&out).unwrap(), b"mine");
}

#[test]
fn a_radio_report_of_a_serial_radio_needs_a_port_and_opens_nothing() {
    let d = Dir::new("report-radio");
    let out = d.path("report.json");
    let o = run(
        &d,
        &[
            "report", "--radio", "toyclone", "--model", "TC1A", "-o", &out,
        ],
    );
    assert_ne!(o.code, 0);
    assert!(!d.has("report.json"));
}
