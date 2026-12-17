//! Unit tests of the tagged reference rule on the engine (data-free): two tables of items and the four covered forms
//! of ADR 0046 D4: member records, two masked parts of one byte, one tag beside one value, one tag for a whole list.

use serde_json::{json, Value};

use rigpack_spec::Spec;

use crate::check::codes;
use crate::document::Document;
use crate::edit::{Edit, Engine, Locator};
use crate::edit_limits::Change;
use crate::names;
use crate::testkit::mini;

fn marked(mut v: Value) -> Value {
    v["evidence"] = json!("E");
    v["source"] = json!(["capture"]);
    v
}

fn field(key: &str, size: usize, ty: &str, extra: Value) -> Value {
    let (record, doc_key) = key.rsplit_once('.').expect("a key with a record");
    let mut v = json!({"key": key, "record": record, "offset": 0, "size": size, "type": ty,
        "kind": "decoded", "doc_key": doc_key});
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    marked(v)
}

/// Two references on `path`: tag `a` of `tag_field` names `t.items`, tag `b` names `t.others`.
fn references(name: &str, field: &str, path: &str, tag_field: &str, rest: Value) -> [Value; 2] {
    [("a", "t.items", 0), ("b", "t.others", 1)].map(|(suffix, table, value)| {
        let mut r = json!({"key": format!("r.{name}_{suffix}"), "field": field, "path": path,
            "table": table, "tag": {"field": tag_field, "value": value}});
        for (k, x) in rest.as_object().unwrap() {
            r[k] = x.clone();
        }
        marked(r)
    })
}

/// The dictionary; `policy` is the delete policy of the records, the masked parts and the whole list.
fn spec(policy: &str, extra: impl FnOnce(&mut Value)) -> &'static Spec {
    let mut files = mini::files();
    let f = &mut files[0].1;
    f["schema_version"] = json!("1.2.0");
    for (key, size) in [
        ("mini.list", 14),
        ("mini.pair", 2),
        ("mini.bits", 1),
        ("mini.one", 2),
    ] {
        let record = marked(json!({"key": key, "name": "R", "size": size}));
        f["records"].as_array_mut().unwrap().push(record);
    }
    let count = |key: &str, offset: usize| {
        marked(
            json!({"key": key, "record": "mini.list", "offset": offset, "size": 1, "type": "u8",
            "kind": "decoded"}),
        )
    };
    let at = |offset: usize, mut v: Value| {
        v["offset"] = json!(offset);
        v
    };
    let records = |element: &str, size: usize, n: usize| json!({"element": element, "count": size, "count_from": n.to_string()});
    let mut pairs = records("mini.pair", 3, 0);
    pairs["count_from"] = json!("mini.list.pn");
    pairs["min_members"] =
        json!({"count": 1, "below": "fallback", "fallback": {"target": 0, "tag": 1}});
    let mut bits = records("mini.bits", 2, 0);
    bits["count_from"] = json!("mini.list.bn");
    let fields = [
        count("mini.list.pn", 6),
        field("mini.list.pairs", 6, "record", pairs),
        count("mini.list.bn", 9),
        at(7, field("mini.list.bits", 2, "record", bits)),
        at(
            10,
            field("mini.list.kind", 1, "flag", json!({"mask": "0x01"})),
        ),
        count("mini.list.in", 11),
        at(
            12,
            field(
                "mini.list.ids",
                2,
                "u8",
                json!({"count": 2, "count_from": "mini.list.in"}),
            ),
        ),
        field("mini.pair.kind", 1, "u8", json!({"enum": "mini.mode"})),
        at(1, field("mini.pair.to", 1, "u8", json!({}))),
        field("mini.bits.kind", 1, "bits", json!({"mask": "0xC0"})),
        field("mini.bits.to", 1, "bits", json!({"mask": "0x3F"})),
        field("mini.one.kind", 1, "u8", json!({"scale": 10})),
        at(1, field("mini.one.to", 1, "u8", json!({}))),
    ];
    f["fields"].as_array_mut().unwrap().extend(fields);
    let table = |key: &str, path: &str, record: &str| {
        marked(json!({"key": key, "path": path, "record": record, "identity": "position"}))
    };
    f["tables"] = json!([
        table("t.items", "items", "mini.row"),
        table("t.others", "others", "mini.row"),
        table("t.lists", "lists", "mini.list"),
        table("t.ones", "ones", "mini.one"),
    ]);
    let rule = json!({"on_delete": policy, "none": [63]});
    let mut all = Vec::new();
    all.extend(references(
        "pairs",
        "mini.pair.to",
        "lists.*.pairs.*.to",
        "mini.pair.kind",
        rule.clone(),
    ));
    all.extend(references(
        "bits",
        "mini.bits.to",
        "lists.*.bits.*.to",
        "mini.bits.kind",
        rule.clone(),
    ));
    all.extend(references(
        "ids",
        "mini.list.ids",
        "lists.*.ids",
        "mini.list.kind",
        rule,
    ));
    all.extend(references(
        "one",
        "mini.one.to",
        "ones.*.to",
        "mini.one.kind",
        json!({"on_delete": "refuse", "name_field": "mini.row.tag"}),
    ));
    // the scaled tag of a single value: stored 0 and 1 are shown as 0 and 10
    f["references"] = json!(all);
    extra(f);
    mini::spec(files).expect("the dictionary loads")
}

