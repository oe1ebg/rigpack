//! Unit tests of the edit API against the demo pack of the testkit (data-free). The demo image holds a fixed list of
//! two channels, so an add cannot build here; the synthetic packs' conformance cases cover creation byte for byte.

use serde_json::{json, Value};

use rigpack_spec::Error;

use crate::check::codes;
use crate::edit_api::*;
use crate::testkit::{demo_image, mini, DEMO};
use crate::{ExportMode, ExportOptions, Kit, Parsed};

static KIT: Kit = Kit::new(&[&DEMO]);

fn parsed() -> Parsed {
    let mut b = demo_image();
    b[18] = 1;
    KIT.parse(&b).unwrap()
}

fn lossless(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Lossless,
    })
    .unwrap()
}

fn request_error<T: std::fmt::Debug>(r: crate::Result<T>) -> String {
    match r {
        Err(Error::Request(m)) => m,
        other => panic!("expected a request error, got {other:?}"),
    }
}

fn again(o: &Outcome) -> Parsed {
    KIT.parse(o.bytes.as_ref().expect("bytes")).unwrap()
}

#[test]
fn lists_are_the_tables_of_the_dictionary() {
    let l = channel_lists(&KIT, "demo").unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].list, "demo.channels");
    assert_eq!(l[0].path, "channels");
    assert_eq!(l[0].address, "position");
    assert_eq!(l[0].fixed_size, None);
    assert!(l[0].create && l[0].delete);
    // the unknown pack is named by its key and never quoted
    let e = request_error(channel_lists(&KIT, "ZQXPACK"));
    assert!(
        e.contains("pack:") && e.contains("demo") && !e.contains("ZQXPACK"),
        "{e}"
    );
}

#[test]
fn channels_get_gives_entries_and_columns() {
    let p = parsed();
    let g = channels_get(&KIT, &p, "demo.channels").unwrap();
    assert_eq!(g.pack, "demo");
    assert_eq!(g.count, 2);
    assert_eq!(g.entries.len(), 2);
    assert_eq!(g.entries[1]["slot"], 1);
    let mode = g.columns.iter().find(|c| c.key == "mode").unwrap();
    assert!(mode.choices.as_ref().unwrap().len() > 1);
    assert!(g.columns.iter().all(|c| !c.read_only));
    let m = request_error(channels_get(&KIT, &p, "other"));
    assert!(m.contains("demo.channels"), "{m}");
    let json = serde_json::to_value(&g).unwrap();
    assert_eq!(json["columns"][0]["type"], "utf16le");
}

#[test]
fn channels_set_changes_fields_in_place_and_leaves_the_input() {
    let p = parsed();
    let before = lossless(&p);
    let bytes = p.bytes().to_vec();
    let skip = !before["channels"][1]["skip"].as_bool().unwrap();
    let r = channels_set(
        &KIT,
        &p,
        "demo.channels",
        1,
        &json!({"name": "Zed", "skip": skip}),
    )
    .unwrap();
    assert!(r.outcome.applied && !r.created);
    let mut changed = r.changed.clone();
    changed.sort();
    assert_eq!(changed, ["name", "skip"]);
    let kept = channels_set(&KIT, &p, "demo.channels", 1, &json!({"skip": !skip})).unwrap();
    assert!(kept.changed.is_empty());
    let q = again(&r.outcome);
    assert_eq!(lossless(&q)["channels"][1]["name"], "Zed");
    assert_eq!(
        r.outcome.document.as_ref().unwrap()["channels"][1]["name"],
        "Zed"
    );
    assert_eq!(lossless(&p), before);
    assert_eq!(p.bytes(), bytes.as_slice());
    // nothing to change: the entries stay, and the derived values are recomputed as after any edit
    let same = channels_set(&KIT, &p, "demo.channels", 0, &json!({})).unwrap();
    assert!(same.changed.is_empty());
    let doc = same.outcome.document.unwrap();
    assert_eq!(doc["channels"], before["channels"]);
    assert_eq!(before["settings"]["limit"], 50, "the input is stale");
    assert_eq!(doc["settings"]["limit"], 2);
}

#[test]
fn invalid_sets_are_request_errors() {
    let p = parsed();
    let set = |v: Value| channels_set(&KIT, &p, "demo.channels", 0, &v);
    assert!(request_error(set(json!({"nope": 1}))).contains("nope"));
    assert!(request_error(set(json!({"name": 5}))).contains("name"));
    let m = request_error(set(json!({"mode": "no such mode"})));
    assert!(m.contains("choices"), "{m}");
    assert!(request_error(set(json!(3))).contains("not an object"));
    assert!(request_error(channels_set(&KIT, &p, "x", 0, &json!({}))).contains("x"));
    // a new entry: the slot is the end of the list, and every key needs a value
    assert!(request_error(channels_set(&KIT, &p, "demo.channels", 5, &json!({}))).contains("end"));
    assert!(
        request_error(channels_set(&KIT, &p, "demo.channels", -1, &json!({}))).contains("negative")
    );
    assert!(
        request_error(channels_set(&KIT, &p, "demo.channels", 2, &json!({})))
            .contains("needs a value")
    );
}

#[test]
fn a_new_entry_goes_through_the_edit_and_a_pack_that_cannot_hold_it_says_so() {
    let p = parsed();
    let mut e = lossless(&p)["channels"][0].clone();
    let o = e.as_object_mut().unwrap();
    o.remove("index");
    // the list is stored with a count of 2 and holds 2 entries
    let r = channels_set(&KIT, &p, "demo.channels", 2, &e).unwrap();
    assert!(!r.outcome.applied && r.outcome.document.is_none());
    assert_eq!(r.outcome.findings[0].code, codes::TABLE_FULL);
}

#[test]
fn channels_delete_refuses_by_the_rules_and_validates_the_request() {
    let p = parsed();
    let r = channels_delete(&KIT, &p, "demo.channels", &[1]).unwrap();
    assert!(!r.outcome.applied);
    assert_eq!(r.removed, 0);
    assert!(r.outcome.document.is_none() && r.outcome.bytes.is_none());
    assert_eq!(r.outcome.findings[0].code, codes::MIN_LIVE);
    assert!(request_error(channels_delete(&KIT, &p, "demo.channels", &[])).contains("no slots"));
    assert!(request_error(channels_delete(&KIT, &p, "demo.channels", &[1, 1])).contains("twice"));
    assert!(request_error(channels_delete(&KIT, &p, "demo.channels", &[9])).contains("not a live"));
}

#[test]
fn settings_get_gives_field_data_and_values() {
    let p = parsed();
    let all = settings_get(&KIT, &p, None).unwrap();
    assert_eq!(all.setting, None);
    let keys: Vec<&str> = all.settings.iter().map(|s| s.field.key.as_str()).collect();
    assert!(keys.contains(&"title") && keys.contains(&"level") && keys.contains(&"limit"));
    let level = all
        .settings
        .iter()
        .find(|s| s.field.key == "level")
        .unwrap();
    assert_eq!(level.value, 1);
    let limit = all
        .settings
        .iter()
        .find(|s| s.field.key == "limit")
        .unwrap();
    assert!(limit.field.read_only);
    let one = settings_get(&KIT, &p, Some("level")).unwrap();
    assert_eq!(one.setting.as_deref(), Some("level"));
    assert_eq!(one.settings.len(), 1);
    let m = request_error(settings_get(&KIT, &p, Some("nope")));
    assert!(m.contains("nope"));
    let json = serde_json::to_value(&one).unwrap();
    assert_eq!(json["settings"][0]["value"], 1);
}

#[test]
fn settings_set_changes_one_setting() {
    let p = parsed();
    let r = settings_set(&KIT, &p, "title", &json!("New")).unwrap();
    assert!(r.outcome.applied);
    assert_eq!(r.new, "New");
    assert_ne!(r.old, r.new);
    assert_eq!(lossless(&again(&r.outcome))["settings"]["title"], "New");
    // a reference to a live entry, and the "none" value
    assert!(
        settings_set(&KIT, &p, "level", &json!(0))
            .unwrap()
            .outcome
            .applied
    );
    assert!(
        settings_set(&KIT, &p, "level", &json!(255))
            .unwrap()
            .outcome
            .applied
    );
}

#[test]
fn a_reference_that_names_no_live_entry_is_refused_with_a_finding() {
    let p = parsed();
    let r = settings_set(&KIT, &p, "level", &json!(7)).unwrap();
    assert!(!r.outcome.applied);
    assert!(r.outcome.document.is_none());
    let f = &r.outcome.findings[0];
    assert_eq!(f.code, codes::DANGLING_REFERENCE);
    assert!(f.offset.is_some());
    assert!(!f.region.is_empty());
}

#[test]
fn invalid_setting_requests_are_errors() {
    let p = parsed();
    assert!(request_error(settings_set(&KIT, &p, "nope", &json!(1))).contains("nope"));
    assert!(request_error(settings_set(&KIT, &p, "limit", &json!(1))).contains("read-only"));
    assert!(request_error(settings_set(&KIT, &p, "title", &json!(1))).contains("kind"));
}

