//! Integration tier of the toypacket pack (SPEC R16): the shared conformance fixtures in
//! `conformance/toypacket/` (made by `tools/make_fixtures.py` from its own facts, not through this code) are replayed
//! through the pack by the shared runner of `rigpack-conformance` (detection, documents, rebuild, the lossless round
//! trip through JSON and YAML, secrets, check mutants, result schemas, the manifest). This file keeps what only
//! toypacket has: diffs with a known edit, run-time records, the sealed container and the secret scan.
//!
//! The radio side (module `radio`) replays the recorded packet sequences of `conformance/toypacket/proto/` through the
//! kit's one session loop (`rigpack_io::run_session`) over rigpack-io's packet fake, and the gate corpus of
//! `conformance/toypacket/gate/` through the shared replay.
//!
//! Run with `cargo test -p rigpack-pack-toypacket --features integration`.
#![cfg(feature = "integration")]

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_codec::diff::DiffOptions;
use rigpack_codec::dump;
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::yaml;
use rigpack_codec::{DeterministicSeeds, ExportMode, Format, Kit};
use rigpack_conformance::{export, fixtures, import_with, sidecar};
use rigpack_pack_toypacket::{image, seal, tp_spec, TpImage, TOYPACKET};

mod apply;
mod ble;
mod decoded_events;
mod radio;
mod redaction;
mod subscribed_read;
mod subscriptions;
mod unlock;

/// The deterministic seed source of the tests: the plain imports of the masked fixtures draw their seeds from it.
static SEEDS: DeterministicSeeds = DeterministicSeeds::new(1);

static KIT: Kit = Kit::new(&[&TOYPACKET]).with_seed_source(&SEEDS);

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toypacket")
}

/// The extensions of toypacket's byte files.
const EXTS: &[&str] = &["tpimg", "tpc", "tps", "tpn", "tpk"];
/// The extensions of the files that hold a TP-1 image (the named file `tpn` holds none).
const IMAGE_EXTS: &[&str] = &["tpimg", "tpc", "tps"];

/// Every generic conformance check over `conformance/toypacket/`, through the shared runner. toypacket has no
/// normalisation cases; its own check rules report findings with a pack-specific code.
/// ADR 0033 WP6 (capability F38): the plain and the lossless export of every fixture validates against the generated
/// document schema of its format, and every invalid case of `conformance/toypacket/schema/` is refused with exactly its
/// expected violations (path and keyword).
#[test]
fn every_fixture_export_validates_and_every_invalid_case_is_refused() {
    let s = rigpack_conformance::schema::run(&KIT, &root(), EXTS);
    assert!(s.exports >= 20, "{s:?}");
    assert!(s.cases >= 8, "{s:?}");
}

#[test]
fn the_shared_runner_passes_over_every_toypacket_fixture() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.edit_files >= 10, "{} edit files", s.edit_files);
    assert!(s.files >= 5 && s.mutants > 0 && s.documents > 0, "{s:?}");
    assert_eq!(s.normalisation, 0);
    assert!(s.manifest > 100, "{} manifest entries", s.manifest);
    let pack_specific: usize = s
        .findings
        .iter()
        .filter(|(code, _)| code.starts_with("tp-"))
        .map(|(_, n)| n)
        .sum();
    assert!(
        pack_specific >= 4,
        "{pack_specific} findings with a pack-specific code"
    );
}

/// WP1 (capability row F24): the container sum of every container fixture is the sum of the stored body plus the
/// suffix that the spec declares (and the file does not store). The shared runner checks parse -> build and
/// export -> import -> build for every fixture; this adds the fact of the row.
#[test]
fn the_container_sum_includes_the_declared_suffix_over_the_container_fixtures() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.files >= 5 && s.documents > 0, "{s:?}");
    let decl = &tp_spec().format("tp_container").unwrap().checksums[0];
    let suffix =
        rigpack_codec::format::walker::from_hex(decl.suffix_hex.as_deref().unwrap()).unwrap();
    assert!(!suffix.is_empty());
    let sum = |b: &[u8]| b.iter().fold(0u16, |a, &x| a.wrapping_add(u16::from(x)));
    let head = seal::header_size(tp_spec());
    let mut seen = 0;
    for entry in fs::read_dir(root().join("files")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("tpc") {
            continue;
        }
        let bytes = fs::read(&path).unwrap();
        let stored = u16::from_le_bytes([bytes[14], bytes[15]]);
        assert_eq!(
            stored,
            sum(&bytes[head..]).wrapping_add(sum(&suffix)),
            "{path:?}"
        );
        assert_ne!(stored, sum(&bytes[head..]), "{path:?}");
        let parsed = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{path:?}");
        let doc = export(&parsed, ExportMode::Lossless);
        let secrets = SecretsSource::Original(parsed.secrets());
        assert_eq!(import_with(&KIT, &doc, secrets).unwrap(), bytes, "{path:?}");
        seen += 1;
    }
    assert!(seen >= 2, "{seen} container fixtures");
}

