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
//! <ms> observe <endpoint> <hex>
//! ```
//!
//! An `observe` line is a packet collected on the observed IN endpoint of a USB radio (`0x83` form of the endpoint
//! address). It is no event of the protocol: [`parse_capture`] skips it, so replay and `capture decode` never see it.

use std::collections::VecDeque;
use std::io::Write;
use std::sync::Arc;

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

        /// A packet of the observed endpoint, collected at `time`. Only a sink that writes debug lines keeps it.
        fn observed(&mut self, _time: Millis, _endpoint: u8, _bytes: &[u8]) -> Result<()> {
            Ok(())
        }
    }
}
use sealed::Sink;

/// The sink of [`Recorder`]: the events.
#[derive(Debug, Default, Clone)]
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
pub struct Lines<W: Write> {
    writer: Option<W>,
    hosts: Vec<HostValue>,
}

impl<W: Write> Sink for Lines<W> {
    fn event(
        &mut self,
        time: Millis,
        event: Event,
        verdict: Option<(String, String)>,
    ) -> Result<()> {
        let event = match event {
            Event::Send(b) => Event::Send(redact_bytes(&b, &self.hosts).0),
            Event::Recv { at, bytes } => Event::Recv {
                at,
                bytes: redact_bytes(&bytes, &self.hosts).0,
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
        let writer = self
            .writer
            .as_mut()
            .expect("the writer is held until it is given back");
        writeln!(writer, "{line}").map_err(|e| IoError::Io {
            operation: "capture".into(),
            source: e,
        })
    }

    fn redact_hosts(&mut self, values: Vec<HostValue>) {
        self.hosts = values;
    }

    fn observed(&mut self, time: Millis, endpoint: u8, bytes: &[u8]) -> Result<()> {
        let bytes = redact_bytes(bytes, &self.hosts).0;
        let writer = self
            .writer
            .as_mut()
            .expect("the writer is held until it is given back");
        writeln!(
            writer,
            "{time} observe {endpoint:#04x} {}",
            hex::encode(&bytes)
        )
        .map_err(|e| IoError::Io {
            operation: "capture".into(),
            source: e,
        })
    }
}

/// The forms of the run's secret that the taps scan received bytes for: each with the slot key. The first form of a
/// slot is the padded one, the second the plain encoded one. Never printed, zeroed when dropped.
struct Forms {
    items: Vec<(String, Vec<u8>)>,
}

impl Forms {
    /// How many received bytes a tap keeps back from its sink: one less than the longest form.
    fn keep(&self) -> usize {
        self.items
            .iter()
            .map(|(_, f)| f.len())
            .max()
            .unwrap_or(0)
            .saturating_sub(1)
    }
}

impl std::fmt::Debug for Forms {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Forms(<held>)")
    }
}

impl Drop for Forms {
    fn drop(&mut self) {
        for (_, form) in &mut self.items {
            form.fill(0);
        }
    }
}

thread_local! {
    /// The runs in force on this thread that hold an admitted secret, oldest first, with their ids.
    static WATCHES: std::cell::RefCell<Vec<(u64, Arc<Forms>)>> = const { std::cell::RefCell::new(Vec::new()) };
    static NEXT_WATCH: std::cell::Cell<u64> = const { std::cell::Cell::new(1) };
}

/// The run in force: its id (0 when none) and its forms.
fn current_watch() -> (u64, Option<Arc<Forms>>) {
    WATCHES.with(|w| {
        w.borrow()
            .last()
            .map_or((0, None), |(id, f)| (*id, Some(Arc::clone(f))))
    })
}

/// A run that holds an admitted secret: while it lives, every tap on this thread scans the received bytes for the
/// secret's forms (ADR 0040 follow-up). The driver holds it for the whole run, so that it ends with the run and the
/// forms are dropped. Several may live at once; the last one made is in force.
#[derive(Debug)]
pub(crate) struct Watch(u64);

impl Watch {
    /// Watch for the secret of slot `key`: its `padded` form (the field width, when the secret fits it) and its
    /// `plain` encoded form. An empty form is not watched.
    #[allow(dead_code)] // the run scope of the driver makes the watch
    pub(crate) fn new(key: &str, padded: Option<Vec<u8>>, plain: &[u8]) -> Watch {
        let items = padded
            .into_iter()
            .chain(std::iter::once(plain.to_vec()))
            .filter(|f| !f.is_empty())
            .map(|f| (key.to_string(), f))
            .collect();
        let id = NEXT_WATCH.with(|n| n.replace(n.get() + 1));
        WATCHES.with(|w| w.borrow_mut().push((id, Arc::new(Forms { items }))));
        Watch(id)
    }
}

impl Drop for Watch {
    fn drop(&mut self) {
        WATCHES.with(|w| w.borrow_mut().retain(|(id, _)| *id != self.0));
    }
}

/// An event that the tap has not given to its sink yet, with the spans that go with it.
#[derive(Clone)]
struct Held {
    time: Millis,
    /// For a packet of an observed endpoint: the endpoint. The event is then a receive that is no protocol event.
    observed: Option<u8>,
    event: Event,
    private: Vec<PrivateSpan>,
    secret: Vec<PrivateSpan>,
}

impl Held {
    fn new(time: Millis, event: Event, private: Vec<PrivateSpan>) -> Held {
        Held {
            time,
            observed: None,
            event,
            private,
            secret: Vec::new(),
        }
    }

