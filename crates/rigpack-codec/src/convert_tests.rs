use serde_json::json;
use std::collections::BTreeMap;

use super::*;
use crate::notes::notes_json;
use crate::pack::Pack;
use crate::testkit::mini;
use rigpack_spec::ConversionRefuse;

fn params() -> Params {
    Params::from([("model".to_owned(), json!("M1"))])
}

fn src() -> Vec<u8> {
    mini::image(
        "M1",
        [
            (100, 0, b'a'),
            (200, 1, b'b'),
            (300, 2, b'c'),
            (400, 0, b'd'),
        ],
        [1, 2, 3, 4],
    )
}

fn defaults<'a>(p: &'a Params) -> ConvertBase<'a> {
    ConvertBase::Defaults {
        model: "M1",
        params: p,
    }
}

fn kit_edit(f: impl FnOnce(&mut Value)) -> crate::pack::Kit {
    mini::kit(vec![mini::pack(
        "mini",
        mini::edit(mini::files(), "conversion.json", f),
    )])
}

fn rule_of(f: &mut Value, key: &str) -> usize {
    f["rules"]
        .as_array()
        .unwrap()
        .iter()
        .position(|r| r["key"] == key)
        .unwrap()
}

#[test]
fn a_self_conversion_over_defaults_drops_the_filtered_entry_and_defaults_the_rest() {
    let (kit, _) = mini::default_kit();
    let source = kit.parse(&src()).unwrap();
    let p = params();
    let (bytes, notes) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    let mut want = mini::image(
        "M1",
        [
            (100, 0, b'a'),
            (200, 0, b'b'),
            (1000, 0, b'.'),
            (400, 0, b'd'),
        ],
        [0x5A; 4],
    );
    want[..4].copy_from_slice(b"MN\x4d\x31");
    assert_eq!(bytes, want);
    assert_eq!(notes[0].code, code::ENTRY_DROPPED);
    assert_eq!(notes[0].path, "rows[2]");
    assert_eq!(notes.len(), 11);
    assert!(notes[1..].iter().all(|n| n.code == code::DEFAULTED));
}

#[test]
fn a_conversion_over_a_template_keeps_what_the_rule_does_not_carry() {
    let (kit, _) = mini::default_kit();
    let source = kit.parse(&src()).unwrap();
    let template = kit
        .parse(&mini::image("M1", [(7, 0, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let (bytes, notes) = kit
        .convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap();
    assert_eq!(
        bytes,
        mini::image(
            "M1",
            [(100, 0, b'a'), (200, 0, b'b'), (7, 0, b'q'), (400, 0, b'd')],
            [9, 9, 9, 9]
        )
    );
    assert_eq!(notes.len(), 1);
    // a template of another format or pack is refused
    let other = mini::pack("mini2", mini::files());
    let f = other.formats()[0];
    let foreign = f.parse(f.detect(&src()).unwrap(), &src()).unwrap();
    let e = kit
        .convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&foreign, &Params::new()),
        )
        .unwrap_err()
        .to_string();
    assert!(e.contains("mini2"), "{e}");
}

#[test]
fn a_conversion_across_packs_uses_the_rule_of_the_target_for_the_source_pack() {
    let p2 = mini::pack("mini2", mini::files());
    let p1 = mini::pack("mini", mini::files());
    let kit = mini::kit(vec![p1, p2]);
    let f = p2.formats()[0];
    let source = f.parse(f.detect(&src()).unwrap(), &src()).unwrap();
    let p = params();
    let (bytes, _) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(&bytes[10..12], 100u16.to_be_bytes());
    // the source pack is not in the kit
    let alone = mini::kit(vec![p1]);
    let e = alone
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("mini2/mini_image") && e.contains("not in this kit"),
        "{e}"
    );
    let e = kit
        .convert(&source, "nope", "mini_image", &defaults(&p))
        .unwrap_err()
        .to_string();
    assert!(e.contains("nope"), "{e}");
}

#[test]
fn no_matching_rule_is_a_refusal_naming_source_and_target() {
    let (kit, _) = mini::default_kit();
    let source = kit.parse(&src()).unwrap();
    let p = params();
    let e = kit
        .convert(&source, "mini", "other_format", &defaults(&p))
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("mini/mini_image") && e.contains("other_format"),
        "{e}"
    );
}

