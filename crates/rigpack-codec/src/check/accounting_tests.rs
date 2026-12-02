//! Unit tests of the generic byte accounting, against a small synthetic spec built in the test.

use serde_json::{json, Value};

use super::accounting::*;
use super::*;
use crate::field_type::FieldTypes;
use rigpack_spec::{Region, Spec};

fn marks(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

/// A 24-byte file: head (version byte), a zero region, an unknown range with seen content, two 4-byte items.
fn spec(rules: bool) -> &'static Spec {
    spec_with(rules, true)
}

/// The same spec; `seen` tells whether the unknown range lists `values_seen`.
fn spec_with(rules: bool, seen: bool) -> &'static Spec {
    let fields = json!({
        "schema_version": "0.1.0", "spec_version": "1.0.0",
        "formats": [marks(json!({"key": "acct_file", "name": "A", "radio": "Acct",
            "layouts": [{"name": "l", "size": 24}, {"name": "var", "size": 16, "variable": true}]}))],
        "regions": [
            marks(json!({"key": "acct_file.head", "format": "acct_file", "layouts": ["l", "var"], "offset": 0, "size": 8,
                "kind": "structure", "name": "Head", "record": "acct.head"})),
            marks(json!({"key": "acct_file.zero", "format": "acct_file", "layouts": ["l", "var"], "offset": 8, "size": 4,
                "kind": "zero", "name": "Zero"})),
            marks(json!({"key": "acct_file.unk", "format": "acct_file", "layouts": ["l", "var"], "offset": 12, "size": 4,
                "kind": "unknown", "name": "Unk"})),
            marks(json!({"key": "acct_file.items", "format": "acct_file", "layouts": ["l"], "offset": 16, "size": 8,
                "kind": "decoded", "name": "Items", "record": "acct.item", "count": 2})),
        ],
        "records": [
            marks(json!({"key": "acct.head", "name": "Head", "size": 8})),
            marks(json!({"key": "acct.item", "name": "Item", "size": 4})),
            marks(json!({"key": "acct.sub", "name": "Sub", "size": 1})),
        ],
        "fields": [
            marks(json!({"key": "acct.head.version", "record": "acct.head", "offset": 0, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "version"})),
            marks(json!({"key": "acct.head.sub", "record": "acct.head", "offset": 4, "size": 1,
                "type": "record", "element": "acct.sub", "kind": "decoded"})),
            marks(json!({"key": "acct.head.subs", "record": "acct.head", "offset": 6, "size": 2, "count": 2,
                "type": "record", "element": "acct.sub", "kind": "decoded"})),
            marks(json!({"key": "acct.sub.mode", "record": "acct.sub", "offset": 0, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "mode", "enum": "acct.mode"})),
            marks(json!({"key": "acct.item.mode", "record": "acct.item", "offset": 0, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "mode", "enum": "acct.mode"})),
            marks(json!({"key": "acct.item.level", "record": "acct.item", "offset": 1, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "level", "range": {"min": 1, "max": 9, "step": 2}})),
            marks(json!({"key": "acct.item.spare", "record": "acct.item", "offset": 2, "size": 1,
                "type": "bits", "mask": "0x0F", "kind": "zero"})),
            marks(json!({"key": "acct.item.rest", "record": "acct.item", "offset": 3, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "rest", "secret": true, "range": {"max": 3}})),
        ],
    });
    let enums = json!({"schema_version": "0.1.0", "spec_version": "1.0.0", "enums": [marks(json!({
        "key": "acct.mode", "name": "Mode", "values": [{"value": 0, "name": "A"}, {"value": 1, "name": "B"}],
        "raw_values": [7]}))]});
    let mut unk = marks(
        json!({"key": "acct_file.unk", "format": "acct_file", "layouts": ["l"], "kind": "unknown",
        "seen": "x", "regions": ["acct_file.unk"], "offset": 12, "size": 4, "values_seen": ["01020304"]}),
    );
    if !seen {
        unk.as_object_mut().unwrap().remove("values_seen");
    }
    let undecoded = json!({"schema_version": "0.1.0", "spec_version": "1.0.0", "ranges": [
        unk,
        marks(json!({"key": "acct_file.spare", "format": "acct_file", "layouts": ["l"], "kind": "zero", "seen": "0",
            "field": "acct.item.spare"})),
    ]});
    let version = json!({"schema_version": "0.1.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Acct"]});
    let mut files = vec![
        ("fields.json", fields),
        ("enums.json", enums),
        ("undecoded.json", undecoded),
        ("version.json", version),
    ];
    if rules {
        let rule = |key: &str, code: &str, sev: &str| {
            marks(
                json!({"key": key, "code": code, "severity": sev, "formats": ["acct_file"], "input": "file",
                "fatal": false, "uses": [], "offset": "x", "doc": "x",
                "params": {"checks": [{"field": "acct.head.version", "known": [1, 2]}]}}),
            )
        };
        files.push((
            "check.json",
            json!({"schema_version": "0.1.0", "spec_version": "1.0.0",
                "conventions": {"offset": "o", "region": "r", "order": "o", "severity": "s", "message": "m", "fatal": "f"},
                "codes": [marks(json!({"key": "structure", "severities": ["error", "warning"], "summary": "s", "doc": "d"}))],
                "rules": [rule("size", "structure", "warning"), rule("known_version", "unknown-version", "warning")]}),
        ));
    }
    let v: Vec<(&'static str, &'static str)> = files
        .into_iter()
        .map(|(n, v)| (n, &*Box::leak(v.to_string().into_boxed_str())))
        .collect();
    Box::leak(Box::new(
        Spec::new(Box::leak(v.into_boxed_slice())).unwrap(),
    ))
}

