//! Unit tests of the file-only attribute declarations and of `name_field` on a reference (schema 0.1.11). Each refusal
//! has its own test and the message names the key of the attribute or of the reference.

use serde_json::{json, Value};

use super::tests::{build, err, marks, with};
use crate::Spec;

/// The demo spec with a format layout `n` that has a slot table of four entries, a variable tail region and one
/// attribute.
fn files() -> Vec<(&'static str, Value)> {
    with(super::tests::demo(), "fields.json", |f| {
        f["schema_version"] = json!("0.1.11");
        f["formats"][0]["layouts"]
            .as_array_mut()
            .unwrap()
            .push(json!({"name": "n", "size": 12, "variable": true}));
        f["regions"][0]["layouts"] = json!(["image", "big", "n"]);
        f["regions"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo_image.items", "format": "demo_image", "layouts": ["n"], "offset": 4, "size": 8,
            "kind": "decoded", "name": "Items", "record": "demo.item", "count": 4
        })));
        f["regions"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo_image.tail", "format": "demo_image", "layouts": ["n"], "offset": 12, "size": 0,
            "kind": "unknown", "name": "Tail", "size_rule": "the rest of the file"
        })));
        f["tables"] = json!([marks(json!({
            "key": "demo.items", "path": "items", "record": "demo.item", "identity": "slot", "live": "slots.used"
        }))]);
        f["attributes"] = json!([marks(json!({
            "key": "demo.note", "format": "demo_image", "region": "demo_image.tail", "table": "demo.items",
            "doc_key": "notes", "column": "note", "count_type": "u8", "slot_type": "u8", "length_type": "u8",
            "encoding": "utf8", "max_bytes": 40
        }))]);
    })
}

fn attr_err(edit: impl FnOnce(&mut Value)) -> String {
    err(build(with(files(), "fields.json", edit)))
}

fn set(f: &mut Value, key: &str, v: Value) {
    f["attributes"][0][key] = v;
}

#[test]
fn an_attribute_loads_and_answers_lookups() {
    let s: Spec = build(files()).expect("loads");
    assert_eq!(s.attributes.len(), 1);
    let a = s.attribute("demo.note").unwrap();
    assert_eq!(
        (a.doc_key.as_str(), a.column.as_str(), a.max_bytes),
        ("notes", "note", 40)
    );
    assert_eq!(s.attributes_of("demo_image", "demo.items").count(), 1);
    assert_eq!(s.attributes_of("other", "demo.items").count(), 0);
    assert!(s.attribute("nope").is_none());
    assert!(build(super::tests::demo()).unwrap().attributes.is_empty());
}

fn refused(edit: impl FnOnce(&mut Value), expect: &str) {
    let m = attr_err(edit);
    assert!(m.contains("demo.note") && m.contains(expect), "{m}");
}

#[test]
fn an_unknown_format_region_or_table_is_refused() {
    refused(|f| set(f, "format", json!("nope")), "unknown format");
    refused(|f| set(f, "region", json!("nope")), "unknown region");
    refused(|f| set(f, "table", json!("nope")), "unknown table");
}

#[test]
fn a_region_of_another_format_is_refused() {
    let m = err(build(with(files(), "fields.json", |f| {
        f["formats"].as_array_mut().unwrap().push(marks(json!({
            "key": "other", "name": "Other", "radio": "Demo",
            "layouts": [{"name": "x", "size": 4, "variable": true}]
        })));
        set(f, "format", json!("other"));
    })));
    assert!(
        m.contains("demo.note") && m.contains("not a region of the format"),
        "{m}"
    );
}

#[test]
fn a_region_that_is_not_last_is_refused() {
    refused(
        |f| set(f, "region", json!("demo_image.items")),
        "not the last region",
    );
}

#[test]
fn a_table_that_is_not_a_slot_table_is_refused() {
    refused(
        |f| {
            f["tables"][0]["identity"] = json!("position");
            f["tables"][0].as_object_mut().unwrap().remove("live");
        },
        "not a slot table",
    );
}

#[test]
fn a_type_that_is_not_an_integer_is_refused() {
    refused(|f| set(f, "count_type", json!("ascii")), "count_type");
    refused(|f| set(f, "slot_type", json!("f32")), "slot_type");
    refused(|f| set(f, "length_type", json!("text")), "length_type");
}

#[test]
fn a_slot_type_too_narrow_for_the_slot_count_is_refused() {
    let m = attr_err(|f| {
        f["regions"][3]["count"] = json!(300);
        f["regions"][3]["size"] = json!(600);
        f["regions"][4]["offset"] = json!(604);
        f["formats"][0]["layouts"][2]["size"] = json!(604);
    });
    assert!(m.contains("demo.note") && m.contains("too narrow"), "{m}");
}