#[test]
fn an_out_of_range_value_is_set_to_the_nearest_and_noted_unless_the_rule_refuses_it() {
    let big = mini::image(
        "M1",
        [(1000, 0, b'a'), (2, 0, b'b'), (3, 0, b'c'), (4, 0, b'd')],
        [0; 4],
    );
    let edit = |refuse: Value| {
        kit_edit(move |f| {
            let i = rule_of(f, "copy");
            f["rules"][i]["fields"][4]["multiply"] = json!(100);
            f["rules"][i]["refuse"] = refuse;
        })
    };
    let p = params();
    let kit = edit(json!([]));
    let source = kit.parse(&big).unwrap();
    let (bytes, notes) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(&bytes[10..12], 60000u16.to_be_bytes());
    let n = &notes[0];
    assert_eq!(
        (n.code.as_str(), n.path.as_str()),
        (code::OUT_OF_RANGE, "rows[0].freq")
    );
    assert_eq!((&n.from, &n.to), (&json!(100000), &json!(60000)));
    // refused at that path: the rule, the code and the path are named, no bytes
    let kit = edit(json!([{"code": "out-of-range", "path": "rows[].freq"}]));
    let e = kit
        .convert(
            &kit.parse(&big).unwrap(),
            "mini",
            "mini_image",
            &defaults(&p),
        )
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("copy") && e.contains("out-of-range") && e.contains("rows[0].freq"),
        "{e}"
    );
    // a refuse limited to another path does not refuse
    let kit = edit(json!([{"code": "out-of-range", "path": "header.level"}]));
    let (_, notes) = kit
        .convert(
            &kit.parse(&big).unwrap(),
            "mini",
            "mini_image",
            &defaults(&p),
        )
        .unwrap();
    assert_eq!(notes[0].code, code::OUT_OF_RANGE);
}

#[test]
fn an_enum_name_without_a_target_value_takes_the_default_and_is_noted() {
    let kit = kit_edit(|f| {
        let i = rule_of(f, "copy");
        f["rules"][i]["fields"][1]["enum_map"] = json!({"c": "zzz"});
    });
    let mut bytes = src();
    bytes[5] = 2;
    let source = kit.parse(&bytes).unwrap();
    let p = params();
    let (out, notes) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(out[5], 0);
    let n = notes
        .iter()
        .find(|n| n.code == code::ENUM_UNMAPPED)
        .unwrap();
    assert_eq!(
        (n.path.as_str(), &n.from, &n.to),
        ("header.mode", &json!("c"), &Value::Null)
    );
}

#[test]
fn a_secret_field_has_no_value_in_a_note_or_its_text() {
    let (kit, _) = mini::default_kit();
    let mut bytes = src();
    bytes[8] = 77;
    let source = kit.parse(&bytes).unwrap();
    let p = params();
    let (out, notes) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(out[8], 9);
    let n = notes.iter().find(|n| n.code == code::OUT_OF_RANGE).unwrap();
    assert_eq!((&n.from, &n.to), (&Value::Null, &Value::Null));
    let all = serde_json::to_string(&notes_json(&notes)).unwrap();
    assert!(!all.contains("77"));
    assert!(crate::notes::summary(&notes)
        .iter()
        .all(|l| !l.contains("77")));
}

