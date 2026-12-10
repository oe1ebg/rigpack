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

/// The schema version that introduced the event `body`.
const BODY_SINCE: (u64, u64, u64) = (0, 3, 32);

/// The numbering of the status bits of an event body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BodyBitOrder {
    /// The bit with value 2^k of the byte at body offset `o` is number `8*o+k`.
    Lsb0,
    /// The bit with value 2^k of the byte at body offset `o` is number `8*o+(7-k)`.
    Msb0,
}

/// A bits or flag field of a body record with the status bit numbers its mask covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyField {
    /// The key of the field.
    pub key: String,
    /// The type of the field: `bits` or `flag`.
    pub ty: String,
    /// The status bit numbers counted from the start of the body, ascending.
    pub bits: Vec<usize>,
}

/// The body layout of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventBody {
    /// The key of the record of the field dictionary.
    pub record: String,
    /// The byte position in the frame where the record starts.
    pub offset: usize,
    /// The numbering of the status bits.
    pub bit_order: BodyBitOrder,
    /// The bits and flag fields of the record in field order; filled when the protocol is loaded with the pack's
    /// field dictionary, empty before.
    pub fields: Vec<BodyField>,
}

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
    /// The body layout (schema 0.3.32), when declared.
    pub body: Option<EventBody>,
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
    #[serde(default)]
    body: Option<BodyDecl>,
}

#[derive(Deserialize)]
struct BodyDecl {
    record: String,
    offset: usize,
    bit_order: String,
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
    if crate::link::version_of(v).is_some_and(|x| x < BODY_SINCE) {
        if let Some(e) = f.events.iter().find(|e| e.body.is_some()) {
            return Err(spec_err(
                &e.id,
                "an event body needs a schema_version of 0.3.32 or above".to_string(),
            ));
        }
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
        let body = match e.body {
            None => None,
            Some(b) => Some(EventBody {
                bit_order: match b.bit_order.as_str() {
                    "lsb0" => BodyBitOrder::Lsb0,
                    "msb0" => BodyBitOrder::Msb0,
                    other => {
                        return Err(spec_err(
                            &e.id,
                            format!("the bit order {other:?} is not lsb0 or msb0"),
                        ))
                    }
                },
                record: b.record,
                offset: b.offset,
                fields: Vec::new(),
            }),
        };
        out.push(EventDef {
            body,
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

/// The value of one decoded body field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DecodedValue {
    /// A flag: true when its mask bit is set.
    Flag(bool),
    /// A bits field: the masked bits shifted down so that the lowest mask bit is bit 0.
    Bits(u64),
}

/// One decoded bits or flag field of an event body (ADR 0040, information only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedField {
    /// The key of the field.
    pub key: String,
    /// The status bit numbers of the field, ascending.
    pub bits: Vec<usize>,
    /// The value.
    pub value: DecodedValue,
}

/// Decode `frame` against the body of `def`: one entry per bits or flag field of the body record, in field order. The
/// bytes of a field sit at the body offset plus the record offset of the field; the byte at the lowest record offset
/// holds mask bits 0-7. `None` when the definition has no body, its fields are not resolved, or a field byte lies outside
/// the frame. Pure: no I/O, nothing is changed, and nothing may read the result for a decision.
pub fn decode_body(def: &EventDef, frame: &[u8]) -> Option<Vec<DecodedField>> {
    let body = def.body.as_ref()?;
    if body.fields.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(body.fields.len());
    for f in &body.fields {
        // (mask bit index relative to the record start, set?) for every mask bit.
        let mut positions: Vec<(usize, bool)> = Vec::with_capacity(f.bits.len());
        for &n in &f.bits {
            let byte = n / 8;
            let within = match body.bit_order {
                BodyBitOrder::Lsb0 => n % 8,
                BodyBitOrder::Msb0 => 7 - n % 8,
            };
            let at = body.offset.checked_add(byte)?;
            let b = *frame.get(at)?;
            positions.push((8 * byte + within, b >> within & 1 == 1));
        }
        positions.sort_unstable_by_key(|p| p.0);
        let low = positions.first()?.0;
        let value = if f.ty == "flag" {
            DecodedValue::Flag(positions.first()?.1)
        } else {
            DecodedValue::Bits(
                positions
                    .iter()
                    .filter(|p| p.1)
                    .fold(0u64, |acc, p| acc | 1u64 << (p.0 - low)),
            )
        };
        out.push(DecodedField {
            key: f.key.clone(),
            bits: f.bits.clone(),
            value,
        });
    }
    Some(out)
}

/// The status bit numbers of a mask whose lowest byte sits at record offset `at`: bit `k` of the mask lies in the byte
/// `at + k / 8` (the mask is physical, in byte order of the record's first byte first).
fn status_bits(mask: u64, at: usize, order: BodyBitOrder) -> Vec<usize> {
    let mut bits: Vec<usize> = (0..64usize)
        .filter(|k| mask >> k & 1 == 1)
        .map(|k| {
            let within = k % 8;
            8 * (at + k / 8)
                + match order {
                    BodyBitOrder::Lsb0 => within,
                    BodyBitOrder::Msb0 => 7 - within,
                }
        })
        .collect();
    bits.sort_unstable();
    bits
}

/// Check every event body against the pack's field dictionary and resolve its bits and flag fields. Every refusal names
/// the event id and the reason.
pub(crate) fn check_spec(events: &mut [EventDef], spec: &rigpack_spec::Spec) -> Result<()> {
    for e in events {
        let Some(body) = e.body.as_mut() else {
            continue;
        };
        let fields: Vec<&rigpack_spec::Field> = spec.fields_of(&body.record).collect();
        body.fields = resolve_body(&e.id, body, spec.record(&body.record), &fields)?;
    }
    Ok(())
}

/// The bits and flag fields of a body record in field order, checked: the record exists and is not variable, every bits
/// or flag field has a mask and every flag mask has exactly one bit, and there is at least one such field.
pub(crate) fn resolve_body(
    id: &str,
    body: &EventBody,
    record: Option<&rigpack_spec::Record>,
    record_fields: &[&rigpack_spec::Field],
) -> Result<Vec<BodyField>> {
    let Some(record) = record else {
        return Err(spec_err(
            id,
            format!(
                "the body record {:?} is not a record of the pack",
                body.record
            ),
        ));
    };
    if record.variable {
        return Err(spec_err(
            id,
            format!("the body record {:?} is a variable record", body.record),
        ));
    }
    let mut fields = Vec::new();
    for f in record_fields {
        if f.ty != "bits" && f.ty != "flag" {
            continue;
        }
        let mask = rigpack_spec::mask_of(f)
            .map_err(|x| spec_err(id, format!("the field {:?}: {x}", f.key)))?
            .unwrap_or(0);
        if mask == 0 {
            return Err(spec_err(
                id,
                format!("the field {:?} has no mask or a zero mask", f.key),
            ));
        }
        if f.ty == "flag" && mask.count_ones() != 1 {
            return Err(spec_err(
                id,
                format!("the flag field {:?} has a mask of more than one bit", f.key),
            ));
        }
        fields.push(BodyField {
            key: f.key.clone(),
            ty: f.ty.clone(),
            bits: status_bits(mask, f.offset, body.bit_order),
        });
    }
    if fields.is_empty() {
        return Err(spec_err(
            id,
            format!(
                "the body record {:?} has no bits or flag field",
                body.record
            ),
        ));
    }
    Ok(fields)
}
