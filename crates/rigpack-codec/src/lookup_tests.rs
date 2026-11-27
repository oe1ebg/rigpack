//! Unit tests of the lookup module against the demo pack of the testkit (data-free). The synthetic packs' protocol
//! entries and verdicts are covered by the conformance cases and the tests of `rigpack-conformance`.

use serde_json::{json, Value};

use rigpack_spec::Error;

use crate::lookup::*;
use crate::testkit::DEMO;
use crate::Kit;

static KIT: Kit = Kit::new(&[&DEMO]);

fn request<T: std::fmt::Debug>(r: crate::Result<T>) -> String {
    match r {
        Err(Error::Request(m)) => m,
        other => panic!("expected a request error, got {other:?}"),
    }
}

#[test]
fn a_key_hits_exactly_and_ignores_case() {
    let r = dict_lookup(&KIT, "Demo.Mode", None, None).unwrap();
    assert_eq!(r["count"], 1);
    assert_eq!(r["entries"][0]["dictionary"], "demo/enums");
    assert_eq!(r["entries"][0]["section"], "enums");
    assert_eq!(r["entries"][0]["entry"]["key"], "demo.mode");
    let none = dict_lookup(&KIT, "demo.mod", None, None).unwrap();
    assert_eq!(none, json!({"count": 0, "entries": []}));
}

