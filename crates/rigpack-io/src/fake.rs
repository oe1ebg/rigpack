//! Fake radios: a stream fake and a packet fake, scripted by a transcript.
//!
//! Each has a virtual clock in milliseconds. It starts at 0 and moves only inside the fake: when a received event
//! is delivered (to its time) and when a wait ends without an answer (to the deadline). Nothing sleeps and nothing
//! reads the wall clock, and the clock never runs backwards.
//!
//! The fake expects the transcript's `send` events in order and answers with its `recv` events at their `at`
//! times. A `tick` event is a recorded timeout. A `disconnect` event ends the session: every later call fails with
//! `Disconnected`. `control` events are settings the caller may or may not apply; the fake records what it is given.
//!
//! A [`FakeOpener`] hands out one stream fake per transcript, in order, to a driver that opens its line once per
//! session: a transcript that starts with a `disconnect` event is an open attempt that fails. A [`FakePacketOpener`]
//! does the same with packet fakes.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rigpack_proto::{GatePath, GatedFrame, Millis};

use crate::error::{IoError, Result};
use crate::hex;
use crate::transcript::{Event, Transcript};
use crate::transport::{Control, Opener, PacketOpener, PacketTransport, StreamTransport};

/// How the stream fake hands out a received event. The bytes and the time are the same in every mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Delivery {
    /// The whole event in one receive.
    #[default]
    AsRecorded,
    /// One byte per receive.
    ByByte,
    /// At most this many bytes per receive.
    Chunks(usize),
}

/// What an injected error does to the answer of one send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InjectionKind {
    /// No answer: the wait times out.
    Drop,
    /// The answer is these bytes instead (a refusal, say).
    Replace(Vec<u8>),
    /// The answer is cut to this many bytes.
    Truncate(usize),
    /// One byte of the answer is xor-ed with `mask` (a checksum error).
    Xor {
        /// Offset in the answer.
        offset: usize,
        /// The mask.
        mask: u8,
    },
    /// The radio is gone instead of answering.
    Disconnect,
}

/// An injected error, keyed by the index of the send it applies to (0 for the first send of the script).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Injection {
    /// The index of the send whose answer is changed.
    pub send: usize,
    /// What happens.
    pub kind: InjectionKind,
}

/// A frame the fake received: its bytes and the gate's verdict.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentFrame {
    /// The frame bytes.
    pub bytes: Vec<u8>,
    /// The path the gate admitted it on.
    pub path: GatePath,
    /// The admitting entry.
    pub entry: String,
}

/// Rewrite the answer of the send `inj.send` (the `recv` events up to the next send).
fn inject(events: &mut Vec<Event>, inj: &Injection) -> Result<()> {
    let at = events
        .iter()
        .enumerate()
        .filter(|(_, e)| matches!(e, Event::Send(_)))
        .nth(inj.send)
        .map(|(i, _)| i)
        .ok_or_else(|| IoError::transcript(0, format!("injection: no send {}", inj.send)))?;
    let end = events[at + 1..]
        .iter()
        .position(|e| matches!(e, Event::Send(_)))
        .map_or(events.len(), |n| at + 1 + n);
    let answer: Vec<usize> = (at + 1..end)
        .filter(|i| matches!(events[*i], Event::Recv { .. }))
        .collect();
    let total: usize = answer
        .iter()
        .map(|i| match &events[*i] {
            Event::Recv { bytes, .. } => bytes.len(),
            _ => 0,
        })
        .sum();
    let first_at = answer.first().map(|i| match &events[*i] {
        Event::Recv { at, .. } => *at,
        _ => 0,
    });
    let mut keep = vec![true; events.len()];
    match &inj.kind {
        InjectionKind::Drop => answer.iter().for_each(|i| keep[*i] = false),
        InjectionKind::Disconnect => {
            answer.iter().for_each(|i| keep[*i] = false);
            events.insert(at + 1, Event::Disconnect);
            keep.insert(at + 1, true);
        }
        InjectionKind::Replace(new) => {
            let first = *answer
                .first()
                .ok_or_else(|| IoError::transcript(at, "injection: the send has no answer"))?;
            answer.iter().for_each(|i| keep[*i] = false);
            keep[first] = true;
            events[first] = Event::Recv {
                at: first_at.unwrap_or_default(),
                bytes: new.clone(),
            };
        }
        InjectionKind::Truncate(n) => {
            let mut left = *n;
            for i in &answer {
                if let Event::Recv { bytes, .. } = &mut events[*i] {
                    bytes.truncate(left);
                    left -= bytes.len();
                    keep[*i] = !bytes.is_empty();
                }
            }
        }
        InjectionKind::Xor { offset, mask } => {
            if *offset >= total {
                return Err(IoError::transcript(
                    at,
                    format!("injection: offset {offset} is outside the answer of {total} bytes"),
                ));
            }
            let mut skip = *offset;
            for i in &answer {
                if let Event::Recv { bytes, .. } = &mut events[*i] {
                    if skip < bytes.len() {
                        bytes[skip] ^= mask;
                        break;
                    }
                    skip -= bytes.len();
                }
            }
        }
    }
    let mut keep = keep.into_iter();
    events.retain(|_| keep.next().unwrap_or(true));
    Ok(())
}

