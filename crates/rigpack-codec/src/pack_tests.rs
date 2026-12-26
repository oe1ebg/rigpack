//! Unit tests of the pack interface and of the lossless round trip, secrets and diff through a [`Kit`] with the demo
//! pack.

use serde_json::{json, Value};

use super::*;
use crate::diff::DiffOptions;
use crate::document::{ExportMode, ExportOptions};
use crate::secrets::{Secrets, SecretsSource};
use crate::testkit::{demo_image, demo_image_v2, DemoPack, DEMO};

static KIT: Kit = Kit::new(&[&DEMO]);

fn export(bytes: &[u8]) -> (Parsed, Value) {
    let p = KIT.parse(bytes).unwrap();
    let doc = p.export(ExportOptions::default()).unwrap();
    (p, doc)
}

#[test]
fn the_demo_kit_validates_and_describes_itself() {
    KIT.validate().unwrap();
    assert_eq!(KIT.packs().len(), 1);
    assert!(KIT.pack("demo").is_some() && KIT.pack("nope").is_none());
    let d = &KIT.descriptors()[0];
    assert_eq!(d["id"], "demo");
    assert_eq!(d["formats"][0]["key"], "demo_image");
    assert_eq!(d["formats"][0]["layouts"], json!(["image", "v2"]));
    assert_eq!(d["field_types"], json!(["demo_tone"]));
    assert_eq!(d["check_rules"].as_array().unwrap().len(), 5);
    assert_eq!(format!("{KIT:?}"), "[\"demo\"]");
}

struct Twin(&'static str);
impl Pack for Twin {
    fn id(&self) -> &'static str {
        self.0
    }
    fn display_name(&self) -> &'static str {
        "Twin"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        DEMO.formats()
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
}

struct NoTypes;
impl Pack for NoTypes {
    fn id(&self) -> &'static str {
        "notypes"
    }
    fn display_name(&self) -> &'static str {
        "No types"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        DEMO.formats()
    }
}

struct NoFormats;
impl Pack for NoFormats {
    fn id(&self) -> &'static str {
        "noformats"
    }
    fn display_name(&self) -> &'static str {
        "No formats"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        &[]
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
}

struct UnknownKey;
impl Format for UnknownKey {
    fn key(&self) -> &'static str {
        "not_in_spec"
    }
    fn detect(&self, _: &[u8]) -> Option<Detected> {
        None
    }
    fn parse(&self, _: Detected, _: &[u8]) -> Result<Parsed> {
        Err(Error::Unsupported("parse"))
    }
}
static UNKNOWN: UnknownKey = UnknownKey;
static BAD_FORMATS: [&dyn Format; 1] = [&UNKNOWN];
static DUP_FORMATS: [&dyn Format; 2] = [&crate::testkit::DemoFormat, &crate::testkit::DemoFormat];

struct BadFormats(&'static [&'static dyn Format]);
impl Pack for BadFormats {
    fn id(&self) -> &'static str {
        "badformats"
    }
    fn display_name(&self) -> &'static str {
        "Bad formats"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        self.0
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
}

struct CodeRule;
impl CheckRule for CodeRule {
    fn key(&self) -> &'static str {
        "x"
    }
    fn code(&self) -> &'static str {
        "not-a-code"
    }
    fn run(&self, _: &Ctx) -> Vec<crate::check::Finding> {
        Vec::new()
    }
}
static CODE_RULE: CodeRule = CodeRule;
static CODE_RULES: [&dyn CheckRule; 1] = [&CODE_RULE];
struct BadRules;
impl Pack for BadRules {
    fn id(&self) -> &'static str {
        "badrules"
    }
    fn display_name(&self) -> &'static str {
        "Bad rules"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        DEMO.formats()
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
    fn check_rules(&self) -> &'static [&'static dyn CheckRule] {
        &CODE_RULES
    }
}

/// The demo spec with the code of every rule of check.json replaced (the file defines one other code only).
struct GhostCodes(&'static Spec);
impl Pack for GhostCodes {
    fn id(&self) -> &'static str {
        "ghost"
    }
    fn display_name(&self) -> &'static str {
        "Ghost codes"
    }
    fn spec(&self) -> &'static Spec {
        self.0
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        DEMO.formats()
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
}

