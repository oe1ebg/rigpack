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
    build(rules, seen, &[], None)
}

/// A rule entry of `check.json` for the value rules: key, severity, fatal.
type ValueRule = (&'static str, &'static str, bool);

/// The spec of [`spec`] with extra entries `extra` for the value rules, and, when `table` is given, a table `items`
/// over the items region whose first `table` records are stored in reverse (none for less than 2).
fn build(rules: bool, seen: bool, extra: &[ValueRule], table: Option<usize>) -> &'static Spec {
    build_with(rules, seen, extra, table, &|_| {})
}

/// [`build`] with a change of the fields document before the spec loads.
fn build_with(
    rules: bool,
    seen: bool,
    extra: &[ValueRule],
    table: Option<usize>,
    tweak: &dyn Fn(&mut Value),
) -> &'static Spec {
    build_spec(rules, seen, extra, table, tweak, &|_| {})
}

/// The spec of [`spec`] without rules, with changes of the fields and the undecoded documents before it loads.
fn build_ranges(fields: &dyn Fn(&mut Value), undecoded: &dyn Fn(&mut Value)) -> &'static Spec {
    build_spec(false, true, &[], None, fields, undecoded)
}

fn build_spec(
    rules: bool,
    seen: bool,
    extra: &[ValueRule],
    table: Option<usize>,
    tweak: &dyn Fn(&mut Value),
    tweak_undecoded: &dyn Fn(&mut Value),
) -> &'static Spec {
    let mut fields = json!({
        "schema_version": "1.0.0", "spec_version": "1.0.0",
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
    if let Some(n) = table {
        fields["tables"] = json!([marks(
            json!({"key": "acct.items", "path": "items", "record": "acct.item",
            "identity": "position"})
        )]);
        if n >= 2 {
            fields["regions"][3]["record_order"] = marks(json!({"reverse_first": n}));
        }
    }
    tweak(&mut fields);
    let enums = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "enums": [marks(json!({
        "key": "acct.mode", "name": "Mode", "values": [{"value": 0, "name": "A"}, {"value": 1, "name": "B"}],
        "raw_values": [7]}))]});
    let mut unk = marks(
        json!({"key": "acct_file.unk", "format": "acct_file", "layouts": ["l"], "kind": "unknown",
        "seen": "x", "regions": ["acct_file.unk"], "offset": 12, "size": 4, "values_seen": ["01020304"]}),
    );
    if !seen {
        unk.as_object_mut().unwrap().remove("values_seen");
    }
    let mut undecoded = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "ranges": [
        unk,
        marks(json!({"key": "acct_file.spare", "format": "acct_file", "layouts": ["l"], "kind": "zero", "seen": "0",
            "field": "acct.item.spare"})),
    ]});
    tweak_undecoded(&mut undecoded);
    let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Acct"]});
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
        let mut all = vec![
            rule("size", "structure", "warning"),
            rule("known_version", "unknown-version", "warning"),
        ];
        for (key, sev, fatal) in extra {
            let mut r = rule(key, "structure", sev);
            r["fatal"] = json!(fatal);
            all.push(r);
        }
        files.push((
            "check.json",
            json!({"schema_version": "1.0.0", "spec_version": "1.0.0",
                "conventions": {"offset": "o", "region": "r", "order": "o", "severity": "s", "message": "m", "fatal": "f"},
                "codes": [marks(json!({"key": "structure", "severities": ["error", "warning"], "summary": "s", "doc": "d"}))],
                "rules": all}),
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

fn value(rule: &str, at: usize, region: &str) -> (String, Option<usize>, String) {
    (rule.into(), Some(at), region.into())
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
            value("field_enum", 24, "acct_file.items"),  // mode 5
            value("field_range", 25, "acct_file.items"), // level 4: off the grid of 2 from 1
        ],
        "{found:?}"
    );
    b[17] = 12; // above its max
    assert!(account_with(&b, &regions).contains(&value("field_range", 17, "acct_file.items")));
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
        [
            value("field_enum", 18, "acct_file.items"),
            value("field_range", 19, "acct_file.items")
        ]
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
            value("field_enum", 4, "acct_file.head"),
            value("field_enum", 7, "acct_file.head"),
            value("field_enum", 16, "acct_file.head")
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

// ------------------------------------------------------------------- field_enum, field_range, field_value, paths

fn findings(spec: &'static Spec, bytes: &[u8], base: usize) -> Vec<Finding> {
    let d = Detected::new("acct_file", "l", "Acct", bytes.len());
    let ctx = Ctx {
        spec,
        codec: Codec::new(spec, FieldTypes::NONE),
        bytes,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let m = Mount {
        format: "acct_file",
        layout: "l",
        base,
    };
    account(&ctx, &m, &spec_regions(spec, &m))
}

/// `good()` with an unknown enum code and an off-grid level in the item at `at`.
fn bad_item(at: usize) -> Vec<u8> {
    let mut b = good();
    b[at] = 5;
    b[at + 1] = 4;
    b
}

fn summary(f: &[Finding]) -> Vec<(&str, &str, Severity, Option<usize>)> {
    f.iter()
        .map(|x| (x.rule.as_str(), x.code.as_str(), x.severity, x.offset))
        .collect()
}

#[test]
fn enum_and_range_violations_have_their_own_rules_and_the_kit_defaults() {
    let f = findings(spec(false), &bad_item(20), 0);
    assert_eq!(
        summary(&f),
        [
            ("field_enum", "value", Severity::Error, Some(20)),
            ("field_range", "value", Severity::Error, Some(21))
        ]
    );
    // a value above its max, and an enum raw value that is listed
    let mut b = good();
    b[16] = 7;
    b[17] = 11;
    let f = findings(spec(false), &b, 0);
    assert_eq!(
        summary(&f),
        [("field_range", "value", Severity::Error, Some(17))]
    );
}

#[test]
fn a_secret_value_never_appears_in_the_message() {
    let mut b = good();
    b[23] = 200;
    b[20] = 6;
    let f = findings(spec(false), &b, 0);
    assert!(f.iter().any(|x| x.rule == "field_range"));
    assert!(f.iter().all(|x| !x.message.contains("200")));
}

#[test]
fn each_value_rule_is_configured_on_its_own_and_field_value_is_the_alias() {
    let b = bad_item(20);
    let sev = |s: &'static Spec| -> Vec<(String, Severity)> {
        findings(s, &b, 0)
            .into_iter()
            .map(|f| (f.rule, f.severity))
            .collect()
    };
    let w = Severity::Warning;
    let e = Severity::Error;
    let only_enum = build(true, true, &[("field_enum", "warning", false)], None);
    assert_eq!(
        sev(only_enum),
        [("field_enum".to_owned(), w), ("field_range".to_owned(), e)]
    );
    let only_range = build(true, true, &[("field_range", "warning", false)], None);
    assert_eq!(
        sev(only_range),
        [("field_enum".to_owned(), e), ("field_range".to_owned(), w)]
    );
    let alias = build(true, true, &[("field_value", "warning", true)], None);
    assert_eq!(
        sev(alias),
        [("field_value".to_owned(), w), ("field_value".to_owned(), w)]
    );
    let both = build(
        true,
        true,
        &[
            ("field_value", "warning", false),
            ("field_enum", "error", false),
        ],
        None,
    );
    assert_eq!(
        sev(both),
        [("field_enum".to_owned(), e), ("field_value".to_owned(), w)]
    );
    // a fatal alias entry ends the check
    let d = Detected::new("acct_file", "l", "Acct", 24);
    let ctx = Ctx {
        spec: alias,
        codec: Codec::new(alias, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: None,
    };
    assert!(ByteAccounting
        .run(&ctx)
        .iter()
        .all(|f| ctx.is_fatal(&f.rule)));
}

#[test]
fn a_table_record_has_the_path_of_its_logical_index() {
    let b = bad_item(20);
    let plain = build(false, true, &[], Some(0));
    let f = findings(plain, &b, 0);
    assert_eq!(f[0].path.as_deref(), Some("items.1.mode"));
    assert_eq!(f[1].path.as_deref(), Some("items.1.level"));
    // the first two records are stored in reverse: stored record 1 holds logical entry 0
    let reversed = build(false, true, &[], Some(2));
    let f = findings(reversed, &b, 0);
    assert_eq!(f[0].path.as_deref(), Some("items.0.mode"));
    // an embedded mount has no path
    let f = findings(plain, &[vec![0u8; 3], b.clone()].concat(), 3);
    assert!(f.iter().any(|x| x.rule == "field_enum"));
    assert!(f.iter().all(|x| x.path.is_none()));
}

#[test]
fn a_record_that_is_no_table_and_no_setting_has_no_path() {
    let mut b = good();
    b[4] = 5; // head.sub.mode
    let f = findings(spec(false), &b, 0);
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].path, None);
    // the same without any table: the items are no table records either
    let f = findings(spec(false), &bad_item(16), 0);
    assert!(f.iter().all(|x| x.path.is_none()));
}