/// What a wait found.
enum Due {
    Packet(Vec<u8>),
    Timeout,
    Disconnected,
}

/// The script, the clock and the records both fakes share.
struct Script {
    events: Vec<Event>,
    pos: usize,
    sends: usize,
    now: Millis,
    disconnected: bool,
    /// Sends handed to the link after it disconnected: refused, not recorded in `sent`.
    refused_sends: usize,
    applied: Vec<Control>,
    sent: Vec<SentFrame>,
    read_timeout: Option<Millis>,
}

impl Script {
    fn new(events: Vec<Event>) -> Script {
        Script {
            events,
            pos: 0,
            sends: 0,
            now: 0,
            disconnected: false,
            refused_sends: 0,
            applied: Vec::new(),
            sent: Vec::new(),
            read_timeout: None,
        }
    }

    fn inject(&mut self, inj: &Injection) -> Result<()> {
        if self.pos != 0 {
            return Err(IoError::transcript(
                self.pos,
                "injection: the run has started",
            ));
        }
        inject(&mut self.events, inj)
    }

    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        if self.disconnected {
            self.refused_sends += 1;
            return Err(IoError::Disconnected);
        }
        while matches!(
            self.events.get(self.pos),
            Some(Event::Tick(_) | Event::Control(_))
        ) {
            self.pos += 1;
        }
        let expected = match self.events.get(self.pos) {
            Some(Event::Disconnect) => {
                self.disconnected = true;
                self.refused_sends += 1;
                return Err(IoError::Disconnected);
            }
            Some(Event::Send(b)) => Some(b.as_slice()),
            _ => None,
        };
        if expected != Some(frame.bytes()) {
            // the secret ranges of an unlock frame show as placeholder bytes in both frames (ADR 0040)
            let hide = |b: &[u8]| {
                let mut b = b.to_vec();
                for r in frame.secret_ranges() {
                    if let Some(s) = b.get_mut(r.clone()) {
                        s.fill(crate::transcript::PLACEHOLDER);
                    }
                }
                hex::encode(&b)
            };
            return Err(IoError::UnexpectedFrame {
                index: self.sends,
                expected: expected.map(hide).unwrap_or_default(),
                got: hide(frame.bytes()),
            });
        }
        self.pos += 1;
        self.sends += 1;
        self.sent.push(SentFrame {
            path: frame.path(),
            entry: frame.entry().to_string(),
            bytes: frame.into_send(),
        });
        Ok(())
    }

    /// The next answer that is due by `deadline`, or the end of the wait. Moves the clock.
    fn due(&mut self, deadline: Millis) -> Due {
        if self.disconnected {
            return Due::Disconnected;
        }
        loop {
            match self.events.get(self.pos) {
                Some(Event::Control(_)) => self.pos += 1,
                Some(Event::Disconnect) => {
                    self.disconnected = true;
                    return Due::Disconnected;
                }
                Some(Event::Recv { at, bytes }) if *at <= deadline => {
                    let (at, bytes) = (*at, bytes.clone());
                    self.pos += 1;
                    self.now = self.now.max(at);
                    return Due::Packet(bytes);
                }
                Some(Event::Tick(t)) if *t <= deadline => {
                    self.pos += 1;
                    self.now = self.now.max(deadline);
                    return Due::Timeout;
                }
                _ => {
                    self.now = self.now.max(deadline);
                    return Due::Timeout;
                }
            }
        }
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        if self.disconnected {
            return Err(IoError::Disconnected);
        }
        if matches!(self.events.get(self.pos), Some(Event::Control(c)) if *c == control) {
            self.pos += 1;
        }
        if let Control::Timeout(ms) = &control {
            self.read_timeout = Some(*ms);
        }
        self.applied.push(control);
        Ok(())
    }

    fn unconsumed_sends(&self) -> usize {
        self.events[self.pos..]
            .iter()
            .filter(|e| matches!(e, Event::Send(_)))
            .count()
    }
}

