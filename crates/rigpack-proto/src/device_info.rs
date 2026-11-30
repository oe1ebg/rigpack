//! The device-info list (schema 0.3.21, capability P47): named, typed entries taken from records of the record read.
//!
//! * [`DeviceInfoDecl`] is the `device_info` object of `protocol.json`: where the record bytes start in the answer
//!   frame of a record read, and the entries, each with the record it comes from, its place in the record bytes, its
//!   type and an optional `private` flag.
//! * [`decode_entry`] turns record bytes into a typed [`InfoValue`]. It is sans-IO: the read itself is in rigpack-io.
//!
//! A text value ends at its first zero code unit; the padding after it is dropped. A `uint` is read in the declared
//! byte order. `bytes` becomes lower-case hex.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};
use crate::record_read::RecordDecl;

/// The schema version that introduced `device_info`.
const SINCE: (u64, u64, u64) = (0, 3, 21);

/// The region name of every refusal of the declaration and of the decoding.
pub const REGION: &str = "device_info";

/// The encoding of a text entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextEncoding {
    /// One byte per character, 7 bits.
    Ascii,
    /// 16-bit little-endian code units.
    Utf16le,
}

/// The byte order of a `uint` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UintOrder {
    /// Most significant byte first.
    Big,
    /// Least significant byte first.
    Little,
}

/// The type of an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryType {
    /// Text up to the first zero code unit.
    Text(TextEncoding),
    /// An unsigned integer of `size` bytes (1 to 4).
    Uint {
        /// The size in bytes.
        size: usize,
        /// The byte order.
        order: UintOrder,
    },
    /// Raw bytes, shown as hex.
    Bytes,
}

impl EntryType {
    /// The name of the type in the output: `text`, `uint` or `bytes`.
    pub fn name(&self) -> &'static str {
        match self {
            EntryType::Text(_) => "text",
            EntryType::Uint { .. } => "uint",
            EntryType::Bytes => "bytes",
        }
    }
}

/// One declared entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceEntry {
    /// The lower-case dotted name.
    pub name: String,
    /// The type.
    pub kind: EntryType,
    /// The record id.
    pub id: u32,
    /// The record's sub-selector.
    pub sub: u32,
    /// The offset in the record bytes.
    pub offset: usize,
    /// The length in the record bytes.
    pub length: usize,
    /// Whether the value stays out of output unless asked for, and out of every recording always.
    pub private: bool,
}

/// The `device_info` object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfoDecl {
    /// Where the record bytes start in the answer frame of a record read.
    pub answer_offset: usize,
    /// The entries, in declaration order.
    pub entries: Vec<DeviceEntry>,
}

#[derive(Deserialize)]
struct RawEntry {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    encoding: Option<TextEncoding>,
    size: Option<usize>,
    order: Option<UintOrder>,
    id: u32,
    sub: u32,
    offset: usize,
    length: usize,
    #[serde(default)]
    private: bool,
}

#[derive(Deserialize)]
struct Raw {
    answer_offset: usize,
    entries: Vec<RawEntry>,
}

/// A decoded value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InfoValue {
    /// Text.
    Text(String),
    /// An unsigned integer.
    Uint(u64),
    /// Lower-case hex of the bytes.
    Bytes(String),
}

impl InfoValue {
    /// The value as JSON: a string, a number or a hex string.
    pub fn to_json(&self) -> Value {
        match self {
            InfoValue::Text(s) | InfoValue::Bytes(s) => Value::from(s.as_str()),
            InfoValue::Uint(n) => Value::from(*n),
        }
    }

    /// The value as a line of text.
    pub fn display(&self) -> String {
        match self {
            InfoValue::Text(s) | InfoValue::Bytes(s) => s.clone(),
            InfoValue::Uint(n) => n.to_string(),
        }
    }
}

impl DeviceInfoDecl {
    /// The distinct records `(id, sub)` that the entries need, in declaration order.
    pub fn records(&self) -> Vec<(u32, u32)> {
        let mut seen = BTreeSet::new();
        self.entries
            .iter()
            .map(|e| (e.id, e.sub))
            .filter(|r| seen.insert(*r))
            .collect()
    }

    /// Whether the record `(id, sub)` holds a private entry.
    pub fn holds_private(&self, id: u32, sub: u32) -> bool {
        self.entries
            .iter()
            .any(|e| e.private && e.id == id && e.sub == sub)
    }

    /// The private spans of the record `(id, sub)` in its answer frame: `(entry name, offset, length)`.
    pub fn private_spans(&self, id: u32, sub: u32) -> Vec<(String, usize, usize)> {
        self.entries
            .iter()
            .filter(|e| e.private && e.id == id && e.sub == sub)
            .map(|e| (e.name.clone(), self.answer_offset + e.offset, e.length))
            .collect()
    }
}

