//! The loader checks of the table `name` (ADR 0048, fields schema 1.3.0).

use serde_json::{json, Value};

use super::*;
use crate::TableDef;

/// A table `demo.named` over the record `demo.named` with these fields: `name` and `alt` (text), `num` (u16le),
/// `bcd` (packed BCD), `bits`, `on` (flag), `raw` (bytes), `lines` (text with a count) and `pass` (secret text); and a
/// reference to the table.
fn named(version: &'static str, edit: impl FnOnce(&mut Value)) -> Vec<(&'static str, Value)> {
    with(with_rules(), "fields.json", |f| {
        f["schema_version"] = json!(version);
        f["records"].as_array_mut().unwrap().push(marks(
            json!({"key": "demo.named", "name": "Named", "size": 40}),
        ));
        let field = |key: &str, offset: usize, size: usize, ty: &str, extra: Value| {
            let mut v = json!({
                "key": format!("demo.named.{key}"), "record": "demo.named", "offset": offset, "size": size,
                "type": ty, "kind": "decoded", "doc_key": key
            });
            for (k, x) in extra.as_object().unwrap() {
                v[k] = x.clone();
            }
            marks(v)
        };
        let list = f["fields"].as_array_mut().unwrap();
        list.push(field("name", 0, 4, "ascii", json!({})));
        list.push(field("alt", 4, 4, "utf8", json!({})));
        list.push(field("num", 8, 2, "u16le", json!({})));
        list.push(field("bcd", 10, 2, "bcd_le", json!({})));
        list.push(field("bits", 12, 1, "bits", json!({"mask": "0x0F"})));
        list.push(field("on", 13, 1, "flag", json!({"mask": "0x01"})));
        list.push(field("raw", 14, 2, "bytes", json!({})));
        list.push(field("lines", 16, 8, "ascii", json!({"count": 2})));
        list.push(field("pass", 24, 4, "ascii", json!({"secret": true})));
        list.push(field("wide", 28, 4, "utf16le", json!({})));
        f["tables"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.named_items", "path": "named", "record": "demo.named", "identity": "position"
        })));
        edit(f);
    })
}

fn declare(name: Value) -> impl FnOnce(&mut Value) {
    move |f| f["tables"][1]["name"] = name
}

fn refused(name: Value, words: &[&str]) {
    let e = err(build(named("1.3.0", declare(name.clone()))));
    for w in words {
        assert!(e.contains(w), "{name}: {w}: {e}");
    }
    assert!(e.contains("demo.named_items"), "{e}");
}

fn table_of(spec: &crate::Spec) -> &TableDef {
    spec.table("demo.named_items").unwrap()
}

#[test]
fn a_name_loads_with_and_without_a_substitute() {
    let s = build(named("1.3.0", declare(json!({"field": "demo.named.name"})))).unwrap();
    let n = table_of(&s).name.as_ref().unwrap();
    assert_eq!(
        (n.field.as_str(), n.substitute.as_deref()),
        ("demo.named.name", None)
    );
    for sub in [
        "demo.named.alt",
        "demo.named.num",
        "demo.named.bcd",
        "demo.named.bits",
        "demo.named.wide",
    ] {
        let s = build(named(
            "1.3.0",
            declare(json!({"field": "demo.named.name", "substitute": sub})),
        ))
        .unwrap();
        let n = table_of(&s).name.as_ref().unwrap();
        assert_eq!(n.substitute.as_deref(), Some(sub));
    }
    // a table without `name` loads as before
    let s = build(named("1.3.0", |_| {})).unwrap();
    assert!(table_of(&s).name.is_none());
    assert!(build(named("1.2.0", |_| {})).is_ok());
}

#[test]
fn an_unknown_foreign_or_keyless_field_is_refused_for_both_keys() {
    for key in ["field", "substitute"] {
        let decl = |v: &str| {
            let mut d = json!({"field": "demo.named.name", "substitute": "demo.named.alt"});
            d[key] = json!(v);
            d
        };
        refused(
            decl("demo.named.nope"),
            &[key, "demo.named.nope", "unknown"],
        );
        refused(
            decl("demo.item.v"),
            &[key, "demo.item.v", "not a field of the record"],
        );
        let mut d = json!({"field": "demo.named.name", "substitute": "demo.named.num"});
        let target = d[key].as_str().unwrap().to_owned();
        d[key] = json!(target);
        let e = err(build(with(
            named("1.3.0", declare(d)),
            "fields.json",
            |f| {
                let field = f["fields"]
                    .as_array_mut()
                    .unwrap()
                    .iter_mut()
                    .find(|x| x["key"] == target.as_str())
                    .unwrap();
                field.as_object_mut().unwrap().remove("doc_key");
            },
        )));
        assert!(
            e.contains("no document key") && e.contains(key) && e.contains(&target),
            "{e}"
        );
    }
}

