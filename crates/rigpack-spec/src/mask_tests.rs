//! Unit tests of the keyed masks (schema 0.1.13). Each refusal has its own test and the message names the field keys of
//! the declaration.

use serde_json::{json, Value};

use super::tests::{build, err, marks, with};
use crate::{MaskFunction, Spec};

fn field(key: &str, offset: usize, size: usize, ty: &str, extra: Value) -> Value {
    let mut v = json!({"key": key, "record": "demo.item", "offset": offset, "size": size, "type": ty,
        "kind": "decoded", "doc_key": key.rsplit('.').next().unwrap()});
    if let Value::Object(m) = extra {
        for (k, x) in m {
            v[k] = x;
        }
    }
    marks(v)
}

/// The demo spec with a record `demo.item` of 24 bytes: the text `demo.item.a` (8 bytes), its 4-byte seed `.sa`, the
/// bytes `demo.item.b` (2) with a 2-byte seed `.sb`, a flag `.f` and a second seed-like field `.s3` of 3 bytes.
fn files() -> Vec<(&'static str, Value)> {
    with(super::tests::demo(), "fields.json", |f| {
        f["schema_version"] = json!("0.1.13");
        f["records"][1]["size"] = json!(24);
        let fields = f["fields"].as_array_mut().unwrap();
        for x in [
            field("demo.item.a", 0, 8, "ascii", json!({"chars": 8})),
            field("demo.item.sa", 8, 4, "bytes", json!({})),
            field("demo.item.b", 12, 4, "bytes", json!({})),
            field("demo.item.sb", 16, 2, "bytes", json!({})),
            field("demo.item.f", 18, 1, "flag", json!({"mask": "0x01"})),
            field("demo.item.s3", 19, 3, "bytes", json!({})),
            field("demo.item.s9", 22, 2, "bytes", json!({})),
        ] {
            fields.push(x);
        }
        f["masks"] = json!([
            {"field": "demo.item.a", "seed": "demo.item.sa", "function": "xor_lcg32"},
            {"field": "demo.item.b", "seed": "demo.item.sb", "function": "xor_repeat"},
        ]);
    })
}

fn mask_err(edit: impl FnOnce(&mut Value)) -> String {
    err(build(with(files(), "fields.json", edit)))
}

fn names(msg: &str, a: &str, b: &str) {
    assert!(msg.contains(a), "{msg}");
    assert!(msg.contains(b), "{msg}");
}

#[test]
fn masks_load_and_answer_lookups() {
    let s: Spec = build(files()).expect("loads");
    assert_eq!(s.masks.len(), 2);
    let m = s.mask_of_field("demo.item.a").unwrap();
    assert_eq!(m.seed, "demo.item.sa");
    assert_eq!(m.function, MaskFunction::XorLcg32);
    assert!(s.mask_of_field("demo.item.sa").is_none());
    assert_eq!(s.masks_of_record("demo.item").count(), 2);
    assert_eq!(s.masks_of_record("demo.head").count(), 0);
    assert!(build(super::tests::demo()).unwrap().masks.is_empty());
}

#[test]
fn a_dictionary_of_schema_0_1_12_without_masks_still_loads() {
    let f = with(super::tests::demo(), "fields.json", |f| {
        f["schema_version"] = json!("0.1.12");
    });
    build(f).expect("loads");
}

#[test]
fn an_unknown_masked_field_is_refused() {
    let m = mask_err(|f| f["masks"][0]["field"] = json!("demo.item.nope"));
    names(&m, "demo.item.nope", "demo.item.sa");
}

#[test]
fn an_unknown_seed_field_is_refused() {
    let m = mask_err(|f| f["masks"][0]["seed"] = json!("demo.item.nope"));
    names(&m, "demo.item.a", "demo.item.nope");
}

#[test]
fn a_seed_field_outside_the_record_is_refused() {
    let m = mask_err(|f| f["masks"][0]["seed"] = json!("demo.head.count"));
    names(&m, "demo.item.a", "demo.head.count");
    assert!(m.contains("outside the record"), "{m}");
}

#[test]
fn a_seed_that_overlaps_the_masked_field_is_refused() {
    let m = mask_err(|f| {
        let fields = f["fields"].as_array_mut().unwrap();
        let i = fields
            .iter()
            .position(|x| x["key"] == "demo.item.sa")
            .unwrap();
        fields[i]["offset"] = json!(6);
    });
    names(&m, "demo.item.a", "demo.item.sa");
    assert!(m.contains("overlaps"), "{m}");
}