macro_rules! inspect {
    () => {
        /// The virtual clock, in milliseconds.
        pub fn now(&self) -> Millis {
            self.script.now
        }

        /// The frames received so far, with the gate's verdict.
        pub fn sent(&self) -> &[SentFrame] {
            &self.script.sent
        }

        /// The controls applied so far, in order.
        pub fn applied(&self) -> &[Control] {
            &self.script.applied
        }

        /// The read timeout last set with `Control::Timeout`.
        pub fn read_timeout(&self) -> Option<Millis> {
            self.script.read_timeout
        }

        /// How many `send` events of the script have not been consumed yet.
        pub fn unconsumed_sends(&self) -> usize {
            self.script.unconsumed_sends()
        }

        /// How many frames were handed to the link after it disconnected. The link refused each one; none is in
        /// [`sent`](Self::sent).
        pub fn refused_sends(&self) -> usize {
            self.script.refused_sends
        }

        /// True after a disconnect.
        pub fn is_disconnected(&self) -> bool {
            self.script.disconnected
        }

        /// Change the answer of one send (an injected error). Only before the run starts.
        pub fn with_injection(mut self, injection: Injection) -> Result<Self> {
            self.script.inject(&injection)?;
            Ok(self)
        }
    };
}

/// A fake serial line.
pub struct StreamFake {
    script: Script,
    delivery: Delivery,
    pending: Option<Vec<u8>>,
}

impl StreamFake {
    pub(crate) fn from_events(events: Vec<Event>) -> StreamFake {
        StreamFake {
            script: Script::new(events),
            delivery: Delivery::AsRecorded,
            pending: None,
        }
    }

    /// Choose how received events are handed out.
    pub fn with_delivery(mut self, delivery: Delivery) -> StreamFake {
        self.delivery = delivery;
        self
    }

    inspect!();

    fn chunk(&mut self, mut bytes: Vec<u8>) -> Vec<u8> {
        let n = match self.delivery {
            Delivery::AsRecorded => bytes.len(),
            Delivery::ByByte => 1,
            Delivery::Chunks(n) => n.max(1),
        };
        if bytes.len() > n {
            self.pending = Some(bytes.split_off(n));
        }
        bytes
    }
}

impl StreamTransport for StreamFake {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.script.send(frame)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        if let Some(rest) = self.pending.take() {
            return Ok(self.chunk(rest));
        }
        match self.script.due(deadline) {
            Due::Packet(bytes) => Ok(self.chunk(bytes)),
            Due::Timeout => Err(IoError::Timeout),
            Due::Disconnected => Err(IoError::Disconnected),
        }
    }

    fn now(&self) -> Millis {
        self.script.now
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        if control == Control::Reset {
            return Err(IoError::Unsupported("reset on a stream transport".into()));
        }
        if control == Control::Purge {
            self.pending = None;
        }
        self.script.apply(control)
    }
}

/// A fake packet endpoint.
pub struct PacketFake {
    script: Script,
}

impl PacketFake {
    pub(crate) fn from_events(events: Vec<Event>) -> PacketFake {
        PacketFake {
            script: Script::new(events),
        }
    }

    inspect!();
}

impl PacketTransport for PacketFake {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.script.send(frame)
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        let deadline = self.script.now.saturating_add(timeout);
        match self.script.due(deadline) {
            Due::Packet(mut bytes) => {
                bytes.truncate(max_len);
                Ok(bytes)
            }
            Due::Timeout => Err(IoError::Timeout),
            Due::Disconnected => Err(IoError::Disconnected),
        }
    }

    fn now(&self) -> Millis {
        self.script.now
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.script.apply(control)
    }

    fn reset(&mut self) -> Result<()> {
        self.script.apply(Control::Reset)
    }
}

