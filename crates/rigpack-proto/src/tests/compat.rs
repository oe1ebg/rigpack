//! The model compatibility declaration (schema 0.3.25, capability P45): the loader's rules on protocol values.

use std::collections::BTreeMap;

use rigpack_pack_toyclone::toyclone_spec;
use serde_json::{json, Value};

use crate::testkit::demo_json;
use crate::{
    CompatKind, CompatOutcome, CompatSet, ModelPosition, ProtoError, Protocol, VariantSet,
};

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.25");
    v["model_compatibility"] = json!({
        "positions": [{"offset": 4, "size": 4}, {"offset": 20, "size": 2}],
        "pairs": [
            {"image": "TC1E", "radio": "TC1A", "outcome": "write_as_is"},
            {"image": "TC1F", "radio": "TC1A", "outcome": "convert", "conversion": "image_scaled",
             "params": {"offset_scale": 1}},
        ],
    });
    edit(&mut v);
    Protocol::from_value(&v)
}

fn refused(r: Result<Protocol, ProtoError>, text: &str) {
    let e = r.err().unwrap_or_else(|| panic!("{text}: loaded"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message }
            if step.starts_with("model_compatibility") && (message.contains(text) || step.contains(text))),
        "{text}: {e}"
    );
}

fn declared(edit: impl FnOnce(&mut Value)) -> CompatSet {
    with(edit).unwrap().compat().clone()
}

#[test]
fn a_dictionary_without_the_section_has_an_empty_set() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.compat().is_empty());
    assert!(p.compat().pairs().is_empty() && p.compat().positions().is_empty());
    assert!(p.compat().planned_for("TC1E").is_empty());
}

#[test]
fn a_valid_section_loads_and_returns_the_pairs_in_declaration_order() {
    let set = declared(|_| {});
    assert_eq!(
        set.positions(),
        [
            ModelPosition { offset: 4, size: 4 },
            ModelPosition {
                offset: 20,
                size: 2
            }
        ]
    );
    let order: Vec<(&str, &str)> = set
        .pairs()
        .iter()
        .map(|p| (p.image.as_str(), p.radio.as_str()))
        .collect();
    assert_eq!(order, [("TC1E", "TC1A"), ("TC1F", "TC1A")]);
    assert_eq!(set.pairs()[0].outcome, CompatOutcome::WriteAsIs);
    assert_eq!(
        set.pairs()[1].outcome,
        CompatOutcome::Convert {
            conversion: "image_scaled".to_string(),
            params: BTreeMap::from([("offset_scale".to_string(), 1)]),
        }
    );
    assert_eq!(set.models(), ["TC1A", "TC1E", "TC1F"]);
    assert!(!set.is_empty());
}

#[test]
fn pairs_are_directed_and_the_dry_run_lists_the_pairs_of_an_image_model() {
    let set = declared(|_| {});
    assert!(set.pair("TC1E", "TC1A").is_some());
    assert!(set.pair("TC1A", "TC1E").is_none());
    let planned = set.planned_for("TC1F");
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].radio, "TC1A");
    assert_eq!(planned[0].kind, CompatKind::Convert);
    assert_eq!(planned[0].conversion.as_deref(), Some("image_scaled"));
    let plain = set.planned_for("TC1E");
    assert_eq!(plain[0].kind, CompatKind::WriteAsIs);
    assert_eq!(plain[0].conversion, None);
    assert!(set.planned_for("TC1A").is_empty());
    assert_eq!(CompatKind::SameModel.name(), "same-model");
    assert_eq!(CompatKind::Variant.name(), "variant");
    assert_eq!(CompatKind::WriteAsIs.name(), "write-as-is");
    assert_eq!(CompatKind::Convert.name(), "convert");
}

