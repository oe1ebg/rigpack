//! Unit tests of the region views, dumps and the unexplained-range comparison, on the demo pack.

use serde_json::json;

use super::*;
use crate::pack::Kit;
use crate::testkit::{demo_codec, demo_image, demo_image_v2, demo_spec, DEMO};

static KIT: Kit = Kit::new(&[&DEMO]);

fn views_of(img: &[u8]) -> (crate::document::Parsed, Vec<View<'static>>) {
    let p = KIT.parse(img).unwrap();
    let v: Vec<View<'static>> = KIT
        .views(&p)
        .unwrap()
        .into_iter()
        .map(|v| View {
            bytes: Cow::Owned(v.bytes.into_owned()),
            ..v
        })
        .collect();
    (p, v)
}

#[test]
fn hex_dump_has_offsets_hex_and_text() {
    let d = hex_dump(b"DEMO\x00\xffabcdefghijklmnop", 0x10);
    let lines: Vec<&str> = d.lines().collect();
    assert_eq!(lines.len(), 2);
    assert!(lines[0].starts_with("00000010  44 45 4d 4f 00 ff 61"));
    assert!(lines[0].ends_with("|DEMO..abcdefghij|"));
    assert!(lines[1].starts_with("00000020  6b"));
    assert_eq!(hex_dump(&[], 0), "");
}

#[test]
fn the_regions_of_a_file_are_listed_with_their_place() {
    let (_, v) = views_of(&demo_image());
    let rows = regions_json(demo_spec(), &v).unwrap();
    let rows = rows.as_array().unwrap();
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[2]["key"], "demo_image.channels");
    assert_eq!(
        (rows[2]["offset"].as_u64(), rows[2]["size"].as_u64()),
        (Some(28), Some(32))
    );
    assert_eq!(rows[2]["space"], "file");
    assert!(rows[2]["parent"].is_null());
    assert_eq!(region_keys(demo_spec(), &v)[4], "demo_image.vault");
}

#[test]
fn a_derived_view_has_a_space_of_its_own_and_replaces_a_region() {
    let (_, mut v) = views_of(&demo_image());
    let body = demo_image()[28..60].to_vec();
    v.push(View {
        format: "demo_image".into(),
        layout: "image".into(),
        bytes: Cow::Owned(body),
        base: 0,
        replaces: Some("demo_image.channels".into()),
        note: Some("a derived body".into()),
        derived: true,
        regions: Some(vec![Region {
            key: "demo_image.inner".into(),
            format: "demo_image".into(),
            layouts: vec!["image".into()],
            offset: 0,
            size: 4,
            kind: "unknown".into(),
            name: "Inner".into(),
            record: None,
            count: None,
            parent: None,
            raw_in: vec![],
            size_rule: None,
            doc_name: None,
            vendor_name: None,
            copy_of: None,
            secret: false,
            doc_form: None,
            volatile: None,
            record_order: None,
            authority: None,
            copy_transform: None,
            links: None,
            in_use: None,
        }]),
    });
    let rows = regions_json(demo_spec(), &v).unwrap();
    let inner = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["key"] == "demo_image.inner")
        .unwrap();
    assert_eq!(inner["space"], "demo_image");
    assert!(
        inner["parent"].is_null(),
        "a derived view's regions have no file parent"
    );
    let d = find_region(demo_spec(), &v, "demo_image.inner").unwrap();
    assert_eq!(d.bytes.len(), 4);
}

#[test]
fn a_region_is_found_by_key_short_key_or_name() {
    let (_, v) = views_of(&demo_image());
    let by_key = find_region(demo_spec(), &v, "demo_image.settings").unwrap();
    let by_short = find_region(demo_spec(), &v, "settings").unwrap();
    let by_name = find_region(demo_spec(), &v, "SETTINGS").unwrap();
    assert_eq!((by_key.offset, by_short.offset, by_name.offset), (8, 8, 8));
    assert_eq!(by_key.bytes, demo_image()[8..28]);
    assert_eq!(by_key.record.as_deref(), Some("demo.settings"));
    let e = find_region(demo_spec(), &v, "nope")
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("unknown region \"nope\"") && e.contains("demo_image.vault"),
        "{e}"
    );
    let j = dump_json(&by_key);
    assert_eq!(j["offset"], 8);
    assert_eq!(j["hex"].as_str().unwrap().len(), 40);
    assert_eq!(
        dump_header(&by_key),
        "demo_image.settings (Settings), decoded, offset 8 (0x8), 20 bytes"
    );
    let mut noted = by_key.clone();
    noted.note = Some("n".into());
    assert!(dump_header(&noted).ends_with("[n]"));
}

