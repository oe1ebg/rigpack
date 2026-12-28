//! Unit tests of the table edits against the demo pack of the testkit (data-free): `demo.channels` is a position
//! table with `min_live` 1, `settings.level` names a channel (255 is none, a delete clears it) and `settings.limit` is
//! the derived count of the channels.

use serde_json::{json, Value};

use rigpack_spec::Error;

use crate::check::{codes, Severity};
use crate::edit::{Edit, EditOutcome, Engine, Locator};
use crate::testkit::{demo_image, DEMO};
use crate::{ExportMode, ExportOptions, Kit, Parsed};

static KIT: Kit = Kit::new(&[&DEMO]);

/// The demo image with `level` naming a channel and a stale `limit`.
fn image(level: u8) -> Vec<u8> {
    let mut b = demo_image();
    b[18] = level;
    // the copy of the header at the end is unaffected: level is in the settings
    b
}

fn parsed(level: u8) -> Parsed {
    KIT.parse(&image(level)).unwrap()
}

fn lossless(p: &Parsed) -> Value {
    p.export(ExportOptions {
        mode: ExportMode::Lossless,
    })
    .unwrap()
}

fn channel(p: &Parsed, name: &str) -> Value {
    let mut e = lossless(p)["channels"][0].clone();
    e["name"] = json!(name);
    e.as_object_mut().unwrap().remove("index");
    e
}

fn applied(p: &Parsed, edits: &[Edit]) -> crate::Applied {
    match KIT.edit(p, edits).unwrap() {
        EditOutcome::Applied(a) => a,
        EditOutcome::Refused(f) => panic!("refused: {f:?}"),
    }
}

fn error(p: &Parsed, edits: &[Edit]) -> String {
    match KIT.edit(p, edits) {
        Err(Error::Request(m)) => m,
        other => panic!("expected a request error, got {other:?}"),
    }
}

fn add(table: &str, at: Option<usize>, entry: Value) -> Edit {
    Edit::Add {
        table: table.into(),
        at,
        entry,
    }
}

fn delete(index: usize) -> Edit {
    Edit::Delete {
        table: "demo.channels".into(),
        index,
    }
}

#[test]
fn an_empty_edit_list_gives_the_input_bytes_and_keeps_stale_derived_values() {
    let p = parsed(1);
    let a = applied(&p, &[]);
    assert_eq!(a.bytes, image(1));
    assert_eq!(lossless(&p)["settings"]["limit"], 50, "limit is stale");
    assert_eq!(a.document["settings"]["limit"], 50);
}

/// The engine on a document of three channels, without a build (the demo image has a fixed list of two).
fn engine_doc(level: i64) -> Value {
    json!({
        "channels": [{"index": 0, "name": "A"}, {"index": 1, "name": "B"}, {"index": 2, "name": "C"}],
        "settings": {"level": level, "limit": 50},
    })
}

fn run(doc: Value, edits: &[Edit]) -> Value {
    let spec = crate::testkit::demo_spec();
    let loc = Locator::new(spec, &[]);
    let mut e = Engine::new(spec, doc, &loc);
    for x in edits {
        e.apply(x).unwrap();
        assert!(e.findings.is_empty(), "{:?}", e.findings);
    }
    e.recompute().unwrap();
    e.doc
}

#[test]
fn an_add_renumbers_the_reference_and_recomputes_the_derived_count() {
    let doc = run(
        engine_doc(1),
        &[add("demo.channels", Some(0), json!({"name": "N"}))],
    );
    assert_eq!(doc["settings"]["level"], 2, "channel 1 is now at 2");
    assert_eq!(doc["settings"]["limit"], 4);
    assert_eq!(doc["channels"][0]["index"], 0);
    assert_eq!(doc["channels"][3]["index"], 3);
    let doc = run(
        engine_doc(1),
        &[add("demo.channels", None, json!({"name": "N"}))],
    );
    assert_eq!(
        doc["settings"]["level"], 1,
        "an add at the end renumbers nothing"
    );
}