fn good() -> Vec<u8> {
    let mut b = vec![0u8; 24];
    b[0] = 1;
    b[12..16].copy_from_slice(&[1, 2, 3, 4]);
    b[16..20].copy_from_slice(&[1, 5, 0, 2]);
    b[20..24].copy_from_slice(&[7, 9, 0, 0]);
    b
}

fn run(
    spec: &'static Spec,
    bytes: &[u8],
    layout: &str,
) -> Vec<(String, Option<usize>, String, Severity)> {
    let d = Detected::new("acct_file", layout, "Acct", bytes.len());
    let ctx = Ctx {
        spec,
        codec: Codec::new(spec, FieldTypes::NONE),
        bytes,
        detected: Some(&d),
        document: None,
        format: None,
    };
    ByteAccounting
        .run(&ctx)
        .into_iter()
        .map(|f| (f.code, f.offset, f.region, f.severity))
        .collect()
}

use crate::detect::Detected;
use crate::format::walker::Codec;

#[test]
fn a_clean_file_has_no_findings() {
    assert!(run(spec(false), &good(), "l").is_empty());
}

#[test]
fn missing_and_trailing_bytes_are_structure_findings() {
    let s = spec(false);
    let short = run(s, &good()[..20], "l");
    assert_eq!(
        short,
        [(
            "structure".into(),
            Some(20),
            "acct_file".into(),
            Severity::Error
        )]
    );
    let mut long = good();
    long.extend([0, 0]);
    let r = run(s, &long, "l");
    assert_eq!(
        r,
        [(
            "structure".into(),
            Some(24),
            "acct_file".into(),
            Severity::Error
        )]
    );
    // a variable layout accepts more bytes than its minimum, but not fewer
    assert!(run(s, &good()[..20], "var").is_empty());
    assert_eq!(run(s, &good()[..10], "var").len(), 1);
}

#[test]
fn a_nonzero_byte_in_a_zero_region_is_unknown_bytes() {
    let mut b = good();
    b[10] = 0x55;
    assert_eq!(
        run(spec(false), &b, "l"),
        [(
            "unknown-bytes".into(),
            Some(10),
            "acct_file.zero".into(),
            Severity::Error
        )]
    );
}

#[test]
fn unknown_ranges_accept_zero_and_seen_content_and_warn_on_other_content() {
    let s = spec(false);
    let mut b = good();
    b[12..16].fill(0);
    assert!(run(s, &b, "l").is_empty());
    b[12..16].copy_from_slice(&[0, 0, 9, 9]);
    assert_eq!(
        run(s, &b, "l"),
        [(
            "known-undecoded".into(),
            Some(14),
            "acct_file.unk".into(),
            Severity::Warning
        )]
    );
}

