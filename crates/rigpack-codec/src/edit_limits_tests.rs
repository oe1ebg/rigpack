//! Unit tests of the capacity and member minimum rules on the engine (data-free): a list of items, lists with a
//! counted member list and with member records, and one fixed array of slots.

use serde_json::{json, Value};

use rigpack_spec::Spec;

use super::Change;
use crate::check::codes;
use crate::edit::{Edit, Engine, Locator};
use crate::testkit::mini;

/// The mini dictionary with the tables and member lists; `slots` is the minimum of the fixed array.
fn spec(slots: Value) -> &'static Spec {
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
    let field = |key: &str, record: &str, offset: usize, size: usize, extra: Value| {
        let mut v = json!({"key": key, "record": record, "offset": offset, "size": size, "type": "u8",
            "kind": "decoded"});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        marked(v)
    };
    for (key, size) in [("mini.list", 9), ("mini.fixed", 3), ("mini.member", 2)] {
        let record = marked(json!({"key": key, "name": "R", "size": size}));
        f["records"].as_array_mut().unwrap().push(record);
    }
    let fallback =
        |target: i64| json!({"count": 1, "below": "fallback", "fallback": {"target": target}});
    let fields = [
        field("mini.list.n", "mini.list", 0, 1, json!({})),
        field("mini.list.pn", "mini.list", 8, 1, json!({})),
        field(
            "mini.list.members",
            "mini.list",
            1,
            3,
            json!({"doc_key": "members", "count": 3, "count_from": "mini.list.n", "min_members": fallback(1)}),
        ),
        field(
            "mini.list.pairs",
            "mini.list",
            4,
            4,
            json!({"type": "record", "element": "mini.member", "doc_key": "pairs", "count": 2,
                "count_from": "mini.list.pn",
                "min_members": fallback(2)}),
        ),
        field(
            "mini.fixed.slots",
            "mini.fixed",
            0,
            3,
            json!({"doc_key": "slots", "count": 3, "min_members": slots}),
        ),
        field(
            "mini.member.to",
            "mini.member",
            0,
            1,
            json!({"doc_key": "to"}),
        ),
        field(
            "mini.member.w",
            "mini.member",
            1,
            1,
            json!({"doc_key": "w", "default": 9}),
        ),
    ];
    f["fields"].as_array_mut().unwrap().extend(fields);
    f["tables"] = json!([
        marked(
            json!({"key": "t.items", "path": "items", "record": "mini.row", "identity": "position"})
        ),
        marked(
            json!({"key": "t.lists", "path": "lists", "record": "mini.list", "identity": "position"})
        ),
    ]);
    let reference = |key: &str, field: &str, path: &str, on_delete: &str| {
        marked(
            json!({"key": key, "field": field, "path": path, "table": "t.items", "base": 1,
            "none": [0], "on_delete": on_delete}),
        )
    };
    f["references"] = json!([
        reference("r.members", "mini.list.members", "lists.*.members", "drop"),
        reference("r.pairs", "mini.member.to", "lists.*.pairs.*.to", "clear"),
        reference("r.slots", "mini.fixed.slots", "fixed.slots", "gap"),
    ]);
    mini::spec(files).expect("the dictionary loads")
}

fn refusing(count: usize) -> Value {
    json!({"count": count, "below": "refuse"})
}

fn falling_back(target: i64) -> Value {
    json!({"count": 1, "below": "fallback", "fallback": {"target": target}})
}

fn doc(members: Value, pairs: Value, slots: Value) -> Value {
    json!({"items": [{}, {}, {}], "lists": [{"members": members, "pairs": pairs}], "fixed": {"slots": slots}})
}

fn one() -> Value {
    json!([{"to": 1, "w": 0}])
}

/// The document after the delete of item `index`, and the findings as (code, rule, path).
fn delete(spec: &'static Spec, doc: Value, index: usize) -> (Value, Vec<(String, String, String)>) {
    let edit = Edit::Delete {
        table: "t.items".into(),
        index,
    };
    apply(spec, doc, &edit)
}

fn apply(spec: &'static Spec, doc: Value, edit: &Edit) -> (Value, Vec<(String, String, String)>) {
    let loc = Locator::new(spec, &[]);
    let mut e = Engine::new(spec, doc, &loc);
    e.apply(edit).unwrap();
    let found = found(&e);
    (e.doc, found)
}

