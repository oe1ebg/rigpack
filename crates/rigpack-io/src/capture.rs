//! Recording and debug capture. Both wrap a transport, pass every operation through and report what happened:
//!
//! * [`Recorder`] appends the events of a [`Transcript`]: sends, receives with the clock time, a timeout as a
//!   `tick`, a disconnect and controls.
//! * [`Capture`] writes one debug line per event to an `io::Write`: the time, the direction and the hex, and for a
//!   sent frame the gate's verdict: the path and the admitting entry (P12). [`parse_capture`] reads the lines back
//!   into a transcript.
//!
//! A third sink, [`crate::wire_log`], writes pcapng blocks that are flushed one by one (P50).
//!
//! None exposes the transport inside: there is no way to send around the wrapper.
//!
//! Capture format, one event per line (`#` starts a comment):
//!
//! ```text
//! <ms> send <hex> path=<read|write> entry=<id>
//! <ms> recv <hex>
//! <ms> timeout
//! <ms> disconnect
//! <ms> control <json>
//! ```

use std::io::Write;

use rigpack_proto::{GatedFrame, HostValue, Millis};

use crate::device_info::{MaskState, PrivateMask, PrivateSpan};
use crate::error::{IoError, Result};
use crate::hex;
use crate::transcript::{
    control_from_json, control_to_json, redact_bytes, Event, Kind, Redaction, RedactionKind,
    Transcript, PLACEHOLDER,
};
use crate::transport::{Control, PacketTransport, StreamTransport};
use crate::wire_log::{EventLog, WireSink};

pub(crate) mod sealed {
    use super::*;

    /// Where a wrapper reports its events. Sealed: the two sinks of this module.
    pub trait Sink {
        /// An event at `time`; for a send, the gate's path and entry.
        fn event(
            &mut self,
            time: Millis,
            event: Event,
            verdict: Option<(String, String)>,
        ) -> Result<()>;

        /// The host values `(key, bytes)` this sink replaces with the placeholder (P33).
        fn redact_hosts(&mut self, values: Vec<HostValue>);

        /// The private spans `(entry name, offset, size)` that the tap has already replaced in the bytes of the event
        /// that follows (P47). A sink that keeps redactions records them with the kind `private`.
        fn private_spans(&mut self, _spans: Vec<PrivateSpan>) {}

        /// The secret spans `(slot key, offset, size)` that the tap has already replaced in the bytes of the send
        /// event that follows (ADR 0040). A sink that keeps redactions records them with the kind `secret`.
        fn secret_spans(&mut self, _spans: Vec<PrivateSpan>) {}
    }
}
use sealed::Sink;

/// The sink of [`Recorder`]: the events.
#[derive(Debug, Default)]
pub struct Events {
    events: Vec<Event>,
    hosts: Vec<HostValue>,
    redactions: Vec<Redaction>,
    private: Vec<PrivateSpan>,
    secret: Vec<PrivateSpan>,
}

impl Sink for Events {
    fn event(&mut self, _: Millis, mut event: Event, _: Option<(String, String)>) -> Result<()> {
        let index = self.events.len();
        for (key, offset, size) in self.private.drain(..) {
            self.redactions.push(Redaction {
                key,
                kind: RedactionKind::Private,
                event: index,
                offset,
                size,
            });
        }
        for (key, offset, size) in self.secret.drain(..) {
            self.redactions.push(Redaction {
                key,
                kind: RedactionKind::Secret,
                event: index,
                offset,
                size,
            });
        }
        let bytes = match &mut event {
            Event::Send(b) => Some(b),
            Event::Recv { bytes, .. } => Some(bytes),
            _ => None,
        };
        if let Some(bytes) = bytes {
            let (red, spans) = redact_bytes(bytes, &self.hosts);
            *bytes = red;
            for (key, kind, offset, size) in spans {
                self.redactions.push(Redaction {
                    key,
                    kind: RedactionKind::Host(kind),
                    event: index,
                    offset,
                    size,
                });
            }
        }
        self.events.push(event);
        Ok(())
    }

    fn redact_hosts(&mut self, values: Vec<HostValue>) {
        self.hosts = values;
    }

    fn private_spans(&mut self, spans: Vec<PrivateSpan>) {
        self.private = spans;
    }

    fn secret_spans(&mut self, spans: Vec<PrivateSpan>) {
        self.secret = spans;
    }
}

