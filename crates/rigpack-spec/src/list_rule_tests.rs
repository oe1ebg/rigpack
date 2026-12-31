//! The loader checks of `capacity`, `min_members` and the tag of a reference (ADR 0046).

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

// ------------------------------------------------------------------------------------------- tagged references

/// The list of [`with_list`] with a tag field `kind` beside it and a second table: tag 0 names `demo.items`, tag 1
/// names `demo.others`.
fn tagged(f: &mut Value) {
    let list = f["records"].as_array_mut().unwrap().last_mut().unwrap();
    list["size"] = json!(4);
    f["fields"].as_array_mut().unwrap().push(marks(
        json!({"key": "demo.list.kind", "record": "demo.list", "offset": 2, "size": 1,
            "type": "u8", "kind": "decoded", "doc_key": "kind"}),
    ));
    let mut table = f["tables"][0].clone();
    table["key"] = json!("demo.others");
    table["path"] = json!("others");
    f["tables"].as_array_mut().unwrap().push(table);
    let mut other = f["references"][1].clone();
    other["key"] = json!("demo.r_others");
    other["table"] = json!("demo.others");
    other["tag"] = json!({"field": "demo.list.kind", "value": 1});
    f["references"][1]["tag"] = json!({"field": "demo.list.kind", "value": 0});
    f["references"].as_array_mut().unwrap().push(other);
}

/// [`tagged`], then `edit`, is refused with an error that holds every word.
fn refused_tag(edit: impl FnOnce(&mut Value), words: &[&str]) {
    refused(
        |f| {
            tagged(f);
            edit(f);
        },
        words,
    );
}

/// The last field of the dictionary: the tag field that [`tagged`] adds.
fn kind_field(f: &mut Value) -> &mut Value {
    f["fields"].as_array_mut().unwrap().last_mut().unwrap()
}

fn tagged_fallback(target: i64, tag: i64) -> Value {
    json!({"count": 1, "below": "fallback", "fallback": {"target": target, "tag": tag}})
}

#[test]
fn two_tagged_references_and_a_tagged_fallback_load() {
    let s = loaded(|f| {
        tagged(f);
        minimum(tagged_fallback(1, 1))(f);
    });
    let tag = s.reference("demo.r_others").unwrap().tag.clone().unwrap();
    assert_eq!((tag.field.as_str(), tag.value), ("demo.list.kind", 1));
    // two tag values may name one table
    loaded(|f| {
        tagged(f);
        f["references"][2]["table"] = json!("demo.items");
    });
}

#[test]
fn a_tag_field_that_does_not_exist_is_refused() {
    refused_tag(
        |f| f["references"][1]["tag"]["field"] = json!("demo.list.nope"),
        &["demo.r_members", "unknown tag field"],
    );
}

#[test]
fn a_tag_field_of_another_record_is_refused() {
    refused_tag(
        |f| f["references"][1]["tag"]["field"] = json!("demo.head.count"),
        &["demo.r_members", "not in the record"],
    );
}

#[test]
fn a_tag_field_that_is_no_number_is_refused() {
    for ty in ["ascii", "bcd"] {
        refused_tag(
            |f| kind_field(f)["type"] = json!(ty),
            &["demo.r_members", "not an integer, bits or flag"],
        );
    }
}

#[test]
fn a_tag_field_with_a_count_is_refused() {
    refused_tag(
        |f| {
            kind_field(f)["count"] = json!(2);
            kind_field(f)["size"] = json!(2);
        },
        &["demo.r_members", "takes no count"],
    );
}

#[test]
fn a_tag_field_without_a_document_key_is_refused() {
    refused_tag(
        |f| {
            kind_field(f).as_object_mut().unwrap().remove("doc_key");
        },
        &["demo.r_members", "no doc_key"],
    );
}

#[test]
fn a_tag_value_that_does_not_fit_the_tag_field_is_refused() {
    refused_tag(
        |f| f["references"][1]["tag"]["value"] = json!(256),
        &["demo.r_members", "does not fit"],
    );
    refused_tag(
        |f| {
            kind_field(f)["type"] = json!("flag");
            kind_field(f)["mask"] = json!("0x01");
            f["references"][1]["tag"]["value"] = json!(2);
        },
        &["demo.r_members", "does not fit"],
    );
}

#[test]
fn two_references_with_one_tag_value_on_a_path_are_refused() {
    refused_tag(
        |f| f["references"][2]["tag"]["value"] = json!(0),
        &["demo.r_others", "same tag value"],
    );
}

#[test]
fn a_tagged_and_an_untagged_reference_on_one_path_are_refused_in_either_order() {
    for i in [1, 2] {
        refused_tag(
            |f| {
                f["references"][i].as_object_mut().unwrap().remove("tag");
            },
            &["demo.r_others", "tagged and an untagged"],
        );
    }
}