fn demo_spec_with_code(code: &str) -> &'static Spec {
    let mut check: Value =
        serde_json::from_str(include_str!("../testdata/demo/check.json")).unwrap();
    check["codes"] = json!([{"key": "other", "severities": ["error"], "summary": "s", "doc": "d", "evidence": "E", "source": ["capture"]}]);
    check["rules"][0]["code"] = json!(code);
    let text: &'static str = Box::leak(check.to_string().into_boxed_str());
    let file = |n: &'static str, t: &'static str| (n, t);
    let files: &'static [(&'static str, &'static str)] = Box::leak(Box::new([
        file("fields.json", include_str!("../testdata/demo/fields.json")),
        file("enums.json", include_str!("../testdata/demo/enums.json")),
        file(
            "undecoded.json",
            include_str!("../testdata/demo/undecoded.json"),
        ),
        file("check.json", text),
        file(
            "normalisation.json",
            include_str!("../testdata/demo/normalisation.json"),
        ),
        file(
            "version.json",
            include_str!("../testdata/demo/version.json"),
        ),
    ]));
    Box::leak(Box::new(Spec::new(files).unwrap()))
}

#[test]
fn a_check_json_rule_needs_a_generic_or_a_defined_code() {
    let bad: &'static GhostCodes =
        Box::leak(Box::new(GhostCodes(demo_spec_with_code("ghost-code"))));
    let kit: &'static [&'static dyn Pack] = Box::leak(Box::new([bad as &dyn Pack]));
    let m = invalid(Kit::new(kit));
    assert!(m.contains("check.json") && m.contains("ghost-code"), "{m}");
    let ok: &'static GhostCodes = Box::leak(Box::new(GhostCodes(demo_spec_with_code("structure"))));
    let kit: &'static [&'static dyn Pack] = Box::leak(Box::new([ok as &dyn Pack]));
    Kit::new(kit).validate().expect("a generic code is fine");
}