#[test]
fn text_the_target_cannot_hold_is_replaced_or_removed_and_cut() {
    let spec = mini::spec(mini::files()).unwrap();
    let rule = spec.conversion("copy").unwrap().clone();
    let name = spec.field("mini.header.name").unwrap();
    let with = rule
        .fields
        .iter()
        .find(|m| m.to == "mini.header.name")
        .unwrap();
    let mut without = with.clone();
    without.replacement = None;
    let mut cx = Ctx {
        spec,
        rule: &rule,
        factors: BTreeMap::new(),
        notes: Vec::new(),
    };
    let out = cx.text(name, with, "é", "p").unwrap();
    assert_eq!(out, Some(json!("?")));
    assert_eq!(
        cx.text(name, &without, "aéb", "p").unwrap(),
        Some(json!("ab"))
    );
    assert_eq!(cx.text(name, with, "abcd", "p").unwrap(), Some(json!("ab")));
    let codes: Vec<&str> = cx.notes.iter().map(|n| n.code.as_str()).collect();
    assert_eq!(
        codes,
        [code::TEXT_CHARSET, code::TEXT_CHARSET, code::TEXT_TRUNCATED]
    );
    assert_eq!(cx.notes[2].path, "p");
    // the other text types: sizes by their units
    let mut f = name.clone();
    f.ty = "utf8".into();
    assert_eq!(cx.text(&f, with, "éé", "p").unwrap(), Some(json!("é")));
    f.ty = "utf16le".into();
    f.chars = Some(1);
    assert_eq!(cx.text(&f, with, "ab😀", "p").unwrap(), Some(json!("a")));
    // a refuse entry ends the conversion at the first note it names
    let mut strict = rule.clone();
    strict.refuse.push(ConversionRefuse {
        code: "text-truncated".into(),
        path: None,
    });
    let mut cx = Ctx {
        spec,
        rule: &strict,
        factors: BTreeMap::new(),
        notes: Vec::new(),
    };
    let e = cx
        .text(name, with, "abcd", "header.name")
        .unwrap_err()
        .to_string();
    assert!(
        e.contains("copy") && e.contains("text-truncated") && e.contains("header.name"),
        "{e}"
    );
    let mut other = rule.clone();
    other.refuse.push(ConversionRefuse {
        code: "text-truncated".into(),
        path: Some("header.other".into()),
    });
    let mut cx = Ctx {
        spec,
        rule: &other,
        factors: BTreeMap::new(),
        notes: Vec::new(),
    };
    assert_eq!(
        cx.text(name, with, "abcd", "header.name").unwrap(),
        Some(json!("ab"))
    );
    assert_eq!(cx.notes[0].code, code::TEXT_TRUNCATED);
}

#[test]
fn paths_split_expand_and_put() {
    assert_eq!(split_path("rows[].freq"), (Some("rows"), "freq"));
    assert_eq!(split_path("a.b"), (None, "a.b"));
    assert_eq!(concrete("rows[].freq", 3), "rows[3].freq");
    assert_eq!(generic("a[12].b[x].c[3]"), "a[].b[x].c[]");
    let mut t = Map::new();
    put(&mut t, "a.rows[].v", Some(2), json!(1));
    put(&mut t, "a.rows[].w", Some(0), json!(2));
    put(&mut t, "s.x", None, json!(3));
    assert_eq!(
        Value::Object(t),
        json!({"a": {"rows": [{"w": 2}, {}, {"v": 1}]}, "s": {"x": 3}})
    );
    let mut leaf = BTreeSet::new();
    leaves(
        &json!({"radio": 1, "a": {"b": 1, "index": 2, "c_tail_hex": "00"}, "l": [{"x": 1}], "s": [1, 2], "p": {"redacted": true}}),
        "",
        &mut leaf,
    );
    assert_eq!(
        leaf.into_iter().collect::<Vec<_>>(),
        ["a.b", "l[].x", "p", "s"]
    );
}

// ---------------------------------------------------------------------------------------------- caller params (F26)