#[test]
fn a_masked_bit_field_is_refused() {
    let m = mask_err(|f| f["masks"][0]["field"] = json!("demo.item.f"));
    names(&m, "demo.item.f", "demo.item.sa");
    assert!(m.contains("whole bytes"), "{m}");
}

#[test]
fn a_seed_that_is_not_whole_bytes_is_refused() {
    let m = mask_err(|f| f["masks"][0]["seed"] = json!("demo.item.f"));
    names(&m, "demo.item.a", "demo.item.f");
}

#[test]
fn the_seed_width_follows_the_function() {
    let ok = |width: usize, function: &str| {
        build(with(files(), "fields.json", |f| {
            let fields = f["fields"].as_array_mut().unwrap();
            let i = fields
                .iter()
                .position(|x| x["key"] == "demo.item.sb")
                .unwrap();
            fields[i]["size"] = json!(width);
            // the seed field s3 and s9 move out of the way
            f["masks"][1]["function"] = json!(function);
            f["records"][1]["size"] = json!(64);
            for x in f["fields"].as_array_mut().unwrap() {
                if ["demo.item.f", "demo.item.s3", "demo.item.s9"]
                    .contains(&x["key"].as_str().unwrap())
                {
                    x["offset"] = json!(40 + x["offset"].as_u64().unwrap());
                }
            }
        }))
    };
    for w in [1, 2, 8] {
        ok(w, "xor_repeat").unwrap_or_else(|e| panic!("{w}: {e}"));
    }
    let m = err(ok(9, "xor_repeat"));
    names(&m, "demo.item.b", "demo.item.sb");
    assert!(m.contains("9 bytes"), "{m}");
    ok(4, "xor_lcg32").expect("4 bytes");
    for w in [3, 5] {
        let m = err(ok(w, "xor_lcg32"));
        names(&m, "demo.item.b", "demo.item.sb");
    }
}

#[test]
fn a_seed_field_that_is_not_of_type_bytes_is_refused() {
    let m = mask_err(|f| {
        let fields = f["fields"].as_array_mut().unwrap();
        let i = fields
            .iter()
            .position(|x| x["key"] == "demo.item.sa")
            .unwrap();
        fields[i]["type"] = json!("u32le");
    });
    names(&m, "demo.item.a", "demo.item.sa");
}

#[test]
fn a_field_masked_twice_is_refused() {
    let m = mask_err(|f| {
        f["masks"].as_array_mut().unwrap().push(json!(
            {"field": "demo.item.a", "seed": "demo.item.s9", "function": "xor_repeat"}
        ));
    });
    names(&m, "demo.item.a", "demo.item.s9");
    assert!(m.contains("masked twice"), "{m}");
}

#[test]
fn a_seed_used_by_two_masks_is_refused() {
    let m = mask_err(|f| {
        f["masks"].as_array_mut().unwrap().push(json!(
            {"field": "demo.item.s3", "seed": "demo.item.sa", "function": "xor_lcg32"}
        ));
    });
    names(&m, "demo.item.s3", "demo.item.sa");
    assert!(m.contains("two masks"), "{m}");
}

#[test]
fn a_seed_that_is_itself_masked_is_refused() {
    let m = mask_err(|f| {
        f["masks"].as_array_mut().unwrap().push(json!(
            {"field": "demo.item.sa", "seed": "demo.item.s9", "function": "xor_repeat"}
        ));
    });
    names(&m, "demo.item.sa", "demo.item.a");
    assert!(m.contains("itself masked"), "{m}");
}

#[test]
fn the_error_never_contains_a_value() {
    let m = mask_err(|f| f["masks"][0]["seed"] = json!("demo.item.nope"));
    assert!(!m.contains("xor"), "{m}");
}

#[test]
fn a_seed_field_without_a_doc_key_is_refused() {
    let m = mask_err(|f| {
        let fields = f["fields"].as_array_mut().unwrap();
        let i = fields
            .iter()
            .position(|x| x["key"] == "demo.item.sa")
            .unwrap();
        fields[i].as_object_mut().unwrap().remove("doc_key");
    });
    names(&m, "demo.item.a", "demo.item.sa");
    assert!(m.contains("doc_key"), "{m}");
}
