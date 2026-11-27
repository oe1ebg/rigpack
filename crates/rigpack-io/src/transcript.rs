//! Transcripts (`spec/schema/transcript.schema.json`): what a transport saw, event by event.
//!
//! A transcript is loaded and validated, saved, replayed into a fake ([`Transcript::stream_fake`],
//! [`Transcript::packet_fake`]; replay has no path to a real transport), or recorded by a [`crate::Recorder`].

use rigpack_proto::{Millis, Parity, TransportSettings};
use serde_json::{json, Map, Value};

use crate::error::{IoError, Result};
use crate::fake::{PacketFake, StreamFake};
use crate::hex;
use crate::transport::Control;

/// The kit schema of transcripts.
pub const SCHEMA: &str = "transcript.schema.json";

/// How received bytes are read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    /// A byte stream (the default).
    #[default]
    Stream,
    /// Each `recv` event is one packet.
    Packet,
}

/// One event of a transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A frame was sent.
    Send(Vec<u8>),
    /// Bytes (or a packet) arrived at a time on the transport's clock.
    Recv {
        /// The time, in milliseconds.
        at: Millis,
        /// What arrived.
        bytes: Vec<u8>,
    },
    /// A wait ended without an answer, at this time.
    Tick(Millis),
    /// The radio is gone.
    Disconnect,
    /// A typed setting was applied.
    Control(Control),
}

/// A transcript. Top-level keys the kit does not define (a recorded outcome, say) are not kept.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Transcript {
    /// Stream or packet.
    pub kind: Kind,
    /// Free text.
    pub description: Option<String>,
    /// The events, in order.
    pub events: Vec<Event>,
}

fn parity_name(p: Parity) -> &'static str {
    match p {
        Parity::None => "none",
        Parity::Even => "even",
        Parity::Odd => "odd",
    }
}

pub(crate) fn control_to_json(c: &Control) -> Value {
    match c {
        Control::Line(s) => json!({
            "kind": "line", "rate": s.rate, "data_bits": s.data_bits,
            "parity": parity_name(s.parity), "stop_bits": s.stop_bits,
        }),
        Control::ModemLines { dtr, rts } => json!({"kind": "modem", "dtr": dtr, "rts": rts}),
        Control::Timeout(ms) => json!({"kind": "timeout", "ms": ms}),
        Control::Reset => json!({"kind": "reset"}),
        Control::Purge => json!({"kind": "purge"}),
    }
}

fn number(v: &Value, key: &str, at: usize) -> Result<u64> {
    v.get(key)
        .and_then(Value::as_u64)
        .ok_or_else(|| IoError::transcript(at, format!("control: {key} is not a number")))
}

fn boolean(v: &Value, key: &str, at: usize) -> Result<bool> {
    v.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| IoError::transcript(at, format!("control: {key} is not a boolean")))
}

pub(crate) fn control_from_json(v: &Value, at: usize) -> Result<Control> {
    let narrow = |n: u64, what: &str| {
        u32::try_from(n)
            .map_err(|_| IoError::transcript(at, format!("control: {what} {n} is too large")))
    };
    match v.get("kind").and_then(Value::as_str) {
        Some("line") => {
            let parity = match v.get("parity").and_then(Value::as_str) {
                Some("none") => Parity::None,
                Some("even") => Parity::Even,
                Some("odd") => Parity::Odd,
                _ => return Err(IoError::transcript(at, "control: bad parity")),
            };
            let small = |key: &str| {
                u8::try_from(number(v, key, at)?)
                    .map_err(|_| IoError::transcript(at, format!("control: {key} is too large")))
            };
            Ok(Control::Line(TransportSettings {
                rate: narrow(number(v, "rate", at)?, "rate")?,
                data_bits: small("data_bits")?,
                parity,
                stop_bits: small("stop_bits")?,
                inter_frame_ms: 0,
            }))
        }
        Some("modem") => Ok(Control::ModemLines {
            dtr: boolean(v, "dtr", at)?,
            rts: boolean(v, "rts", at)?,
        }),
        Some("timeout") => Ok(Control::Timeout(number(v, "ms", at)?)),
        Some("reset") => Ok(Control::Reset),
        Some("purge") => Ok(Control::Purge),
        _ => Err(IoError::transcript(at, "control: unknown kind")),
    }
}

impl Transcript {
    /// A transcript of the events.
    pub fn new(kind: Kind, events: Vec<Event>) -> Transcript {
        Transcript {
            kind,
            description: None,
            events,
        }
    }