#[test]
fn an_identifier_field_hits_too() {
    // a check rule is found by its code and by its key; a model by its code
    let r = dict_lookup(&KIT, "structure", None, None).unwrap();
    let places: Vec<(&str, &str)> = r["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["dictionary"].as_str().unwrap(),
                e["section"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(r["count"], 4);
    // alphabetical sections within a file: codes before rules
    assert_eq!(places[0], ("demo/check", "codes"));
    assert!(places[1..].iter().all(|p| *p == ("demo/check", "rules")));
    let m = dict_lookup(&KIT, "d1", None, None).unwrap();
    assert_eq!(m["entries"][0]["section"], "models");
}

#[test]
fn an_empty_key_and_an_unknown_pack_are_request_errors() {
    assert!(request(dict_lookup(&KIT, "  ", None, None)).contains("empty"));
    assert!(request(dict_lookup(&KIT, "x", None, Some("nope"))).contains("nope"));
    assert!(request(dict_search(&KIT, "x", None, Some("nope"))).contains("nope"));
    assert!(request(dict_search(&KIT, " \t", None, None)).contains("no words"));
}

#[test]
fn the_limit_is_clamped_and_counts_stay_whole() {
    for (limit, shown) in [
        (Some(0), 1),
        (Some(-5), 1),
        (Some(1), 1),
        (Some(500), 4),
        (None, 4),
    ] {
        let r = dict_lookup(&KIT, "structure", limit, None).unwrap();
        assert_eq!(r["count"], 4, "{limit:?}");
        assert_eq!(r["entries"].as_array().unwrap().len(), shown, "{limit:?}");
    }
    let s = dict_search(&KIT, "demo", Some(2), Some("demo")).unwrap();
    assert_eq!(s["shown"], 2);
    assert!(s["total"].as_u64().unwrap() > 2);
    assert_eq!(s["hits"].as_array().unwrap().len(), 2);
    let all = dict_search(&KIT, "demo", Some(1000), None).unwrap();
    assert_eq!(all["shown"], all["total"]);
    assert_eq!(DEFAULT_LIMIT, 50);
}

#[test]
fn a_search_needs_every_word_in_the_key_name_or_doc() {
    let one = dict_search(&KIT, "DEMO.LEVEL", None, None).unwrap();
    assert!(one["total"].as_u64().unwrap() >= 1);
    let two = dict_search(&KIT, "demo level reference", None, None).unwrap();
    assert!(two["total"].as_u64().unwrap() >= 1);
    assert!(two["total"].as_u64() <= one["total"].as_u64());
    let hit = &two["hits"][0];
    assert_eq!(hit["key"], "demo.level");
    assert_eq!(hit["dictionary"], "demo/fields");
    assert_eq!(hit["section"], "references");
    assert!(hit["doc"].as_str().unwrap().contains("reference"));
    let none = dict_search(&KIT, "demo zzzzzz", None, None).unwrap();
    assert_eq!(none, json!({"total": 0, "shown": 0, "hits": []}));
    // a hit without a key shows its identifier field
    let m = dict_search(&KIT, "d2", None, None).unwrap();
    assert_eq!(m["hits"][0]["key"], "D2");
}

#[test]
fn files_are_visited_in_the_fixed_order() {
    let r = dict_search(&KIT, "demo", Some(200), None).unwrap();
    let order: Vec<&str> = r["hits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| h["dictionary"].as_str().unwrap())
        .collect();
    let rank = |d: &str| {
        FILES
            .iter()
            .position(|f| format!("demo/{}", f.trim_end_matches(".json")) == d)
            .unwrap()
    };
    assert!(order.windows(2).all(|w| rank(w[0]) <= rank(w[1])));
    assert!(order.contains(&"demo/fields") && order.contains(&"demo/enums"));
}

#[test]
fn every_identifier_row_names_a_field_of_its_schema() {
    for (file, section, field) in IDENTIFIERS {
        let schema_name = rigpack_spec::schema::DICTIONARY_SCHEMAS
            .iter()
            .find(|(f, _)| *f == file)
            .unwrap()
            .1;
        let text = rigpack_spec::schema::schema(schema_name)
            .unwrap()
            .to_string();
        assert!(text.contains(&format!("\"{section}\"")), "{file} {section}");
        assert!(text.contains(&format!("\"{field}\"")), "{file} {field}");
    }
}

#[test]
fn the_versions_come_from_the_embedded_files() {
    let v = spec_version(&KIT).unwrap();
    assert_eq!(v["kit_version"], env!("CARGO_PKG_VERSION"));
    let versions: Value =
        serde_json::from_str(include_str!("../../../spec/schema/versions.json")).unwrap();
    let schemas = v["schemas"].as_object().unwrap();
    assert_eq!(
        schemas.len(),
        versions["schemas"].as_object().unwrap().len()
    );
    for (name, row) in versions["schemas"].as_object().unwrap() {
        assert_eq!(schemas[name], row["version"], "{name}");
    }
    let api: Value =
        serde_json::from_str(include_str!("../../../spec/dictionary/binding_api.json")).unwrap();
    assert_eq!(v["binding_api_version"], api["schema_version"]);
    assert_eq!(v["packs"].as_array().unwrap().len(), 1);
    let d = crate::Pack::descriptor(&DEMO);
    assert_eq!(v["packs"][0]["id"], "demo");
    assert_eq!(v["packs"][0]["display_name"], d["display_name"]);
    assert_eq!(v["packs"][0]["schema_version"], d["schema_version"]);
    assert_eq!(v["packs"][0]["spec_version"], d["spec_version"]);
}

fn verdicts(pack: &str, frame: &[u8]) -> Option<Result<(Value, Value), String>> {
    assert_eq!(pack, "demo");
    let v = |r: &str| json!({"verdict": "denied", "reason": r, "rule": null, "opt_in": null, "bound": null});
    match frame {
        [0xff] => None,
        [0xee] => Some(Err("gate broken".to_string())),
        _ => Some(Ok((v("not_admitted"), v("deny")))),
    }
}

#[test]
fn a_hex_frame_gets_the_verdicts_of_the_callback() {
    let d = command_describe(&KIT, "demo", "0a0b", &verdicts).unwrap();
    assert_eq!(d["pack"], "demo");
    assert_eq!(d["code"], "0a0b");
    assert_eq!(d["command"], Value::Null);
    assert_eq!(d["read_path"]["reason"], "not_admitted");
    assert_eq!(d["write_path"]["reason"], "deny");
    assert!(d.get("note").is_none());
    let n = command_describe(&KIT, "demo", "ff", &verdicts).unwrap();
    assert!(n.get("read_path").is_none());
    assert_eq!(n["note"], NO_RADIO_ENTRY);
    match command_describe(&KIT, "demo", "ee", &verdicts) {
        Err(Error::Spec(m)) => assert_eq!(m, "gate broken"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn other_input_is_a_request_error() {
    assert!(request(command_describe(&KIT, "nope", "0a", &verdicts)).contains("nope"));
    for bad in ["", "0A", "abc", "xyz", "demo.mode"] {
        assert!(
            request(command_describe(&KIT, "demo", bad, &verdicts)).contains("hex"),
            "{bad}"
        );
    }
}