fn invalid(kit: Kit) -> String {
    match kit.validate() {
        Err(Error::Spec(m)) => m,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_bad_kit_is_refused() {
    static A: Twin = Twin("demo");
    static DUP: [&dyn Pack; 2] = [&DEMO, &A];
    assert!(invalid(Kit::new(&DUP)).contains("listed twice"));
    static NT: NoTypes = NoTypes;
    static P1: [&dyn Pack; 1] = [&NT];
    assert!(invalid(Kit::new(&P1)).contains("nobody registers: demo_tone"));
    static NF: NoFormats = NoFormats;
    static P2: [&dyn Pack; 1] = [&NF];
    assert!(invalid(Kit::new(&P2)).contains("has no Format"));
    static BF: BadFormats = BadFormats(&BAD_FORMATS);
    static P3: [&dyn Pack; 1] = [&BF];
    assert!(invalid(Kit::new(&P3)).contains("not in fields.json"));
    static DF: BadFormats = BadFormats(&DUP_FORMATS);
    static P4: [&dyn Pack; 1] = [&DF];
    assert!(invalid(Kit::new(&P4)).contains("listed twice"));
    static BR: BadRules = BadRules;
    static P5: [&dyn Pack; 1] = [&BR];
    assert!(invalid(Kit::new(&P5)).contains("not-a-code"));
}

#[test]
fn both_layouts_parse_and_build_byte_identical() {
    for (img, layout) in [(demo_image(), "image"), (demo_image_v2(), "v2")] {
        let p = KIT.parse(&img).unwrap();
        assert_eq!(p.detected().layout, layout);
        assert_eq!(p.detected().pack, "demo");
        assert_eq!(KIT.build(&p).unwrap(), img, "{layout}");
        assert_eq!(p.info().unwrap()["version"], 1);
    }
}

#[test]
fn the_lossless_export_imports_and_builds_the_same_bytes() {
    for img in [demo_image(), demo_image_v2()] {
        let (p, doc) = export(&img);
        // through JSON text and through YAML text, so that the document survives its serialisations
        let via_json: Value = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        let via_yaml =
            crate::yaml::document_from_yaml(&crate::yaml::document_to_yaml(&doc)).unwrap();
        for d in [doc.clone(), via_json, via_yaml] {
            let opts = ImportOptions {
                secrets: SecretsSource::Original(p.secrets()),
                ..ImportOptions::default()
            };
            assert_eq!(KIT.import(&d, &opts).unwrap(), img);
        }
        // and a spare: the two layouts differ in their documents
        assert_eq!(doc["layout"], if img.len() == 80 { "image" } else { "v2" });
    }
}

#[test]
fn an_edit_in_the_document_changes_exactly_that_in_the_file() {
    let img = demo_image();
    let (p, mut doc) = export(&img);
    doc["channels"][1]["name"] = json!("NEW");
    doc["settings"]["level"] = json!(33);
    let opts = ImportOptions {
        secrets: SecretsSource::Original(p.secrets()),
        ..ImportOptions::default()
    };
    let out = KIT.import(&doc, &opts).unwrap();
    let diff: Vec<usize> = (0..80).filter(|&i| out[i] != img[i]).collect();
    assert_eq!(diff, [18, 44, 46, 48]);
    // the document of the new file shows the edit and nothing else
    let p2 = KIT.parse(&out).unwrap();
    let r = KIT.diff(&p, &p2, &DiffOptions::default()).unwrap();
    let paths: Vec<&str> = r.named.iter().map(|d| d.path.as_str()).collect();
    assert_eq!(paths, ["channels[index=1].name", "settings.level"]);
    assert!(r.ranges.is_empty(), "{:?}", r.ranges);
    assert!(r.differs());
}

#[test]
fn secrets_are_redacted_in_every_export_and_a_lossless_export_has_a_secrets_document() {
    let img = demo_image();
    let p = KIT.parse(&img).unwrap();
    for mode in [ExportMode::Lossless, ExportMode::Plain] {
        let doc = p.export(ExportOptions { mode }).unwrap();
        assert_eq!(
            doc["settings"]["pin"],
            json!({"redacted": true}),
            "{mode:?}"
        );
        let text = serde_json::to_string(&doc).unwrap() + &crate::yaml::document_to_yaml(&doc);
        assert!(!text.contains("1234"), "the PIN is in the export: {text}");
        assert!(!text.contains("09080706"), "the vault is in the export");
        let vault = doc["unknown_hex"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "vault")
            .unwrap();
        assert_eq!(vault["unknown_hex"], json!({"redacted": true}));
    }
    let s = p.secrets_document().unwrap();
    assert_eq!(s["secrets"]["settings.pin"], 1234);
    assert_eq!(
        s["secrets"]["unknown_hex[name=vault,offset=68].unknown_hex"],
        "09080706"
    );
    assert_eq!(s["radio"], "Demo");
    // Debug output shows paths only
    let text = format!(
        "{:?} {:?}",
        p.secrets(),
        SecretsSource::Original(p.secrets())
    );
    assert!(
        text.contains("settings.pin") && !text.contains("1234") && !text.contains("09080706"),
        "{text}"
    );
    assert_eq!(
        format!(
            "{:?} {:?}",
            SecretsSource::Refuse,
            SecretsSource::Document(s)
        ),
        "Refuse Document(..)"
    );
}

#[test]
fn import_case_1_a_secrets_document_is_merged() {
    let img = demo_image();
    let (p, doc) = export(&img);
    let opts = ImportOptions {
        secrets: SecretsSource::Document(p.secrets_document().unwrap()),
        ..ImportOptions::default()
    };
    assert_eq!(KIT.import(&doc, &opts).unwrap(), img);
    // a secrets document that lacks a path is refused, naming the path and no value
    let mut partial = p.secrets_document().unwrap();
    partial["secrets"]
        .as_object_mut()
        .unwrap()
        .remove("settings.pin");
    let opts = ImportOptions {
        secrets: SecretsSource::Document(partial),
        ..ImportOptions::default()
    };
    let e = KIT.import(&doc, &opts).unwrap_err().to_string();
    assert!(
        e.contains("settings.pin") && !e.contains("09080706") && !e.contains("1234"),
        "{e}"
    );
    // not a secrets document at all
    let bad = ImportOptions {
        secrets: SecretsSource::Document(json!({"x": 1})),
        ..ImportOptions::default()
    };
    assert!(KIT
        .import(&doc, &bad)
        .unwrap_err()
        .to_string()
        .contains("not a secrets document"));
}

#[test]
fn import_case_2_the_secrets_come_from_an_original_file() {
    let img = demo_image();
    let (p, mut doc) = export(&img);
    doc["settings"]["level"] = json!(60);
    let opts = ImportOptions {
        secrets: SecretsSource::Original(p.secrets()),
        ..ImportOptions::default()
    };
    let out = KIT.import(&doc, &opts).unwrap();
    assert_eq!(out[18], 60);
    assert_eq!(
        &out[16..18],
        &img[16..18],
        "the PIN comes from the original"
    );
    assert_eq!(&out[68..72], &img[68..72], "so does the vault");
    // secrets of an original that has none for a redacted path: refused
    let e = KIT
        .import(
            &doc,
            &ImportOptions {
                secrets: SecretsSource::Original(Secrets::new()),
                ..ImportOptions::default()
            },
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("no secret value for 2 redacted path(s)"), "{e}");
}

#[test]
fn import_case_3_without_a_source_a_redacted_document_is_refused() {
    let (_, doc) = export(&demo_image());
    let e = KIT
        .import(&doc, &ImportOptions::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("2 redacted secret value(s)"), "{e}");
    assert!(e.contains("settings.pin"), "{e}");
    assert!(!e.contains("1234") && !e.contains("09080706"), "{e}");
}

#[test]
fn a_secret_in_clear_in_a_document_imports_without_a_source() {
    let img = demo_image();
    let p = KIT.parse(&img).unwrap();
    let mut doc = p.export(ExportOptions::default()).unwrap();
    crate::secrets::fill(&mut doc, &SecretsSource::Original(p.secrets())).unwrap();
    assert!(crate::secrets::markers(&doc).is_empty());
    assert_eq!(KIT.import(&doc, &ImportOptions::default()).unwrap(), img);
}

/// R20.5: one secret in clear and one redacted, imported without a source. The refusal names the redacted path and
/// holds no value, not the one in clear either.
#[test]
fn a_mixed_document_without_a_source_is_refused_at_the_redacted_path_without_any_value() {
    let img = demo_image();
    let (p, mut doc) = export(&img);
    doc["settings"]["pin"] = json!(1234); // the PIN in clear; the vault stays redacted
    assert_eq!(crate::secrets::markers(&doc).len(), 1);
    let e = KIT
        .import(&doc, &ImportOptions::default())
        .unwrap_err()
        .to_string();
    assert!(e.contains("1 redacted secret value(s)"), "{e}");
    assert!(e.contains("unknown_hex[name=vault,offset=68]"), "{e}");
    assert!(!e.contains("settings.pin"), "{e}");
    assert!(!e.contains("1234") && !e.contains("09080706"), "{e}");
    // with the original as the source the same document builds the original bytes
    let opts = ImportOptions {
        secrets: SecretsSource::Original(p.secrets()),
        ..ImportOptions::default()
    };
    assert_eq!(KIT.import(&doc, &opts).unwrap(), img);
}

/// R20.1 and R20.7: a secret given in clear is built into the file, and the export of that file holds the marker at
/// the field, in the plain and in the lossless mode, and not the value.
#[test]
fn an_export_of_a_file_built_from_a_secret_in_clear_holds_the_marker_not_the_value() {
    let img = demo_image();
    let (p, mut doc) = export(&img);
    crate::secrets::fill(&mut doc, &SecretsSource::Original(p.secrets())).unwrap();
    doc["settings"]["pin"] = json!(4321);
    let built = KIT.import(&doc, &ImportOptions::default()).unwrap();
    assert_ne!(built, img, "the built file holds the given value");
    let again = KIT.parse(&built).unwrap();
    assert_eq!(again.secrets().get("settings.pin"), Some(&json!(4321)));
    for mode in [ExportMode::Plain, ExportMode::Lossless] {
        let out = again.export(ExportOptions { mode }).unwrap();
        assert_eq!(
            out["settings"]["pin"],
            json!({"redacted": true}),
            "{mode:?}"
        );
        let text = serde_json::to_string(&out).unwrap() + &crate::yaml::document_to_yaml(&out);
        assert!(
            !text.contains("4321") && !text.contains("09080706"),
            "{mode:?}: {text}"
        );
    }
}

#[test]
fn import_finds_its_format_or_says_why_not() {
    let (p, doc) = export(&demo_image());
    let with = |f: &dyn Fn(&mut ImportOptions)| {
        let mut o = ImportOptions {
            secrets: SecretsSource::Original(p.secrets()),
            ..ImportOptions::default()
        };
        f(&mut o);
        o
    };
    assert!(KIT
        .import(&doc, &with(&|o| o.to = Some("demo_image".into())))
        .is_ok());
    assert!(matches!(
        KIT.import(&doc, &with(&|o| o.to = Some("other".into()))),
        Err(Error::Unsupported(_))
    ));
    assert!(KIT
        .import(&json!({}), &with(&|_| {}))
        .unwrap_err()
        .to_string()
        .contains("needs the target format"));
    assert!(matches!(
        KIT.import(&doc, &with(&|o| o.pack = Some("elsewhere".into()))),
        Err(Error::Unsupported(_))
    ));
    static TWO: [&dyn Pack; 2] = [&DEMO, &Twin("twin")];
    let two = Kit::new(&TWO);
    let mut o = with(&|o| o.pack = None);
    // the document names its pack ("demo")
    assert!(two.import(&doc, &o).is_ok());
    let mut anon = doc.clone();
    anon.as_object_mut().unwrap().remove("pack");
    let e = two.import(&anon, &o).unwrap_err().to_string();
    assert!(e.contains("name the pack"), "{e}");
    o.pack = Some("twin".into());
    assert!(two.import(&anon, &o).is_ok());
}

#[test]
fn detection_needs_exactly_one_format() {
    assert!(matches!(
        KIT.detect(b"nothing"),
        Err(Error::UnknownFormat(_))
    ));
    assert!(KIT.parse(&[0; 5]).is_err());
    static TWO: [&dyn Pack; 2] = [&DEMO, &Twin("twin")];
    let e = Kit::new(&TWO)
        .detect(&demo_image())
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("more than one format (demo/demo_image, twin/demo_image)"),
        "{e}"
    );
    let (p, f, d) = KIT.detect(&demo_image()).unwrap();
    assert_eq!(
        (p.id(), f.key(), d.layout.as_str()),
        ("demo", "demo_image", "image")
    );
    // a parsed file of a pack that the kit does not hold
    let mut stray = KIT.parse(&demo_image()).unwrap();
    stray = Parsed::new(
        {
            let mut d = stray.detected().clone();
            d.pack = "other".into();
            d
        },
        stray.bytes().to_vec(),
    );
    assert!(matches!(KIT.build(&stray), Err(Error::Request(_))));
    let mut nofmt = stray.detected().clone();
    nofmt.pack = "demo".into();
    nofmt.format = "other_format".into();
    assert!(matches!(
        KIT.build(&Parsed::new(nofmt, vec![])),
        Err(Error::Request(_))
    ));
}

#[test]
fn the_default_regions_are_the_spec_regions_of_the_detected_layout() {
    let f = crate::testkit::DemoFormat;
    let v2 = demo_image_v2();
    let r = f.regions(DEMO.spec(), &v2).unwrap();
    let keys: Vec<&str> = r.iter().map(|x| x.key.as_str()).collect();
    assert_eq!(
        keys,
        [
            "demo_image.header",
            "demo_image.settings",
            "demo_image.channels_v2",
            "demo_image.slot_v2",
            "demo_image.vault_v2",
            "demo_image.header_copy_v2"
        ]
    );
    assert!(f.regions(DEMO.spec(), b"x").is_err());
    // import and views have defaults too
    assert!(matches!(
        UnknownKey.import(&json!({}), &ImportOptions::default()),
        Err(Error::Unsupported(_))
    ));
    assert!(!UnknownKey.identify_loose(b"DEMO"));
}

#[test]
fn copies_are_written_equal_and_differences_are_found() {
    let s = DEMO.spec();
    let mut img = demo_image();
    assert!(crate::format::copy_mismatches(s, "demo_image", "image", &img).is_empty());
    img[75] ^= 0xFF;
    let m = crate::format::copy_mismatches(s, "demo_image", "image", &img);
    assert_eq!(
        m,
        [(
            "demo_image.header_copy".to_owned(),
            "demo_image.header".to_owned(),
            75
        )]
    );
    crate::format::apply_copies(s, "demo_image", "image", &mut img).unwrap();
    assert!(crate::format::copy_mismatches(s, "demo_image", "image", &img).is_empty());
    assert_eq!(crate::format::copy_pairs(s, "demo_image", "v2").len(), 1);
    // a file that ends inside a region
    assert!(crate::format::apply_copies(s, "demo_image", "image", &mut img[..70]).is_err());
    assert!(crate::format::copy_mismatches(s, "demo_image", "image", &img[..70]).is_empty());
    let mut short = vec![0u8; 74];
    assert!(crate::format::apply_copies(s, "demo_image", "image", &mut short).is_err());
}

#[test]
fn diffs_do_not_show_secret_values_and_report_bytes_by_offset_only() {
    let a = demo_image();
    let mut b = a.clone();
    b[69] = 0x55; // the vault: a secret region
    b[17] = 0x99; // the PIN
    b[28] = b'Z'; // a channel name
    let (pa, pb) = (KIT.parse(&a).unwrap(), KIT.parse(&b).unwrap());
    let r = KIT.diff(&pa, &pb, &DiffOptions::default()).unwrap();
    let text = serde_json::to_string(&r).unwrap();
    assert!(
        !text.contains("1234") && !text.contains("153"),
        "a secret value in a diff: {text}"
    );
    assert_eq!(r.named.len(), 2);
    assert_eq!(r.named[0].path, "channels[index=0].name");
    // the PIN is listed once, with the marker on both sides and no value
    assert_eq!(r.named[1].path, "settings.pin");
    assert_eq!(r.named[1].old, Some(json!({"redacted": true})));
    assert_eq!(r.named[1].new, Some(json!({"redacted": true})));
    // equal secrets give no row
    let same = KIT.diff(&pa, &pa, &DiffOptions::default()).unwrap();
    assert!(!same.differs());
    let at: Vec<(usize, &str)> = r
        .ranges
        .iter()
        .map(|x| (x.offset, x.region.as_str()))
        .collect();
    // the PIN lies in a decoded record that differs, so its bytes are explained as a whole; the vault is not
    assert_eq!(at, [(69, "demo_image.vault")]);
    // files of different layouts compare as documents only
    let v2 = KIT.parse(&demo_image_v2()).unwrap();
    let r2 = KIT.diff(&pa, &v2, &DiffOptions::default()).unwrap();
    assert!(r2.bytes_skipped.is_some() && r2.ranges.is_empty());
    assert!(r2.differs());
    // different packs
    static TWO: [&dyn Pack; 2] = [&DEMO, &Twin("twin")];
    let _ = Kit::new(&TWO);
    let mut other = pb.detected().clone();
    other.pack = "twin".into();
    let alien = Parsed::new(other, b.clone());
    assert!(KIT.diff(&pa, &alien, &DiffOptions::default()).is_err());
    let mut radio = pb.detected().clone();
    radio.radio = "Other".into();
    let moved = Parsed::new(radio, b).with_decoded(pb.decoded().unwrap().clone());
    assert!(KIT
        .diff(&pa, &moved, &DiffOptions::default())
        .unwrap_err()
        .to_string()
        .contains("different radios"));
}

#[test]
fn descriptor_of_a_pack_without_extras_has_empty_lists() {
    let d = Twin("bare").descriptor();
    assert_eq!(d["check_rules"], json!([]));
    let d = DemoPack.descriptor();
    rigpack_spec::schema::validate("pack.schema.json", &d, "demo").unwrap();
}

// ---------------------------------------------------------------------------- detection once, default build

use std::sync::atomic::{AtomicUsize, Ordering};

static DETECTS: AtomicUsize = AtomicUsize::new(0);

/// The demo format with a count of its detections and without an `import`.
struct Counting;
impl Format for Counting {
    fn key(&self) -> &'static str {
        crate::testkit::DemoFormat.key()
    }
    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        DETECTS.fetch_add(1, Ordering::SeqCst);
        crate::testkit::DemoFormat.detect(bytes)
    }
    fn parse(&self, detected: Detected, bytes: &[u8]) -> Result<Parsed> {
        crate::testkit::DemoFormat.parse(detected, bytes)
    }
}
static COUNTING: Counting = Counting;
static COUNTING_FORMATS: [&dyn Format; 1] = [&COUNTING];