#[test]
fn an_unknown_range_without_values_seen_warns_on_any_nonzero_content() {
    let s = spec_with(false, false);
    let mut b = good();
    b[12..16].fill(0);
    assert!(run(s, &b, "l").is_empty());
    b[12..16].copy_from_slice(&[0, 0, 9, 9]);
    assert_eq!(
        run(s, &b, "l"),
        [(
            "known-undecoded".into(),
            Some(14),
            "acct_file.unk".into(),
            Severity::Warning
        )]
    );
}

#[test]
fn a_field_placed_zero_range_is_checked_in_every_record() {
    let mut b = good();
    b[22] = 0x03; // spare bits of item 0 (low nibble)
    b[18] = 0xF0; // outside the mask: not reported
    let r = run(spec(false), &b, "l");
    assert_eq!(
        r,
        [(
            "unknown-bytes".into(),
            Some(22),
            "acct_file.items".into(),
            Severity::Error
        )]
    );
}

#[test]
fn enum_and_range_values_are_checked() {
    let mut b = good();
    b[16] = 5; // not in the enum
    b[17] = 4; // off the step grid (1, 3, 5, 7, 9)
    b[20] = 7; // raw value: fine
    b[21] = 11; // above the maximum
    let r = run(spec(false), &b, "l");
    assert_eq!(
        r.iter().map(|x| (x.0.as_str(), x.1)).collect::<Vec<_>>(),
        [
            ("value", Some(16)),
            ("value", Some(17)),
            ("value", Some(21))
        ]
    );
    // the secret field is range-checked, but its value is not shown
    let mut b = good();
    b[19] = 9;
    let s = spec(false);
    let d = Detected::new("acct_file", "l", "Acct", 24);
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let f = ByteAccounting.run(&ctx);
    assert_eq!(f.len(), 1);
    assert!(
        f[0].message.contains("(secret)") && !f[0].message.contains('9'),
        "{}",
        f[0].message
    );
}

#[test]
fn values_of_a_sub_record_are_checked_too() {
    let mut b = good();
    b[4] = 5; // the mode of the sub-record inside the head
    assert_eq!(
        run(spec(false), &b, "l"),
        [(
            "value".into(),
            Some(4),
            "acct_file.head".into(),
            Severity::Error
        )]
    );
    b[4] = 1;
    assert!(run(spec(false), &b, "l").is_empty());
}

#[test]
fn unknown_versions_follow_the_rule_params_and_the_table_sets_severity() {
    let mut b = good();
    b[0] = 3;
    let r = run(spec(true), &b, "l");
    assert_eq!(
        r,
        [(
            "unknown-version".into(),
            Some(0),
            "acct_file.head".into(),
            Severity::Warning
        )]
    );
    b[0] = 2;
    assert!(run(spec(true), &b, "l").is_empty());
    // without the rule in check.json nothing is checked
    b[0] = 3;
    assert!(run(spec(false), &b, "l").is_empty());
    // the table also changes the severity of a generic rule
    let short = run(spec(true), &good()[..20], "l");
    assert_eq!(short[0].3, Severity::Warning);
}

#[test]
fn regions_that_do_not_tile_are_a_structure_finding() {
    let s = spec(false);
    let m = Mount {
        format: "acct_file",
        layout: "l",
        base: 0,
    };
    let mut regions = spec_regions(s, &m);
    assert_eq!(regions.len(), 4);
    let b = good();
    let d = Detected::new("acct_file", "l", "Acct", 24);
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: None,
    };
    regions[2].offset = 13; // a gap before the unknown region
    let f = account(&ctx, &m, &regions);
    assert_eq!(f[0].offset, Some(12));
    assert_eq!(f[0].code, "structure");
    regions.pop();
    let f = account(&ctx, &m, &regions);
    assert!(
        f.iter()
            .any(|x| x.offset == Some(17) && x.region == "acct_file"),
        "{f:?}"
    );
    // an unknown format or layout is not accounted for
    let none = Mount {
        format: "acct_file",
        layout: "zz",
        base: 0,
    };
    assert!(account(&ctx, &none, &regions).is_empty());
}