    /// Load a transcript from JSON text. It is validated against the kit schema; a refusal names the event.
    pub fn from_json_str(text: &str) -> Result<Transcript> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| IoError::transcript(0, e.to_string()))?;
        Transcript::from_json(&value)
    }

    /// Load a transcript from a JSON value (validated, see [`Transcript::from_json_str`]).
    pub fn from_json(value: &Value) -> Result<Transcript> {
        validate(value)?;
        let kind = match value.get("kind").and_then(Value::as_str) {
            Some("packet") => Kind::Packet,
            _ => Kind::Stream,
        };
        let description = value
            .get("description")
            .and_then(Value::as_str)
            .map(str::to_string);
        let mut events = Vec::new();
        // validated: `events` is an array of well-formed events
        for (i, ev) in value["events"].as_array().into_iter().flatten().enumerate() {
            events.push(event_from_json(ev, i)?);
        }
        Ok(Transcript {
            kind,
            description,
            events,
        })
    }

    /// The transcript as JSON, following the schema.
    pub fn to_json(&self) -> Value {
        let mut m = Map::new();
        m.insert(
            "schema_version".into(),
            Value::from(rigpack_spec::schema::schema_version(SCHEMA).unwrap_or("0.1.0")),
        );
        if self.kind == Kind::Packet {
            m.insert("kind".into(), Value::from("packet"));
        }
        if let Some(d) = &self.description {
            m.insert("description".into(), Value::from(d.as_str()));
        }
        let events: Vec<Value> = self.events.iter().map(event_to_json).collect();
        m.insert("events".into(), Value::Array(events));
        Value::Object(m)
    }

    /// The transcript as indented JSON text.
    pub fn to_json_string(&self) -> String {
        serde_json::to_string_pretty(&self.to_json()).unwrap_or_default()
    }

    /// Replay as a stream fake (frames as recorded; see [`StreamFake`] for the delivery modes and injections).
    pub fn stream_fake(&self) -> StreamFake {
        StreamFake::from_events(self.events.clone())
    }

    /// Replay as a packet fake: each `recv` event is one packet.
    pub fn packet_fake(&self) -> PacketFake {
        PacketFake::from_events(self.events.clone())
    }
}

fn event_to_json(e: &Event) -> Value {
    match e {
        Event::Send(b) => json!({"send": hex::encode(b)}),
        Event::Recv { at, bytes } => json!({"at": at, "recv": hex::encode(bytes)}),
        Event::Tick(t) => json!({"tick": t}),
        Event::Disconnect => json!({"disconnect": true}),
        Event::Control(c) => json!({"control": control_to_json(c)}),
    }
}

fn event_from_json(ev: &Value, at: usize) -> Result<Event> {
    let bytes = |key: &str| -> Result<Vec<u8>> {
        let text = ev.get(key).and_then(Value::as_str).unwrap_or_default();
        hex::decode(text).map_err(|e| IoError::transcript(at, e.to_string()))
    };
    if ev.get("send").is_some() {
        Ok(Event::Send(bytes("send")?))
    } else if ev.get("recv").is_some() {
        Ok(Event::Recv {
            at: ev["at"].as_u64().unwrap_or_default(),
            bytes: bytes("recv")?,
        })
    } else if let Some(t) = ev.get("tick").and_then(Value::as_u64) {
        Ok(Event::Tick(t))
    } else if ev.get("disconnect").is_some() {
        Ok(Event::Disconnect)
    } else {
        control_from_json(&ev["control"], at).map(Event::Control)
    }
}

/// Validate a transcript document: the version, then the schema. A refusal names the event.
fn validate(doc: &Value) -> Result<()> {
    let version = doc
        .get("schema_version")
        .and_then(Value::as_str)
        .ok_or_else(|| IoError::transcript(0, "schema_version is missing"))?;
    rigpack_spec::schema::check_schema_version(version, SCHEMA, "transcript")
        .map_err(|e| IoError::transcript(0, e.to_string()))?;
    let whole = rigpack_spec::schema::validate(SCHEMA, doc, "transcript");
    let Err(whole_error) = whole else {
        return Ok(());
    };
    // find the first event that is wrong on its own
    for (i, ev) in doc["events"].as_array().into_iter().flatten().enumerate() {
        let one = json!({"schema_version": version, "events": [ev]});
        if let Err(e) = rigpack_spec::schema::validate(SCHEMA, &one, "event") {
            return Err(IoError::transcript(i, e.to_string()));
        }
    }
    Err(IoError::transcript(0, whole_error.to_string()))
}
