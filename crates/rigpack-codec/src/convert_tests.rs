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
        src_secret: false,
        kept: Default::default(),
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
        src_secret: false,
        kept: Default::default(),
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
        src_secret: false,
        kept: Default::default(),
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

// ---------------------------------------------------------------------------------------------- schema 1.1.0 parts

/// The mini kit with the rule `copy` changed by `edit`, in a conversion file of schema 1.1.0.
fn kit_rule(edit: impl FnOnce(&mut Value)) -> crate::pack::Kit {
    kit_edit(|f| {
        f["schema_version"] = json!("1.1.0");
        let i = rule_of(f, "copy");
        edit(&mut f["rules"][i]);
    })
}

fn rows_map(ranges: Value) -> Value {
    json!([{"list": "rows", "source_key": "freq", "target_key": "index", "ranges": ranges}])
}

fn dropped(notes: &[Note]) -> Vec<&str> {
    notes
        .iter()
        .filter(|n| n.code == code::ENTRY_DROPPED)
        .map(|n| n.path.as_str())
        .collect()
}

fn convert_defaults(kit: &crate::pack::Kit, source: &[u8]) -> Result<(Vec<u8>, Vec<Note>)> {
    let p = params();
    kit.convert(
        &kit.parse(source).unwrap(),
        "mini",
        "mini_image",
        &defaults(&p),
    )
}

#[test]
fn a_number_map_keeps_the_mapped_entries_in_order_and_drops_each_other_entry_once() {
    // 400 -> 3 and 100 -> 1: the entry 300 is outside every range and also fails the filter of the rule; it gives
    // the note of the map only
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([
            {"from": 400, "count": 1, "to": 3}, {"from": 100, "count": 1, "to": 1}]));
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    let mut want = mini::image(
        "M1",
        [
            (100, 0, b'a'),
            (400, 0, b'd'),
            (1000, 0, b'.'),
            (1000, 0, b'.'),
        ],
        [0x5A; 4],
    );
    want[..4].copy_from_slice(b"MN\x4d\x31");
    assert_eq!(bytes, want);
    assert_eq!(dropped(&notes), ["rows[1]", "rows[2]"]);
    // without a rule text the note says why
    assert!(
        notes[0].text.contains("outside every range"),
        "{:?}",
        notes[0]
    );
}

#[test]
fn the_first_of_two_entries_with_one_target_number_stays() {
    // the entries 0 and 3 both have the number 100
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([
            {"from": 100, "count": 1, "to": 0}, {"from": 200, "count": 1, "to": 1}]));
    });
    let source = mini::image(
        "M1",
        [
            (100, 0, b'a'),
            (200, 1, b'b'),
            (300, 0, b'c'),
            (100, 0, b'd'),
        ],
        [1, 2, 3, 4],
    );
    let (bytes, notes) = convert_defaults(&kit, &source).unwrap();
    assert_eq!(&bytes[10..14], &[0, 100, 0, b'a']);
    assert_eq!(&bytes[14..18], &[0, 200, 0, b'b']);
    assert_eq!(dropped(&notes), ["rows[2]", "rows[3]"]);
}

