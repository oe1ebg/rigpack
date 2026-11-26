//! Unit tests of the edit API against the demo pack of the testkit (data-free). The demo image holds a fixed list of
//! two channels, so an add cannot build here; the synthetic packs' conformance cases cover creation byte for byte.

use serde_json::{json, Value};

use rigpack_spec::Error;

use crate::check::codes;
use crate::edit_api::*;
use crate::testkit::{demo_image, DEMO};
use crate::{ExportMode, ExportOptions, Kit, Parsed};

static KIT: Kit = Kit::new(&[&DEMO]);

fn parsed() -> Parsed {
    let mut b = demo_image();
    b[18] = 1;
    KIT.parse(&b).unwrap()
}

fn lossless(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Lossless,
    })
    .unwrap()
}

fn request_error<T: std::fmt::Debug>(r: crate::Result<T>) -> String {
    match r {
        Err(Error::Request(m)) => m,
        other => panic!("expected a request error, got {other:?}"),
    }
}

fn again(o: &Outcome) -> Parsed {
    KIT.parse(o.bytes.as_ref().expect("bytes")).unwrap()
}

#[test]
fn lists_are_the_tables_of_the_dictionary() {
    let l = channel_lists(&KIT, "demo").unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].list, "demo.channels");
    assert_eq!(l[0].path, "channels");
    assert_eq!(l[0].address, "position");
    assert_eq!(l[0].fixed_size, None);
    assert!(l[0].create && l[0].delete);
    assert!(request_error(channel_lists(&KIT, "nope")).contains("nope"));
}

#[test]
fn channels_get_gives_entries_and_columns() {
    let p = parsed();
    let g = channels_get(&KIT, &p, "demo.channels").unwrap();
    assert_eq!(g.pack, "demo");
    assert_eq!(g.count, 2);
    assert_eq!(g.entries.len(), 2);
    assert_eq!(g.entries[1]["slot"], 1);
    let mode = g.columns.iter().find(|c| c.key == "mode").unwrap();
    assert!(mode.choices.as_ref().unwrap().len() > 1);
    assert!(g.columns.iter().all(|c| !c.read_only));
    let m = request_error(channels_get(&KIT, &p, "other"));
    assert!(m.contains("demo.channels"), "{m}");
    let json = serde_json::to_value(&g).unwrap();
    assert_eq!(json["columns"][0]["type"], "utf16le");
}

#[test]
fn channels_set_changes_fields_in_place_and_leaves_the_input() {
    let p = parsed();
    let before = lossless(&p);
    let bytes = p.bytes().to_vec();
    let skip = !before["channels"][1]["skip"].as_bool().unwrap();
    let r = channels_set(
        &KIT,
        &p,
        "demo.channels",
        1,
        &json!({"name": "Zed", "skip": skip}),
    )
    .unwrap();
    assert!(r.outcome.applied && !r.created);
    let mut changed = r.changed.clone();
    changed.sort();
    assert_eq!(changed, ["name", "skip"]);
    let kept = channels_set(&KIT, &p, "demo.channels", 1, &json!({"skip": !skip})).unwrap();
    assert!(kept.changed.is_empty());
    let q = again(&r.outcome);
    assert_eq!(lossless(&q)["channels"][1]["name"], "Zed");
    assert_eq!(
        r.outcome.document.as_ref().unwrap()["channels"][1]["name"],
        "Zed"
    );
    assert_eq!(lossless(&p), before);
    assert_eq!(p.bytes(), bytes.as_slice());
    // nothing to change: the entries stay, and the derived values are recomputed as after any edit
    let same = channels_set(&KIT, &p, "demo.channels", 0, &json!({})).unwrap();
    assert!(same.changed.is_empty());
    let doc = same.outcome.document.unwrap();
    assert_eq!(doc["channels"], before["channels"]);
    assert_eq!(before["settings"]["limit"], 50, "the input is stale");
    assert_eq!(doc["settings"]["limit"], 2);
}

#[test]
fn invalid_sets_are_request_errors() {
    let p = parsed();
    let set = |v: Value| channels_set(&KIT, &p, "demo.channels", 0, &v);
    assert!(request_error(set(json!({"nope": 1}))).contains("nope"));
    assert!(request_error(set(json!({"name": 5}))).contains("name"));
    let m = request_error(set(json!({"mode": "no such mode"})));
    assert!(m.contains("choices"), "{m}");
    assert!(request_error(set(json!(3))).contains("not an object"));
    assert!(request_error(channels_set(&KIT, &p, "x", 0, &json!({}))).contains("x"));
    // a new entry: the slot is the end of the list, and every key needs a value
    assert!(request_error(channels_set(&KIT, &p, "demo.channels", 5, &json!({}))).contains("end"));
    assert!(
        request_error(channels_set(&KIT, &p, "demo.channels", -1, &json!({}))).contains("negative")
    );
    assert!(
        request_error(channels_set(&KIT, &p, "demo.channels", 2, &json!({})))
            .contains("needs a value")
    );
}

