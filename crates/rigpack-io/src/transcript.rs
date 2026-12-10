//! Transcripts (`spec/schema/transcript.schema.json`): what a transport saw, event by event.
//!
//! A transcript is loaded and validated, saved, replayed into a fake ([`Transcript::stream_fake`],
//! [`Transcript::packet_fake`]; replay has no path to a real transport), or recorded by a [`crate::Recorder`].

use rigpack_proto::{GeneratedKind, HostValue, Millis, Parity, TransportSettings};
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

/// The byte that replaces a redacted host value in a transcript or a debug capture (schema 0.1.2).
pub const PLACEHOLDER: u8 = 0x2a;

/// The kind of a redacted span.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RedactionKind {
    /// A host value (host name, adapter address, local time): it has an injected value that a replay puts back.
    Host(GeneratedKind),
    /// The bytes of a private device-info entry (schema 0.1.3): received bytes without an injected value.
    Private,
    /// The bytes of a secret that the caller supplied for the run (schema 0.1.5): sent bytes without an injected value.
    /// The key is the secret slot key. A replay leaves them as the placeholder.
    Secret,
}

impl RedactionKind {
    /// The name of the kind in a transcript and in a wire log.
    pub fn name(&self) -> &'static str {
        match self {
            RedactionKind::Host(k) => k.name(),
            RedactionKind::Private => "private",
            RedactionKind::Secret => "secret",
        }
    }

    /// The kind of this name.
    pub fn parse(name: &str) -> Option<RedactionKind> {
        match name {
            "host_name" => Some(RedactionKind::Host(GeneratedKind::HostName)),
            "adapter_address" => Some(RedactionKind::Host(GeneratedKind::AdapterAddress)),
            "local_time" => Some(RedactionKind::Host(GeneratedKind::LocalTime)),
            "private" => Some(RedactionKind::Private),
            "secret" => Some(RedactionKind::Secret),
            _ => None,
        }
    }
}

/// A span of a host value (host name, adapter address, local time) or of a private entry that a recorder replaced with
/// [`PLACEHOLDER`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Redaction {
    /// The key of the generated value, or the name of the private entry.
    pub key: String,
    /// The kind of the span.
    pub kind: RedactionKind,
    /// The index of the event.
    pub event: usize,
    /// The byte offset in the frame of that event.
    pub offset: usize,
    /// The number of bytes.
    pub size: usize,
}

/// A redacted span: the key and the kind of the value, the offset and the size.
pub type Span = (String, GeneratedKind, usize, usize);