/// The mini kit whose `copy` rule scales `rows[].freq` by the caller parameter `factor` (1 to 100).
fn param_kit() -> crate::pack::Kit {
    kit_edit(|f| {
        f["schema_version"] = json!("1.0.0");
        let i = rule_of(f, "copy");
        f["rules"][i]["fields"][4]["multiply_param"] = json!("factor");
        f["rules"][i]["params"] =
            json!([{"key": "factor", "type": "integer", "min": 1, "max": 100}]);
    })
}

fn with_factor(v: Value) -> Params {
    let mut p = params();
    p.insert("factor".into(), v);
    p
}

fn first_freq(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[10], bytes[11]])
}

#[test]
fn a_param_scales_the_mapped_numbers_over_defaults_and_over_a_template() {
    let kit = param_kit();
    let source = kit.parse(&src()).unwrap();
    let p = with_factor(json!(7));
    let (bytes, _) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(first_freq(&bytes), 700);
    let template = kit
        .parse(&mini::image("M1", [(7, 0, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let (bytes, _) = kit
        .convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &p),
        )
        .unwrap();
    assert_eq!(first_freq(&bytes), 700);
    // a parameter the rule does not declare is ignored
    let mut more = with_factor(json!(2));
    more.insert("unused".into(), json!("x"));
    let (bytes, _) = kit
        .convert(&source, "mini", "mini_image", &defaults(&more))
        .unwrap();
    assert_eq!(first_freq(&bytes), 200);
}

#[test]
fn a_missing_param_is_a_request_error_that_names_the_param_also_for_an_empty_source() {
    let kit = param_kit();
    let source = kit.parse(&src()).unwrap();
    let p = params();
    for base in [
        defaults(&p),
        ConvertBase::Template(
            &kit.parse(&mini::image("M1", [(7, 0, b'q'); 4], [9, 9, 9, 9]))
                .unwrap(),
            &p,
        ),
    ] {
        match kit.convert(&source, "mini", "mini_image", &base) {
            Err(Error::Request(m)) => assert!(m.contains("copy") && m.contains("factor"), "{m}"),
            other => panic!("expected a request error, got {other:?}"),
        }
    }
    // a source without rows (every row filtered out) still needs the parameter
    let all_c = mini::image("M1", [(1, 2, b'a'); 4], [1, 2, 3, 4]);
    let empty = kit.parse(&all_c).unwrap();
    assert!(matches!(
        kit.convert(&empty, "mini", "mini_image", &defaults(&p)),
        Err(Error::Request(_))
    ));
}

#[test]
fn a_param_of_the_wrong_type_or_out_of_range_is_a_request_error_without_the_value() {
    let kit = param_kit();
    let source = kit.parse(&src()).unwrap();
    for bad in [
        json!("7"),
        json!(7.5),
        json!(true),
        json!(null),
        json!(0),
        json!(101),
    ] {
        let p = with_factor(bad.clone());
        match kit.convert(&source, "mini", "mini_image", &defaults(&p)) {
            Err(Error::Request(m)) => {
                assert!(m.contains("copy") && m.contains("factor"), "{m}");
                assert!(!m.contains("101") && !m.contains("7.5"), "{m}");
            }
            other => panic!("{bad}: expected a request error, got {other:?}"),
        }
    }
    // the limits themselves are allowed
    for ok in [1, 100] {
        let p = with_factor(json!(ok));
        kit.convert(&source, "mini", "mini_image", &defaults(&p))
            .unwrap();
    }
}

#[test]
fn rules_without_params_convert_exactly_as_before() {
    let (kit, _) = mini::default_kit();
    let source = kit.parse(&src()).unwrap();
    let mut p = params();
    p.insert("factor".into(), json!("ignored"));
    let (bytes, _) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(first_freq(&bytes), 100);
}

#[test]
fn a_rule_runs_by_its_key_and_a_wrong_key_or_pair_is_refused() {
    // two rules between the same two formats: the key picks one, selecting by formats alone takes the first
    let kit = kit_edit(|f| {
        f["schema_version"] = json!("1.0.0");
        let i = rule_of(f, "copy");
        let mut second = f["rules"][i].clone();
        second["key"] = json!("copy_scaled");
        second["fields"][4]["multiply"] = json!(3);
        f["rules"].as_array_mut().unwrap().push(second);
    });
    let source = kit.parse(&src()).unwrap();
    let p = params();
    let (first, _) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(first_freq(&first), 100);
    let (by_key, _) = kit
        .convert_by_key(&source, "mini", "mini_image", "copy_scaled", &defaults(&p))
        .unwrap();
    assert_eq!(first_freq(&by_key), 300);
    let (same, _) = kit
        .convert_by_key(&source, "mini", "mini_image", "copy", &defaults(&p))
        .unwrap();
    assert_eq!(same, first);
    // a key that is no rule of this pair of formats is a refusal that names the formats
    match kit.convert_by_key(&source, "mini", "mini_image", "no_such_rule", &defaults(&p)) {
        Err(Error::Request(m)) => assert!(m.contains("no conversion rule"), "{m}"),
        other => panic!("expected a request error, got {other:?}"),
    }
}

#[test]
fn the_notes_of_the_format_come_after_the_mapping_notes_for_both_bases() {
    use std::sync::atomic::AtomicBool;
    static PROBE: AtomicBool = AtomicBool::new(false);
    let note = Note::new(code::REWRITTEN, "header.level", json!(1), json!(5), "last");
    let kit = mini::kit(vec![mini::pack_with_note(
        "mini",
        mini::files(),
        note.clone(),
        &PROBE,
    )]);
    let source = kit.parse(&src()).unwrap();
    let p = params();
    let (_, notes) = kit
        .convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap();
    assert_eq!(notes.last(), Some(&note));
    assert_eq!(
        notes
            .iter()
            .filter(|n| n.code == code::ENTRY_DROPPED)
            .count(),
        1
    );
    let template = kit.parse(&src()).unwrap();
    let (_, notes) = kit
        .convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap();
    assert_eq!(notes.last(), Some(&note));
    assert_eq!(
        notes
            .iter()
            .filter(|n| n.code == code::ENTRY_DROPPED)
            .count(),
        1
    );
}

// ---------------------------------------------------------------------------- a value that means not set (ADR 0052)

/// The conversion of a source image with the level `source_level` (and the pin `source_pin`) by the rule `from_mini2`
/// over a template or the defaults. `source` and `target` change the fields of the two packs; the rule line of the
/// level multiplies by 10.
fn unset_run(
    source: impl FnOnce(&mut Value),
    target: impl FnOnce(&mut Value),
    stored: (u8, u8),
    template: bool,
) -> (Vec<u8>, Vec<crate::notes::Note>) {
    fn edit_fields(f: impl FnOnce(&mut Value)) -> impl FnOnce(&mut Value) {
        move |v: &mut Value| {
            v["schema_version"] = json!("1.4.0");
            f(v);
        }
    }
    let src_pack = mini::pack(
        "mini2",
        mini::edit(mini::files(), "fields.json", edit_fields(source)),
    );
    let mut files = mini::edit(mini::files(), "fields.json", edit_fields(target));
    files = mini::edit(files, "conversion.json", |c| {
        let i = rule_of(c, "from_mini2");
        c["rules"][i]["fields"][0]["multiply"] = json!(10);
    });
    let tgt_pack = mini::pack("mini", files);
    let kit = mini::kit(vec![tgt_pack, src_pack]);
    kit.validate().unwrap();
    let mut bytes = mini::image("M1", [(100, 0, b'a'); 4], [1, 2, 3, 4]);
    bytes[4] = stored.0;
    bytes[8] = stored.1;
    let f = src_pack.formats()[0];
    let source = f.parse(f.detect(&bytes).unwrap(), &bytes).unwrap();
    let p = params();
    if template {
        let mut t = mini::image("M1", [(7, 0, b'q'); 4], [9, 9, 9, 9]);
        t[4] = 77;
        t[8] = 3;
        let tf = tgt_pack.formats()[0];
        let t = tf.parse(tf.detect(&t).unwrap(), &t).unwrap();
        kit.convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&t, &Params::new()),
        )
    } else {
        kit.convert(&source, "mini", "mini_image", &defaults(&p))
    }
    .unwrap()
}

