//! Integration tier of the toyclone pack (SPEC R16, R22): the shared conformance fixtures in `conformance/toyclone/`
//! (made by `tools/make_fixtures.py`, from its own facts and not through this code) are replayed through the pack:
//! detection, documents, rebuild, the lossless round trip, secrets, check mutants, diff and normalisation.
//!
//! Run with `cargo test -p rigpack-pack-toyclone --features integration`.
#![cfg(feature = "integration")]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use rigpack_codec::diff::DiffOptions;
use rigpack_codec::format::walker::{b64z_decode, b64z_encode, hex};
use rigpack_codec::normalise;
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::{
    volatile_spans, ExportMode, ExportOptions, Format, ImportOptions, Kit, VolatileSpan,
};
use rigpack_pack_toyclone::{toyclone_spec, TcImage, TOYCLONE};

static KIT: Kit = Kit::new(&[&TOYCLONE]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

fn json_file(p: &Path) -> Value {
    serde_json::from_slice(&fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

/// (name, bytes file) of every fixture of a directory, by extension `tcimg` or `tcx`.
fn fixtures(dir: &str) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(root().join(dir))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("tcimg" | "tcx")
            )
        })
        .map(|p| (p.file_stem().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no fixtures in {dir}");
    v
}

fn sidecar(bytes_path: &Path, ext: &str) -> Value {
    json_file(&bytes_path.with_extension(ext))
}

/// A document with every `b64z` entry replaced by its decoded bytes: the zlib stream is not compared as text.
fn norm(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut out = serde_json::Map::new();
            for (k, x) in m {
                if k == "b64z" {
                    out.insert(
                        "decoded_hex".into(),
                        hex(&b64z_decode(x.as_str().unwrap()).unwrap()).into(),
                    );
                } else {
                    out.insert(k.clone(), norm(x));
                }
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(norm).collect()),
        other => other.clone(),
    }
}

/// The first path where two documents differ, for a readable failure.
fn first_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                let p = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(l), Some(r)) => {
                        if let Some(d) = first_diff(l, r, &p) {
                            return Some(d);
                        }
                    }
                    (l, r) => return Some(format!("{p}: {l:?} against {r:?}")),
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (l, r))| first_diff(l, r, &format!("{path}[{i}]"))),
        _ if a == b => None,
        _ => Some(format!("{path}: {a} against {b}")),
    }
}

fn assert_same(got: &Value, want: &Value, what: &str) {
    if let Some(d) = first_diff(got, want, "") {
        panic!("{what}: {d}");
    }
}

fn export(p: &rigpack_codec::Parsed, mode: ExportMode) -> Value {
    p.export(ExportOptions {
        mode,
        ..ExportOptions::default()
    })
    .unwrap()
}

fn rows(r: &rigpack_codec::Report) -> Vec<(String, String, String, Option<usize>, String)> {
    r.findings
        .iter()
        .map(|f| {
            (
                f.code.clone(),
                format!("{:?}", f.severity).to_lowercase(),
                f.rule.clone(),
                f.offset,
                f.region.clone(),
            )
        })
        .collect()
}

fn expected_rows(v: &Value) -> Vec<(String, String, String, Option<usize>, String)> {
    v["findings"]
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

fn import_with(doc: &Value, secrets: SecretsSource) -> rigpack_codec::Result<Vec<u8>> {
    KIT.import(
        doc,
        &ImportOptions {
            secrets,
            ..ImportOptions::default()
        },
    )
}

#[test]
fn the_kit_accepts_the_pack() {
    KIT.validate().unwrap();
}

#[test]
fn every_fixture_is_detected_by_content() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let want = sidecar(&path, "detect.json");
        let (pack, format, d) = KIT.detect(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(pack.id(), want["pack"], "{name}");
        assert_eq!(format.key(), want["format"], "{name}");
        assert_eq!(d.layout, want["layout"], "{name}");
        assert_eq!(d.radio, want["radio"], "{name}");
        assert_eq!(d.size, want["size"].as_u64().unwrap() as usize, "{name}");
        assert_eq!(d.model.as_deref(), want["model"].as_str(), "{name}");
        assert_eq!(
            serde_json::to_value(d.model_status).unwrap(),
            want["model_status"],
            "{name}"
        );
        // by content, never by file name: the bytes under another name are the same file
        assert_eq!(
            KIT.parse(&bytes).unwrap().detected().format,
            want["format"],
            "{name}"
        );
    }
}