    fn deliver<S: Sink>(self, sink: &mut S) -> Result<()> {
        if let (Some(endpoint), Event::Recv { bytes, .. }) = (self.observed, &self.event) {
            return sink.observed(self.time, endpoint, bytes);
        }
        sink.private_spans(self.private);
        sink.secret_spans(self.secret);
        sink.event(self.time, self.event, None)
    }
}

/// What a tap keeps of the run in force: its forms and the events held back from the sink since the last sent frame,
/// whose last `keep` received bytes may still be the start of a match.
#[derive(Default, Clone)]
struct Window {
    run: u64,
    forms: Option<Arc<Forms>>,
    held: VecDeque<Held>,
}

impl Window {
    /// The received bytes in the held events of one endpoint (`None`: the declared one).
    fn received(&self, observed: Option<u8>) -> usize {
        self.held
            .iter()
            .filter(|h| h.observed == observed)
            .map(|h| match &h.event {
                Event::Recv { bytes, .. } => bytes.len(),
                _ => 0,
            })
            .sum()
    }

    /// [`Window::scan_endpoint`] for the declared endpoint and for the observed ones: each is a run of bytes of its
    /// own.
    fn scan(&mut self, forms: &Forms, last: bool) {
        let mut endpoints: Vec<Option<u8>> = self.held.iter().map(|h| h.observed).collect();
        endpoints.sort_unstable();
        endpoints.dedup();
        for endpoint in endpoints {
            self.scan_endpoint(endpoint, forms, last);
        }
    }

    /// Overwrite with the placeholder every match of a form of `forms` in the received bytes of the held events of
    /// one endpoint, taken as one run of bytes, and note each event's part of it. The padded form goes first, then the
    /// plain one. A match that spans events is noted once per event. A match of a form is not made while the bytes
    /// from its start to the end are still the start of a longer form: the rest of that form may be on its way (unless
    /// `last`, when nothing more is coming).
    fn scan_endpoint(&mut self, observed: Option<u8>, forms: &Forms, last: bool) {
        let mut buf = Vec::new();
        let mut covered = Vec::new();
        let mut starts = Vec::new();
        for (i, h) in self.held.iter().enumerate() {
            if h.observed != observed {
                continue;
            }
            if let Event::Recv { bytes, .. } = &h.event {
                starts.push((i, buf.len(), bytes.len()));
                buf.extend_from_slice(bytes);
                covered.resize(buf.len(), false);
                for (_, offset, size) in &h.secret {
                    let start = buf.len() - bytes.len();
                    covered[start + offset..start + offset + size].fill(true);
                }
            }
        }
        let mut found = Vec::new();
        for (key, form) in &forms.items {
            let n = form.len();
            let mut at = 0;
            while n > 0 && at + n <= buf.len() {
                let pending = !last
                    && forms.items.iter().any(|(_, longer)| {
                        longer.len() > buf.len() - at && longer.starts_with(&buf[at..])
                    });
                if buf[at..at + n] == form[..]
                    && !covered[at..at + n].iter().all(|c| *c)
                    && !pending
                {
                    buf[at..at + n].fill(PLACEHOLDER);
                    covered[at..at + n].fill(true);
                    found.push((key, at, n));
                    at += n;
                } else {
                    at += 1;
                }
            }
        }
        if found.is_empty() {
            return;
        }
        for (i, start, len) in starts {
            let held = &mut self.held[i];
            if let Event::Recv { bytes, .. } = &mut held.event {
                bytes.copy_from_slice(&buf[start..start + len]);
            }
            for (key, at, n) in &found {
                let (lo, hi) = ((*at).max(start), (*at + n).min(start + len));
                if lo < hi {
                    held.secret.push(((*key).clone(), lo - start, hi - lo));
                }
            }
            held.secret.sort_by_key(|(_, offset, _)| *offset);
        }
    }
}

/// A transport that reports each operation to a sink.
pub struct Tap<T, S: Sink> {
    inner: T,
    sink: S,
    private: Option<MaskState>,
    window: Window,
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
            window: Window::default(),
        }
    }

    /// The events recorded so far, as a transcript of `kind`. Received events that the tap still holds back for the
    /// scan for the run's secret are included, redacted as they will be recorded.
    pub fn transcript(&self, kind: Kind) -> Transcript {
        let mut sink = self.sink.clone();
        let mut window = self.window.clone();
        if let Some(forms) = window.forms.clone() {
            window.scan(&forms, true);
        }
        for held in window.held {
            let _ = held.deliver(&mut sink);
        }
        let mut t = Transcript::new(kind, sink.events);
        t.redactions = sink.redactions;
        t
    }
}