struct CountingPack;
impl Pack for CountingPack {
    fn id(&self) -> &'static str {
        "demo"
    }
    fn display_name(&self) -> &'static str {
        "Counting"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        &COUNTING_FORMATS
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
}

#[test]
fn parse_does_not_detect_again_and_a_format_without_import_cannot_build() {
    static CP: CountingPack = CountingPack;
    static K: Kit = Kit::new(&[&CP]);
    let img = demo_image();
    let p = K.parse(&img).unwrap();
    assert_eq!(DETECTS.load(Ordering::SeqCst), 1);
    assert_eq!(p.detected().pack, "demo");
    assert!(matches!(K.build(&p), Err(Error::Unsupported(_))));
    // the check skips the round trip with a note
    let before = DETECTS.load(Ordering::SeqCst);
    let report = K.check(&img).unwrap();
    assert!(
        report
            .notes
            .iter()
            .any(|n| n.contains("round-trip skipped")),
        "{:?}",
        report.notes
    );
    assert!(DETECTS.load(Ordering::SeqCst) > before);
}

// ---------------------------------------------------------------------------- documents without document rules

struct NoDocRules;
impl Pack for NoDocRules {
    fn id(&self) -> &'static str {
        "demo"
    }
    fn display_name(&self) -> &'static str {
        "No document rules"
    }
    fn spec(&self) -> &'static Spec {
        DEMO.spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        DEMO.formats()
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        DEMO.field_types()
    }
}