fn out_of_range(notes: &[crate::notes::Note]) -> Vec<&crate::notes::Note> {
    notes
        .iter()
        .filter(|n| n.code == code::OUT_OF_RANGE)
        .collect()
}

/// The level of the made-up fields: range 1 to 9 and the value 0 that means not set (the source), or range 10 to 90,
/// default 50 and the value 255 that means not set (the target).
fn level(range: Value, unset: Option<i64>, default: i64) -> impl FnOnce(&mut Value) {
    move |f| {
        f["fields"][2]["range"] = range;
        f["fields"][2]["default"] = json!(default);
        if let Some(u) = unset {
            f["fields"][2]["unset_value"] = json!(u);
        }
    }
}

fn source_unset() -> impl FnOnce(&mut Value) {
    level(json!({"min": 1, "max": 9}), Some(0), 5)
}

fn target_unset() -> impl FnOnce(&mut Value) {
    level(json!({"min": 10, "max": 90}), Some(255), 50)
}

fn target_plain() -> impl FnOnce(&mut Value) {
    level(json!({"min": 10, "max": 90}), None, 50)
}

#[test]
fn a_not_set_source_value_becomes_the_unset_value_of_the_target_without_a_note() {
    for template in [true, false] {
        let (bytes, notes) = unset_run(source_unset(), target_unset(), (0, 7), template);
        assert_eq!(bytes[4], 255, "template {template}");
        assert!(out_of_range(&notes).is_empty(), "{notes:?}");
        // any other source value converts as before, multiplied
        let (bytes, notes) = unset_run(source_unset(), target_unset(), (5, 7), template);
        assert_eq!(bytes[4], 50);
        assert!(out_of_range(&notes).is_empty(), "{notes:?}");
    }
}