#[test]
fn documents_match_and_the_rebuild_is_byte_identical() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        assert_same(
            &norm(&export(&parsed, ExportMode::Plain)),
            &norm(&sidecar(&path, "plain.json")),
            &format!("{name}: plain document"),
        );
        assert_same(
            &norm(&export(&parsed, ExportMode::Lossless)),
            &norm(&sidecar(&path, "lossless.json")),
            &format!("{name}: lossless document"),
        );
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{name}: parse -> build");
        assert_eq!(
            parsed.secrets_document().unwrap(),
            sidecar(&path, "secrets.json"),
            "{name}: secrets document"
        );
    }
}

#[test]
fn the_lossless_export_imports_back_to_the_same_bytes() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let doc = export(&parsed, ExportMode::Lossless);
        let secrets = sidecar(&path, "secrets.json");
        // case 1: the secrets document of the lossless export
        assert_eq!(
            import_with(&doc, SecretsSource::Document(secrets)).unwrap(),
            bytes,
            "{name}"
        );
        // case 2: the secrets of an original file
        assert_eq!(
            import_with(&doc, SecretsSource::Original(parsed.secrets())).unwrap(),
            bytes,
            "{name}"
        );
        // the same through the JSON text (what a file on disk would hold)
        let text = serde_json::to_string(&doc).unwrap();
        let back: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(
            import_with(&back, SecretsSource::Original(parsed.secrets())).unwrap(),
            bytes,
            "{name}: through text"
        );
    }
}

#[test]
fn an_import_without_secrets_is_refused_and_names_no_value() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let doc = export(&parsed, ExportMode::Lossless);
        // case 3: nowhere to take the secrets from
        let e = import_with(&doc, SecretsSource::Refuse)
            .unwrap_err()
            .to_string();
        assert!(e.contains("redacted"), "{name}: {e}");
        let secrets = sidecar(&path, "secrets.json");
        let value = secrets["secrets"]["settings.lock_code"].to_string();
        let doc_text = serde_json::to_string(&doc).unwrap();
        assert!(doc_text.contains("\"redacted\":true"), "{name}");
        assert!(
            !doc_text.contains("lock_code\":")
                || doc_text.contains("lock_code\":{\"redacted\":true}"),
            "{name}"
        );
        if value.len() >= 4 {
            // a four-digit secret: not in the plain document, an error, a finding or the debug text of the secrets
            let plain = serde_json::to_string(&export(&parsed, ExportMode::Plain)).unwrap();
            let lock_free = plain.replace(&format!("\"serial\":{value}"), "");
            assert!(
                !lock_free.contains(&value),
                "{name}: the secret is in the plain document"
            );
            assert!(!e.contains(&value), "{name}");
            assert!(
                !format!("{:?}", parsed.secrets()).contains(&value),
                "{name}"
            );
            let report = KIT.check(&bytes).unwrap();
            assert!(!format!("{:?}", report.findings).contains(&value), "{name}");
        }
        // a secrets document of another file does not fill the markers of this one
        let wrong = json!({"radio": "TC-1", "secrets": {"settings.other": 1}});
        assert!(
            import_with(&doc, SecretsSource::Document(wrong)).is_err(),
            "{name}"
        );
    }
}

#[test]
fn a_plain_document_imports_to_a_file_with_the_same_content() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let plain = export(&parsed, ExportMode::Plain);
        let rebuilt = import_with(&plain, SecretsSource::Original(parsed.secrets())).unwrap();
        let again = KIT
            .parse(&rebuilt)
            .unwrap_or_else(|e| panic!("{name}: {e}: {:02x?}", &rebuilt[..24]));
        let (mut a, mut b) = (plain, export(&again, ExportMode::Plain));
        for d in [&mut a, &mut b] {
            d.as_object_mut().unwrap().remove("source");
        }
        assert_same(&a, &b, name.as_str());
    }
}

