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
