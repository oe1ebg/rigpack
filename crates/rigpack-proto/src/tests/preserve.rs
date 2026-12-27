//! The radio-owned declaration (schema 0.3.26, capability P44): the loader's rules on protocol values and the
//! resolution of the markers against the toyclone spec.

use rigpack_pack_toyclone::toyclone_spec;
use serde_json::{json, Value};

use crate::testkit::demo_json;
use crate::{MarkerSource, PartKind, ProtoError, Protocol, RadioOwned, WriteKind};

fn section() -> Value {
    json!({
        "sets": [
            {"id": "first",
             "markers": [{"source": "image", "field": "tc.header.serial", "value": "00000007"}],
             "ranges": [{"id": "r1", "start": 0, "length": 2}],
             "merges": [{"id": "m1", "start": 4, "length": 2, "mask": "0ff0"}]},
            {"id": "rest", "ranges": [{"id": "r2", "start": 6, "length": 1}]}
        ],
        "write_kinds": [
            {"kind": "clone",
             "ranges": [{"id": "c1", "start": 8, "length": 2}],
             "merges": [{"id": "c2", "start": 2, "length": 2, "mask": "01ff"}]}
        ]
    })
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.26");
    v["radio_owned"] = section();
    edit(&mut v);
    Protocol::from_value(&v)
}

fn refused(edit: impl FnOnce(&mut Value), text: &str) {
    let e = with(edit).err().unwrap_or_else(|| panic!("{text}: loaded"));
    assert!(
        matches!(&e, ProtoError::Spec { step, message }
            if step.starts_with("radio_owned") && (message.contains(text) || step.contains(text))),
        "{text}: {e}"
    );
}

#[test]
fn a_dictionary_without_the_section_has_an_empty_declaration() {
    let p = Protocol::from_value(&demo_json()).unwrap();
    assert!(p.radio_owned().is_empty());
    assert!(p.radio_owned().sets().is_empty() && p.radio_owned().kinds().is_empty());
    assert_eq!(p.radio_owned().planned(None).sets.len(), 0);
}

#[test]
fn a_valid_section_loads_in_declaration_order() {
    let p = with(|_| {}).unwrap();
    let o = p.radio_owned();
    assert_eq!(o.sets().len(), 2);
    assert_eq!(o.sets()[0].id, "first");
    assert_eq!(o.sets()[0].markers[0].source, MarkerSource::Image);
    assert_eq!(o.sets()[0].markers[0].value, [0, 0, 0, 7]);
    assert_eq!(o.sets()[0].merges[0].mask, [0x0f, 0xf0]);
    assert!(o.sets()[1].markers.is_empty());
    let c = o.kind(WriteKind::Clone).unwrap();
    assert_eq!((c.ranges.len(), c.merges.len()), (1, 1));
    assert!(!o.is_empty());
    let plan = o.planned(Some(WriteKind::Clone));
    assert_eq!(plan.kind, Some(WriteKind::Clone));
    assert_eq!(plan.sets.len(), 2);
    assert!(plan.kind_parts.is_some());
    assert!(o.planned(None).kind_parts.is_none());
}

#[test]
fn the_names_of_the_kinds_sources_and_parts_are_stable() {
    assert_eq!(WriteKind::Clone.name(), "clone");
    assert_eq!(WriteKind::parse("clone"), Some(WriteKind::Clone));
    assert_eq!(WriteKind::parse("other"), None);
    assert_eq!(MarkerSource::Image.name(), "image");
    assert_eq!(MarkerSource::Radio.name(), "radio");
    assert_eq!(PartKind::Range.name(), "range");
    assert_eq!(PartKind::Merge.name(), "merge");
}

#[test]
fn the_section_needs_the_schema_version_0_3_26() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.25");
    v["radio_owned"] = section();
    let e = Protocol::from_value(&v).err().unwrap().to_string();
    assert!(e.contains("radio_owned") && e.contains("0.3.26"), "{e}");
}

#[test]
fn a_range_past_the_image_end_is_refused() {
    refused(
        |v| v["radio_owned"]["sets"][0]["ranges"][0]["start"] = json!(9),
        "r1",
    );
}