#[test]
fn a_delete_clears_the_reference_to_it_and_a_none_value_survives_every_edit() {
    let doc = run(engine_doc(1), &[delete(1)]);
    assert_eq!(doc["settings"]["level"], 255);
    assert_eq!(doc["settings"]["limit"], 2);
    assert_eq!(doc["channels"][1]["name"], "C");
    assert_eq!(doc["channels"][1]["index"], 1);
    let doc = run(engine_doc(2), &[delete(0)]);
    assert_eq!(doc["settings"]["level"], 1, "a later channel moves down");
    let doc = run(
        engine_doc(255),
        &[
            delete(0),
            add("demo.channels", Some(0), json!({})),
            Edit::Move {
                table: "demo.channels".into(),
                from: 0,
                to: 2,
            },
        ],
    );
    assert_eq!(doc["settings"]["level"], 255, "none is never renumbered");
}

#[test]
fn a_move_follows_the_reference() {
    let p = parsed(1);
    let a = applied(
        &p,
        &[Edit::Move {
            table: "demo.channels".into(),
            from: 1,
            to: 0,
        }],
    );
    assert_eq!(a.document["settings"]["level"], 0);
    assert_eq!(a.document["channels"][0]["index"], 0);
}

#[test]
fn a_delete_below_min_live_is_refused_with_a_finding_and_no_bytes() {
    let p = parsed(255);
    let before = p.bytes().to_vec();
    let EditOutcome::Refused(f) = KIT.edit(&p, &[delete(0)]).unwrap() else {
        panic!("the delete must be refused");
    };
    assert_eq!(f.len(), 1);
    assert_eq!(f[0].code, codes::MIN_LIVE);
    assert_eq!(f[0].severity, Severity::Error);
    assert_eq!(f[0].region, "demo_image.channels");
    assert_eq!(f[0].offset, Some(28));
    assert_eq!(p.bytes(), before, "the input is unchanged");
}

#[test]
fn invalid_requests_are_errors_that_name_the_table_and_never_hold_a_secret() {
    let p = parsed(1);
    let secret = "1234";
    let bad = [
        vec![Edit::Delete {
            table: "nope".into(),
            index: 0,
        }],
        vec![delete(9)],
        vec![add("demo.channels", Some(9), channel(&p, "X"))],
        vec![add("demo.channels", None, json!([]))],
        vec![Edit::Move {
            table: "demo.channels".into(),
            from: 0,
            to: 5,
        }],
    ];
    for edits in bad {
        let m = error(&p, &edits);
        assert!(m.contains(edits[0].table()), "{m}");
        assert!(!m.contains(secret), "{m}");
    }
    // a refused edit as well: no finding holds a secret
    let EditOutcome::Refused(f) = KIT.edit(&parsed(255), &[delete(0)]).unwrap() else {
        panic!("refused");
    };
    assert!(f.iter().all(|f| !f.message.contains(secret)));
}

#[test]
fn a_move_keeps_the_secrets_and_the_bytes_round_trip() {
    let p = parsed(1);
    let a = applied(
        &p,
        &[Edit::Move {
            table: "demo.channels".into(),
            from: 0,
            to: 1,
        }],
    );
    let again = KIT.parse(&a.bytes).unwrap();
    assert_eq!(again.secrets().len(), p.secrets().len());
    assert_eq!(KIT.build(&again).unwrap(), a.bytes);
    assert_eq!(a.document["settings"]["level"], 0);
}

#[test]
fn an_edit_from_json_reads_the_three_kinds_and_refuses_the_rest() {
    let e = Edit::from_json(&json!({"op": "move", "table": "t", "from": 1, "to": 2})).unwrap();
    assert_eq!(
        e,
        Edit::Move {
            table: "t".into(),
            from: 1,
            to: 2
        }
    );
    assert!(Edit::from_json(&json!({"op": "delete", "table": "t", "index": 3})).is_ok());
    assert!(Edit::from_json(&json!({"op": "add", "table": "t", "entry": {}})).is_ok());
    assert!(Edit::from_json(&json!({"op": "swap", "table": "t"})).is_err());
    assert!(Edit::from_json(&json!({"op": "delete"})).is_err());
}

// ---------------------------------------------------------------------------------------------- record order (F29)