impl<T, W: Write> Tap<T, Lines<W>> {
    /// Capture what happens on `inner` to `writer`.
    pub fn capture(inner: T, writer: W) -> Capture<T, W> {
        Tap {
            inner,
            sink: Lines {
                writer: Some(writer),
                hosts: Vec::new(),
            },
            private: None,
            window: Window::default(),
        }
    }

    /// Give back the writer.
    pub fn into_writer(mut self) -> W {
        let _ = self.flush_held();
        self.sink
            .writer
            .take()
            .expect("the writer is held until it is given back")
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
            window: Window::default(),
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

    /// The bytes of a received event with the private spans replaced, and those spans.
    fn mask_received(&mut self, bytes: &[u8]) -> (Vec<u8>, Vec<PrivateSpan>) {
        match self.private.as_mut() {
            Some(p) => p.received(bytes),
            None => (bytes.to_vec(), Vec::new()),
        }
    }

    /// The run in force changed (a run that holds a secret began or ended): what the tap still holds back belongs to
    /// the old run and goes to the sink now, then the tap follows the run in force.
    fn sync_run(&mut self) -> Result<()> {
        let (id, forms) = current_watch();
        if id != self.window.run {
            self.flush_held()?;
            self.window.run = id;
            self.window.forms = forms;
        }
        Ok(())
    }

    /// Give every held event to the sink, in order, after a last scan. A tail that is not a full match goes out
    /// unchanged.
    fn flush_held(&mut self) -> Result<()> {
        if let Some(forms) = self.window.forms.clone() {
            self.window.scan(&forms, true);
        }
        while let Some(held) = self.window.held.pop_front() {
            held.deliver(&mut self.sink)?;
        }
        Ok(())
    }

    /// Take one event: scan the received bytes of the run's window for the secret, then give the sink every event that
    /// can no longer be part of a match.
    fn hold(&mut self, held: Held) -> Result<()> {
        self.sync_run()?;
        self.window.held.push_back(held);
        if let Some(forms) = self.window.forms.clone() {
            self.window.scan(&forms, false);
        }
        let keep = self.window.forms.as_ref().map_or(0, |f| f.keep());
        while let Some(front) = self.window.held.front() {
            let own = match &front.event {
                Event::Recv { bytes, .. } => bytes.len(),
                _ => 0,
            };
            if self.window.received(front.observed) - own < keep {
                break;
            }
            let Some(held) = self.window.held.pop_front() else {
                break;
            };
            held.deliver(&mut self.sink)?;
        }
        Ok(())
    }

    /// A received chunk, a timeout or a disconnect: the event the transport's answer makes at `at`. Any other error
    /// is no event.
    fn answered(&mut self, at: Millis, got: &Result<Vec<u8>>) -> Result<()> {
        let (event, private) = match got {
            Ok(bytes) => {
                let (bytes, private) = self.mask_received(bytes);
                (Event::Recv { at, bytes }, private)
            }
            Err(IoError::Timeout) => (Event::Tick(at), Vec::new()),
            Err(IoError::Disconnected) => (Event::Disconnect, Vec::new()),
            Err(_) => return Ok(()),
        };
        self.hold(Held::new(at, event, private))
    }

    /// A sent frame ends the window: every held event goes to the sink first, then the send is recorded.
    fn sent(
        &mut self,
        time: Millis,
        bytes: Vec<u8>,
        secret: Vec<PrivateSpan>,
        v: (String, String),
    ) -> Result<()> {
        self.sync_run()?;
        self.flush_held()?;
        self.sink.secret_spans(secret);
        self.sink.event(time, Event::Send(bytes), Some(v))
    }
}

impl<T: PacketTransport, S: Sink> Tap<T, S> {
    /// Take the packets that the inner transport collected on its observed endpoint during the operation that ended at
    /// `at`, in arrival order: they follow the operation's own event, wait in the same window and are scanned for the
    /// run's secret as a receive is. A line is never earlier than the one before it.
    fn note_observed(&mut self, at: Millis) -> Result<()> {
        for (endpoint, time, bytes) in self.inner.observed() {
            let event = Event::Recv { at: time, bytes };
            self.hold(Held {
                observed: Some(endpoint),
                ..Held::new(time.max(at), event, Vec::new())
            })?;
        }
        Ok(())
    }
}

impl<T, S: Sink> Drop for Tap<T, S> {
    fn drop(&mut self) {
        let _ = self.flush_held();
    }
}

impl<T: StreamTransport, S: Sink> StreamTransport for Tap<T, S> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        let (raw, v) = (frame.bytes().to_vec(), verdict(&frame));
        let (bytes, secret) = redact_secret(&frame);
        self.inner.send(frame)?;
        self.note_sent(&raw);
        let now = StreamTransport::now(&self.inner);
        self.sent(now, bytes, secret, v)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        let got = self.inner.recv(deadline);
        let at = StreamTransport::now(&self.inner);
        self.answered(at, &got)?;
        got
    }

    fn now(&self) -> Millis {
        self.inner.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.inner.apply(control.clone())?;
        let at = StreamTransport::now(&self.inner);
        self.hold(Held::new(at, Event::Control(control), Vec::new()))
    }
}