#[test]
fn a_not_set_source_value_without_a_target_unset_value_keeps_the_default_or_the_template_value() {
    let (bytes, notes) = unset_run(source_unset(), target_plain(), (0, 7), false);
    assert_eq!(bytes[4], 50, "the default of the target");
    let n = out_of_range(&notes);
    assert_eq!(n.len(), 1, "{notes:?}");
    assert_eq!(n[0].path, "header.level");
    let (bytes, notes) = unset_run(source_unset(), target_plain(), (0, 7), true);
    assert_eq!(bytes[4], 77, "the value of the template");
    assert_eq!(out_of_range(&notes).len(), 1, "{notes:?}");
    // the number 255 of a source without unset_value is no unset value: it converts as before
    let (bytes, _) = unset_run(source_unset(), target_unset(), (255, 7), true);
    assert_eq!(bytes[4], 90, "clamped to the range, as before");
}

#[test]
fn a_zero_of_a_source_without_an_unset_value_is_clamped_as_before() {
    let plain = level(json!({"min": 0, "max": 9}), None, 5);
    let target = level(json!({"min": 1, "max": 9}), Some(0), 5);
    let (bytes, notes) = unset_run(plain, target, (0, 7), true);
    assert_eq!(
        bytes[4], 1,
        "0 is clamped to the minimum of the target range"
    );
    let n = out_of_range(&notes);
    assert_eq!(n.len(), 1, "{notes:?}");
}

