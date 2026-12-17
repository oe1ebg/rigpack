//! The loader checks of `capacity` and `min_members` (ADR 0046).

use serde_json::{json, Value};

use super::*;
use crate::{Below, Capacity, ModelCapacity};

fn loaded(edit: impl FnOnce(&mut Value)) -> crate::Spec {
    build(with(with_list("1.2.0"), "fields.json", edit)).expect("the dictionary loads")
}

fn refused(edit: impl FnOnce(&mut Value), words: &[&str]) {
    let e = list_err("1.2.0", edit);
    for w in words {
        assert!(e.contains(w), "{w}: {e}");
    }
}

/// The dictionary with the version file's models set to `codes`.
fn with_models(codes: &[&str], edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    let files = with(with_list("1.2.0"), "fields.json", edit);
    with(files, "version.json", |v| {
        v["models"] = codes
            .iter()
            .map(|c| json!({"code": c, "verified": true}))
            .collect();
    })
}

fn listed(list: Value) -> impl FnOnce(&mut Value) {
    move |f| f["tables"][0]["capacity"] = list
}

fn minimum(value: Value) -> impl FnOnce(&mut Value) {
    move |f| f["fields"][5]["min_members"] = value
}

fn fallback(target: i64) -> Value {
    json!({"count": 1, "below": "fallback", "fallback": {"target": target}})
}

#[test]
fn both_forms_of_capacity_and_both_minimums_load_into_typed_values() {
    let s = loaded(listed(json!(6)));
    assert_eq!(
        s.table("demo.items").unwrap().capacity,
        Some(Capacity::All(6))
    );
    // a list that leaves out a model loads
    let list = json!([{"models": ["D1"], "capacity": 6}]);
    let s = build(with_models(&["D1", "D2"], listed(list))).unwrap();
    let c = s.table("demo.items").unwrap().capacity.clone().unwrap();
    assert_eq!(
        c,
        Capacity::PerModel(vec![ModelCapacity {
            models: vec!["D1".into()],
            capacity: 6
        }])
    );
    assert_eq!(
        (c.for_model(Some("D1")), c.for_model(Some("D2"))),
        (Some(6), None)
    );
    assert_eq!(c.for_model(None), None);
    // the integer form needs no model list
    build(with_models(&[], listed(json!(6)))).unwrap();

    for (value, below) in [
        (json!({"count": 2, "below": "refuse"}), Below::Refuse),
        (fallback(1), Below::Fallback),
    ] {
        let s = loaded(minimum(value));
        let m = s
            .field("demo.list.members")
            .unwrap()
            .min_members
            .clone()
            .unwrap();
        assert_eq!(m.below, below);
        assert_eq!(s.member_lists().len(), 1);
    }
}

#[test]
fn a_capacity_that_contradicts_the_models_or_another_capacity_is_refused() {
    let two = json!([{"models": ["D1"], "capacity": 6}, {"models": ["D1"], "capacity": 7}]);
    let e = err(build(with_models(&["D1", "D2"], listed(two))));
    assert!(e.contains("demo.items") && e.contains("D1 twice"), "{e}");
    for models in [vec!["D1", "D2"], vec![]] {
        let list = json!([{"models": ["D9"], "capacity": 6}]);
        let e = err(build(with_models(&models, listed(list))));
        assert!(e.contains("demo.items") && e.contains("model D9"), "{e}");
    }
    let forms = [json!(6), json!([{"models": ["D1"], "capacity": 6}])];
    for form in forms {
        refused(
            |f| {
                f["tables"][0]["identity"] = json!("slot");
                f["tables"][0]["live"] = json!("live");
                f["tables"][0]["capacity"] = form.clone();
            },
            &["demo.items", "slot table"],
        );
        // a counted record field that holds the records of the table
        refused(
            |f| {
                f["fields"][5]["element"] = json!("demo.item");
                f["fields"][5]["type"] = json!("record");
                f["fields"][5]["size"] = json!(4);
                f["records"].as_array_mut().unwrap().last_mut().unwrap()["size"] = json!(4);
                f["references"].as_array_mut().unwrap().pop();
                f["tables"][0]["capacity"] = form.clone();
            },
            &["demo.items", "stored with a count"],
        );
        // a region with a count
        refused(
            |f| {
                f["regions"][1]["record"] = json!("demo.item");
                f["regions"][1]["count"] = json!(2);
                f["tables"][0]["capacity"] = form.clone();
            },
            &["demo.items", "stored with a count"],
        );
    }
}

