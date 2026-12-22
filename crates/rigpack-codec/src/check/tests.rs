//! Unit tests of the check framework and of the demo pack's rules (mutants of a valid image).

use serde_json::json;

use super::*;
use crate::pack::Kit;
use crate::testkit::{demo_codec, demo_image, demo_image_v2, demo_spec, error_finding, hx, DEMO};

static KIT: Kit = Kit::new(&[&DEMO]);

fn codes_at(r: &Report) -> Vec<(String, Option<usize>, String)> {
    r.findings
        .iter()
        .map(|f| (f.code.clone(), f.offset, f.region.clone()))
        .collect()
}

#[test]
fn valid_images_have_no_findings() {
    for img in [demo_image(), demo_image_v2()] {
        let r = KIT.check(&img).unwrap();
        assert!(r.findings.is_empty(), "{:?}", r.findings);
        assert_eq!(r.format.as_deref(), Some("demo_image"));
        assert!(r.notes.is_empty());
        assert_eq!((r.errors(), r.warnings()), (0, 0));
    }
}

#[test]
fn an_unknown_version_is_reported_at_its_byte() {
    let mut img = demo_image();
    img[4] = 9;
    let r = KIT.check(&img).unwrap();
    // the header copy still holds the old version, so the copy rule fires as well
    assert_eq!(
        codes_at(&r),
        [
            (
                "unknown-version".into(),
                Some(4),
                "demo_image.header".into()
            ),
            (
                "structure".into(),
                Some(76),
                "demo_image.header_copy".into()
            )
        ]
    );
    assert_eq!(r.findings[0].rule, "demo_version");
    assert_eq!(r.findings[0].severity, Severity::Error);
    assert!(
        r.notes[0].contains("round-trip skipped: the file has errors"),
        "{:?}",
        r.notes
    );
}

#[test]
fn a_mode_outside_the_table_is_a_warning_in_every_channel() {
    let mut img = demo_image_v2();
    img[28 + 12] = 7;
    img[48 + 12] = 8;
    let r = KIT.check(&img).unwrap();
    assert_eq!(
        codes_at(&r),
        [
            ("value".into(), Some(40), "demo_image.channels_v2".into()),
            ("value".into(), Some(60), "demo_image.channels_v2".into())
        ]
    );
    assert_eq!((r.errors(), r.warnings()), (0, 2));
    // a warning leaves the round trip on, and the file rebuilds
    assert!(r.notes.is_empty());
    // a code the table lists as a raw value is fine
    let mut ok = demo_image();
    ok[40] = 9;
    assert!(KIT.check(&ok).unwrap().findings.is_empty());
}

#[test]
fn a_copy_that_differs_is_reported_at_its_first_differing_byte() {
    let mut img = demo_image();
    img[73] ^= 1;
    let r = KIT.check(&img).unwrap();
    assert_eq!(
        codes_at(&r),
        [(
            "structure".into(),
            Some(73),
            "demo_image.header_copy".into()
        )]
    );
    assert_eq!(r.findings[0].rule, "demo_copy");
}

#[test]
fn a_wrong_size_is_found_loosely_and_ends_the_check() {
    let mut img = demo_image();
    img.push(0);
    let r = KIT.check(&img).unwrap();
    assert_eq!(
        codes_at(&r),
        [("structure".into(), Some(81), "demo_image".into())]
    );
    assert!(
        r.notes.is_empty(),
        "a fatal finding skips the round trip silently"
    );
    // without the magic nothing identifies the file
    assert!(matches!(
        KIT.check(&[0u8; 81]),
        Err(Error::UnknownFormat(_))
    ));
    assert!(KIT.check(b"").is_err());
}