#[test]
fn a_secret_region_is_never_dumped() {
    let (_, v) = views_of(&demo_image());
    let d = find_region(demo_spec(), &v, "vault").unwrap();
    assert!(d.bytes.is_empty());
    assert_eq!(d.size, 4);
    assert!(d.note.as_deref().unwrap().contains("not shown"));
    assert!(!serde_json::to_string(&dump_json(&d))
        .unwrap()
        .contains("09080706"));
    let dec = decoded(&demo_codec(), &v, "vault").unwrap();
    assert_eq!(dec, json!({"kind": "unknown", "secret": true, "size": 4}));
}

#[test]
fn decoded_fields_of_a_region_hide_secret_fields() {
    let (_, v) = views_of(&demo_image());
    let c = demo_codec();
    let s = decoded(&c, &v, "settings").unwrap();
    assert_eq!(s["title"], "AB\u{b0}CD");
    assert_eq!(s["pin"], json!({"redacted": true}));
    let ch = decoded(&c, &v, "channels").unwrap();
    assert_eq!(ch.as_array().unwrap().len(), 2);
    assert_eq!(ch[1]["name"], "CH1");
    assert!(
        decoded(&c, &v, "header_copy").is_err(),
        "a region without decoded fields"
    );
    let e = decoded(&c, &v, "header_copy").unwrap_err().to_string();
    assert!(e.contains("use --hex"), "{e}");
}

#[test]
fn a_region_that_groups_sub_regions_gives_an_object() {
    let (_, mut v) = views_of(&demo_image());
    let mk =
        |key: &str, parent: Option<&str>, off: usize, size: usize, record: Option<&str>| Region {
            key: key.into(),
            format: "demo_image".into(),
            layouts: vec!["image".into()],
            offset: off,
            size,
            kind: "decoded".into(),
            name: key.into(),
            record: record.map(str::to_owned),
            count: None,
            parent: parent.map(str::to_owned),
            raw_in: vec![],
            size_rule: None,
            doc_name: None,
            vendor_name: None,
            copy_of: None,
            secret: false,
            doc_form: None,
            volatile: None,
            record_order: None,
            authority: None,
            copy_transform: None,
            links: None,
            in_use: None,
        };
    v[0].regions = Some(vec![
        mk("g", None, 0, 16, None),
        mk("g.a", Some("g"), 0, 8, Some("demo.header")),
        mk("g.b", Some("g"), 8, 8, None),
    ]);
    let d = decoded(&demo_codec(), &v, "g").unwrap();
    assert_eq!(d["g.a"]["magic"], "DEMO");
    assert_eq!(d["g.b"], json!({"kind": "decoded", "size": 8}));
}

#[test]
fn raw_fields_of_a_record_are_listed_under_underscore_raw() {
    let mut img = demo_image();
    img[36..40].copy_from_slice(&[0, 0xFF, 0, 0]); // channel 0 frequency with a nibble above 9
    let (_, v) = views_of(&img);
    let ch = decoded(&demo_codec(), &v, "channels").unwrap();
    assert_eq!(ch[0]["_raw"][0]["field"], "demo.channel.freq");
    assert_eq!(ch[0]["_raw"][0]["offset"], 36);
}

#[test]
fn a_record_region_that_is_cut_short_is_an_error() {
    let (_, v) = views_of(&demo_image());
    let mut cut = v.clone();
    cut[0].bytes = Cow::Owned(demo_image()[..40].to_vec());
    assert!(decoded(&demo_codec(), &cut, "channels").is_err());
}