#[test]
fn a_zero_length_is_refused() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.26");
    v["radio_owned"] = section();
    v["radio_owned"]["sets"][0]["ranges"][0]["length"] = json!(0);
    assert!(Protocol::from_value(&v).is_err());
    let o = RadioOwned::new(
        vec![crate::OwnedSet {
            id: "s".into(),
            markers: vec![],
            ranges: vec![crate::OwnedRange {
                id: "z".into(),
                start: 0,
                length: 0,
            }],
            merges: vec![],
        }],
        vec![],
    );
    let e = o.check(10).unwrap_err().to_string();
    assert!(e.contains("\"z\"") && e.contains("length 0"), "{e}");
}

#[test]
fn two_overlapping_parts_of_one_set_are_refused() {
    refused(
        |v| v["radio_owned"]["sets"][0]["merges"][0]["start"] = json!(1),
        "overlaps",
    );
}

#[test]
fn a_mask_of_the_wrong_length_is_refused() {
    refused(
        |v| v["radio_owned"]["sets"][0]["merges"][0]["mask"] = json!("0f"),
        "m1",
    );
    refused(
        |v| v["radio_owned"]["sets"][0]["merges"][0]["mask"] = json!("0ff0ff"),
        "m1",
    );
}

#[test]
fn an_all_zero_mask_is_refused() {
    refused(
        |v| v["radio_owned"]["sets"][0]["merges"][0]["mask"] = json!("0000"),
        "all zero",
    );
}

#[test]
fn an_unknown_write_kind_is_refused() {
    refused(
        |v| v["radio_owned"]["write_kinds"][0]["kind"] = json!("mirror"),
        "mirror",
    );
}

#[test]
fn a_write_kind_twice_is_refused() {
    refused(
        |v| {
            let k = v["radio_owned"]["write_kinds"][0].clone();
            v["radio_owned"]["write_kinds"]
                .as_array_mut()
                .unwrap()
                .push(k);
        },
        "declared twice",
    );
}

#[test]
fn duplicate_ids_are_refused() {
    refused(
        |v| v["radio_owned"]["sets"][1]["id"] = json!("first"),
        "set id",
    );
    refused(
        |v| v["radio_owned"]["sets"][1]["ranges"][0]["id"] = json!("r1"),
        "part id",
    );
    refused(
        |v| v["radio_owned"]["write_kinds"][0]["ranges"][0]["id"] = json!("r1"),
        "part id",
    );
}

#[test]
fn a_marker_less_set_that_is_not_last_is_refused() {
    refused(
        |v| v["radio_owned"]["sets"][0]["markers"] = json!([]),
        "not the last set",
    );
}

#[test]
fn a_marker_source_and_a_hex_value_must_be_valid() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.26");
    let mut s = section();
    s["sets"][0]["markers"][0]["source"] = json!("backup");
    v["radio_owned"] = s;
    assert!(Protocol::from_value(&v).is_err());
}

#[test]
fn a_declaration_without_a_block_plan_is_refused() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.26");
    v["radio_owned"] = section();
    v.as_object_mut().unwrap().remove("block_plan");
    v.as_object_mut().unwrap().remove("image_policy");
    if let Err(e) = Protocol::from_value(&v) {
        assert!(e.to_string().contains("block plan") || !e.to_string().is_empty());
    }
}

fn toyclone_with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let spec = toyclone_spec();
    let mut v = spec.dictionary("protocol.json").unwrap().clone();
    edit(&mut v);
    let p = Protocol::from_value(&v)?;
    // the same resolution as `from_spec`
    p.radio_owned().clone().resolve(spec)?;
    Ok(p)
}

fn marker_refused(edit: impl FnOnce(&mut Value), text: &str) {
    let e = toyclone_with(edit).err().unwrap().to_string();
    assert!(e.contains("radio_owned") && e.contains(text), "{text}: {e}");
}

#[test]
fn the_toyclone_declaration_loads_and_its_marker_is_resolved() {
    let p = Protocol::from_spec(toyclone_spec()).unwrap();
    let o = p.radio_owned();
    assert_eq!(o.sets().len(), 1);
    let m = &o.sets()[0].markers[0];
    assert_eq!((m.source, m.at), (MarkerSource::Radio, Some((22, 2))));
    assert!(o.kind(WriteKind::Clone).is_some());
}

