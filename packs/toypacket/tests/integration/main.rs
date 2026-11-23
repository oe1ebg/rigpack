//! Integration tier of the toypacket pack (SPEC R16, R22): the shared conformance fixtures in
//! `conformance/toypacket/` (made by `tools/make_fixtures.py` from its own facts, not through this code) are
//! replayed through the pack: detection, documents, rebuild, the lossless round trip, secrets, check mutants, diff.
//! Detection is also run with both synthetic packs in one kit: every fixture is one format of one pack.
//!
//! The radio side (module `radio`) replays the recorded packet sequences of `conformance/toypacket/proto/` through the
//! kit's one session loop (`rigpack_io::run_session`) over rigpack-io's packet fake, and the gate corpus of
//! `conformance/toypacket/gate/`.
//!
//! Run with `cargo test -p rigpack-pack-toypacket --features integration`.
#![cfg(feature = "integration")]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use rigpack_codec::diff::DiffOptions;
use rigpack_codec::dump;
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::yaml;
use rigpack_codec::{ExportMode, ExportOptions, Format, ImportOptions, Kit};
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::{image, seal, tp_spec, TpImage, TOYPACKET};

mod radio;

static KIT: Kit = Kit::new(&[&TOYPACKET]);
static BOTH: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

fn conformance() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance")
}

fn root() -> PathBuf {
    conformance().join("toypacket")
}

fn json_file(p: &Path) -> Value {
    serde_json::from_slice(&fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()))).unwrap()
}