#[test]
fn the_texts_at_the_positions_are_trimmed_and_a_transfer_moves_only_the_positions() {
    let set = declared(|_| {});
    let mut image = vec![0x11u8; 24];
    image[4..8].copy_from_slice(b"AB\0 ");
    image[20..22].copy_from_slice(b"  ");
    assert_eq!(set.texts(&image), [b"AB".to_vec(), Vec::new()]);
    // a position past the end of a short image yields the bytes that exist
    assert_eq!(set.texts(&image[..6]), [b"AB".to_vec(), Vec::new()]);
    let backup = vec![0x22u8; 24];
    let out = set.transfer(&image, &backup);
    for (i, b) in out.iter().enumerate() {
        let moved = (4..8).contains(&i) || (20..22).contains(&i);
        assert_eq!(*b, if moved { 0x22 } else { image[i] }, "byte {i}");
    }
    // a position that does not fit an image is left as it is
    assert_eq!(set.transfer(&image[..6], &backup), image[..6].to_vec());
}

#[test]
fn a_schema_version_below_0_3_25_refuses_the_section() {
    refused(with(|v| v["schema_version"] = json!("0.3.24")), "0.3.25");
}

#[test]
fn pairs_without_a_position_are_refused() {
    refused(
        with(|v| v["model_compatibility"]["positions"] = json!([])),
        "without a model-string position",
    );
}

#[test]
fn an_empty_section_is_an_empty_set() {
    let set = declared(|v| v["model_compatibility"] = json!({"positions": [], "pairs": []}));
    assert!(set.is_empty());
}

#[test]
fn a_position_of_size_0_or_an_overlap_is_refused_and_named() {
    refused(
        with(|v| v["model_compatibility"]["positions"] = json!([{"offset": 4, "size": 0}])),
        "offset 4 has size 0",
    );
    refused(
        with(|v| {
            v["model_compatibility"]["positions"] =
                json!([{"offset": 4, "size": 4}, {"offset": 7, "size": 2}])
        }),
        "overlaps",
    );
    // adjacent positions do not overlap
    declared(|v| {
        v["model_compatibility"]["positions"] =
            json!([{"offset": 4, "size": 4}, {"offset": 8, "size": 2}])
    });
}

#[test]
fn a_pair_of_one_model_or_listed_twice_is_refused_and_named() {
    refused(
        with(|v| {
            v["model_compatibility"]["pairs"] =
                json!([{"image": "TC1E", "radio": "TC1E", "outcome": "write_as_is"}])
        }),
        "twice",
    );
    refused(
        with(|v| {
            v["model_compatibility"]["pairs"] = json!([
                {"image": "TC1E", "radio": "TC1A", "outcome": "write_as_is"},
                {"image": "TC1E", "radio": "TC1A", "outcome": "write_as_is"}
            ])
        }),
        "listed twice",
    );
    // the reverse direction is a pair of its own
    let set = declared(|v| {
        v["model_compatibility"]["pairs"] = json!([
            {"image": "TC1E", "radio": "TC1A", "outcome": "write_as_is"},
            {"image": "TC1A", "radio": "TC1E", "outcome": "write_as_is"}
        ])
    });
    assert_eq!(set.pairs().len(), 2);
}

#[test]
fn a_pair_that_is_a_declared_variant_pair_is_refused_in_either_order() {
    for (a, b) in [("TC1E", "TC1A"), ("TC1A", "TC1E")] {
        let r = with(|v| {
            v["schema_version"] = json!("0.3.25");
            v["variant_set"] = json!({
                "fields": [{"key": "band", "evidence": "?", "source": ["capture"], "doc": "Made up."}],
                "pairs": [{"models": [a, b], "fields": ["band"], "evidence": "?", "source": ["capture"], "doc": "Made up."}],
            });
        });
        refused(r, "also a declared variant pair");
    }
}

#[test]
fn the_shape_of_each_outcome_is_checked() {
    refused(
        with(|v| {
            v["model_compatibility"]["pairs"] = json!([{"image": "TC1E", "radio": "TC1A",
                "outcome": "write_as_is", "conversion": "image_scaled"}])
        }),
        "carries no conversion",
    );
    refused(
        with(|v| {
            v["model_compatibility"]["pairs"] = json!([{"image": "TC1E", "radio": "TC1A",
                "outcome": "write_as_is", "params": {}}])
        }),
        "carries no conversion",
    );
    // the schema refuses an unknown outcome; a convert pair without a conversion is refused by the schema or the
    // loader
    for pair in [
        json!({"image": "TC1E", "radio": "TC1A", "outcome": "refuse"}),
        json!({"image": "TC1E", "radio": "TC1A", "outcome": "convert"}),
    ] {
        let e = with(|v| v["model_compatibility"]["pairs"] = json!([pair]))
            .err()
            .unwrap();
        let text = e.to_string();
        assert!(
            text.contains("protocol.json") || text.contains("needs a conversion"),
            "{e}"
        );
    }
}