#[test]
fn the_locator_points_at_the_stored_record_that_holds_the_logical_entry() {
    use crate::dump::View;
    use std::borrow::Cow;
    let mut region = rigpack_spec::Region {
        key: "demo_image.inner".into(),
        format: "demo_image".into(),
        layouts: vec!["image".into()],
        offset: 10,
        size: 24,
        kind: "decoded".into(),
        name: "Inner".into(),
        record: Some("demo.rec".into()),
        count: Some(6),
        parent: None,
        raw_in: vec![],
        size_rule: None,
        doc_name: None,
        vendor_name: None,
        copy_of: None,
        secret: false,
        doc_form: None,
        volatile: None,
        record_order: Some(rigpack_spec::RecordOrder { reverse_first: 4 }),
        authority: None,
        copy_transform: None,
        links: None,
        in_use: None,
    };
    let view = |r: &rigpack_spec::Region| View {
        format: "demo_image".into(),
        layout: "image".into(),
        bytes: Cow::Owned(vec![0; 40]),
        base: 100,
        replaces: None,
        note: None,
        derived: true,
        regions: Some(vec![r.clone()]),
    };
    let spec = crate::testkit::demo_spec();
    let loc = Locator::new(spec, &[view(&region)]);
    // stride 4: entry 0 is stored record 3, entry 3 is record 0, entry 4 stays
    assert_eq!(
        loc.field("demo.rec", 0, 1),
        Some((100 + 10 + 3 * 4 + 1, "demo_image.inner".into()))
    );
    assert_eq!(loc.field("demo.rec", 3, 0).unwrap().0, 110);
    assert_eq!(loc.field("demo.rec", 4, 0).unwrap().0, 110 + 16);
    region.record_order = None;
    let plain = Locator::new(spec, &[view(&region)]);
    assert_eq!(plain.field("demo.rec", 0, 1).unwrap().0, 111);
}

// ------------------------------------------------------------------------------------------------ batch and set

fn batch(doc: Value, edits: &[Edit]) -> (Value, Vec<crate::Finding>) {
    let spec = crate::testkit::demo_spec();
    let loc = Locator::new(spec, &[]);
    let before = doc.clone();
    let mut e = Engine::new(spec, doc, &loc);
    e.capacity.insert("demo.channels".into(), 4);
    e.apply_batch(edits, &before).unwrap();
    (e.doc, e.findings)
}

fn set_entry(index: usize, values: Value) -> Edit {
    Edit::Set {
        target: crate::edit::SetTarget::Entry {
            table: "demo.channels".into(),
            index,
        },
        values: values.as_object().unwrap().clone(),
    }
}

fn set_record(path: &str, values: Value) -> Edit {
    Edit::Set {
        target: crate::edit::SetTarget::Record {
            path: path.into(),
            record: None,
        },
        values: values.as_object().unwrap().clone(),
    }
}

#[test]
fn a_set_changes_fields_in_place_and_leaves_the_rest_of_the_entry() {
    let doc = run(
        engine_doc(1),
        &[
            set_entry(1, json!({"name": "Bee"})),
            set_record("settings", json!({"limit": 9})),
        ],
    );
    assert_eq!(doc["channels"][1]["name"], "Bee");
    assert_eq!(doc["channels"][1]["index"], 1);
    assert_eq!(doc["channels"][0]["name"], "A");
}

#[test]
fn a_set_on_a_place_that_does_not_exist_is_an_error_that_names_it() {
    let spec = crate::testkit::demo_spec();
    let loc = Locator::new(spec, &[]);
    let mut e = Engine::new(spec, engine_doc(1), &loc);
    let err = e.apply(&set_entry(7, json!({"name": "x"}))).unwrap_err();
    assert!(err.to_string().contains("demo.channels"), "{err}");
    let err = e
        .apply(&set_record("settings", json!({"nokey": 1})))
        .unwrap_err();
    assert!(err.to_string().contains("settings.nokey"), "{err}");
}

#[test]
fn a_batch_checks_a_reference_against_its_result_not_after_each_edit() {
    // the reference names a channel that a later add of the same batch creates
    let (doc, findings) = batch(
        engine_doc(1),
        &[
            add("demo.channels", None, json!({"name": "D"})),
            set_record("settings", json!({"level": 3})),
        ],
    );
    assert!(findings.is_empty(), "{findings:?}");
    assert_eq!(doc["settings"]["level"], 3);
    // the same reference without the add has no target
    let (_, findings) = batch(
        engine_doc(1),
        &[set_record("settings", json!({"level": 3}))],
    );
    assert!(
        findings.iter().any(|f| f.code == codes::DANGLING_REFERENCE),
        "{findings:?}"
    );
}

