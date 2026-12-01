//! The per-model access declaration (schema 0.3.24, capability P43): the loader's rules on protocol values.

use rigpack_pack_toyclone::toyclone_spec;
use rigpack_spec::ModelStatus;
use serde_json::{json, Value};

use crate::testkit::demo_json;
use crate::{ProtoError, Protocol};

fn base(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = Value::from("0.3.24");
    edit(&mut v);
    Protocol::from_value(&v)
}

fn entries(list: Value) -> Result<Protocol, ProtoError> {
    base(|v| v["model_access"] = list)
}

fn message(e: ProtoError) -> String {
    match e {
        ProtoError::Spec { step, message } => format!("{step}: {message}"),
        other => other.to_string(),
    }
}

#[test]
fn a_protocol_without_the_declaration_allows_every_model_on_both_paths() {
    let p = base(|_| {}).unwrap();
    assert!(p.model_access().is_empty());
    assert_eq!(p.model_access().allowances("TC1A"), (true, true));
    assert_eq!(p.model_access().allowances("anything"), (true, true));
}

#[test]
fn an_entry_sets_the_two_allowances_of_its_model_and_leaves_the_others() {
    let p = entries(json!([
        {"model": "TC1A", "read": true, "write": false, "doc": "read only"},
        {"model": "TC1B", "read": false, "write": false}
    ]))
    .unwrap();
    let a = p.model_access();
    assert!(!a.is_empty());
    assert_eq!(a.allowances("TC1A"), (true, false));
    assert_eq!(a.allowances("TC1B"), (false, false));
    assert_eq!(a.allowances("TC1C"), (true, true));
    assert_eq!(a.models(), ["TC1A", "TC1B"]);
    let access = a.access("TC1A", ModelStatus::Unverified);
    assert_eq!(
        (access.status, access.read, access.write),
        (ModelStatus::Unverified, true, false)
    );
}

#[test]
fn a_model_listed_twice_is_refused_and_named() {
    let e = entries(json!([
        {"model": "TC1A", "read": true, "write": true},
        {"model": "TC1A", "read": true, "write": false}
    ]))
    .unwrap_err();
    let m = message(e);
    assert!(
        m.contains("model_access") && m.contains("TC1A") && m.contains("twice"),
        "{m}"
    );
}

#[test]
fn an_entry_that_allows_the_write_but_not_the_read_is_refused() {
    let e = entries(json!([{"model": "TC1B", "read": false, "write": true}])).unwrap_err();
    let m = message(e);
    assert!(m.contains("TC1B") && m.contains("backup read"), "{m}");
}

#[test]
fn the_declaration_needs_the_schema_version_that_introduced_it() {
    let e = base(|v| {
        v["schema_version"] = Value::from("0.3.23");
        v["model_access"] = json!([{"model": "TC1A", "read": true, "write": true}]);
    })
    .unwrap_err();
    assert!(message(e).contains("0.3.24"));
}

#[test]
fn a_misshapen_entry_does_not_follow_the_schema() {
    assert!(entries(json!([{"model": "TC1A", "read": true}])).is_err());
    assert!(entries(json!([{"model": "TC1A", "read": true, "write": true, "x": 1}])).is_err());
}

#[test]
fn a_model_outside_the_pack_is_refused_and_named_when_the_spec_is_known() {
    let spec = toyclone_spec();
    let ok = entries(json!([{"model": "TC1A", "read": true, "write": true}])).unwrap();
    assert!(ok.check_models(spec).is_ok());
    let bad = entries(json!([{"model": "TC9Z", "read": true, "write": false}])).unwrap();
    let m = message(bad.check_models(spec).unwrap_err());
    assert!(
        m.contains("model_access") && m.contains("TC9Z") && m.contains("not a model of the pack"),
        "{m}"
    );
}