fn check_spec(edit: impl FnOnce(&mut CompatSet)) -> Result<(), ProtoError> {
    let mut set = declared(|_| {});
    edit(&mut set);
    set.check_spec(toyclone_spec())
}

fn spec_refused(r: Result<(), ProtoError>, text: &str) {
    let e = r.err().unwrap_or_else(|| panic!("{text}: accepted"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message }
            if step.starts_with("model_compatibility") && message.contains(text)),
        "{text}: {e}"
    );
}

fn convert_with(conversion: &str, params: &[(&str, i64)]) -> CompatSet {
    let set = declared(|_| {});
    CompatSet::new(
        set.positions().to_vec(),
        vec![crate::CompatPair {
            image: "TC1F".to_string(),
            radio: "TC1A".to_string(),
            outcome: CompatOutcome::Convert {
                conversion: conversion.to_string(),
                params: params.iter().map(|(k, v)| (k.to_string(), *v)).collect(),
            },
        }],
    )
}

#[test]
fn the_pairs_of_the_toyclone_set_pass_the_spec_checks() {
    check_spec(|_| {}).unwrap();
}

#[test]
fn a_model_that_is_not_a_model_of_the_pack_is_refused_and_named() {
    let set = CompatSet::new(
        vec![ModelPosition { offset: 4, size: 4 }],
        vec![crate::CompatPair {
            image: "TC1E".to_string(),
            radio: "NOPE".to_string(),
            outcome: CompatOutcome::WriteAsIs,
        }],
    );
    spec_refused(set.check_spec(toyclone_spec()), "\"NOPE\" is not a model");
}

#[test]
fn a_convert_pair_must_name_a_fitting_rule_with_exactly_its_params() {
    convert_with("image_scaled", &[("offset_scale", 4)])
        .check_spec(toyclone_spec())
        .unwrap();
    spec_refused(
        convert_with("no_such_rule", &[]).check_spec(toyclone_spec()),
        "not a rule of the pack",
    );
    // a rule whose source is another format than its target
    spec_refused(
        convert_with("container_from_image", &[]).check_spec(toyclone_spec()),
        "not an image format to itself",
    );
    spec_refused(
        convert_with("image_scaled", &[]).check_spec(toyclone_spec()),
        "needs the parameter \"offset_scale\"",
    );
    spec_refused(
        convert_with("image_scaled", &[("offset_scale", 1), ("extra", 2)])
            .check_spec(toyclone_spec()),
        "declares no parameter \"extra\"",
    );
    for out in [0, 5] {
        spec_refused(
            convert_with("image_scaled", &[("offset_scale", out)]).check_spec(toyclone_spec()),
            "outside the rule's range",
        );
    }
}

#[test]
fn a_set_built_in_code_is_checked_by_the_same_rules() {
    let pair = |i: &str, r: &str| crate::CompatPair {
        image: i.to_string(),
        radio: r.to_string(),
        outcome: CompatOutcome::WriteAsIs,
    };
    let no_variants = VariantSet::default();
    assert!(CompatSet::default().check(&no_variants).is_ok());
    let ok = CompatSet::new(
        vec![ModelPosition { offset: 0, size: 4 }],
        vec![pair("A", "B")],
    );
    assert!(ok.check(&no_variants).is_ok());
    let none = CompatSet::new(vec![], vec![pair("A", "B")]);
    assert!(none.check(&no_variants).is_err());
}

#[test]
fn the_toypacket_pack_declares_no_section_and_gets_an_empty_set() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.compat().is_empty());
}