#[test]
fn a_batch_that_leaves_a_reference_without_a_target_is_refused_with_the_finding() {
    let (_, findings) = batch(
        engine_doc(1),
        &[set_record("settings", json!({"level": 9}))],
    );
    assert!(
        findings.iter().any(|f| f.code == codes::DANGLING_REFERENCE),
        "{findings:?}"
    );
}

#[test]
fn a_batch_checks_the_limits_of_a_table_against_its_result() {
    // an add over the capacity followed by a delete is within the capacity at the end
    let full = json!({
        "channels": (0..4).map(|i| json!({"index": i, "name": "X"})).collect::<Vec<_>>(),
        "settings": {"level": 255, "limit": 4},
    });
    let (doc, findings) = batch(
        full.clone(),
        &[add("demo.channels", None, json!({"name": "N"})), delete(0)],
    );
    assert!(findings.is_empty(), "{findings:?}");
    assert_eq!(doc["channels"].as_array().unwrap().len(), 4);
    let (_, findings) = batch(full, &[add("demo.channels", None, json!({"name": "N"}))]);
    assert!(
        findings.iter().any(|f| f.code == codes::TABLE_FULL),
        "{findings:?}"
    );
    // a delete below min_live is refused when the batch ends
    let (_, findings) = batch(engine_doc(255), &[delete(0), delete(0)]);
    assert!(
        findings.iter().any(|f| f.code == codes::MIN_LIVE),
        "{findings:?}"
    );
}

// ---------------------------------------------------------------------------------------------- places of entries

fn path(p: &[&str]) -> Vec<String> {
    p.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn the_engine_tracks_the_entry_that_each_place_of_the_result_comes_from() {
    let spec = crate::testkit::demo_spec();
    let loc = Locator::new(spec, &[]);
    let mut e = Engine::new(spec, engine_doc(1), &loc);
    assert!(
        e.origins().is_empty(),
        "a table that no edit shifted is not tracked"
    );
    e.apply(&delete(0)).unwrap();
    assert_eq!(e.origins()["demo.channels"], vec![Some(1), Some(2)]);
    e.apply(&add("demo.channels", Some(1), json!({"name": "N"})))
        .unwrap();
    assert_eq!(e.origins()["demo.channels"], vec![Some(1), None, Some(2)]);
    e.apply(&Edit::Move {
        table: "demo.channels".into(),
        from: 0,
        to: 2,
    })
    .unwrap();
    assert_eq!(e.origins()["demo.channels"], vec![None, Some(2), Some(1)]);
    // the document before, at the places of the result: an added entry is null
    let before = engine_doc(1);
    let aligned = e.aligned(&before);
    assert_eq!(aligned["channels"][0], Value::Null);
    assert_eq!(aligned["channels"][1]["name"], "C");
    assert_eq!(aligned["channels"][2]["name"], "B");
}

#[test]
fn a_path_follows_the_entry_that_shifts_and_goes_with_a_removed_entry() {
    use crate::edit::{shifted, Shift};
    let list = path(&["channels"]);
    let at = |p: &[&str], s: Shift| shifted(&path(p), &list, s);
    assert_eq!(
        at(&["channels", "2", "x"], Shift::Remove(0)),
        Some(path(&["channels", "1", "x"]))
    );
    assert_eq!(at(&["channels", "0", "x"], Shift::Remove(0)), None);
    assert_eq!(
        at(&["channels", "1"], Shift::Insert(1)),
        Some(path(&["channels", "2"]))
    );
    assert_eq!(
        at(&["channels", "0"], Shift::Insert(1)),
        Some(path(&["channels", "0"]))
    );
    assert_eq!(
        at(&["channels", "0"], Shift::Move { from: 0, to: 2 }),
        Some(path(&["channels", "2"]))
    );
    assert_eq!(
        at(&["channels", "2"], Shift::Move { from: 0, to: 2 }),
        Some(path(&["channels", "1"]))
    );
    assert_eq!(
        at(&["settings", "level"], Shift::Remove(0)),
        Some(path(&["settings", "level"]))
    );
}