fn bad(message: String) -> ProtoError {
    ProtoError::Spec {
        step: REGION.to_string(),
        message,
    }
}

/// The semantic checks of `device_info`, once. `record` is the protocol's record read declaration.
pub(crate) fn check(v: &Value, record: Option<&RecordDecl>) -> Result<Option<DeviceInfoDecl>> {
    let Some(raw) = v.get("device_info") else {
        return Ok(None);
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(bad(
            "device_info needs a schema_version of 0.3.21 or above".to_string()
        ));
    }
    let record = record.ok_or_else(|| bad("device_info needs a record_read".to_string()))?;
    let raw: Raw = serde_json::from_value(raw.clone()).map_err(|e| bad(e.to_string()))?;
    if raw.entries.is_empty() {
        return Err(bad("the entry list is empty".to_string()));
    }
    let mut names = BTreeSet::new();
    let mut entries = Vec::new();
    for e in raw.entries {
        let at = |m: &str| bad(format!("entry {:?}: {m}", e.name));
        if !names.insert(e.name.clone()) {
            return Err(at("the name is declared twice"));
        }
        let def = record
            .record(e.id)
            .filter(|r| r.sub_selectors.contains(&e.sub))
            .ok_or_else(|| {
                at(&format!(
                    "record {} sub-selector {} is not declared in record_read",
                    e.id, e.sub
                ))
            })?;
        if e.length == 0 {
            return Err(at("the length is 0"));
        }
        if e.offset + e.length > def.max_length {
            return Err(at(&format!(
                "offset {} plus length {} is larger than the max_length {} of record {}",
                e.offset, e.length, def.max_length, e.id
            )));
        }
        let kind = match e.kind.as_str() {
            "text" => {
                let enc = e
                    .encoding
                    .ok_or_else(|| at("a text entry needs an encoding"))?;
                if enc == TextEncoding::Utf16le && e.length % 2 != 0 {
                    return Err(at("a utf16le text needs an even length"));
                }
                EntryType::Text(enc)
            }
            "uint" => {
                let size = e.size.ok_or_else(|| at("a uint entry needs a size"))?;
                let order = e.order.ok_or_else(|| at("a uint entry needs an order"))?;
                if !(1..=4).contains(&size) {
                    return Err(at("the size of a uint is 1 to 4"));
                }
                if e.length != size {
                    return Err(at(&format!(
                        "the length {} of a uint is not its size {size}",
                        e.length
                    )));
                }
                EntryType::Uint { size, order }
            }
            "bytes" => EntryType::Bytes,
            other => return Err(at(&format!("unknown type {other:?}"))),
        };
        entries.push(DeviceEntry {
            name: e.name.clone(),
            kind,
            id: e.id,
            sub: e.sub,
            offset: e.offset,
            length: e.length,
            private: e.private,
        });
    }
    Ok(Some(DeviceInfoDecl {
        answer_offset: raw.answer_offset,
        entries,
    }))
}

/// Decode `entry` from the bytes of its record. A record shorter than the entry's offset plus length, or a text that
/// is not valid in its encoding, is refused naming the entry.
pub fn decode_entry(entry: &DeviceEntry, record: &[u8]) -> Result<InfoValue> {
    let at = |m: String| bad(format!("entry {:?}: {m}", entry.name));
    let bytes = record
        .get(entry.offset..entry.offset + entry.length)
        .ok_or_else(|| {
            at(format!(
                "the record has {} bytes, the entry needs {}",
                record.len(),
                entry.offset + entry.length
            ))
        })?;
    Ok(match entry.kind {
        EntryType::Text(TextEncoding::Ascii) => {
            let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
            let text = &bytes[..end];
            if !text.is_ascii() {
                return Err(at("the text is not valid ASCII".to_string()));
            }
            InfoValue::Text(String::from_utf8_lossy(text).into_owned())
        }
        EntryType::Text(TextEncoding::Utf16le) => {
            let units: Vec<u16> = bytes
                .iter()
                .step_by(2)
                .zip(bytes.iter().skip(1).step_by(2))
                .map(|(lo, hi)| u16::from_le_bytes([*lo, *hi]))
                .take_while(|u| *u != 0)
                .collect();
            InfoValue::Text(
                String::from_utf16(&units)
                    .map_err(|_| at("the text is not valid UTF-16".to_string()))?,
            )
        }
        EntryType::Uint { order, .. } => {
            let fold = |acc: u64, b: &u8| (acc << 8) | u64::from(*b);
            InfoValue::Uint(match order {
                UintOrder::Big => bytes.iter().fold(0, fold),
                UintOrder::Little => bytes.iter().rev().fold(0, fold),
            })
        }
        EntryType::Bytes => InfoValue::Bytes(bytes.iter().map(|b| format!("{b:02x}")).collect()),
    })
}