#[test]
fn a_setting_with_a_settings_prefixed_doc_key_has_the_prefix_once_in_its_path() {
    let s = build_ranges(
        &|f| {
            for (key, offset, doc_key) in [
                ("acct.head.vol", 1, "settings.vol"),
                ("acct.head.gain", 2, "settings.audio.gain"),
                ("acct.head.bare", 3, "bare"),
            ] {
                f["fields"].as_array_mut().unwrap().push(marks(json!({
                    "key": key, "record": "acct.head", "offset": offset, "size": 1,
                    "type": "u8", "kind": "decoded", "doc_key": doc_key, "range": {"max": 3}})));
            }
        },
        &|_| {},
    );
    let mut b = good();
    b[1] = 9;
    b[2] = 9;
    b[3] = 9;
    let f = findings(s, &b, 0);
    let paths: Vec<Option<&str>> = f
        .iter()
        .filter(|x| x.rule == "field_range")
        .map(|x| x.path.as_deref())
        .collect();
    // a bare doc_key of a field outside a `settings` record names no setting of the document
    assert_eq!(
        paths,
        [Some("settings.vol"), Some("settings.audio.gain"), None]
    );
}

// ---------------------------------------------------------------------------------------------- in_use (0.1.15)

/// The accounting spec with `in_use` on the items region: from the `bitmap` field `acct.head.used` (bit order
/// `order`) or from the `live` field (the high nibble of byte 2 of an item); `reverse` stores the first records in
/// reverse.
fn in_use_spec(
    declaration: Option<Value>,
    order: &'static str,
    reverse: Option<usize>,
) -> &'static Spec {
    build_with(false, true, &[], None, &move |fields| {
        let flds = fields["fields"].as_array_mut().unwrap();
        flds.push(marks(
            json!({"key": "acct.head.used", "record": "acct.head", "offset": 1, "size": 1,
            "type": "bitmap", "kind": "decoded", "doc_key": "used", "bit_order": order}),
        ));
        flds.push(marks(
            json!({"key": "acct.item.live", "record": "acct.item", "offset": 2, "size": 1,
            "type": "bits", "mask": "0xF0", "kind": "decoded", "doc_key": "live"}),
        ));
        if let Some(d) = &declaration {
            fields["regions"][3]["in_use"] = marks(d.clone());
        }
        if let Some(n) = reverse {
            fields["regions"][3]["record_order"] = marks(json!({"reverse_first": n}));
        }
    })
}

