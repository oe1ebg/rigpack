//! Integration tier of the toyclone pack (SPEC R16): the shared conformance fixtures in `conformance/toyclone/`
//! (made by `tools/make_fixtures.py`, from its own facts and not through this code) are replayed through the pack by
//! the shared runner of `rigpack-conformance` (detection, documents, rebuild, the lossless round trip through JSON
//! and YAML, secrets, check mutants, result schemas, normalisation, the manifest) and its gate-corpus replay. This
//! file keeps what only toyclone has: diffs with a known edit, layouts, the container, the secret scan, volatile
//! bytes, the recorded frames and the fake radio.
//!
//! Run with `cargo test -p rigpack-pack-toyclone --features integration`.
#![cfg(feature = "integration")]

mod apply;
mod convert;
mod unset;

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_codec::diff::DiffOptions;
use rigpack_codec::format::walker::{b64z_decode, b64z_encode};
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::{volatile_spans, ExportMode, Format, Kit, VolatileSpan};
use rigpack_conformance::{export, fixtures, import_with, json_file, rows, sidecar};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::{toyclone_spec, TcImage, TOYCLONE};

static KIT: Kit = Kit::new(&[&TOYCLONE]);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone")
}

/// The extensions of toyclone's byte files.
const EXTS: &[&str] = &["tcimg", "tcx", "tcb", "tcl", "tcn", "tcz"];

/// Every generic conformance check over `conformance/toyclone/`, through the shared runner.
/// ADR 0033 WP6 (capability F38): the plain and the lossless export of every fixture validates against the generated
/// document schema of its format, and every invalid case of `conformance/toyclone/schema/` is refused with exactly its
/// expected violations (path and keyword).
#[test]
fn every_fixture_export_validates_and_every_invalid_case_is_refused() {
    let s = rigpack_conformance::schema::run(&KIT, &root(), EXTS);
    assert!(s.exports >= 20, "{s:?}");
    assert!(s.cases >= 8, "{s:?}");
}

#[test]
fn the_shared_runner_passes_over_every_toyclone_fixture() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.edit_files >= 10, "{} edit files", s.edit_files);
    assert!(s.files >= 5 && s.mutants > 0 && s.documents > 0, "{s:?}");
    assert!(
        s.normalisation >= 4,
        "{} normalisation cases",
        s.normalisation
    );
    assert!(s.manifest > 100, "{} manifest entries", s.manifest);
}

/// WP1 (capability rows F30 and F36): the banner text of every banner fixture is the upper-case CRC-32 of the declared
/// range followed by the declared suffix (computed here with its own CRC), the half-step value is a multiple of 0.5
/// and the zero-special value is the declared text at raw 0 and raw x 10 otherwise. The fixtures together hold a
/// negative odd and a positive even half step, and the zero-special field at raw 0 and at a non-zero raw value.
#[test]
fn the_banner_crc_and_the_scaled_values_hold_over_the_banner_fixtures() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.files >= 5 && s.documents > 0 && s.mutants > 0, "{s:?}");
    let decl = &toyclone_spec().format("tc_banner").unwrap().checksums[0];
    assert_eq!((decl.kind.as_str(), decl.start), ("crc32", 12));
    let suffix =
        rigpack_codec::format::walker::from_hex(decl.suffix_hex.as_deref().unwrap()).unwrap();
    assert!(!suffix.is_empty());
    let crc = |parts: &[&[u8]]| {
        let mut c = u32::MAX;
        for &b in parts.iter().flat_map(|p| p.iter()) {
            c ^= u32::from(b);
            for _ in 0..8 {
                c = (c >> 1) ^ (0xEDB8_8320 & 0u32.wrapping_sub(c & 1));
            }
        }
        !c
    };
    let (mut odd_negative, mut even_positive, mut zero_special, mut non_zero) =
        (false, false, false, false);
    let mut seen = 0;
    for (_, path) in fixtures(&root().join("files"), &["tcb"]) {
        let bytes = fs::read(&path).unwrap();
        let want = format!("{:08X}", crc(&[&bytes[12..], &suffix]));
        assert_eq!(&bytes[4..12], want.as_bytes(), "{path:?}");
        let parsed = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{path:?}");
        let banner = export(&parsed, ExportMode::Plain)["banner"].clone();
        let (trim_raw, hold_raw) = (i64::from(bytes[12] as i8), i64::from(bytes[13]));
        assert_eq!(
            banner["trim"].as_f64().unwrap(),
            trim_raw as f64 / 2.0,
            "{path:?}"
        );
        if hold_raw == 0 {
            assert_eq!(banner["hold"], "off", "{path:?}");
        } else {
            assert_eq!(banner["hold"], hold_raw * 10, "{path:?}");
        }
        odd_negative |= trim_raw < 0 && trim_raw % 2 != 0;
        even_positive |= trim_raw > 0 && trim_raw % 2 == 0;
        zero_special |= hold_raw == 0;
        non_zero |= hold_raw != 0;
        // a changed scaled value: the build writes a banner text that verifies
        let mut doc = export(&parsed, ExportMode::Lossless);
        doc["banner"]["trim"] = json!(-0.5);
        doc["banner"]["hold"] = json!("off");
        let edited = import_with(&KIT, &doc, SecretsSource::Original(parsed.secrets())).unwrap();
        assert_eq!((edited[12] as i8, edited[13]), (-1, 0));
        assert_eq!(
            &edited[4..12],
            format!("{:08X}", crc(&[&edited[12..], &suffix])).as_bytes()
        );
        seen += 1;
    }
    assert!(seen >= 2, "{seen} banner fixtures");
    assert!(odd_negative && even_positive && zero_special && non_zero);
    // one changed banner digit is a parse error at the banner text
    let bad = fs::read(root().join("check/bad_banner_crc.tcb")).unwrap();
    let l = KIT.parse(&bad).unwrap_err();
    let l = l.location().unwrap();
    assert_eq!((l.offset, l.region.as_str()), (4, "tc_banner.banner"));
}