#[test]
fn a_wrong_type_is_refused() {
    // `field` must be text; a number, a flag, bytes are not
    for bad in ["demo.named.num", "demo.named.on", "demo.named.raw"] {
        refused(json!({"field": bad}), &["field", bad, "not text"]);
    }
    // `substitute` is text or a number; a flag, a bitmap or bytes are not
    for bad in ["demo.named.on", "demo.named.raw"] {
        refused(
            json!({"field": "demo.named.name", "substitute": bad}),
            &["substitute", bad, "neither text nor a number"],
        );
    }
    let e = err(build(named("1.3.0", |f| {
        f["tables"][1]["name"] = json!({"field": "demo.named.name", "substitute": "demo.named.bm"});
        f["fields"].as_array_mut().unwrap().push(marks(json!({
            "key": "demo.named.bm", "record": "demo.named", "offset": 32, "size": 2, "type": "bitmap",
            "kind": "decoded", "doc_key": "bm"
        })));
    })));
    assert!(
        e.contains("substitute") && e.contains("demo.named.bm"),
        "{e}"
    );
}

#[test]
fn a_pack_registered_type_with_an_integer_like_name_is_no_number() {
    for (ty, size) in [("u12le", 2), ("s7", 1)] {
        let e = err(build(named("1.3.0", |f| {
            f["tables"][1]["name"] =
                json!({"field": "demo.named.name", "substitute": "demo.named.odd"});
            f["fields"].as_array_mut().unwrap().push(marks(json!({
                "key": "demo.named.odd", "record": "demo.named", "offset": 32, "size": size, "type": ty,
                "kind": "decoded", "doc_key": "odd"
            })));
        })));
        assert!(
            e.contains("substitute demo.named.odd") && e.contains("neither text nor a number"),
            "{ty}: {e}"
        );
    }
}

#[test]
fn a_secret_field_is_refused_for_both_keys_without_a_value() {
    refused(
        json!({"field": "demo.named.pass"}),
        &["field", "demo.named.pass", "secret"],
    );
    refused(
        json!({"field": "demo.named.name", "substitute": "demo.named.pass"}),
        &["substitute", "demo.named.pass", "secret"],
    );
}

#[test]
fn a_field_with_a_count_is_refused_for_both_keys() {
    refused(
        json!({"field": "demo.named.lines"}),
        &["field", "demo.named.lines", "count"],
    );
    refused(
        json!({"field": "demo.named.name", "substitute": "demo.named.lines"}),
        &["substitute", "demo.named.lines", "count"],
    );
}

#[test]
fn the_same_key_twice_is_refused() {
    refused(
        json!({"field": "demo.named.name", "substitute": "demo.named.name"}),
        &["same key", "demo.named.name"],
    );
}

// ------------------------------------------------------------------------------------------- name_field of a reference

fn referring(name_field: &'static str, name: Option<Value>) -> Vec<(&'static str, Value)> {
    named("1.3.0", move |f| {
        if let Some(n) = name {
            f["tables"][1]["name"] = n;
        }
        f["references"][0]["table"] = json!("demo.named_items");
        f["references"][0]["name_field"] = json!(name_field);
    })
}

#[test]
fn a_name_field_that_differs_from_the_table_name_is_refused() {
    let e = err(build(referring(
        "demo.named.alt",
        Some(json!({"field": "demo.named.name"})),
    )));
    assert!(
        e.contains("demo.r_count")
            && e.contains("demo.named_items")
            && e.contains("demo.named.alt")
            && e.contains("differs"),
        "{e}"
    );
}

#[test]
fn an_equal_name_field_or_none_at_all_loads() {
    let s = build(referring(
        "demo.named.name",
        Some(json!({"field": "demo.named.name", "substitute": "demo.named.num"})),
    ))
    .unwrap();
    assert_eq!(
        s.reference("demo.r_count").unwrap().name_field.as_deref(),
        Some("demo.named.name")
    );
    // the target table declares no `name`
    build(referring("demo.named.alt", None)).unwrap();
}

// ------------------------------------------------------------------------------------------------- schema version

#[test]
fn a_name_needs_schema_1_3_0() {
    let name = json!({"field": "demo.named.name"});
    let e = err(build(named("1.2.0", declare(name.clone()))));
    assert!(
        e.ends_with(
            "fields.json: demo.named_items uses name, which needs schema_version 1.3.0 (the file declares 1.2.0)"
        ),
        "{e}"
    );
    for version in ["1.3.0", "1.3.4"] {
        build(named(version, declare(name.clone()))).unwrap();
    }
}

#[test]
fn the_version_rules_of_the_1_2_0_properties_are_unchanged() {
    let e = err(build(with(named("1.1.0", |_| {}), "fields.json", |f| {
        f["tables"][0]["capacity"] = json!(6)
    })));
    assert!(e.contains("capacity") && e.contains("1.2.0"), "{e}");
    build(with(named("1.2.0", |_| {}), "fields.json", |f| {
        f["tables"][0]["capacity"] = json!(6)
    }))
    .unwrap();
}