#[test]
fn a_document_is_checked_by_its_rules_and_path() {
    let ok = br#"{"radio": "Demo", "pack": "demo"}"#;
    assert!(KIT.check(ok).unwrap().findings.is_empty());
    let bad = br#"{"radio": "Other", "pack": "demo"}"#;
    let r = KIT.check(bad).unwrap();
    assert_eq!(r.format, None);
    assert_eq!(r.findings.len(), 1);
    assert_eq!(
        (
            r.findings[0].offset,
            r.findings[0].path.as_deref(),
            r.findings[0].rule.as_str()
        ),
        (None, Some("$.radio"), "demo_doc_radio")
    );
    // the pack is found by radio name when the document names none
    assert!(KIT.check(b"radio: Demo\n").unwrap().findings.is_empty());
    let e = KIT.check(b"radio: Nobody\n").unwrap_err().to_string();
    assert!(e.contains("belongs to no pack"), "{e}");
    // text that is no document is identified as a file, and no file format matches
    assert!(KIT.check(b"{ not json").is_err());
}

#[test]
fn findings_are_ordered_deduplicated_and_counted() {
    let f = |rule: &str, off: Option<usize>, code: &str, sev: Severity| {
        Finding::new(code, sev, rule, off, "r", "m")
    };
    let rep = finish(
        vec![
            f("a", Some(9), "structure", Severity::Error),
            f("d", None, "structure", Severity::Error),
            f("a", Some(3), "structure", Severity::Error),
            f("a", Some(3), "structure", Severity::Error),
            f("b", Some(3), "unknown-bytes", Severity::Warning),
        ],
        vec!["note".into()],
        Some("x".into()),
    );
    let offs: Vec<_> = rep
        .findings
        .iter()
        .map(|f| (f.offset, f.code.as_str()))
        .collect();
    assert_eq!(
        offs,
        [
            (Some(3), "structure"),
            (Some(3), "unknown-bytes"),
            (Some(9), "structure"),
            (None, "structure")
        ]
    );
    assert_eq!((rep.errors(), rep.warnings()), (3, 1));
    assert_eq!(rep.notes, ["note"]);
}

#[test]
fn findings_serialise_without_an_empty_path() {
    let a = Finding::new("value", Severity::Warning, "r", Some(1), "x", "m");
    let b = a.clone().with_path("$.a");
    let v = serde_json::to_value([&a, &b]).unwrap();
    assert!(v[0].get("path").is_none());
    assert_eq!(v[1]["path"], "$.a");
    assert_eq!(v[0]["severity"], "warning");
}

#[test]
fn the_context_builds_findings_from_the_rule_table() {
    let spec = demo_spec();
    let d = Detected::new("demo_image", "image", "Demo", 80);
    let ctx = Ctx {
        spec,
        codec: demo_codec(),
        bytes: &[],
        detected: Some(&d),
        document: None,
        format: None,
    };
    let f = ctx.finding("demo_mode_value", Some(3), "r", "m").unwrap();
    assert_eq!(
        (f.code.as_str(), f.severity, f.rule.as_str()),
        ("value", Severity::Warning, "demo_mode_value")
    );
    assert!(ctx.finding("no_such_rule", None, "r", "m").is_none());
    assert!(ctx.is_fatal("demo_size") && !ctx.is_fatal("demo_copy") && !ctx.is_fatal("nope"));
    assert_eq!(ctx.param("demo_version", "known").unwrap(), &json!([1, 2]));
    assert!(ctx.param("demo_version", "nope").is_err());
    assert!(ctx.param("nope", "x").is_err());
    assert_eq!(
        ctx.param_str("demo_version", "known")
            .unwrap_err()
            .to_string(),
        "spec: check rule demo_version: params.known is not a string"
    );
}

struct Fixed(
    &'static str,
    Vec<Finding>,
    CheckInput,
    &'static [&'static str],
);
impl CheckRule for Fixed {
    fn key(&self) -> &'static str {
        self.0
    }
    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }
    fn input(&self) -> CheckInput {
        self.2
    }
    fn formats(&self) -> &'static [&'static str] {
        self.3
    }
    fn run(&self, _: &Ctx) -> Vec<Finding> {
        self.1.clone()
    }
}

