//! The variant set: the soft model mismatch declarations (schema 0.3.12, capability P34).

use serde_json::{json, Value};

use crate::testkit::demo_json;
use crate::variant::{PlannedVariant, VariantPair, VariantSet};
use crate::{ProtoError, Protocol};

fn mark(mut v: Value) -> Value {
    v["evidence"] = json!("?");
    v["source"] = json!(["capture"]);
    v["doc"] = json!("Made up.");
    v
}

fn field(key: &str) -> Value {
    mark(json!({"key": key}))
}

fn pair(a: &str, b: &str, fields: &[&str]) -> Value {
    mark(json!({"models": [a, b], "fields": fields}))
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.12");
    v["variant_set"] = json!({
        "fields": [field("band"), field("power")],
        "pairs": [pair("M1", "M2", &["band"]), pair("M3", "M1", &["band", "power"])],
    });
    edit(&mut v);
    Protocol::from_value(&v)
}

fn refused(r: Result<Protocol, ProtoError>, text: &str) {
    let e = r.err().unwrap_or_else(|| panic!("{text}: loaded"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message } if step == "variant_set" && message.contains(text)),
        "{text}: {e}"
    );
}

#[test]
fn a_dictionary_without_the_section_has_an_empty_set() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.11");
    let p = Protocol::from_value(&v).unwrap();
    assert!(p.variants().is_empty() && p.variants().fields().is_empty());
    assert_eq!(*p.variants(), VariantSet::default());
}

#[test]
fn a_declared_set_loads_and_answers_pairs_in_either_order() {
    let p = with(|_| {}).unwrap();
    let s = p.variants();
    assert_eq!(s.fields(), ["band", "power"]);
    assert_eq!(s.pairs().len(), 2);
    assert!(!s.is_empty());
    assert_eq!(s.pair_fields("M1", "M2").unwrap(), ["band"]);
    assert_eq!(s.pair_fields("M2", "M1").unwrap(), ["band"]);
    assert_eq!(s.pair_fields("M3", "M1").unwrap(), ["band", "power"]);
    assert_eq!(s.pair_fields("M2", "M3"), None);
    assert_eq!(s.pair_fields("M1", "M1"), None);
    assert_eq!(s.pair_fields("M1", "M9"), None);
}

#[test]
fn the_variants_of_a_model_list_every_other_model_with_its_fields() {
    let p = with(|_| {}).unwrap();
    let s = p.variants();
    assert_eq!(
        s.variants_of("M1"),
        vec![
            PlannedVariant {
                model: "M2".into(),
                fields: vec!["band".into()]
            },
            PlannedVariant {
                model: "M3".into(),
                fields: vec!["band".into(), "power".into()]
            },
        ]
    );
    assert_eq!(s.variants_of("M2").len(), 1);
    assert_eq!(s.variants_of("M2")[0].model, "M1");
    assert!(s.variants_of("M9").is_empty());
}

#[test]
fn the_loader_refuses_each_malformed_set() {
    refused(
        with(|v| v["variant_set"]["fields"] = json!([field("band"), field("band")])),
        "listed twice",
    );
    refused(
        with(|v| v["variant_set"]["pairs"] = json!([pair("M1", "M1", &["band"])])),
        "twice",
    );
    refused(
        with(|v| {
            v["variant_set"]["pairs"] =
                json!([pair("M1", "M2", &["band"]), pair("M2", "M1", &["power"])])
        }),
        "is listed twice",
    );
    refused(
        with(|v| {
            v["variant_set"]["pairs"] =
                json!([pair("M1", "M2", &["band"]), pair("M1", "M2", &["band"])])
        }),
        "is listed twice",
    );
    refused(
        with(|v| v["variant_set"]["pairs"] = json!([pair("M1", "M2", &[])])),
        "no variant field",
    );
    refused(
        with(|v| v["variant_set"]["pairs"] = json!([pair("M1", "M2", &["colour"])])),
        "does not declare",
    );
}

#[test]
fn a_pair_of_other_than_two_models_is_refused_by_the_loader() {
    refused(
        with(|v| {
            v["variant_set"]["pairs"] = json!([mark(
                json!({"models": ["M1", "M2", "M3"], "fields": ["band"]})
            )])
        }),
        "3 models",
    );
}

#[test]
fn a_set_built_in_code_is_checked_by_the_same_rules() {
    let ok = VariantSet::new(
        vec!["band".into()],
        vec![VariantPair {
            models: ["A".into(), "B".into()],
            fields: vec!["band".into()],
        }],
    );
    ok.check().unwrap();
    let bad = VariantSet::new(vec!["band".into()], vec![]);
    bad.check().unwrap();
    assert!(bad.is_empty());
    let dup = VariantSet::new(
        vec!["band".into()],
        vec![
            VariantPair {
                models: ["A".into(), "B".into()],
                fields: vec!["band".into()],
            },
            VariantPair {
                models: ["B".into(), "A".into()],
                fields: vec!["band".into()],
            },
        ],
    );
    assert!(dup.check().is_err());
}

#[test]
fn the_default_driver_pack_set_is_empty() {
    assert!(VariantSet::default().pairs().is_empty());
}