#[test]
fn a_minimum_that_cannot_work_is_refused() {
    let at = "demo.list.members";
    refused(
        |f| {
            f["references"].as_array_mut().unwrap().pop();
            minimum(json!({"count": 1, "below": "refuse"}))(f);
        },
        &[at, "no reference names"],
    );
    refused(
        minimum(json!({"count": 3, "below": "refuse"})),
        &[at, "above the count"],
    );
    refused(
        |f| {
            f["fields"][5]["type"] = json!("bitmap");
            f["references"][1].as_object_mut().unwrap().remove("none");
            f["references"][1]["on_delete"] = json!("drop");
            minimum(json!({"count": 1, "below": "refuse"}))(f);
        },
        &[at, "bitmap"],
    );
    refused(minimum(fallback(300)), &[at, "does not fit"]);
    // the size of a counted field is that of the whole list, not of one element
    refused(
        |f| {
            f["fields"][5]["count"] = json!(3);
            f["fields"][5]["size"] = json!(3);
            f["records"].as_array_mut().unwrap().last_mut().unwrap()["size"] = json!(3);
            minimum(fallback(300))(f);
        },
        &[at, "does not fit"],
    );
    refused(minimum(fallback(255)), &[at, "none or keep"]);
    refused(
        |f| {
            f["references"][1]["keep"] = json!([7]);
            minimum(fallback(7))(f);
        },
        &[at, "none or keep"],
    );
    refused(
        minimum(json!({"count": 1, "below": "fallback", "fallback": {"target": 1, "tag": 0}})),
        &[at, "not support"],
    );
}