/// F31: the notes fixtures (several notes, a non-ASCII one, an empty table) hold the embedded image unchanged, the same
/// channels and settings as the image, a table that ends the file, and the size that follows the notes.
#[test]
fn the_notes_fixtures_hold_the_embedded_image_the_image_document_and_the_table_size() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.files >= 10 && s.documents > 0, "{s:?}");
    let files = root().join("files");
    let image = fs::read(files.join("image_a_basic.tcimg")).unwrap();
    let base = fs::read(files.join("notes_basic.tcn")).unwrap();
    assert_eq!(
        &base[8..8 + image.len()],
        image.as_slice(),
        "the embedded image is unchanged"
    );
    let notes = export(&KIT.parse(&base).unwrap(), ExportMode::Plain);
    let plain = export(&KIT.parse(&image).unwrap(), ExportMode::Plain);
    for k in ["channels", "settings", "slots"] {
        assert_eq!(notes[k], plain[k], "{k}");
    }
    // the table is the count and the entries, to the end of the file
    let entries = notes["notes"].as_array().unwrap();
    let table: usize = 1 + entries
        .iter()
        .map(|e| 2 + e["value"].as_str().unwrap().len())
        .sum::<usize>();
    assert_eq!(base.len(), 8 + image.len() + table);
    // the non-ASCII note: the byte length differs from the character count
    let utf8 = export(
        &KIT.parse(&fs::read(files.join("notes_utf8.tcn")).unwrap())
            .unwrap(),
        ExportMode::Plain,
    );
    let text = utf8["notes"][0]["value"].as_str().unwrap();
    assert!(text.len() > text.chars().count());
    let empty = fs::read(files.join("notes_empty.tcn")).unwrap();
    assert_eq!(empty.last(), Some(&0), "an empty table is the zero count");
}

/// WP2 (capability rows F32 and F35): the linked fixtures. The shared runner counts them, a plain import of the file
/// with differing copies makes every copy agree with its authoritative side, and the per-model choice holds over the
/// two ring fixtures and the stale one: the model that regenerates writes the ring and the self index from the live
/// slots, the other writes the document's values.
#[test]
fn the_linked_fixtures_hold_the_copy_authority_and_the_per_model_choice() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.files >= 7 && s.documents > 0 && s.mutants > 0, "{s:?}");
    let load = |name: &str| {
        let bytes = fs::read(root().join("files").join(format!("{name}.tcl"))).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        (bytes, parsed)
    };
    let rebuild = |parsed: &rigpack_codec::Parsed, doc: &Value| {
        import_with(&KIT, doc, SecretsSource::Original(parsed.secrets())).unwrap()
    };
    // a plain import of the differing-copy fixture: the copies agree again, in every way the format declares
    let (bytes, parsed) = load("linked_copy_diff");
    assert_eq!(KIT.check(&bytes).unwrap().findings.len(), 3);
    let fixed = rebuild(&parsed, &export(&parsed, ExportMode::Plain));
    assert!(KIT.check(&fixed).unwrap().findings.is_empty());
    let mut reversed = fixed[8..16].to_vec();
    reversed[..4].reverse();
    reversed[4..].reverse();
    assert_eq!(&fixed[16..24], reversed.as_slice());
    assert_eq!(&fixed[36..40], &fixed[24..28]);
    assert_ne!(fixed, bytes);
    // the regenerating model: the stale links are regenerated by a plain import and the lossless import keeps them
    let (stale, parsed) = load("linked_stale");
    let (clean, _) = load("linked_g");
    let plain = export(&parsed, ExportMode::Plain);
    assert!(plain["slots"][0].get("next").is_none());
    let regenerated = rebuild(&parsed, &plain);
    assert_eq!(&regenerated[40..72], &clean[40..72]);
    assert_ne!(regenerated[41], stale[41]);
    assert_eq!(
        rebuild(&parsed, &export(&parsed, ExportMode::Lossless)),
        stale
    );
    // the other model: the values of the document are written as given and no stale link is reported
    let (kept, parsed) = load("linked_h");
    let mut plain = export(&parsed, ExportMode::Plain);
    assert_eq!(plain["slots"][1]["next"], 7);
    plain["slots"][1]["next"] = json!(42);
    let edited = rebuild(&parsed, &plain);
    assert_eq!((edited[40 + 8 + 1], kept[40 + 8 + 1]), (42, 7));
    assert!(KIT.check(&kept).unwrap().findings.is_empty());
}

/// The results of every toyclone fixture (detect, info, regions, dump, diff) follow their kit schemas, through the
/// shared results runner.
#[test]
fn the_results_of_every_toyclone_fixture_follow_their_schemas() {
    let s = rigpack_conformance::results::run(&KIT, &root());
    assert!(s.fixtures >= 5 && s.dumps >= s.fixtures, "{s:?}");
    assert!(s.same_diffs == s.fixtures && s.differing_diffs > 0, "{s:?}");
}

