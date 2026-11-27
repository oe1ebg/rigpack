//! Parsing of the two foreign capture kinds into timed chunks and bridge control requests (SPEC R10).
//!
//! Both forms are defined once, in `spec/schema/capture_import.schema.json`: a USB monitor capture is validated against
//! the schema, and the wire-log tokens (the two directions and the comment prefix) are read from the schema's
//! `x-wire-log` object. No token is written down here.

use serde_json::Value;

use crate::error::{IoError, Result};
use crate::hex;

const SCHEMA: &str = "capture_import.schema.json";

/// Which side sent a chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    /// From the host to the radio.
    Host,
    /// From the radio to the host.
    Radio,
}

/// The kind of a foreign capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureFormat {
    /// A USB monitor capture: JSON records.
    UsbMonitor,
    /// A plain-text wire log.
    TextLog,
}

impl CaptureFormat {
    /// The stable name: `usb_monitor` or `wire_log`.
    pub fn name(self) -> &'static str {
        match self {
            CaptureFormat::UsbMonitor => "usb_monitor",
            CaptureFormat::TextLog => "wire_log",
        }
    }
}

/// Some bytes at a time, from one side.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Chunk {
    /// Time in milliseconds.
    pub time: u64,
    /// Who sent it.
    pub side: Side,
    /// The bytes (never empty).
    pub bytes: Vec<u8>,
}

/// A bridge control request of a USB monitor capture: kept apart from the data chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlRequest {
    /// Time in milliseconds.
    pub time: u64,
    /// `true` for a transfer to the radio side (`out`).
    pub out: bool,
    /// The request type of the setup.
    pub request_type: u64,
    /// The request of the setup.
    pub request: u64,
    /// The value of the setup.
    pub value: u64,
    /// The index of the setup.
    pub index: u64,
    /// The length of the setup.
    pub length: u64,
    /// The data stage.
    pub data: Vec<u8>,
}

/// A foreign capture, parsed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignCapture {
    /// The kind.
    pub format: CaptureFormat,
    /// The data chunks, in time order.
    pub chunks: Vec<Chunk>,
    /// The control requests, in capture order.
    pub controls: Vec<ControlRequest>,
    /// How many zero-length bulk records were dropped.
    pub dropped_zero_length: usize,
}

/// The wire-log tokens, as the schema declares them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireTokens {
    /// The token of a chunk from the host.
    pub host: String,
    /// The token of a chunk from the radio.
    pub radio: String,
    /// The prefix of a comment line.
    pub comment: String,
}

/// The wire-log tokens of the embedded schema.
pub fn wire_tokens() -> Result<WireTokens> {
    let schema = rigpack_spec::schema::schema(SCHEMA)
        .map_err(|e| IoError::capture("schema", e.to_string()))?;
    let def = &schema["x-wire-log"];
    let get = |key: &str| {
        def[key]
            .as_str()
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .ok_or_else(|| IoError::capture("schema", format!("x-wire-log.{key} is missing")))
    };
    Ok(WireTokens {
        host: get("host_token")?,
        radio: get("radio_token")?,
        comment: get("comment_prefix")?,
    })
}

fn first_event_line<'a>(text: &'a str, tokens: &WireTokens) -> Option<&'a str> {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with(tokens.comment.as_str()))
}

/// Parse a foreign capture. `Ok(None)` when `text` is not one: a JSON document without `format` = `usb_monitor`, or
/// text whose first event line has no wire-log direction token. A foreign capture that is invalid is an error that
/// names its record or line.
pub fn parse_foreign(text: &str) -> Result<Option<ForeignCapture>> {
    parse_foreign_with(text, &wire_tokens()?)
}