/// Both items hold a code outside the enum and spare bits; the bitmap byte is `used`, the live nibbles `live`.
fn leftovers(used: u8, live: [u8; 2]) -> Vec<u8> {
    let mut b = good();
    b[1] = used;
    for (i, at) in [16usize, 20].into_iter().enumerate() {
        b[at] = 5;
        b[at + 2] = live[i] << 4 | 0x03;
    }
    b
}

fn offsets(r: &[(String, Option<usize>, String, Severity)]) -> Vec<(String, usize)> {
    let mut v: Vec<(String, usize)> = r
        .iter()
        .map(|x| (x.0.clone(), x.1.unwrap_or(usize::MAX)))
        .collect();
    v.sort();
    v
}

fn both(at: usize) -> [(String, usize); 2] {
    [
        ("unknown-bytes".to_owned(), at + 2),
        ("value".to_owned(), at),
    ]
}

#[test]
fn without_in_use_every_record_is_checked() {
    let s = in_use_spec(None, "lsb0", None);
    let r = offsets(&run(s, &leftovers(0, [0, 0]), "l"));
    assert_eq!(r.len(), 4, "{r:?}");
}

#[test]
fn a_field_declaration_skips_unused_records_only() {
    let s = in_use_spec(Some(json!({"field": "acct.item.live"})), "lsb0", None);
    // item 0 in use, item 1 unused: only item 0 reports
    let r = offsets(&run(s, &leftovers(0, [1, 0]), "l"));
    assert_eq!(r, both(16));
    // item 1 in use, item 0 unused
    let r = offsets(&run(s, &leftovers(0, [0, 2]), "l"));
    assert_eq!(r, both(20));
    // both in use: the same findings as without the declaration
    assert_eq!(offsets(&run(s, &leftovers(0, [1, 1]), "l")).len(), 4);
    // none in use: nothing
    assert!(run(s, &leftovers(0, [0, 0]), "l").is_empty());
}