#[test]
fn a_mapped_list_replaces_the_template_list_and_a_missing_key_takes_the_default() {
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([{"from": 100, "count": 1, "to": 0}]));
        // the rule maps the tag, not the mode
        r["number_map"][0]["ranges"][0]["to"] = json!(0);
    });
    let template = kit
        .parse(&mini::image("M1", [(7, 1, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let source = kit.parse(&src()).unwrap();
    let (bytes, notes) = kit
        .convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap();
    // the mode of the template (1) is not in the mapped entry: the default (a, 0) is
    assert_eq!(&bytes[10..14], &[0, 100, 0, b'a']);
    let defaulted: Vec<&str> = notes
        .iter()
        .filter(|n| n.code == code::DEFAULTED)
        .map(|n| n.path.as_str())
        .collect();
    // the list has a fixed count of 4: the entries after the mapped one hold only defaults
    assert_eq!(&bytes[14..18], &[3, 232, 0, b'.']);
    assert_eq!(
        defaulted,
        ["mini.row.freq", "mini.row.mode", "mini.row.tag"]
    );
}

#[test]
fn a_mapped_entry_without_a_value_or_a_default_for_a_field_is_refused() {
    let files = mini::edit(mini::files(), "fields.json", |f| {
        let i = f["fields"]
            .as_array()
            .unwrap()
            .iter()
            .position(|x| x["key"] == "mini.row.mode")
            .unwrap();
        f["fields"][i].as_object_mut().unwrap().remove("default");
    });
    let files = mini::edit(files, "conversion.json", |f| {
        f["schema_version"] = json!("1.1.0");
        let i = rule_of(f, "copy");
        f["rules"][i]["number_map"] = rows_map(json!([{"from": 100, "count": 1, "to": 0}]));
    });
    let kit = mini::kit(vec![mini::pack("mini", files)]);
    let template = kit
        .parse(&mini::image("M1", [(7, 1, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let source = kit.parse(&src()).unwrap();
    let err = kit
        .convert(
            &source,
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap_err()
        .to_string();
    assert!(err.contains("mini.row.mode"), "{err}");
}

/// A conversion of `source` over a template with entries (7, 1, q); the bytes of the four rows.
fn rows_over_template(kit: &crate::pack::Kit, source: &[u8]) -> Vec<u8> {
    let template = kit
        .parse(&mini::image("M1", [(7, 1, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let (bytes, _) = kit
        .convert(
            &kit.parse(source).unwrap(),
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap();
    bytes[10..26].to_vec()
}

/// Four rows with only the defaults: no entry of the template stays.
fn default_rows() -> Vec<u8> {
    [3u8, 232, 0, b'.'].repeat(4)
}

#[test]
fn a_mapped_list_without_a_kept_entry_still_replaces_the_template_list() {
    // every number is outside the ranges of the map
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([{"from": 5000, "count": 1, "to": 0}]));
    });
    assert_eq!(rows_over_template(&kit, &src()), default_rows());
    // every entry fails an acceptance check
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([
            {"from": 100, "count": 1, "to": 0}, {"from": 200, "count": 1, "to": 1},
            {"from": 300, "count": 1, "to": 2}, {"from": 400, "count": 1, "to": 3}]));
        r["filters"] = json!([{"path": "rows[].freq", "min": 5000}]);
    });
    assert_eq!(rows_over_template(&kit, &src()), default_rows());
    // an empty source list: the places of the image are all empty
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([{"from": 100, "count": 1, "to": 0}]));
    });
    let empty = mini::image("M1", [(100, 0, 0xFF); 4], [1, 2, 3, 4]);
    assert_eq!(rows_over_template(&kit, &empty), default_rows());
}

#[test]
fn a_source_without_the_mapped_list_leaves_the_template_list() {
    let kit = kit_rule(|r| {
        r["number_map"] = json!([{"list": "nothing", "source_key": "freq", "target_key": "index",
            "ranges": [{"from": 1, "count": 1, "to": 0}]}]);
        r["fields"].as_array_mut().unwrap().push(
            json!({"from": "nothing[].freq", "to": "mini.row.freq", "to_path": "nothing[].freq"}),
        );
    });
    let template = kit
        .parse(&mini::image("M1", [(7, 1, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let (bytes, _) = kit
        .convert(
            &kit.parse(&src()).unwrap(),
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap();
    assert_eq!(&bytes[10..14], &[0, 100, 1, b'a']);
    assert_eq!(&bytes[14..18], &[0, 200, 1, b'b']);
}

#[test]
fn an_acceptance_check_drops_by_range_or_list_and_the_first_failing_check_gives_the_note() {
    let kit = kit_rule(|r| {
        r["filters"] = json!([
            {"path": "rows[].freq", "min": 200, "max": 300, "note": "freq {value} is not accepted"},
            {"path": "rows[].tag", "in": ["b", "d"]}]);
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    // 100 fails the range, 200 and 300 are on the bounds, 300 fails the list, 400 fails the range
    assert_eq!(dropped(&notes), ["rows[0]", "rows[3]", "rows[2]"]);
    assert_eq!(notes[0].text, "freq 100 is not accepted");
    assert_eq!(&bytes[14..16], 200u16.to_be_bytes());
    assert!(notes[2].text.contains("rows[].tag"), "{:?}", notes[2]);
    // a missing value is dropped too
    let kit = kit_rule(|r| r["filters"] = json!([{"path": "rows[].nothing", "in": [1]}]));
    let (_, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(dropped(&notes).len(), 4);
}

#[test]
fn the_summary_counts_the_equal_texts_of_a_rule() {
    let kit = kit_rule(|r| {
        r["filters"] = json!([{"path": "rows[].freq", "max": 100, "note": "too high"}]);
    });
    let (_, notes) = convert_defaults(&kit, &src()).unwrap();
    assert!(crate::notes::summary(&notes).contains(&"too high (3 entries)".to_owned()));
}

#[test]
fn constants_and_fixed_entries_fill_what_the_source_does_not_give() {
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([
            {"from": 100, "count": 1, "to": 0}, {"from": 400, "count": 1, "to": 2}]));
        r["constants"] = json!([
            {"to": "mini.row.mode", "to_path": "rows[].mode", "value": "b"},
            {"to": "mini.header.level", "to_path": "header.level", "value": 9}]);
        // the number 1 sits between the mapped numbers
        r["fixed_entries"] =
            json!([{"list": "rows", "entry": {"index": 1, "freq": 555, "tag": "f"}}]);
        r["ignore"] = json!(["header.magic", "header.model_code", "rows[].mode"]);
    });
    let (bytes, _) = convert_defaults(&kit, &src()).unwrap();
    // the level 5 of the source wins over the constant 9: a value from the source replaces a constant
    assert_eq!(bytes[4], 5);
    assert_eq!(&bytes[10..14], &[0, 100, 1, b'a']);
    assert_eq!(&bytes[14..18], &[2, 43, 0, b'f']);
    assert_eq!(&bytes[18..22], &[1, 144, 1, b'd']);
}

#[test]
fn an_enum_fallback_takes_the_value_and_gives_its_note() {
    let kit = kit_rule(|r| {
        r["fields"][1]["enum_map"] = json!({});
        r["fields"][1]["enum_fallback"] = json!("a");
        r["fields"][1]["enum_note"] = json!("mode {value} has no partner");
        r["fields"][1]["from"] = json!("header.name");
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(bytes[5], 0);
    let n = notes
        .iter()
        .find(|n| n.code == code::ENUM_UNMAPPED)
        .unwrap();
    assert_eq!(
        (n.text.as_str(), &n.to),
        ("mode xy has no partner", &json!("a"))
    );
    // without a fallback the old note stays
    let kit = kit_rule(|r| r["fields"][1]["from"] = json!("header.name"));
    let (_, notes) = convert_defaults(&kit, &src()).unwrap();
    let n = notes
        .iter()
        .find(|n| n.code == code::ENUM_UNMAPPED)
        .unwrap();
    assert!(
        n.text.contains("the default or the template's value"),
        "{n:?}"
    );
}

#[test]
fn a_text_rule_changes_the_text_before_the_cut_and_gives_one_note() {
    let kit = kit_rule(|r| {
        r["fields"][2]["text"] =
            json!({"upper": true, "charset": "ABXY", "note": "name {value} changed"});
    });
    let lower = {
        let mut b = src();
        b[6..8].copy_from_slice(b"ax");
        b
    };
    let (bytes, notes) = convert_defaults(&kit, &lower).unwrap();
    assert_eq!(&bytes[6..8], b"AX");
    let t: Vec<&Note> = notes
        .iter()
        .filter(|n| n.code == code::TEXT_CHARSET)
        .collect();
    assert_eq!(t.len(), 1);
    assert_eq!(t[0].text, "name ax changed");
    // a text that the rule does not change gives no note
    let mut same = src();
    same[6..8].copy_from_slice(b"XY");
    let (_, notes) = convert_defaults(&kit, &same).unwrap();
    assert!(notes.iter().all(|n| n.code != code::TEXT_CHARSET));
}

#[test]
fn a_calculated_value_takes_the_first_source_that_applies() {
    // the level = the first row's frequency step: freq plus the tag number... here: header.level +/- rows.0 by the mode
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.row.freq", "to_path": "rows[].freq", "sources": [
            {"from": "rows[].freq", "plus": 5, "sign_by": "rows[].mode", "sign_map": {"a": "plus", "b": "minus"}},
            {"from": "rows[].freq"}]}]);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    // mode 0: +5, mode 1: -5, mode 2 (no sign): the next source, the plain value
    assert_eq!(&bytes[10..12], 105u16.to_be_bytes());
    assert_eq!(&bytes[14..16], 195u16.to_be_bytes());
    // the entry of mode c is left out by the filter of the rule: its row keeps the default
    assert_eq!(&bytes[18..20], 1000u16.to_be_bytes());
    assert_eq!(&bytes[22..24], 405u16.to_be_bytes());
    assert!(notes.iter().all(|n| !n.text.contains("no source")));
    // no source applies: the default stays and one note says so, with the rule text
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.header.level", "to_path": "header.level",
            "sources": [{"from": "header.nothing"}], "note": "no level"}]);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(bytes[4], 5);
    let n = notes
        .iter()
        .find(|n| n.code == code::FIELD_MISSING)
        .unwrap();
    assert_eq!(n.text, "no level");
    // a result outside the target range is clamped, with a note
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.header.level", "to_path": "header.level",
            "sources": [{"from": "header.level", "plus": 50}]}]);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(bytes[4], 9);
    assert!(notes.iter().any(|n| n.code == code::OUT_OF_RANGE));
}

#[test]
fn a_calculated_value_of_a_list_source_and_an_operand_outside_the_list_uses_both_per_entry() {
    let level = i64::from(src()[4]);
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.row.freq", "to_path": "rows[].freq", "sources": [
            {"from": "rows[].freq", "plus": "header.level"}]}]);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (bytes, _) = convert_defaults(&kit, &src()).unwrap();
    let rows = rows_of(&bytes);
    // each entry holds its own frequency plus the one level; the filtered entry (row 2) keeps the default
    assert_eq!(rows[0][..2], ((100 + level) as u16).to_be_bytes());
    assert_eq!(rows[1][..2], ((200 + level) as u16).to_be_bytes());
    assert_eq!(rows[3][..2], ((400 + level) as u16).to_be_bytes());
    // a first source in the list, a fallback outside it: an entry without a list value takes the fallback
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.row.freq", "to_path": "rows[].freq", "sources": [
            {"from": "rows[].nothing"}, {"from": "header.level"}]}]);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (bytes, _) = convert_defaults(&kit, &src()).unwrap();
    let rows = rows_of(&bytes);
    for i in [0, 1, 3] {
        assert_eq!(rows[i][..2], (level as u16).to_be_bytes(), "row {i}");
    }
}