#[test]
fn a_mount_with_a_base_reports_file_offsets() {
    let s = spec(false);
    let mut file = vec![0xAAu8; 5];
    let mut b = good();
    b[10] = 1;
    file.extend(&b);
    let m = Mount {
        format: "acct_file",
        layout: "l",
        base: 5,
    };
    let d = Detected::new("container", "l", "Acct", file.len());
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &file,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let f = account(&ctx, &m, &spec_regions(s, &m));
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].offset, Some(15));
    // an embedded part with the wrong size is reported at the end of the file
    let m = Mount {
        format: "acct_file",
        layout: "l",
        base: 7,
    };
    let f = account(&ctx, &m, &spec_regions(s, &m));
    assert_eq!((f[0].code.as_str(), f[0].offset), ("structure", Some(29)));
}

#[test]
fn the_model_status_gives_a_warning_with_its_own_code() {
    use rigpack_spec::ModelStatus;
    let s = spec(false);
    let b = good();
    let mk = |st: Option<ModelStatus>| {
        let mut d = Detected::new("acct_file", "l", "Acct", 24);
        if st.is_some() {
            d.model = Some("X9".into());
            d.model_status = st;
            d.model_offset = Some(4);
        }
        d
    };
    let check = |st| {
        let d = mk(st);
        let ctx = Ctx {
            spec: s,
            codec: Codec::new(s, FieldTypes::NONE),
            bytes: &b,
            detected: Some(&d),
            document: None,
            format: None,
        };
        model_findings(&ctx)
    };
    assert!(check(None).is_empty());
    assert!(check(Some(ModelStatus::Verified)).is_empty());
    let u = check(Some(ModelStatus::Unverified));
    assert_eq!(
        (u[0].code.as_str(), u[0].offset, u[0].severity),
        ("unverified-model", Some(4), Severity::Warning)
    );
    assert_eq!(u[0].rule, "model_status");
    let k = check(Some(ModelStatus::Unknown));
    assert_eq!(
        (k[0].code.as_str(), k[0].rule.as_str()),
        ("unknown-model", "model_unknown")
    );
    // the engine adds it before the pack's rules and still runs the round trip (a warning is not an error)
    let d = mk(Some(ModelStatus::Unverified));
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let report = run_file_rules(&ctx, &[], &|x| Ok(x.to_vec()));
    assert_eq!(report.findings.len(), 1);
    assert!(report.notes.is_empty());
    assert_eq!((report.errors(), report.warnings()), (0, 1));
}

#[test]
fn a_detection_without_a_layout_has_no_accounting() {
    let s = spec(false);
    let b = good();
    let d = Detected::new("acct_file", "", "Acct", 24);
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: None,
    };
    assert!(ByteAccounting.run(&ctx).is_empty());
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: None,
        document: None,
        format: None,
    };
    assert!(ByteAccounting.run(&ctx).is_empty());
    assert_eq!(ByteAccounting.code(), "structure");
    assert_eq!(ByteAccounting.key(), "size");
}

// ---------------------------------------------------------------------------------- run-time regions and strides

fn region(key: &str, offset: usize, size: usize, count: Option<usize>) -> Region {
    let mut r = spec(false).region(key).unwrap().clone();
    r.offset = offset;
    r.size = size;
    r.count = count;
    r
}

/// The regions of layout `var` (head, zero, unknown: 16 bytes) followed by `tail`.
fn var_regions(tail: Vec<Region>) -> Vec<Region> {
    let s = spec(false);
    let m = Mount {
        format: "acct_file",
        layout: "var",
        base: 0,
    };
    let mut v = spec_regions(s, &m);
    v.extend(tail);
    v
}

fn account_with(bytes: &[u8], regions: &[Region]) -> Vec<(String, Option<usize>, String)> {
    let s = spec(false);
    let d = Detected::new("acct_file", "var", "Acct", bytes.len());
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let m = Mount {
        format: "acct_file",
        layout: "var",
        base: 0,
    };
    account(&ctx, &m, regions)
        .into_iter()
        .map(|f| (f.rule, f.offset, f.region))
        .collect()
}

fn value(at: usize, region: &str) -> (String, Option<usize>, String) {
    ("field_value".into(), Some(at), region.into())
}