#[test]
fn check_reports_exactly_the_expected_findings_on_every_fixture_and_mutant() {
    for dir in ["files", "check"] {
        for (name, path) in fixtures(dir) {
            let bytes = fs::read(&path).unwrap();
            let want = sidecar(&path, "findings.json");
            let report = KIT
                .check(&bytes)
                .unwrap_or_else(|e| panic!("{dir}/{name}: {e}"));
            assert_eq!(rows(&report), expected_rows(&want), "{dir}/{name}");
            assert_eq!(want["case"], name.as_str());
            if dir == "check" {
                // the mutant is made from a fixture, and that fixture is clean
                let base = want["base"].as_str().unwrap();
                let clean = sidecar(
                    &root().join("files").join(format!("{base}.x")),
                    "findings.json",
                );
                let clean_rows = expected_rows(&clean);
                assert!(
                    clean_rows.iter().all(|r| r.1 == "warning"),
                    "{name}: base {base}"
                );
            }
        }
    }
}

fn assert_schema(schema: &str, v: &Value, what: &str) {
    rigpack_spec::schema::validate(schema, v, what).unwrap_or_else(|e| panic!("{e}"));
}

fn assert_report(report: &rigpack_codec::Report, what: &str) {
    let v = serde_json::to_value(report).unwrap();
    assert_schema("check_report.schema.json", &v, what);
    let no_error = report
        .findings
        .iter()
        .all(|f| f.severity != rigpack_codec::Severity::Error);
    assert_eq!(v["ok"], no_error, "{what}");
    assert_eq!(report.ok(), report.errors() == 0, "{what}");
}

/// REQ-6 (R16, R2, R6): integration tier over every fixture and mutant; `ok` equals "no error finding".
#[test]
fn detect_results_and_check_reports_follow_the_kit_result_schemas() {
    let mut count = 0;
    for dir in ["files", "check"] {
        for (name, path) in fixtures(dir) {
            let bytes = fs::read(&path).unwrap();
            if dir == "files" {
                let (_, _, d) = KIT.detect(&bytes).unwrap();
                let v = serde_json::to_value(&d).unwrap();
                assert_schema("detect.schema.json", &v, &format!("{name}: detect"));
            }
            assert_report(&KIT.check(&bytes).unwrap(), &format!("{dir}/{name}"));
            count += 1;
        }
    }
    assert!(count > 0);
    let mut docs = 0;
    for entry in fs::read_dir(root().join("files")).unwrap() {
        let path = entry.unwrap().path();
        if !path.to_string_lossy().ends_with(".plain.json") {
            continue;
        }
        let report = KIT.check(&fs::read(&path).unwrap()).unwrap();
        assert!(report.format.is_none(), "{}", path.display());
        assert_report(&report, &path.display().to_string());
        docs += 1;
    }
    assert!(docs > 0);
}

#[test]
fn a_check_of_a_clean_fixture_has_no_round_trip_finding_and_no_notes() {
    for (name, path) in fixtures("files") {
        let report = KIT.check(&fs::read(&path).unwrap()).unwrap();
        assert!(report.notes.is_empty(), "{name}: {:?}", report.notes);
        assert!(
            report.findings.iter().all(|f| f.code != "round-trip"),
            "{name}"
        );
    }
}

#[test]
fn a_diff_of_two_fixtures_with_one_edit_lists_exactly_that_edit() {
    let a = KIT
        .parse(&fs::read(root().join("files/image_a_basic.tcimg")).unwrap())
        .unwrap();
    let b = KIT
        .parse(&fs::read(root().join("files/image_a_edit.tcimg")).unwrap())
        .unwrap();
    let report = KIT.diff(&a, &b, &DiffOptions::default()).unwrap();
    assert_eq!(report.named.len(), 1, "{:?}", report.named);
    let d = &report.named[0];
    assert!(
        d.path.contains("channels") && d.path.ends_with(".name"),
        "{}",
        d.path
    );
    assert!(d.path.contains("index=2"), "{}", d.path);
    assert_eq!(d.old, Some(json!("Peak 1\u{b0}C")));
    assert_eq!(d.new, Some(json!("Peak 2\u{b0}C")));
    assert!(report.ranges.is_empty(), "{:?}", report.ranges);
    // the same file against itself: nothing
    assert!(!KIT.diff(&a, &a, &DiffOptions::default()).unwrap().differs());
    // files of two layouts are compared by document, and the bytes are not compared
    let c = KIT
        .parse(&fs::read(root().join("files/image_b_basic.tcimg")).unwrap())
        .unwrap();
    let across = KIT.diff(&a, &c, &DiffOptions::default()).unwrap();
    assert!(across.bytes_skipped.is_some());
}