fn found(e: &Engine) -> Vec<(String, String, String)> {
    e.findings
        .iter()
        .map(|f| {
            (
                f.code.to_string(),
                f.rule.to_string(),
                f.path.clone().unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn an_add_at_the_capacity_and_a_list_over_its_count_are_refused() {
    let s = spec(refusing(1));
    let loc = Locator::new(s, &[]);
    let add = |members: Value| Edit::Add {
        table: "t.lists".into(),
        at: None,
        entry: json!({"members": members, "pairs": one()}),
    };
    let base = doc(json!([1]), one(), json!([1, 0, 0]));
    for (capacity, members, want) in [
        (1, json!([1]), Some("table-full")),
        (2, json!([1]), None),
        (2, json!([1, 2, 3, 1]), Some("table-full")),
        (2, json!([1, 2, 3]), None),
    ] {
        let mut e = Engine::new(s, base.clone(), &loc);
        e.capacity.insert("t.lists".into(), capacity);
        e.apply(&add(members)).unwrap();
        assert_eq!(e.findings.first().map(|f| f.code.as_ref()), want);
    }
    let (_, found) = apply(s, base, &add(json!([1, 2, 3, 1])));
    assert_eq!(
        found,
        [(
            codes::TABLE_FULL.to_owned(),
            "mini.list.members".to_owned(),
            "lists.1.members".to_owned()
        )]
    );
}

#[test]
fn a_delete_sets_the_fallback_member_renumbered() {
    let s = spec(falling_back(2));
    let (d, f) = delete(s, doc(json!([2]), one(), json!([0, 1, 0])), 0);
    assert!(f.is_empty(), "{f:?}");
    assert_eq!(d["lists"][0]["members"], json!([1]));
    // the target behind the deleted item is one lower, at the first element of the fixed array
    assert_eq!(d["fixed"]["slots"], json!([1, 0, 0]));
    // the pair that named the deleted item is cleared, then the fallback goes to the end with its defaults
    assert_eq!(
        d["lists"][0]["pairs"],
        json!([{"to": 0, "w": 0}, {"to": 1, "w": 9}])
    );
}

#[test]
fn a_fallback_that_cannot_be_set_refuses_the_delete() {
    let s = spec(falling_back(2));
    // the fallback target of the slots is the deleted item
    let (_, f) = delete(s, doc(json!([1]), one(), json!([0, 2, 0])), 1);
    assert_eq!(f[0].0, codes::MIN_MEMBERS);
    assert_eq!(f[0].2, "fixed.slots");
    // the fallback target names no item: a new entry without members in an empty list of items
    let mut none = doc(json!([1]), one(), json!([1, 0, 0]));
    none["items"] = json!([]);
    let add = Edit::Add {
        table: "t.lists".into(),
        at: None,
        entry: json!({"members": [], "pairs": one()}),
    };
    let (_, f) = apply(s, none, &add);
    assert!(f.iter().any(|f| f.2 == "lists.1.members"), "{f:?}");
    // no free element for the fallback member
    let full = json!([{"to": 1, "w": 0}, {"to": 0, "w": 0}]);
    let (_, f) = delete(s, doc(json!([2]), full, json!([2, 0, 0])), 0);
    assert_eq!(
        f,
        [(
            codes::MIN_MEMBERS.to_owned(),
            "mini.list.pairs".to_owned(),
            "lists.0.pairs".to_owned()
        )]
    );
}

#[test]
fn a_list_that_is_already_empty_stays_as_it_is() {
    let s = spec(falling_back(1));
    let empty = doc(json!([]), json!([{"to": 0, "w": 3}]), json!([0, 0, 0]));
    let (d, f) = delete(s, empty, 2);
    assert!(f.is_empty(), "{f:?}");
    assert_eq!(d["lists"][0]["members"], json!([]));
    assert_eq!(d["lists"][0]["pairs"], json!([{"to": 0, "w": 3}]));
    assert_eq!(d["fixed"]["slots"], json!([0, 0, 0]));
}

#[test]
fn a_change_of_a_list_fits_its_tail_and_applies_the_minimum() {
    let s = spec(refusing(2));
    let loc = Locator::new(s, &[]);
    let change = |before: &Value, after: Value| {
        let mut e = Engine::new(s, after, &loc);
        e.member_rules(&Change::Since {
            before,
            deleted: None,
        });
        let found = found(&e);
        (e.doc, found)
    };
    let mut before = doc(json!([1, 2]), one(), json!([1, 0, 0]));
    before["lists"][0]["members_tail_hex"] = json!("05");
    let mut after = before.clone();
    after["lists"][0]["members"] = json!([]);
    let (d, f) = change(&before, after);
    assert!(f.is_empty(), "{f:?}");
    assert_eq!(d["lists"][0]["members"], json!([1]));
    assert_eq!(d["lists"][0]["members_tail_hex"], json!("0005"));
    let mut after = before.clone();
    after["lists"][0]["members"] = json!([1, 2, 3]);
    let (d, _) = change(&before, after);
    assert!(d["lists"][0].get("members_tail_hex").is_none());
    // below the minimum already: the same number or more does not block, fewer does
    for (slots, refused) in [
        (json!([2, 0, 0]), false),
        (json!([1, 2, 0]), false),
        (json!([0, 0, 0]), true),
    ] {
        let mut after = before.clone();
        after["fixed"]["slots"] = slots;
        let (_, f) = change(&before, after);
        assert_eq!(!f.is_empty(), refused, "{f:?}");
    }
}

fn marked(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

/// Two layouts that hold the same list of members with different counts: `main` 2 and `wide` 3. The table record is
/// inline in the record of each layout.
fn two_layouts() -> &'static Spec {
    let mut files = mini::files();
    files.retain(|(name, _)| *name != "conversion.json");
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["formats"][0]["layouts"]
        .as_array_mut()
        .unwrap()
        .push(json!({"name": "wide", "size": 30, "models": ["M1"]}));
    let regions = f["regions"].as_array_mut().unwrap();
    for r in regions.iter_mut() {
        r["layouts"] = json!(["main", "wide"]);
    }
    let tail = regions.pop().unwrap();
    for (key, layout, record) in [
        ("mini_image.narrow", "main", "mini.narrow"),
        ("mini_image.broad", "wide", "mini.broad"),
    ] {
        let mut r = tail.clone();
        r["key"] = json!(key);
        r["layouts"] = json!([layout]);
        r["kind"] = json!("decoded");
        r["record"] = json!(record);
        r.as_object_mut().unwrap().remove("fill");
        regions.push(r);
    }
    for (key, size) in [
        ("mini.base", 1),
        ("mini.narrow", 4),
        ("mini.broad", 4),
        ("mini.member", 1),
    ] {
        let record = marked(json!({"key": key, "name": "R", "size": size}));
        f["records"].as_array_mut().unwrap().push(record);
    }
    let field = |v: Value| {
        let mut v = marked(v);
        v["kind"] = json!("decoded");
        v
    };
    let mut fields = vec![
        field(
            json!({"key": "mini.base.id", "record": "mini.base", "offset": 0, "size": 1, "type": "u8",
            "doc_key": "id"}),
        ),
        field(
            json!({"key": "mini.member.to", "record": "mini.member", "offset": 0, "size": 1, "type": "u8",
            "doc_key": "to"}),
        ),
    ];
    for (record, count) in [("mini.narrow", 2), ("mini.broad", 3)] {
        fields.push(field(
            json!({"key": format!("{record}.base"), "record": record, "offset": 0, "size": 1,
            "type": "record", "element": "mini.base"}),
        ));
        fields.push(field(
            json!({"key": format!("{record}.members"), "record": record, "offset": 1,
            "size": count, "count": count, "type": "record", "element": "mini.member",
            "doc_key": "members"}),
        ));
    }
    f["fields"].as_array_mut().unwrap().extend(fields);
    f["tables"] = json!([
        marked(
            json!({"key": "t.items", "path": "items", "record": "mini.row", "identity": "position"})
        ),
        marked(
            json!({"key": "t.lists", "path": "lists", "record": "mini.base", "identity": "position"})
        ),
    ]);
    f["references"] = json!([marked(json!({"key": "r.to", "field": "mini.member.to",
        "path": "lists.*.members.*.to", "table": "t.items", "base": 1, "none": [0], "on_delete": "clear"}))]);
    mini::spec(files).expect("the dictionary loads")
}

#[test]
fn a_member_list_of_two_layouts_has_the_count_of_the_layout_of_the_file() {
    let spec = two_layouts();
    let entry = |n: usize| {
        let members: Vec<Value> = (1..=n).map(|i| json!({"to": i})).collect();
        json!({"id": 7, "members": members})
    };
    for (layout, record, members, refused) in [
        ("main", "mini.narrow", 2, false),
        ("main", "mini.narrow", 3, true),
        ("wide", "mini.broad", 3, false),
        ("wide", "mini.broad", 4, true),
    ] {
        let view = crate::dump::View {
            format: "mini_image".into(),
            layout: layout.into(),
            bytes: std::borrow::Cow::Owned(vec![0; 30]),
            base: 0,
            replaces: None,
            note: None,
            derived: false,
            regions: None,
        };
        let loc = Locator::new(spec, &[view]);
        let start = json!({"items": [{}, {}, {}, {}], "lists": []});
        let mut e = Engine::new(spec, start, &loc);
        e.apply(&Edit::Add {
            table: "t.lists".into(),
            at: None,
            entry: entry(members),
        })
        .unwrap();
        let codes_found: Vec<&str> = e.findings.iter().map(|f| f.code.as_str()).collect();
        if refused {
            assert_eq!(codes_found, [codes::TABLE_FULL], "{layout} {members}");
            continue;
        }
        assert!(
            codes_found.is_empty(),
            "{layout} {members}: {codes_found:?}"
        );
        let mut bytes = vec![0; 4];
        let codec = crate::format::walker::Codec::new(spec, crate::field_type::FieldTypes::NONE);
        codec
            .encode_record(
                record,
                &e.doc["lists"][0],
                &mut bytes,
                0,
                crate::format::walker::EncodeOptions::STRICT,
            )
            .unwrap();
        let mut want = vec![7, 1, 2, 3];
        want.truncate(1 + members);
        want.resize(4, 0);
        assert_eq!(bytes, want);
    }
}

/// The rows of the mini image (4) whose record is also held once elsewhere in the file: the capacity of the list of
/// rows is that of its own place.
#[test]
fn a_record_held_in_a_second_place_does_not_shrink_the_list() {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([marked(
        json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"})
    )]);
    let tail = &mut f["regions"][2];
    tail["kind"] = json!("decoded");
    tail["record"] = json!("mini.other");
    tail.as_object_mut().unwrap().remove("fill");
    f["records"]
        .as_array_mut()
        .unwrap()
        .push(marked(json!({"key": "mini.other", "name": "O", "size": 4})));
    f["fields"].as_array_mut().unwrap().push(marked(
        json!({"key": "mini.other.spare", "record": "mini.other", "offset": 0, "size": 4, "count": 1,
            "type": "record", "element": "mini.row", "doc_key": "spare", "kind": "decoded"}),
    ));
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let image = |last: u8| {
        mini::image(
            "M1",
            [(1, 0, b'a'), (2, 0, b'b'), (3, 0, b'c'), (4, 0, last)],
            [0; 4],
        )
    };
    let add = [Edit::Add {
        table: "t.rows".into(),
        at: None,
        entry: json!({"freq": 9, "mode": "a", "tag": "n"}),
    }];
    let parsed = kit.parse(&image(0xFF)).unwrap();
    let done = kit.edit(&parsed, &add).unwrap();
    assert!(
        matches!(done, crate::edit::EditOutcome::Applied(_)),
        "{done:?}"
    );
    let parsed = kit.parse(&image(b'd')).unwrap();
    let crate::edit::EditOutcome::Refused(found) = kit.edit(&parsed, &add).unwrap() else {
        panic!("a full list takes no entry");
    };
    assert_eq!(found[0].code, codes::TABLE_FULL);
}

/// The mini rows (4) with a second region that stores the record of the rows with a count of 1 (a home record): the
/// path of the table selects neither region. `capacity` is declared on the table when it is `Some`.
fn with_home(capacity: Option<usize>) -> crate::pack::Kit {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let mut table = marked(
        json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"}),
    );
    if let Some(c) = capacity {
        table["capacity"] = json!(c);
    }
    f["tables"] = json!([table]);
    let tail = &mut f["regions"][2];
    tail["kind"] = json!("decoded");
    tail["record"] = json!("mini.row");
    tail["count"] = json!(1);
    tail.as_object_mut().unwrap().remove("fill");
    mini::kit(vec![mini::pack("mini", files)])
}

fn rows_image(last: u8) -> Vec<u8> {
    mini::image(
        "M1",
        [(1, 0, b'a'), (2, 0, b'b'), (3, 0, b'c'), (4, 0, last)],
        [0; 4],
    )
}

fn add_one() -> [Edit; 1] {
    [Edit::Add {
        table: "t.rows".into(),
        at: None,
        entry: json!({"freq": 9, "mode": "a", "tag": "n"}),
    }]
}

/// The home record is not a place of the list: the list has no capacity of its own, and an add to a list with room is
/// applied (ADR 0057).
#[test]
fn a_second_region_with_a_count_gives_the_list_no_capacity() {
    let kit = with_home(None);
    let parsed = kit.parse(&rows_image(0xFF)).unwrap();
    let done = kit.edit(&parsed, &add_one()).unwrap();
    assert!(
        matches!(done, crate::edit::EditOutcome::Applied(_)),
        "{done:?}"
    );
    let (pack, _) = kit.format_of(&parsed).unwrap();
    let t = pack.spec().table("t.rows").unwrap();
    assert_eq!(
        super::file_capacity(&kit, &parsed, pack.spec(), t).unwrap(),
        None
    );
    assert_eq!(pack.spec().common_stored_count_of_table(t), None);
    let lists = crate::edit_api::channels_get(&kit, &parsed, "t.rows").unwrap();
    assert_eq!(lists.limits, None);
}

/// Two tables that name the record of the rows (ADR 0059): no place is the own place of either of them, whatever the
/// counts of the places are. The path `quick` selects no place, so neither table has a capacity from the file, and an
/// add to the rows is applied. A list that does not fit gives an error and no bytes.
#[test]
fn two_tables_of_one_record_have_no_capacity_from_the_file() {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([
        marked(
            json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"})
        ),
        marked(
            json!({"key": "t.quick", "path": "quick", "record": "mini.row", "identity": "position"})
        )
    ]);
    let tail = &mut f["regions"][2];
    tail["kind"] = json!("decoded");
    tail["record"] = json!("mini.row");
    tail["count"] = json!(1);
    tail.as_object_mut().unwrap().remove("fill");
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let parsed = kit.parse(&rows_image(0xFF)).unwrap();
    let (pack, _) = kit.format_of(&parsed).unwrap();
    for key in ["t.rows", "t.quick"] {
        let t = pack.spec().table(key).unwrap();
        assert_eq!(
            super::file_capacity(&kit, &parsed, pack.spec(), t).unwrap(),
            None,
            "{key}"
        );
        assert_eq!(pack.spec().common_stored_count_of_table(t), None, "{key}");
    }
    assert!(matches!(
        kit.edit(&parsed, &add_one()).unwrap(),
        crate::edit::EditOutcome::Applied(_)
    ));
    let list = crate::edit_api::channels_get(&kit, &parsed, "t.rows").unwrap();
    assert_eq!(list.limits, None);
    let full = kit.parse(&rows_image(b'd')).unwrap();
    assert!(kit.edit(&full, &add_one()).is_err());
}

/// The mini rows and a second region that stores the record of the rows again with the count `count`; two tables
/// name the record: `t.rows` (with `capacity` declared when it is `Some`) and `t.quick`. The path of neither table
/// selects a place (both name the list `rows` of the document, which only the region places hold). With `count` 4 (the count of the rows) the places have the same count: the rows region
/// then declares 4 as well and the region of 4 bytes of the second place is described as one row, so only the count
/// matters to the rule.
fn two_places(count: usize, capacity: Option<usize>) -> crate::pack::Kit {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let mut rows = marked(
        json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"}),
    );
    if let Some(c) = capacity {
        rows["capacity"] = json!(c);
    }
    f["tables"] = json!([
        rows,
        marked(
            json!({"key": "t.quick", "path": "rows", "record": "mini.row", "identity": "position"})
        )
    ]);
    let tail = &mut f["regions"][2];
    tail["kind"] = json!("decoded");
    tail["record"] = json!("mini.row");
    tail["count"] = json!(1);
    tail.as_object_mut().unwrap().remove("fill");
    if count != 1 {
        // the same count in both places: the rows place is described with the count of the second one
        f["regions"][1]["count"] = json!(1);
        f["regions"][1]["size"] = json!(4);
        f["regions"].as_array_mut().unwrap().insert(
            2,
            marked(
                json!({"key": "mini_image.gap", "format": "mini_image", "layouts": ["main"],
                "offset": 14, "size": 12, "kind": "unused", "name": "Gap", "fill": "0x5A"}),
            ),
        );
    }
    mini::kit(vec![mini::pack("mini", files)])
}

fn two_places_image(last: u8) -> Vec<u8> {
    rows_image(last)
}

fn add_to(table: &str) -> [Edit; 1] {
    [Edit::Add {
        table: table.into(),
        at: None,
        entry: json!({"freq": 9, "mode": "a", "tag": "n"}),
    }]
}

/// Two places with the same count (ADR 0059): a common count of all places is not the own place, so neither table has
/// a capacity from the file. An add to either table that fits is applied and one that does not fit gives an error and
/// no bytes. With the old rule (equal counts make a place the own place) both tables would report a capacity of 4.
#[test]
fn two_places_with_the_same_count_give_no_capacity() {
    let kit = two_places(0, None);
    let parsed = kit.parse(&two_places_image(0xFF)).unwrap();
    let (pack, _) = kit.format_of(&parsed).unwrap();
    for key in ["t.rows", "t.quick"] {
        let t = pack.spec().table(key).unwrap();
        assert_eq!(
            super::file_capacity(&kit, &parsed, pack.spec(), t).unwrap(),
            None,
            "{key}"
        );
        let list = crate::edit_api::channels_get(&kit, &parsed, key).unwrap();
        assert_eq!(list.limits, None, "{key}");
        let done = kit.edit(&parsed, &add_to(key));
        assert!(
            matches!(done, Ok(crate::edit::EditOutcome::Applied(_))),
            "{key}: {done:?}"
        );
    }
    // a list that does not fit gives an error and no bytes
    let full = kit.parse(&two_places_image(b'd')).unwrap();
    for key in ["t.rows", "t.quick"] {
        let done = kit.edit(&full, &add_to(key));
        assert!(done.is_err(), "{key}: {done:?}");
    }
}

/// The same with the counts 4 and 1: an add to `t.quick` that does not fit gives an error and no bytes.
#[test]
fn an_add_to_the_second_table_of_a_shared_record_that_does_not_fit_builds_nothing() {
    let kit = two_places(1, None);
    let parsed = kit.parse(&two_places_image(0xFF)).unwrap();
    let done = kit.edit(&parsed, &add_to("t.quick"));
    assert!(
        matches!(done, Ok(crate::edit::EditOutcome::Applied(_))),
        "{done:?}"
    );
    let full = kit.parse(&two_places_image(b'd')).unwrap();
    let done = kit.edit(&full, &add_to("t.quick"));
    assert!(done.is_err(), "{done:?}");
}

/// A table with a declared capacity keeps it when another table names the record: the declared number is the limit,
/// whatever the counts of the places are.
#[test]
fn a_declared_capacity_on_a_shared_record_is_kept() {
    for count in [1, 0] {
        let kit = two_places(count, Some(5));
        let parsed = kit.parse(&two_places_image(0xFF)).unwrap();
        let (pack, _) = kit.format_of(&parsed).unwrap();
        let t = pack.spec().table("t.rows").unwrap();
        assert_eq!(
            super::file_capacity(&kit, &parsed, pack.spec(), t).unwrap(),
            Some(5),
            "{count}"
        );
        let list = crate::edit_api::channels_get(&kit, &parsed, "t.rows").unwrap();
        assert_eq!(
            list.limits.as_ref().and_then(|l| l.capacity),
            Some(5),
            "{count}"
        );
        // the list of the other table has none
        let quick = pack.spec().table("t.quick").unwrap();
        assert_eq!(
            super::file_capacity(&kit, &parsed, pack.spec(), quick).unwrap(),
            None,
            "{count}"
        );
    }
}

/// A path that selects a place keeps that place as the own place of its table, also when another table names the
/// record: the table `t.quick` keeps its limit of 1.
#[test]
fn a_place_that_the_path_selects_stays_the_own_place() {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    f["tables"] = json!([
        marked(
            json!({"key": "t.rows", "path": "rows", "record": "mini.row", "identity": "position"})
        ),
        marked(
            json!({"key": "t.quick", "path": "quick.rows", "record": "mini.row", "identity": "position"})
        )
    ]);
    let tail = &mut f["regions"][2];
    tail["kind"] = json!("decoded");
    tail["record"] = json!("mini.quick");
    tail["count"] = json!(1);
    tail.as_object_mut().unwrap().remove("fill");
    f["records"]
        .as_array_mut()
        .unwrap()
        .push(marked(json!({"key": "mini.quick", "name": "Q", "size": 4})));
    f["fields"].as_array_mut().unwrap().push(marked(
        json!({"key": "mini.quick.rows", "record": "mini.quick", "offset": 0, "size": 4, "count": 1,
            "type": "record", "element": "mini.row", "doc_key": "rows", "kind": "decoded"}),
    ));
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let parsed = kit.parse(&rows_image(0xFF)).unwrap();
    let (pack, _) = kit.format_of(&parsed).unwrap();
    let quick = pack.spec().table("t.quick").unwrap();
    assert_eq!(pack.spec().common_stored_count_of_table(quick), Some(1));
    let rows = pack.spec().table("t.rows").unwrap();
    assert_eq!(
        super::file_capacity(&kit, &parsed, pack.spec(), rows).unwrap(),
        None
    );
    assert!(matches!(
        kit.edit(&parsed, &add_one()).unwrap(),
        crate::edit::EditOutcome::Applied(_)
    ));
}

/// A list that does not fit gives an error and no bytes.
#[test]
fn an_add_to_a_full_list_without_a_known_capacity_builds_nothing() {
    let kit = with_home(None);
    let parsed = kit.parse(&rows_image(b'd')).unwrap();
    let done = kit.edit(&parsed, &add_one());
    assert!(done.is_err(), "{done:?}");
}

/// The pack may declare the capacity of such a list, and the declared number is the limit.
#[test]
fn the_declared_capacity_of_such_a_list_is_the_limit() {
    let kit = with_home(Some(4));
    let parsed = kit.parse(&rows_image(0xFF)).unwrap();
    assert!(matches!(
        kit.edit(&parsed, &add_one()).unwrap(),
        crate::edit::EditOutcome::Applied(_)
    ));
    let (pack, _) = kit.format_of(&parsed).unwrap();
    let t = pack.spec().table("t.rows").unwrap();
    assert_eq!(
        super::file_capacity(&kit, &parsed, pack.spec(), t).unwrap(),
        Some(4)
    );
    let parsed = kit.parse(&rows_image(b'd')).unwrap();
    let crate::edit::EditOutcome::Refused(found) = kit.edit(&parsed, &add_one()).unwrap() else {
        panic!("a full list takes no entry");
    };
    assert_eq!(found[0].code, codes::TABLE_FULL);
}

/// The stale tail of a counted list is named by the last segment of the list path, whatever the doc_key of its field.
#[test]
fn the_stale_tail_is_found_by_the_name_of_the_list() {
    for name in ["refs", "audio.refs"] {
        let last = name.rsplit('.').next().unwrap();
        let mut parent = serde_json::Map::new();
        parent.insert(format!("{last}_tail_hex"), json!("05"));
        super::fit_tail(&mut parent, last, 2);
        assert_eq!(parent[&format!("{last}_tail_hex")], json!("0005"), "{name}");
        super::fit_tail(&mut parent, last, 0);
        assert!(parent.is_empty(), "{name}");
    }
}

/// The mini dictionary with a settings record that holds a counted list of references under the doc_key `key`.
fn settings_spec(key: &str) -> &'static Spec {
    let mut files = mini::files();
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
        .push(marked(json!({"key": "mini.cfg", "name": "R", "size": 4})));
    f["fields"].as_array_mut().unwrap().extend([
        marked(json!({"key": "mini.cfg.n", "record": "mini.cfg", "offset": 0, "size": 1, "type": "u8",
            "kind": "decoded"})),
        marked(json!({"key": "mini.cfg.refs", "record": "mini.cfg", "offset": 1, "size": 3, "type": "u8",
            "kind": "decoded", "doc_key": key, "count": 3, "count_from": "mini.cfg.n",
            "min_members": refusing(1)})),
    ]);
    f["tables"] = json!([marked(
        json!({"key": "t.items", "path": "items", "record": "mini.row", "identity": "position"})
    )]);
    let name = key.strip_prefix("settings.").unwrap_or(key);
    f["references"] = json!([marked(json!({"key": "r.refs", "field": "mini.cfg.refs",
        "path": format!("settings.{name}"), "table": "t.items", "base": 1, "none": [0],
        "on_delete": "drop"}))]);
    mini::spec(files).expect("the dictionary loads")
}

/// The document with the list `refs` and its stale tail at the path of `key` below `settings`.
fn settings_doc(key: &str, refs: Value) -> Value {
    let name = key.strip_prefix("settings.").unwrap_or(key);
    let mut parts: Vec<&str> = name.split('.').collect();
    let last = parts.pop().unwrap();
    let mut holder = json!({ last: refs, format!("{last}_tail_hex"): "05" });
    for p in parts.iter().rev() {
        holder = json!({ *p: holder });
    }
    json!({"items": [{}, {}, {}], "settings": holder})
}

/// The list and its stale tail of a document made by `settings_doc`.
fn settings_list(doc: &Value, key: &str) -> (Value, Option<Value>) {
    let name = key.strip_prefix("settings.").unwrap_or(key);
    let mut parts: Vec<&str> = name.split('.').collect();
    let last = parts.pop().unwrap();
    let holder = parts.iter().fold(&doc["settings"], |v, p| &v[*p]);
    (
        holder[last].clone(),
        holder.get(format!("{last}_tail_hex")).cloned(),
    )
}

/// Set one element, set three elements and delete the row that the second element names give the same stale tail
/// for each spelling of the doc_key of the list (SPEC R21.8).
#[test]
fn the_four_doc_keys_of_a_counted_list_give_the_same_tail() {
    let keys = ["refs", "settings.refs", "audio.refs", "settings.audio.refs"];
    let mut results: Vec<[(Value, Option<Value>); 3]> = Vec::new();
    for key in keys {
        let s = settings_spec(key);
        let loc = Locator::new(s, &[]);
        let before = settings_doc(key, json!([1, 2]));
        let set = |refs: Value| {
            let mut e = Engine::new(s, settings_doc(key, refs), &loc);
            e.member_rules(&Change::Since {
                before: &before,
                deleted: None,
            });
            assert!(found(&e).is_empty(), "{key}: {:?}", found(&e));
            settings_list(&e.doc, key)
        };
        let one = set(json!([1]));
        let three = set(json!([1, 2, 3]));
        let (d, f) = delete(s, before.clone(), 1);
        assert!(f.is_empty(), "{key}: {f:?}");
        let deleted = settings_list(&d, key);
        assert_eq!(deleted, (json!([1]), Some(json!("0005"))), "{key}");
        assert_eq!(one, (json!([1]), Some(json!("0005"))), "{key}");
        assert_eq!(three, (json!([1, 2, 3]), None), "{key}");
        results.push([one, three, deleted]);
    }
    assert!(results.windows(2).all(|w| w[0] == w[1]), "{results:?}");
}

/// A table row with a list of member records: each member holds a reference `to` and a tag with a prefixed doc_key.
fn held_records(kind_key: &str) -> &'static Spec {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    let records = f["records"].as_array_mut().unwrap();
    for (key, size) in [("mini.holder", 3), ("mini.member", 2)] {
        records.push(marked(json!({"key": key, "name": "R", "size": size})));
    }
    let fields = f["fields"].as_array_mut().unwrap();
    for v in [
        json!({"key": "mini.holder.n", "record": "mini.holder", "offset": 2, "size": 1, "type": "u8"}),
        json!({"key": "mini.holder.m", "record": "mini.holder", "offset": 0, "size": 2, "count": 1,
            "type": "record", "element": "mini.member", "doc_key": "m"}),
        json!({"key": "mini.member.to", "record": "mini.member", "offset": 0, "size": 1, "type": "u8",
            "doc_key": "to"}),
        json!({"key": "mini.member.kind", "record": "mini.member", "offset": 1, "size": 1, "type": "u8",
            "doc_key": kind_key}),
    ] {
        let mut v = marked(v);
        v["kind"] = json!("decoded");
        fields.push(v);
    }
    f["tables"] = json!([
        marked(
            json!({"key": "t.rows", "path": "a", "record": "mini.holder", "identity": "position"})
        ),
        marked(json!({"key": "t.x", "path": "x", "record": "mini.row", "identity": "position"})),
    ]);
    f["references"] = json!([marked(
        json!({"key": "r.to", "field": "mini.member.to", "path": "a.*.m.*.to", "table": "t.x",
            "on_delete": "refuse"})
    )]);
    mini::spec(files).expect("loads")
}

/// A record that a field with a doc_key holds is no settings record (ADR 0057): the reference checks apply to its
/// members, whatever prefix the doc_key of a member field has.
#[test]
fn a_record_held_by_a_field_with_a_doc_key_is_not_a_settings_record() {
    for kind in ["settings.kind", "kind"] {
        let spec = held_records(kind);
        assert!(!spec.is_settings_record("mini.member"), "{kind}");
        let loc = Locator::new(spec, &[]);
        let doc = json!({"x": [{}, {}], "a": [{"m": [{"to": 1, "kind": 0}]}]});
        // a set of `to` to an entry that is not live is refused
        let values = json!({"m": [{"to": 5, "settings": {"kind": 0}}]});
        let values = values.as_object().unwrap();
        let rules: Vec<String> =
            crate::edit_api::dangling(spec, &doc, &loc, "mini.holder", 0, "a.0", values, values)
                .unwrap()
                .into_iter()
                .map(|f| f.rule)
                .collect();
        assert_eq!(rules, ["r.to"], "{kind}");
        // the delete of an entry that a member names is refused
        let edit = Edit::Delete {
            table: "t.x".into(),
            index: 1,
        };
        let (_, found) = apply(spec, doc, &edit);
        assert_eq!(found.len(), 1, "{kind}: {found:?}");
        assert_eq!(found[0].0, "dangling-reference", "{kind}");
    }
}

/// A list with the numbers 0 to 2 (`id_key`) and a reference whose none value is 0 (ADR 0059).
fn numbered_spec() -> &'static Spec {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.5.0");
    let records = f["records"].as_array_mut().unwrap();
    records.push(marked(
        json!({"key": "mini.member", "name": "R", "size": 1}),
    ));
    let mut v = marked(
        json!({"key": "mini.member.to", "record": "mini.member", "offset": 0, "size": 1,
        "type": "u8", "doc_key": "to"}),
    );
    v["kind"] = json!("decoded");
    f["fields"].as_array_mut().unwrap().push(v);
    f["tables"] = json!([marked(
        json!({"key": "t.nums", "path": "nums", "record": "mini.row", "identity": "id",
            "id_key": {"key": "slot", "min": 0, "max": 2}})
    )]);
    f["references"] = json!([marked(
        json!({"key": "r.n", "field": "mini.member.to", "path": "to", "table": "t.nums", "none": [0],
            "on_delete": "refuse"})
    )]);
    mini::spec(files).expect("loads")
}

/// The kit chooses the smallest free number that is no none value of a reference; an explicit number needs only to be
/// free: with the numbers 1 and 2 in use, an add without a number gives table-full and an add of 0 is applied.
#[test]
fn the_kit_skips_the_none_value_of_a_reference_and_an_explicit_number_does_not() {
    let spec = numbered_spec();
    let loc = Locator::new(spec, &[]);
    let doc = json!({"nums": [{"slot": 1}, {"slot": 2}], "to": 1});
    let add = |entry: Value| {
        let mut e = Engine::new(spec, doc.clone(), &loc);
        e.apply(&Edit::Add {
            table: "t.nums".into(),
            at: None,
            entry,
        })
        .map(|_| (found(&e), e.doc))
    };
    let (findings, _) = add(json!({})).unwrap();
    assert_eq!(findings[0].0, "table-full");
    let (findings, doc) = add(json!({"slot": 0})).unwrap();
    assert!(findings.is_empty());
    assert_eq!(doc["nums"].as_array().unwrap().len(), 3);
    assert!(add(json!({"slot": 1})).is_err());
    assert!(add(json!({"slot": 3})).is_err());
}

/// An entry whose number lies outside the range (0 to 2) is no used place: it does not count as in use and does not
/// reduce the free numbers. The edit runs on a document that holds such an entry (the number 9). When `numbers_in_use`
/// stops filtering by the range, the number 9 is in use and the first assertion fails.
#[test]
fn an_entry_outside_the_range_is_no_used_place() {
    let spec = numbered_spec();
    let loc = Locator::new(spec, &[]);
    let table = spec.table("t.nums").unwrap();
    let doc = json!({"nums": [{"slot": 9}, {"slot": 1}], "to": 1});
    let e = Engine::new(spec, doc.clone(), &loc);
    assert_eq!(e.numbers_in_use(table), [1]);
    // the free numbers are 2 (0 is the none value): the entry 9 takes none of them
    assert_eq!(e.chosen_number(table, &e.numbers_in_use(table)), Some(2));
    let (done, found) = apply(
        spec,
        doc,
        &Edit::Add {
            table: "t.nums".into(),
            at: None,
            entry: json!({}),
        },
    );
    assert!(found.is_empty(), "{found:?}");
    let numbers: Vec<_> = done["nums"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["slot"].as_i64().unwrap())
        .collect();
    assert_eq!(numbers, [9, 1, 2]);
}

// ---------------------------------------------------------------------------- a numbered file in a kit (ADR 0059)

mod numbered_file {
    //! A made-up file of 4 bytes: the number that the setting `to` holds, then the places 0 to 2 (a place of zero is
    //! empty, any other byte is the value `v` of the entry with the number of the place). The range of the list
    //! holds the `none` value 0 of the reference `to`.

    use super::*;
    use crate::detect::Detected;
    use crate::document::{Document, ImportOptions, Parsed};
    use crate::format::{decoded_parse, Format};
    use crate::pack::{Kit, Pack};
    use crate::secrets::Secrets;
    use rigpack_spec::{Error, Result};

    struct NumFormat {
        pack: &'static str,
    }

    impl Format for NumFormat {
        fn key(&self) -> &'static str {
            "num_image"
        }

        fn detect(&self, bytes: &[u8]) -> Option<Detected> {
            (bytes.len() == 4).then(|| Detected::new("num_image", "main", "NM-1", 4))
        }

        fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
            let mut doc = serde_json::Map::new();
            doc.insert("to".into(), bytes[0].into());
            let entries: Vec<Value> = (0..3usize)
                .filter(|i| bytes[1 + i] != 0)
                .map(|i| json!({"slot": i, "v": bytes[1 + i]}))
                .collect();
            doc.insert("entries".into(), Value::Array(entries));
            Ok(decoded_parse(
                d,
                bytes,
                self.pack,
                doc,
                Vec::new(),
                Secrets::new(),
            ))
        }

        fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
            let bad = |m: &str| Error::Document(m.into());
            let mut b = vec![0u8; 4];
            b[0] = doc
                .get("to")
                .and_then(Value::as_u64)
                .ok_or_else(|| bad("to"))? as u8;
            let entries = doc.get("entries").and_then(Value::as_array);
            for e in entries.ok_or_else(|| bad("entries"))? {
                let n = e["slot"]
                    .as_u64()
                    .filter(|n| *n < 3)
                    .ok_or_else(|| bad("slot"))?;
                b[1 + n as usize] = e["v"].as_u64().ok_or_else(|| bad("v"))? as u8;
            }
            Ok(b)
        }
    }

    struct NumPack {
        spec: &'static Spec,
        formats: &'static [&'static dyn Format],
    }

    impl Pack for NumPack {
        fn id(&self) -> &'static str {
            "num"
        }
        fn display_name(&self) -> &'static str {
            "Numbered (test)"
        }
        fn spec(&self) -> &'static Spec {
            self.spec
        }
        fn formats(&self) -> &'static [&'static dyn Format] {
            self.formats
        }
    }

    fn kit() -> Kit {
        kit_with(false)
    }

    /// The made-up file; `sorted` gives the list a sort rule by its number.
    fn kit_with(sorted: bool) -> Kit {
        let marked = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        let field = |key: &str, record: &str, offset: usize, doc_key: &str| {
            let mut v = marked(
                json!({"key": key, "record": record, "offset": offset, "size": 1,
                "type": "u8", "doc_key": doc_key}),
            );
            v["kind"] = json!("decoded");
            v
        };
        let mut fields = json!({
            "schema_version": "1.5.0", "spec_version": "1.0.0",
            "formats": [marked(json!({"key": "num_image", "name": "Numbered", "radio": "NM-1",
                "layouts": [{"name": "main", "size": 4}]}))],
            "regions": [
                marked(json!({"key": "num_image.head", "format": "num_image", "layouts": ["main"], "offset": 0,
                    "size": 1, "kind": "decoded", "name": "Head", "record": "num.head"})),
                marked(json!({"key": "num_image.places", "format": "num_image", "layouts": ["main"], "offset": 1,
                    "size": 3, "kind": "decoded", "name": "Places", "record": "num.place", "count": 3})),
            ],
            "records": [
                marked(json!({"key": "num.head", "name": "Head", "size": 1})),
                marked(json!({"key": "num.place", "name": "Place", "size": 1})),
            ],
            "fields": [field("num.head.to", "num.head", 0, "to"), field("num.place.v", "num.place", 0, "v")],
            "tables": [marked(json!({"key": "t.nums", "path": "entries", "record": "num.place",
                "identity": "id", "id_key": {"key": "slot", "min": 0, "max": 2}}))],
            "references": [marked(json!({"key": "r.to", "field": "num.head.to", "path": "to",
                "table": "t.nums", "none": [0], "on_delete": "refuse"}))],
        });
        if sorted {
            fields["tables"][0]["sort"] = json!({"key": "slot", "direction": "asc"});
        }
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01",
            "radios": ["NM-1"]});
        let spec = mini::spec(vec![("fields.json", fields), ("version.json", version)])
            .expect("the dictionary loads");
        let format: &'static NumFormat = Box::leak(Box::new(NumFormat { pack: "num" }));
        let formats: &'static [&'static dyn Format] = Box::leak(Box::new([format as &dyn Format]));
        let pack: &'static NumPack = Box::leak(Box::new(NumPack { spec, formats }));
        Kit::new(Box::leak(Box::new([pack as &dyn Pack])))
    }

    fn numbers(doc: &Value) -> Vec<i64> {
        doc["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["slot"].as_i64().unwrap())
            .collect()
    }

    /// The numbers 1 and 2 are in use and the range is 0 to 2; the none value of the reference is 0. An add without a
    /// number does not pick 0: it gives table-full. Without the skip of the none values the add would be applied.
    #[test]
    fn an_add_without_a_number_skips_the_none_value() {
        let kit = kit();
        let parsed = kit.parse(&[0, 0, 7, 8]).unwrap();
        let done =
            crate::edit_api::channels_add(&kit, &parsed, "t.nums", &json!({"v": 5}), None).unwrap();
        assert!(!done.outcome.applied && done.outcome.bytes.is_none());
        assert_eq!(done.outcome.findings[0].code, "table-full");
    }

    /// The same state: a duplicate without a number gives table-full.
    #[test]
    fn a_duplicate_without_a_number_skips_the_none_value() {
        let kit = kit();
        let parsed = kit.parse(&[0, 0, 7, 8]).unwrap();
        let done = crate::edit_api::channels_duplicate(&kit, &parsed, "t.nums", 1, None).unwrap();
        assert!(!done.outcome.applied && done.outcome.bytes.is_none());
        assert_eq!(done.outcome.findings[0].code, "table-full");
    }

    /// An explicit number may be the none value: the add of 0 is applied. Without it (a refusal of the none value) the
    /// add fails.
    #[test]
    fn an_explicit_number_may_be_the_none_value() {
        let kit = kit();
        let parsed = kit.parse(&[0, 0, 7, 8]).unwrap();
        let done =
            crate::edit_api::channels_add(&kit, &parsed, "t.nums", &json!({"v": 5}), Some(0))
                .unwrap();
        assert!(done.outcome.applied);
        assert_eq!(numbers(&done.outcome.document.unwrap()), [0, 1, 2]);
        assert_eq!(done.outcome.bytes.unwrap(), [0, 5, 7, 8]);
    }

    /// Test A: in a list sorted by its number, an add without a number takes the smallest free number that is no none
    /// value of a reference. Only the number 1 is in use and the none value is 0, so the add takes 2 and the entry
    /// stays at its sorted place, after the number 1.
    #[test]
    fn a_sorted_add_without_a_number_skips_the_none_value() {
        let kit = kit_with(true);
        let parsed = kit.parse(&[0, 0, 7, 0]).unwrap();
        let done =
            crate::edit_api::channels_add(&kit, &parsed, "t.nums", &json!({"v": 5}), None).unwrap();
        assert!(done.outcome.applied, "{:?}", done.outcome.findings);
        assert_eq!(done.slot, Some(2));
        assert_eq!(numbers(&done.outcome.document.unwrap()), [1, 2]);
        assert_eq!(done.outcome.bytes.unwrap(), [0, 0, 7, 5]);
    }

    /// Test C: a negative number that names no live entry is refused with the range of the list and no bytes.
    #[test]
    fn a_set_with_a_negative_number_names_the_list_the_number_and_the_range() {
        let kit = kit();
        let parsed = kit.parse(&[0, 0, 7, 8]).unwrap();
        match crate::edit_api::channels_set(&kit, &parsed, "t.nums", -1, &json!({"v": 5})) {
            Err(rigpack_spec::Error::Request(m)) => {
                assert_eq!(m, "list t.nums: number -1 is negative; the range is 0 to 2")
            }
            other => panic!("expected a request error, got {other:?}"),
        }
    }
}

/// Test B: two tables name one record and the places have the same count: `channel_lists` reports no capacity for
/// either table, and the spec gives no common count of the own place. With the guard of `own_places` removed, both
/// tables would report the count of the places.
#[test]
fn channel_lists_of_two_tables_with_the_same_count_report_no_capacity() {
    let kit = two_places(0, None);
    let parsed = kit.parse(&two_places_image(0xFF)).unwrap();
    let (pack, _) = kit.format_of(&parsed).unwrap();
    let lists = crate::edit_api::channel_lists(&kit, "mini").unwrap();
    for key in ["t.rows", "t.quick"] {
        let list = lists.iter().find(|l| l.list == key).expect(key);
        assert_eq!(list.limits, None, "{key}");
        let t = pack.spec().table(key).unwrap();
        assert_eq!(pack.spec().common_stored_count_of_table(t), None, "{key}");
    }
}
