//! Notes (ADR 0018): what a conversion or a build from defaults did that the caller may want to know. A note never
//! blocks a build; only a `refuse` entry of a conversion rule turns a note code into a refusal.

use std::collections::BTreeMap;

use serde_json::{json, Value};

/// The note codes.
pub mod code {
    pub const OUT_OF_RANGE: &str = "out-of-range";
    pub const ENUM_UNMAPPED: &str = "enum-unmapped";
    pub const TEXT_CHARSET: &str = "text-charset";
    pub const TEXT_TRUNCATED: &str = "text-truncated";
    pub const FIELD_MISSING: &str = "field-missing";
    pub const ENTRY_DROPPED: &str = "entry-dropped";
    pub const DEFAULTED: &str = "defaulted";
    /// The format wrote another value than the document holds (ADR 0050). A conversion rule cannot refuse on it.
    pub const REWRITTEN: &str = "rewritten";

    /// Every code.
    pub const ALL: [&str; 8] = [
        OUT_OF_RANGE,
        ENUM_UNMAPPED,
        TEXT_CHARSET,
        TEXT_TRUNCATED,
        FIELD_MISSING,
        ENTRY_DROPPED,
        DEFAULTED,
        REWRITTEN,
    ];
}

/// One note: a code, the document path or field key it is about, the value before and after (JSON or null) and a
/// text.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub code: String,
    pub path: String,
    pub from: Value,
    pub to: Value,
    pub text: String,
}

impl Note {
    pub fn new(
        code: &str,
        path: impl Into<String>,
        from: Value,
        to: Value,
        text: impl Into<String>,
    ) -> Self {
        Note {
            code: code.to_owned(),
            path: path.into(),
            from,
            to,
            text: text.into(),
        }
    }

    /// A note about a secret field (SPEC R20): no value, in the note or in its text.
    pub fn secret(code: &str, path: impl Into<String>, text: impl Into<String>) -> Self {
        Note::new(code, path, Value::Null, Value::Null, text)
    }

    /// The note as JSON with exactly the keys `code`, `path`, `from`, `to`, `text`.
    pub fn to_json(&self) -> Value {
        json!({
            "code": self.code,
            "path": self.path,
            "from": self.from,
            "to": self.to,
            "text": self.text,
        })
    }

    /// The note from its JSON form.
    pub fn from_json(v: &Value) -> Option<Note> {
        Some(Note {
            code: v.get("code")?.as_str()?.to_owned(),
            path: v.get("path")?.as_str()?.to_owned(),
            from: v.get("from")?.clone(),
            to: v.get("to")?.clone(),
            text: v.get("text")?.as_str()?.to_owned(),
        })
    }
}

/// The notes as a JSON list.
pub fn notes_json(notes: &[Note]) -> Value {
    Value::Array(notes.iter().map(Note::to_json).collect())
}

/// The facts of a built file as JSON (`build_facts` of `build_result.schema.json`): the number of bytes, their SHA-256
/// and the notes.
pub fn build_json(bytes: &[u8], notes: &[Note]) -> Value {
    json!({
        "bytes": bytes.len(),
        "sha256": crate::format::walker::sha256_hex(bytes),
        "notes": notes_json(notes),
    })
}

/// The facts of a converted file as JSON (`convert.schema.json`): the keys of [`build_json`] plus the pack and the
/// format of the target.
pub fn convert_json(pack: &str, format: &str, bytes: &[u8], notes: &[Note]) -> Value {
    let mut v = build_json(bytes, notes);
    v["pack"] = json!(pack);
    v["format"] = json!(format);
    v
}

/// The summary of notes: every distinct text once, sorted; a text that occurs N > 1 times ends with ` (N entries)`.
pub fn summary(notes: &[Note]) -> Vec<String> {
    let mut count: BTreeMap<&str, usize> = BTreeMap::new();
    for n in notes {
        *count.entry(n.text.as_str()).or_default() += 1;
    }
    count
        .into_iter()
        .map(|(t, n)| {
            if n > 1 {
                format!("{t} ({n} entries)")
            } else {
                t.to_owned()
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "notes_tests.rs"]
mod tests;