#[test]
fn a_document_becomes_a_parsed_file_and_must_be_lossless() {
    let p = parsed();
    let doc = lossless(&p);
    let again = parsed_document(&KIT, &doc, None);
    // the demo document has a redacted secret: it needs the original file
    let m = match again {
        Err(Error::Document(m)) => m,
        other => panic!("expected a document error, got {other:?}"),
    };
    assert!(m.contains("redacted"), "{m}");
    let q = parsed_document(&KIT, &doc, Some(p.bytes())).unwrap();
    assert_eq!(q.bytes(), p.bytes());
    assert!(parsed_document(&KIT, &json!(3), None).is_err());
    assert!(parsed_document(&KIT, &doc, Some(&[1, 2, 3])).is_err());
}

// ---------------------------------------------------------------------------------------------- add, duplicate, move

#[test]
fn channels_add_duplicate_and_move_validate_the_request() {
    let p = parsed();
    let v = json!({"name": "Zed"});
    for (r, what) in [
        (
            channels_add(&KIT, &p, "nope", &v, None).map(|_| ()),
            "unknown list",
        ),
        (
            channels_add(&KIT, &p, "demo.channels", &json!(3), None).map(|_| ()),
            "values not an object",
        ),
        (
            channels_add(&KIT, &p, "demo.channels", &v, Some(-1)).map(|_| ()),
            "negative place",
        ),
        (
            channels_add(&KIT, &p, "demo.channels", &v, Some(9)).map(|_| ()),
            "place out of range",
        ),
        (
            channels_duplicate(&KIT, &p, "demo.channels", 7, None).map(|_| ()),
            "source not live",
        ),
        (
            channels_duplicate(&KIT, &p, "demo.channels", 0, Some(9)).map(|_| ()),
            "place out of range",
        ),
        (
            channels_move(&KIT, &p, "demo.channels", 7, 0).map(|_| ()),
            "source not live",
        ),
        (
            channels_move(&KIT, &p, "demo.channels", 0, 2).map(|_| ()),
            "to out of range",
        ),
        (
            channels_move(&KIT, &p, "demo.channels", 0, -1).map(|_| ()),
            "to negative",
        ),
        (
            channels_move(&KIT, &p, "demo.channels", 1, 1).map(|_| ()),
            "to equal to the source",
        ),
    ] {
        let m = request_error(r);
        assert!(!m.is_empty(), "{what}");
    }
}

#[test]
fn a_duplicate_carries_the_lossless_keys_of_its_source_past_the_request_validation() {
    let p = KIT.parse(&crate::testkit::demo_image_v2()).unwrap();
    let mut src = lossless(&p)["channels"][0].clone();
    src.as_object_mut().unwrap().remove("index");
    assert!(
        src.get("unknown_hex").is_some(),
        "the fixture entry has a lossless key: {src}"
    );
    // a user-supplied entry with that key is refused by the validation ...
    let m = request_error(channels_add(&KIT, &p, "demo.channels", &src, None));
    assert!(m.contains("unknown key"), "{m}");
    // ... a duplicate is not: it goes on to the build, which the demo pack cannot do
    let m = request_error(channels_duplicate(&KIT, &p, "demo.channels", 0, None));
    assert!(m.contains("does not build"), "{m}");
}

#[test]
fn channels_move_in_a_position_list_shifts_the_entries() {
    let p = parsed();
    let before = lossless(&p);
    let r = channels_move(&KIT, &p, "demo.channels", 1, 0).unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    assert_eq!((r.from, r.to), (1, 0));
    let after = lossless(&again(&r.outcome));
    assert_eq!(after["channels"][0]["name"], before["channels"][1]["name"]);
    assert_eq!(after["channels"][1]["name"], before["channels"][0]["name"]);
    // the input is not changed
    assert_eq!(lossless(&p), before);
}

#[test]
fn channels_set_many_applies_every_item_or_none() {
    let p = parsed();
    let before = lossless(&p);
    let items = [(0, json!({"name": "One"})), (1, json!({"name": "Two"}))];
    let r = channels_set_many(&KIT, &p, "demo.channels", &items).unwrap();
    assert!(r.outcome.applied);
    assert_eq!(r.entries.len(), 2);
    assert_eq!(r.entries[1].slot, 1);
    assert_eq!(r.entries[0].changed, vec!["name".to_owned()]);
    // the bytes equal those of the same items one by one
    let one = channels_set(&KIT, &p, "demo.channels", 0, &items[0].1).unwrap();
    let two = channels_set(&KIT, &again(&one.outcome), "demo.channels", 1, &items[1].1).unwrap();
    assert_eq!(r.outcome.bytes, two.outcome.bytes);
    assert_eq!(lossless(&p), before);
    // an invalid item makes the whole call a request error
    for bad in [
        vec![],
        vec![(0, json!({"name": "A"})), (0, json!({"name": "B"}))],
        vec![(5, json!({"name": "A"}))],
        vec![(0, json!({"nope": 1}))],
        vec![(0, json!({"name": 5}))],
    ] {
        request_error(channels_set_many(&KIT, &p, "demo.channels", &bad));
    }
}

/// A list whose record has a secret field: the demo of the mini pack with its rows as a position list.
#[test]
fn a_list_with_a_secret_field_refuses_every_edit_that_would_carry_or_shift_it() {
    use crate::testkit::mini;
    let files = mini::edit(mini::files(), "fields.json", |f| {
        for x in f["fields"].as_array_mut().unwrap() {
            if x["key"] == "mini.row.tag" {
                x["secret"] = json!(true);
            }
        }
        f["tables"] = json!([{"key": "mini.rows", "path": "rows", "record": "mini.row", "identity": "position",
            "doc": "Rows.", "evidence": "E", "source": ["capture"]}]);
    });
    let pack = mini::pack("mini", files);
    let kit = mini::kit(vec![pack]);
    // the secret values: none of their renderings is in an error text
    let secrets = *b"QZXJ";
    let img = mini::image(
        "M1",
        [
            (1, 0, secrets[0]),
            (2, 0, secrets[1]),
            (3, 0, secrets[2]),
            (4, 0, secrets[3]),
        ],
        [0; 4],
    );
    let parsed = kit.parse(&img).unwrap();
    let values = json!({"freq": 5, "mode": "a"});
    let mut errors = vec![
        channels_duplicate(&kit, &parsed, "mini.rows", 0, None).map(|_| ()),
        channels_move(&kit, &parsed, "mini.rows", 0, 2).map(|_| ()),
        channels_add(&kit, &parsed, "mini.rows", &values, Some(1)).map(|_| ()),
    ];
    for e in errors.drain(..) {
        let m = request_error(e);
        assert!(m.contains("mini.rows") && m.contains("tag"), "{m}");
        assert_eq!(secret_renderings(&m, &secrets), Vec::<String>::new(), "{m}");
    }
}

/// The renderings of a secret byte (the character, the decimal code, the 0x hexadecimal code) that a text holds.
fn secret_renderings(text: &str, secrets: &[u8]) -> Vec<String> {
    let lower = text.to_lowercase();
    secrets
        .iter()
        .flat_map(|&b| [(b as char).to_string(), b.to_string(), format!("0x{b:02x}")])
        .filter(|r| {
            if r.len() == 1 {
                text.contains(r.as_str())
            } else {
                lower.contains(&r.to_lowercase())
            }
        })
        .collect()
}

#[test]
fn the_secret_check_reports_every_rendering_of_a_secret() {
    for text in [
        "has Q here",
        "has 81 here",
        "has 0x51 here",
        "has 0X51 here",
    ] {
        assert!(!secret_renderings(text, b"Q").is_empty(), "{text}");
    }
    assert!(secret_renderings("list a: field tag", b"Q").is_empty());
}

#[test]
fn a_place_number_becomes_an_index_only_when_it_fits() {
    assert_eq!(index_of(-1), None);
    assert_eq!(index_of(i64::MIN), None);
    assert_eq!(index_of(0), Some(0));
    let big = (1i64 << 32) + 6;
    assert_eq!(index_of(big), usize::try_from(big).ok());
    assert_ne!(index_of(big), Some(6));
}

#[test]
fn a_place_number_beyond_32_bits_is_out_of_range_like_any_other() {
    let p = parsed();
    let big = (1i64 << 32) + 1;
    let v = json!({"name": "Zed"});
    request_error(channels_add(&KIT, &p, "demo.channels", &v, Some(big)));
    request_error(channels_duplicate(&KIT, &p, "demo.channels", 0, Some(big)));
    request_error(channels_move(&KIT, &p, "demo.channels", 0, big));
    request_error(channels_set(&KIT, &p, "demo.channels", big, &v));
}

// ---------------------------------------------------------------------------------------------- id list sorted by id

/// The mini pack with its rows as an id list sorted by its id (the tag byte), up to four entries. `max` is the
/// declared top of the id range.
fn id_list(max: u32) -> (Kit, Parsed) {
    use crate::testkit::mini;
    let files = mini::edit(mini::files(), "fields.json", |f| {
        for x in f["fields"].as_array_mut().unwrap() {
            if x["key"] == "mini.row.tag" {
                x["type"] = json!("u8");
                x["doc_key"] = json!("id");
                x["default"] = json!(0);
                x["range"] = json!({"min": 0, "max": max});
            }
        }
        f["tables"] = json!([{"key": "mini.rows", "path": "rows", "record": "mini.row", "identity": "id",
            "id_field": "mini.row.tag", "sort": {"key": "id", "direction": "asc"},
            "doc": "Rows.", "evidence": "E", "source": ["capture"]}]);
    });
    let files = mini::edit(files, "conversion.json", |c| c["rules"] = json!([]));
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    // the ids 0, 1 and 3, and one empty place
    let img = mini::image(
        "M1",
        [(10, 0, 0), (11, 1, 1), (13, 2, 3), (0, 0, 0xFF)],
        [0; 4],
    );
    let parsed = kit.parse(&img).unwrap();
    (kit, parsed)
}