#[test]
fn the_note_of_a_not_set_secret_value_holds_no_value() {
    let secret_pin = |unset: Option<i64>, min: i64| {
        move |f: &mut Value| {
            f["fields"][5]["range"] = json!({"min": min, "max": 9});
            if let Some(u) = unset {
                f["fields"][5]["unset_value"] = json!(u);
            }
        }
    };
    let (bytes, notes) = unset_run(secret_pin(Some(0), 1), secret_pin(None, 0), (5, 0), true);
    assert_eq!(bytes[8], 3, "the pin of the template stays");
    let n: Vec<_> = out_of_range(&notes)
        .into_iter()
        .filter(|n| n.path == "header.pin")
        .collect();
    assert_eq!(n.len(), 1, "{notes:?}");
    assert!(n[0].from.is_null() && n[0].to.is_null(), "{:?}", n[0]);
    assert!(!n[0].text.contains('0'), "{}", n[0].text);
}

/// The fields of a source pack with a second record `mini.header_v1` that has the document key `level` too, declared
/// first, with the value 0 that means not set. With `placed`, a second layout `v1` places it; without, no region does.
/// The own `level` of the file (record `mini.header`) has the range 0 to 9 and no value that means not set.
fn with_a_sibling_level(placed: bool) -> impl FnOnce(&mut Value) {
    move |f| {
        let mark = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        let add = |f: &mut Value, list: &str, v: Value| {
            f[list].as_array_mut().unwrap().insert(0, mark(v));
        };
        add(
            f,
            "records",
            json!({"key": "mini.header_v1", "name": "Header", "size": 10}),
        );
        add(
            f,
            "fields",
            json!({"key": "mini.header_v1.level", "record": "mini.header_v1", "offset": 4, "size": 1, "type": "u8",
                   "kind": "decoded", "doc_key": "level", "range": {"min": 1, "max": 9}, "unset_value": 0}),
        );
        if placed {
            f["formats"][0]["layouts"]
                .as_array_mut()
                .unwrap()
                .push(json!({"name": "v1", "size": 30}));
            for r in [1, 2] {
                f["regions"][r]["layouts"] = json!(["main", "v1"]);
            }
            add(
                f,
                "regions",
                json!({"key": "mini_image.header_v1", "format": "mini_image", "layouts": ["v1"], "offset": 0,
                       "size": 10, "kind": "structure", "name": "Header", "record": "mini.header_v1"}),
            );
        }
    }
}

#[test]
fn a_valid_zero_stays_zero_when_only_another_record_with_the_same_key_has_an_unset_value() {
    for placed in [false, true] {
        let target = level(json!({"min": 0, "max": 90}), Some(255), 50);
        let (bytes, notes) = unset_run(with_a_sibling_level(placed), target, (0, 7), true);
        assert_eq!(bytes[4], 0, "placed in another layout: {placed}");
        assert!(out_of_range(&notes).is_empty(), "{notes:?}");
    }
}

/// The unset value that the lookup finds for `from` in `doc`, for a file of `layout`.
fn found_unset(edit: impl FnOnce(&mut Value), layout: &str, doc: Value, from: &str) -> Option<i64> {
    let spec = mini::spec(mini::edit(mini::files(), "fields.json", |f| {
        f["schema_version"] = json!("1.4.0");
        edit(f);
    }))
    .unwrap();
    let d = crate::detect::Detected::new("mini_image", layout, "MN-1", 30);
    super::source_unset(spec, &d, &doc, from)
}

fn a_header() -> Value {
    json!({"magic": "MN", "model_code": "M1", "level": 0, "mode": "a", "name": "x", "pin": 1})
}

#[test]
fn the_source_field_is_the_one_that_the_layout_of_the_file_places() {
    let of = |layout| {
        let doc = json!({"header": a_header()});
        found_unset(with_a_sibling_level(true), layout, doc, "header.level")
    };
    assert_eq!(of("main"), None);
    assert_eq!(of("v1"), Some(0));
}