#[test]
fn a_diff_works_through_a_container_and_its_embedded_image() {
    let c = KIT
        .parse(&fs::read(root().join("files/container_a.tcx")).unwrap())
        .unwrap();
    assert_eq!(KIT.views(&c).unwrap().len(), 2);
    assert!(!KIT.diff(&c, &c, &DiffOptions::default()).unwrap().differs());
}

#[test]
fn normalisation_cases_give_the_expected_values_and_notes() {
    let dir = root().join("normalisation");
    let mut n = 0;
    for e in fs::read_dir(dir).unwrap() {
        let case = json_file(&e.unwrap().path());
        let mut doc = case["document"].clone();
        let notes =
            normalise::apply_rule(toyclone_spec(), case["rule"].as_str().unwrap(), &mut doc)
                .unwrap();
        assert_eq!(doc, case["expected"], "{}", case["description"]);
        let want: Vec<String> = case["notes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(notes, want, "{}", case["description"]);
        n += 1;
    }
    assert!(n >= 4);
}

#[test]
fn empty_stale_and_non_ascii_slots_survive() {
    let bytes = fs::read(root().join("files/image_a_basic.tcimg")).unwrap();
    let parsed = KIT.parse(&bytes).unwrap();
    let doc = export(&parsed, ExportMode::Plain);
    let ch = &doc["channels"];
    // an empty slot shows the placeholder as null; a used slot has its name; the degree sign comes from the char map
    assert_eq!(ch[7]["name"], Value::Null);
    assert_eq!(ch[2]["name"], "Peak 1\u{b0}C");
    assert_eq!(ch[0]["name"], "Home");
    // a stale slot (used bit off, data kept) is in the document and in the rebuilt bytes
    assert_eq!(ch[20]["name"], "Old one");
    assert!(!doc["slots"]["used"]
        .as_array()
        .unwrap()
        .contains(&json!(20)));
    assert_eq!(KIT.build(&parsed).unwrap(), bytes);
    // a counted list with a stale tail, and the code that stays secret
    assert_eq!(doc["settings"]["scan_list"], json!([0, 1, 40]));
    assert_eq!(doc["settings"]["scan_list_tail_hex"], "1100000000");
    assert_eq!(doc["settings"]["lock_code"], json!({"redacted": true}));
    // a raw enum code without a name stays a number
    assert_eq!(ch[9]["mode"], 7);
}

#[test]
fn layout_b_has_the_extra_fields() {
    let bytes = fs::read(root().join("files/image_b_basic.tcimg")).unwrap();
    let doc = export(&KIT.parse(&bytes).unwrap(), ExportMode::Plain);
    assert_eq!(doc["layout"], "b");
    assert_eq!(doc["channels"][0]["dtmf"], "*123#");
    assert_eq!(doc["channels"][0]["label"], "T\u{fc}r1");
    assert_eq!(doc["channels"][1]["dtmf"], "0123456789#*");
    assert_eq!(doc["channels"][3]["dtmf"], "");
}

#[test]
fn the_blob_of_the_container_is_b64z_and_any_valid_stream_imports() {
    let bytes = fs::read(root().join("files/container_a.tcx")).unwrap();
    let parsed = KIT.parse(&bytes).unwrap();
    let mut doc = export(&parsed, ExportMode::Lossless);
    let entry = doc["unknown_hex"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|e| e["name"] == "blob")
        .unwrap();
    let raw = b64z_decode(entry["b64z"].as_str().unwrap()).unwrap();
    assert_eq!(raw.len(), 192);
    // the encoder of the kit makes a different stream than the fixture's stored blocks; the bytes are the same
    entry["b64z"] = b64z_encode(&raw).into();
    let secrets = SecretsSource::Original(parsed.secrets());
    assert_eq!(import_with(&doc, secrets).unwrap(), bytes);
}

#[test]
fn a_container_checksum_is_recomputed_on_build() {
    let bytes = fs::read(root().join("check/bad_checksum.tcx")).unwrap();
    let parsed = KIT.parse(&bytes).unwrap();
    let rebuilt = KIT.build(&parsed).unwrap();
    let good = fs::read(root().join("files/container_a.tcx")).unwrap();
    assert_eq!(rebuilt, good);
}

#[test]
fn the_manifest_lists_every_file_with_its_hash() {
    let manifest = json_file(&root().join("../MANIFEST.json"));
    let files = manifest["files"].as_object().unwrap();
    let mut seen = 0;
    for (rel, row) in files.iter().filter(|(k, _)| k.starts_with("toyclone/")) {
        let data = fs::read(root().join("..").join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let sha: String = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(row["sha256"], sha.as_str(), "{rel}");
        assert_eq!(row["size"], data.len(), "{rel}");
        seen += 1;
    }
    let mut on_disk = 0;
    for dir in ["files", "check", "normalisation", "proto", "gate"] {
        on_disk += fs::read_dir(root().join(dir)).unwrap().count();
    }
    // the driver transcripts: one directory per scenario
    for scenario in fs::read_dir(root().join("driver")).unwrap() {
        on_disk += fs::read_dir(scenario.unwrap().path()).unwrap().count();
    }
    assert_eq!(
        seen, on_disk,
        "every file under conformance/toyclone is in the manifest"
    );
}

#[test]
fn volatile_bytes_are_listed_and_never_touch_parse_build_or_check() {
    let path = root().join("files").join("image_a_basic.tcimg");
    let bytes = fs::read(&path).unwrap();
    let regions = TcImage.regions(toyclone_spec(), &bytes).unwrap();
    let spans = volatile_spans(&regions);
    assert_eq!(
        spans,
        [VolatileSpan {
            region: "tc_image.spare".into(),
            name: "idle_counter".into(),
            offset: 1718,
            size: 4,
        }]
    );
    let before = rows(&KIT.check(&bytes).unwrap());
    let mut changed = bytes.clone();
    for b in &mut changed[1718..1722] {
        *b = b.wrapping_add(0x5b) ^ 0xa5;
    }
    assert_ne!(changed, bytes);
    let parsed = KIT.parse(&changed).unwrap();
    assert_eq!(KIT.build(&parsed).unwrap(), changed, "parse -> build");
    assert_eq!(rows(&KIT.check(&changed).unwrap()), before);
    // layout b has no volatile range
    let b = fs::read(root().join("files").join("image_b_basic.tcimg")).unwrap();
    assert!(volatile_spans(&TcImage.regions(toyclone_spec(), &b).unwrap()).is_empty());
}

/// Every frame of the recorded protocol sequences (`conformance/toyclone/proto/`, made by `tools/make_fixtures.py`)
/// passes the toyclone gate (built by the kit's `pack_gate`) on the path of its machine and names the entry of its
/// kind (SPEC R9, ADR 0012).
#[test]
fn every_recorded_frame_is_admitted_on_the_path_of_its_machine() {
    use rigpack_io::pack_gate;
    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_proto::{GatePath, Identity};

    // the kit's gate of a TC-1 run: the pack's session (target TC1A, the `image_length` bound of the block plan)
    let identity = Identity {
        model: "TC1A".to_string(),
        firmware: "1.00".to_string(),
        size: 1734,
    };
    let mut n = 0;
    for entry in fs::read_dir(root().join("proto")).unwrap() {
        let p = entry.unwrap().path();
        let seq = json_file(&p);
        let path = match seq["machine"].as_str().unwrap() {
            "clone_read" | "clone_read_rate" | "probe" | "live_get" => GatePath::Read,
            _ => GatePath::Write,
        };
        let g = pack_gate::<TcGate>(path, &identity).unwrap();
        for ev in seq["events"].as_array().unwrap() {
            let Some(hex) = ev.get("send").and_then(Value::as_str) else {
                continue;
            };
            let frame: Vec<u8> = (0..hex.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
                .collect();
            let want = match frame.as_slice() {
                b"TC?\r\n" => "rd_ident",
                b"TCRATE 25000\r\n" => "rd_rate_change",
                b"TCEND\r\n" => "wr_end",
                [0x52, ..] => "rd_block",
                [0x57, ..] => "wr_block",
                [.., b'?', b'\r'] => "rd_live_get",
                [b'V', ..] => "wr_volume",
                [b'S', ..] => "wr_squelch",
                _ => "wr_backlight",
            };
            let got = g
                .check(&frame)
                .unwrap_or_else(|r| panic!("{}: {hex}: {r}", p.display()));
            assert_eq!(
                (got.entry(), got.path()),
                (want, path),
                "{}: {hex}",
                p.display()
            );
            n += 1;
        }
    }
    assert!(n > 20, "{n} recorded frames");
}

mod fake_radio {
    //! The fake radio against the recorded driver scenarios of `conformance/toyclone/driver/` (made by
    //! `tools/make_fixtures.py` from its own facts): it answers every recorded send with exactly the recorded bytes.

    use std::collections::BTreeMap;
    use std::fs;

    use rigpack_pack_toyclone::driver::identity;
    use rigpack_pack_toyclone::fake_radio::{DropAt, FakeRadio};

    use super::{json_file, root};

    fn unhex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    fn file(name: &str) -> Vec<u8> {
        fs::read(root().join("files").join(name)).unwrap()
    }

    /// The radio of each scenario, as the generator describes it.
    fn radio(scenario: &str) -> FakeRadio {
        let basic = FakeRadio::new(file("image_a_basic.tcimg"));
        match scenario {
            "model_mismatch" => basic.with_model("TC1B"),
            "firmware_mismatch" => basic.with_firmware("1.00"),
            "size_mismatch" => FakeRadio::new(file("image_b_basic.tcimg")),
            "disconnect_during_write" => basic.drop_at(DropAt::WriteFrame(2), None),
            "reconnect_then_read_back" => basic.drop_at(DropAt::AfterWrite, Some(3)),
            "read_back_mismatch" => basic.corrupt_after_write(300),
            "volatile_difference" => basic.alter_volatile_after_write(),
            "rate_search_found" => basic.with_line_rate(12500),
            "rate_search_none" => basic.with_line_rate(9600),
            "rate_change" => basic.with_line_rate(19200),
            _ => basic,
        }
    }

    #[test]
    fn the_identity_of_every_image_fixture() {
        let want = [
            ("image_a_basic.tcimg", "TC1A", "1.01", 1734),
            ("image_a_edit.tcimg", "TC1A", "1.01", 1734),
            ("image_a_empty.tcimg", "TC1A", "1.00", 1734),
            ("image_b_basic.tcimg", "TC1B", "1.10", 3334),
            ("image_b_unverified.tcimg", "TC1C", "1.10", 3334),
        ];
        for (name, model, firmware, size) in want {
            let id = identity(&file(name)).unwrap();
            assert_eq!(
                (id.model.as_str(), id.firmware.as_str(), id.size),
                (model, firmware, size),
                "{name}"
            );
        }
        let unknown = fs::read(root().join("check/unknown_model.tcimg")).unwrap();
        assert_eq!(identity(&unknown), None);
    }

    /// The recorded backup session of the rate change: (control rate or send hex, in order).
    fn rate_change_backup() -> Vec<(Option<u32>, Option<Vec<u8>>)> {
        let doc = json_file(&root().join("driver/rate_change/01-backup.json"));
        doc["events"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    e["control"]["rate"].as_u64().map(|r| r as u32),
                    e["send"].as_str().map(unhex),
                )
            })
            .filter(|(c, s)| c.is_some() || s.is_some())
            .collect()
    }

    #[test]
    fn the_rate_change_injections_against_the_recorded_backup_session() {
        let base = file("image_a_basic.tcimg");
        for (radio, after_change) in [
            // acknowledged without a switch: the radio no longer hears the line at the new rate
            (
                FakeRadio::new(base.clone())
                    .with_line_rate(19200)
                    .ack_without_switch(),
                "silent",
            ),
            // gone right after the acknowledgement
            (
                FakeRadio::new(base.clone())
                    .with_line_rate(19200)
                    .drop_at(DropAt::RateChange(1), None),
                "gone",
            ),
            // the radio as recorded
            (
                FakeRadio::new(base.clone()).with_line_rate(19200),
                "answers",
            ),
        ] {
            let mut radio = radio;
            assert!(radio.reopen());
            let mut changed = false;
            for (control, send) in rate_change_backup() {
                if let Some(rate) = control {
                    radio.set_line_rate(rate);
                    continue;
                }
                let frame = send.unwrap();
                let got = radio.answer(&frame);
                if !changed {
                    assert!(got.is_some(), "{after_change}: before the change");
                    changed = frame.starts_with(b"TCRATE");
                    continue;
                }
                match after_change {
                    "answers" => assert!(got.is_some()),
                    "silent" => assert!(got.is_none() && radio.connected()),
                    _ => assert!(got.is_none() && !radio.connected()),
                }
            }
            assert!(changed);
        }
        // a reopen puts the switched radio back to its base rate
        let mut radio = FakeRadio::new(base).with_line_rate(19200);
        radio.set_line_rate(19200);
        assert!(radio.answer(b"TCRATE 25000\r\n").is_some());
        assert_eq!(radio.line_rate(), Some(25000));
        assert!(radio.reopen());
        assert_eq!(radio.line_rate(), Some(19200));
    }

    #[test]
    fn the_fake_radio_answers_every_recorded_driver_session() {
        let mut all: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let manifest = json_file(&root().join("../MANIFEST.json"));
        for key in manifest["files"].as_object().unwrap().keys() {
            if let Some(rest) = key.strip_prefix("toyclone/driver/") {
                let (s, f) = rest.split_once('/').unwrap();
                all.entry(s.to_string()).or_default().push(f.to_string());
            }
        }
        assert_eq!(all.len(), 11);
        for (scenario, mut files) in all {
            files.sort();
            let mut radio = radio(&scenario);
            for f in files {
                let doc = json_file(&root().join("driver").join(&scenario).join(&f));
                let events = doc["events"].as_array().unwrap();
                let gone = events
                    .first()
                    .is_some_and(|e| e.get("disconnect").is_some());
                assert_eq!(radio.reopen(), !gone, "{scenario}/{f}");
                if gone {
                    continue;
                }
                // the line settings of the transcript reach the radio in order, as a bench reports them
                let line = |radio: &mut FakeRadio, e: &serde_json::Value| {
                    if let Some(rate) = e["control"]["rate"].as_u64() {
                        radio.set_line_rate(rate as u32);
                    }
                };
                let mut i = 0;
                while i < events.len() {
                    let Some(send) = events[i]["send"].as_str() else {
                        line(&mut radio, &events[i]);
                        i += 1;
                        continue;
                    };
                    let got = radio.answer(&unhex(send));
                    let mut want = Vec::new();
                    let mut dropped = false;
                    i += 1;
                    while i < events.len() && events[i].get("send").is_none() {
                        if let Some(r) = events[i]["recv"].as_str() {
                            want.extend(unhex(r));
                        }
                        dropped |= events[i].get("disconnect").is_some();
                        line(&mut radio, &events[i]);
                        i += 1;
                    }
                    let what = format!("{scenario}/{f}: send {send}");
                    if dropped {
                        assert_eq!(got, None, "{what}");
                        assert!(!radio.connected(), "{what}");
                    } else if want.is_empty() {
                        assert_eq!(
                            got, None,
                            "{what}: a probe at a rate the radio does not hear"
                        );
                    } else {
                        assert_eq!(got, Some(want), "{what}");
                    }
                }
            }
        }
    }
}