#[test]
fn byte_ranges_are_runs_of_differences() {
    assert_eq!(byte_ranges(&[1, 2, 3, 4], &[1, 9, 9, 4]), [(1, 2)]);
    assert_eq!(byte_ranges(&[1, 2], &[1, 2, 3, 4]), [(2, 2)]);
    assert_eq!(byte_ranges(&[1, 2, 3], &[9, 2, 9]), [(0, 1), (2, 1)]);
    assert!(byte_ranges(&[], &[]).is_empty());
}

#[test]
fn unexplained_ranges_skip_records_whose_values_differ() {
    let a = demo_image();
    let mut b = a.clone();
    b[32] = b'Z'; // a channel name: explained by the decoded value
    b[69] = 1; // the vault: an unknown region, every byte counts
    b[6] ^= 0x01; // the unknown low nibble of the header: no decoded value differs
    b[72 + 6] ^= 0x01;
    let (_, va) = views_of(&a);
    let (_, vb) = views_of(&b);
    let r = unexplained_ranges(&demo_codec(), &va, &vb)
        .unwrap()
        .unwrap();
    let at: Vec<(usize, usize, &str)> = r
        .iter()
        .map(|x| (x.offset, x.length, x.region.as_str()))
        .collect();
    assert_eq!(
        at,
        [
            (6, 1, "demo_image.header"),
            (69, 1, "demo_image.vault"),
            (78, 1, "demo_image.header_copy")
        ]
    );
    // different layouts, views or formats cannot be compared
    let (_, v2) = views_of(&demo_image_v2());
    assert!(unexplained_ranges(&demo_codec(), &va, &v2)
        .unwrap()
        .is_none());
    assert!(unexplained_ranges(&demo_codec(), &va, &[])
        .unwrap()
        .is_none());
    assert!(unexplained_ranges(&demo_codec(), &[], &vb)
        .unwrap()
        .is_none());
    let mut two = vb.clone();
    two.push(vb[0].clone());
    assert!(unexplained_ranges(&demo_codec(), &va, &two)
        .unwrap()
        .is_none());
}

#[test]
fn a_region_with_a_size_rule_that_changed_length_is_one_range() {
    let a = demo_image();
    let mk = |bytes: Vec<u8>| View {
        format: "demo_image".into(),
        layout: "image".into(),
        bytes: Cow::Owned(bytes),
        base: 0,
        replaces: None,
        note: None,
        derived: false,
        regions: Some(vec![Region {
            key: "demo_image.tail".into(),
            format: "demo_image".into(),
            layouts: vec!["image".into()],
            offset: 0,
            size: 0,
            kind: "unknown".into(),
            name: "Tail".into(),
            record: None,
            count: None,
            parent: None,
            raw_in: vec![],
            size_rule: Some("to the end".into()),
            doc_name: None,
            vendor_name: None,
            copy_of: None,
            secret: false,
            doc_form: None,
            volatile: None,
            record_order: None,
            authority: None,
            copy_transform: None,
            links: None,
            in_use: None,
        }]),
    };
    let r = unexplained_ranges(
        &demo_codec(),
        &[mk(a[..10].to_vec())],
        &[mk(a[..14].to_vec())],
    )
    .unwrap()
    .unwrap();
    assert_eq!((r[0].offset, r[0].length), (0, 14));
    // same length: plain byte comparison; equal: nothing
    let mut b = a[..10].to_vec();
    b[3] ^= 1;
    let r = unexplained_ranges(&demo_codec(), &[mk(a[..10].to_vec())], &[mk(b)])
        .unwrap()
        .unwrap();
    assert_eq!((r[0].offset, r[0].length), (3, 1));
    assert!(
        unexplained_ranges(&demo_codec(), &[mk(a.clone())], &[mk(a)])
            .unwrap()
            .unwrap()
            .is_empty()
    );
}