#[test]
fn a_document_check_without_document_rules_says_so() {
    static P: NoDocRules = NoDocRules;
    static K: Kit = Kit::new(&[&P]);
    let (_, doc) = export(&demo_image());
    let text = serde_json::to_vec(&doc).unwrap();
    let report = K.check(&text).unwrap();
    assert_eq!(report.notes, [crate::pack::NO_DOCUMENT_CHECKS]);
    assert_eq!(
        crate::pack::NO_DOCUMENT_CHECKS,
        "no document checks for this pack"
    );
    assert!(report.findings.is_empty());
    assert!(report.format.is_none());
    // the demo pack has a document rule: no such note
    let report = KIT.check(&text).unwrap();
    assert!(report.notes.is_empty(), "{:?}", report.notes);
}

// ------------------------------------------------------------------------------------ defaults and conversion rules

mod defaults_and_rules {
    use serde_json::json;

    use crate::testkit::mini;

    fn kit_with(name: &str, f: impl FnOnce(&mut serde_json::Value)) -> crate::pack::Kit {
        mini::kit(vec![mini::pack("mini", mini::edit(mini::files(), name, f))])
    }

    #[test]
    fn a_valid_default_of_each_kind_passes() {
        let (kit, _) = mini::default_kit();
        kit.validate().unwrap();
    }

