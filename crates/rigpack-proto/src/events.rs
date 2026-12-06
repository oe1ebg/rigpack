//! The optional `events` array of `protocol.json` (schema 0.3.28, ADR 0037): unsolicited frames.
//!
//! An event is a complete frame of the declared framing whose bytes at the declared offset equal the entry's bytes.
//! The shared machine core sets such a frame aside with its id and arrival time. It is never handed to the machine as
//! an answer, never counted as a stray, and never moves the deadline of the pending request.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::action::Millis;
use crate::error::{ProtoError, Result};
use crate::plan::FramingDef;

/// The schema version that introduced `events`.
const SINCE: (u64, u64, u64) = (0, 3, 28);

/// One declared event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventDef {
    /// The event id.
    pub id: String,
    /// The key of the framing a matching frame has.
    pub framing: String,
    /// The byte offset in the frame where `bytes` must sit.
    pub offset: usize,
    /// The bytes to match.
    pub bytes: Vec<u8>,
    /// The documentation of the event.
    pub doc: String,
}

impl EventDef {
    /// Does `frame`, a complete frame of the framing `framing`, match the event?
    pub fn matches(&self, framing: &str, frame: &[u8]) -> bool {
        self.framing == framing
            && self
                .offset
                .checked_add(self.bytes.len())
                .and_then(|end| frame.get(self.offset..end))
                .is_some_and(|b| b == self.bytes.as_slice())
    }
}

/// An event that arrived: its id, the frame bytes and the arrival time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// The id of the matching entry.
    pub id: String,
    /// The complete frame.
    pub frame: Vec<u8>,
    /// When the frame arrived, in milliseconds on the caller's clock.
    pub at: Millis,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
    framing: String,
    offset: usize,
    bytes: String,
    #[serde(default)]
    doc: String,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    events: Vec<Entry>,
    #[serde(default)]
    framings: Vec<FramingDef>,
}

fn spec_err(id: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("events {id}"),
        message,
    }
}

/// The events of a `protocol.json` value, checked. A dictionary without the array yields an empty list. Every refusal
/// names the entry id.
pub(crate) fn load(v: &Value) -> Result<Vec<EventDef>> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    let Some(first) = f.events.first() else {
        return Ok(Vec::new());
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(spec_err(
            &first.id,
            "the section events needs a schema_version of 0.3.28 or above".to_string(),
        ));
    }
    let framings: BTreeSet<&String> = f.framings.iter().map(|d| &d.key).collect();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for e in f.events {
        if !seen.insert(e.id.clone()) {
            return Err(spec_err(&e.id, "the id is listed twice".to_string()));
        }
        if !framings.contains(&e.framing) {
            return Err(spec_err(&e.id, format!("no framing {:?}", e.framing)));
        }
        let bytes = hex_bytes(&e.bytes)
            .filter(|b| !b.is_empty())
            .ok_or_else(|| spec_err(&e.id, "bytes is not hex of at least one byte".to_string()))?;
        out.push(EventDef {
            id: e.id,
            framing: e.framing,
            offset: e.offset,
            bytes,
            doc: e.doc,
        });
    }
    Ok(out)
}

fn hex_bytes(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) || !s.is_ascii() {
        return None;
    }
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).ok())
        .collect()
}