fn ids_of(kit: &Kit, o: &Outcome) -> Vec<(i64, i64)> {
    let p = kit.parse(o.bytes.as_ref().expect("bytes")).unwrap();
    lossless(&p)["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["id"].as_i64().unwrap(), r["freq"].as_i64().unwrap()))
        .collect()
}

#[test]
fn an_add_to_an_id_list_sorted_by_id_takes_the_next_free_id_and_its_sorted_place() {
    let (kit, p) = id_list(9);
    let r = channels_add(
        &kit,
        &p,
        "mini.rows",
        &json!({"freq": 77, "mode": "a"}),
        None,
    )
    .unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    assert_eq!(r.slot, Some(2));
    assert_eq!(
        ids_of(&kit, &r.outcome),
        vec![(0, 10), (1, 11), (2, 77), (3, 13)]
    );
    assert_eq!(
        r.changed.iter().filter(|k| *k == "id").count(),
        1,
        "{:?}",
        r.changed
    );
    // a given id is kept
    let r = channels_add(&kit, &p, "mini.rows", &json!({"freq": 78, "id": 2}), None).unwrap();
    assert_eq!(r.slot, Some(2));
    assert_eq!(ids_of(&kit, &r.outcome)[2], (2, 78));
    let r = channels_add(&kit, &p, "mini.rows", &json!({"freq": 79, "id": 8}), None).unwrap();
    assert_eq!(ids_of(&kit, &r.outcome)[3], (8, 79));
    assert_eq!(r.changed.iter().filter(|k| *k == "id").count(), 1);
    // with a place the id is the place
    let r = channels_add(&kit, &p, "mini.rows", &json!({"freq": 80}), Some(5)).unwrap();
    assert_eq!(r.slot, Some(5));
    assert_eq!(r.changed.iter().filter(|k| *k == "id").count(), 1);
}

#[test]
fn a_duplicate_in_an_id_list_sorted_by_id_takes_the_next_free_id() {
    let (kit, p) = id_list(9);
    let r = channels_duplicate(&kit, &p, "mini.rows", 1, None).unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    assert_eq!(r.slot, Some(2));
    assert_eq!(
        ids_of(&kit, &r.outcome),
        vec![(0, 10), (1, 11), (2, 11), (3, 13)]
    );
}

#[test]
fn the_requested_id_of_an_add_or_a_duplicate_keeps_to_the_declared_range() {
    let (kit, p) = id_list(4);
    let a = request_error(channels_add(
        &kit,
        &p,
        "mini.rows",
        &json!({"freq": 1}),
        Some(7),
    ));
    let d = request_error(channels_duplicate(&kit, &p, "mini.rows", 0, Some(7)));
    assert!(a.contains("id") && a.contains("range"), "{a}");
    assert_eq!(a, d);
    let r = channels_duplicate(&kit, &p, "mini.rows", 0, Some(2)).unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    assert_eq!(r.slot, Some(2));
    assert_eq!(ids_of(&kit, &r.outcome)[2], (2, 10));
}

// ------------------------------------------------------------------------------------------- tagged references

/// The mini pack with a tagged reference: `rows.*.freq` names a row, by its place when `mode` is a, by its place
/// plus one when `mode` is b; `mode` c names nothing.
fn tagged() -> (Kit, Parsed) {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    let reference = |key: &str, value: i64, base: i64| {
        json!({"key": key, "field": "mini.row.freq", "path": "rows.*.freq", "table": "t.rows", "base": base,
            "none": [60000], "on_delete": "refuse", "tag": {"field": "mini.row.mode", "value": value}, "evidence": "E", "source": ["capture"]})
    };
    f["references"] = json!([reference("r.a", 0, 0), reference("r.b", 1, 1)]);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let bytes = mini::image(
        "M1",
        [(0, 0, b'p'), (1, 1, b'q'), (2, 0, b'r'), (3, 2, b's')],
        [0x5A; 4],
    );
    let parsed = kit.parse(&bytes).expect("parses");
    (kit, parsed)
}

#[test]
fn a_tag_and_its_target_are_checked_against_the_table_of_the_new_tag() {
    let (kit, p) = tagged();
    let set = |values: Value| {
        channels_set(&kit, &p, "t.rows", 0, &values)
            .unwrap()
            .outcome
    };
    // 4 is a row for mode b only, 0 for mode a only
    assert!(set(json!({"mode": "b", "freq": 4})).applied);
    let refused = set(json!({"mode": "b", "freq": 0}));
    assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
    assert_eq!(refused.findings[0].rule, "r.b");
    // the same number, and a none value, and a tag that names nothing
    assert!(set(json!({"mode": "b", "freq": 60000})).applied);
    assert!(set(json!({"mode": "c", "freq": 999})).applied);
    // only the target: the stored tag
    assert!(set(json!({"freq": 3})).applied);
    assert!(!set(json!({"freq": 4})).applied);
    // the tag with its stored value is no change
    assert!(set(json!({"mode": "a"})).applied);
}

#[test]
fn a_change_of_the_tag_without_its_target_is_a_request_error() {
    let (kit, p) = tagged();
    for (slot, mode) in [(0, "b"), (0, "c"), (3, "a")] {
        let e = request_error(channels_set(
            &kit,
            &p,
            "t.rows",
            slot,
            &json!({"mode": mode}),
        ));
        assert!(e.contains("mode") && e.contains("freq"), "{e}");
        let items = [(slot, json!({"mode": mode}))];
        let e = request_error(channels_set_many(&kit, &p, "t.rows", &items));
        assert!(e.contains("mode") && e.contains("freq"), "{e}");
    }
}

#[test]
fn a_new_entry_is_checked_against_the_table_of_its_tag() {
    let (kit, p) = tagged();
    // the pack holds four rows: the edit itself cannot add, but the check of the target comes first
    let add = |mode: &str| {
        let values = json!({"mode": mode, "freq": 4, "tag": "n"});
        channels_add(&kit, &p, "t.rows", &values, None)
    };
    let found = add("a").unwrap().outcome.findings;
    assert_eq!(found[0].code, codes::DANGLING_REFERENCE);
    let copy = channels_duplicate(&kit, &p, "t.rows", 1, None);
    assert!(
        !matches!(copy, Ok(c) if c.outcome.findings.iter().any(|f| f.code == codes::DANGLING_REFERENCE))
    );
}

#[test]
fn a_named_value_takes_the_name_of_the_table_of_its_new_tag() {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    let reference = |key: &str, value: i64, base: i64| {
        json!({"key": key, "field": "mini.row.freq", "path": "rows.*.freq", "table": "t.rows",
            "base": base, "none": [60000], "on_delete": "refuse", "name_field": "mini.row.tag",
            "tag": {"field": "mini.row.mode", "value": value}, "evidence": "E", "source": ["capture"]})
    };
    f["references"] = json!([reference("r.a", 0, 0), reference("r.b", 1, 1)]);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let rows = [(0, 0, b'p'), (1, 1, b'q'), (2, 0, b'r'), (3, 2, b's')];
    let p = kit
        .parse(&mini::image("M1", rows, [0x5A; 4]))
        .expect("parses");
    // row 3 has a tag that names nothing: a bare integer becomes a named value
    for slot in [0, 3] {
        let values = json!({"mode": "b", "freq": {"index": 2}});
        let done = channels_set(&kit, &p, "t.rows", slot, &values).unwrap();
        let doc = done.outcome.document.expect("applied");
        assert_eq!(
            doc["rows"][slot as usize]["freq"],
            json!({"index": 2, "name": "q"})
        );
    }
}

/// A member record that refuses a delete: the finding lies where the member list is.
#[test]
fn a_dangling_member_record_is_found_at_its_member_list() {
    let mut files = mini::files();
    // the conversion rules name the field that the member list replaces
    files.retain(|(name, _)| *name != "conversion.json");
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let marked = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    let records = f["records"].as_array_mut().unwrap();
    records.push(marked(json!({"key": "mini.ref", "name": "R", "size": 1})));
    let fields = f["fields"].as_array_mut().unwrap();
    fields.retain(|x| x["key"] != "mini.row.freq");
    for v in [
        json!({"key": "mini.row.refs", "record": "mini.row", "offset": 0, "size": 2, "count": 2,
            "type": "record", "element": "mini.ref", "doc_key": "refs"}),
        json!({"key": "mini.ref.kind", "record": "mini.ref", "offset": 0, "size": 1, "type": "bits",
            "mask": "0xC0", "doc_key": "kind"}),
        json!({"key": "mini.ref.to", "record": "mini.ref", "offset": 0, "size": 1, "type": "bits",
            "mask": "0x3F", "doc_key": "to"}),
    ] {
        let mut v = marked(v);
        v["kind"] = json!("decoded");
        fields.push(v);
    }
    f["tables"] = json!([marked(
        json!({"key": "t.rows", "path": "rows", "record": "mini.row",
        "identity": "position"})
    )]);
    f["references"] = json!([marked(json!({"key": "r.a", "field": "mini.ref.to",
        "path": "rows.*.refs.*.to", "table": "t.rows", "on_delete": "refuse",
        "tag": {"field": "mini.ref.kind", "value": 1}}))]);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    // row 1 holds a member of kind 1 that names row 2
    let mut bytes = mini::image("M1", [(0, 0, b'p'); 4], [0x5A; 4]);
    bytes[14] = 0x42;
    let p = kit.parse(&bytes).expect("parses");
    let out = channels_delete(&kit, &p, "t.rows", &[2]);
    let found = match out {
        Ok(d) => d.outcome.findings,
        Err(e) => panic!("{e}"),
    };
    assert_eq!(found[0].code, codes::DANGLING_REFERENCE);
    assert_eq!(found[0].offset, Some(14));
    assert_eq!(found[0].region, "mini_image.rows");
    assert_eq!(found[0].path.as_deref(), Some("rows.1.refs.0.to"));
}

/// A declared side effect of a set of `field`: when the new value is `when`, `target` takes `set`.
fn effect(record: &str, field: &str, effects: [(&str, Value, &str); 2]) -> Value {
    let effects = effects.map(|(target, set, when)| {
        json!({"target": format!("{record}.{target}"), "set": set, "when": {"op": "eq", "value": when}})
    });
    json!([{"key": "mini.r_effect", "record": record, "field": format!("{record}.{field}"),
        "effects": effects, "evidence": "E", "source": ["capture"]}])
}

/// The rows of `tagged`, with the files changed by `change`.
fn tagged_with(change: impl FnOnce(&mut Value)) -> (Kit, Parsed) {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    change(f);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let rows = [(0, 0, b'p'), (1, 1, b'q'), (2, 0, b'r'), (3, 2, b's')];
    let parsed = kit
        .parse(&mini::image("M1", rows, [0x5A; 4]))
        .expect("parses");
    (kit, parsed)
}

/// `tagged_with`, with the first section as the settings: `mini.settings` takes the place of `mini.header`.
fn tagged_settings(change: impl FnOnce(&mut Value)) -> (Kit, Parsed) {
    let mut files = mini::files();
    // the conversion rules name the header
    files.retain(|(name, _)| *name != "conversion.json");
    let fields = files[0]
        .1
        .to_string()
        .replace("mini.header", "mini.settings");
    files[0].1 = serde_json::from_str(&fields).unwrap();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    change(f);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let rows = [(0, 0, b'p'), (1, 1, b'q'), (2, 0, b'r'), (3, 2, b's')];
    let parsed = kit
        .parse(&mini::image("M1", rows, [0x5A; 4]))
        .expect("parses");
    (kit, parsed)
}

/// Two references of `field` on `path`, tagged by `tag_field`: stored 0 names the rows, stored 1 the rows plus one.
fn two_tags(field: &str, path: &str, tag_field: &str) -> Value {
    let reference = |key: &str, value: i64| {
        json!({"key": key, "field": field, "path": path, "table": "t.rows", "base": value,
            "none": [9], "on_delete": "refuse", "tag": {"field": tag_field, "value": value},
            "evidence": "E", "source": ["capture"]})
    };
    json!([reference("r.a", 0), reference("r.b", 1)])
}

#[test]
fn a_setting_is_checked_against_the_table_of_the_stored_tag() {
    let (kit, p) = tagged_settings(|f| {
        f["references"] = two_tags(
            "mini.settings.level",
            "settings.level",
            "mini.settings.mode",
        );
    });
    // the stored tag is a: rows 0 to 3
    assert!(
        settings_set(&kit, &p, "level", &json!(3))
            .unwrap()
            .outcome
            .applied
    );
    let refused = settings_set(&kit, &p, "level", &json!(4)).unwrap().outcome;
    assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
    assert_eq!(refused.findings[0].rule, "r.a");
    let e = request_error(settings_set(&kit, &p, "mode", &json!("b")));
    assert!(e.contains("mode") && e.contains("level"), "{e}");
}

#[test]
fn a_side_effect_of_a_setting_is_checked_like_a_given_value() {
    let (kit, p) = tagged_settings(|f| {
        f["references"] = two_tags(
            "mini.settings.level",
            "settings.level",
            "mini.settings.mode",
        );
        f["dependencies"] = effect(
            "mini.settings",
            "name",
            [("level", json!(7), "dd"), ("mode", json!("b"), "tt")],
        );
    });
    let refused = settings_set(&kit, &p, "name", &json!("dd"))
        .unwrap()
        .outcome;
    assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
    let e = request_error(settings_set(&kit, &p, "name", &json!("tt")));
    assert!(e.contains("mode") && e.contains("level"), "{e}");
}

#[test]
fn a_side_effect_of_an_entry_is_checked_like_a_given_value() {
    let (kit, p) = tagged_with(|f| {
        f["references"] = two_tags("mini.row.freq", "rows.*.freq", "mini.row.mode");
        f["dependencies"] = effect(
            "mini.row",
            "tag",
            [("freq", json!(3000), "d"), ("mode", json!("b"), "t")],
        );
    });
    let set = |values: Value| channels_set(&kit, &p, "t.rows", 0, &values);
    let refused = set(json!({"tag": "d"})).unwrap().outcome;
    assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
    let e = request_error(set(json!({"tag": "t"})));
    assert!(e.contains("mode") && e.contains("freq"), "{e}");
    // the call gives the target: the tag of the side effect applies to it
    assert!(set(json!({"tag": "t", "freq": 4})).unwrap().outcome.applied);
}

#[test]
fn a_tag_with_a_dotted_document_key_is_read() {
    let (kit, p) = tagged_with(|f| {
        let fields = f["fields"].as_array_mut().unwrap();
        let mode = fields.iter_mut().find(|x| x["key"] == "mini.row.mode");
        mode.unwrap()["doc_key"] = json!("flags.mode");
        f["references"] = two_tags("mini.row.freq", "rows.*.freq", "mini.row.mode");
    });
    let set = |freq: i64| {
        channels_set(&kit, &p, "t.rows", 0, &json!({"freq": freq}))
            .unwrap()
            .outcome
    };
    assert!(set(3).applied);
    let refused = set(4);
    assert!(!refused.applied);
    assert_eq!(refused.findings[0].rule, "r.a");
}

#[test]
fn a_call_that_gives_a_dotted_tag_writes_it_nested_and_checks_its_table() {
    let (kit, p) = tagged_with(|f| {
        let fields = f["fields"].as_array_mut().unwrap();
        let mode = fields.iter_mut().find(|x| x["key"] == "mini.row.mode");
        mode.unwrap()["doc_key"] = json!("flags.mode");
        f["references"] = two_tags("mini.row.freq", "rows.*.freq", "mini.row.mode");
    });
    let set = |values: Value| channels_set(&kit, &p, "t.rows", 0, &values);
    // rows 1 to 4 are live in the table of b, rows 0 to 3 in the table of a
    let done = set(json!({"flags.mode": "b", "freq": 4})).unwrap().outcome;
    assert!(done.applied);
    let row = &done.document.unwrap()["rows"][0];
    assert_eq!(row["flags"]["mode"], json!("b"));
    assert!(row.get("flags.mode").is_none());
    let refused = set(json!({"flags.mode": "b", "freq": 0})).unwrap().outcome;
    assert_eq!(refused.findings[0].rule, "r.b");
    let e = request_error(set(json!({"flags.mode": "b"})));
    assert!(e.contains("flags.mode") && e.contains("freq"), "{e}");
}

// ------------------------------------------------------------------------------- a tagged member without its target

/// Rows with two members each: `kind` 1 names a row by `to`. The pack encodes with `options`.
fn tagged_members(options: crate::format::walker::EncodeOptions) -> (Kit, Parsed) {
    use crate::testkit::mini;
    let mut files = mini::files();
    files.retain(|(name, _)| *name != "conversion.json");
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let marked = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    f["records"]
        .as_array_mut()
        .unwrap()
        .push(marked(json!({"key": "mini.ref", "name": "R", "size": 1})));
    let fields = f["fields"].as_array_mut().unwrap();
    fields.retain(|x| x["key"] != "mini.row.freq");
    for v in [
        json!({"key": "mini.row.refs", "record": "mini.row", "offset": 0, "size": 2, "count": 2,
            "type": "record", "element": "mini.ref", "doc_key": "refs"}),
        json!({"key": "mini.ref.kind", "record": "mini.ref", "offset": 0, "size": 1, "type": "bits",
            "mask": "0xC0", "doc_key": "kind"}),
        json!({"key": "mini.ref.to", "record": "mini.ref", "offset": 0, "size": 1, "type": "bits",
            "mask": "0x3F", "doc_key": "to"}),
    ] {
        let mut v = marked(v);
        v["kind"] = json!("decoded");
        fields.push(v);
    }
    f["tables"] = json!([marked(
        json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"})
    )]);
    f["references"] = json!([marked(json!({"key": "r.a", "field": "mini.ref.to",
        "path": "rows.*.refs.*.to", "table": "t.rows", "on_delete": "refuse",
        "tag": {"field": "mini.ref.kind", "value": 1}}))]);
    let kit = mini::kit(vec![mini::pack_encoding("mini", files, options)]);
    let mut bytes = mini::image("M1", [(0, 0, b'p'); 4], [0x5A; 4]);
    bytes[10] = 0x42;
    let parsed = kit.parse(&bytes).expect("parses");
    (kit, parsed)
}

#[test]
fn a_tagged_member_without_its_target_is_a_request_error() {
    use crate::format::walker::EncodeOptions;
    for options in [EncodeOptions::STRICT, EncodeOptions::KEEP] {
        let (kit, p) = tagged_members(options);
        for member in [json!({"kind": 1}), json!({"kind": 1, "to": null})] {
            let values = json!({"refs": [member, {"kind": 0, "to": 0}]});
            let e = request_error(channels_set(&kit, &p, "t.rows", 0, &values));
            assert!(e.contains("kind") && e.contains("to"), "{e}");
            let e = request_error(channels_set_many(
                &kit,
                &p,
                "t.rows",
                &[(0, values.clone())],
            ));
            assert!(e.contains("kind") && e.contains("to"), "{e}");
        }
        // members that name their target
        let values = json!({"refs": [{"kind": 1, "to": 3}, {"kind": 0, "to": 0}]});
        let r = channels_set(&kit, &p, "t.rows", 0, &values).unwrap();
        assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    }
}

// ------------------------------------------------------------------------------------- a condition on a dotted key

/// `freq` is editable while the nested value `opt.mode` of the row is `a`.
#[test]
fn a_condition_on_a_dotted_key_reads_the_nested_value() {
    use crate::testkit::mini;
    let mut files = mini::files();
    files.retain(|(name, _)| *name != "conversion.json");
    let f = &mut files[0].1;
    let mode = f["fields"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|x| x["key"] == "mini.row.mode")
        .unwrap();
    mode["doc_key"] = json!("opt.mode");
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    f["dependencies"] = json!([{"key": "d.freq", "record": "mini.row", "field": "mini.row.freq",
        "condition": {"field": "mini.row.mode", "op": "eq", "value": "a"},
        "evidence": "E", "source": ["capture"]}]);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let image = mini::image(
        "M1",
        [(1, 0, b'p'), (2, 1, b'q'), (3, 0, b'r'), (4, 0, b's')],
        [0x5A; 4],
    );
    let p = kit.parse(&image).unwrap();
    let met = channels_set(&kit, &p, "t.rows", 0, &json!({"freq": 9})).unwrap();
    assert!(met.outcome.applied, "{:?}", met.outcome.findings);
    let broken = channels_set(&kit, &p, "t.rows", 1, &json!({"freq": 9})).unwrap();
    assert!(!broken.outcome.applied);
    assert_eq!(broken.outcome.findings[0].code, codes::FIELD_NOT_EDITABLE);
    let got = channels_get(&kit, &p, "t.rows").unwrap();
    let locked: Vec<i64> = got.locked.iter().map(|l| l.slot).collect();
    assert_eq!(locked, [1]);
}

// ----------------------------------------------------------------------------------- what a reference result shows

#[test]
fn a_reference_shows_its_keep_values_and_the_key_of_its_name() {
    use crate::testkit::mini;
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    f["references"] = json!([{"key": "r.freq", "field": "mini.row.freq", "path": "rows.*.freq", "table": "t.rows",
        "none": [9], "keep": [60000, 7], "on_delete": "clear", "name_field": "mini.row.tag",
        "evidence": "E", "source": ["capture"]}]);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let p = kit
        .parse(&mini::image("M1", [(9, 0, b'p'); 4], [0x5A; 4]))
        .unwrap();
    let got = channels_get(&kit, &p, "t.rows").unwrap();
    let freq = got.columns.iter().find(|c| c.key == "freq").unwrap();
    let r = &freq.references.as_ref().unwrap()[0];
    assert_eq!(r.keep, [60000, 7]);
    assert_eq!(r.name_key.as_deref(), Some("tag"));
}

/// The member group column of the toypacket dictionary: its reference declares a name field. No list of the dictionary
/// holds members, so the column is asked for directly.
#[test]
fn the_member_group_column_of_toypacket_shows_the_key_of_its_name() {
    let spec = rigpack_spec::embed_spec!(
        "../../../packs/toypacket/spec",
        [
            "fields.json",
            "enums.json",
            "undecoded.json",
            "check.json",
            "version.json",
            "protocol.json"
        ]
    )
    .expect("the toypacket spec is valid");
    let group = spec.field("tp.member.group").unwrap();
    let got = super::reference_infos(&spec, group, "members.*.group").expect("references");
    assert_eq!(got[0].name_key.as_deref(), Some("name"));
    assert_eq!(got[0].keep, [] as [i64; 0]);
}

/// The table name of ADR 0048: `name_key` and `substitute_key` come from the target table, for a single reference and
/// for a member list of plain values; a reference whose table declares no name has neither key.
#[test]
fn the_table_name_gives_the_keys_of_the_name_and_the_substitute() {
    let spec = rigpack_spec::embed_spec!(
        "../../../packs/toypacket/spec",
        [
            "fields.json",
            "enums.json",
            "undecoded.json",
            "check.json",
            "version.json",
            "protocol.json"
        ]
    )
    .expect("the toypacket spec is valid");
    let keys = |field: &str, path: &str| {
        let f = spec.field(field).unwrap();
        let got = super::reference_infos(&spec, f, path).expect("references");
        (got[0].name_key.clone(), got[0].substitute_key.clone())
    };
    let some = |a: &str, b: &str| (Some(a.to_owned()), Some(b.to_owned()));
    assert_eq!(
        keys("tp.list.priority", "lists.*.priority"),
        some("name", "freq_khz")
    );
    assert_eq!(
        keys("tp.list.members", "lists.*.members"),
        some("name", "freq_khz")
    );
    // the group declares a name and no substitute
    assert_eq!(
        keys("tp.member.group", "members.*.group"),
        (Some("name".to_owned()), None)
    );
    // marks and spots declare nothing
    assert_eq!(keys("tp.team.lead", "teams.*.lead"), (None, None));
    assert_eq!(keys("tp.team.members", "teams.*.members"), (None, None));
}

/// The rows of `tagged_settings`, a reference of the level to the rows that a delete clears (level 4 with the base 1 names row 3),
/// and the dependency rules `rules`: the made-up chain level -> mode -> name and, optionally, a lock on the mode.
fn clearing_level(rules: Value) -> (Kit, Parsed) {
    let (kit, p) = tagged_settings(|f| {
        f["references"] = json!([{"key": "r.lv", "field": "mini.settings.level", "path": "settings.level",
            "table": "t.rows", "base": 1, "none": [9], "on_delete": "clear", "evidence": "E",
            "source": ["capture"]}]);
        f["dependencies"] = rules;
    });
    named_row_three(kit, p)
}

/// The same file with the level 4: with the base 1 it names row 3.
fn named_row_three(kit: Kit, p: Parsed) -> (Kit, Parsed) {
    let set = settings_set(&kit, &p, "level", &json!(4)).unwrap();
    let p = kit.parse(&set.outcome.bytes.expect("bytes")).unwrap();
    (kit, p)
}

fn level_rules(extra: Option<Value>) -> Value {
    let mut rules = vec![
        json!({"key": "r.d_level", "record": "mini.settings", "field": "mini.settings.level",
            "effects": [{"target": "mini.settings.mode", "set": "b", "when": {"op": "eq", "value": 9}}],
            "evidence": "E", "source": ["capture"]}),
        json!({"key": "r.d_mode", "record": "mini.settings", "field": "mini.settings.mode",
            "effects": [{"target": "mini.settings.name", "set": "zz", "when": {"op": "eq", "value": "b"}}],
            "evidence": "E", "source": ["capture"]}),
    ];
    rules.extend(extra);
    Value::Array(rules)
}

/// A delete that clears a reference fires the referrer's effects, and only the first of a chain (F41).
#[test]
fn a_delete_that_clears_a_reference_fires_the_referrers_effects_without_cascade() {
    let (kit, p) = clearing_level(level_rules(None));
    let done = channels_delete(&kit, &p, "t.rows", &[3]).unwrap();
    assert!(done.outcome.applied, "{:?}", done.outcome.findings);
    let doc = done.outcome.document.expect("a document");
    assert_eq!(doc["settings"]["level"], json!(9));
    assert_eq!(doc["settings"]["mode"], json!("b"));
    assert_eq!(doc["settings"]["name"], json!("xy"), "no cascade");
    let got = serde_json::to_value(&done.effects).unwrap();
    assert_eq!(
        got,
        json!([{"target": "mode", "action": "set", "old": "a", "new": "b", "cause": "level"}])
    );
    // the built bytes carry the effect
    let again = kit.parse(&done.outcome.bytes.expect("bytes")).unwrap();
    let back = again.export(ExportOptions::default()).unwrap();
    assert_eq!(back["settings"]["mode"], json!("b"));
}

/// A delete that clears nothing, or that is refused, fires no effect.
#[test]
fn a_delete_that_clears_no_reference_fires_no_effect() {
    let (kit, p) = clearing_level(level_rules(None));
    let before = p.export(ExportOptions::default()).unwrap();
    // row 0 is not the row that the level names: the level is renumbered, not cleared
    let done = channels_delete(&kit, &p, "t.rows", &[0]).unwrap();
    assert!(done.outcome.applied && done.effects.is_empty());
    let doc = done.outcome.document.expect("a document");
    assert_eq!(doc["settings"]["level"], json!(3));
    assert_eq!(doc["settings"]["mode"], before["settings"]["mode"]);
    // a refused delete: the reference refuses instead of clearing
    let (rk, rp) = tagged_settings(|f| {
        f["references"] = json!([{"key": "r.lv", "field": "mini.settings.level",
            "path": "settings.level", "table": "t.rows", "base": 1, "none": [9], "on_delete": "refuse",
            "evidence": "E", "source": ["capture"]}]);
        f["dependencies"] = level_rules(None);
    });
    let (rk, rp) = named_row_three(rk, rp);
    let refused = channels_delete(&rk, &rp, "t.rows", &[3]).unwrap();
    assert!(!refused.outcome.applied && refused.outcome.document.is_none());
    assert!(refused.effects.is_empty());
}

/// A companion that a lock forbids to change refuses the delete (F41).
#[test]
fn a_locked_companion_refuses_the_delete_that_would_change_it() {
    let lock = |value: i64| {
        level_rules(Some(json!({"key": "r.l_mode", "record": "mini.settings",
            "field": "mini.settings.mode",
            "condition": {"field": "mini.settings.level", "op": "eq", "value": value},
            "evidence": "E", "source": ["capture"]})))
    };
    // the mode is editable only while the level is 5: the cleared level 9 locks it
    let (kit, p) = clearing_level(lock(5));
    let refused = channels_delete(&kit, &p, "t.rows", &[3]).unwrap();
    assert!(!refused.outcome.applied && refused.outcome.document.is_none());
    assert!(refused.effects.is_empty() && refused.removed == 0);
    assert_eq!(refused.outcome.findings.len(), 1);
    assert_eq!(refused.outcome.findings[0].code, codes::FIELD_NOT_EDITABLE);
    assert!(refused.outcome.findings[0].message.contains("mode"));
    // the lock condition is met by the cleared level: the delete goes through
    let (kit, p) = clearing_level(lock(9));
    let done = channels_delete(&kit, &p, "t.rows", &[3]).unwrap();
    assert!(done.outcome.applied);
    assert_eq!(done.effects.len(), 1);
}

/// A list referrer with `on_delete: gap` fires its record's effects when one element of the list is cleared, and only
/// then (F41, R6): a list that keeps its live elements, or that changed its length, clears nothing.
#[test]
fn a_cleared_list_element_fires_the_referrers_effects() {
    use crate::edit::Locator;
    use crate::testkit::mini;
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let mark = json!({"evidence": "E", "source": ["capture"]});
    let marked = |mut v: Value| {
        for (k, x) in mark.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    f["records"]
        .as_array_mut()
        .unwrap()
        .push(marked(json!({"key": "mini.fixed", "name": "R", "size": 4})));
    f["fields"].as_array_mut().unwrap().extend([
        marked(
            json!({"key": "mini.fixed.slots", "record": "mini.fixed", "offset": 0, "size": 3,
            "type": "u8", "kind": "decoded", "doc_key": "slots", "count": 3}),
        ),
        marked(
            json!({"key": "mini.fixed.flag", "record": "mini.fixed", "offset": 3, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "flag", "default": 0}),
        ),
    ]);
    f["tables"] = json!([marked(
        json!({"key": "t.items", "path": "items", "record": "mini.row", "identity": "position"})
    )]);
    f["references"] = json!([marked(
        json!({"key": "r.slots", "field": "mini.fixed.slots",
        "path": "fixed.slots", "table": "t.items", "base": 1, "none": [0], "on_delete": "gap"})
    )]);
    f["dependencies"] = json!([marked(json!({"key": "d.slots", "record": "mini.fixed",
        "field": "mini.fixed.slots", "effects": [{"target": "mini.fixed.flag", "set": 7}]}))]);
    let spec = mini::spec(files).expect("the dictionary loads");
    let t = spec.tables.iter().find(|t| t.key == "t.items").unwrap();
    let loc = Locator::new(spec, &[]);
    let doc = |slots: Value| json!({"items": [{}, {}, {}], "fixed": {"slots": slots, "flag": 0}});
    let run = |before: Value, after: Value| {
        let mut after = doc(after);
        let r = super::clearing_effects(spec, &loc, t, &doc(before), &mut after, &[1]);
        (r, after)
    };
    // the element that named the deleted entry is now the `none` value, the others only shift
    let (done, after) = run(json!([1, 2, 3]), json!([1, 0, 2]));
    let done = done.expect("no lock");
    assert_eq!(done.len(), 1, "{done:?}");
    assert_eq!(done[0].target, "flag");
    assert_eq!(after["fixed"]["flag"], json!(7));
    // an element that was `none` before and stays so is not cleared
    let (done, after) = run(json!([1, 0, 3]), json!([1, 0, 2]));
    assert!(done.expect("no lock").is_empty());
    assert_eq!(after["fixed"]["flag"], json!(0));
    // nothing became `none`
    let (done, _) = run(json!([1, 3, 3]), json!([1, 2, 2]));
    assert!(done.expect("no lock").is_empty());
}

// ---------------------------------------------------------------------------- a value that means not set (ADR 0052)

#[test]
fn an_edit_accepts_exactly_the_unset_value_besides_the_range() {
    let files = |unset: bool| {
        mini::edit(mini::files(), "fields.json", move |f| {
            f["schema_version"] = json!("1.4.0");
            f["fields"][2]["range"] = json!({"min": 1, "max": 9});
            if unset {
                f["fields"][2]["unset_value"] = json!(0);
            }
        })
    };
    let spec = mini::spec(files(true)).unwrap();
    let f = spec.field("mini.header.level").unwrap();
    for ok in [json!(0), json!(1), json!(9), json!([0, 5, 9])] {
        check_value(spec, f, "level", &ok).unwrap();
    }
    let outside = request_error(check_value(spec, f, "level", &json!(10)));
    assert_eq!(outside, "level: outside the range 1 to 9");
    assert_eq!(
        request_error(check_value(spec, f, "level", &json!([0, 5, 10]))),
        outside,
        "each element of a counted field"
    );
    assert!(check_value(spec, f, "level", &json!(-1)).is_err());
    // without an unset value the 0 is refused with the same message as 10
    let plain = mini::spec(files(false)).unwrap();
    let f = plain.field("mini.header.level").unwrap();
    assert_eq!(
        request_error(check_value(plain, f, "level", &json!(0))),
        outside
    );
}

/// The mini rows with the header as the document root (`mini.root`): the doc_key of each of its fields is
/// `prefix` and its name, and `change` edits the files.
fn rooted(prefix: &str, change: impl FnOnce(&mut Value)) -> (Kit, Parsed) {
    let mut files = mini::files();
    files.retain(|(name, _)| *name != "conversion.json");
    let fields = files[0].1.to_string().replace("mini.header", "mini.root");
    files[0].1 = serde_json::from_str(&fields).unwrap();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    for field in f["fields"].as_array_mut().unwrap() {
        if field["record"] == "mini.root" {
            let key = field["doc_key"].as_str().unwrap().to_owned();
            field["doc_key"] = json!(format!("{prefix}{key}"));
        }
    }
    change(f);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let rows = [(0, 0, b'p'), (1, 1, b'q'), (2, 0, b'r'), (3, 2, b's')];
    let parsed = kit
        .parse(&mini::image("M1", rows, [0x5A; 4]))
        .expect("parses");
    (kit, parsed)
}

fn level_reference(path: &str) -> Value {
    json!([{"key": "r.a", "field": "mini.root.level", "path": path, "table": "t.rows", "base": 0,
        "none": [9], "on_delete": "refuse", "evidence": "E", "source": ["capture"]}])
}

/// A doc_key `settings.<path>` and a doc_key `<path>` name the same setting (ADR 0057).
#[test]
fn a_prefixed_doc_key_names_the_setting_by_its_path_below_settings() {
    let names = |kit: &Kit, p: &Parsed| -> Vec<String> {
        settings_get(kit, p, None)
            .unwrap()
            .settings
            .iter()
            .map(|s| s.field.key.clone())
            .collect()
    };
    let (kit, p) = rooted("settings.", |_| {});
    let (bare_kit, bare) = tagged_settings(|_| {});
    assert_eq!(names(&kit, &p).len(), 6);
    assert_eq!(names(&kit, &p), names(&bare_kit, &bare));
    let one = settings_get(&kit, &p, Some("level")).unwrap();
    assert_eq!(one.settings[0].value, json!(5));
    let set = settings_set(&kit, &p, "level", &json!(7)).unwrap();
    let want = settings_set(&bare_kit, &bare, "level", &json!(7)).unwrap();
    assert!(set.outcome.applied);
    assert_eq!(set.outcome.bytes, want.outcome.bytes);
    // the spelling with the prefix names nothing
    assert!(request_error(settings_set(&kit, &p, "settings.level", &json!(7))).contains("unknown"));
}

/// A setting in a group has the name `<group>.<name>`, and its rules apply (references, read-only).
#[test]
fn a_grouped_setting_is_found_by_its_path_and_its_rules_apply() {
    let (kit, p) = rooted("settings.audio.", |f| {
        f["references"] = level_reference("settings.audio.level");
        // a derived copy of the level: read-only
        let mut extra = json!({"key": "mini.root.extra", "record": "mini.root", "offset": 9, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "settings.audio.extra", "default": 0,
            "evidence": "E", "source": ["capture"]});
        extra["range"] = json!({"min": 0, "max": 9});
        f["fields"].as_array_mut().unwrap().push(extra);
        f["derived"] = json!([{"key": "d.extra", "kind": "copy", "field": "mini.root.extra",
            "target": "settings.audio.extra", "from": "settings.audio.level",
            "evidence": "E", "source": ["capture"]}]);
    });
    let all = settings_get(&kit, &p, None).unwrap();
    let level = all
        .settings
        .iter()
        .find(|s| s.field.key == "audio.level")
        .expect("the grouped setting is listed");
    assert_eq!(level.value, json!(5));
    let refs = level.field.references.as_ref().expect("references");
    assert_eq!(refs[0].list, "t.rows");
    assert!(
        settings_set(&kit, &p, "audio.level", &json!(3))
            .unwrap()
            .outcome
            .applied
    );
    // row 4 is not live: the finding path has the prefix once
    let refused = settings_set(&kit, &p, "audio.level", &json!(4))
        .unwrap()
        .outcome;
    assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
    assert_eq!(
        refused.findings[0].path.as_deref(),
        Some("settings.audio.level")
    );
    let e = request_error(settings_set(&kit, &p, "audio.extra", &json!(1)));
    assert!(e.contains("read-only"), "{e}");
    // the bare name of a grouped setting is no setting
    assert!(request_error(settings_set(&kit, &p, "level", &json!(3))).contains("unknown"));
}

// ----------------------------------------------- a prefixed doc_key follows the rules of the bare one (ADR 0057)

/// The settings of `rooted("settings.", ..)` and of `tagged_settings(..)` with the same `change` of the files, whose
/// record names are `record`: the prefixed spelling and the bare spelling of one spec.
fn both_spellings(change: impl Fn(&mut Value, &str)) -> [(Kit, Parsed); 2] {
    let prefixed = rooted("settings.", |f| change(f, "mini.root"));
    let bare = tagged_settings(|f| change(f, "mini.settings"));
    [prefixed, bare]
}

#[test]
fn a_tag_with_a_prefixed_doc_key_is_found_in_the_settings_section() {
    let [(pk, pp), (bk, bp)] = both_spellings(|f, rec| {
        f["references"] = two_tags(
            &format!("{rec}.level"),
            "settings.level",
            &format!("{rec}.mode"),
        );
    });
    for (kit, p) in [(&pk, &pp), (&bk, &bp)] {
        // the stored tag is a: rows 0 to 3
        assert!(
            settings_set(kit, p, "level", &json!(3))
                .unwrap()
                .outcome
                .applied
        );
        let refused = settings_set(kit, p, "level", &json!(4)).unwrap().outcome;
        assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
        assert_eq!(refused.findings[0].rule, "r.a");
        assert!(refused.bytes.is_none());
        // a change of the tag alone needs its target
        let e = request_error(settings_set(kit, p, "mode", &json!("b")));
        assert!(e.contains("mode") && e.contains("level"), "{e}");
    }
    // a tag field is named by its setting name: the same reference infos and the same refusal text for both spellings
    let infos = |kit: &Kit, p: &Parsed| {
        let got = settings_get(kit, p, Some("level")).unwrap();
        let info = got.settings.into_iter().next().expect("the setting level");
        serde_json::to_value(info.field.references).unwrap()
    };
    let (prefixed, bare) = (infos(&pk, &pp), infos(&bk, &bp));
    assert_eq!(prefixed, bare);
    assert!(
        prefixed.to_string().contains(r#""key":"mode""#),
        "{prefixed}"
    );
    assert!(
        !prefixed.to_string().contains("settings.mode"),
        "{prefixed}"
    );
    let refusal = |kit: &Kit, p: &Parsed| request_error(settings_set(kit, p, "mode", &json!("b")));
    assert_eq!(refusal(&pk, &pp), refusal(&bk, &bp));
}

#[test]
fn the_member_records_of_a_prefixed_setting_list_are_checked_like_a_bare_one() {
    let [(pk, pp), (bk, bp)] = both_spellings(|f, rec| {
        let marked = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(marked(json!({"key": "mini.ref", "name": "R", "size": 1})));
        let fields = f["fields"].as_array_mut().unwrap();
        fields.retain(|x| x["key"] != format!("{rec}.pin"));
        let list_key = if rec == "mini.root" {
            "settings.refs"
        } else {
            "refs"
        };
        for v in [
            json!({"key": format!("{rec}.refs"), "record": rec, "offset": 8, "size": 2, "count": 2,
                "type": "record", "element": "mini.ref", "doc_key": list_key}),
            json!({"key": "mini.ref.to", "record": "mini.ref", "offset": 0, "size": 1, "type": "u8",
                "doc_key": "to"}),
        ] {
            let mut v = marked(v);
            v["kind"] = json!("decoded");
            fields.push(v);
        }
        f["references"] = json!([marked(json!({"key": "r.m", "field": "mini.ref.to",
            "path": "settings.refs.*.to", "table": "t.rows", "on_delete": "refuse"}))]);
    });
    // the spec holds the member list once
    for (kit, _) in [(&pk, &pp), (&bk, &bp)] {
        let pack = kit.pack("mini").expect("pack");
        assert_eq!(pack.spec().member_lists().len(), 1);
    }
    for (kit, p) in [(&pk, &pp), (&bk, &bp)] {
        let refused = settings_set(kit, p, "refs", &json!([{"to": 0}, {"to": 77}]))
            .unwrap()
            .outcome;
        assert_eq!(refused.findings[0].code, codes::DANGLING_REFERENCE);
        assert!(refused.bytes.is_none());
        let fine = settings_set(kit, p, "refs", &json!([{"to": 0}, {"to": 3}]))
            .unwrap()
            .outcome;
        assert!(fine.applied, "{:?}", fine.findings);
    }
}

/// The rows of `rooted`, level 4 named: a delete of row 3 clears the level and fires the effects of the rules.
fn clearing_prefixed() -> [(Kit, Parsed); 2] {
    let [a, b] = both_spellings(|f, rec| {
        f["references"] = json!([{"key": "r.lv", "field": format!("{rec}.level"), "path": "settings.level",
            "table": "t.rows", "base": 1, "none": [9], "on_delete": "clear", "evidence": "E",
            "source": ["capture"]}]);
        f["dependencies"] = json!([{"key": "r.d_level", "record": rec, "field": format!("{rec}.level"),
            "effects": [{"target": format!("{rec}.mode"), "set": "b", "when": {"op": "eq", "value": 9}}],
            "evidence": "E", "source": ["capture"]}]);
    });
    [named_row_three(a.0, a.1), named_row_three(b.0, b.1)]
}

#[test]
fn a_delete_that_clears_a_prefixed_setting_fires_its_effects_below_settings() {
    let [(pk, pp), (bk, bp)] = clearing_prefixed();
    let prefixed = channels_delete(&pk, &pp, "t.rows", &[3]).unwrap();
    let bare = channels_delete(&bk, &bp, "t.rows", &[3]).unwrap();
    assert!(prefixed.outcome.applied, "{:?}", prefixed.outcome.findings);
    let doc = prefixed.outcome.document.clone().expect("a document");
    assert_eq!(doc["settings"]["level"], json!(9));
    assert_eq!(doc["settings"]["mode"], json!("b"));
    assert!(doc.get("mode").is_none() && doc.get("level").is_none());
    assert_eq!(
        serde_json::to_value(&prefixed.effects).unwrap(),
        json!([{"target": "mode", "action": "set", "old": "a", "new": "b", "cause": "level"}])
    );
    assert_eq!(
        serde_json::to_value(&prefixed.effects).unwrap(),
        serde_json::to_value(&bare.effects).unwrap()
    );
    assert_eq!(prefixed.outcome.document, bare.outcome.document);
    assert_eq!(prefixed.outcome.bytes, bare.outcome.bytes);
}

/// The rows of `tagged_with` with the doc_keys `settings.freq` and `settings.mode` (`prefix` is `settings.`) or the
/// bare ones: a table record keeps the full doc_key.
fn rows_with_keys(prefix: &str) -> (Kit, Parsed) {
    let mut files = mini::files();
    // the conversion rules name the doc_keys of the rows
    files.retain(|(name, _)| *name != "conversion.json");
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([{"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position",
        "evidence": "E", "source": ["capture"]}]);
    for field in f["fields"].as_array_mut().unwrap() {
        let key = field["key"].as_str().unwrap().to_owned();
        if key == "mini.row.freq" || key == "mini.row.mode" {
            let doc = field["doc_key"].as_str().unwrap().to_owned();
            field["doc_key"] = json!(format!("{prefix}{doc}"));
        }
    }
    f["dependencies"] = json!([
        {"key": "d.freq", "record": "mini.row", "field": "mini.row.freq",
            "condition": {"field": "mini.row.mode", "op": "eq", "value": "a"},
            "evidence": "E", "source": ["capture"]},
        {"key": "d.tag", "record": "mini.row", "field": "mini.row.tag",
            "effects": [{"target": "mini.row.freq", "set": 3000, "when": {"op": "eq", "value": "d"}}],
            "evidence": "E", "source": ["capture"]}
    ]);
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let rows = [(0, 0, b'p'), (1, 1, b'q'), (2, 0, b'r'), (3, 2, b's')];
    let parsed = kit
        .parse(&mini::image("M1", rows, [0x5A; 4]))
        .expect("parses");
    (kit, parsed)
}

#[test]
fn a_table_row_with_prefixed_doc_keys_behaves_as_with_bare_ones() {
    let (pk, pp) = rows_with_keys("settings.");
    let (bk, bp) = rows_with_keys("");
    let prefixed = |v: Value| json!({ "settings.freq": v });
    // row 1 has the mode b: its freq is locked
    let locked = channels_set(&pk, &pp, "t.rows", 1, &prefixed(json!(9))).unwrap();
    let want = channels_set(&bk, &bp, "t.rows", 1, &json!({"freq": 9})).unwrap();
    assert!(!locked.outcome.applied);
    assert_eq!(locked.outcome.findings[0].code, codes::FIELD_NOT_EDITABLE);
    assert_eq!(want.outcome.findings[0].code, codes::FIELD_NOT_EDITABLE);
    // row 0 has the mode a: the declared effect of the tag fires on the row field
    let fired = channels_set(&pk, &pp, "t.rows", 0, &json!({"tag": "d"})).unwrap();
    let want = channels_set(&bk, &bp, "t.rows", 0, &json!({"tag": "d"})).unwrap();
    assert!(fired.outcome.applied, "{:?}", fired.outcome.findings);
    assert_eq!(fired.effects.len(), 1);
    assert_eq!(fired.effects[0].target, "settings.freq");
    assert_eq!(want.effects[0].target, "freq");
    assert_eq!(fired.outcome.bytes, want.outcome.bytes);
    let got = channels_get(&pk, &pp, "t.rows").unwrap();
    let slots = |g: &ChannelsGet| g.locked.iter().map(|l| l.slot).collect::<Vec<_>>();
    assert_eq!(slots(&got), [1, 3]);
    assert_eq!(slots(&channels_get(&bk, &bp, "t.rows").unwrap()), [1, 3]);
}

/// The mini dictionary with a settings record: the tag field `mini.cfg.mode` has the doc_key `mode_key`, and the
/// setting `to` names a row of `t.items` under the tag value 0.
fn tagged_setting_spec(mode_key: &str) -> &'static rigpack_spec::Spec {
    let mut files = mini::files();
    files.retain(|(name, _)| *name != "conversion.json");
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let marked = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    f["records"]
        .as_array_mut()
        .unwrap()
        .push(marked(json!({"key": "mini.cfg", "name": "R", "size": 2})));
    f["fields"].as_array_mut().unwrap().extend([
        marked(json!({"key": "mini.cfg.mode", "record": "mini.cfg", "offset": 0, "size": 1, "type": "u8",
            "kind": "decoded", "doc_key": mode_key})),
        marked(json!({"key": "mini.cfg.to", "record": "mini.cfg", "offset": 1, "size": 1, "type": "u8",
            "kind": "decoded", "doc_key": "settings.to"})),
    ]);
    f["tables"] = json!([marked(
        json!({"key": "t.items", "path": "items", "record": "mini.row", "identity": "position"})
    )]);
    f["references"] = json!([marked(
        json!({"key": "r.to", "field": "mini.cfg.to", "path": "settings.to",
        "table": "t.items", "base": 1, "none": [0], "on_delete": "refuse",
        "tag": {"field": "mini.cfg.mode", "value": 0}})
    )]);
    mini::spec(files).expect("the dictionary loads")
}

/// A tag field is named by its setting name: `settings.mode` and `mode` give the same reference infos and the same
/// refusal of a change of the tag alone (SPEC R21.7).
#[test]
fn a_tag_field_is_named_by_its_setting_name() {
    let mut seen = Vec::new();
    for key in ["settings.mode", "mode"] {
        let s = tagged_setting_spec(key);
        let to = s.field("mini.cfg.to").unwrap();
        let infos = reference_infos(s, to, "settings.to").expect("the setting has a reference");
        assert_eq!(infos[0].tag.as_ref().unwrap().key, "mode", "{key}");
        let obj = |mode: i64| match json!({"mode": mode, "to": 1}) {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        let given = match json!({"mode": 1}) {
            Value::Object(m) => m,
            _ => unreachable!(),
        };
        let refusal = request_error(tag_needs_target(s, "settings", &obj(0), &obj(1), &given));
        assert!(
            refusal.contains("mode") && refusal.contains("to"),
            "{key}: {refusal}"
        );
        seen.push((serde_json::to_value(&infos).unwrap(), refusal));
    }
    assert_eq!(seen[0], seen[1]);
}

// ------------------------------------------------------------------------------ inline sub-records (kit finding K20)

/// The mini pack with rows of two u16/u8 parts: `freq`, then an inline sub-record at byte 2 that holds the field `a` and,
/// one level deeper, an inline sub-record with the field `deep.b` (a dotted key). `b_default` is the default of
/// `deep.b`. The rows are a position list; the image holds two entries.
fn inline_list(b_default: Option<i64>) -> (Kit, Parsed) {
    let files = mini::edit(mini::files(), "fields.json", |f| {
        f["records"].as_array_mut().unwrap().extend([
            json!({"key": "mini.sub1", "name": "S1", "size": 2, "evidence": "E", "source": ["capture"]}),
            json!({"key": "mini.sub2", "name": "S2", "size": 1, "evidence": "E", "source": ["capture"]}),
        ]);
        let fields = f["fields"].as_array_mut().unwrap();
        fields.retain(|x| x["record"] != "mini.row" || x["key"] == "mini.row.freq");
        let mut b = json!({"key": "mini.sub2.b", "record": "mini.sub2", "offset": 0, "size": 1, "type": "u8",
            "kind": "decoded", "doc_key": "deep.b", "evidence": "E", "source": ["capture"]});
        if let Some(d) = b_default {
            b["default"] = json!(d);
        }
        fields.extend([
            json!({"key": "mini.row.s1", "record": "mini.row", "offset": 2, "size": 2, "type": "record",
                "element": "mini.sub1", "kind": "decoded", "evidence": "E", "source": ["capture"]}),
            json!({"key": "mini.sub1.a", "record": "mini.sub1", "offset": 0, "size": 1, "type": "u8",
                "kind": "decoded", "doc_key": "a", "default": 4, "evidence": "E", "source": ["capture"]}),
            json!({"key": "mini.sub1.s2", "record": "mini.sub1", "offset": 1, "size": 1, "type": "record",
                "element": "mini.sub2", "kind": "decoded", "evidence": "E", "source": ["capture"]}),
            b,
        ]);
        f["tables"] = json!([{"key": "mini.rows", "path": "rows", "record": "mini.row", "identity": "position",
            "doc": "Rows.", "evidence": "E", "source": ["capture"]}]);
    });
    let files = mini::edit(files, "conversion.json", |c| c["rules"] = json!([]));
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    // two entries: a 1 and deep.b 2, then a 3 and deep.b 5 (the last byte is never 0xFF)
    let img = mini::image(
        "M1",
        [(10, 1, 2), (11, 3, 5), (0, 0, 0xFF), (0, 0, 0xFF)],
        [0; 4],
    );
    let parsed = kit.parse(&img).unwrap();
    (kit, parsed)
}

fn row(kit: &Kit, o: &Outcome, i: usize) -> Value {
    let p = kit.parse(o.bytes.as_ref().expect("bytes")).unwrap();
    lossless(&p)["rows"][i].clone()
}

#[test]
fn an_add_fills_the_defaults_of_inline_sub_records_at_any_depth() {
    let (kit, p) = inline_list(Some(6));
    let shown = lossless(&p);
    assert_eq!(shown["rows"][1]["a"], 3, "{shown}");
    assert_eq!(shown["rows"][1]["deep"]["b"], 5, "{shown}");
    let r = channels_add(&kit, &p, "mini.rows", &json!({"freq": 77}), None).unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    let new = row(&kit, &r.outcome, 2);
    assert_eq!(new["freq"], 77);
    assert_eq!(new["a"], 4);
    assert_eq!(new["deep"]["b"], 6);
    for k in ["freq", "a", "deep.b"] {
        assert!(r.changed.iter().any(|c| c == k), "{k}: {:?}", r.changed);
    }
}

#[test]
fn an_add_without_a_default_of_a_sub_record_field_needs_a_value() {
    let (kit, p) = inline_list(None);
    let m = request_error(channels_add(
        &kit,
        &p,
        "mini.rows",
        &json!({"freq": 77}),
        None,
    ));
    assert_eq!(m, "deep.b: the entry needs a value");
}

#[test]
fn a_duplicate_copies_the_values_of_inline_sub_records() {
    let (kit, p) = inline_list(Some(6));
    let r = channels_duplicate(&kit, &p, "mini.rows", 1, None).unwrap();
    assert!(r.outcome.applied, "{:?}", r.outcome.findings);
    let copy = row(&kit, &r.outcome, 2);
    assert_eq!(copy["a"], 3);
    assert_eq!(copy["deep"]["b"], 5);
}