/// WP1 (capability row F30): the stored header byte of every sealed fixture is the u8 wrapping sum of the declared
/// header range (a fixed length, outside which the sum is stored), and the codec writes it: the shared runner checks
/// parse -> build and export -> import -> build; this adds the fact of the row, an edit inside the range and a damaged
/// sum.
#[test]
fn the_sealed_header_sum_is_the_u8_sum_of_the_declared_range_over_the_sealed_fixtures() {
    let s = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    assert!(s.files >= 5 && s.documents > 0 && s.mutants > 0, "{s:?}");
    let decl = &tp_spec().format("tp_sealed").unwrap().checksums[0];
    assert_eq!(
        (decl.kind.as_str(), decl.length, decl.end),
        ("sum8", Some(7), 0)
    );
    let mut seen = 0;
    for (_, path) in fixtures(&root().join("files"), &["tps"]) {
        let bytes = fs::read(&path).unwrap();
        assert_eq!(
            bytes[7],
            bytes[..7].iter().fold(0u8, |a, &x| a.wrapping_add(x)),
            "{path:?}"
        );
        let parsed = KIT.parse(&bytes).unwrap();
        assert_eq!(KIT.build(&parsed).unwrap(), bytes, "{path:?}");
        // an edit inside the range: the build writes the sum that verifies
        let mut doc = export(&parsed, ExportMode::Lossless);
        doc["container"]["mode"] = json!(9);
        let edited = import_with(&KIT, &doc, SecretsSource::Original(parsed.secrets())).unwrap();
        assert_eq!(edited[6], 9);
        assert_eq!(
            edited[7],
            edited[..7].iter().fold(0u8, |a, &x| a.wrapping_add(x))
        );
        assert!(KIT.parse(&edited).is_ok());
        seen += 1;
    }
    assert!(seen >= 2, "{seen} sealed fixtures");
    // the damaged sum is a parse error at the stored byte, in the header region
    let bad = fs::read(root().join("check/bad_sealed_sum.tps")).unwrap();
    let e = KIT.parse(&bad).unwrap_err();
    let l = e.location().unwrap();
    assert_eq!((l.offset, l.region.as_str()), (7, "tp_sealed.header"));
}

/// No output but the secrets document holds the pin: not the documents (JSON or YAML), an error, the debug text of
/// the secrets or a finding.
/// The results of every toypacket fixture (detect, info, regions, dump, diff) follow their kit schemas, through the
/// shared results runner.
#[test]
fn the_results_of_every_toypacket_fixture_follow_their_schemas() {
    let s = rigpack_conformance::results::run(&KIT, &root());
    assert!(s.fixtures >= 5 && s.dumps >= s.fixtures, "{s:?}");
    assert!(s.same_diffs == s.fixtures && s.differing_diffs > 0, "{s:?}");
}