#[test]
fn a_bitmap_declaration_follows_both_bit_orders() {
    let d = Some(json!({"bitmap": "acct.head.used"}));
    let lsb = in_use_spec(d.clone(), "lsb0", None);
    assert_eq!(offsets(&run(lsb, &leftovers(0b01, [0, 0]), "l")), both(16));
    assert_eq!(offsets(&run(lsb, &leftovers(0b10, [0, 0]), "l")), both(20));
    let msb = in_use_spec(d, "msb0", None);
    assert_eq!(offsets(&run(msb, &leftovers(0x80, [0, 0]), "l")), both(16));
    assert_eq!(offsets(&run(msb, &leftovers(0x40, [0, 0]), "l")), both(20));
}

#[test]
fn liveness_follows_the_logical_index_of_a_reversed_region() {
    let d = Some(json!({"bitmap": "acct.head.used"}));
    let s = in_use_spec(d, "lsb0", Some(2));
    // logical record 0 is stored second, at offset 20
    assert_eq!(offsets(&run(s, &leftovers(0b01, [0, 0]), "l")), both(20));
    assert_eq!(offsets(&run(s, &leftovers(0b10, [0, 0]), "l")), both(16));
}

#[test]
fn an_embedded_mount_reads_the_bitmap_at_its_base() {
    let s = in_use_spec(Some(json!({"bitmap": "acct.head.used"})), "lsb0", None);
    let mut file = vec![0xFFu8; 5];
    file.extend(leftovers(0b10, [0, 0]));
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
    let got: Vec<(String, Option<usize>)> = f.into_iter().map(|x| (x.code, x.offset)).collect();
    assert_eq!(
        got.iter().filter(|x| x.0 == "value").collect::<Vec<_>>(),
        [&("value".to_owned(), Some(25))]
    );
    assert!(got.iter().all(|x| x.1 != Some(21) && x.1 != Some(23)));
}

#[test]
fn an_unreadable_bitmap_counts_every_record_as_in_use() {
    let s = in_use_spec(Some(json!({"bitmap": "acct.head.used"})), "lsb0", None);
    let b = leftovers(0, [0, 0]);
    let m = Mount {
        format: "acct_file",
        layout: "l",
        base: 0,
    };
    let d = Detected::new("acct_file", "l", "Acct", b.len());
    let ctx = Ctx {
        spec: s,
        codec: Codec::new(s, FieldTypes::NONE),
        bytes: &b,
        detected: Some(&d),
        document: None,
        format: None,
    };
    let values = |regions: &[Region]| {
        account(&ctx, &m, regions)
            .into_iter()
            .filter(|f| f.code == "value" || f.code == "unknown-bytes")
            .count()
    };
    let all = spec_regions(s, &m);
    // the unused records are skipped with the bitmap in place
    assert_eq!(values(&all), 0);
    // the region that holds the bitmap is not among the regions
    let without: Vec<Region> = all
        .iter()
        .filter(|r| r.key != "acct_file.head")
        .cloned()
        .collect();
    assert_eq!(values(&without), 4);
    // its bytes are outside the file
    let mut moved = all.clone();
    moved[0].offset = 1000;
    assert_eq!(values(&moved), 4);
}