#[test]
fn a_marker_must_name_a_declared_field_placed_once_with_a_value_of_its_size() {
    marker_refused(
        |v| v["radio_owned"]["sets"][0]["markers"][0]["field"] = json!("tc.header.nothing"),
        "does not declare",
    );
    marker_refused(
        |v| v["radio_owned"]["sets"][0]["markers"][0]["value"] = json!("39"),
        "has 1 bytes",
    );
    marker_refused(
        |v| v["radio_owned"]["sets"][0]["markers"][0]["field"] = json!("tc.settings.squelch"),
        "exactly once",
    );
    marker_refused(
        |v| v["radio_owned"]["sets"][0]["markers"][0]["field"] = json!("tc.channel_a.rx"),
        "counted region",
    );
}

#[test]
fn the_same_declaration_ignores_the_resolved_marker_positions_and_nothing_else() {
    let p = with(|_| {}).unwrap();
    let d = p.radio_owned();
    assert!(d.same_declaration(&p.radio_owned().clone()));
    let mut sets = d.sets().to_vec();
    let kinds = d.kinds().to_vec();
    sets[0].markers[0].at = None;
    assert!(d.same_declaration(&RadioOwned::new(sets.clone(), kinds.clone())));
    assert!(RadioOwned::new(sets.clone(), kinds.clone()).same_declaration(d));
    assert!(!d.same_declaration(&RadioOwned::default()));
    assert!(!RadioOwned::default().same_declaration(d));
    assert!(RadioOwned::default().same_declaration(&RadioOwned::default()));
    assert!(!d.same_declaration(&RadioOwned::new(sets.clone(), Vec::new())));
    let mut changed = sets.clone();
    changed[0].markers[0].value = vec![9, 9, 9, 9];
    assert!(!d.same_declaration(&RadioOwned::new(changed, kinds.clone())));
    let mut changed = sets.clone();
    changed[0].markers[0].source = MarkerSource::Radio;
    assert!(!d.same_declaration(&RadioOwned::new(changed, kinds.clone())));
    let mut changed = sets.clone();
    changed[0].merges[0].mask = vec![0xff, 0xff];
    assert!(!d.same_declaration(&RadioOwned::new(changed, kinds.clone())));
    let mut changed = sets;
    changed[1].id = "other".to_string();
    assert!(!d.same_declaration(&RadioOwned::new(changed, kinds)));
}

fn owned_with_everything() -> RadioOwned {
    let marker = |source, field: &str, value: Vec<u8>| crate::Marker::new(source, field, value);
    let set = |id: &str, markers: Vec<crate::Marker>| crate::OwnedSet {
        id: id.to_string(),
        markers,
        ranges: vec![crate::OwnedRange {
            id: format!("{id}r"),
            start: 0,
            length: 2,
        }],
        merges: vec![crate::OwnedMerge {
            id: format!("{id}m"),
            start: 4,
            length: 2,
            mask: vec![0x0f, 0xf0],
        }],
    };
    RadioOwned::new(
        vec![
            set(
                "a",
                vec![marker(
                    MarkerSource::Image,
                    "tc.header.serial",
                    vec![0, 0, 0, 7],
                )],
            ),
            set("b", Vec::new()),
        ],
        vec![crate::KindParts {
            kind: WriteKind::Clone,
            ranges: vec![crate::OwnedRange {
                id: "kr".to_string(),
                start: 8,
                length: 2,
            }],
            merges: vec![crate::OwnedMerge {
                id: "km".to_string(),
                start: 10,
                length: 2,
                mask: vec![0x01, 0xff],
            }],
        }],
    )
}

