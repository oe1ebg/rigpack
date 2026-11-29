//! Unit tier of the notes file `tc_notes` (F31): detection, the round trips, the parse refusals, the size that follows
//! the notes and the edit API column. Images are built from zeros and a few made-up bytes.

use serde_json::{json, Value};

use rigpack_codec::edit_api::{channels_delete, channels_get, channels_set};
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::{ExportMode, ExportOptions, ImportOptions, Kit, Parsed};

use super::*;

static KIT: Kit = Kit::new(&[&TOYCLONE]);
const LIST: &str = "tc.channels";

fn image() -> Vec<u8> {
    let mut b = vec![
        0u8;
        toyclone_spec()
            .format(IMAGE)
            .unwrap()
            .layout("a")
            .unwrap()
            .size
    ];
    b[..4].copy_from_slice(b"TCIM");
    b[4..8].copy_from_slice(b"TC1A");
    b[8..16].copy_from_slice(b"1.00    ");
    b
}

/// A notes file: the header, the image and the notes table (slot, text) in file order.
fn notes_file(notes: &[(u8, &str)]) -> Vec<u8> {
    let mut b = b"TCNTTC1A".to_vec();
    b.extend(image());
    b.push(notes.len() as u8);
    for (slot, text) in notes {
        b.extend([*slot, text.len() as u8]);
        b.extend(text.as_bytes());
    }
    b
}

fn parse(bytes: &[u8]) -> Parsed {
    KIT.parse(bytes).unwrap()
}

/// The import options that put the secrets of the (note-less) base file back.
fn with_secrets() -> ImportOptions {
    ImportOptions {
        secrets: SecretsSource::Original(parse(&notes_file(&[])).secrets()),
        ..ImportOptions::default()
    }
}