    #[test]
    fn a_default_that_does_not_fit_is_refused_naming_pack_and_field() {
        for (field, value, word) in [
            (2, json!(12), "outside the range"),
            (3, json!("zzz"), "does not encode"),
            (8, json!("toolong"), "does not encode"),
            (0, json!(5), "does not encode"),
        ] {
            let kit = kit_with("fields.json", |f| f["fields"][field]["default"] = value);
            let e = kit.validate().unwrap_err().to_string();
            let key = [
                "mini.header.magic",
                "mini.header.model",
                "mini.header.level",
                "mini.header.mode",
            ]
            .get(field)
            .copied()
            .unwrap_or("mini.row.tag");
            assert!(
                e.contains("pack mini") && e.contains(key) && e.contains(word),
                "{e}"
            );
        }
    }

    #[test]
    fn a_default_may_be_the_unset_value_of_its_field_and_no_other_value_outside_the_range() {
        let unset = |default: i64| {
            kit_with("fields.json", move |f| {
                f["schema_version"] = json!("1.4.0");
                f["fields"][2]["range"] = json!({"min": 1, "max": 9});
                f["fields"][2]["unset_value"] = json!(0);
                f["fields"][2]["default"] = json!(default);
            })
        };
        unset(0).validate().unwrap();
        let e = unset(10).validate().unwrap_err().to_string();
        assert!(
            e.contains("mini.header.level") && e.contains("outside the range"),
            "{e}"
        );
    }