#[test]
fn two_tag_fields_for_one_target_are_refused() {
    refused_tag(
        |f| {
            let mut second = kind_field(f).clone();
            second["key"] = json!("demo.list.kind2");
            second["doc_key"] = json!("kind2");
            second["offset"] = json!(3);
            f["fields"].as_array_mut().unwrap().push(second);
            f["references"][2]["tag"]["field"] = json!("demo.list.kind2");
        },
        &["demo.r_others", "another tag field"],
    );
}

#[test]
fn a_fallback_without_a_tag_on_a_tagged_list_is_refused() {
    refused_tag(
        |f| minimum(fallback(1))(f),
        &["demo.list.members", "needs a tag"],
    );
}

#[test]
fn a_fallback_tag_on_an_untagged_list_is_refused() {
    refused(
        minimum(tagged_fallback(1, 0)),
        &["demo.list.members", "have no tag"],
    );
}

#[test]
fn a_fallback_tag_that_no_reference_names_is_refused() {
    refused_tag(
        |f| minimum(tagged_fallback(1, 7))(f),
        &["demo.list.members", "names the fallback tag"],
    );
}

#[test]
fn the_fallback_target_is_checked_against_the_reference_of_its_tag_only() {
    // 9 is a none value for tag 0 and a plain target for tag 1
    let edit = |tag: i64| {
        move |f: &mut Value| {
            tagged(f);
            f["references"][1]["none"] = json!([255, 9]);
            minimum(tagged_fallback(9, tag))(f);
        }
    };
    loaded(edit(1));
    refused(edit(0), &["demo.list.members", "none or keep"]);
}

/// The list of [`with_list`] as two member records of a tag `t` and a target `v`, stored with a count.
fn member_records(f: &mut Value) {
    f["records"]
        .as_array_mut()
        .unwrap()
        .push(marks(json!({"key": "demo.m", "name": "M", "size": 2})));
    for (key, offset) in [("t", 0), ("v", 1)] {
        f["fields"].as_array_mut().unwrap().push(marks(
            json!({"key": format!("demo.m.{key}"), "record": "demo.m", "offset": offset, "size": 1,
                "type": "u8", "kind": "decoded", "doc_key": key}),
        ));
    }
    f["fields"].as_array_mut().unwrap().push(marks(
        json!({"key": "demo.list.count", "record": "demo.list", "offset": 4, "size": 1,
            "type": "u8", "kind": "decoded"}),
    ));
    f["fields"][5]["type"] = json!("record");
    f["fields"][5]["element"] = json!("demo.m");
    f["fields"][5]["size"] = json!(4);
    f["fields"][5]["count_from"] = json!("demo.list.count");
    let at = f["records"].as_array().unwrap().len() - 2;
    f["records"][at]["size"] = json!(5);
    f["references"][1]["field"] = json!("demo.m.v");
    f["references"][1]["path"] = json!("lists.*.members.*.v");
    f["references"][1]["on_delete"] = json!("drop");
}

#[test]
fn drop_of_a_member_record_needs_a_counted_list() {
    loaded(member_records);
    loaded(|f| {
        member_records(f);
        f["references"][1]["tag"] = json!({"field": "demo.m.t", "value": 1});
    });
    refused(
        |f| {
            member_records(f);
            f["fields"][5].as_object_mut().unwrap().remove("count_from");
        },
        &["demo.r_members", "drop needs a counted list"],
    );
}

#[test]
fn drop_of_a_single_value_is_refused() {
    refused(
        |f| {
            f["references"][1]["field"] = json!("demo.head.count");
            f["references"][1]["path"] = json!("head.count");
            f["references"][1]["on_delete"] = json!("drop");
        },
        &["demo.r_members", "drop needs a counted list"],
    );
}

#[test]
fn a_secret_or_a_part_of_a_value_is_no_tag_field() {
    refused_tag(
        |f| kind_field(f)["secret"] = json!(true),
        &["demo.r_members", "demo.list.kind", "secret"],
    );
    refused_tag(
        |f| kind_field(f)["doc_part"] = json!(1),
        &["demo.r_members", "demo.list.kind", "part of a value"],
    );
}

/// A record with two lists of `demo.item` (`inner` of 2, `spare` of 1) in a counted region: a table takes the count of
/// the list at its own path.
#[test]
fn a_table_takes_the_count_of_the_list_at_its_path() {
    let s = build(with(with_rules(), "fields.json", |f| {
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(marks(json!({"key": "demo.outer", "name": "O", "size": 12})));
        for (key, offset, count) in [("inner", 0, 2), ("spare", 8, 1)] {
            f["fields"].as_array_mut().unwrap().push(marks(
                json!({"key": format!("demo.outer.{key}"), "record": "demo.outer", "offset": offset,
                    "size": 4 * count, "count": count, "type": "record", "element": "demo.item",
                    "kind": "decoded", "doc_key": key}),
            ));
        }
        f["regions"][1]["record"] = json!("demo.outer");
        f["regions"][1]["count"] = json!(5);
    }))
    .unwrap();
    let r = &s.regions[1];
    let count = |path: &str| {
        let mut t = s.table("demo.items").unwrap().clone();
        t.path = path.into();
        (
            s.stored_count_of_table(&r.format, &r.layouts[0], &t),
            s.common_stored_count_of_table(&t),
        )
    };
    // the record of the region is in no table: its section of the document is not known
    assert_eq!(count("head.inner"), (Some(2), Some(2)));
    assert_eq!(count("head.spare"), (Some(1), Some(1)));
    // no list at the path and several places with different counts: no place is the table's own (ADR 0057)
    assert_eq!(count("other"), (None, None));
    assert_eq!(count("inner"), (None, None));
}

