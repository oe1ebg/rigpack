//! No error of a file parser quotes the content of the file (SPEC R20.8). Each test plants a marker in the bad
//! place of a file and searches the refusal, on the error and the output streams, for it.

use std::fs;

use crate::common::{Dir, Rig};

const MARK: &str = "ZQXMARK";
/// A digit string that no honest message holds.
const MARK_DIGITS: &str = "97531864209753186420975318642097531864209";

fn refused(rig: &Rig, args: &[&str]) -> String {
    let o = rig.run(args);
    assert_ne!(o.code, 0, "{args:?} must be refused: {}", o.out);
    let all = format!("{}{}", o.out, o.err);
    assert!(
        !all.contains(MARK) && !all.contains(MARK_DIGITS),
        "{args:?} quotes the file: {all}"
    );
    all
}

#[test]
fn a_binary_file_given_to_capture_export_is_not_quoted() {
    let rig = Rig::none();
    let d = Dir::new("quoted-binary");
    fs::write(
        d.0.join("blob.bin"),
        format!("{MARK}\u{1}\u{2}no line feed").as_bytes(),
    )
    .unwrap();
    let file = d.path("blob.bin");
    refused(
        &rig,
        &["capture", "export", "--out", &d.path("o.pcapng"), &file],
    );
    refused(&rig, &["capture", "decode", "--radio", "toyclone", &file]);
}

#[test]
fn a_capture_line_error_names_the_line_and_not_its_text() {
    let rig = Rig::none();
    let d = Dir::new("quoted-lines");
    for (name, text, line, fault) in [
        ("a.txt", format!("# c\n\n{MARK}\n"), 3, "no time"),
        ("b.txt", "# c\n\n12\n".to_string(), 3, "no event"),
        ("c.txt", format!("# c\n12 {MARK}\n"), 2, "unknown event"),
        ("d.txt", format!("# c\n\n\n12 send {MARK}\n"), 4, "bad hex"),
        ("e.txt", format!("12 control {{{MARK}\n"), 1, "bad control"),
    ] {
        fs::write(d.0.join(name), text.as_bytes()).unwrap();
        let e = refused(
            &rig,
            &[
                "capture",
                "export",
                "--out",
                &d.path("o.pcapng"),
                &d.path(name),
            ],
        );
        assert!(e.contains(&format!("capture line {line}: ")), "{name}: {e}");
        assert!(e.contains(fault) || fault == "bad hex", "{name}: {e}");
    }
}

#[test]
fn a_transcript_with_a_bad_version_or_a_big_control_is_not_quoted() {
    let rig = Rig::none();
    let d = Dir::new("quoted-transcript");
    let v = format!(r#"{{"schema_version": "{MARK}", "kind": "stream", "events": []}}"#);
    fs::write(d.0.join("v.json"), v).unwrap();
    let big = format!(
        r#"{{"schema_version": "0.1.0", "kind": "stream", "events": [{{"at": 0, "control": {{"kind": "timeout", "ms": {MARK_DIGITS}}}}}]}}"#
    );
    fs::write(d.0.join("big.json"), big).unwrap();
    for name in ["v.json", "big.json"] {
        let file = d.path(name);
        refused(
            &rig,
            &["capture", "export", "--out", &d.path("o.pcapng"), &file],
        );
        refused(&rig, &["capture", "decode", "--radio", "toyclone", &file]);
    }
    let e = refused(
        &rig,
        &[
            "capture",
            "export",
            "--out",
            &d.path("o2"),
            &d.path("v.json"),
        ],
    );
    assert!(e.contains("not x.y.z"), "{e}");
}

#[test]
fn a_yaml_document_error_names_the_line_and_not_the_text() {
    let rig = Rig::none();
    let d = Dir::new("quoted-yaml");
    for (name, text) in [
        ("big.yaml", format!("radio: x\nn: {MARK_DIGITS}\n")),
        ("dup.yaml", format!("radio: x\n{MARK}: 1\n{MARK}: 2\n")),
        ("inf.yaml", format!("radio: x\nn: 1e99999\n# {MARK}\n")),
        ("nopack.yaml", format!("radio: {MARK}\n")),
    ] {
        fs::write(d.0.join(name), text).unwrap();
        let file = d.path(name);
        refused(&rig, &["validate", &file]);
        refused(&rig, &["check", &file]);
    }
    let e = refused(&rig, &["validate", &d.path("dup.yaml")]);
    assert!(e.contains("duplicate key"), "{e}");
}