/// Three items and three others. Every form names numbers 0 and 1 under both tags.
fn doc() -> Value {
    let rows = |names: [&str; 3]| names.map(|n| json!({"tag": n}));
    json!({
        "items": rows(["a", "b", "c"]),
        "others": rows(["x", "y", "z"]),
        "lists": [{
            // tag 2 ("c") names no table
            "pairs": [{"kind": "a", "to": 1}, {"kind": "b", "to": 1}, {"kind": "c", "to": 1}],
            "bits": [{"kind": 0, "to": 1}, {"kind": 1, "to": 1}],
            "kind": false,
            "ids": [0, 1],
        }],
        "ones": [{"kind": 0, "to": 1}, {"kind": 10, "to": 1}, {"kind": 20, "to": 1}],
    })
}

fn run(spec: &'static Spec, doc: Value, edits: &[Edit]) -> (Value, Vec<String>) {
    let loc = Locator::new(spec, &[]);
    let mut engine = Engine::new(spec, doc, &loc);
    for e in edits {
        engine.apply(e).unwrap();
    }
    let codes = engine.findings.iter().map(|f| f.code.clone()).collect();
    (engine.doc, codes)
}

fn add(table: &str) -> Edit {
    Edit::Add {
        table: table.into(),
        at: Some(0),
        entry: json!({"tag": "n"}),
    }
}

fn delete(table: &str, index: usize) -> Edit {
    Edit::Delete {
        table: table.into(),
        index,
    }
}

fn mv(table: &str, from: usize, to: usize) -> Edit {
    Edit::Move {
        table: table.into(),
        from,
        to,
    }
}

/// The targets of the four forms: member records, masked parts, the whole list and the single values.
fn targets(d: &Value) -> [Vec<i64>; 4] {
    let list = &d["lists"][0];
    let of = |v: &Value| -> Vec<i64> {
        let a = v.as_array().unwrap();
        a.iter()
            .map(|e| e.get("to").unwrap_or(e).as_i64().unwrap())
            .collect()
    };
    [
        of(&list["pairs"]),
        of(&list["bits"]),
        of(&list["ids"]),
        of(&d["ones"]),
    ]
}

#[test]
fn an_add_renumbers_only_the_values_of_the_tag_of_the_table() {
    let s = spec("drop", |_| {});
    // tag a (stored 0, flag false) names the items
    let (d, _) = run(s, doc(), &[add("t.items")]);
    assert_eq!(
        targets(&d),
        [vec![2, 1, 1], vec![2, 1], vec![1, 2], vec![2, 1, 1]]
    );
    let (d, _) = run(s, doc(), &[add("t.others")]);
    assert_eq!(
        targets(&d),
        [vec![1, 2, 1], vec![1, 2], vec![0, 1], vec![1, 2, 1]]
    );
}

#[test]
fn a_move_follows_only_in_the_values_of_the_tag_of_the_table() {
    let s = spec("drop", |_| {});
    let (d, _) = run(s, doc(), &[mv("t.items", 1, 2)]);
    assert_eq!(
        targets(&d),
        [vec![2, 1, 1], vec![2, 1], vec![0, 2], vec![2, 1, 1]]
    );
    let (d, _) = run(s, doc(), &[mv("t.others", 1, 2)]);
    assert_eq!(
        targets(&d),
        [vec![1, 2, 1], vec![1, 2], vec![0, 1], vec![1, 2, 1]]
    );
    // the other parts of the masked byte stay
    assert_eq!(d["lists"][0]["bits"][1]["kind"], json!(1));
}

#[test]
fn a_delete_drops_the_records_and_elements_of_its_tag_only() {
    let s = spec("drop", |_| {});
    let mut start = doc();
    start["lists"][0]["pairs"] = json!([
        {"kind": "a", "to": 1}, {"kind": "b", "to": 1}, {"kind": "a", "to": 1}
    ]);
    start["ones"] = json!([]);
    let (d, found) = run(s, start.clone(), &[delete("t.items", 1)]);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(d["lists"][0]["pairs"], json!([{"kind": "b", "to": 1}]));
    assert_eq!(d["lists"][0]["bits"], json!([{"kind": 1, "to": 1}]));
    assert_eq!(d["lists"][0]["ids"], json!([0]));
    let (d, _) = run(s, start, &[delete("t.others", 0)]);
    assert_eq!(targets(&d), [vec![1, 0, 1], vec![1, 0], vec![0, 1], vec![]]);
}