/// The dictionary of the table test above: a counted record with two lists of `demo.item` (`inner` of 2, `spare` of 1)
/// and the table at `path`, with `capacity` declared when it is `Some`.
fn two_lists(path: &str, capacity: Option<usize>) -> crate::Result<crate::Spec> {
    build(with(with_rules(), "fields.json", |f| {
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(marks(json!({"key": "demo.outer", "name": "O", "size": 12})));
        for (key, offset, count) in [("inner", 0, 2), ("spare", 8, 1)] {
            f["fields"].as_array_mut().unwrap().push(marks(
                json!({"key": format!("demo.outer.{key}"), "record": "demo.outer", "offset": offset,
                    "size": 4 * count, "count": count, "type": "record", "element": "demo.item",
                    "kind": "decoded", "doc_key": key}),
            ));
        }
        f["regions"][1]["record"] = json!("demo.outer");
        f["regions"][1]["count"] = json!(5);
        f["schema_version"] = json!("1.2.0");
        f["tables"][0]["path"] = json!(path);
        if let Some(c) = capacity {
            f["tables"][0]["capacity"] = json!(c);
        }
    }))
}

/// Several places store the record and the path selects none: no place is the table's own, so the pack may declare
/// the capacity (ADR 0057). A path that selects a place has its count, and a declaration is refused.
#[test]
fn a_capacity_is_allowed_when_no_place_is_the_tables_own() {
    let s = two_lists("other", Some(3)).expect("the capacity loads");
    assert_eq!(
        s.table("demo.items").unwrap().capacity,
        Some(Capacity::All(3))
    );
    two_lists("other", None).expect("no declaration loads");
    for path in ["head.inner", "head.spare"] {
        let e = two_lists(path, Some(3)).expect_err("refused").to_string();
        assert!(
            e.contains("demo.items") && e.contains("stored with a count"),
            "{e}"
        );
    }
}

/// The records that are no settings records: a table record, the record of a counted region and a record that a field
/// with a doc_key holds. The record of a region without a count is one (ADR 0057).
#[test]
fn only_records_with_a_place_in_a_list_or_a_table_are_not_settings_records() {
    let s = two_lists("other", Some(3)).expect("loads");
    assert!(s.is_settings_record("demo.head"));
    assert!(!s.is_settings_record("demo.item"), "a table record");
    assert!(!s.is_settings_record("demo.outer"), "a counted region");
    // a settings field keeps no prefix, a field of a table record does
    let mut d = s.field("demo.head.mode").unwrap().clone();
    d.doc_key = Some("settings.mode".into());
    assert_eq!(s.doc_name(&d), Some("mode"));
    let mut v = s.field("demo.item.v").unwrap().clone();
    v.doc_key = Some("settings.v".into());
    assert_eq!(s.doc_name(&v), Some("settings.v"));
}

/// The answers are computed when the spec is built: they do not need the tables, regions or fields again.
#[test]
fn the_settings_record_rule_is_not_computed_on_each_call() {
    let mut s = two_lists("other", Some(3)).expect("loads");
    let fields = s.fields.clone();
    let records: Vec<String> = s.records.iter().map(|r| r.key.clone()).collect();
    let ask = |s: &crate::Spec| {
        let names: Vec<Option<String>> = fields
            .iter()
            .map(|f| s.doc_name(f).map(str::to_string))
            .collect();
        let settings: Vec<bool> = records.iter().map(|r| s.is_settings_record(r)).collect();
        (names, settings)
    };
    let before = ask(&s);
    s.tables.clear();
    s.regions.clear();
    s.fields.clear();
    assert_eq!(ask(&s), before);
    assert!(before.1.contains(&true) && before.1.contains(&false));
}

/// A settings field that has the doc_key `settings.mode` ends the target `settings.mode`. A field of a table record
/// matches only by the last segment of the target.
#[test]
fn a_derived_target_of_a_settings_field_may_be_its_prefixed_doc_key() {
    build(with(with_rules(), "fields.json", |f| {
        f["fields"][1]["doc_key"] = json!("settings.mode");
        f["derived"][0]["target"] = json!("settings.mode");
    }))
    .expect("the prefixed doc_key is the whole path");
    let e = err(build(with(with_rules(), "fields.json", |f| {
        f["fields"][4]["doc_key"] = json!("settings.v");
        f["tables"][0]["sort"]["key"] = json!("settings.v");
        f["derived"][0]["field"] = json!("demo.item.v");
        f["derived"][0]["target"] = json!("items.*.settings.v");
    })));
    assert!(e.contains("last segment of target"), "{e}");
}