/// `bytes` with every occurrence of each host value replaced by [`PLACEHOLDER`] bytes, and the spans that were replaced
/// as `(key, kind, offset, size)`. An empty value is never searched. Occurrences do not overlap; the first value in the
/// list wins. A value that a frame carries split across two frames is not found.
pub fn redact_bytes(bytes: &[u8], values: &[HostValue]) -> (Vec<u8>, Vec<Span>) {
    let mut out = bytes.to_vec();
    let mut spans: Vec<Span> = Vec::new();
    for v in values {
        let (value, n) = (&v.bytes, v.bytes.len());
        if n == 0 || n > bytes.len() {
            continue;
        }
        let mut i = 0;
        while i + n <= bytes.len() {
            let free = !spans.iter().any(|(_, _, o, s)| i < o + s && *o < i + n);
            if free && bytes[i..i + n] == value[..] {
                out[i..i + n].fill(PLACEHOLDER);
                spans.push((v.key.clone(), v.kind, i, n));
                i += n;
            } else {
                i += 1;
            }
        }
    }
    spans.sort_by_key(|(_, _, o, _)| *o);
    (out, spans)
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
    /// The spans of host values that were replaced with the placeholder (schema 0.1.2); empty for a transcript
    /// without redactions.
    pub redactions: Vec<Redaction>,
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
            redactions: Vec::new(),
        }
    }

    /// The transcript with the host values `(key, value)` redacted in every sent and received frame, each span
    /// recorded with its key. Random and clock values are not passed here and stay as they are.
    pub fn redacted(&self, values: &[HostValue]) -> Transcript {
        let mut t = self.clone();
        for (i, e) in t.events.iter_mut().enumerate() {
            let bytes = match e {
                Event::Send(b) => b,
                Event::Recv { bytes, .. } => bytes,
                _ => continue,
            };
            let (red, spans) = redact_bytes(bytes, values);
            *bytes = red;
            t.redactions.extend(
                spans
                    .into_iter()
                    .map(|(key, kind, offset, size)| Redaction {
                        key,
                        kind: RedactionKind::Host(kind),
                        event: i,
                        offset,
                        size,
                    }),
            );
        }
        t
    }

    /// The transcript with the injected values put back into the recorded spans, so that a replay compares exactly the
    /// frames that were sent. A span whose key has no value, or whose size is not the value's, is refused; a value
    /// that differs from the recorded one makes the replay fail at the first frame that carries it.
    pub fn restored(&self, values: &[HostValue]) -> Result<Transcript> {
        let mut t = self.clone();
        for r in self
            .redactions
            .iter()
            .filter(|r| !matches!(r.kind, RedactionKind::Private | RedactionKind::Secret))
        {
            let value = values
                .iter()
                .find(|v| v.key == r.key)
                .map(|v| &v.bytes)
                .ok_or_else(|| {
                    IoError::transcript(r.event, format!("redaction: no value for {:?}", r.key))
                })?;
            let bytes = match t.events.get_mut(r.event) {
                Some(Event::Send(b)) => b,
                Some(Event::Recv { bytes, .. }) => bytes,
                _ => {
                    return Err(IoError::transcript(
                        r.event,
                        "redaction: the event holds no frame",
                    ))
                }
            };
            let slot = bytes
                .get_mut(r.offset..r.offset + r.size)
                .filter(|_| value.len() == r.size)
                .ok_or_else(|| {
                    IoError::transcript(r.event, format!("redaction: {:?} does not fit", r.key))
                })?;
            slot.copy_from_slice(value);
        }
        t.redactions.clear();
        Ok(t)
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
        let redactions = value["redactions"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|r| Redaction {
                key: r["key"].as_str().unwrap_or_default().to_string(),
                kind: r["kind"]
                    .as_str()
                    .and_then(RedactionKind::parse)
                    .unwrap_or(RedactionKind::Host(GeneratedKind::HostName)),
                event: r["event"].as_u64().unwrap_or_default() as usize,
                offset: r["offset"].as_u64().unwrap_or_default() as usize,
                size: r["size"].as_u64().unwrap_or_default() as usize,
            })
            .collect();
        Ok(Transcript {
            kind,
            description,
            events,
            redactions,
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
        if !self.redactions.is_empty() {
            let list = self.redactions.iter().map(|r| {
                json!({"key": r.key, "kind": r.kind.name(), "event": r.event, "offset": r.offset, "size": r.size})
            });
            m.insert("redactions".into(), Value::Array(list.collect()));
        }
        Value::Object(m)
    }

    /// The transcript as indented JSON text.
    pub fn to_json_string(&self) -> String {
        serde_json::to_string_pretty(&self.to_json()).unwrap_or_default()
    }

    /// The transcript with the fixed sources' host values put back into every redacted span ([`Snapshot::fixed`]; a
    /// span that no fixed value fits stays as recorded). Replays use this, so a recorded write replays exactly when
    /// the run's sources are the fixed ones.
    pub fn restored_fixed(&self) -> Transcript {
        let mut t = self.clone();
        for r in &self.redactions {
            let slot = match t.events.get_mut(r.event) {
                Some(Event::Send(b)) => Some(b),
                Some(Event::Recv { bytes, .. }) => Some(bytes),
                _ => None,
            };
            let RedactionKind::Host(kind) = r.kind else {
                continue;
            };
            let fixed = rigpack_proto::fixed_host_bytes(kind, r.size);
            if let (Some(b), Some(v)) = (slot, fixed) {
                if let Some(s) = b.get_mut(r.offset..r.offset + r.size) {
                    s.copy_from_slice(&v);
                }
            }
        }
        t.redactions.clear();
        t
    }

    /// Replay as a stream fake (frames as recorded; see [`StreamFake`] for the delivery modes and injections).
    pub fn stream_fake(&self) -> StreamFake {
        StreamFake::from_events(self.restored_fixed().events)
    }

    /// Replay as a packet fake: each `recv` event is one packet.
    pub fn packet_fake(&self) -> PacketFake {
        PacketFake::from_events(self.restored_fixed().events)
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