/// A stream fake shared between an opener and the driver that uses it, so the fake can be inspected after the run.
pub struct SharedFake(Rc<RefCell<StreamFake>>);

impl StreamTransport for SharedFake {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.0.borrow_mut().send(frame)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        self.0.borrow_mut().recv(deadline)
    }

    fn now(&self) -> Millis {
        self.0.borrow().now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.0.borrow_mut().apply(control)
    }
}

/// An [`Opener`] over scripted sessions: each open attempt takes the next transcript. A transcript whose first event
/// is a `disconnect`, or no transcript left, is a failed attempt (`Disconnected`).
pub struct FakeOpener {
    queue: VecDeque<Transcript>,
    delivery: Delivery,
    attempts: usize,
    links: Vec<Rc<RefCell<StreamFake>>>,
}

impl FakeOpener {
    /// An opener over the transcripts, in order.
    pub fn new(transcripts: Vec<Transcript>) -> FakeOpener {
        FakeOpener {
            queue: transcripts.into(),
            delivery: Delivery::AsRecorded,
            attempts: 0,
            links: Vec::new(),
        }
    }

    /// Choose how the fakes hand out received events.
    pub fn with_delivery(mut self, delivery: Delivery) -> FakeOpener {
        self.delivery = delivery;
        self
    }

    /// The open attempts so far, failed ones included.
    pub fn attempts(&self) -> usize {
        self.attempts
    }

    /// The fakes handed out so far, in order.
    pub fn links(&self) -> &[Rc<RefCell<StreamFake>>] {
        &self.links
    }
}

impl Opener for FakeOpener {
    fn open(&mut self) -> Result<Box<dyn StreamTransport>> {
        self.attempts += 1;
        let t = self
            .queue
            .pop_front()
            .filter(|t| t.events.first() != Some(&Event::Disconnect))
            .ok_or(IoError::Disconnected)?;
        let fake = Rc::new(RefCell::new(t.stream_fake().with_delivery(self.delivery)));
        self.links.push(Rc::clone(&fake));
        Ok(Box::new(SharedFake(fake)))
    }
}

/// A packet fake shared between an opener and the driver that uses it, so the fake can be inspected after the run.
pub struct SharedPacketFake(Rc<RefCell<PacketFake>>);

impl PacketTransport for SharedPacketFake {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.0.borrow_mut().send(frame)
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        self.0.borrow_mut().recv(timeout, max_len)
    }

    fn now(&self) -> Millis {
        self.0.borrow().now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.0.borrow_mut().apply(control)
    }

    fn reset(&mut self) -> Result<()> {
        self.0.borrow_mut().reset()
    }
}

/// A [`PacketOpener`] over scripted sessions, the packet counterpart of [`FakeOpener`]: each open attempt takes the
/// next transcript. A transcript whose first event is a `disconnect`, or no transcript left, is a failed attempt
/// (`Disconnected`).
pub struct FakePacketOpener {
    queue: VecDeque<Transcript>,
    attempts: usize,
    links: Vec<Rc<RefCell<PacketFake>>>,
}

impl FakePacketOpener {
    /// An opener over the transcripts, in order.
    pub fn new(transcripts: Vec<Transcript>) -> FakePacketOpener {
        FakePacketOpener {
            queue: transcripts.into(),
            attempts: 0,
            links: Vec::new(),
        }
    }

    /// The open attempts so far, failed ones included.
    pub fn attempts(&self) -> usize {
        self.attempts
    }

    /// The fakes handed out so far, in order.
    pub fn links(&self) -> &[Rc<RefCell<PacketFake>>] {
        &self.links
    }
}

impl PacketOpener for FakePacketOpener {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>> {
        self.attempts += 1;
        let t = self
            .queue
            .pop_front()
            .filter(|t| t.events.first() != Some(&Event::Disconnect))
            .ok_or(IoError::Disconnected)?;
        let fake = Rc::new(RefCell::new(t.packet_fake()));
        self.links.push(Rc::clone(&fake));
        Ok(Box::new(SharedPacketFake(fake)))
    }
}