#[test]
fn the_stride_is_the_spec_size_for_a_spec_region_and_size_over_count_for_another() {
    let s = spec(false);
    let items = s.region("acct_file.items").unwrap().clone();
    assert_eq!(record_stride(s, &items), Some(4));
    assert_eq!(
        record_stride(s, &region("acct_file.items", 16, 16, Some(2))),
        Some(8)
    );
    assert_eq!(
        record_stride(s, &region("acct_file.items", 16, 6, Some(2))),
        Some(3)
    );
    // no count is one record; a size that does not divide by the count keeps the spec size
    assert_eq!(
        record_stride(s, &region("acct_file.items", 16, 9, None)),
        Some(9)
    );
    assert_eq!(
        record_stride(s, &region("acct_file.items", 16, 9, Some(2))),
        Some(4)
    );
    // no record, no stride
    assert_eq!(record_stride(s, s.region("acct_file.zero").unwrap()), None);
}

#[test]
fn records_with_a_larger_run_time_stride_are_checked_at_their_run_time_offsets() {
    // two items of 8 bytes (spec size 4 + 4): enum, range and off-grid findings at base + i * 8 + field offset
    let mut b = vec![0u8; 32];
    b[0] = 1;
    b[16..20].copy_from_slice(&[1, 5, 0, 0]);
    b[24..28].copy_from_slice(&[5, 4, 0, 0]);
    b[28..32].copy_from_slice(&[9, 9, 9, 9]); // inside the stride, behind the spec's record: not decoded
    let regions = var_regions(vec![region("acct_file.items", 16, 16, Some(2))]);
    let found = account_with(&b, &regions);
    assert_eq!(
        found,
        [
            value(24, "acct_file.items"), // mode 5
            value(25, "acct_file.items"), // level 4: off the grid of 2 from 1
        ],
        "{found:?}"
    );
    b[17] = 12; // above its max
    assert!(account_with(&b, &regions).contains(&value(17, "acct_file.items")));
}

#[test]
fn a_field_outside_a_smaller_run_time_stride_is_not_checked() {
    // items of 2 bytes: mode and level lie inside, spare and the secret `rest` (200 > max 3 would be a finding) do not
    let mut b = vec![0u8; 20];
    b[0] = 1;
    b[16..20].copy_from_slice(&[1, 5, 200, 200]);
    let regions = var_regions(vec![region("acct_file.items", 16, 4, Some(2))]);
    // item 0 is [1, 5], item 1 is [200, 200]: mode 200 is not in the enum, level 200 is above its max
    assert_eq!(
        account_with(&b, &regions),
        [value(18, "acct_file.items"), value(19, "acct_file.items")]
    );
}

#[test]
fn sub_records_and_counted_arrays_in_a_run_time_record_follow_the_spec_sizes() {
    // two head records of 12 bytes; the sub record is at 4, the array of two at 6 and 7 (spec offsets)
    let mut b = vec![0u8; 32];
    b[0] = 1;
    b[4] = 5; // head 0, sub.mode
    b[7] = 5; // head 0, subs[1].mode
    b[12 + 4] = 5; // head 1, at the record start + 4
    let zero = region("acct_file.zero", 24, 4, None);
    let unk = region("acct_file.unk", 28, 4, None);
    let regions = vec![region("acct_file.head", 0, 24, Some(2)), zero, unk];
    assert_eq!(
        account_with(&b, &regions),
        [
            value(4, "acct_file.head"),
            value(7, "acct_file.head"),
            value(16, "acct_file.head")
        ]
    );
}

#[test]
fn run_time_regions_tiling_a_larger_variable_file_have_no_tiling_finding() {
    let b = vec![0u8; 32];
    let tiles = var_regions(vec![region("acct_file.items", 16, 16, Some(2))]);
    assert!(
        account_with(&b, &tiles).iter().all(|f| f.0 != RULE_TILING),
        "tiles"
    );
    // regions that run past the end of the file still do
    let past = var_regions(vec![region("acct_file.items", 16, 20, Some(2))]);
    assert!(account_with(&b, &past).iter().any(|f| f.0 == RULE_TILING));
    // a fixed layout is unchanged: 24 bytes, one region more
    assert!(!run(spec(false), &good(), "l")
        .iter()
        .any(|f| f.0 == "structure"));
}