/// [`parse_foreign`] with the wire-log tokens given.
pub fn parse_foreign_with(text: &str, tokens: &WireTokens) -> Result<Option<ForeignCapture>> {
    if text.trim_start().starts_with('{') {
        return match serde_json::from_str::<Value>(text) {
            Ok(v) if v["format"] == "usb_monitor" => parse_usb(&v).map(Some),
            _ => Ok(None),
        };
    }
    let is_wire = first_event_line(text, tokens)
        .and_then(|l| l.split(' ').nth(1))
        .is_some_and(|t| t == tokens.host || t == tokens.radio);
    if is_wire {
        parse_wire_log(text, tokens).map(Some)
    } else {
        Ok(None)
    }
}

fn int(record: &Value, key: &str, at: usize) -> Result<u64> {
    record[key]
        .as_u64()
        .ok_or_else(|| IoError::capture(format!("record {at}"), format!("{key} is not a number")))
}

fn parse_usb(doc: &Value) -> Result<ForeignCapture> {
    let records = doc["records"]
        .as_array()
        .ok_or_else(|| IoError::capture("records", "the capture has no `records` array"))?;
    let mut chunks = Vec::new();
    let mut controls = Vec::new();
    let mut dropped = 0;
    for (at, r) in records.iter().enumerate() {
        let place = format!("record {at}");
        let bad = |m: &str| IoError::capture(place.clone(), m);
        let time = int(r, "time", at)?;
        let out = match r["direction"].as_str() {
            Some("out") => true,
            Some("in") => false,
            _ => return Err(bad("direction is not `out` or `in`")),
        };
        let data = hex::decode(r["data"].as_str().ok_or_else(|| bad("data is missing"))?)
            .map_err(|e| bad(&e.to_string()))?;
        match r["kind"].as_str() {
            Some("bulk") => {
                if data.is_empty() {
                    dropped += 1;
                } else {
                    chunks.push(Chunk {
                        time,
                        side: if out { Side::Host } else { Side::Radio },
                        bytes: data,
                    });
                }
            }
            Some("control") => {
                let setup = r.get("setup").filter(|s| s.is_object());
                let Some(setup) = setup else {
                    return Err(bad("a control transfer has no `setup`"));
                };
                controls.push(ControlRequest {
                    time,
                    out,
                    request_type: int(setup, "request_type", at)?,
                    request: int(setup, "request", at)?,
                    value: int(setup, "value", at)?,
                    index: int(setup, "index", at)?,
                    length: int(setup, "length", at)?,
                    data,
                });
            }
            _ => return Err(bad("kind is not `control` or `bulk`")),
        }
    }
    rigpack_spec::schema::validate(SCHEMA, doc, "capture")
        .map_err(|e| IoError::capture("document", e.to_string()))?;
    chunks.sort_by_key(|c| c.time);
    Ok(ForeignCapture {
        format: CaptureFormat::UsbMonitor,
        chunks,
        controls,
        dropped_zero_length: dropped,
    })
}

/// Parse a wire log: `<time ms> <direction token> <hex>` per line; blank and comment lines are skipped. An error names
/// the line (1-based).
pub fn parse_wire_log(text: &str, tokens: &WireTokens) -> Result<ForeignCapture> {
    let mut chunks = Vec::new();
    for (n, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with(tokens.comment.as_str()) {
            continue;
        }
        let place = format!("line {}", n + 1);
        let bad = |m: &str| IoError::capture(place.clone(), m);
        let mut words = line.splitn(3, ' ');
        let time: u64 = words
            .next()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| bad("the time is not a number of milliseconds"))?;
        let side = match words.next() {
            Some(t) if t == tokens.host => Side::Host,
            Some(t) if t == tokens.radio => Side::Radio,
            _ => return Err(bad("the direction token is not known")),
        };
        let digits = words.next().unwrap_or_default();
        let mut bytes = Vec::new();
        for part in digits.split(' ') {
            bytes.extend(hex::decode(part).map_err(|e| bad(&e.to_string()))?);
        }
        if bytes.is_empty() {
            return Err(bad("the line has no data"));
        }
        chunks.push(Chunk { time, side, bytes });
    }
    chunks.sort_by_key(|c| c.time);
    Ok(ForeignCapture {
        format: CaptureFormat::TextLog,
        chunks,
        controls: Vec::new(),
        dropped_zero_length: 0,
    })
}