#[test]
fn a_new_entry_goes_through_the_edit_and_a_pack_that_cannot_hold_it_says_so() {
    let p = parsed();
    let mut e = lossless(&p)["channels"][0].clone();
    let o = e.as_object_mut().unwrap();
    o.remove("index");
    let m = request_error(channels_set(&KIT, &p, "demo.channels", 2, &e));
    assert!(m.contains("does not build"), "{m}");
}

#[test]
fn channels_delete_refuses_by_the_rules_and_validates_the_request() {
    let p = parsed();
    let r = channels_delete(&KIT, &p, "demo.channels", &[1]).unwrap();
    assert!(!r.outcome.applied);
    assert_eq!(r.removed, 0);
    assert!(r.outcome.document.is_none() && r.outcome.bytes.is_none());
    assert_eq!(r.outcome.findings[0].code, codes::MIN_LIVE);
    assert!(request_error(channels_delete(&KIT, &p, "demo.channels", &[])).contains("no slots"));
    assert!(request_error(channels_delete(&KIT, &p, "demo.channels", &[1, 1])).contains("twice"));
    assert!(request_error(channels_delete(&KIT, &p, "demo.channels", &[9])).contains("not a live"));
}

#[test]
fn settings_get_gives_field_data_and_values() {
    let p = parsed();
    let all = settings_get(&KIT, &p, None).unwrap();
    assert_eq!(all.setting, None);
    let keys: Vec<&str> = all.settings.iter().map(|s| s.field.key.as_str()).collect();
    assert!(keys.contains(&"title") && keys.contains(&"level") && keys.contains(&"limit"));
    let level = all
        .settings
        .iter()
        .find(|s| s.field.key == "level")
        .unwrap();
    assert_eq!(level.value, 1);
    let limit = all
        .settings
        .iter()
        .find(|s| s.field.key == "limit")
        .unwrap();
    assert!(limit.field.read_only);
    let one = settings_get(&KIT, &p, Some("level")).unwrap();
    assert_eq!(one.setting.as_deref(), Some("level"));
    assert_eq!(one.settings.len(), 1);
    let m = request_error(settings_get(&KIT, &p, Some("nope")));
    assert!(m.contains("nope"));
    let json = serde_json::to_value(&one).unwrap();
    assert_eq!(json["settings"][0]["value"], 1);
}

#[test]
fn settings_set_changes_one_setting() {
    let p = parsed();
    let r = settings_set(&KIT, &p, "title", &json!("New")).unwrap();
    assert!(r.outcome.applied);
    assert_eq!(r.new, "New");
    assert_ne!(r.old, r.new);
    assert_eq!(lossless(&again(&r.outcome))["settings"]["title"], "New");
    // a reference to a live entry, and the "none" value
    assert!(
        settings_set(&KIT, &p, "level", &json!(0))
            .unwrap()
            .outcome
            .applied
    );
    assert!(
        settings_set(&KIT, &p, "level", &json!(255))
            .unwrap()
            .outcome
            .applied
    );
}

#[test]
fn a_reference_that_names_no_live_entry_is_refused_with_a_finding() {
    let p = parsed();
    let r = settings_set(&KIT, &p, "level", &json!(7)).unwrap();
    assert!(!r.outcome.applied);
    assert!(r.outcome.document.is_none());
    let f = &r.outcome.findings[0];
    assert_eq!(f.code, codes::DANGLING_REFERENCE);
    assert!(f.offset.is_some());
    assert!(!f.region.is_empty());
}

#[test]
fn invalid_setting_requests_are_errors() {
    let p = parsed();
    assert!(request_error(settings_set(&KIT, &p, "nope", &json!(1))).contains("nope"));
    assert!(request_error(settings_set(&KIT, &p, "limit", &json!(1))).contains("read-only"));
    assert!(request_error(settings_set(&KIT, &p, "title", &json!(1))).contains("kind"));
}

#[test]
fn a_document_becomes_a_parsed_file_and_must_be_lossless() {
    let p = parsed();
    let doc = lossless(&p);
    let again = parsed_document(&KIT, &doc, None);
    // the demo document has a redacted secret: it needs the original file
    let m = match again {
        Err(Error::Document(m)) => m,
        other => panic!("expected a document error, got {other:?}"),
    };
    assert!(m.contains("redacted"), "{m}");
    let q = parsed_document(&KIT, &doc, Some(p.bytes())).unwrap();
    assert_eq!(q.bytes(), p.bytes());
    assert!(parsed_document(&KIT, &json!(3), None).is_err());
    assert!(parsed_document(&KIT, &doc, Some(&[1, 2, 3])).is_err());
}