    #[test]
    fn a_conversion_rule_is_checked_against_the_source_pack_when_it_is_in_the_kit() {
        let source = mini::pack("mini2", mini::files());
        let target = mini::pack("mini", mini::files());
        mini::kit(vec![target, source]).validate().unwrap();
        // without the source pack there is nothing to check
        mini::kit(vec![target]).validate().unwrap();
        let bad_format = mini::pack(
            "mini",
            mini::edit(mini::files(), "conversion.json", |c| {
                c["rules"][1]["source"]["format"] = json!("nope_image")
            }),
        );
        let e = mini::kit(vec![bad_format, source])
            .validate()
            .unwrap_err()
            .to_string();
        assert!(e.contains("from_mini2") && e.contains("nope_image"), "{e}");
        let bad_path = mini::pack(
            "mini",
            mini::edit(mini::files(), "conversion.json", |c| {
                c["rules"][1]["fields"][0]["from"] = json!("header.nonsense")
            }),
        );
        let e = mini::kit(vec![bad_path, source])
            .validate()
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("from_mini2") && e.contains("header.nonsense"),
            "{e}"
        );
    }
}

#[test]
fn embed_spec_takes_an_absolute_directory_from_a_compile_time_expression() {
    let spec = crate::embed_spec!(
        concat!(env!("CARGO_MANIFEST_DIR"), "/testdata/demo"),
        [
            "fields.json",
            "enums.json",
            "undecoded.json",
            "check.json",
            "normalisation.json",
            "version.json",
        ]
    )
    .expect("the demo spec is valid");
    assert_eq!(spec.fields.len(), crate::testkit::demo_spec().fields.len());
    assert!(spec.dictionary("normalisation.json").is_ok());
}

