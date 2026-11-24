use super::*;
use serde_json::json;

fn n(text: &str) -> Note {
    Note::new(code::DEFAULTED, "p", Value::Null, json!(1), text)
}

#[test]
fn the_summary_lists_each_text_once_sorted_with_its_count() {
    let notes = [n("b text"), n("a text"), n("a text"), n("a text")];
    assert_eq!(
        summary(&notes),
        ["a text (3 entries)".to_owned(), "b text".to_owned()]
    );
    assert!(summary(&[]).is_empty());
}

#[test]
fn a_secret_note_holds_no_value() {
    let s = Note::secret(
        code::DEFAULTED,
        "tc.settings.lock_code",
        "the default is used",
    );
    assert_eq!((&s.from, &s.to), (&Value::Null, &Value::Null));
    let text = serde_json::to_string(&notes_json(&[s])).unwrap();
    assert!(!text.contains("1234"));
}

#[test]
fn a_note_serialises_with_exactly_five_keys_and_reads_back() {
    let note = Note::new(code::OUT_OF_RANGE, "a.b", json!(11), json!(9), "t");
    let v = note.to_json();
    let mut keys: Vec<&str> = v.as_object().unwrap().keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["code", "from", "path", "text", "to"]);
    assert_eq!(Note::from_json(&v), Some(note));
    assert_eq!(Note::from_json(&json!({"code": "x"})), None);
    assert_eq!(code::ALL.len(), 7);
}