#[test]
fn a_constant_fills_every_converted_entry_of_a_list_that_only_calculated_values_fill() {
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.row.freq", "to_path": "rows[].freq", "sources": [
            {"from": "rows[].freq"}]}]);
        constant_mode_b(r);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    let rows = rows_of(&bytes);
    assert_eq!(rows[0][..3], [0, 100, 1]);
    assert_eq!(rows[1][..3], [0, 200, 1]);
    assert_eq!(rows[3][..3], [1, 144, 1]);
    // the entry that the filter drops takes no constant
    assert_eq!(rows[2][2], 0);
    assert_eq!(dropped(&notes), ["rows[2]"]);
}

#[test]
fn a_rule_text_never_shows_a_secret_value() {
    // the source pin is secret: the plain document holds a marker, the note text shows no value
    let kit = kit_rule(|r| {
        r["fields"] = json!([]);
        r["calculated"] = json!([{"to": "mini.header.level", "to_path": "header.level",
            "sources": [{"from": "header.pin", "plus": "header.nothing"}], "note": "level from {value}"}]);
        r["ignore"] = json!(["header", "rows"]);
    });
    let (_, notes) = convert_defaults(&kit, &src()).unwrap();
    let n = notes
        .iter()
        .find(|n| n.code == code::FIELD_MISSING)
        .unwrap();
    assert_eq!(n.text, "level from (value not shown)");
    assert_eq!((&n.from, &n.to), (&Value::Null, &Value::Null));
    // a secret target field: the number outside its range gives a note without a value
    let kit = kit_rule(|r| r["fields"][3]["multiply"] = json!(100));
    let (_, notes) = convert_defaults(&kit, &src()).unwrap();
    let n = notes.iter().find(|n| n.code == code::OUT_OF_RANGE).unwrap();
    assert_eq!((&n.from, &n.to), (&Value::Null, &Value::Null));
    assert!(!n.text.contains("700"), "{n:?}");
}

#[test]
fn the_options_of_a_conversion_are_checked_and_an_unknown_name_is_a_request_error() {
    let (kit, _) = mini::default_kit();
    let source = kit.parse(&src()).unwrap();
    let p = params();
    let options = PackOptions::from([("colour".to_owned(), "red".to_owned())]);
    let e = kit
        .convert_with_options(&source, "mini", "mini_image", None, &defaults(&p), &options)
        .unwrap_err();
    assert!(matches!(e, Error::Request(_)), "{e}");
    assert!(e.to_string().contains("colour"), "{e}");
    // no options: the same result as convert
    let a = kit
        .convert_with_options(
            &source,
            "mini",
            "mini_image",
            Some("copy"),
            &defaults(&p),
            &PackOptions::new(),
        )
        .unwrap();
    let b = kit
        .convert_by_key(&source, "mini", "mini_image", "copy", &defaults(&p))
        .unwrap();
    assert_eq!(a, b);
}