#[test]
fn an_element_with_an_unknown_tag_is_never_touched() {
    let s = spec("drop", |_| {});
    let edits = [
        add("t.items"),
        mv("t.items", 2, 0),
        delete("t.items", 0),
        add("t.others"),
        mv("t.others", 2, 0),
        delete("t.others", 1),
    ];
    let mut start = doc();
    start["ones"] = json!([{"kind": 20, "to": 1}]);
    let (d, found) = run(s, start, &edits);
    assert!(found.is_empty(), "{found:?}");
    let pairs = d["lists"][0]["pairs"].as_array().unwrap();
    assert!(pairs.contains(&json!({"kind": "c", "to": 1})), "{pairs:?}");
    assert_eq!(d["ones"], json!([{"kind": 20, "to": 1}]));
}

#[test]
fn a_delete_is_refused_only_by_a_value_of_the_tag_of_the_table() {
    let s = spec("drop", |_| {});
    let mut start = doc();
    start["ones"] = json!([{"kind": 10, "to": 1}]);
    assert!(run(s, start.clone(), &[delete("t.items", 1)]).1.is_empty());
    assert_eq!(
        run(s, start, &[delete("t.others", 1)]).1,
        [codes::DANGLING_REFERENCE]
    );
}

#[test]
fn a_list_of_two_tags_has_one_count_and_one_minimum() {
    let s = spec("drop", |_| {});
    let findings = |pairs: Value, before: Value| {
        let loc = Locator::new(s, &[]);
        let mut d = doc();
        d["lists"][0]["pairs"] = pairs;
        let mut was = doc();
        was["lists"][0]["pairs"] = before;
        let mut engine = Engine::new(s, d, &loc);
        engine.member_rules(&Change::Since {
            before: &was,
            deleted: None,
        });
        let codes: Vec<String> = engine.findings.iter().map(|f| f.code.clone()).collect();
        (engine.doc["lists"][0]["pairs"].clone(), codes)
    };
    let a = json!({"kind": "a", "to": 0});
    let b = json!({"kind": "b", "to": 0});
    let c = json!({"kind": "c", "to": 0});
    let over = json!([a, b, a, b]);
    assert_eq!(findings(over, json!([a])).1, [codes::TABLE_FULL]);
    // one member of the other tag is enough
    let (held, found) = findings(json!([b]), json!([a, b]));
    assert_eq!((held, found), (json!([b]), Vec::<String>::new()));
    // an unknown tag makes no member: the fallback member with its tag goes to the end
    let (held, _) = findings(json!([c]), json!([a, c]));
    assert_eq!(held, json!([c, {"kind": "b", "to": 0}]));
    // a none value of the reference of its own tag makes no member
    let (held, _) = findings(json!([{"kind": "a", "to": 63}]), json!([a]));
    assert_eq!(held.as_array().unwrap().len(), 2);
}

#[test]
fn the_fallback_is_renumbered_only_in_the_table_of_its_tag() {
    let s = spec("drop", |_| {});
    let mut start = doc();
    start["ones"] = json!([]);
    start["lists"][0]["pairs"] = json!([{"kind": "a", "to": 0}]);
    // the fallback names others 0: a delete in the items does not move it
    let (d, found) = run(s, start.clone(), &[delete("t.items", 0)]);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(d["lists"][0]["pairs"], json!([{"kind": "b", "to": 0}]));
    // the deleted entry is the fallback target
    start["lists"][0]["pairs"] = json!([{"kind": "b", "to": 0}]);
    let (_, found) = run(s, start.clone(), &[delete("t.others", 0)]);
    assert_eq!(found, [codes::MIN_MEMBERS]);
    // the table of the fallback tag has no entry
    start["lists"][0]["pairs"] = json!([{"kind": "a", "to": 0}]);
    start["others"] = json!([]);
    let (_, found) = run(s, start, &[delete("t.items", 0)]);
    assert_eq!(found, [codes::MIN_MEMBERS]);
}

#[test]
fn the_fallback_of_a_whole_list_needs_the_list_to_hold_its_tag() {
    let s = spec("drop", |f| {
        let fields = f["fields"].as_array_mut().unwrap();
        let ids = fields.iter_mut().find(|x| x["key"] == "mini.list.ids");
        ids.unwrap()["min_members"] =
            json!({"count": 1, "below": "fallback", "fallback": {"target": 0, "tag": 1}});
    });
    let mut start = doc();
    start["ones"] = json!([]);
    start["lists"][0]["ids"] = json!([1]);
    start["lists"][0]["kind"] = json!(true);
    let (d, found) = run(s, start.clone(), &[delete("t.others", 1)]);
    assert!(found.is_empty(), "{found:?}");
    assert_eq!(d["lists"][0]["ids"], json!([0]));
    start["lists"][0]["kind"] = json!(false);
    let (d, found) = run(s, start, &[delete("t.items", 1)]);
    assert_eq!(found, [codes::MIN_MEMBERS]);
    assert_eq!(d["lists"][0]["kind"], json!(false));
}