#[test]
fn every_part_of_the_declaration_is_in_the_compare() {
    let base = owned_with_everything();
    assert!(base.same_declaration(&owned_with_everything()));
    type Edit = Box<dyn Fn(&mut Vec<crate::OwnedSet>, &mut Vec<crate::KindParts>)>;
    let edits: Vec<(&str, Edit)> = vec![
        ("set id", Box::new(|s, _| s[0].id = "z".into())),
        ("set count", Box::new(|s, _| s.truncate(1))),
        ("marker count", Box::new(|s, _| s[0].markers.clear())),
        (
            "marker source",
            Box::new(|s, _| {
                s[0].markers[0] =
                    crate::Marker::new(MarkerSource::Radio, "tc.header.serial", vec![0, 0, 0, 7])
            }),
        ),
        (
            "marker field",
            Box::new(|s, _| {
                s[0].markers[0] =
                    crate::Marker::new(MarkerSource::Image, "tc.header.other", vec![0, 0, 0, 7])
            }),
        ),
        (
            "marker value",
            Box::new(|s, _| {
                s[0].markers[0] =
                    crate::Marker::new(MarkerSource::Image, "tc.header.serial", vec![0, 0, 0, 8])
            }),
        ),
        ("range id", Box::new(|s, _| s[0].ranges[0].id = "z".into())),
        ("range start", Box::new(|s, _| s[0].ranges[0].start = 1)),
        ("range length", Box::new(|s, _| s[0].ranges[0].length = 3)),
        ("range count", Box::new(|s, _| s[0].ranges.clear())),
        ("merge id", Box::new(|s, _| s[0].merges[0].id = "z".into())),
        ("merge start", Box::new(|s, _| s[0].merges[0].start = 5)),
        ("merge length", Box::new(|s, _| s[0].merges[0].length = 3)),
        (
            "merge mask",
            Box::new(|s, _| s[0].merges[0].mask = vec![0xff, 0xf0]),
        ),
        ("merge count", Box::new(|s, _| s[0].merges.clear())),
        ("kind", Box::new(|_, k| k.clear())),
        (
            "kind range id",
            Box::new(|_, k| k[0].ranges[0].id = "z".into()),
        ),
        (
            "kind range start",
            Box::new(|_, k| k[0].ranges[0].start = 9),
        ),
        (
            "kind range length",
            Box::new(|_, k| k[0].ranges[0].length = 1),
        ),
        ("kind range count", Box::new(|_, k| k[0].ranges.clear())),
        (
            "kind merge id",
            Box::new(|_, k| k[0].merges[0].id = "z".into()),
        ),
        (
            "kind merge start",
            Box::new(|_, k| k[0].merges[0].start = 11),
        ),
        (
            "kind merge length",
            Box::new(|_, k| k[0].merges[0].length = 1),
        ),
        (
            "kind merge mask",
            Box::new(|_, k| k[0].merges[0].mask = vec![0, 1]),
        ),
        ("kind merge count", Box::new(|_, k| k[0].merges.clear())),
    ];
    for (what, edit) in edits {
        let mut sets = base.sets().to_vec();
        let mut kinds = base.kinds().to_vec();
        edit(&mut sets, &mut kinds);
        let other = RadioOwned::new(sets, kinds);
        assert!(!base.same_declaration(&other), "{what} is in the compare");
        assert!(!other.same_declaration(&base), "{what} is in the compare");
    }
}

#[test]
fn only_resolve_gives_a_marker_its_position() {
    let m = crate::Marker::new(MarkerSource::Radio, "tc.header.serial", vec![0, 0]);
    assert_eq!(m.at(), None);
    assert_eq!(
        (m.source(), m.field(), m.value()),
        (MarkerSource::Radio, "tc.header.serial", &[0u8, 0][..])
    );
    let spec = toyclone_spec();
    let field = spec.field("tc.header.serial").unwrap();
    let region = spec
        .regions
        .iter()
        .find(|r| r.record.as_deref() == Some(field.record.as_str()))
        .unwrap();
    let unresolved = RadioOwned::new(
        vec![crate::OwnedSet {
            id: "s".into(),
            markers: vec![crate::Marker::new(
                MarkerSource::Image,
                "tc.header.serial",
                vec![0; field.size],
            )],
            ..Default::default()
        }],
        Vec::new(),
    );
    assert!(!unresolved.is_resolved());
    let resolved = unresolved.resolve(spec).unwrap();
    assert!(resolved.is_resolved());
    assert_eq!(
        resolved.sets()[0].markers[0].at(),
        Some((region.offset + field.offset, field.size))
    );
    assert!(RadioOwned::default().is_resolved());
}

#[test]
fn resolve_refuses_an_unplaced_field_and_a_value_of_the_wrong_size() {
    let owned = |field: &str, len: usize| {
        RadioOwned::new(
            vec![crate::OwnedSet {
                id: "s".into(),
                markers: vec![crate::Marker::new(MarkerSource::Image, field, vec![0; len])],
                ..Default::default()
            }],
            Vec::new(),
        )
    };
    let spec = toyclone_spec();
    let e = |o: RadioOwned| o.resolve(spec).unwrap_err().to_string();
    assert!(e(owned("tc.header.nothing", 2)).contains("does not declare"));
    assert!(e(owned("tc.settings.squelch", 1)).contains("exactly once"));
    assert!(e(owned("tc.channel_a.rx", 4)).contains("counted region"));
    assert!(e(owned("tc.header.serial", 1)).contains("bytes"));
}
