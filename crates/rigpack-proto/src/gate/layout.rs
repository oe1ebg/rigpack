//! Frame layouts (`frame_layouts` of `protocol.json`): how a structured matcher reads named fields out of a frame.
//! The framing (field bounds, the length field, the checksum, the payload span; for text the terminator and the
//! decimal value) is checked first. A frame that does not parse does not match.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::plan::{hex_bytes, ByteOrder};

/// The value of a named field of a parsed frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    /// A binary field, or the decimal value of a text frame.
    Int(u64),
    /// The key of a text frame, or a value of type `text` (the bytes read as Latin-1).
    Text(String),
}

/// A frame as a refinement sees it: the bytes, and the fields of the entry's layout (none for a literal or a regex
/// entry). Only the gate creates it.
#[derive(Debug)]
pub struct FrameView<'a> {
    bytes: &'a [u8],
    fields: BTreeMap<String, FieldValue>,
    payload: Option<&'a [u8]>,
}

impl<'a> FrameView<'a> {
    pub(crate) fn plain(bytes: &'a [u8]) -> FrameView<'a> {
        FrameView {
            bytes,
            fields: BTreeMap::new(),
            payload: None,
        }
    }

    /// The whole frame.
    pub fn bytes(&self) -> &[u8] {
        self.bytes
    }

    /// A field of the layout, when the frame has it (a text frame without a separator has no `value`).
    pub fn field(&self, name: &str) -> Option<&FieldValue> {
        self.fields.get(name)
    }

    /// An integer field of the layout, when the frame has it.
    pub fn int(&self, name: &str) -> Option<u64> {
        match self.fields.get(name) {
            Some(FieldValue::Int(n)) => Some(*n),
            _ => None,
        }
    }

    /// The payload span of a binary layout that declares one.
    pub fn payload(&self) -> Option<&[u8]> {
        self.payload
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct FieldDef {
    pub name: String,
    offset: usize,
    width: usize,
    #[serde(default = "big_endian")]
    byte_order: ByteOrder,
}

fn big_endian() -> ByteOrder {
    ByteOrder::Be
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LengthDef {
    pub field: String,
    adjust: i64,
    /// Index of `field` in the layout's fields, set by the loader.
    #[serde(skip)]
    pub index: usize,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ChecksumDef {
    pub kind: String,
    start: i64,
    end: i64,
    at: i64,
    /// The byte order of the words and of the stored checksum of `ones16` (schema 1.2.0).
    #[serde(default)]
    byte_order: Option<String>,
    /// The constant of `inv_sum8_plus` (schema 1.2.0).
    #[serde(default)]
    constant: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PayloadDef {
    start: i64,
    end: i64,
    pub layout: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ValueType {
    Text,
    Decimal,
}

/// A frame layout.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(crate) enum Layout {
    Binary {
        key: String,
        fields: Vec<FieldDef>,
        length: Option<LengthDef>,
        checksum: Option<ChecksumDef>,
        payload: Option<PayloadDef>,
    },
    Text {
        key: String,
        #[serde(deserialize_with = "hex_bytes")]
        terminator: Vec<u8>,
        #[serde(deserialize_with = "hex_bytes")]
        separator: Vec<u8>,
        value_type: ValueType,
    },
}

/// An index that may count from the end (-1 is the last byte), resolved against a length `n`.
fn at(v: i64, n: usize) -> i64 {
    if v < 0 {
        v + n as i64
    } else {
        v
    }
}

fn span(start: i64, end: i64, n: usize) -> Option<(usize, usize)> {
    let (s, e) = (at(start, n), at(end, n));
    (0 <= s && s <= e && e <= n as i64).then_some((s as usize, e as usize))
}

/// Whether the checksum of a binary frame layout holds for `frame`: the one arithmetic of every checksum kind that the
/// kit checks (`sum8`, `ones16`, `inv_sum8_plus`). `span` is the checked byte range and `at` the offset of the stored
/// checksum; both were resolved against the frame length already. A stored checksum or a span that does not lie inside
/// the frame never holds, and neither does a kind that is not one of the three.
pub(crate) fn checksum_holds(
    kind: &str,
    byte_order: Option<&str>,
    constant: Option<i64>,
    frame: &[u8],
    span: (usize, usize),
    at: usize,
) -> bool {
    let (s, e) = span;
    if s > e || e > frame.len() {
        return false;
    }
    let sum8 = || frame[s..e].iter().fold(0u8, |x, &y| x.wrapping_add(y));
    match kind {
        "sum8" => frame.get(at) == Some(&sum8()),
        "inv_sum8_plus" => {
            let c = constant.unwrap_or(0).rem_euclid(256) as u8;
            frame.get(at) == Some(&(!sum8()).wrapping_add(c))
        }
        "ones16" => {
            let Some(stored) = frame.get(at..at + 2) else {
                return false;
            };
            let le = byte_order == Some("le");
            // a byte of the stored checksum that lies inside the span counts as zero; an odd span ends with a zero byte
            let byte = |j: usize| {
                if j >= e || j == at || j == at + 1 {
                    0
                } else {
                    u32::from(frame[j])
                }
            };
            let mut sum: u32 = 0;
            let mut i = s;
            while i < e {
                let (b0, b1) = (byte(i), byte(i + 1));
                sum += if le { (b1 << 8) | b0 } else { (b0 << 8) | b1 };
                i += 2;
            }
            while sum > 0xFFFF {
                sum = (sum & 0xFFFF) + (sum >> 16);
            }
            let want = !(sum as u16);
            let got = if le {
                u16::from_le_bytes([stored[0], stored[1]])
            } else {
                u16::from_be_bytes([stored[0], stored[1]])
            };
            want == got
        }
        _ => false,
    }
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

impl Layout {
    pub(crate) fn key(&self) -> &str {
        match self {
            Layout::Binary { key, .. } | Layout::Text { key, .. } => key,
        }
    }

    /// The field names a predicate may use.
    pub(crate) fn has_field(&self, name: &str) -> bool {
        match self {
            Layout::Binary { fields, .. } => fields.iter().any(|f| f.name == name),
            Layout::Text { .. } => name == "key" || name == "value",
        }
    }

    pub(crate) fn payload_def(&self) -> Option<&PayloadDef> {
        match self {
            Layout::Binary { payload, .. } => payload.as_ref(),
            Layout::Text { .. } => None,
        }
    }

    /// The frame read through this layout, or `None` when it does not parse.
    pub(crate) fn parse<'a>(&self, frame: &'a [u8]) -> Option<FrameView<'a>> {
        match self {
            Layout::Binary {
                fields,
                length,
                checksum,
                payload,
                ..
            } => parse_binary(
                frame,
                fields,
                length.as_ref(),
                checksum.as_ref(),
                payload.as_ref(),
            ),
            Layout::Text {
                terminator,
                separator,
                value_type,
                ..
            } => parse_text(frame, terminator, separator, *value_type),
        }
    }
}

fn parse_binary<'a>(
    frame: &'a [u8],
    defs: &[FieldDef],
    length: Option<&LengthDef>,
    checksum: Option<&ChecksumDef>,
    payload: Option<&PayloadDef>,
) -> Option<FrameView<'a>> {
    let n = frame.len();
    let mut view = FrameView::plain(frame);
    let mut values = Vec::with_capacity(defs.len());
    for f in defs {
        let raw = frame.get(f.offset..f.offset + f.width)?;
        let fold = |a: u64, b: &u8| (a << 8) | u64::from(*b);
        let v = match f.byte_order {
            ByteOrder::Be => raw.iter().fold(0, fold),
            ByteOrder::Le => raw.iter().rev().fold(0, fold),
        };
        values.push(v);
        view.fields.insert(f.name.clone(), FieldValue::Int(v));
    }
    if let Some(l) = length {
        if values[l.index] as i64 + l.adjust != n as i64 {
            return None;
        }
    }
    if let Some(c) = checksum {
        let (s, e) = span(c.start, c.end, n)?;
        let a = at(c.at, n);
        if a < 0 || a >= n as i64 {
            return None;
        }
        // the one arithmetic of every kind, shared with the request-write reader; an unknown kind never holds
        if !checksum_holds(
            &c.kind,
            c.byte_order.as_deref(),
            c.constant,
            frame,
            (s, e),
            a as usize,
        ) {
            return None;
        }
    }
    if let Some(p) = payload {
        let (s, e) = span(p.start, p.end, n)?;
        view.payload = Some(&frame[s..e]);
    }
    Some(view)
}

fn parse_text<'a>(
    frame: &'a [u8],
    terminator: &[u8],
    separator: &[u8],
    value_type: ValueType,
) -> Option<FrameView<'a>> {
    let body = frame.strip_suffix(terminator)?;
    if find(body, terminator).is_some() {
        return None;
    }
    let latin1 = |b: &[u8]| b.iter().map(|&c| char::from(c)).collect::<String>();
    let mut view = FrameView::plain(frame);
    let (key, value) = match find(body, separator) {
        Some(i) => (&body[..i], Some(&body[i + separator.len()..])),
        None => (body, None),
    };
    view.fields
        .insert("key".to_string(), FieldValue::Text(latin1(key)));
    if let Some(v) = value {
        let value = match value_type {
            ValueType::Text => FieldValue::Text(latin1(v)),
            ValueType::Decimal => {
                if v.is_empty() || v.len() > 18 || !v.iter().all(u8::is_ascii_digit) {
                    return None;
                }
                FieldValue::Int(v.iter().fold(0, |a, &d| a * 10 + u64::from(d - b'0')))
            }
        };
        view.fields.insert("value".to_string(), value);
    }
    Some(view)
}