impl<T: PacketTransport, S: Sink> PacketTransport for Tap<T, S> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        let (raw, v) = (frame.bytes().to_vec(), verdict(&frame));
        let (bytes, secret) = redact_secret(&frame);
        let sent = self.inner.send(frame);
        let now = PacketTransport::now(&self.inner);
        if sent.is_ok() {
            self.note_sent(&raw);
            self.sent(now, bytes, secret, v)?;
        }
        // the error of the link goes before one of the capture
        let noted = self.note_observed(now);
        sent.and(noted)
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        let got = self.inner.recv(timeout, max_len);
        let at = PacketTransport::now(&self.inner);
        self.answered(at, &got)?;
        self.note_observed(at)?;
        got
    }

    fn now(&self) -> Millis {
        self.inner.now()
    }

    fn observed(&mut self) -> Vec<(u8, Millis, Vec<u8>)> {
        self.inner.observed()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.inner.apply(control.clone())?;
        let at = PacketTransport::now(&self.inner);
        self.hold(Held::new(at, Event::Control(control), Vec::new()))
    }

    fn reset(&mut self) -> Result<()> {
        self.inner.reset()?;
        let at = PacketTransport::now(&self.inner);
        self.hold(Held::new(at, Event::Control(Control::Reset), Vec::new()))
    }
}

/// Read a capture back into a transcript of `kind`. A bad line is refused naming its event index (the number of
/// events before it).
pub fn parse_capture(text: &str, kind: Kind) -> Result<Transcript> {
    let mut events = Vec::new();
    for (number, line) in text
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l.trim()))
        .filter(|(_, l)| !l.is_empty() && !l.starts_with('#'))
    {
        let at = events.len();
        // the error names the line number and the fault, never a part of the line
        let bad = |m: &str| IoError::transcript(at, format!("capture line {number}: {m}"));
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
            // a packet of an observed endpoint is no event of the protocol
            "observe" => continue,
            "timeout" => Event::Tick(time),
            "disconnect" => Event::Disconnect,
            "control" => {
                let v = serde_json::from_str(rest).map_err(|_| bad("bad control"))?;
                Event::Control(control_from_json(&v, at).map_err(|e| match e {
                    // state the reason once: the line error adds the place
                    IoError::Transcript { message, .. } => bad(&message),
                    e => bad(&e.to_string()),
                })?)
            }
            _ => return Err(bad("unknown event")),
        });
    }
    Ok(Transcript::new(kind, events))
}