/// The gate corpus `conformance/toyclone/gate/corpus.json` against the toyclone gate: exact cases, refined cases and
/// refinements that narrow a twin admit (SPEC R9, ADR 0012).
#[test]
fn the_gate_corpus_replays_against_the_toyclone_gate() {
    let n = rigpack_conformance::replay::<TcGate>(&root().join("gate/corpus.json"));
    assert!(n.cases > 500, "the corpus has {} cases", n.cases);
    assert!(
        n.exact > 0 && n.refined > 0,
        "both properties are exercised: {n:?}"
    );
    assert!(
        n.narrowed > 0,
        "the refinement narrows some twin admits: {n:?}"
    );
}

/// The vendor corpus `conformance/toyclone/gate/vendor_corpus.json` against the toyclone gate: every Rust decision on
/// a vendor control request is exactly the twin's (ADR 0015).
#[test]
fn the_vendor_corpus_replays_against_the_toyclone_gate() {
    let n = rigpack_conformance::replay_vendor::<TcGate>(&root().join("gate/vendor_corpus.json"));
    assert!(n.cases > 300, "the vendor corpus has {} cases", n.cases);
    assert!(n.admits > 0, "{n:?}");
    let every: Vec<&str> = vec![
        "tc_bridge_latch",
        "tc_bridge_line",
        "tc_bridge_modem",
        "tc_bridge_rate",
        "tc_bridge_status",
    ];
    assert_eq!(
        n.admitting_entries
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        every
    );
}