/// The spec of [`spec`] at schema 0.1.16 whose item level is selected by the version byte of the head (another
/// record): version 1 is the mode enum behind the offset -4, version 2 is the offset 3 alone.
fn selected_spec() -> &'static Spec {
    build_with(false, true, &[], None, &|f| {
        f["schema_version"] = json!("1.0.0");
        let level = &mut f["fields"][5];
        level.as_object_mut().unwrap().remove("range");
        level["value_select"] = json!({"selector": "acct.head.version", "cases": [
            {"value": 1, "enum": "acct.mode", "offset": -4}, {"value": 2, "offset": 3}]});
    })
}

#[test]
fn a_selected_value_is_checked_against_the_enum_of_the_case_its_selector_picks() {
    let s = selected_spec();
    // item levels 5 and 9: 5 - 4 = 1 is B; 9 - 4 = 5 is not in the enum
    assert_eq!(
        run(s, &good(), "l"),
        [(
            "value".into(),
            Some(21),
            "acct_file.items".into(),
            Severity::Error
        )]
    );
    // 11 - 4 = 7 is a declared raw value of the enum: no finding
    let mut b = good();
    b[21] = 11;
    assert!(run(s, &b, "l").is_empty());
    // an offset-only case has no enum check
    b[0] = 2;
    b[21] = 200;
    assert!(run(s, &b, "l").is_empty());
}

#[test]
fn a_selector_value_without_a_case_is_a_finding_at_the_selected_field() {
    let mut b = good();
    b[0] = 9;
    let r = run(selected_spec(), &b, "l");
    let at: Vec<_> = r
        .iter()
        .map(|f| (f.0.as_str(), f.1, f.2.as_str()))
        .collect();
    assert_eq!(
        at,
        [
            ("value", Some(17), "acct_file.items"),
            ("value", Some(21), "acct_file.items")
        ]
    );
}

// ---------------------------------------------------------------------------------- ranges placed by a derived field

/// The accounting spec with a counted region of two one-byte records `demo.status` in place of the zero region
/// (offsets 8 to 11, four records): a raw byte, a derived flag (bit 0) and the other bits (`rest`), which an
/// undecoded range of `kind` places. `derived` marks `rest` as derived.
fn status_spec(kind: &'static str, derived: bool) -> &'static Spec {
    build_ranges(
        &move |fields| {
            fields["regions"][1] = marks(
                json!({"key": "acct_file.status", "format": "acct_file", "layouts": ["l", "var"],
                "offset": 8, "size": 4, "kind": "decoded", "name": "Status", "record": "demo.status", "count": 4}),
            );
            fields["records"].as_array_mut().unwrap().push(marks(
                json!({"key": "demo.status", "name": "Status", "size": 1}),
            ));
            let flds = fields["fields"].as_array_mut().unwrap();
            flds.push(marks(
                json!({"key": "demo.status.raw", "record": "demo.status", "offset": 0, "size": 1,
                "type": "u8", "kind": "decoded"}),
            ));
            flds.push(marks(
                json!({"key": "demo.status.beep", "record": "demo.status", "offset": 0, "size": 1,
                "type": "flag", "mask": "0x01", "kind": "decoded", "derived": true}),
            ));
            flds.push(marks(
                json!({"key": "demo.status.rest", "record": "demo.status", "offset": 0, "size": 1,
                "type": "u8", "mask": "0xFE", "kind": "unknown", "derived": derived}),
            ));
        },
        &move |undecoded| {
            undecoded["ranges"].as_array_mut().unwrap().push(marks(
                json!({"key": "demo.status.rest", "format": "acct_file", "layouts": ["l"], "kind": kind,
                "seen": "x", "field": "demo.status.rest"}),
            ));
        },
    )
}

/// `good()` with the byte 0x08 in the second and the last status record.
fn status_bytes() -> Vec<u8> {
    let mut b = good();
    b[9] = 0x08;
    b[11] = 0x08;
    b
}

#[test]
fn an_unknown_range_on_a_derived_field_gives_no_finding() {
    assert!(run(status_spec("unknown", true), &status_bytes(), "l").is_empty());
}

#[test]
fn a_zero_range_on_a_derived_field_gives_no_finding() {
    assert!(run(status_spec("zero", true), &status_bytes(), "l").is_empty());
}

#[test]
fn a_range_on_a_field_that_is_not_derived_is_checked() {
    let found = |kind| run(status_spec(kind, false), &status_bytes(), "l");
    let expect = |code: &str, severity| {
        [9, 11].map(|at| {
            (
                code.to_owned(),
                Some(at),
                "acct_file.status".to_owned(),
                severity,
            )
        })
    };
    assert_eq!(
        found("unknown"),
        expect("known-undecoded", Severity::Warning)
    );
    assert_eq!(found("zero"), expect("unknown-bytes", Severity::Error));
    // one byte, one warning
    let mut b = good();
    b[9] = 0x08;
    assert_eq!(
        run(status_spec("unknown", false), &b, "l"),
        expect("known-undecoded", Severity::Warning)[..1]
    );
}

#[test]
fn a_range_with_its_own_place_is_checked_when_it_names_a_derived_field() {
    let s = build_ranges(&|_| {}, &|undecoded| {
        undecoded["ranges"][0]["field"] = json!("acct.head.version");
    });
    let derived = build_ranges(
        &|fields| fields["fields"][0]["derived"] = json!(true),
        &|undecoded| undecoded["ranges"][0]["field"] = json!("acct.head.version"),
    );
    let mut b = good();
    b[12..16].copy_from_slice(&[0, 0, 9, 9]);
    for spec in [s, derived] {
        assert_eq!(
            run(spec, &b, "l"),
            [(
                "known-undecoded".into(),
                Some(14),
                "acct_file.unk".into(),
                Severity::Warning
            )]
        );
    }
}

// ------------------------------------------------------------------- a value that means not set (ADR 0052)

/// The spec of [`spec`] with the schema 1.4.0, the level with `range` and the value `unset` that means not set, and a
/// counted field `vals` (three bytes at offset 1 of the head, range 1 to 9, unset value 0).
fn with_unset(range: Value, unset: Option<i64>) -> &'static Spec {
    build_with(false, true, &[], None, &move |f| {
        f["schema_version"] = json!("1.4.0");
        let level = &mut f["fields"][5];
        level["range"] = range.clone();
        if let Some(u) = unset {
            level["unset_value"] = json!(u);
        }
        f["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "acct.head.vals", "record": "acct.head", "offset": 1, "size": 3, "count": 3,
            "type": "u8", "kind": "decoded", "doc_key": "vals", "range": {"min": 1, "max": 9},
            "unset_value": 0
        })));
    })
}