#[test]
fn the_other_fields_of_a_fallback_member_record_need_a_default() {
    let records = |default: bool| {
        move |f: &mut Value| {
            f["records"]
                .as_array_mut()
                .unwrap()
                .push(marks(json!({"key": "demo.m", "name": "M", "size": 2})));
            let mut other = json!({"key": "demo.m.w", "record": "demo.m", "offset": 1, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "w"});
            if default {
                other["default"] = json!(0);
            }
            let fields = f["fields"].as_array_mut().unwrap();
            fields[5]["type"] = json!("record");
            fields[5]["element"] = json!("demo.m");
            fields[5]["size"] = json!(4);
            fields.push(marks(
                json!({"key": "demo.m.t", "record": "demo.m", "offset": 0, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": "t"}),
            ));
            fields.push(marks(other));
            let at = f["records"].as_array().unwrap().len() - 2;
            f["records"][at]["size"] = json!(4);
            f["references"][1]["field"] = json!("demo.m.t");
            f["references"][1]["path"] = json!("lists.*.members.*.t");
            f["fields"][5]["min_members"] = fallback(1);
        }
    };
    refused(records(false), &["demo.list.members", "demo.m.w"]);
    let s = loaded(records(true));
    let lists = s.member_lists();
    assert_eq!(lists[0].path, "lists.*.members");
    assert_eq!(lists[0].target.unwrap().key, "demo.m.t");
}

#[test]
fn the_stored_count_of_a_list_is_common_only_when_every_layout_agrees() {
    let s = build(with(with_rules(), "fields.json", |f| {
        f["regions"][1]["record"] = json!("demo.item");
        f["regions"][1]["count"] = json!(2);
    }))
    .unwrap();
    let r = &s.regions[1];
    assert_eq!(
        s.stored_count(&r.format, &r.layouts[0], "demo.item"),
        Some(2)
    );
    let every = s
        .formats
        .iter()
        .flat_map(|f| f.layouts.iter().map(move |l| (&f.key, &l.name)))
        .filter_map(|(f, l)| s.stored_count(f, l, "demo.item"))
        .count();
    assert_eq!(s.common_stored_count("demo.item"), (every > 0).then_some(2));
    assert_eq!(s.common_stored_count("demo.nope"), None);
}

#[test]
fn a_record_that_a_listed_record_holds_once_has_the_count_of_the_list() {
    let s = build(with(with_rules(), "fields.json", |f| {
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(marks(json!({"key": "demo.outer", "name": "O", "size": 4})));
        f["fields"].as_array_mut().unwrap().push(marks(
            json!({"key": "demo.outer.inner", "record": "demo.outer", "offset": 0, "size": 4,
            "type": "record", "element": "demo.item", "kind": "decoded"}),
        ));
        f["regions"][1]["record"] = json!("demo.outer");
        f["regions"][1]["count"] = json!(2);
    }))
    .unwrap();
    let r = &s.regions[1];
    assert_eq!(
        s.stored_count(&r.format, &r.layouts[0], "demo.item"),
        Some(2)
    );
}

#[test]
fn a_member_list_in_an_inline_sub_record_is_matched_and_placed_in_the_table_record() {
    let s = loaded(|f| {
        let records = f["records"].as_array_mut().unwrap();
        for (key, size) in [("demo.m", 1), ("demo.base", 2), ("demo.outer", 4)] {
            records.push(marks(json!({"key": key, "name": "R", "size": size})));
        }
        let list = records.iter_mut().find(|r| r["key"] == "demo.list");
        list.unwrap()["size"] = json!(2);
        let fields = f["fields"].as_array_mut().unwrap();
        fields[5] = marks(
            json!({"key": "demo.list.members", "record": "demo.base", "offset": 0,
            "size": 2, "count": 2, "type": "record", "element": "demo.m", "kind": "decoded",
            "doc_key": "members"}),
        );
        fields.push(marks(
            json!({"key": "demo.outer.base", "record": "demo.outer", "offset": 2, "size": 2,
            "type": "record", "element": "demo.base", "kind": "decoded"}),
        ));
        fields.push(marks(
            json!({"key": "demo.m.t", "record": "demo.m", "offset": 0, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "t"}),
        ));
        f["tables"].as_array_mut().unwrap().push(marks(
            json!({"key": "outers", "path": "outers", "record": "demo.outer", "identity": "position"}),
        ));
        f["references"][1]["field"] = json!("demo.m.t");
        f["references"][1]["path"] = json!("outers.*.members.*.t");
        f["fields"][5]["min_members"] = fallback(1);
    });
    let lists = s.member_lists();
    assert_eq!(lists.len(), 1);
    assert_eq!(lists[0].field.key, "demo.list.members");
    assert_eq!(lists[0].place, ("demo.outer", 2));
}

#[test]
fn a_member_record_list_belongs_to_the_record_of_its_path() {
    let s = loaded(|f| {
        let records = f["records"].as_array_mut().unwrap();
        for (key, size) in [("demo.m", 1), ("demo.wide", 4), ("demo.outer", 4)] {
            records.push(marks(json!({"key": key, "name": "R", "size": size})));
        }
        let list = records.iter_mut().find(|r| r["key"] == "demo.list");
        list.unwrap()["size"] = json!(2);
        let holder = |key: &str, record: &str, count: usize| {
            marks(
                json!({"key": key, "record": record, "offset": 0, "size": count, "count": count,
                "type": "record", "element": "demo.m", "kind": "decoded", "doc_key": "members"}),
            )
        };
        let fields = f["fields"].as_array_mut().unwrap();
        fields[5] = holder("demo.list.members", "demo.list", 2);
        fields.push(holder("demo.wide.members", "demo.wide", 4));
        fields.push(marks(
            json!({"key": "demo.outer.in", "record": "demo.outer", "offset": 0, "size": 4,
            "type": "record", "element": "demo.wide", "kind": "decoded", "doc_key": "in"}),
        ));
        fields.push(marks(
            json!({"key": "demo.m.t", "record": "demo.m", "offset": 0, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "t"}),
        ));
        let tables = f["tables"].as_array_mut().unwrap();
        for (path, record) in [("lists", "demo.list"), ("outers", "demo.outer")] {
            tables.push(marks(
                json!({"key": path, "path": path, "record": record, "identity": "position"}),
            ));
        }
        let mut deep = f["references"][1].clone();
        f["references"][1]["field"] = json!("demo.m.t");
        f["references"][1]["path"] = json!("lists.*.members.*.t");
        deep["key"] = json!("demo.r_deep");
        deep["field"] = json!("demo.m.t");
        deep["path"] = json!("outers.*.in.members.*.t");
        f["references"].as_array_mut().unwrap().push(deep);
    });
    let lists: Vec<(&str, &str)> = s
        .member_lists()
        .iter()
        .map(|l| (l.path, l.field.key.as_str()))
        .collect();
    assert_eq!(
        lists,
        [
            ("lists.*.members", "demo.list.members"),
            ("outers.*.in.members", "demo.wide.members"),
        ]
    );
}
