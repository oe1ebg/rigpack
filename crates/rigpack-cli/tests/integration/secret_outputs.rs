//! R20.6 through the kit CLI: the secret values of the `toyclone` secret fixtures appear in no output of the plain
//! export, the lossless export, the check, a read with the wire log on and a dry-run write. Three outputs hold a secret
//! by design and are left out of the search: the read image, the backup image and the secrets document. The radio is the
//! fake radio of the kit CLI harness (the test product binary has no option that selects a fake, R7.8).

use std::fs;

use serde_json::Value;

use crate::common::{conformance, files, s, scenario, transcripts, Dir, Rig};

/// Every output of the runs below: a name for the message and the bytes.
type Outputs = Vec<(String, Vec<u8>)>;

/// The names of the outputs that hold `value` as text.
fn leaks(outputs: &Outputs, value: &str) -> Vec<String> {
    outputs
        .iter()
        .filter(|(_, b)| !value.is_empty() && b.windows(value.len()).any(|w| w == value.as_bytes()))
        .map(|(n, _)| n.clone())
        .collect()
}

/// The secret values of a fixture, as the secrets document writes them. A value of fewer than four characters is too
/// short to search for: it would match digits that are not secret.
fn secret_values(path: &std::path::Path) -> Vec<String> {
    let doc: Value =
        serde_json::from_slice(&fs::read(path.with_extension("secrets.json")).unwrap()).unwrap();
    doc["secrets"]
        .as_object()
        .unwrap()
        .values()
        .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
        .filter(|t| t.len() >= 4)
        .collect()
}

fn add(out: &mut Outputs, name: &str, o: &crate::common::Out) {
    out.push((format!("{name} stdout"), o.out.clone().into_bytes()));
    out.push((format!("{name} stderr"), o.err.clone().into_bytes()));
}

#[test]
fn the_search_helper_finds_a_value_in_a_leaking_output() {
    let outputs: Outputs = vec![
        ("clean".into(), b"redacted".to_vec()),
        ("leaky".into(), b"settings lock 4242 here".to_vec()),
    ];
    assert_eq!(leaks(&outputs, "4242"), ["leaky"]);
    assert!(leaks(&outputs, "9999").is_empty());
}

#[test]
fn no_output_of_the_file_commands_holds_a_secret_value() {
    let mut checked = 0;
    for (name, path) in files("toyclone", &["tcimg", "tcx", "tcb", "tcn"]) {
        let values = secret_values(&path);
        if values.is_empty() {
            continue;
        }
        let p = s(&path);
        let d = Dir::new(&format!("secret-out-{name}"));
        let mut out: Outputs = Vec::new();
        let plain = crate::common::cli(&["export", &p]);
        assert_eq!(plain.code, 0, "{name}: {}", plain.err);
        add(&mut out, "export", &plain);
        // the lossless export: the secrets document is written to a file and left out of the search
        let lossless = crate::common::cli(&[
            "export",
            &p,
            "--lossless",
            "--secrets",
            &d.path("secrets.json"),
        ]);
        assert_eq!(lossless.code, 0, "{name}: {}", lossless.err);
        add(&mut out, "export lossless", &lossless);
        let bare = crate::common::cli(&["export", &p, "--lossless"]);
        add(&mut out, "export lossless without secrets", &bare);
        let yaml = crate::common::cli(&["export", &p, "--lossless", "--format", "yaml"]);
        add(&mut out, "export lossless yaml", &yaml);
        let doc_file = crate::common::cli(&["export", &p, "-o", &d.path("doc.json")]);
        add(&mut out, "export -o", &doc_file);
        out.push(("written document".into(), d.get("doc.json")));
        for json in [false, true] {
            let mut args = vec!["check", &p];
            if json {
                args.push("--json");
            }
            let o = crate::common::cli(&args);
            add(&mut out, "check", &o);
        }
        let err = crate::common::cli(&["import", &p, "-o", &d.path("never.bin")]);
        add(&mut out, "import of a file", &err);
        for v in &values {
            assert!(
                leaks(&out, v).is_empty(),
                "{name}: {v} is in {:?}",
                leaks(&out, v)
            );
        }
        // the secrets document holds the value, so the search would fail there by design
        let secrets = String::from_utf8(d.get("secrets.json")).unwrap();
        assert!(
            values.iter().all(|v| secrets.contains(v.as_str())),
            "{name}"
        );
        checked += 1;
    }
    assert!(checked >= 5, "{checked} fixtures with a searchable secret");
}

#[test]
fn no_output_of_a_read_with_the_wire_log_or_a_dry_run_write_holds_the_lock_code() {
    let image = conformance("toyclone/files/image_a_basic.tcimg");
    let values = secret_values(&image);
    assert_eq!(values, ["1234"]);
    // a read of the fake radio, with the wire log on
    let rig = Rig::new(transcripts("toyclone", "success")[..1].to_vec(), vec![]);
    let d = Dir::new("secret-out-read");
    fs::create_dir(d.0.join("bk")).unwrap();
    let o = rig.run(&[
        "read",
        "--json",
        "--port",
        "/dev/fake",
        "--radio",
        "toyclone",
        "--model",
        "TC1A",
        "-o",
        &d.path("img"),
        "--backup-dir",
        &d.path("bk"),
        "--wire-log",
        &d.path("wire.pcapng"),
    ]);
    assert_eq!(o.code, 0, "{}", o.err);
    // the image of the read and the backup image hold the value by design (as bytes): left out
    let mut out: Outputs = Vec::new();
    add(&mut out, "read", &o);
    out.push(("wire log".into(), d.get("wire.pcapng")));
    // a dry-run write of the same image, in both output forms
    let doc = &scenario("toyclone", "success")[0].0;
    let img = conformance(doc["driver"]["image"].as_str().unwrap());
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    for json in [false, true] {
        let mut args = vec![
            "write",
            &*Box::leak(s(&img).into_boxed_str()),
            "--radio",
            "toyclone",
        ];
        if json {
            args.push("--json");
        }
        let w = rig.run(&args);
        assert_eq!(w.code, 0, "{}", w.err);
        add(&mut out, "write", &w);
    }
    for v in &values {
        assert!(leaks(&out, v).is_empty(), "{v} is in {:?}", leaks(&out, v));
    }
}