#[test]
fn bytes_behind_the_last_whole_record_are_compared_plainly() {
    // channels region of 32 bytes holds two 16-byte records; make the region larger than its records
    let a = demo_image();
    let mk = |bytes: Vec<u8>| View {
        format: "demo_image".into(),
        layout: "image".into(),
        bytes: Cow::Owned(bytes),
        base: 0,
        replaces: None,
        note: None,
        derived: false,
        regions: Some(vec![Region {
            key: "demo_image.chan".into(),
            format: "demo_image".into(),
            layouts: vec!["image".into()],
            offset: 0,
            size: 36,
            kind: "decoded".into(),
            name: "Chan".into(),
            record: Some("demo.channel".into()),
            count: Some(2),
            parent: None,
            raw_in: vec![],
            size_rule: None,
            doc_name: None,
            vendor_name: None,
            copy_of: None,
            secret: false,
            doc_form: None,
            volatile: None,
            record_order: None,
            authority: None,
            copy_transform: None,
            links: None,
            in_use: None,
        }]),
    };
    let mut x = a[28..64].to_vec();
    let y = x.clone();
    x[34] ^= 1; // beyond the two records
    x[5] ^= 1; // inside a record that decodes: explained
    let r = unexplained_ranges(&demo_codec(), &[mk(y)], &[mk(x)])
        .unwrap()
        .unwrap();
    assert_eq!(r.len(), 1);
    assert_eq!((r[0].offset, r[0].length), (34, 1));
}

/// A view of two channel records at a stride of 20 (the spec's record is 16 bytes: 4 bytes of tail each).
fn wide_view(bytes: Vec<u8>) -> View<'static> {
    View {
        format: "demo_image".into(),
        layout: "image".into(),
        bytes: Cow::Owned(bytes),
        base: 0,
        replaces: None,
        note: None,
        derived: false,
        regions: Some(vec![Region {
            key: "demo_image.chan".into(),
            format: "demo_image".into(),
            layouts: vec!["image".into()],
            offset: 0,
            size: 40,
            kind: "decoded".into(),
            name: "Chan".into(),
            record: Some("demo.channel".into()),
            count: Some(2),
            parent: None,
            raw_in: vec![],
            size_rule: None,
            doc_name: None,
            vendor_name: None,
            copy_of: None,
            secret: false,
            doc_form: None,
            volatile: None,
            record_order: None,
            authority: None,
            copy_transform: None,
            links: None,
            in_use: None,
        }]),
    }
}

fn wide_bytes() -> Vec<u8> {
    let a = demo_image();
    let mut x = a[28..44].to_vec();
    x.extend([0; 4]);
    x.extend(&a[44..60]);
    x.extend([0; 4]);
    x
}

#[test]
fn dump_and_diff_walk_a_region_by_its_run_time_stride() {
    let c = demo_codec();
    let v = [wide_view(wide_bytes())];
    // the second record starts at 20, not at 16: its name is found there
    let ch = decoded(&c, &v, "demo_image.chan").unwrap();
    assert_eq!(ch.as_array().unwrap().len(), 2);
    assert_eq!(ch[1]["name"], "CH1");
    // diff: a changed name in record 1 (explained by the decoded value) and a changed tail byte of record 0 (no field
    // covers it)
    let mut x = wide_bytes();
    x[24] = b'Z';
    x[17] ^= 1;
    let r = unexplained_ranges(&c, &v, &[wide_view(x)])
        .unwrap()
        .unwrap();
    let at: Vec<(usize, usize, &str)> = r
        .iter()
        .map(|x| (x.offset, x.length, x.region.as_str()))
        .collect();
    assert_eq!(at, [(17, 1, "demo_image.chan")]);
}

#[test]
fn the_json_forms_of_dump_and_regions_follow_the_dump_schema() {
    use rigpack_spec::schema::{validate, validate_def};
    let (_, v) = views_of(&demo_image());
    let rows = regions_json(demo_spec(), &v).unwrap();
    for row in rows.as_array().unwrap() {
        validate_def("dump.schema.json", "region_info", row, "row").unwrap();
    }
    let mut bad = rows[0].clone();
    bad["kind"] = json!("other");
    assert!(validate_def("dump.schema.json", "region_info", &bad, "row").is_err());
    for key in region_keys(demo_spec(), &v) {
        let d = find_region(demo_spec(), &v, &key).unwrap();
        let j = dump_json(&d);
        validate("dump.schema.json", &j, &key).unwrap();
        validate_def("dump.schema.json", "region_dump", &j, &key).unwrap();
    }
    let mut upper = dump_json(&find_region(demo_spec(), &v, "settings").unwrap());
    upper["hex"] = json!("AB");
    assert!(validate_def("dump.schema.json", "region_dump", &upper, "x").is_err());
}