#[test]
fn the_unset_value_gives_no_field_range_finding_and_any_other_value_outside_the_range_does() {
    let s = with_unset(json!({"min": 1, "max": 9}), Some(0));
    let mut b = good();
    b[17] = 0;
    b[1..4].copy_from_slice(&[1, 1, 1]);
    assert!(findings(s, &b, 0).is_empty(), "{:?}", findings(s, &b, 0));
    b[17] = 10;
    assert_eq!(
        summary(&findings(s, &b, 0)),
        [("field_range", "value", Severity::Error, Some(17))]
    );
    // the same field without an unset value: the stored 0 is a finding, as before
    let plain = with_unset(json!({"min": 1, "max": 9}), None);
    b[17] = 0;
    assert_eq!(
        summary(&findings(plain, &b, 0)),
        [("field_range", "value", Severity::Error, Some(17))]
    );
}

#[test]
fn the_unset_value_passes_also_off_the_step_grid() {
    let s = with_unset(json!({"min": 2, "max": 8, "step": 2}), Some(1));
    let mut b = good();
    b[1..4].copy_from_slice(&[1, 1, 1]);
    b[21] = 2;
    b[17] = 1;
    assert!(findings(s, &b, 0).is_empty(), "{:?}", findings(s, &b, 0));
    b[17] = 3;
    assert_eq!(
        summary(&findings(s, &b, 0)),
        [("field_range", "value", Severity::Error, Some(17))]
    );
}

#[test]
fn each_element_of_a_counted_field_is_tested_alone() {
    let s = with_unset(json!({"min": 1, "max": 9}), Some(0));
    let mut b = good();
    b[17] = 5;
    b[1..4].copy_from_slice(&[0, 5, 10]);
    assert_eq!(
        summary(&findings(s, &b, 0)),
        [("field_range", "value", Severity::Error, Some(3))]
    );
}