/// (name, file) of every fixture of a directory of a pack, by extension.
fn fixtures_in(dir: &Path, exts: &[&str]) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| exts.contains(&p.extension().and_then(|e| e.to_str()).unwrap_or_default()))
        .map(|p| (p.file_stem().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no fixtures in {}", dir.display());
    v
}

fn fixtures(dir: &str) -> Vec<(String, PathBuf)> {
    fixtures_in(&root().join(dir), &["tpimg", "tpc"])
}

fn sidecar(bytes_path: &Path, ext: &str) -> Value {
    json_file(&bytes_path.with_extension(ext))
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

type Row = (String, String, String, Option<usize>, String);

fn rows(r: &rigpack_codec::Report) -> Vec<Row> {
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

fn expected_rows(v: &Value) -> Vec<Row> {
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
    BOTH.validate().unwrap();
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
        assert_eq!(
            KIT.parse(&bytes).unwrap().detected().format,
            want["format"],
            "{name}"
        );
    }
}

/// With both synthetic packs in one kit, every fixture of both is one format of one pack (and a mutant is never
/// claimed by two formats).
#[test]
fn detection_with_both_packs_finds_exactly_one_hit_for_every_fixture() {
    let formats = |bytes: &[u8]| -> Vec<(String, String)> {
        let mut hits = Vec::new();
        for p in BOTH.packs() {
            for f in p.formats() {
                if f.detect(bytes).is_some() {
                    hits.push((p.id().to_owned(), f.key().to_owned()));
                }
            }
        }
        hits
    };
    let mut n = 0;
    for (pack, dir, exts) in [
        ("toypacket", "files", &["tpimg", "tpc"][..]),
        ("toyclone", "files", &["tcimg", "tcx"][..]),
    ] {
        for (name, path) in fixtures_in(&conformance().join(pack).join(dir), exts) {
            let bytes = fs::read(&path).unwrap();
            let hits = formats(&bytes);
            assert_eq!(hits.len(), 1, "{pack}/{name}: {hits:?}");
            assert_eq!(hits[0].0, pack, "{pack}/{name}");
            assert_eq!(BOTH.detect(&bytes).unwrap().2.pack, pack, "{pack}/{name}");
            n += 1;
        }
    }
    for (pack, exts) in [
        ("toypacket", &["tpimg", "tpc"][..]),
        ("toyclone", &["tcimg", "tcx"][..]),
    ] {
        for (name, path) in fixtures_in(&conformance().join(pack).join("check"), exts) {
            let bytes = fs::read(&path).unwrap();
            assert!(formats(&bytes).len() <= 1, "{pack}/check/{name}");
            let loose = BOTH
                .packs()
                .iter()
                .flat_map(|p| p.formats().iter().map(move |f| (p.id(), f)))
                .filter(|(_, f)| f.identify_loose(&bytes))
                .count();
            assert_eq!(
                loose, 1,
                "{pack}/check/{name}: identified by one format of one pack"
            );
            n += 1;
        }
    }
    assert!(n > 20, "{n} files");
}

#[test]
fn documents_match_and_the_rebuild_is_byte_identical() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        assert_same(
            &export(&parsed, ExportMode::Plain),
            &sidecar(&path, "plain.json"),
            &format!("{name}: plain document"),
        );
        assert_same(
            &export(&parsed, ExportMode::Lossless),
            &sidecar(&path, "lossless.json"),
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
        // case 1: the secrets document of the lossless export
        let secrets = sidecar(&path, "secrets.json");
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
        // through the JSON text, and through YAML (what a file on disk would hold)
        let back: Value = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        assert_eq!(
            import_with(&back, SecretsSource::Original(parsed.secrets())).unwrap(),
            bytes,
            "{name}: through text"
        );
        let from_yaml = yaml::document_from_yaml(&yaml::document_to_yaml(&doc)).unwrap();
        assert_eq!(
            import_with(&from_yaml, SecretsSource::Original(parsed.secrets())).unwrap(),
            bytes,
            "{name}: through YAML"
        );
    }
}

#[test]
fn an_import_without_secrets_is_refused_and_no_output_holds_the_pin() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let doc = export(&parsed, ExportMode::Lossless);
        // case 3: nowhere to take the secrets from
        let e = import_with(&doc, SecretsSource::Refuse)
            .unwrap_err()
            .to_string();
        assert!(e.contains("redacted"), "{name}: {e}");
        let pin = sidecar(&path, "secrets.json")["secrets"]["settings.pin"].to_string();
        // a secrets document of another file does not fill the markers of this one
        let wrong = json!({"radio": "TP-1", "secrets": {"settings.other": 1}});
        assert!(
            import_with(&doc, SecretsSource::Document(wrong)).is_err(),
            "{name}"
        );
        if pin.len() < 4 {
            continue; // too short to look for
        }
        let strip = |mut v: Value| {
            v.as_object_mut().unwrap().remove("source"); // a hash and a hex stream: digits that could hold a number
            if let Some(c) = v.get_mut("container").and_then(Value::as_object_mut) {
                c.remove("stream_hex");
            }
            v
        };
        let plain = export(&parsed, ExportMode::Plain);
        let texts = [
            serde_json::to_string(&strip(plain.clone())).unwrap(),
            serde_json::to_string(&strip(doc.clone())).unwrap(),
            yaml::document_to_yaml(&strip(doc.clone())),
            yaml::document_to_yaml(&strip(plain)),
            e,
            format!("{:?}", parsed.secrets()),
            format!("{:?}", KIT.check(&bytes).unwrap().findings),
        ];
        for (i, t) in texts.iter().enumerate() {
            assert!(!t.contains(&pin), "{name}: the pin is in output {i}");
        }
        assert!(texts[1].contains("\"redacted\":true"), "{name}");
        // the secrets document (and only it) holds the pin
        assert!(sidecar(&path, "secrets.json").to_string().contains(&pin));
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
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let (mut a, mut b) = (plain, export(&again, ExportMode::Plain));
        for d in [&mut a, &mut b] {
            d.as_object_mut().unwrap().remove("source");
        }
        assert_same(&a, &b, name.as_str());
    }
}

#[test]
fn check_reports_exactly_the_expected_findings_on_every_fixture_and_mutant() {
    let mut pack_specific = 0;
    for dir in ["files", "check"] {
        for (name, path) in fixtures(dir) {
            let bytes = fs::read(&path).unwrap();
            let want = sidecar(&path, "findings.json");
            let report = KIT
                .check(&bytes)
                .unwrap_or_else(|e| panic!("{dir}/{name}: {e}"));
            assert_eq!(rows(&report), expected_rows(&want), "{dir}/{name}");
            assert_eq!(want["case"], name.as_str());
            pack_specific += report
                .findings
                .iter()
                .filter(|f| f.code.starts_with("tp-"))
                .count();
            if dir == "check" {
                // the mutant is made from a fixture, and that fixture is clean
                let base = want["base"].as_str().unwrap();
                let clean = sidecar(
                    &root().join("files").join(format!("{base}.x")),
                    "findings.json",
                );
                assert!(
                    expected_rows(&clean).iter().all(|r| r.1 == "warning"),
                    "{name}: base {base}"
                );
                assert_ne!(
                    fs::read(&path).unwrap(),
                    fs::read(root().join("files").join(format!(
                        "{base}.{}",
                        path.extension().unwrap().to_str().unwrap()
                    )))
                    .unwrap(),
                    "{name}: a mutant differs from its base"
                );
            }
        }
    }
    assert!(
        pack_specific >= 4,
        "{pack_specific} findings with a pack-specific code"
    );
}