// ---- the notes of an import (ADR 0050)

mod import_notes {
    use std::sync::atomic::{AtomicBool, Ordering};

    use serde_json::json;

    use crate::document::ImportOptions;
    use crate::notes::{code, Note};
    use crate::testkit::mini;

    // one probe per test: the tests run in parallel, and a shared probe is a race
    static PROBE_NOTE: AtomicBool = AtomicBool::new(false);
    static PROBE_SEEDS: AtomicBool = AtomicBool::new(false);
    static SEEDS: crate::DeterministicSeeds = crate::DeterministicSeeds::new(3);

    fn note() -> Note {
        Note::new(
            code::REWRITTEN,
            "header.level",
            json!(1),
            json!(5),
            "rewritten",
        )
    }

    fn doc() -> serde_json::Value {
        let (kit, _) = mini::default_kit();
        let bytes = mini::image("M1", [(1, 0, b'a'); 4], [0; 4]);
        kit.parse(&bytes)
            .unwrap()
            .export(crate::ExportOptions::default())
            .unwrap()
    }

    #[test]
    fn a_format_note_comes_through_import_with_notes_and_the_bytes_equal_import() {
        let kit = mini::kit(vec![mini::pack_with_note(
            "mini",
            mini::files(),
            note(),
            &PROBE_NOTE,
        )]);
        let d = doc();
        let o = ImportOptions::default();
        let (bytes, notes) = kit.import_with_notes(&d, &o).unwrap();
        assert_eq!(notes, [note()]);
        assert_eq!(kit.import(&d, &o).unwrap(), bytes);
        // a refusal is the same refusal
        let bad = json!({"source": {"format": "mini_image"}, "pack": "mini"});
        assert_eq!(
            kit.import(&bad, &o).unwrap_err().to_string(),
            kit.import_with_notes(&bad, &o).unwrap_err().to_string()
        );
    }

    #[test]
    fn a_format_that_does_not_override_the_method_gives_no_notes_and_the_kit_seeds_are_handed_over()
    {
        let (kit, _) = mini::default_kit();
        let (_, notes) = kit
            .import_with_notes(&doc(), &ImportOptions::default())
            .unwrap();
        assert!(notes.is_empty());
        let seeded = mini::kit(vec![mini::pack_with_note(
            "mini",
            mini::files(),
            note(),
            &PROBE_SEEDS,
        )])
        .with_seed_source(&SEEDS);
        PROBE_SEEDS.store(false, Ordering::SeqCst);
        seeded
            .import_with_notes(&doc(), &ImportOptions::default())
            .unwrap();
        assert!(PROBE_SEEDS.load(Ordering::SeqCst));
    }
}