#[test]
fn the_source_field_is_found_when_two_sections_hold_the_same_record() {
    let doc = json!({"header": a_header(), "header_b": a_header()});
    for from in ["header.level", "header_b.level"] {
        assert_eq!(
            found_unset(source_unset(), "main", doc.clone(), from),
            Some(0),
            "{from}"
        );
    }
}

fn rows_unset(f: &mut Value) {
    f["fields"][6]["range"] = json!({"min": 5, "max": 60000});
    f["fields"][6]["unset_value"] = json!(0);
}

#[test]
fn the_source_field_is_found_when_the_first_list_entry_lacks_the_key() {
    let doc = json!({"rows": [{"index": 0}, {"index": 1, "freq": 0, "mode": "a", "tag": "."}]});
    assert_eq!(found_unset(rows_unset, "main", doc, "rows[].freq"), Some(0));
}

#[test]
fn no_unset_value_is_guessed_when_no_single_source_field_can_be_named() {
    // a second record of the same layout whose only key is a key of the header
    let both = |f: &mut Value| {
        source_unset()(f);
        let mark = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(mark(json!({"key": "mini.tail", "name": "Tail", "size": 4})));
        f["fields"].as_array_mut().unwrap().push(mark(
            json!({"key": "mini.tail.level", "record": "mini.tail",
            "offset": 0, "size": 1, "type": "u8", "kind": "decoded", "doc_key": "level",
            "range": {"min": 1, "max": 9}, "unset_value": 255}),
        ));
        f["regions"][2] = mark(
            json!({"key": "mini_image.tail", "format": "mini_image", "layouts": ["main"],
            "offset": 26, "size": 4, "kind": "decoded", "name": "Tail", "record": "mini.tail"}),
        );
    };
    let doc = json!({"header": a_header(), "tail": {"level": 7}});
    // the section `header` holds the keys of both records, the section `tail` only those of the second
    assert_eq!(found_unset(both, "main", doc.clone(), "header.level"), None);
    assert_eq!(found_unset(both, "main", doc, "tail.level"), Some(255));
    // a path of no field, and a list path of a record that is no list
    let doc = json!({"header": a_header(), "rows": []});
    for from in ["header.nothing", "header[].level", "level", "rows[].freq"] {
        assert_eq!(
            found_unset(source_unset(), "main", doc.clone(), from),
            None,
            "{from}"
        );
    }
}

#[test]
fn the_source_field_of_a_sub_record_is_found_by_its_whole_path() {
    let sub = |f: &mut Value| {
        source_unset()(f);
        let mark = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(mark(json!({"key": "mini.sub", "name": "Sub", "size": 1})));
        f["fields"][2]["record"] = json!("mini.sub");
        f["fields"][2]["offset"] = json!(0);
        f["fields"].as_array_mut().unwrap().push(mark(json!({"key": "mini.header.sub", "record": "mini.header",
            "offset": 4, "size": 1, "type": "record", "element": "mini.sub", "kind": "decoded", "doc_key": "sub"})));
    };
    let mut header = a_header();
    header["sub"] = json!({"level": 0});
    let doc = json!({"header": header});
    assert_eq!(
        found_unset(sub, "main", doc.clone(), "header.sub.level"),
        Some(0)
    );
    assert_eq!(found_unset(sub, "main", doc, "header.level"), None);
}

#[test]
fn a_derived_key_that_a_plain_document_leaves_out_does_not_hide_the_source_field() {
    let derived = |f: &mut Value| {
        source_unset()(f);
        f["fields"].as_array_mut().unwrap().push(json!({"key": "mini.header.initial", "record": "mini.header",
            "offset": 9, "size": 1, "type": "ascii", "kind": "decoded", "doc_key": "initial", "evidence": "E",
            "source": ["capture"], "text_copy": {"kind": "first_chars", "of": "mini.header.name", "chars": 1}}));
    };
    let doc = json!({"header": a_header()});
    assert_eq!(found_unset(derived, "main", doc, "header.level"), Some(0));
}