/// No output but the secrets document holds a secret value: not the plain document, an error, a finding or the debug
/// text of the secrets (the serial field is a number that can hold the same digits).
#[test]
fn no_output_holds_the_lock_code() {
    for (name, path) in fixtures(&root().join("files"), EXTS) {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let doc = export(&parsed, ExportMode::Lossless);
        let e = import_with(&KIT, &doc, SecretsSource::Refuse)
            .unwrap_err()
            .to_string();
        let Some(lock) = sidecar(&path, "secrets.json")["secrets"]
            .get("settings.lock_code")
            .cloned()
        else {
            continue; // a file without a lock code (the linked file has a pin of its own)
        };
        let value = lock.to_string();
        let doc_text = serde_json::to_string(&doc).unwrap();
        assert!(doc_text.contains("\"redacted\":true"), "{name}");
        assert!(
            !doc_text.contains("lock_code\":")
                || doc_text.contains("lock_code\":{\"redacted\":true}"),
            "{name}"
        );
        if value.len() < 4 {
            continue; // too short to look for
        }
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
}

/// R20.7, R20.1: a document that holds the lock code in clear imports without a secrets source, the built file holds
/// the given value, and the export of that file holds the marker at the field in both modes and not the value.
#[test]
fn a_lock_code_in_clear_imports_without_a_source_and_the_export_of_the_file_is_redacted() {
    let mut seen = 0;
    for (name, path) in fixtures(&root().join("files"), EXTS) {
        let bytes = fs::read(&path).unwrap();
        let Some(lock) = sidecar(&path, "secrets.json")["secrets"]
            .get("settings.lock_code")
            .cloned()
        else {
            continue;
        };
        let parsed = KIT.parse(&bytes).unwrap();
        let mut doc = export(&parsed, ExportMode::Lossless);
        doc["settings"]["lock_code"] = lock.clone();
        // the same value in clear: the same bytes, with no source
        assert_eq!(
            import_with(&KIT, &doc, SecretsSource::Refuse).unwrap(),
            bytes,
            "{name}"
        );
        // another value in clear: the built file holds it
        let other = json!(if lock == json!(4321) { 1234 } else { 4321 });
        doc["settings"]["lock_code"] = other.clone();
        let built = import_with(&KIT, &doc, SecretsSource::Refuse).unwrap();
        let again = KIT.parse(&built).unwrap();
        assert_eq!(
            again.secrets().get("settings.lock_code"),
            Some(&other),
            "{name}"
        );
        for mode in [ExportMode::Plain, ExportMode::Lossless] {
            let out = export(&again, mode);
            assert_eq!(
                out["settings"]["lock_code"],
                json!({"redacted": true}),
                "{name} {mode:?}"
            );
            let text = serde_json::to_string(&out).unwrap();
            assert!(
                !text.contains(&format!("\"lock_code\":{other}")),
                "{name} {mode:?}"
            );
        }
        seen += 1;
    }
    assert!(seen >= 5, "{seen} fixtures with a lock code");
}

/// R20.5: the lock code redacted, with no source: refused. The error names the redacted secret path and holds no
/// secret value. No toyclone layout has two secret fields, so a mix of one secret in clear and one redacted cannot be
/// built from a fixture here; the redacted secret is the only one.
#[test]
fn a_document_with_a_redacted_lock_code_is_refused_without_any_value() {
    let path = root().join("files/image_a_basic.tcimg");
    let bytes = fs::read(&path).unwrap();
    let lock = sidecar(&path, "secrets.json")["secrets"]["settings.lock_code"].clone();
    let parsed = KIT.parse(&bytes).unwrap();
    let mut doc = export(&parsed, ExportMode::Lossless);
    assert_eq!(doc["settings"]["lock_code"], json!({"redacted": true}));
    let e = import_with(&KIT, &doc, SecretsSource::Refuse)
        .unwrap_err()
        .to_string();
    assert!(e.contains("settings.lock_code"), "{e}");
    assert!(!e.contains(&lock.to_string()), "{e}");
    // a value in clear at the same field is accepted
    doc["settings"]["lock_code"] = lock;
    assert_eq!(
        import_with(&KIT, &doc, SecretsSource::Refuse).unwrap(),
        bytes
    );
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

/// Two files whose lock codes differ: the diff lists the secret once, at its path, with the marker on both sides and
/// no value anywhere in the report.
#[test]
fn a_differing_lock_code_is_listed_without_its_value() {
    let load = |n: &str| {
        KIT.parse(&fs::read(root().join("files").join(n)).unwrap())
            .unwrap()
    };
    let (a, b) = (load("image_a_basic.tcimg"), load("image_a_full.tcimg"));
    let report = KIT.diff(&a, &b, &DiffOptions::default()).unwrap();
    let rows: Vec<_> = report
        .named
        .iter()
        .filter(|d| d.path == "settings.lock_code")
        .collect();
    assert_eq!(rows.len(), 1, "{:?}", report.named);
    assert_eq!(rows[0].old, Some(json!({"redacted": true})));
    assert_eq!(rows[0].new, Some(json!({"redacted": true})));
    let text = serde_json::to_string(&report.to_json()).unwrap();
    for n in ["image_a_basic", "image_a_full"] {
        let secrets = sidecar(
            &root().join("files").join(format!("{n}.tcimg")),
            "secrets.json",
        );
        let value = secrets["secrets"]["settings.lock_code"].to_string();
        assert!(
            !text.contains(&value),
            "{n}: the lock code is in the report"
        );
    }
    rigpack_spec::schema::validate("diff.schema.json", &report.to_json(), "diff").unwrap();
    // equal lock codes: no row at the secret's path
    let edit = load("image_a_edit.tcimg");
    let same = KIT.diff(&a, &edit, &DiffOptions::default()).unwrap();
    assert!(same.named.iter().all(|d| d.path != "settings.lock_code"));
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

/// Layout c stores its first five channel records in reverse (record order, made up): the document lists them in
/// logical order, the stored bytes hold them in reverse, and an edit of one entry changes only its stored record.
#[test]
fn layout_c_stores_the_first_five_channel_records_in_reverse_and_the_document_lists_them_in_order()
{
    let bytes = fs::read(root().join("files/image_c_reversed.tcimg")).unwrap();
    let parsed = KIT.parse(&bytes).unwrap();
    let doc = export(&parsed, ExportMode::Plain);
    assert_eq!(doc["layout"], "c");
    let names: Vec<&str> = (0..8)
        .map(|i| doc["channels"][i]["name"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(
        names,
        ["First", "Second", "Third", "", "Fifth", "Sixth", "", "Eighth"]
    );
    assert_eq!(
        doc["channels"][4]["index"], 4,
        "the index is the logical one"
    );
    // the stored bytes: entry i < 5 sits in record 4 - i, later entries stay (98 = first record, 32 bytes each)
    let name_at = |record: usize| -> &[u8] { &bytes[98 + record * 32 + 8..98 + record * 32 + 16] };
    assert_eq!(&name_at(4)[..5], b"First");
    assert_eq!(&name_at(3)[..6], b"Second");
    assert_eq!(&name_at(2)[..5], b"Third");
    assert_eq!(&name_at(0)[..5], b"Fifth");
    assert_eq!(&name_at(5)[..5], b"Sixth");
    assert_eq!(&name_at(7)[..6], b"Eighth");
    // an edit of logical entry 1 changes only the stored record 3
    let mut edited = export(&parsed, ExportMode::Lossless);
    edited["channels"][1]["name"] = json!("Other");
    let after = import_with(&KIT, &edited, SecretsSource::Original(parsed.secrets())).unwrap();
    let changed: Vec<usize> = (0..bytes.len()).filter(|&i| bytes[i] != after[i]).collect();
    assert!(!changed.is_empty());
    assert!(
        changed
            .iter()
            .all(|&i| (98 + 3 * 32..98 + 4 * 32).contains(&i)),
        "only the stored record 3 changes: {changed:?}"
    );
    // the check follows the mapping: slot 4 is used and named, so there is no bitmap finding
    assert!(KIT
        .check(&bytes)
        .unwrap()
        .findings
        .iter()
        .all(|f| f.code != "bitmap-inconsistent"));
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
    assert_eq!(raw.len(), 160);
    // the encoder of the kit makes a different stream than the fixture's stored blocks; the bytes are the same
    entry["b64z"] = b64z_encode(&raw).into();
    let secrets = SecretsSource::Original(parsed.secrets());
    assert_eq!(import_with(&KIT, &doc, secrets).unwrap(), bytes);
}

/// WP1 (capability rows F25 codec part, F27, F28): the container info of the container fixtures. The shared runner
/// checks parse -> build and export -> import -> build for every fixture; this adds the facts of each row.
#[test]
fn the_container_info_facts_hold_over_the_container_fixtures() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.files >= 5 && s.documents > 0, "{s:?}");
    for (name, load, save, state, code) in [
        ("container_a", 1734u16, 7u16, "radio_read", 1u8),
        ("container_b", 3334, 258, "new_file", 2),
    ] {
        let bytes = fs::read(root().join(format!("files/{name}.tcx"))).unwrap();
        // F27: the load length is the size of the embedded image
        assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), load, "{name}");
        // F28: a save count other than the default, written as given
        assert_eq!(u16::from_le_bytes([bytes[22], bytes[23]]), save, "{name}");
        // F25 (codec part): the state marker
        assert_eq!(bytes[24], code, "{name}");
        let parsed = KIT.parse(&bytes).unwrap();
        let plain = export(&parsed, ExportMode::Plain);
        assert_eq!(plain["container"]["load_len"], load, "{name}");
        assert_eq!(plain["container"]["save_count"], save, "{name}");
        assert_eq!(plain["container"]["state"], state, "{name}");
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{name}");
        let doc = export(&parsed, ExportMode::Lossless);
        let secrets = SecretsSource::Original(parsed.secrets());
        assert_eq!(import_with(&KIT, &doc, secrets).unwrap(), bytes, "{name}");
    }
}

/// F27: a wrong stored load length is a check case only. Every round-trip fixture is byte-identical (the test above
/// and the shared runner); the check case reports `bad-load-length` and its rebuild carries the correct length.
#[test]
fn a_wrong_load_length_is_a_check_case_whose_rebuild_is_right() {
    let bad = fs::read(root().join("check/load_length_wrong.tcx")).unwrap();
    assert_eq!(u16::from_le_bytes([bad[20], bad[21]]), 9999);
    let report = KIT.check(&bad).unwrap();
    let rows: Vec<(&str, Option<usize>, &str)> = report
        .findings
        .iter()
        .map(|f| (f.code.as_str(), f.offset, f.region.as_str()))
        .collect();
    assert_eq!(rows, [("bad-load-length", Some(20), "tc_container.info")]);
    let rebuilt = KIT.build(&KIT.parse(&bad).unwrap()).unwrap();
    assert_eq!(u16::from_le_bytes([rebuilt[20], rebuilt[21]]), 1734);
    let good = fs::read(root().join("files/container_a.tcx")).unwrap();
    assert_eq!(rebuilt, good);
    // an import of a document with a wrong length builds the right one
    let parsed = KIT.parse(&good).unwrap();
    let mut doc = export(&parsed, ExportMode::Lossless);
    doc["container"]["load_len"] = json!(0);
    let secrets = SecretsSource::Original(parsed.secrets());
    assert_eq!(import_with(&KIT, &doc, secrets).unwrap(), good);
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
fn the_container_fixtures_hold_the_mirror_of_the_image_settings_and_a_differing_one_is_found() {
    for name in ["container_a", "container_b"] {
        let bytes = fs::read(root().join("files").join(format!("{name}.tcx"))).unwrap();
        assert_eq!(&bytes[188..212], &bytes[262..286], "{name}");
        assert_eq!(KIT.build(&KIT.parse(&bytes).unwrap()).unwrap(), bytes);
    }
    let bad = fs::read(root().join("check/container_mirror_differs.tcx")).unwrap();
    let r = KIT.check(&bad).unwrap();
    assert_eq!(
        rows(&r),
        [(
            "structure".to_owned(),
            "error".to_owned(),
            "tc_copy".to_owned(),
            Some(193),
            "tc_container.settings_mirror".to_owned()
        )]
    );
    // a build rewrites the mirror from the settings of the image
    let good = fs::read(root().join("files/container_a.tcx")).unwrap();
    assert_eq!(KIT.build(&KIT.parse(&bad).unwrap()).unwrap(), good);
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

/// The mirrored live item (schema 0.3.30) of `conformance/toyclone/mirror/get.json`: the live get machine of the pack
/// sends the recorded frames and reads the recorded answers; the selector value and the mirrored item's value then map to
/// the channel instance and field the transcript names. The frames are those of any live get.
#[test]
fn the_mirrored_item_transcript_maps_the_selector_and_the_value_to_the_channel_instance_and_field()
{
    use rigpack_pack_toyclone::proto::{live_get, protocol};
    use rigpack_proto::{mirror_target, Action, Machine, Outcome};

    let doc = json_file(&root().join("mirror").join("get.json"));
    let keys: Vec<&str> = doc["inputs"]["keys"]
        .as_array()
        .unwrap()
        .iter()
        .map(|k| k.as_str().unwrap())
        .collect();
    let unhex = |h: &str| -> Vec<u8> {
        (0..h.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&h[i..i + 2], 16).unwrap())
            .collect()
    };
    let mut m = live_get(&keys).unwrap();
    let mut queue: Vec<Vec<u8>> = Vec::new();
    let mut values = None;
    let take =
        |acts: Vec<Action>, queue: &mut Vec<Vec<u8>>, values: &mut Option<Vec<(String, Value)>>| {
            for a in acts {
                match a {
                    Action::Send(f) => queue.push(f),
                    Action::Done(Outcome::Values(v)) => *values = Some(v),
                    _ => {}
                }
            }
        };
    take(m.start(0), &mut queue, &mut values);
    for (i, e) in doc["events"].as_array().unwrap().iter().enumerate() {
        if let Some(h) = e.get("send").and_then(Value::as_str) {
            assert_eq!(queue.remove(0), unhex(h), "the frame the recording sends");
        } else if let Some(h) = e.get("recv").and_then(Value::as_str) {
            take(m.feed(&unhex(h), i as u64), &mut queue, &mut values);
        }
    }
    let values = values.expect("the run ends with its values");
    let want: Vec<(String, Value)> = doc["outcome"]["done"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p[0].as_str().unwrap().to_string(), p[1].clone()))
        .collect();
    assert_eq!(values, want);

    let mirror = &doc["mirror"];
    let item = protocol().item(mirror["item"].as_str().unwrap()).unwrap();
    let value_of = |k: &str| values.iter().find(|(n, _)| n == k).unwrap().1.clone();
    let t = mirror_target(
        item,
        &value_of(mirror["selector"].as_str().unwrap()),
        &value_of(mirror["item"].as_str().unwrap()),
        mirror["instances"].as_u64().unwrap() as usize,
    )
    .unwrap();
    let want = &mirror["target"];
    assert_eq!(t.record, want["record"].as_str().unwrap());
    assert_eq!(t.instance as u64, want["instance"].as_u64().unwrap());
    assert_eq!(t.field, want["field"].as_str().unwrap());
    assert_eq!(t.value, want["value"]);
    // the pack's spec has the record and the field the item names
    assert!(toyclone_spec().record(&t.record).is_some());
    assert_eq!(toyclone_spec().field(&t.field).unwrap().record, t.record);
    // the instance count is the one of the image layout: the channel region of the image holds 100 records
    assert_eq!(mirror["instances"], 100);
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

    /// The backup the radio of the preserve scenarios holds (a file of the generator).
    fn preserve_radio() -> Vec<u8> {
        fs::read(root().join("preserve/inputs/preserve_radio.tcimg")).unwrap()
    }

    /// The radio of each scenario, as the generator describes it.
    fn radio(scenario: &str) -> FakeRadio {
        let basic = FakeRadio::new(file("image_a_basic.tcimg"));
        match scenario {
            "model_mismatch" => basic.with_model("TC1B"),
            "variant_unconfirmed" | "variant_confirmed" => basic.with_model("TC1D"),
            "firmware_mismatch" => basic.with_firmware("1.00"),
            // P43: the made-up TC1F (unverified, generation 2), as the restore scenarios hold it
            "unverified_refused" | "unverified_allowed" => basic
                .with_model("TC1F")
                .with_firmware("2.10")
                .as_generation_2(),
            // P45: the radio of the refused pair holds the model TC1F; the convert scenario runs on a generation 2 TC1A
            "compat_refused" => basic.with_model("TC1F"),
            // the backup read opens under the image's model TC1E, with the diagnostics request
            "compat_as_is" => basic.answering_diagnostics(),
            "compat_convert" => basic.with_firmware("2.10").as_generation_2(),
            // P48: the same pair as compat_as_is; the radio's bytes in the declared secret range differ from the image's
            "secret_refused" | "secret_allowed" => basic
                .with_bytes(300, &[0x5A, 0xC3, 0x3C, 0xA5])
                .answering_diagnostics(),
            "size_mismatch" => FakeRadio::new(file("image_b_basic.tcimg")),
            "disconnect_during_write" => basic.drop_at(DropAt::WriteFrame(1), None),
            "reconnect_then_read_back" => basic.drop_at(DropAt::AfterWrite, Some(3)),
            "read_back_mismatch" => basic.corrupt_after_write(300),
            "partial_read_back_mismatch" => basic.corrupt_after_write(1000),
            "volatile_difference" => basic.alter_volatile_after_write(),
            // P32: the bytes the radio changes at commit (the declared masks and ranges of TC1A)
            "readback_tolerated" => basic
                .flip_at_commit(120, 0x05)
                .flip_at_commit(121, 0x80)
                .rewrite_at_commit(1698, 2),
            "readback_outside_mask" => basic.flip_at_commit(120, 0x10),
            "readback_outside_range" => basic.flip_at_commit(1704, 0x01),
            // schema 0.3.29: the made-up TC1D answers the diagnostics request of its verification read; at commit it
            // changes a masked bit of the channel record 1 (normal pass) and rewrites the tail of the channel record 2
            "verify_accepted" => basic
                .with_model("TC1D")
                .answering_diagnostics()
                .flip_at_commit(120, 0x05)
                .rewrite_at_commit(144, 2),
            // the same, but the changed masked bit is in the channel record 40 (verification pass)
            "verify_mismatch" => basic
                .with_model("TC1D")
                .answering_diagnostics()
                .flip_at_commit(744, 0x05),
            // the made-up TC1E: its declared drift check finds byte 66 changed across the command
            "drift_refused" => basic.with_model("TC1E").drift_on_diagnostics(66, 0x01),
            // P44: the radio holds the build number 1337 and its own owned parts; the user's image is the file
            "preserve_merge" | "preserve_clone" => FakeRadio::new(preserve_radio()),
            "preserve_readback_mismatch" => FakeRadio::new(preserve_radio()).hold_after_write(
                fs::read(root().join("preserve/inputs/preserve_user.tcimg")).unwrap(),
            ),
            // P49: the second write puts the basic image back to the radio that holds the edited one
            "payload_second" => FakeRadio::new(file("image_a_edit.tcimg")),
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
            ("image_e_edit.tcimg", "TC1E", "1.01", 1734),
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
        assert_eq!(all.len(), 35);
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

/// The table edit cases `conformance/toyclone/edits/` (add, delete and move on the slot table, with the scan list
/// and the skip bitmap following) through the shared edit runner.
#[test]
fn the_edit_cases_replay_through_kit_edit() {
    let s = rigpack_conformance::edits::run(&KIT, &root());
    assert!(s.applied >= 6 && s.refused >= 1, "{s:?}");
    for kind in [
        "add",
        "delete",
        "move",
        "slot",
        "drop",
        "follow",
        "table-full",
    ] {
        assert!(
            s.covers.get(kind).copied().unwrap_or(0) > 0,
            "{kind}: {s:?}"
        );
    }
}

/// The edit API cases `conformance/toyclone/api_edits/` (a set in place, a set that creates, deletes, settings and the
/// refusals) through the shared api edit runner.
#[test]
fn the_api_edit_cases_replay_through_the_edit_api() {
    let s = rigpack_conformance::api_edits::run(&KIT, &root());
    assert!(s.applied >= 4 && s.refused >= 1 && s.errors >= 1, "{s:?}");
    for kind in [
        "add",
        "duplicate",
        "move",
        "set-many",
        "out-of-range",
        "set-in-place",
        "set-create",
        "delete",
        "setting-range",
        "dangling-reference",
    ] {
        assert!(
            s.covers.get(kind).copied().unwrap_or(0) > 0,
            "{kind}: {s:?}"
        );
    }
}

/// An empty edit list gives the bytes of the input back, for every fixture of the pack (derived values are
/// recomputed only by an edit).
#[test]
fn an_empty_edit_list_gives_every_fixture_back() {
    let mut n = 0;
    for (name, path) in fixtures(&root().join("files"), EXTS) {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        match KIT.edit(&parsed, &[]).unwrap() {
            rigpack_codec::EditOutcome::Applied(a) => assert_eq!(a.bytes, bytes, "{name}"),
            other => panic!("{name}: {other:?}"),
        }
        n += 1;
    }
    assert!(n >= 5, "{n} fixtures");
}

/// `Gate::explain` gives the verdict of `Gate::check` for every case of the corpus under its configuration and
/// under the empty session on both paths (SPEC R9, G3; ADR 0031).
#[test]
fn explain_equals_check_over_the_toyclone_gate_corpus() {
    let n = rigpack_conformance::replay_explain::<TcGate>(&root().join("gate/corpus.json"));
    assert!(
        n.configured > 500 && n.read_empty > 0 && n.write_empty > 0,
        "{n:?}"
    );
    assert_eq!(n.mismatches, 0);
}

/// The lookup cases of `conformance/toyclone/lookup/` through the lookup module and the verdict glue of rigpack-io,
/// over a kit of this pack and over a kit of both synthetic packs (ADR 0031).
#[test]
fn the_lookup_cases_replay_over_a_kit_of_one_pack_and_of_both() {
    use rigpack_pack_toypacket::gate::TpGate;
    use rigpack_pack_toypacket::TOYPACKET;
    use rigpack_proto::GatePack;
    static BOTH: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);
    let explain = |pack: &str, frame: &[u8]| {
        if pack == TcGate::ID {
            Some(rigpack_io::explain::gate_verdicts::<TcGate>(frame))
        } else if pack == TpGate::ID {
            Some(rigpack_io::explain::gate_verdicts::<TpGate>(frame))
        } else {
            None
        }
    };
    for kit in [&KIT, &BOTH] {
        let s = rigpack_conformance::lookup::run(kit, &root(), &explain);
        assert!(s.cases >= 15 && s.errors >= 5 && s.failures == 0, "{s:?}");
        for f in [
            "dict_lookup",
            "dict_search",
            "spec_version",
            "command_describe",
        ] {
            assert!(s.functions.contains_key(f), "{f}: {s:?}");
        }
        for c in [
            "describe-admitted",
            "describe-denied",
            "describe-opt-in",
            "describe-not-admitted",
        ] {
            assert!(s.covers.contains_key(c), "{c}: {s:?}");
        }
    }
}

/// The port cases of `conformance/toyclone/ports/` through `classify_ports` and `link_settings`, over the kit of both
/// synthetic packs (ADR 0031 step 2).
#[test]
fn the_port_cases_replay_over_the_kit_of_both_packs() {
    use rigpack_pack_toypacket::tp_spec;
    use rigpack_proto::LinkPack;
    let packs = [
        LinkPack {
            id: "toyclone",
            spec: toyclone_spec(),
        },
        LinkPack {
            id: "toypacket",
            spec: tp_spec(),
        },
    ];
    let s = rigpack_conformance::ports::run(&packs, &root());
    assert!(s.cases >= 5 && s.failures == 0, "{s:?}");
    for c in [
        "class-programming",
        "class-excluded",
        "offered",
        "first-pack-wins",
        "unclassified",
        "link-settings",
    ] {
        assert!(s.covers.contains_key(c), "{c}: {s:?}");
    }
}

/// Fields schema 0.1.16 (`value_select`): the region code of the zones file chooses how band and levels are coded.
/// The same stored byte is a name, an offset-shifted number or an offset-shifted name by the code; a value outside the
/// selected enum stays a number; the generated document schema lists the names of every case and the shifted range.
#[test]
fn the_zones_fixtures_decode_by_region_code_and_the_schema_lists_the_cases() {
    let plain = |name: &str| {
        let bytes = fs::read(root().join(format!("files/{name}.tcz"))).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{name}");
        export(&parsed, ExportMode::Plain)
    };
    let band = |doc: &Value, i: usize| doc["zones"][i]["band"].clone();
    let d = plain("zones_names");
    assert_eq!(d["header"]["region_code"], 0);
    assert_eq!(
        [band(&d, 0), band(&d, 1), band(&d, 2)],
        [json!("low"), json!("mid"), json!("top")]
    );
    let d = plain("zones_offset");
    assert_eq!(
        [band(&d, 0), band(&d, 1), band(&d, 2)],
        [json!(100), json!(105), json!(300)]
    );
    assert_eq!(d["zones"][2]["levels"], json!([350, 351, 352, 355]));
    let d = plain("zones_names_offset");
    assert_eq!(
        [band(&d, 0), band(&d, 1), band(&d, 2)],
        [json!("alpha"), json!("beta"), json!("gamma")]
    );
    // a value outside the selected enum is the number (stored plus the offset)
    let d = plain("zones_raw");
    assert_eq!(
        [band(&d, 0), band(&d, 1), band(&d, 2)],
        [json!("alpha"), json!(107), json!(355)]
    );
    assert_eq!(
        d["zones"][1]["levels"],
        json!(["beta", "beta", "gamma", 103])
    );
    // an undeclared region code is no case: the file does not parse
    let bytes = fs::read(root().join("check/zones_undeclared_selector.tcz")).unwrap();
    let e = KIT.parse(&bytes).unwrap_err();
    assert!(e.to_string().contains("tc.zn_header.region"), "{e}");
    // the schema of the layout
    let schema = KIT
        .document_schema(Some("toyclone"), "tc_zones", false, Some("main"))
        .unwrap()
        .to_string();
    for name in ["low", "top", "alpha", "gamma"] {
        assert!(schema.contains(&format!("\"{name}\"")), "{name}");
    }
    assert!(
        schema.contains("\"maximum\":355") && schema.contains("\"minimum\":0"),
        "{schema}"
    );
}

/// ADR 0050: the import of a document with a wrong load length returns one `rewritten` note, and no secret value shows
/// in a note.
#[test]
fn the_import_of_a_wrong_load_length_returns_one_rewritten_note_without_a_secret() {
    let bad = fs::read(root().join("check/load_length_wrong.tcx")).unwrap();
    let parsed = KIT.parse(&bad).unwrap();
    let doc = export(&parsed, ExportMode::Lossless);
    let opts = rigpack_codec::ImportOptions {
        secrets: SecretsSource::Original(parsed.secrets()),
        ..Default::default()
    };
    let (bytes, notes) = KIT.import_with_notes(&doc, &opts).unwrap();
    assert_eq!(u16::from_le_bytes([bytes[20], bytes[21]]), 1734);
    let rows: Vec<(&str, &str, &Value, &Value)> = notes
        .iter()
        .map(|n| (n.code.as_str(), n.path.as_str(), &n.from, &n.to))
        .collect();
    assert_eq!(
        rows,
        [(
            "rewritten",
            "container.load_len",
            &json!(9999),
            &json!(1734)
        )]
    );
    assert!(!rigpack_codec::notes::notes_json(&notes)
        .to_string()
        .contains("1234"));
    // a merge of an empty document into the wrong file, and of the document into a clean one, give it too
    let (_, same) = KIT.merge_into_template(&parsed, &json!({})).unwrap();
    assert_eq!(same, notes);
    let good = KIT
        .parse(&fs::read(root().join("files/container_a.tcx")).unwrap())
        .unwrap();
    let (_, merged) = KIT.merge_into_template(&good, &doc).unwrap();
    assert_eq!(merged, notes);
    // the clean containers have no note
    for name in ["container_a", "container_b"] {
        let p = KIT
            .parse(&fs::read(root().join(format!("files/{name}.tcx"))).unwrap())
            .unwrap();
        let o = rigpack_codec::ImportOptions {
            secrets: SecretsSource::Original(p.secrets()),
            ..Default::default()
        };
        let (_, n) = KIT
            .import_with_notes(&export(&p, ExportMode::Lossless), &o)
            .unwrap();
        assert!(n.is_empty(), "{name}");
    }
}

/// ADR 0050: the check case of the canonical form has no finding and one note, and the linked fixtures have none.
#[test]
fn the_canonical_form_case_has_one_note_and_the_linked_fixtures_have_none() {
    let case = fs::read(root().join("check/linked_note_padding_zero.tcl")).unwrap();
    let g = fs::read(root().join("files/linked_g.tcl")).unwrap();
    let r = KIT.check(&case).unwrap();
    assert!(r.findings.is_empty() && r.ok());
    assert_eq!(r.notes.len(), 1);
    assert!(!format!("{r:?}").contains("4711"));
    assert_eq!(KIT.build(&KIT.parse(&case).unwrap()).unwrap(), g);
    let (a, b) = (
        export(&KIT.parse(&case).unwrap(), ExportMode::Plain),
        export(&KIT.parse(&g).unwrap(), ExportMode::Plain),
    );
    let strip = |mut v: Value| {
        v.as_object_mut().unwrap().remove("source");
        v
    };
    assert_eq!(strip(a), strip(b));
    for name in ["linked_g", "linked_h", "linked_stale", "linked_copy_diff"] {
        let bytes = fs::read(root().join(format!("files/{name}.tcl"))).unwrap();
        assert!(KIT.check(&bytes).unwrap().notes.is_empty(), "{name}");
    }
}