#[test]
fn no_output_holds_the_pin() {
    for (name, path) in fixtures(&root().join("files"), IMAGE_EXTS) {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let doc = export(&parsed, ExportMode::Lossless);
        // the refusal of an import without secrets (the shared runner checks that it names the redaction)
        let e = import_with(&KIT, &doc, SecretsSource::Refuse)
            .unwrap_err()
            .to_string();
        let pin = sidecar(&path, "secrets.json")["secrets"]["settings.pin"].to_string();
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
    assert_eq!(import_with(&KIT, &doc, secrets()).unwrap(), c);
    // without the stream the container is rebuilt in the canonical encoding: other bytes, the same image
    let mut plain = doc.clone();
    plain["container"]
        .as_object_mut()
        .unwrap()
        .remove("stream_hex");
    let canonical = import_with(&KIT, &plain, secrets()).unwrap();
    assert_ne!(canonical, c);
    assert_eq!(
        seal::unseal(tp_spec(), &canonical).unwrap().image,
        seal::unseal(tp_spec(), &c).unwrap().image
    );
    // a stream that does not decode to the image of the document is refused
    let mut wrong = doc;
    wrong["container"]["stream_hex"] = json!(stream.replacen("0", "1", 1) + "00");
    assert!(import_with(&KIT, &wrong, secrets()).is_err());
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
    for (name, path) in fixtures(&root().join("files"), IMAGE_EXTS) {
        let bytes = fs::read(&path).unwrap();
        let image = match path.extension().and_then(|e| e.to_str()) {
            Some("tpc") => seal::unseal(tp_spec(), &bytes).unwrap().image,
            Some("tps") => seal::unseal_image(tp_spec(), &bytes).unwrap().to_vec(),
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

/// The table edit cases `conformance/toypacket/edits/` (positions, ids, sorting, every delete policy, both move
/// modes, `min_live` and every derived kind) through the shared edit runner.
#[test]
fn the_edit_cases_replay_through_kit_edit() {
    let s = rigpack_conformance::edits::run(&KIT, &root());
    assert!(s.applied >= 8 && s.refused >= 2, "{s:?}");
    for kind in [
        "add",
        "delete",
        "move",
        "position",
        "id",
        "sort",
        "refuse",
        "clear",
        "drop",
        "gap",
        "fallback",
        "follow",
        "stay",
        "min_live",
        "derived-count",
        "derived-copy",
        "derived-member_at",
        "derived-compare",
        "derived-class_bitmap",
        "derived-referenced",
        "derived-stale",
        "capacity",
        "table-full",
        "members-over-count",
        "fallback-member",
        "min-members",
        "tag",
    ] {
        assert!(
            s.covers.get(kind).copied().unwrap_or(0) > 0,
            "{kind}: {s:?}"
        );
    }
}

/// The edit API cases `conformance/toypacket/api_edits/` (a set in place, a set that creates, deletes, settings, the
/// refusals and the field dependency rules: a refused locked field, an applied edit once its condition holds and an
/// edit that fires side effects) through the shared api edit runner.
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
        "dependency-refused",
        "dependency-applied",
        "dependency-effects",
        "capacity",
        "table-full",
        "members-over-count",
        "fallback-member",
        "min-members",
        "tag",
        "clear",
    ] {
        assert!(
            s.covers.get(kind).copied().unwrap_or(0) > 0,
            "{kind}: {s:?}"
        );
    }
    // the delete that clears a reference fires the referrer's effects (F41), and a locked companion refuses it
    for case in ["delete_clear_effects", "delete_clear_locked"] {
        assert!(
            root()
                .join("api_edits")
                .join(format!("{case}.json"))
                .is_file(),
            "{case}"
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
fn explain_equals_check_over_the_toypacket_gate_corpus() {
    use rigpack_pack_toypacket::gate::TpGate;
    let n = rigpack_conformance::replay_explain::<TpGate>(&root().join("gate/corpus.json"));
    assert!(
        n.configured > 100 && n.read_empty > 0 && n.write_empty > 0,
        "{n:?}"
    );
    assert_eq!(n.mismatches, 0);
}

/// The lookup cases of `conformance/toypacket/lookup/` through the lookup module and the verdict glue of rigpack-io
/// (ADR 0031).
#[test]
fn the_lookup_cases_replay_through_the_lookup_module_and_the_verdict_glue() {
    use rigpack_pack_toypacket::gate::TpGate;
    use rigpack_proto::GatePack;
    let explain = |pack: &str, frame: &[u8]| {
        (pack == TpGate::ID).then(|| rigpack_io::explain::gate_verdicts::<TpGate>(frame))
    };
    let s = rigpack_conformance::lookup::run(&KIT, &root(), &explain);
    assert!(s.cases >= 15 && s.errors >= 5 && s.failures == 0, "{s:?}");
    for c in [
        "describe-admitted",
        "describe-denied",
        "describe-opt-in",
        "describe-not-admitted",
    ] {
        assert!(s.covers.contains_key(c), "{c}: {s:?}");
    }
}

/// The port cases of `conformance/toypacket/ports/` through `classify_ports` and `link_settings` over this pack
/// (ADR 0031 step 2).
#[test]
fn the_port_cases_replay_over_this_pack() {
    let packs = [rigpack_proto::LinkPack {
        id: "toypacket",
        spec: tp_spec(),
    }];
    let s = rigpack_conformance::ports::run(&packs, &root());
    assert!(s.cases >= 8 && s.errors >= 5 && s.failures == 0, "{s:?}");
    for c in [
        "class-excluded",
        "unclassified",
        "request-error",
        "unsupported",
        "unknown-pack",
    ] {
        assert!(s.covers.contains_key(c), "{c}: {s:?}");
    }
}

// ---------------------------------------------------------------------------------------------------- F34: names

fn named(name: &str) -> (Vec<u8>, Value) {
    let bytes = fs::read(root().join("files").join(format!("{name}.tpn"))).unwrap();
    let doc = export(&KIT.parse(&bytes).unwrap(), ExportMode::Lossless);
    (bytes, doc)
}

fn rebuild(doc: &Value, original: &[u8]) -> Result<Vec<u8>, String> {
    let secrets = SecretsSource::Original(KIT.parse(original).unwrap().secrets());
    import_with(&KIT, doc, secrets).map_err(|e| e.to_string())
}

/// With every member's group replaced by `f(group)`.
fn with_groups(doc: &Value, f: impl Fn(&Value) -> Value) -> Value {
    let mut d = doc.clone();
    for m in d["members"].as_array_mut().unwrap() {
        m["group"] = f(&m["group"]);
    }
    d
}

#[test]
fn the_export_shows_each_members_group_as_index_and_name() {
    let (_, doc) = named("named_a");
    let groups: Vec<(i64, Value)> = doc["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| {
            (
                m["group"]["index"].as_i64().unwrap(),
                m["group"]["name"].clone(),
            )
        })
        .collect();
    assert_eq!(
        groups,
        [
            (0, json!("Alpha")),
            (2, json!("Chuck")),
            (255, Value::Null),
            (1, json!("Bravo")),
            (3, json!("Delta")),
        ]
    );
    // the plain export is the same, and the lists of the image keep their plain integers
    assert_eq!(
        doc["members"][0]["group"],
        json!({"index": 0, "name": "Alpha"})
    );
    let image = KIT
        .parse(&fs::read(root().join("files/image_d_lists.tpimg")).unwrap())
        .unwrap();
    assert!(export(&image, ExportMode::Plain)["lists"][0]["members"][0].is_number());
}

#[test]
fn an_import_by_index_by_name_or_both_builds_the_same_bytes() {
    let (bytes, doc) = named("named_a");
    type Form = Box<dyn Fn(&Value) -> Value>;
    let forms: [(&str, Form); 4] = [
        ("integer", Box::new(|g| g["index"].clone())),
        ("index", Box::new(|g| json!({"index": g["index"]}))),
        ("name", Box::new(|g| json!({"name": g["name"]}))),
        ("both", Box::new(|g| g.clone())),
    ];
    for (form, f) in forms {
        assert_eq!(
            rebuild(&with_groups(&doc, f), &bytes).unwrap(),
            bytes,
            "{form}"
        );
    }
    // a name is exact and case-sensitive
    let e = rebuild(
        &with_groups(
            &doc,
            |g| json!({"name": g["name"].as_str().map(str::to_uppercase)}),
        ),
        &bytes,
    );
    assert!(e.unwrap_err().contains("unknown"));
}

#[test]
fn an_index_decides_when_two_groups_share_a_name() {
    let (bytes, doc) = named("named_dup");
    // the export carries both groups with the same name; the lossless export imports to the same bytes
    assert_eq!(doc["groups"][0]["name"], doc["groups"][1]["name"]);
    assert_eq!(rebuild(&doc, &bytes).unwrap(), bytes);
    let by_index = with_groups(&doc, |g| json!({"index": g["index"]}));
    assert_eq!(rebuild(&by_index, &bytes).unwrap(), bytes);
    // a name alone is ambiguous
    let shared = with_groups(&doc, |g| json!({"name": g["name"]}));
    let e = rebuild(&shared, &bytes).unwrap_err();
    assert!(e.contains("ambiguous"), "{e}");
}

#[test]
fn unknown_ambiguous_and_contradicting_references_name_the_record_field_and_path() {
    let (bytes, doc) = named("named_a");
    let (dup_bytes, dup) = named("named_dup");
    let set = |d: &Value, v: Value| {
        let mut d = d.clone();
        d["members"][2]["group"] = v;
        d
    };
    let cases = [
        (
            set(&doc, json!({"name": "Nobody"})),
            &bytes,
            "unknown",
            "Nobody",
        ),
        (set(&doc, json!(9)), &bytes, "unknown", "9"),
        (
            set(&dup, json!({"name": "Mike"})),
            &dup_bytes,
            "ambiguous",
            "Mike",
        ),
        (
            set(&doc, json!({"index": 0, "name": "Bravo"})),
            &bytes,
            "contradicting",
            "Bravo",
        ),
        (
            set(&doc, json!({"index": 255, "name": "Alpha"})),
            &bytes,
            "contradicting",
            "Alpha",
        ),
    ];
    for (d, original, what, text) in cases {
        let e = rebuild(&d, original).unwrap_err();
        assert!(e.contains(what), "{e}");
        assert!(
            e.contains("tp.member")
                && e.contains("tp.member.group")
                && e.contains("members.2.group"),
            "{e}"
        );
        assert!(!e.contains(text) || text == "9", "{e}");
    }
}

#[test]
fn the_edit_api_works_on_the_named_file() {
    use rigpack_codec::edit_api::{channel_lists, channels_get};
    let lists = channel_lists(&KIT, "toypacket").unwrap();
    assert_eq!(lists.len(), 7);
    assert!(lists.iter().any(|l| l.list == "tp.groups"));
    let (bytes, _) = named("named_a");
    let parsed = KIT.parse(&bytes).unwrap();
    let got = channels_get(&KIT, &parsed, "tp.groups").unwrap();
    assert_eq!(got.count, 4);
    // an edit that touches a group keeps the members' references by name in the document it returns
    let set = rigpack_codec::edit_api::channels_set(
        &KIT,
        &parsed,
        "tp.groups",
        1,
        &json!({"name": "Bravo2"}),
    )
    .unwrap();
    assert!(set.outcome.applied);
    let doc = set.outcome.document.unwrap();
    assert_eq!(
        doc["members"][3]["group"],
        json!({"index": 1, "name": "Bravo2"})
    );
}

/// The changed keys of an add to an id list hold the id key once, also when the engine assigned the id, and equal those
/// of a set that creates the same entry under the same id.
#[test]
fn an_add_to_an_id_list_reports_the_assigned_id_among_the_changed_keys() {
    use rigpack_codec::edit_api::{channels_add, channels_set};
    let bytes = fs::read(root().join("files/image_d_lists.tpimg")).unwrap();
    let parsed = KIT.parse(&bytes).unwrap();
    let values = json!({"members": [1, 2], "name": "Aaa", "priority": 2});
    let added = channels_add(&KIT, &parsed, "tp.lists", &values, None).unwrap();
    assert!(added.outcome.applied);
    let id = added.slot.expect("the assigned id");
    let id_key = "id".to_owned();
    assert_eq!(added.changed.iter().filter(|k| **k == id_key).count(), 1);
    let set = channels_set(&KIT, &parsed, "tp.lists", id, &values).unwrap();
    let (mut a, mut b) = (added.changed.clone(), set.changed.clone());
    a.sort();
    b.sort();
    assert_eq!(a, b);
    assert_eq!(added.outcome.bytes, set.outcome.bytes);
    // an add with a place has the id key once, too
    let at = channels_add(&KIT, &parsed, "tp.lists", &values, Some(4)).unwrap();
    assert_eq!(at.changed.iter().filter(|k| **k == id_key).count(), 1);
}

/// WP5 (capability row F37): the masked fixtures are part of the shared run (its summary counts them), each stores
/// the seeds the generator fixed, the stored bytes differ from the plain text, and the plain import with the
/// deterministic seed source gives a file with other seeds that parses to the same plain values.
#[test]
fn the_masked_fixtures_are_counted_by_the_shared_run_and_re_masked_with_a_fresh_seed_on_a_plain_import(
) {
    let all = rigpack_conformance::files::run(&KIT, &root(), EXTS);
    let masked = fixtures(&root().join("files"), &["tpk"]);
    assert!(masked.len() >= 2, "{} masked fixtures", masked.len());
    let others = fixtures(&root().join("files"), &["tpimg", "tpc", "tps", "tpn"]);
    assert_eq!(all.files, masked.len() + others.len(), "{all:?}");
    for (name, path) in masked {
        let bytes = fs::read(&path).unwrap();
        let parsed = KIT.parse(&bytes).unwrap();
        let lossless = export(&parsed, ExportMode::Lossless);
        let plain = export(&parsed, ExportMode::Plain);
        assert!(plain["settings"].get("callsign_seed").is_none(), "{name}");
        let seed = lossless["settings"]["callsign_seed"].as_str().unwrap();
        assert_eq!(seed.len(), 8, "{name}");
        assert_eq!(hex(&bytes[16..20]), seed, "{name}");
        let text = plain["settings"]["callsign"].as_str().unwrap();
        assert!(
            !bytes.windows(text.len()).any(|w| w == text.as_bytes()),
            "{name}"
        );
        let rebuilt = import_with(&KIT, &plain, SecretsSource::Original(parsed.secrets())).unwrap();
        assert_ne!(&rebuilt[16..20], &bytes[16..20], "{name}: a fresh seed");
        let again = export(&KIT.parse(&rebuilt).unwrap(), ExportMode::Plain);
        assert_eq!(again["settings"], plain["settings"], "{name}");
    }
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// ADR 0046 D4: the schema of a tagged field lists all its references; an untagged field keeps `x-reference`.
#[test]
fn the_schema_of_a_tagged_field_lists_every_reference() {
    let schema = KIT
        .document_schema(Some("toypacket"), "tp_image", false, None)
        .unwrap();
    let target = &schema["properties"]["crews"]["items"]["properties"]["crew"]["items"]
        ["properties"]["target"];
    assert!(target.get("x-reference").is_none(), "{target}");
    assert_eq!(
        target["x-references"],
        serde_json::json!([
            {"key": "tp.r_crew_mark", "table": "tp.marks", "base": 0, "tag": {"field": "kind", "value": 0}},
            {"key": "tp.r_crew_spot", "table": "tp.spots", "base": 0, "tag": {"field": "kind", "value": 1}},
        ])
    );
}

/// The teams table: an unordered member collection (a bitmap) and a reference that refuses a delete.
#[test]
fn a_team_column_returns_the_references_of_its_members_and_its_lead() {
    let base = std::fs::read(root().join("files/image_d_teams.tpimg")).unwrap();
    let parsed = KIT.parse(&base).unwrap();
    let got = serde_json::to_value(
        rigpack_codec::edit_api::channels_get(&KIT, &parsed, "tp.teams").unwrap(),
    )
    .unwrap();
    let column = |key: &str| {
        got["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["key"] == key)
            .unwrap()
            .clone()
    };
    assert_eq!(
        column("members")["references"],
        serde_json::json!([{"list": "tp.marks", "base": 0, "none": []}])
    );
    assert_eq!(
        column("lead")["references"],
        serde_json::json!([{"list": "tp.marks", "base": 0, "none": [255]}])
    );
    assert_eq!(column("members")["type"], "bitmap");
    assert_eq!(got["entries"][0]["members"], serde_json::json!([0, 1, 3]));
}

/// ADR 0046 D4: a member record with a tag and no target is a request error that names both fields, and the file is
/// not changed.
#[test]
fn a_tagged_member_without_its_target_is_refused() {
    let base = std::fs::read(root().join("files/image_d_tagged.tpimg")).unwrap();
    let parsed = KIT.parse(&base).unwrap();
    let values = json!({"crew": [{"kind": 1}]});
    let e = rigpack_codec::edit_api::channels_set(&KIT, &parsed, "tp.crews", 0, &values)
        .unwrap_err()
        .to_string();
    assert!(e.contains("kind") && e.contains("target"), "{e}");
}