fn text_of(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[test]
fn a_notes_file_is_detected_by_content_and_no_other_format_takes_it() {
    let file = notes_file(&[(1, "a")]);
    assert_eq!(parse(&file).detected().format, NOTES);
    assert_eq!(parse(&image()).detected().format, IMAGE);
    for f in KIT.packs()[0].formats() {
        assert_eq!(f.detect(&file).is_some(), f.key() == NOTES, "{}", f.key());
        assert_eq!(
            f.detect(&image()).is_some(),
            f.key() == IMAGE,
            "{}",
            f.key()
        );
    }
    // a table that does not end at the end of the file is not a notes file
    let mut longer = file.clone();
    longer.push(0);
    assert!(TcNotes.detect(&longer).is_none());
}

#[test]
fn parse_build_and_the_lossless_round_trip_are_byte_identical() {
    for notes in [
        vec![],
        vec![(1u8, "one"), (7, "seven")],
        vec![(2, "Zürich ☕")],
    ] {
        let file = notes_file(&notes);
        let p = parse(&file);
        assert_eq!(KIT.build(&p).unwrap(), file);
        let doc = p.export(ExportOptions::default()).unwrap();
        assert_eq!(doc["notes"].as_array().unwrap().len(), notes.len());
        let again = KIT
            .import(
                &doc,
                &ImportOptions {
                    secrets: SecretsSource::Original(p.secrets()),
                    ..ImportOptions::default()
                },
            )
            .unwrap();
        assert_eq!(again, file);
        let plain = p
            .export(ExportOptions {
                mode: ExportMode::Plain,
            })
            .unwrap();
        assert_eq!(plain["notes"], doc["notes"]);
    }
}

#[test]
fn the_embedded_image_is_the_image_and_the_document_is_its_document() {
    let file = notes_file(&[(1, "a")]);
    assert_eq!(&file[8..8 + image().len()], image().as_slice());
    let a = parse(&file).export(ExportOptions::default()).unwrap();
    let b = parse(&image()).export(ExportOptions::default()).unwrap();
    for k in ["channels", "settings", "slots", "header"] {
        assert_eq!(a[k], b[k], "{k}");
    }
    assert_eq!(a["notes_header"], json!({"magic": "TCNT", "model": "TC1A"}));
}

#[test]
fn a_notes_file_that_cannot_be_read_is_refused_with_the_region_and_an_offset() {
    let base = notes_file(&[]);
    let at = base.len() - 1;
    let with = |tail: &[u8]| {
        let mut b = base[..at].to_vec();
        b.extend(tail);
        b
    };
    let cases: [(Vec<u8>, &str); 4] = [
        (with(&[1, 3, 9, b'a']), "runs past the end"),
        (with(&[1, 100, 1, b'a']), "outside the table"),
        (with(&[2, 3, 1, b'a', 3, 1, b'b']), "listed twice"),
        (with(&[1, 3, 1, 0xFF]), "not valid"),
    ];
    for (bytes, what) in cases {
        // such a file is not detected: it is identified loosely and the parse names the problem
        let d = rigpack_codec::Detected::new(NOTES, "a", RADIO, bytes.len());
        let Err(e) = TcNotes.parse(d, &bytes) else {
            panic!("the file was accepted");
        };
        let e = text_of(e);
        assert!(e.contains("tc_notes.notes") && e.contains(what), "{e}");
        assert!(e.contains("offset"), "{e}");
    }
}

#[test]
fn the_file_grows_and_shrinks_with_the_notes_and_the_image_stays() {
    let none = notes_file(&[]);
    let doc = |p: &Parsed| p.export(ExportOptions::default()).unwrap();
    let build = |d: &Value| KIT.import(d, &with_secrets()).unwrap();
    let mut d = doc(&parse(&none));
    d["notes"] = json!([{"slot": 4, "value": "abcdef"}]);
    let one = build(&d);
    // n bytes of text plus the slot and the length byte
    assert_eq!(one.len(), none.len() + 6 + 2);
    assert_eq!(
        one[16..16 + image().len() - 8],
        none[16..16 + image().len() - 8]
    );
    assert_eq!(one[8..8 + image().len()], image()[..]);
    assert_eq!(one[one.len() - 8], 4 /* slot */);
    d["notes"] = json!([{"slot": 4, "value": "abcdefghi"}]);
    assert_eq!(build(&d).len(), one.len() + 3);
    d["notes"] = json!([]);
    assert_eq!(build(&d), none);
    // the count always equals the entries written, in document order
    d["notes"] = json!([{"slot": 9, "value": "x"}, {"slot": 2, "value": "y"}]);
    let two = build(&d);
    assert_eq!(two[8 + image().len()], 2);
    assert_eq!(two[8 + image().len() + 1], 9);
}

#[test]
fn an_import_refusal_names_the_attribute_and_the_slot_but_not_the_text() {
    let doc = parse(&notes_file(&[]))
        .export(ExportOptions::default())
        .unwrap();
    let max = toyclone_spec()
        .attribute(NOTES_ATTRIBUTE)
        .unwrap()
        .max_bytes;
    let long = "x".repeat(max + 1);
    let cases = [
        (json!([{"slot": 3, "value": long}]), "longer than max_bytes"),
        (
            json!([{"slot": 3, "value": "s3cret"}, {"slot": 3, "value": "s3cret"}]),
            "listed twice",
        ),
        (
            json!([{"slot": 100, "value": "s3cret"}]),
            "outside the table",
        ),
    ];
    for (notes, what) in cases {
        let mut d = doc.clone();
        d["notes"] = notes;
        let e = text_of(KIT.import(&d, &with_secrets()).unwrap_err());
        assert!(
            e.contains(NOTES_ATTRIBUTE) && e.contains("slot") && e.contains(what),
            "{e}"
        );
        assert!(!e.contains("s3cret") && !e.contains("xxxx"), "{e}");
    }
}

// ------------------------------------------------------------------------------------------------ the edit API

fn live_file() -> Vec<u8> {
    // slot 0 is made live by an edit: create it with the made-up values
    let p = parse(&notes_file(&[]));
    let set = channels_set(
        &KIT,
        &p,
        LIST,
        0,
        &json!({"name": "N0", "rx_hz": 145700000}),
    )
    .unwrap();
    set.outcome.bytes.unwrap()
}

#[test]
fn the_note_is_an_extra_string_column_of_the_slot_table_for_a_notes_file_only() {
    let p = parse(&notes_file(&[(0, "hello")]));
    let got = channels_get(&KIT, &p, LIST).unwrap();
    let col = got
        .columns
        .iter()
        .find(|c| c.key == "note")
        .expect("a note column");
    assert_eq!(col.ty, "string");
    assert!(!col.read_only);
    assert_eq!(col.range.as_ref().unwrap()["max"], 40);
    assert!(got.entries.iter().all(|e| e["note"].is_string()));
    // an image has no such column and its entries have no such key
    let plain = channels_get(&KIT, &parse(&image()), LIST).unwrap();
    assert!(!plain.columns.iter().any(|c| c.key == "note"));
    assert!(plain.entries.iter().all(|e| e.get("note").is_none()));
}

#[test]
fn setting_changing_and_clearing_a_note_grows_and_shrinks_the_file() {
    let file = live_file();
    let image_of = |b: &[u8]| b[8..8 + image().len()].to_vec();
    let set = |bytes: &[u8], v: Value| {
        let p = parse(bytes);
        channels_set(&KIT, &p, LIST, 0, &json!({ "note": v })).unwrap()
    };
    let grown = set(&file, json!("hello")).outcome.bytes.unwrap();
    assert_eq!(grown.len(), file.len() + 5 + 2);
    assert_eq!(image_of(&grown), image_of(&file));
    let got = channels_get(&KIT, &parse(&grown), LIST).unwrap();
    assert_eq!(got.entries[0]["note"], "hello");
    let changed = set(&grown, json!("hi")).outcome.bytes.unwrap();
    assert_eq!(changed.len(), grown.len() - 3);
    for clear in [json!(""), Value::Null] {
        let shrunk = set(&grown, clear).outcome.bytes.unwrap();
        assert_eq!(shrunk, file);
    }
}

#[test]
fn a_created_entry_carries_its_note_and_a_delete_drops_it() {
    let p = parse(&notes_file(&[]));
    let made = channels_set(
        &KIT,
        &p,
        LIST,
        3,
        &json!({"name": "N3", "rx_hz": 145700000, "note": "born"}),
    )
    .unwrap();
    assert!(made.created && made.changed.iter().any(|k| k == "note"));
    let bytes = made.outcome.bytes.unwrap();
    let doc = parse(&bytes).export(ExportOptions::default()).unwrap();
    assert_eq!(doc["notes"], json!([{"slot": 3, "value": "born"}]));
    let gone = channels_delete(&KIT, &parse(&bytes), LIST, &[3]).unwrap();
    let after = parse(&gone.outcome.bytes.unwrap());
    assert_eq!(
        after.export(ExportOptions::default()).unwrap()["notes"],
        json!([])
    );
}

#[test]
fn a_bad_note_is_an_invalid_request_that_names_the_column_not_the_value() {
    let p = parse(&live_file());
    for v in [json!("y".repeat(41)), json!(7), json!(["z"])] {
        let e = channels_set(&KIT, &p, LIST, 0, &json!({ "note": v })).unwrap_err();
        let m = e.to_string();
        assert!(
            m.contains("note") && !m.contains("yyyy") && !m.contains("z\""),
            "{m}"
        );
    }
}