// ---------------------------------------------------------------------------------------------- review fixes

/// The rows of a conversion over defaults: the bytes of the four entries.
fn rows_of(bytes: &[u8]) -> Vec<&[u8]> {
    bytes[10..26].chunks(4).collect()
}

fn constant_mode_b(r: &mut Value) {
    r["constants"] = json!([{"to": "mini.row.mode", "to_path": "rows[].mode", "value": "b"}]);
}

#[test]
fn a_constant_never_fills_the_place_of_an_entry_that_a_filter_dropped() {
    // the filter of the rule drops the mode c of source row 2
    let kit = kit_rule(constant_mode_b);
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    let rows = rows_of(&bytes);
    // converted entries take the constant, the dropped place has the default of the target field
    assert_eq!(rows[0], [0, 100, 1, b'a']);
    assert_eq!(rows[1], [0, 200, 1, b'b']);
    assert_eq!(rows[2], [3, 232, 0, b'.']);
    assert_eq!(rows[3], [1, 144, 1, b'd']);
    assert_eq!(dropped(&notes), ["rows[2]"]);
    assert!(notes.iter().all(|n| !n.path.starts_with("rows[2].")));
    // over a template the place keeps the mode a of the template's row 2
    let template = kit
        .parse(&mini::image("M1", [(7, 0, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let (bytes, notes) = kit
        .convert(
            &kit.parse(&src()).unwrap(),
            "mini",
            "mini_image",
            &ConvertBase::Template(&template, &Params::new()),
        )
        .unwrap();
    assert_eq!(rows_of(&bytes)[2], [0, 7, 0, b'q']);
    assert_eq!(rows_of(&bytes)[0], [0, 100, 1, b'a']);
    assert_eq!(dropped(&notes), ["rows[2]"]);
}

#[test]
fn a_mapped_source_value_replaces_the_constant_and_a_map_drop_leaves_the_place_without_it() {
    let kit = kit_rule(|r| {
        constant_mode_b(r);
        r["fields"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from": "rows[].mode", "to": "mini.row.mode", "to_path": "rows[].mode"}));
        r["ignore"] = json!(["header.magic", "header.model_code"]);
    });
    let (bytes, _) = convert_defaults(&kit, &src()).unwrap();
    // source mode a replaces the constant b
    assert_eq!(rows_of(&bytes)[0][2], 0);
    assert_eq!(rows_of(&bytes)[1][2], 1);
    // a number map drops entry 400: the constant goes only to the kept entries
    let kit = kit_rule(|r| {
        constant_mode_b(r);
        r["number_map"] = rows_map(json!([{"from": 100, "count": 1, "to": 0}]));
    });
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(rows_of(&bytes)[0], [0, 100, 1, b'a']);
    assert_eq!(rows_of(&bytes)[1], [3, 232, 0, b'.']);
    assert_eq!(dropped(&notes), ["rows[1]", "rows[2]", "rows[3]"]);
}

/// A spec whose first field with the doc_key `mode` belongs to another counted list (`mini.alt`, default c).
fn alt_spec(row_default: bool) -> &'static Spec {
    let files = mini::edit(mini::files(), "fields.json", |f| {
        let mark = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        let regions = f["regions"].as_array_mut().unwrap();
        regions.retain(|r| r["key"] != "mini_image.tail");
        regions.insert(
            0,
            mark(json!({"key": "mini_image.alts", "format": "mini_image", "layouts": ["main"], "offset": 26,
                "size": 4, "kind": "decoded", "name": "Alts", "record": "mini.alt", "count": 4})),
        );
        f["records"]
            .as_array_mut()
            .unwrap()
            .push(mark(json!({"key": "mini.alt", "name": "Alt", "size": 1})));
        f["fields"].as_array_mut().unwrap().insert(
            0,
            mark(json!({"key": "mini.alt.mode", "record": "mini.alt", "offset": 0, "size": 1, "type": "u8",
                "kind": "decoded", "doc_key": "mode", "default": "c", "enum": "mini.mode"})),
        );
        if !row_default {
            let i = f["fields"]
                .as_array()
                .unwrap()
                .iter()
                .position(|x| x["key"] == "mini.row.mode")
                .unwrap();
            f["fields"][i].as_object_mut().unwrap().remove("default");
        }
    });
    mini::spec(files).unwrap()
}

/// `fill_mapped` of `spec` over a template, for two mapped rows with no mode.
fn fill_rows(spec: &'static Spec) -> (Result<()>, Map<String, Value>, Vec<Note>) {
    let (kit, _) = mini::default_kit();
    let template = kit
        .parse(&mini::image("M1", [(7, 1, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let rule = spec.conversion("copy").unwrap();
    let mut cx = Ctx {
        spec,
        rule,
        factors: BTreeMap::new(),
        notes: Vec::new(),
        src_secret: false,
        kept: Default::default(),
    };
    let mut target = Map::new();
    target.insert("rows".into(), json!([{"freq": 1}, {"freq": 2}]));
    let caps = BTreeMap::from([("rows".to_owned(), 4)]);
    let r = cx.fill_mapped(
        &mut target,
        &["rows".to_owned()],
        &caps,
        &template,
        &Params::new(),
    );
    (r, target, cx.notes)
}

#[test]
fn a_mapped_list_takes_the_default_of_its_own_record_not_of_another_list() {
    let (r, target, notes) = fill_rows(alt_spec(true));
    r.unwrap();
    let rows = target["rows"].as_array().unwrap();
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|e| e["mode"] == "a"), "{rows:?}");
    let modes: Vec<&str> = notes
        .iter()
        .filter(|n| n.path.ends_with(".mode"))
        .map(|n| n.path.as_str())
        .collect();
    assert_eq!(modes, ["mini.row.mode"]);
}

#[test]
fn a_mapped_list_without_a_default_is_refused_whatever_another_list_has() {
    let (r, _, _) = fill_rows(alt_spec(false));
    let e = r.unwrap_err().to_string();
    assert!(
        e.contains("mini.row.mode") && !e.contains("mini.alt"),
        "{e}"
    );
}

#[test]
fn a_target_list_with_a_dotted_path_is_filled_at_its_own_place() {
    let (kit, _) = mini::default_kit();
    let template = kit
        .parse(&mini::image("M1", [(7, 1, b'q'); 4], [9, 9, 9, 9]))
        .unwrap();
    let (spec, _) = (kit.pack("mini").unwrap().spec(), 0);
    let rule = spec.conversion("copy").unwrap();
    let mut cx = Ctx {
        spec,
        rule,
        factors: BTreeMap::new(),
        notes: Vec::new(),
        src_secret: false,
        kept: Default::default(),
    };
    let mut target = Map::new();
    put(&mut target, "a.rows[].freq", Some(0), json!(5));
    let caps = BTreeMap::from([("a.rows".to_owned(), 3)]);
    cx.fill_mapped(
        &mut target,
        &["a.rows".to_owned()],
        &caps,
        &template,
        &Params::new(),
    )
    .unwrap();
    assert!(!target.contains_key("a.rows"), "{target:?}");
    assert_eq!(target["a"]["rows"].as_array().unwrap().len(), 3);
    assert_eq!(target["a"]["rows"][0]["freq"], 5);
    // a list the conversion has not made yet is made at its own place too
    let mut empty = Map::new();
    cx.fill_mapped(
        &mut empty,
        &["b.c.rows".to_owned()],
        &BTreeMap::new(),
        &template,
        &Params::new(),
    )
    .unwrap();
    assert!(!empty.contains_key("b.c.rows"));
    assert_eq!(empty["b"]["c"]["rows"], json!([]));
}

fn fixed_kit(fixed: Value, ranges: Value, edit: impl FnOnce(&mut Value)) -> crate::pack::Kit {
    kit_rule(|r| {
        r["number_map"] = rows_map(ranges);
        r["fixed_entries"] = fixed;
        edit(r);
    })
}

#[test]
fn a_fixed_entry_beyond_the_capacity_gives_one_note_and_the_result_keeps_the_capacity() {
    // three mapped entries (the filter drops 300) at 0, 1, 3 and fixed entries at 2 and 4: the table has four entries
    let kit = fixed_kit(
        json!([{"list": "rows", "entry": {"index": 2, "freq": 555, "tag": "f"}},
               {"list": "rows", "entry": {"index": 4, "freq": 556, "tag": "g"}}]),
        json!([{"from": 100, "count": 1, "to": 0}, {"from": 200, "count": 1, "to": 1},
               {"from": 400, "count": 1, "to": 3}]),
        |_| {},
    );
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(bytes.len(), 30);
    assert_eq!(rows_of(&bytes)[2], [2, 43, 0, b'f']);
    assert_eq!(rows_of(&bytes)[3], [1, 144, 0, b'd']);
    let beyond: Vec<&Note> = notes
        .iter()
        .filter(|n| n.code == code::ENTRY_DROPPED && n.path == "rows")
        .collect();
    assert_eq!(beyond.len(), 1, "{notes:?}");
    assert!(beyond[0].text.contains("rows") && beyond[0].text.contains("4 entries"));
    // the fixed entry within the capacity gives no such note
    let kit = fixed_kit(
        json!([{"list": "rows", "entry": {"index": 2, "freq": 555, "tag": "f"}}]),
        json!([{"from": 100, "count": 1, "to": 0}]),
        |_| {},
    );
    let (_, notes) = convert_defaults(&kit, &src()).unwrap();
    assert!(notes.iter().all(|n| n.path != "rows"), "{notes:?}");
}

#[test]
fn a_mapped_entry_beyond_the_capacity_is_dropped_with_its_note() {
    // three fixed entries come first: the mapped entries 11 and 12 sit at the positions 4 and 5
    let kit = fixed_kit(
        json!([{"list": "rows", "entry": {"index": 0, "freq": 1, "tag": "f"}},
               {"list": "rows", "entry": {"index": 1, "freq": 2, "tag": "g"}},
               {"list": "rows", "entry": {"index": 2, "freq": 3, "tag": "h"}}]),
        json!([{"from": 100, "count": 1, "to": 10}, {"from": 200, "count": 1, "to": 11},
               {"from": 400, "count": 1, "to": 12}]),
        |_| {},
    );
    let (bytes, notes) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(dropped(&notes).len(), 3, "{notes:?}");
    assert!(dropped(&notes).contains(&"rows[1]") && dropped(&notes).contains(&"rows[3]"));
    assert_eq!(rows_of(&bytes)[3][3], b'a');
}

#[test]
fn a_mapped_entry_replaces_a_fixed_entry_with_the_same_number() {
    let kit = fixed_kit(
        json!([{"list": "rows", "entry": {"index": 1, "freq": 555, "tag": "f"}}]),
        json!([{"from": 100, "count": 1, "to": 0}, {"from": 200, "count": 1, "to": 1}]),
        |_| {},
    );
    let (bytes, _) = convert_defaults(&kit, &src()).unwrap();
    assert_eq!(rows_of(&bytes)[1], [0, 200, 0, b'b']);
    assert!(!bytes.windows(2).any(|w| w == 555u16.to_be_bytes()));
}

#[test]
fn the_last_number_of_a_range_maps_and_the_next_is_outside_also_at_the_ends_of_the_integers() {
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([{"from": 100, "count": 2, "to": 0}]));
    });
    // 100 and 101 are in the range; 200 is not
    let source = mini::image(
        "M1",
        [
            (100, 0, b'a'),
            (101, 0, b'b'),
            (102, 0, b'c'),
            (99, 0, b'd'),
        ],
        [1, 2, 3, 4],
    );
    let (_, notes) = convert_defaults(&kit, &source).unwrap();
    assert_eq!(dropped(&notes), ["rows[2]", "rows[3]"]);
    // a range at the end of the 64-bit integers loads and converts without a panic
    let kit = kit_rule(|r| {
        r["number_map"] = rows_map(json!([{"from": i64::MAX - 1, "count": 1, "to": 0}]));
    });
    assert!(convert_defaults(&kit, &src()).is_ok());
}

/// A kit of the target `mini` and the source pack `mini2`, whose header level field has the given changes, and the
/// converted bytes and notes of an image whose level byte is `raw`. `edit` changes the rule `from_mini2`.
fn level_convert(
    source_level: Value,
    target_level: Value,
    raw: u8,
    edit: impl FnOnce(&mut Value),
) -> (Vec<u8>, Vec<Note>) {
    // `edit` changes the rule `from_mini2`
    let with_level = |change: Value| {
        mini::edit(mini::files(), "fields.json", |f| {
            let v = f["fields"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|x| x["key"] == "mini.header.level")
                .unwrap();
            for (k, x) in change.as_object().unwrap() {
                v[k] = x.clone();
            }
            if change.get("unset_value").is_some() {
                f["schema_version"] = json!("1.4.0");
            }
        })
    };
    let target_files = mini::edit(with_level(target_level), "conversion.json", |f| {
        let i = rule_of(f, "from_mini2");
        edit(&mut f["rules"][i]);
        if f["rules"][i].get("calculated").is_some() {
            f["schema_version"] = json!("1.1.0");
        }
    });
    let p2 = mini::pack("mini2", with_level(source_level));
    let kit = mini::kit(vec![mini::pack("mini", target_files), p2]);
    let mut bytes = src();
    bytes[4] = raw;
    let f = p2.formats()[0];
    let source = f.parse(f.detect(&bytes).unwrap(), &bytes).unwrap();
    let p = params();
    kit.convert(&source, "mini", "mini_image", &defaults(&p))
        .unwrap()
}

fn range_notes(notes: &[Note]) -> Vec<&Note> {
    notes
        .iter()
        .filter(|n| n.code == code::OUT_OF_RANGE && n.path == "header.level")
        .collect()
}

fn half() -> Value {
    json!({"type": "s8", "scale": 0.5, "default": 0, "range": {"min": 0, "max": 100}})
}

#[test]
fn a_number_on_a_step_is_kept_and_one_between_two_steps_takes_the_step_at_or_below() {
    // 10.5 between two fields of scale 0.5, in a rule file that declares schema 1.0.0: kept, no note
    let (bytes, notes) = level_convert(half(), half(), 21, |_| {});
    assert_eq!(bytes[4], 21);
    assert!(range_notes(&notes).is_empty());
    // to whole steps: 10, one note with 10.5 and 10
    let (bytes, notes) = level_convert(
        half(),
        json!({"default": 0, "range": {"min": 0, "max": 100}}),
        21,
        |_| {},
    );
    assert_eq!(bytes[4], 10);
    let n = range_notes(&notes);
    assert_eq!(n.len(), 1);
    assert_eq!((&n[0].from, &n[0].to), (&json!(10.5), &json!(10)));
    assert!(
        !n[0].text.contains("outside the target range"),
        "{}",
        n[0].text
    );
    // -2.5 gives -3
    let (fit_to, _) = fit(
        &serde_json::from_value(
            json!({"key": "k", "record": "r", "offset": 0, "size": 1, "type": "s8",
            "kind": "decoded"}),
        )
        .unwrap(),
        -2.5,
    );
    assert_eq!(fit_to, -3.0);
}

#[test]
fn a_value_between_steps_follows_the_minimum_the_maximum_and_the_bias() {
    let tens =
        |min: i64, max: i64| json!({"scale": 10, "default": 10, "range": {"min": min, "max": max}});
    let one = |n: &[&Note]| (n[0].from.clone(), n[0].to.clone());
    // steps of 10, minimum 5: 7 gives 10, one note
    let (bytes, notes) = level_convert(
        json!({"range": {"min": 0, "max": 100}}),
        tens(5, 100),
        7,
        |_| {},
    );
    assert_eq!(bytes[4], 1);
    let n = range_notes(&notes);
    assert_eq!((n.len(), one(&n)), (1, (json!(7), json!(10))));
    // steps of 10, maximum 25: 30 gives 20, the note holds 30
    let (bytes, notes) = level_convert(
        json!({"range": {"min": 0, "max": 100}}),
        tens(0, 25),
        30,
        |_| {},
    );
    assert_eq!(bytes[4], 2);
    let n = range_notes(&notes);
    assert_eq!((n.len(), one(&n)), (1, (json!(30), json!(20))));
    // above the maximum and between two steps: one note with the true value
    let (bytes, notes) = level_convert(
        json!({"range": {"min": 0, "max": 100}}),
        tens(0, 25),
        37,
        |_| {},
    );
    assert_eq!(bytes[4], 2);
    let n = range_notes(&notes);
    assert_eq!((n.len(), one(&n)), (1, (json!(37), json!(20))));
    // scale 5, bias 2: 14 gives 12
    let biased = json!({"scale": 5, "bias": 2, "default": 2, "range": {"min": 2, "max": 250}});
    let (bytes, notes) =
        level_convert(json!({"range": {"min": 0, "max": 100}}), biased, 14, |_| {});
    assert_eq!(bytes[4], 2);
    let n = range_notes(&notes);
    assert_eq!((n.len(), one(&n)), (1, (json!(14), json!(12))));
}

#[test]
fn a_calculated_result_between_steps_rounds_down_with_one_note() {
    let (bytes, notes) = level_convert(
        json!({"range": {"min": 0, "max": 100}}),
        json!({"scale": 10, "default": 10, "range": {"min": 0, "max": 100}}),
        7,
        |r| {
            r["fields"]
                .as_array_mut()
                .unwrap()
                .retain(|m| m["to"] != "mini.header.level");
            r["calculated"] = json!([{"to": "mini.header.level", "to_path": "header.level",
                "sources": [{"from": "header.level", "plus": 8}]}]);
        },
    );
    // 7 + 8 = 15 gives 10
    assert_eq!(bytes[4], 1);
    let n = range_notes(&notes);
    assert_eq!(n.len(), 1);
    assert_eq!((&n[0].from, &n[0].to), (&json!(15), &json!(10)));
}

#[test]
fn a_secret_note_holds_no_values_and_an_unset_source_gives_the_unset_value() {
    let (_, notes) = level_convert(
        json!({"range": {"min": 0, "max": 100}}),
        json!({"secret": true, "scale": 10, "default": 10, "range": {"min": 0, "max": 100}}),
        7,
        |_| {},
    );
    let n = range_notes(&notes);
    assert_eq!(n.len(), 1);
    assert_eq!((&n[0].from, &n[0].to), (&Value::Null, &Value::Null));
    assert!(!n[0].text.contains('7'), "{}", n[0].text);
    // an unset source value gives the unset_value of the target, outside its range, with no note
    let unset = |extra: Value| {
        let mut v = json!({"unset_value": 255, "range": {"min": 0, "max": 100}});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    let (bytes, notes) = level_convert(
        unset(json!({})),
        unset(json!({"scale": 10, "default": 10, "unset_value": 250})),
        255,
        |_| {},
    );
    assert_eq!(bytes[4], 25);
    assert!(range_notes(&notes).is_empty());
}

#[test]
fn a_number_of_a_pack_type_is_not_rounded() {
    let f: Field =
        serde_json::from_value(json!({"key": "k", "record": "r", "offset": 0, "size": 1,
        "type": "odd", "kind": "decoded", "scale": 10, "range": {"min": 0, "max": 100}}))
        .unwrap();
    assert_eq!(fit(&f, 7.5), (7.5, false));
    assert_eq!(fit(&f, 101.0), (100.0, true));
    assert_eq!(number_value(11.0), json!(11));
    assert_eq!(number_value(10.5), json!(10.5));
}

// ---------------------------------------------------------------------------- fixed entries in new forms (R5.12)

/// A made-up pack whose rows hold a value that a `value_select` field names by the enum of the selected case, and a
/// field of a pack type (`demo_tone`). The conversion of a file into the same format runs through a rule with fixed
/// entries that hold these forms, and the tests check the converted values and the built bytes.
mod typed {
    use super::*;
    use crate::detect::Detected;
    use crate::document::{Document, ImportOptions, Parsed};
    use crate::field_type::{FieldType, FieldTypes};
    use crate::format::walker::{At, Codec, EncodeOptions};
    use crate::format::{decoded_parse, Format};
    use crate::secrets::Secrets;
    use crate::testkit::DemoTone;
    use rigpack_spec::{Error, Spec};

    static TYPES: [&dyn FieldType; 1] = [&DemoTone];

    /// 1 byte level, then two rows of 3 bytes: `v` (selected by `sel`), `sel` and `tone`.
    const SIZE: usize = 7;

    struct TyFormat {
        spec: &'static Spec,
    }

    impl TyFormat {
        fn codec(&self) -> Codec<'static> {
            Codec::new(self.spec, FieldTypes::new(&TYPES))
        }
    }

    impl Format for TyFormat {
        fn key(&self) -> &'static str {
            "ty_image"
        }

        fn detect(&self, bytes: &[u8]) -> Option<Detected> {
            (bytes.len() == SIZE).then(|| Detected::new("ty_image", "main", "TY-1", SIZE))
        }

        fn parse(&self, d: Detected, bytes: &[u8]) -> rigpack_spec::Result<Parsed> {
            let c = self.codec();
            let mut head = Map::new();
            c.decode_record(
                "ty.head",
                &bytes[0..1],
                At::new(0, "ty_image.head"),
                &mut head,
            )?;
            let mut rows = Vec::new();
            for i in 0..2 {
                let at = 1 + 3 * i;
                let mut row = Map::new();
                c.decode_record(
                    "ty.row",
                    &bytes[at..at + 3],
                    At::new(at, "ty_image.rows"),
                    &mut row,
                )?;
                row.insert("index".into(), i.into());
                rows.push(Value::Object(row));
            }
            let mut doc = Map::new();
            doc.insert("header".into(), Value::Object(head));
            doc.insert("rows".into(), Value::Array(rows));
            Ok(decoded_parse(
                d,
                bytes,
                "ty",
                doc,
                Vec::new(),
                Secrets::new(),
            ))
        }

        fn import(
            &self,
            doc: &Document,
            _options: &ImportOptions,
        ) -> rigpack_spec::Result<Vec<u8>> {
            let c = self.codec();
            let mut buf = vec![0u8; SIZE];
            let head = doc
                .get("header")
                .ok_or_else(|| Error::Document("no header".into()))?;
            c.encode_record("ty.head", head, &mut buf, 0, EncodeOptions::STRICT)?;
            let rows = doc.get("rows").and_then(Value::as_array);
            for (i, r) in rows
                .ok_or_else(|| Error::Document("no rows".into()))?
                .iter()
                .enumerate()
            {
                c.encode_entry(
                    "ty.row",
                    "rows",
                    i,
                    r,
                    &mut buf,
                    1 + 3 * i,
                    EncodeOptions::STRICT,
                )?;
            }
            Ok(buf)
        }
    }

    struct TyPack {
        spec: &'static Spec,
        formats: &'static [&'static dyn Format],
    }

    impl Pack for TyPack {
        fn id(&self) -> &'static str {
            "ty"
        }
        fn display_name(&self) -> &'static str {
            "Typed (test)"
        }
        fn spec(&self) -> &'static Spec {
            self.spec
        }
        fn formats(&self) -> &'static [&'static dyn Format] {
            self.formats
        }
        fn field_types(&self) -> &'static [&'static dyn FieldType] {
            &TYPES
        }
    }

    fn kit(fixed: Value) -> crate::pack::Kit {
        let marked = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        let field =
            |key: &str, record: &str, offset: usize, ty: &str, doc_key: &str, extra: Value| {
                let mut v = marked(
                    json!({"key": key, "record": record, "offset": offset, "size": 1,
                "type": ty, "kind": "decoded", "doc_key": doc_key}),
                );
                for (k, x) in extra.as_object().unwrap() {
                    v[k] = x.clone();
                }
                v
            };
        let fields = json!({
            "schema_version": "1.1.0", "spec_version": "1.0.0",
            "formats": [marked(json!({"key": "ty_image", "name": "Typed", "radio": "TY-1",
                "build_from_defaults": true, "layouts": [{"name": "main", "size": SIZE, "models": ["M1"]}]}))],
            "regions": [
                marked(json!({"key": "ty_image.head", "format": "ty_image", "layouts": ["main"], "offset": 0,
                    "size": 1, "kind": "structure", "name": "Head", "record": "ty.head"})),
                marked(json!({"key": "ty_image.rows", "format": "ty_image", "layouts": ["main"], "offset": 1,
                    "size": 6, "kind": "decoded", "name": "Rows", "record": "ty.row", "count": 2})),
            ],
            "records": [
                marked(json!({"key": "ty.head", "name": "Head", "size": 1})),
                marked(json!({"key": "ty.row", "name": "Row", "size": 3})),
            ],
            "fields": [
                field("ty.head.level", "ty.head", 0, "u8", "level", json!({"default": 1})),
                field("ty.row.v", "ty.row", 0, "u8", "v", json!({"default": 0,
                    "value_select": {"selector": "ty.row.sel", "cases": [
                        {"value": 0, "enum": "ty.level"}, {"value": 1, "offset": 0}]}})),
                field("ty.row.sel", "ty.row", 1, "u8", "sel", json!({"default": 0})),
                field("ty.row.tone", "ty.row", 2, "demo_tone", "tone", json!({"default": "T00"})),
            ],
        });
        let enums = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "enums": [marked(json!({
            "key": "ty.level", "name": "Level", "values": [{"value": 40, "name": "HIGH"}, {"value": 7, "name": "LOW"}]}))]});
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01",
            "radios": ["TY-1"], "models": [{"code": "M1", "verified": true}]});
        let key = "copy";
        let map =
            |from: &str, to: &str, path: &str| json!({"from": from, "to": to, "to_path": path});
        let conversion = json!({"schema_version": "1.1.0", "spec_version": "1.0.0", "rules": [{
            "key": key, "source": {"pack": "ty", "format": "ty_image"}, "target": "ty_image",
            "fields": [map("header.level", "ty.head.level", "header.level"),
                map("rows[].v", "ty.row.v", "rows[].v"),
                map("rows[].sel", "ty.row.sel", "rows[].sel"),
                map("rows[].tone", "ty.row.tone", "rows[].tone")],
            "number_map": [{"list": "rows", "source_key": "index", "target_key": "index",
                "ranges": [{"from": 0, "count": 1, "to": 0}]}],
            "fixed_entries": fixed,
        }]});
        let spec = mini::spec(vec![
            ("fields.json", fields),
            ("enums.json", enums),
            ("version.json", version),
            ("conversion.json", conversion),
        ])
        .expect("the dictionary loads");
        let format: &'static TyFormat = Box::leak(Box::new(TyFormat { spec }));
        let formats: &'static [&'static dyn Format] = Box::leak(Box::new([format as &dyn Format]));
        let pack: &'static TyPack = Box::leak(Box::new(TyPack { spec, formats }));
        crate::pack::Kit::new(Box::leak(Box::new([pack as &dyn Pack])))
    }

    /// The bytes of the target for the source file and fixed entry `entry` at the index 1.
    fn converted(entry: Value) -> (Vec<u8>, Value) {
        let kit = kit(json!([{"list": "rows", "entry": entry}]));
        // the level, the row 0 (v 5, sel 1, tone T09) and the row 1 (v 6, sel 1, tone T08)
        let source = kit.parse(&[3, 5, 1, 9, 6, 1, 8]).unwrap();
        let p = params();
        let (bytes, _) = kit
            .convert(&source, "ty", "ty_image", &defaults(&p))
            .unwrap();
        let target = kit.parse(&bytes).unwrap();
        (
            bytes,
            target
                .export(crate::document::ExportOptions::default())
                .unwrap(),
        )
    }

    /// A fixed entry holds the enum name of a case of a `value_select` field: the target entry holds it, and the built
    /// bytes hold its code. When the conversion drops or changes the form, the entry holds another value.
    #[test]
    fn a_fixed_entry_with_the_name_of_a_value_select_case_is_converted() {
        let (bytes, doc) = converted(json!({"index": 1, "v": "HIGH", "sel": 0, "tone": "T01"}));
        assert_eq!(doc["rows"][1]["v"], "HIGH");
        assert_eq!(&bytes[4..7], &[40, 0, 1]);
        // the mapped entry stays
        assert_eq!(&bytes[1..4], &[5, 1, 9]);
    }

    /// A fixed entry holds a value for a field of a pack type: the target entry holds it and the bytes hold its code.
    #[test]
    fn a_fixed_entry_with_a_value_of_a_pack_type_is_converted() {
        let (bytes, doc) = converted(json!({"index": 1, "v": 3, "sel": 1, "tone": "T42"}));
        assert_eq!(doc["rows"][1]["tone"], "T42");
        assert_eq!(&bytes[4..7], &[3, 1, 42]);
    }
}