#[test]
fn referenced_counts_only_the_values_of_the_tag() {
    let s = spec("drop", |f| {
        f["fields"].as_array_mut().unwrap().push(field(
            "mini.row.used",
            1,
            "flag",
            json!({"mask": "0x01"}),
        ));
        f["derived"] = json!([marked(json!({"key": "d.used", "kind": "referenced",
            "field": "mini.row.used", "target": "items.*.used", "reference": "r.one_a"}))]);
    });
    let used = |ones: Value| {
        let loc = Locator::new(s, &[]);
        let mut d = doc();
        d["ones"] = ones;
        let mut engine = Engine::new(s, d, &loc);
        engine.recompute().unwrap();
        let items = engine.doc["items"].as_array().unwrap().clone();
        items.iter().map(|i| i["used"] == true).collect::<Vec<_>>()
    };
    assert_eq!(used(json!([{"kind": 0, "to": 1}])), [false, true, false]);
    assert_eq!(used(json!([{"kind": 10, "to": 1}])), [false, false, false]);
}

#[test]
fn the_name_of_a_value_comes_from_the_table_of_its_tag() {
    let s = spec("drop", |_| {});
    let mut d: Document = doc();
    names::annotate(s, &mut d).unwrap();
    assert_eq!(d["ones"][0]["to"], json!({"index": 1, "name": "b"}));
    assert_eq!(d["ones"][1]["to"], json!({"index": 1, "name": "y"}));
    assert_eq!(d["ones"][2]["to"], json!(1));
    names::resolve(s, &mut d).unwrap();
    assert_eq!(d, doc());

    let import = |i: usize, value: Value| {
        let mut d = doc();
        d["ones"][i]["to"] = value;
        names::resolve(s, &mut d).map(|()| d["ones"][i]["to"].clone())
    };
    assert_eq!(import(1, json!({"name": "z"})).unwrap(), json!(2));
    // "c" names an item, not an other
    let e = import(1, json!({"name": "c"})).unwrap_err().to_string();
    assert!(e.contains("unknown") && !e.contains("\"c\""), "{e}");
    assert_eq!(
        import(2, json!({"index": 7, "name": null})).unwrap(),
        json!(7)
    );
    assert_eq!(import(2, json!({"index": 7})).unwrap(), json!(7));
    for refused in [json!({"name": "a"}), json!({"index": 0, "name": "a"})] {
        let e = import(2, refused).unwrap_err().to_string();
        assert!(e.contains("unknown"), "{e}");
    }
}

#[test]
fn a_delete_renumbers_a_single_value_only_in_the_table_of_its_tag() {
    let s = spec("drop", |_| {});
    let mut start = doc();
    start["ones"] = json!([{"kind": 0, "to": 2}, {"kind": 10, "to": 2}, {"kind": 20, "to": 2}]);
    let to = |d: &Value| targets(d)[3].clone();
    assert_eq!(
        to(&run(s, start.clone(), &[delete("t.items", 0)]).0),
        [1, 2, 2]
    );
    assert_eq!(to(&run(s, start, &[delete("t.others", 0)]).0), [2, 1, 2]);
}

#[test]
fn two_tag_values_of_one_table_are_each_renumbered_once() {
    let s = spec("drop", |f| {
        f["references"][1]["table"] = json!("t.items");
    });
    let mut start = doc();
    // 1 is the enum name "b" as a raw number
    start["lists"][0]["pairs"] = json!([{"kind": "a", "to": 1}, {"kind": 1, "to": 1}]);
    let (d, _) = run(s, start, &[add("t.items")]);
    assert_eq!(targets(&d)[0], [2, 2]);
}

#[test]
fn dropped_records_leave_zero_bytes_in_front_of_the_stale_tail() {
    let s = spec("drop", |_| {});
    let mut start = doc();
    start["ones"] = json!([]);
    start["lists"][0]["pairs"] = json!([{"kind": "a", "to": 1}, {"kind": "b", "to": 1}]);
    start["lists"][0]["pairs_tail_hex"] = json!("abcd");
    let (d, _) = run(s, start, &[delete("t.items", 1)]);
    assert_eq!(d["lists"][0]["pairs"], json!([{"kind": "b", "to": 1}]));
    assert_eq!(d["lists"][0]["pairs_tail_hex"], json!("0000abcd"));
}
