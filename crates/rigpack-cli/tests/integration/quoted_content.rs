//! No error of a file parser quotes the content of the file (SPEC R20.10). Each test plants a marker in the bad
//! place of a file and searches the refusal, on the error and the output streams, for it. The file parsers and the
//! import of a radio document are covered: an import refusal names the key path with the list entry and the reason.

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

/// The lossless document of a `toyclone` image with one value changed by `edit`, written to `name` in `d`.
fn planted_document(d: &Dir, name: &str, edit: impl FnOnce(&mut serde_json::Value)) -> String {
    let src = crate::common::conformance("toyclone/files/image_a_basic.lossless.json");
    let mut doc: serde_json::Value = serde_json::from_slice(&fs::read(src).unwrap()).unwrap();
    edit(&mut doc);
    fs::write(d.0.join(name), doc.to_string()).unwrap();
    d.path(name)
}

#[test]
fn an_import_refusal_names_the_entry_and_the_reason_and_not_the_value() {
    let rig = Rig::none();
    let d = Dir::new("quoted-import");
    let secrets = d.path("secrets.json");
    fs::write(
        d.0.join("secrets.json"),
        r#"{"radio": "TC-1", "secrets": {"settings.lock_code": 1234}}"#,
    )
    .unwrap();
    type Edit = fn(&mut serde_json::Value);
    let cases: [(&str, Edit, &str, &str); 4] = [
        (
            "name.json",
            |v| v["channels"][3]["name"] = format!("{MARK}{MARK}").into(),
            "channels[3]",
            "longer than the field",
        ),
        (
            "mode.json",
            |v| v["channels"][2]["mode"] = MARK.into(),
            "channels[2]",
            "not in enum",
        ),
        (
            "int.json",
            |v| v["settings"]["squelch"] = format!("{MARK}{MARK_DIGITS}").into(),
            "squelch",
            "expected an integer",
        ),
        (
            "big.json",
            |v| v["settings"]["squelch"] = serde_json::Number::from(97_531_864_209_u64).into(),
            "squelch",
            "out of range",
        ),
    ];
    for (name, edit, place, reason) in cases {
        let file = planted_document(&d, name, edit);
        let out = d.path("never.bin");
        for json in [false, true] {
            let mut args = vec!["import", &file, "-o", &out, "--secrets", &secrets];
            if json {
                args.insert(1, "--json");
            }
            let all = refused(&rig, &args);
            assert!(all.contains(place), "{name}: {all}");
            assert!(all.contains(reason), "{name}: {all}");
            assert!(!all.contains("97531864209"), "{name}: {all}");
        }
        assert!(!d.has("never.bin"), "{name}: nothing is written");
    }
}

#[test]
fn an_import_with_a_secrets_document_shows_no_planted_secret() {
    let rig = Rig::none();
    let d = Dir::new("quoted-secrets");
    let never = d.path("never.bin");
    // the lock code of the document is redacted; the secrets document holds a planted value of the wrong kind
    for (i, planted) in [
        MARK.to_string(),
        MARK_DIGITS.to_string(),
        "97531864209".to_string(),
    ]
    .into_iter()
    .enumerate()
    {
        let secrets = d.path(&format!("secrets{i}.json"));
        fs::write(
            d.0.join(format!("secrets{i}.json")),
            format!(r#"{{"radio": "TC-1", "secrets": {{"settings.lock_code": "{planted}"}}}}"#),
        )
        .unwrap();
        let file = planted_document(&d, "plain.json", |_| {});
        for json in [false, true] {
            let mut args = vec!["import", &file, "-o", &never, "--secrets", &secrets];
            if json {
                args.insert(1, "--json");
            }
            let o = rig.run(&args);
            let all = format!("{}{}", o.out, o.err);
            assert!(!all.contains(MARK) && !all.contains("97531864209"), "{all}");
        }
    }
    // a marker at a field that is not secret, filled with a planted secret
    let file = planted_document(&d, "marker.json", |v| {
        v["settings"]["squelch"] = serde_json::json!({"redacted": true});
    });
    let secrets = d.path("squelch.json");
    fs::write(
        d.0.join("squelch.json"),
        format!(r#"{{"radio": "TC-1", "secrets": {{"settings.squelch": "{MARK}", "settings.lock_code": 1234}}}}"#),
    )
    .unwrap();
    for json in [false, true] {
        let mut args = vec!["import", &file, "-o", &never, "--secrets", &secrets];
        if json {
            args.insert(1, "--json");
        }
        refused(&rig, &args);
    }
}