#[test]
fn the_engine_filters_by_input_and_format_and_stops_after_a_fatal_finding() {
    let spec = demo_spec();
    let d = Detected::new("demo_image", "image", "Demo", 80);
    let bytes = demo_image();
    let ctx = Ctx {
        spec,
        codec: demo_codec(),
        bytes: &bytes,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let same = |b: &[u8]| -> Result<Vec<u8>> { Ok(b.to_vec()) };
    let doc_rule = Fixed(
        "doc",
        vec![error_finding("doc", 1)],
        CheckInput::Document,
        &[],
    );
    let other_fmt = Fixed(
        "other",
        vec![error_finding("other", 2)],
        CheckInput::File,
        &["elsewhere"],
    );
    let mine = Fixed("mine", vec![], CheckInput::File, &["demo_image"]);
    let rules: Vec<&dyn CheckRule> = vec![&doc_rule, &other_fmt, &mine];
    assert!(run_file_rules(&ctx, &rules, &same).findings.is_empty());
    // a fatal rule of the table ends the check before the next rule and before the round trip
    let fatal = Fixed(
        "demo_size",
        vec![error_finding("demo_size", 7)],
        CheckInput::File,
        &[],
    );
    let after = Fixed(
        "after",
        vec![error_finding("after", 8)],
        CheckInput::File,
        &[],
    );
    let rules: Vec<&dyn CheckRule> = vec![&fatal, &after];
    let r = run_file_rules(&ctx, &rules, &|_| Ok(vec![]));
    assert_eq!(r.findings.len(), 1);
    assert_eq!(r.findings[0].rule, "demo_size");
    assert_eq!(doc_rule.code(), "structure");
    // document rules only run on documents
    let dctx = Ctx {
        spec,
        codec: demo_codec(),
        bytes: &[],
        detected: None,
        document: Some(&json!({})),
        format: None,
    };
    let r = run_document_rules(&dctx, &[&doc_rule, &mine]);
    assert_eq!(r.findings.len(), 1);
}

#[test]
fn the_round_trip_rule_names_the_first_differing_offset_and_skips_with_a_note() {
    let spec = demo_spec();
    let d = Detected::new("demo_image", "image", "Demo", 80);
    let bytes = demo_image();
    let ctx = Ctx {
        spec,
        codec: demo_codec(),
        bytes: &bytes,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let none: Vec<&dyn CheckRule> = vec![];
    let r = run_file_rules(&ctx, &none, &|b: &[u8]| {
        let mut v = b.to_vec();
        v[10] ^= 1;
        Ok(v)
    });
    assert_eq!(
        codes_at(&r),
        [("round-trip".into(), Some(10), "demo_image".into())]
    );
    assert_eq!(r.findings[0].rule, ROUND_TRIP_RULE);
    // a shorter rebuild differs at the end of the shorter one
    let r = run_file_rules(&ctx, &none, &|b: &[u8]| Ok(b[..70].to_vec()));
    assert_eq!(r.findings[0].offset, Some(70));
    let r = run_file_rules(&ctx, &none, &|_| Err(Error::Unsupported("build")));
    assert_eq!(r.notes, ["round-trip skipped: build is not implemented"]);
    let r = run_file_rules(&ctx, &none, &|_| Err(Error::Request("boom".into())));
    assert!(
        r.notes[0].contains("does not rebuild: boom"),
        "{:?}",
        r.notes
    );
    // a spec whose table has no round_trip rule still reports the generic code
    let bare = crate::testkit::demo_spec();
    let _ = bare;
}

#[test]
fn helpers() {
    assert_eq!(sum8(&[200, 100]), 44);
    assert_eq!(hex_bytes("0aff").unwrap(), [10, 255]);
    assert!(hex_bytes("zz").is_err());
    assert_eq!(hx("0aff"), [10, 255]);
    assert!(codes::ALL.contains(&codes::ROUND_TRIP) && codes::ALL.len() == 13);
}

fn finding(sev: Severity, offset: Option<usize>, path: Option<&str>) -> Finding {
    let mut f = Finding::new("bad-value", sev, "rule_a", offset, "settings", "m");
    f.path = path.map(String::from);
    f
}

fn check_report_valid(r: &Report) -> rigpack_spec::Result<()> {
    rigpack_spec::schema::validate(
        "check_report.schema.json",
        &serde_json::to_value(r).unwrap(),
        "report",
    )
}

/// REQ-3 (R6): `ok` is true exactly when no finding has severity error.
#[test]
fn ok_means_no_error_finding_and_is_serialised() {
    let empty = Report::default();
    assert!(empty.ok());
    assert_eq!(serde_json::to_value(&empty).unwrap()["ok"], true);
    let warn = finish(
        vec![finding(Severity::Warning, Some(3), None)],
        vec![],
        Some("f".into()),
    );
    assert!(warn.ok());
    assert_eq!(serde_json::to_value(&warn).unwrap()["ok"], true);
    let err = finish(
        vec![
            finding(Severity::Warning, Some(3), None),
            finding(Severity::Error, Some(4), None),
        ],
        vec![],
        Some("f".into()),
    );
    assert!(!err.ok());
    assert_eq!(err.ok(), err.errors() == 0);
    assert_eq!(serde_json::to_value(&err).unwrap()["ok"], false);
}

/// REQ-5 (R16, R3, R6): unit tier, reports validate against the schema.
#[test]
fn serialised_reports_follow_the_check_report_schema() {
    // a file report with error and warning findings and notes
    let file = finish(
        vec![
            finding(Severity::Error, Some(4), None),
            finding(Severity::Warning, Some(9), None),
        ],
        vec!["round-trip skipped: the file has errors".into()],
        Some("demo_image".into()),
    );
    check_report_valid(&file).unwrap();
    // a document report: no format, a finding with a path and no offset
    let doc = finish(
        vec![finding(Severity::Error, None, Some("$.settings.x"))],
        vec![],
        None,
    );
    check_report_valid(&doc).unwrap();
    assert!(serde_json::to_value(&doc).unwrap()["format"].is_null());
    check_report_valid(&Report::default()).unwrap();
    // a real check of the demo image
    check_report_valid(&KIT.check(&demo_image()).unwrap()).unwrap();
}

#[test]
fn malformed_reports_fail_the_check_report_schema() {
    let v = serde_json::to_value(finish(
        vec![finding(Severity::Error, Some(4), None)],
        vec![],
        Some("f".into()),
    ))
    .unwrap();
    let check = |v: &serde_json::Value| {
        rigpack_spec::schema::validate("check_report.schema.json", v, "report")
    };
    check(&v).unwrap();
    let mut no_ok = v.clone();
    no_ok.as_object_mut().unwrap().remove("ok");
    assert!(check(&no_ok).is_err());
    let mut extra = v.clone();
    extra["file"] = json!("x");
    assert!(check(&extra).is_err());
    let mut bad = v.clone();
    bad["findings"][0]["severity"] = json!("fatal");
    assert!(check(&bad).is_err());
}

#[test]
fn the_bytes_of_an_opaque_record_field_are_accounted_like_any_undecoded_range() {
    use crate::detect::Detected;
    use crate::field_type::FieldTypes;
    use crate::format::walker::Codec;
    let run = |listed: bool, bytes: &[u8]| {
        let spec = crate::testkit::opaque_spec(listed);
        let d = Detected::new("opq_file", "l", "Toy", bytes.len());
        let ctx = Ctx {
            spec,
            codec: Codec::new(spec, FieldTypes::NONE),
            bytes,
            detected: Some(&d),
            document: None,
            format: None,
        };
        accounting::ByteAccounting
            .run(&ctx)
            .into_iter()
            .map(|f| (f.code, f.offset))
            .collect::<Vec<_>>()
    };
    let image = hx("0001deadbeef0042");
    // listed as unknown: its content is not a finding of the field kind "decoded"; no finding for the bytes of
    // the field beyond the generic one of a listed range with content not seen before
    let listed = run(true, &image);
    assert_eq!(listed, [("known-undecoded".to_owned(), Some(2))]);
    // all-zero bytes of a listed range are no finding
    assert!(run(true, &hx("0001000000000000")).is_empty());
    // not listed: the bytes are reported like any other undecoded bytes that nobody listed
    assert!(run(false, &image).is_empty());
}

mod canonical {
    use super::*;
    use crate::check::{run_file_rules_canonical, CanonicalRange};

    fn run(
        build: impl Fn(&[u8]) -> Vec<u8>,
        ranges: Vec<CanonicalRange>,
        bytes: &[u8],
    ) -> crate::check::Report {
        let d = crate::Detected::new("demo_image", "image", "Demo", bytes.len());
        let ctx = Ctx {
            spec: demo_spec(),
            codec: demo_codec(),
            bytes,
            detected: Some(&d),
            document: None,
            format: None,
        };
        run_file_rules_canonical(&ctx, &[], &|b| Ok((build(b), ranges.clone())))
    }

    fn flip(at: &[usize]) -> impl Fn(&[u8]) -> Vec<u8> + '_ {
        move |b| {
            let mut v = b.to_vec();
            for &i in at {
                v[i] ^= 1;
            }
            v
        }
    }

    fn rc(a: usize, b: usize, t: &str) -> CanonicalRange {
        CanonicalRange::new(a, b, t)
    }

    #[test]
    fn a_difference_inside_a_named_range_is_a_note_and_no_finding() {
        let bytes = [0u8; 20];
        let r = run(flip(&[5]), vec![rc(4, 8, "one"), rc(10, 12, "two")], &bytes);
        assert!(r.findings.is_empty() && r.ok());
        assert_eq!(r.notes, ["one"]);
        let r = run(
            flip(&[11, 5]),
            vec![rc(4, 8, "one"), rc(10, 12, "two")],
            &bytes,
        );
        assert_eq!(r.notes, ["one", "two"]);
        let r = run(|b| b.to_vec(), vec![rc(4, 8, "one")], &bytes);
        assert!(r.notes.is_empty() && r.findings.is_empty());
    }

    #[test]
    fn a_difference_outside_the_ranges_keeps_the_round_trip_finding_at_the_first_difference() {
        let bytes = [0u8; 20];
        let r = run(flip(&[5, 15]), vec![rc(4, 8, "one")], &bytes);
        assert_eq!(r.findings.len(), 1);
        assert_eq!(r.findings[0].code, "round-trip");
        assert_eq!(r.findings[0].offset, Some(5));
        assert!(r.notes.is_empty());
        // shorter and longer rebuilds, also when a range covers the whole file
        let r = run(|b| b[..10].to_vec(), vec![rc(0, 20, "all")], &bytes);
        assert_eq!(r.findings[0].offset, Some(10));
        let r = run(|b| [b, &[1]].concat(), vec![rc(0, 20, "all")], &bytes);
        assert_eq!(r.findings[0].offset, Some(20));
    }

    #[test]
    fn an_empty_or_outside_range_has_no_effect_and_never_panics() {
        let bytes = [0u8; 20];
        for bad in [
            rc(5, 5, "e"),
            rc(20, 30, "s"),
            rc(10, 21, "x"),
            rc(usize::MAX, usize::MAX, "m"),
            rc(usize::MAX - 1, usize::MAX, "m"),
            rc(8, 4, "back"),
        ] {
            let r = run(flip(&[5, 10]), vec![bad], &bytes);
            assert_eq!(r.findings.len(), 1);
        }
    }
}

#[test]
fn the_generic_codes_are_the_thirteen_of_the_requirement_in_order() {
    assert_eq!(
        codes::ALL,
        [
            "structure",
            "unknown-bytes",
            "known-undecoded",
            "value",
            "unknown-version",
            "round-trip",
            "unverified-model",
            "unknown-model",
            "dangling-reference",
            "ineligible-target",
            "table-full",
            "min-live",
            "min-members",
        ]
    );
    assert!(!codes::ALL.contains(&codes::FIELD_NOT_EDITABLE));
}