/// The sink of [`Capture`]: a writer.
pub struct Lines<W: Write>(W, Vec<HostValue>);

impl<W: Write> Sink for Lines<W> {
    fn event(
        &mut self,
        time: Millis,
        event: Event,
        verdict: Option<(String, String)>,
    ) -> Result<()> {
        let event = match event {
            Event::Send(b) => Event::Send(redact_bytes(&b, &self.1).0),
            Event::Recv { at, bytes } => Event::Recv {
                at,
                bytes: redact_bytes(&bytes, &self.1).0,
            },
            other => other,
        };
        let line = match (&event, verdict) {
            (Event::Send(b), Some((path, entry))) => {
                format!("{time} send {} path={path} entry={entry}", hex::encode(b))
            }
            (Event::Send(b), None) => format!("{time} send {}", hex::encode(b)),
            (Event::Recv { bytes, .. }, _) => format!("{time} recv {}", hex::encode(bytes)),
            (Event::Tick(_), _) => format!("{time} timeout"),
            (Event::Disconnect, _) => format!("{time} disconnect"),
            (Event::Control(c), _) => format!("{time} control {}", control_to_json(c)),
        };
        writeln!(self.0, "{line}").map_err(|e| IoError::Io {
            operation: "capture".into(),
            source: e,
        })
    }

    fn redact_hosts(&mut self, values: Vec<HostValue>) {
        self.1 = values;
    }
}

/// A transport that reports each operation to a sink.
pub struct Tap<T, S> {
    inner: T,
    sink: S,
    private: Option<MaskState>,
}

/// A transport that records a [`Transcript`].
pub type Recorder<T> = Tap<T, Events>;
/// A transport that writes a debug capture.
pub type Capture<T, W> = Tap<T, Lines<W>>;

impl<T> Tap<T, Events> {
    /// Record what happens on `inner`.
    pub fn record(inner: T) -> Recorder<T> {
        Tap {
            inner,
            sink: Events::default(),
            private: None,
        }
    }

    /// The events recorded so far, as a transcript of `kind`.
    pub fn transcript(&self, kind: Kind) -> Transcript {
        let mut t = Transcript::new(kind, self.sink.events.clone());
        t.redactions = self.sink.redactions.clone();
        t
    }
}

impl<T, W: Write> Tap<T, Lines<W>> {
    /// Capture what happens on `inner` to `writer`.
    pub fn capture(inner: T, writer: W) -> Capture<T, W> {
        Tap {
            inner,
            sink: Lines(writer, Vec::new()),
            private: None,
        }
    }

    /// Give back the writer.
    pub fn into_writer(self) -> W {
        self.sink.0
    }
}

impl<T, W: Write> Tap<T, WireSink<W>> {
    /// Log what happens on `inner` to the wire log `log` (a passive sink: it sees what the transport already did and
    /// sends nothing). Writes the interface block of `kind` when the log has none for it yet.
    pub fn wire(inner: T, log: &EventLog<W>, kind: Kind) -> Result<Tap<T, WireSink<W>>> {
        Ok(Tap {
            inner,
            sink: WireSink::open(log, kind)?,
            private: None,
        })
    }
}

fn verdict(frame: &GatedFrame) -> (String, String) {
    (frame.path().to_string(), frame.entry().to_string())
}

/// The bytes of a sent frame with every secret range replaced by [`PLACEHOLDER`], and the replaced spans as
/// `(slot key, offset, size)` (ADR 0040). A frame without secret ranges comes back as it is.
pub(crate) fn redact_secret(frame: &GatedFrame) -> (Vec<u8>, Vec<PrivateSpan>) {
    let mut bytes = frame.bytes().to_vec();
    let key = frame.secret_key().unwrap_or_default();
    let mut spans = Vec::new();
    for r in frame.secret_ranges() {
        if let Some(slot) = bytes.get_mut(r.clone()) {
            slot.fill(PLACEHOLDER);
            spans.push((key.to_string(), r.start, r.len()));
        }
    }
    (bytes, spans)
}

impl<T, S: Sink> Tap<T, S> {
    /// Replace the host values `(key, bytes)` (host name, adapter address, local time) with the placeholder in every
    /// sent and received frame from now on. A recorder keeps each replaced span with its key.
    pub fn redacting(mut self, values: Vec<HostValue>) -> Self {
        self.sink.redact_hosts(values);
        self
    }

