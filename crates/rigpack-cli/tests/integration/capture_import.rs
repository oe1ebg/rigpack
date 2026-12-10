//! `capture import` over the made-up foreign captures of `conformance/toyclone/capture_import/` (SPEC R13, R16, P37),
//! through the library entry point `rigpack_cli::run_with` with a radio I/O whose openers fail on any open: the
//! import is an offline analysis and must succeed without one. Every `--json` value is validated against the
//! `capture_import` definition of the CLI results schema.

use std::fs;

use serde_json::Value;

use rigpack_spec::schema::validate_def;

use crate::common::{assert_cli, conformance, Dir, Rig};

const IMAGE: &str = "toyclone/files/image_a_basic.tcimg";

fn cases() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for entry in fs::read_dir(conformance("toyclone/capture_import")).unwrap() {
        let name = entry.unwrap().file_name().into_string().unwrap();
        if name.ends_with(".expected.json") {
            continue;
        }
        let stem = name.split('.').take(2).collect::<Vec<_>>().join(".");
        out.push((stem, format!("toyclone/capture_import/{name}")));
    }
    out.sort();
    out
}

fn p(rel: &str) -> String {
    conformance(rel).to_string_lossy().into_owned()
}

#[test]
fn every_capture_prints_the_expected_json_and_a_text_report_without_opening_anything() {
    let rig = Rig::none();
    let all = cases();
    assert_eq!(all.len(), 4);
    for (stem, file) in all {
        let expected: Value = serde_json::from_slice(
            &fs::read(conformance(&format!(
                "toyclone/capture_import/{stem}.expected.json"
            )))
            .unwrap(),
        )
        .unwrap();
        let o = rig.run(&[
            "capture",
            "import",
            "--json",
            &p(&file),
            "--radio",
            "toyclone",
            "--expect",
            &p(IMAGE),
        ]);
        assert_eq!(o.code, 0, "{stem}: {}", o.err);
        let j: Value = serde_json::from_str(o.out.trim()).unwrap();
        assert_cli("capture_import", &j);
        assert_eq!(j, expected, "{stem}");
        let t = rig.run(&["capture", "import", &p(&file), "--expect", &p(IMAGE)]);
        assert_eq!(t.code, 0, "{stem}: {}", t.err);
        assert!(t.out.contains("compare:"), "{}", t.out);
    }
    assert_eq!(rig.opens(), 0);
}

#[test]
fn the_text_report_names_the_image_the_unexplained_frames_and_the_missing_answer() {
    let rig = Rig::none();
    let t = rig.run(&[
        "capture",
        "import",
        &p("toyclone/capture_import/full_read.wire.txt"),
        "--expect",
        &p(IMAGE),
    ]);
    assert!(t.out.contains("equal to the expected image"), "{}", t.out);
    let t = rig.run(&[
        "capture",
        "import",
        &p("toyclone/capture_import/unexplained.wire.txt"),
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
    ]);
    assert_eq!(t.code, 0, "{}", t.err);
    assert!(t.out.contains("unexplained host"), "{}", t.out);
    assert!(t.out.contains("not_planned"), "{}", t.out);
    let t = rig.run(&[
        "capture",
        "import",
        &p("toyclone/capture_import/missing_answer.usb.json"),
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
    ]);
    assert_eq!(t.code, 0, "an import that ran is OK: {}", t.err);
    assert!(t.out.contains("missing answer"), "{}", t.out);
    assert!(t.out.contains("no image"), "{}", t.out);
}

#[test]
fn the_model_code_gives_the_identity_of_the_replay() {
    let rig = Rig::none();
    let o = rig.run(&[
        "capture",
        "import",
        "--json",
        &p("toyclone/capture_import/full_read.usb.json"),
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_cli("capture_import", &j);
    assert_eq!(j["identity"]["model"], "TC1A");
    assert_eq!(j["image"]["matches_expected"], Value::Null);
    assert!(j["image"]["size"].as_u64().unwrap() > 0);
}

#[test]
fn the_import_refuses_without_an_identity_and_for_a_foreign_model_or_image() {
    let rig = Rig::none();
    let file = p("toyclone/capture_import/full_read.usb.json");
    let o = rig.run(&["capture", "import", &file, "--radio", "toyclone"]);
    assert_eq!(o.code, 2, "{}", o.err);
    assert!(
        o.err.contains("--model") && o.err.contains("--expect"),
        "{}",
        o.err
    );
    let o = rig.run(&[
        "capture", "import", &file, "--radio", "toyclone", "--model", "NOPE",
    ]);
    assert_eq!(o.code, 2, "{}", o.err);
    let o = rig.run(&[
        "capture",
        "import",
        &file,
        "--radio",
        "toyclone",
        "--expect",
        &p("toypacket/proto/radio_normal.tpimg"),
    ]);
    assert_eq!(o.code, 2, "{}", o.err);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn an_invalid_capture_fails_naming_the_record_or_the_line() {
    let rig = Rig::none();
    let d = Dir::new("import-bad");
    fs::write(
        d.0.join("usb.json"),
        r#"{"schema_version":"1.0.0","format":"usb_monitor","records":[{"time":1,"kind":"control","direction":"out","endpoint":0,"data":""}]}"#,
    )
    .unwrap();
    fs::write(d.0.join("wire.txt"), "# a\n1 > 01\nx > 02\n").unwrap();
    fs::write(d.0.join("other.txt"), "nothing to see\n").unwrap();
    for (file, want) in [
        ("usb.json", "record 0"),
        ("wire.txt", "line 3"),
        ("other.txt", "not a foreign capture"),
    ] {
        let o = rig.run(&[
            "capture",
            "import",
            &d.path(file),
            "--radio",
            "toyclone",
            "--model",
            "TC1A",
        ]);
        assert_eq!(o.code, 1, "{file}: {}", o.err);
        assert!(o.err.contains(want), "{file}: {}", o.err);
    }
    let o = rig.run(&[
        "capture",
        "import",
        &d.path("missing"),
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, 1, "{}", o.err);
    assert_eq!(rig.opens(), 0);
}

#[test]
fn the_results_schema_is_closed() {
    let expected: Value = serde_json::from_slice(
        &fs::read(conformance(
            "toyclone/capture_import/full_read.usb.expected.json",
        ))
        .unwrap(),
    )
    .unwrap();
    let check = |v: &Value| validate_def("cli_results.schema.json", "capture_import", v, "x");
    assert!(check(&expected).is_ok());
    let mut extra = expected.clone();
    extra["surprise"] = Value::Bool(true);
    assert!(check(&extra).is_err());
    let mut verdict = expected;
    verdict["compare"]["rows"][0]["verdict"] = Value::String("maybe".into());
    assert!(check(&verdict).is_err());
}

#[test]
fn an_unknown_capture_action_is_not_implemented_and_names_both() {
    let rig = Rig::none();
    let o = rig.run(&["capture", "list", &p(IMAGE)]);
    assert_eq!(o.code, 2);
    assert!(
        o.err.contains("decode") && o.err.contains("import"),
        "{}",
        o.err
    );
}