fn assert_schema(schema: &str, v: &Value, what: &str) {
    rigpack_spec::schema::validate(schema, v, what).unwrap_or_else(|e| panic!("{e}"));
}

#[test]
fn detect_results_and_check_reports_follow_the_kit_result_schemas() {
    for dir in ["files", "check"] {
        for (name, path) in fixtures(dir) {
            let bytes = fs::read(&path).unwrap();
            if dir == "files" {
                let (_, _, d) = KIT.detect(&bytes).unwrap();
                assert_schema(
                    "detect.schema.json",
                    &serde_json::to_value(&d).unwrap(),
                    &format!("{name}: detect"),
                );
            }
            let report = KIT.check(&bytes).unwrap();
            let v = serde_json::to_value(&report).unwrap();
            assert_schema("check_report.schema.json", &v, &format!("{dir}/{name}"));
            assert_eq!(v["ok"], report.errors() == 0, "{dir}/{name}");
        }
    }
    // a radio document is checked, too
    let mut docs = 0;
    for entry in fs::read_dir(root().join("files")).unwrap() {
        let path = entry.unwrap().path();
        if path.to_string_lossy().ends_with(".plain.json") {
            let report = KIT.check(&fs::read(&path).unwrap()).unwrap();
            assert!(report.format.is_none());
            docs += 1;
        }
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
        .parse(&fs::read(root().join("files/image_a_basic.tpimg")).unwrap())
        .unwrap();
    let b = KIT
        .parse(&fs::read(root().join("files/image_a_edit.tpimg")).unwrap())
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
    assert_eq!(d.old, Some(json!("T\u{fc}r1")));
    assert_eq!(d.new, Some(json!("T\u{fc}r2")));
    assert!(report.ranges.is_empty(), "{:?}", report.ranges);
    assert!(!KIT.diff(&a, &a, &DiffOptions::default()).unwrap().differs());
}

#[test]
fn files_with_other_record_sizes_diff_by_document() {
    let a = KIT
        .parse(&fs::read(root().join("files/image_a_basic.tpimg")).unwrap())
        .unwrap();
    let b = KIT
        .parse(&fs::read(root().join("files/image_b_wide.tpimg")).unwrap())
        .unwrap();
    let report = KIT.diff(&a, &b, &DiffOptions::default()).unwrap();
    assert!(report.differs());
}

#[test]
fn a_container_decompresses_to_its_image_and_a_diff_works_through_it() {
    for (container, image_name) in [
        ("container_a", "image_a_basic"),
        ("container_b", "image_b_wide"),
        ("container_noncanonical", "image_c_narrow"),
    ] {
        let c = fs::read(root().join(format!("files/{container}.tpc"))).unwrap();
        let image_bytes = fs::read(root().join(format!("files/{image_name}.tpimg"))).unwrap();
        let sealed = seal::unseal(tp_spec(), &c).unwrap();
        assert_eq!(sealed.image, image_bytes, "{container}");
        assert_eq!(
            sealed.canonical,
            container != "container_noncanonical",
            "{container}"
        );
        let parsed = KIT.parse(&c).unwrap();
        let views = KIT.views(&parsed).unwrap();
        assert_eq!(views.len(), 2, "{container}");
        // the dump of the embedded image uses the regions found at run time
        let keys = dump::region_keys(tp_spec(), &views);
        let want = image::regions(tp_spec(), &image_bytes).unwrap();
        for r in want {
            assert!(keys.contains(&r.key), "{container}: {}", r.key);
        }
        assert!(!KIT
            .diff(&parsed, &parsed, &DiffOptions::default())
            .unwrap()
            .differs());
    }
}

#[test]
fn a_container_keeps_a_non_canonical_stream_only_when_it_is_one() {
    let c = fs::read(root().join("files/container_noncanonical.tpc")).unwrap();
    let parsed = KIT.parse(&c).unwrap();
    let doc = export(&parsed, ExportMode::Lossless);
    let stream = doc["container"]["stream_hex"].as_str().unwrap().to_owned();
    let secrets = || SecretsSource::Original(parsed.secrets());
    assert_eq!(import_with(&doc, secrets()).unwrap(), c);
    // without the stream the container is rebuilt in the canonical encoding: other bytes, the same image
    let mut plain = doc.clone();
    plain["container"]
        .as_object_mut()
        .unwrap()
        .remove("stream_hex");
    let canonical = import_with(&plain, secrets()).unwrap();
    assert_ne!(canonical, c);
    assert_eq!(
        seal::unseal(tp_spec(), &canonical).unwrap().image,
        seal::unseal(tp_spec(), &c).unwrap().image
    );
    // a stream that does not decode to the image of the document is refused
    let mut wrong = doc;
    wrong["container"]["stream_hex"] = json!(stream.replacen("0", "1", 1) + "00");
    assert!(import_with(&wrong, secrets()).is_err());
    // canonical containers carry no stream in their lossless document
    let ok = KIT
        .parse(&fs::read(root().join("files/container_a.tpc")).unwrap())
        .unwrap();
    assert!(export(&ok, ExportMode::Lossless)["container"]
        .get("stream_hex")
        .is_none());
}

#[test]
fn a_damaged_container_is_a_parse_error_with_an_offset_and_a_region() {
    for name in ["bad_checksum", "bad_stream"] {
        let bytes = fs::read(root().join(format!("check/{name}.tpc"))).unwrap();
        let e = KIT.parse(&bytes).unwrap_err();
        let l = e.location().unwrap_or_else(|| panic!("{name}: {e}"));
        assert!(l.region.starts_with("tp_container"), "{name}: {e}");
    }
}

#[test]
fn run_time_records_keep_the_bytes_of_fields_that_do_not_fit() {
    let doc = |n: &str| {
        let bytes = fs::read(root().join(format!("files/{n}.tpimg"))).unwrap();
        export(&KIT.parse(&bytes).unwrap(), ExportMode::Lossless)
    };
    let narrow = doc("image_c_narrow");
    assert!(narrow["channels"][0].get("dwell_ms").is_none());
    assert_eq!(
        narrow["channels"][0]["unknown_hex"].as_str().unwrap().len(),
        30
    );
    assert!(narrow["zones"][0].get("depth").is_none());
    let wide = doc("image_b_wide");
    assert_eq!(wide["channels"][0]["dwell_ms"], 300);
    assert_eq!(wide["channels"][2]["mode"], 7);
    assert_eq!(wide["directory"][1]["record_size"], 20);
    assert_eq!(doc("image_a_basic")["directory"][0]["record_size"], 16);
}

#[test]
fn the_regions_of_every_image_fixture_tile_the_file() {
    for (name, path) in fixtures("files") {
        let bytes = fs::read(&path).unwrap();
        let image = match path.extension().and_then(|e| e.to_str()) {
            Some("tpc") => seal::unseal(tp_spec(), &bytes).unwrap().image,
            _ => bytes.clone(),
        };
        let mut at = 0;
        for r in TpImage.regions(tp_spec(), &image).unwrap() {
            assert_eq!(r.offset, at, "{name}: {}", r.key);
            at += r.size;
        }
        assert_eq!(at, image.len(), "{name}");
    }
}

#[test]
fn the_manifest_lists_every_file_with_its_hash() {
    let manifest = json_file(&conformance().join("MANIFEST.json"));
    let files = manifest["files"].as_object().unwrap();
    let mut seen = 0;
    for (rel, row) in files.iter().filter(|(k, _)| k.starts_with("toypacket/")) {
        let data = fs::read(conformance().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"));
        let sha: String = Sha256::digest(&data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(row["sha256"], sha.as_str(), "{rel}");
        assert_eq!(row["size"], data.len(), "{rel}");
        seen += 1;
    }
    fn count(dir: &std::path::Path) -> usize {
        fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .map(|p| if p.is_dir() { count(&p) } else { 1 })
            .sum()
    }
    let on_disk: usize = ["files", "check", "proto", "gate", "driver"]
        .iter()
        .map(|d| count(&root().join(d)))
        .sum();
    assert_eq!(
        seen, on_disk,
        "every file under conformance/toypacket is in the manifest"
    );
}