    /// Replace the bytes of the private device-info entries of `mask` with the placeholder in every received frame
    /// that answers a masked request, before the sink sees it (P47). The caller of the transport still gets the real
    /// bytes. A recorder keeps each replaced span with the entry name and the kind `private`.
    pub fn masking(mut self, mask: Option<PrivateMask>) -> Self {
        self.private = mask.map(|m| m.state());
        self
    }

    /// A frame went out: the mask arms on a masked request.
    fn note_sent(&mut self, bytes: &[u8]) {
        if let Some(p) = self.private.as_mut() {
            p.sent(bytes);
        }
    }

    /// The bytes of a received event with the private spans replaced; the sink is told about the spans.
    fn mask_received(&mut self, bytes: &[u8]) -> Vec<u8> {
        match self.private.as_mut() {
            Some(p) => {
                let (out, spans) = p.received(bytes);
                self.sink.private_spans(spans);
                out
            }
            None => bytes.to_vec(),
        }
    }
}

impl<T: StreamTransport, S: Sink> StreamTransport for Tap<T, S> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        let (raw, v) = (frame.bytes().to_vec(), verdict(&frame));
        let (bytes, secret) = redact_secret(&frame);
        self.inner.send(frame)?;
        self.note_sent(&raw);
        self.sink.secret_spans(secret);
        self.sink
            .event(self.inner.now(), Event::Send(bytes), Some(v))
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        let got = self.inner.recv(deadline);
        let at = self.inner.now();
        let event = match &got {
            Ok(bytes) => Event::Recv {
                at,
                bytes: self.mask_received(bytes),
            },
            Err(IoError::Timeout) => Event::Tick(at),
            Err(IoError::Disconnected) => Event::Disconnect,
            Err(_) => return got,
        };
        self.sink.event(at, event, None)?;
        got
    }

    fn now(&self) -> Millis {
        self.inner.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.inner.apply(control.clone())?;
        self.sink
            .event(self.inner.now(), Event::Control(control), None)
    }
}

impl<T: PacketTransport, S: Sink> PacketTransport for Tap<T, S> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        let (raw, v) = (frame.bytes().to_vec(), verdict(&frame));
        let (bytes, secret) = redact_secret(&frame);
        self.inner.send(frame)?;
        self.note_sent(&raw);
        self.sink.secret_spans(secret);
        self.sink
            .event(self.inner.now(), Event::Send(bytes), Some(v))
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        let got = self.inner.recv(timeout, max_len);
        let at = self.inner.now();
        let event = match &got {
            Ok(bytes) => Event::Recv {
                at,
                bytes: self.mask_received(bytes),
            },
            Err(IoError::Timeout) => Event::Tick(at),
            Err(IoError::Disconnected) => Event::Disconnect,
            Err(_) => return got,
        };
        self.sink.event(at, event, None)?;
        got
    }

    fn now(&self) -> Millis {
        self.inner.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.inner.apply(control.clone())?;
        self.sink
            .event(self.inner.now(), Event::Control(control), None)
    }

    fn reset(&mut self) -> Result<()> {
        self.inner.reset()?;
        self.sink
            .event(self.inner.now(), Event::Control(Control::Reset), None)
    }
}

/// Read a capture back into a transcript of `kind`. A bad line is refused naming its event index (the number of
/// events before it).
pub fn parse_capture(text: &str, kind: Kind) -> Result<Transcript> {
    let mut events = Vec::new();
    for line in text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        let at = events.len();
        let bad = |m: &str| IoError::transcript(at, format!("capture line {line:?}: {m}"));
        let mut words = line.splitn(3, ' ');
        let time: Millis = words
            .next()
            .and_then(|t| t.parse().ok())
            .ok_or_else(|| bad("no time"))?;
        let what = words.next().ok_or_else(|| bad("no event"))?;
        let rest = words.next().unwrap_or_default();
        let first = rest.split(' ').next().unwrap_or_default();
        let frame = || hex::decode(first).map_err(|e| bad(&e.to_string()));
        events.push(match what {
            "send" => Event::Send(frame()?),
            "recv" => Event::Recv {
                at: time,
                bytes: frame()?,
            },
            "timeout" => Event::Tick(time),
            "disconnect" => Event::Disconnect,
            "control" => {
                let v = serde_json::from_str(rest).map_err(|e| bad(&e.to_string()))?;
                Event::Control(control_from_json(&v, at)?)
            }
            _ => return Err(bad("unknown event")),
        });
    }
    Ok(Transcript::new(kind, events))
}
