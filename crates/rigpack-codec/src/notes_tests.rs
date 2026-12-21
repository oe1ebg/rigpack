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
    assert_eq!(code::ALL.len(), 8);
    assert!(code::ALL.contains(&code::REWRITTEN));
}

#[test]
fn a_rewritten_secret_note_has_no_value() {
    let n = Note::secret(code::REWRITTEN, "tc.settings.lock", "rewritten");
    let text = serde_json::to_string(&n.to_json()).unwrap();
    assert_eq!((&n.from, &n.to), (&Value::Null, &Value::Null));
    assert!(text.contains("\"from\":null") && text.contains("\"to\":null"));
}

fn one_of_each() -> Vec<Note> {
    code::ALL
        .iter()
        .map(|c| Note::new(c, "tc.settings.x", json!(1), json!("a"), "text"))
        .chain([Note::secret(code::DEFAULTED, "tc.settings.lock", "secret")])
        .collect()
}

#[test]
fn build_and_convert_results_follow_their_schemas() {
    use rigpack_spec::schema::{validate, validate_def};
    let bytes = [0u8, 1, 2, 255];
    let notes = one_of_each();
    let b = build_json(&bytes, &notes);
    assert_eq!(b["bytes"], 4);
    assert_eq!(b["sha256"].as_str().unwrap().len(), 64);
    validate_def("build_result.schema.json", "build_facts", &b, "build_json").unwrap();
    let mut with_data = b.clone();
    with_data["data"] = json!("000102ff");
    validate_def(
        "build_result.schema.json",
        "build_result",
        &with_data,
        "build_result",
    )
    .unwrap();
    assert!(validate_def("build_result.schema.json", "build_facts", &with_data, "x").is_err());
    let c = convert_json("tc", "tc_image", &bytes, &notes);
    assert_eq!(
        (&c["pack"], &c["format"]),
        (&json!("tc"), &json!("tc_image"))
    );
    validate("convert.schema.json", &c, "convert_json").unwrap();
    // an empty result is valid too
    validate("build_result.schema.json", &build_json(&[], &[]), "empty").unwrap();
}

#[test]
fn a_bad_note_or_result_is_refused_by_the_schemas() {
    use rigpack_spec::schema::{validate, validate_def};
    let mut missing = build_json(&[1], &[n("t")]);
    missing["notes"][0].as_object_mut().unwrap().remove("to");
    assert!(validate_def("build_result.schema.json", "build_facts", &missing, "x").is_err());
    let upper = build_json(
        &[1],
        &[Note::new("Defaulted", "p", Value::Null, Value::Null, "t")],
    );
    assert!(validate_def("build_result.schema.json", "build_facts", &upper, "x").is_err());
    let mut c = convert_json("tc", "f", &[1], &[]);
    c.as_object_mut().unwrap().remove("format");
    assert!(validate("convert.schema.json", &c, "x").is_err());
    let mut extra = build_json(&[1], &[]);
    extra["other"] = json!(1);
    assert!(validate("build_result.schema.json", &extra, "x").is_err());
}