#[test]
fn a_max_bytes_the_length_type_cannot_hold_is_refused() {
    refused(
        |f| set(f, "max_bytes", json!(256)),
        "does not fit length_type",
    );
}

#[test]
fn a_max_bytes_below_one_is_refused() {
    refused(|f| set(f, "max_bytes", json!(0)), "max_bytes");
}

#[test]
fn an_encoding_outside_ascii_and_utf8_is_refused_by_the_schema() {
    let m = attr_err(|f| set(f, "encoding", json!("latin1")));
    assert!(m.contains("encoding"), "{m}");
}

#[test]
fn a_column_that_is_the_doc_key_of_a_field_is_refused() {
    refused(|f| set(f, "column", json!("v")), "doc key of a field");
}

#[test]
fn a_doc_key_or_column_used_twice_in_one_format_is_refused() {
    let dup = |f: &mut Value, change: &str| {
        let mut b = f["attributes"][0].clone();
        b["key"] = json!("demo.note2");
        b["doc_key"] = json!(if change == "doc_key" {
            "notes"
        } else {
            "notes2"
        });
        b["column"] = json!(if change == "column" { "note" } else { "note2" });
        f["attributes"].as_array_mut().unwrap().push(b);
    };
    let m = attr_err(|f| dup(f, "doc_key"));
    assert!(
        m.contains("demo.note2") && m.contains("doc_key notes is used twice"),
        "{m}"
    );
    let m = attr_err(|f| dup(f, "column"));
    assert!(
        m.contains("demo.note2") && m.contains("column note is used twice"),
        "{m}"
    );
}

#[test]
fn a_duplicate_attribute_key_is_refused() {
    let m = attr_err(|f| {
        let mut b = f["attributes"][0].clone();
        b["doc_key"] = json!("notes2");
        b["column"] = json!("note2");
        f["attributes"].as_array_mut().unwrap().push(b);
    });
    assert!(
        m.contains("demo.note") && m.contains("defined twice"),
        "{m}"
    );
}

#[test]
fn an_unknown_attribute_property_fails_the_schema() {
    let m = attr_err(|f| set(f, "bogus", json!(1)));
    assert!(m.contains("bogus") || m.contains("attributes"), "{m}");
}

// ---------------------------------------------------------------------------------------------- name_field

/// The demo spec with a text field on the item record, a table of it and a reference by name.
fn named() -> Vec<(&'static str, Value)> {
    with(super::tests::demo(), "fields.json", |f| {
        f["schema_version"] = json!("0.1.11");
        f["records"][1]["size"] = json!(10);
        f["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.item.name", "record": "demo.item", "offset": 2, "size": 8,
            "type": "ascii", "kind": "decoded", "doc_key": "name"
        })));
        f["tables"] = json!([marks(json!({
            "key": "demo.items", "path": "items", "record": "demo.item", "identity": "position"
        }))]);
        f["references"] = json!([marks(json!({
            "key": "demo.r_count", "field": "demo.head.count", "path": "head.count", "table": "demo.items",
            "none": [255], "on_delete": "clear", "name_field": "demo.item.name"
        }))]);
    })
}

fn name_err(edit: impl FnOnce(&mut Value)) -> String {
    err(build(with(named(), "fields.json", edit)))
}

#[test]
fn a_reference_with_a_name_field_loads() {
    let s = build(named()).expect("loads");
    assert_eq!(
        s.reference("demo.r_count").unwrap().name_field.as_deref(),
        Some("demo.item.name")
    );
}

#[test]
fn a_name_field_that_is_not_a_field_of_the_target_record_is_refused() {
    let m = name_err(|f| f["references"][0]["name_field"] = json!("demo.head.magic"));
    assert!(
        m.contains("demo.r_count") && m.contains("not a field of the target record"),
        "{m}"
    );
    let m = name_err(|f| f["references"][0]["name_field"] = json!("demo.nope"));
    assert!(m.contains("demo.r_count"), "{m}");
}

#[test]
fn a_name_field_that_does_not_decode_to_a_string_is_refused() {
    let m = name_err(|f| f["fields"][5]["type"] = json!("u16le"));
    assert!(
        m.contains("demo.r_count") && m.contains("does not decode to a string"),
        "{m}"
    );
}

#[test]
fn a_name_field_on_a_list_valued_reference_is_refused() {
    let m = name_err(|f| f["fields"][3]["count"] = json!(1));
    assert!(m.contains("demo.r_count"), "{m}");
}