// ------------------------------------------------------------------------------- the format's regions

struct TestFormat {
    regions: Option<Vec<Region>>,
    layout: &'static str,
}

impl crate::format::Format for TestFormat {
    fn key(&self) -> &'static str {
        "acct_file"
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        Some(Detected::new("acct_file", self.layout, "Acct", bytes.len()))
    }

    fn parse(&self, _: Detected, _: &[u8]) -> rigpack_spec::Result<crate::document::Parsed> {
        Err(rigpack_spec::Error::Unsupported("parse"))
    }

    fn regions(&self, spec: &Spec, bytes: &[u8]) -> rigpack_spec::Result<Vec<Region>> {
        match &self.regions {
            Some(r) => Ok(r.clone()),
            None => {
                // the default of the trait
                struct Plain;
                impl crate::format::Format for Plain {
                    fn key(&self) -> &'static str {
                        "acct_file"
                    }
                    fn detect(&self, b: &[u8]) -> Option<Detected> {
                        Some(Detected::new("acct_file", "l", "Acct", b.len()))
                    }
                    fn parse(
                        &self,
                        _: Detected,
                        _: &[u8],
                    ) -> rigpack_spec::Result<crate::document::Parsed> {
                        Err(rigpack_spec::Error::Unsupported("parse"))
                    }
                }
                Plain.regions(spec, bytes)
            }
        }
    }
}

fn run_format(bytes: &[u8], f: &TestFormat) -> Vec<(String, Option<usize>, String)> {
    let s = spec(false);
    let d = f.detect(bytes).unwrap();
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes,
        detected: Some(&d),
        document: None,
        format: Some(f),
    };
    ByteAccounting
        .run(&ctx)
        .into_iter()
        .map(|f| (f.code, f.offset, f.region))
        .collect()
}

#[test]
fn byte_accounting_uses_the_regions_of_the_format() {
    let mut b = vec![0u8; 32];
    b[0] = 1;
    b[17] = 1; // level of item 0 (a value on the grid)
    b[25] = 1;
    b[24] = 5; // the mode of item 1 at the run-time stride of 8
    let f = TestFormat {
        regions: Some(var_regions(vec![region(
            "acct_file.items",
            16,
            16,
            Some(2),
        )])),
        layout: "var",
    };
    assert_eq!(
        run_format(&b, &f),
        [("value".to_owned(), Some(24), "acct_file.items".to_owned())]
    );
}

#[test]
fn byte_accounting_emits_nothing_when_the_regions_of_the_format_fail() {
    struct Broken;
    impl crate::format::Format for Broken {
        fn key(&self) -> &'static str {
            "acct_file"
        }
        fn detect(&self, b: &[u8]) -> Option<Detected> {
            Some(Detected::new("acct_file", "l", "Acct", b.len()))
        }
        fn parse(&self, _: Detected, _: &[u8]) -> rigpack_spec::Result<crate::document::Parsed> {
            Err(rigpack_spec::Error::Unsupported("parse"))
        }
        fn regions(&self, _: &Spec, _: &[u8]) -> rigpack_spec::Result<Vec<Region>> {
            Err(rigpack_spec::Error::parse(0, "acct_file", "broken"))
        }
    }
    let s = spec(false);
    let mut b = good();
    b[8] = 1; // would be a finding with the spec's regions
    let d = Broken.detect(&b).unwrap();
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: Some(&Broken),
    };
    assert!(ByteAccounting.run(&ctx).is_empty());
    assert!(!run(s, &b, "l").is_empty());
}

#[test]
fn the_default_regions_and_no_format_give_the_same_findings() {
    let mut b = good();
    b[8] = 1; // zero region
    b[20] = 5; // enum
    b[21] = 6; // off grid
    let plain = run(spec(false), &b, "l");
    assert!(plain.len() >= 3, "{plain:?}");
    let f = TestFormat {
        regions: None,
        layout: "l",
    };
    let with_format: Vec<_> = run_format(&b, &f);
    let expect: Vec<_> = plain.into_iter().map(|(c, o, r, _)| (c, o, r)).collect();
    assert_eq!(with_format, expect);
}
