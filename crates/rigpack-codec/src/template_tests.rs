use serde_json::json;

use super::*;
use crate::testkit::mini;

fn img(tail: [u8; 4]) -> Vec<u8> {
    mini::image(
        "M1",
        [
            (100, 0, b'a'),
            (200, 1, b'b'),
            (300, 2, b'c'),
            (400, 0, b'd'),
        ],
        tail,
    )
}

#[test]
fn a_document_changes_one_row_and_one_setting_and_the_rest_stays() {
    let (kit, _) = mini::default_kit();
    let t = kit.parse(&img([1, 2, 3, 4])).unwrap();
    let doc = json!({"header": {"level": 8}, "rows": [{}, {"freq": 999}]});
    let (bytes, notes) = kit.merge_into_template(&t, &doc).unwrap();
    let mut want = img([1, 2, 3, 4]);
    want[4] = 8;
    want[14..16].copy_from_slice(&999u16.to_be_bytes());
    assert_eq!(bytes, want);
    assert!(notes.is_empty());
}

#[test]
fn the_own_lossless_export_of_a_template_gives_its_bytes() {
    let (kit, _) = mini::default_kit();
    let bytes = img([9, 9, 9, 9]);
    let t = kit.parse(&bytes).unwrap();
    let doc = t
        .export(ExportOptions {
            mode: ExportMode::Lossless,
        })
        .unwrap();
    assert_eq!(kit.merge_into_template(&t, &doc).unwrap().0, bytes);
}

#[test]
fn unknown_hex_of_the_document_wins_and_an_absent_one_keeps_the_template() {
    let (kit, _) = mini::default_kit();
    let t = kit.parse(&img([1, 2, 3, 4])).unwrap();
    let doc = json!({"unknown_hex": [{"name": "tail", "offset": 26, "length": 4, "unknown_hex": "0a0b0c0d"}]});
    assert_eq!(
        kit.merge_into_template(&t, &doc).unwrap().0,
        img([10, 11, 12, 13])
    );
    let (bytes, _) = kit
        .merge_into_template(&t, &json!({"header": {"level": 1}}))
        .unwrap();
    assert_eq!(&bytes[26..], [1, 2, 3, 4]);
    // an entry the document does not overlap stays
    let doc = json!({"unknown_hex": [{"name": "x", "offset": 0, "length": 1, "zero": true}]});
    assert_eq!(
        &kit.merge_into_template(&t, &doc).unwrap().0[26..],
        [1, 2, 3, 4]
    );
}

#[test]
fn a_document_for_another_model_size_or_layout_is_refused_without_the_values() {
    let (kit, _) = mini::default_kit();
    let t = kit.parse(&img([0; 4])).unwrap();
    for (doc, words, hidden) in [
        (
            json!({"layout": "wide"}),
            ["layout variant"],
            ["wide", "main"],
        ),
        (
            json!({"header": {"model_code": "M2"}}),
            ["model"],
            ["M2", "M1"],
        ),
        (
            json!({"source": {"file": {"size": 99}}}),
            ["image size"],
            ["99", "30"],
        ),
    ] {
        let e = kit.merge_into_template(&t, &doc).unwrap_err().to_string();
        for w in words {
            assert!(e.contains(w), "{e} lacks {w}");
        }
        for w in hidden {
            assert!(!e.contains(w), "{e} shows {w}");
        }
    }
    // the same values are not a mismatch
    let ok =
        json!({"layout": "main", "header": {"model_code": "M1"}, "source": {"file": {"size": 30}}});
    assert!(kit.merge_into_template(&t, &ok).is_ok());
}

#[test]
fn the_merge_rules_by_value_kind() {
    let mut base =
        json!({"a": {"x": 1, "y": 2}, "list": [1, 2, 3], "objs": [{"k": 1}, {"k": 2}], "s": "old"});
    let over = json!({"a": {"y": 9, "z": 3}, "list": [7], "objs": [{"j": 5}, {}, {"k": 3}], "s": {"now": "object"}});
    merge_value(&mut base, &over);
    assert_eq!(base["a"], json!({"x": 1, "y": 9, "z": 3}));
    assert_eq!(base["list"], json!([7]));
    assert_eq!(base["objs"], json!([{"k": 1, "j": 5}, {"k": 2}, {"k": 3}]));
    assert_eq!(base["s"], json!({"now": "object"}));
    // unknown_hex that is not a list replaces; entries without a range stay
    let mut b = json!({"unknown_hex": [{"name": "n"}]});
    merge_value(&mut b, &json!({"unknown_hex": "x"}));
    assert_eq!(b["unknown_hex"], "x");
    let mut b = json!({"unknown_hex": [{"name": "n"}]});
    merge_value(
        &mut b,
        &json!({"unknown_hex": [{"offset": 4, "length": 2}]}),
    );
    assert_eq!(b["unknown_hex"].as_array().unwrap().len(), 2);
}

#[test]
fn the_notes_of_the_format_come_after_a_merge_and_the_format_gets_no_seed_source() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static PROBE: AtomicBool = AtomicBool::new(true);
    static SEEDS: crate::DeterministicSeeds = crate::DeterministicSeeds::new(3);
    let note = crate::notes::Note::new("rewritten", "header.level", json!(1), json!(5), "t");
    let kit = mini::kit(vec![mini::pack_with_note(
        "mini",
        mini::files(),
        note.clone(),
        &PROBE,
    )])
    .with_seed_source(&SEEDS);
    let t = kit.parse(&img([1, 2, 3, 4])).unwrap();
    let (_, notes) = kit.merge_into_template(&t, &json!({})).unwrap();
    assert_eq!(notes, [note]);
    assert!(!PROBE.load(Ordering::SeqCst));
}
