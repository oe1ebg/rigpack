//! [`GattTransport`]: a GATT link as a packet transport (SPEC R10, ADR 0037).
//!
//! One written characteristic value, and one notification or indication, is one packet.
//!
//! * At open the transport checks that the backend offers the pack's declared service and both characteristics with the
//!   declared write and reply kinds, and that the negotiated MTU is at least the declared minimum. A refusal comes
//!   before any write and names what is missing or gives both MTU numbers.
//! * A send writes the gated frame as consecutive slices of at most the negotiated MTU minus 3 bytes, in order. Nothing
//!   is added or removed, so the slices joined are the frame. The pack's framer puts incoming messages back together;
//!   events never interleave inside one message.
//! * A receive returns one notification or indication per call. A purge discards the queued values. A timeout control
//!   is kept; a line, modem or reset control is refused as unsupported and the error names it.
//!
//! A product or a shell hands a run its links through a [`GattOpener`]. Each backend it hands out is wrapped in a
//! [`GattTransport`] for the pack's declared `ble` settings, and a receive takes at most [`GATT_MAX_RECEIVE`] bytes.
//!
//! No public item sends raw bytes. The backend's write takes only a [`GattValue`], which only the transport builds, from
//! a [`GatedFrame`] it received:
//!
//! ```compile_fail
//! use rigpack_io::{GattFake, GattTransport, PacketTransport};
//! fn raw(t: &mut GattTransport<GattFake>) {
//!     let _ = t.send(vec![0x01u8]);
//! }
//! ```
//!
//! ```compile_fail,E0451
//! use rigpack_io::GattValue;
//! fn forge() -> GattValue {
//!     GattValue { bytes: vec![1] }
//! }
//! ```
//!
//! ```compile_fail
//! use rigpack_io::GattBackend;
//! fn raw(b: &mut impl GattBackend) {
//!     let _ = b.write(vec![0x01u8]);
//! }
//! ```
//!
//! ```compile_fail
//! use rigpack_io::GattBackend;
//! fn raw(b: &mut impl GattBackend) {
//!     let _ = b.write(&[0x01u8][..]);
//! }
//! ```

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rigpack_proto::{BleReplyKind, BleSettings, BleWriteKind, GatePath, GatedFrame, Millis};

use crate::error::{IoError, Result};
use crate::hex;
use crate::transcript::{Event, Kind, Transcript};
use crate::transport::{Control, PacketOpener, PacketTransport};
use crate::SentFrame;

/// What a characteristic can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GattProperty {
    /// Write, confirmed by the peer.
    WriteWithResponse,
    /// Write, not confirmed.
    WriteWithoutResponse,
    /// Notifications.
    Notify,
    /// Indications.
    Indicate,
}

/// A characteristic a backend offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GattCharacteristic {
    /// The UUID text.
    pub uuid: String,
    /// What it can do.
    pub properties: Vec<GattProperty>,
}

/// A service a backend offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GattService {
    /// The UUID text.
    pub uuid: String,
    /// Its characteristics.
    pub characteristics: Vec<GattCharacteristic>,
}

/// The layout that exactly offers what `ble` declares: a test peer's default.
pub fn declared_layout(ble: &BleSettings) -> Vec<GattService> {
    let write = match ble.write_kind {
        BleWriteKind::WithResponse => GattProperty::WriteWithResponse,
        BleWriteKind::WithoutResponse => GattProperty::WriteWithoutResponse,
    };
    let reply = match ble.reply_kind {
        BleReplyKind::Notify => GattProperty::Notify,
        BleReplyKind::Indicate => GattProperty::Indicate,
    };
    vec![GattService {
        uuid: ble.service.clone(),
        characteristics: vec![
            GattCharacteristic {
                uuid: ble.write_characteristic.clone(),
                properties: vec![write],
            },
            GattCharacteristic {
                uuid: ble.reply_characteristic.clone(),
                properties: vec![reply],
            },
        ],
    }]
}

/// One value to write to a characteristic: a slice of a frame that the gate admitted. It has no public constructor;
/// only [`GattTransport`] builds one, from the [`GatedFrame`] it received.
#[derive(Clone, PartialEq, Eq)]
pub struct GattValue {
    bytes: Vec<u8>,
    characteristic: String,
    kind: BleWriteKind,
    path: GatePath,
    entry: String,
    /// The parts of `bytes` that hold the unlock secret, relative to this slice.
    secret: Vec<std::ops::Range<usize>>,
}

impl std::fmt::Debug for GattValue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GattValue")
            .field("bytes", &hex::encode(&self.masked()))
            .field("characteristic", &self.characteristic)
            .field("kind", &self.kind)
            .field("path", &self.path)
            .field("entry", &self.entry)
            .finish()
    }
}

impl GattValue {
    /// The bytes of the slice with the secret parts replaced by the placeholder byte. Safe to show in an error or a log.
    pub fn masked(&self) -> Vec<u8> {
        let mut b = self.bytes.clone();
        for r in &self.secret {
            if let Some(s) = b.get_mut(r.clone()) {
                s.fill(crate::transcript::PLACEHOLDER);
            }
        }
        b
    }

    /// The bytes of the slice.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The UUID of the characteristic to write.
    pub fn characteristic(&self) -> &str {
        &self.characteristic
    }

    /// How to write it.
    pub fn kind(&self) -> BleWriteKind {
        self.kind
    }

    /// The path the gate admitted the frame on.
    pub fn path(&self) -> GatePath {
        self.path
    }

    /// The entry that admitted the frame.
    pub fn entry(&self) -> &str {
        &self.entry
    }
}

/// What a GATT transport needs from a Bluetooth stack. Time is in milliseconds on the backend's own clock.
pub trait GattBackend {
    /// The services the connected peer offers.
    fn services(&self) -> Vec<GattService>;
    /// The negotiated MTU.
    fn mtu(&self) -> u16;
    /// Write one value. Takes only a [`GattValue`] that the transport built from a gated frame.
    fn write(&mut self, value: GattValue) -> Result<()>;
    /// The next notification or indication value, waiting at most `timeout` milliseconds. Fails with `Timeout` when
    /// none arrives and with `Disconnected` when the link is gone.
    fn recv(&mut self, timeout: Millis) -> Result<Vec<u8>>;
    /// The backend's clock now.
    fn now(&self) -> Millis;
    /// Discard the values that were received and not handed on.
    fn purge(&mut self) -> Result<()>;
}

impl<B: GattBackend + ?Sized> GattBackend for Box<B> {
    fn services(&self) -> Vec<GattService> {
        (**self).services()
    }
    fn mtu(&self) -> u16 {
        (**self).mtu()
    }
    fn write(&mut self, value: GattValue) -> Result<()> {
        (**self).write(value)
    }
    fn recv(&mut self, timeout: Millis) -> Result<Vec<u8>> {
        (**self).recv(timeout)
    }
    fn now(&self) -> Millis {
        (**self).now()
    }
    fn purge(&mut self) -> Result<()> {
        (**self).purge()
    }
}

/// The most bytes one receive of a GATT session takes: a fixed value of the kit. It does not depend on a pack's USB
/// settings.
pub const GATT_MAX_RECEIVE: usize = 514;

/// Opens a Bluetooth link: the first time, and again after the radio went away. A product or a shell supplies it. It
/// hands out the connected backend only; it never sees or chooses the pack's `ble` settings.
pub trait GattOpener {
    /// Connect to the radio. An error is a failed attempt.
    fn open(&mut self) -> Result<Box<dyn GattBackend>>;
}

/// A [`GattOpener`] as a [`PacketOpener`]: each backend behind a [`GattTransport`] for the pack's `ble` settings.
#[cfg_attr(not(test), allow(dead_code))] // built by the GATT entries of the driver
pub(crate) struct GattPacketOpener<'a> {
    opener: &'a mut dyn GattOpener,
    ble: BleSettings,
}

#[cfg_attr(not(test), allow(dead_code))]
impl<'a> GattPacketOpener<'a> {
    /// `ble` is the pack's declared object, never a value of a caller.
    pub(crate) fn new(opener: &'a mut dyn GattOpener, ble: BleSettings) -> GattPacketOpener<'a> {
        GattPacketOpener { opener, ble }
    }
}

impl PacketOpener for GattPacketOpener<'_> {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>> {
        let backend = self.opener.open()?;
        Ok(Box::new(GattTransport::open(backend, &self.ble)?))
    }
}

fn has(services: &[GattService], service: &str, ch: &str, want: GattProperty) -> Option<bool> {
    let s = services
        .iter()
        .find(|s| s.uuid.eq_ignore_ascii_case(service))?;
    let c = s
        .characteristics
        .iter()
        .find(|c| c.uuid.eq_ignore_ascii_case(ch))?;
    Some(c.properties.contains(&want))
}

/// A GATT link as a [`PacketTransport`] over a [`GattBackend`].
pub struct GattTransport<B: GattBackend> {
    backend: B,
    ble: BleSettings,
    slice: usize,
    read_timeout: Option<Millis>,
}

impl<B: GattBackend> GattTransport<B> {
    /// Open the link over `backend` for the pack's `ble` settings. Refuses, before any write, a backend that lacks the
    /// declared service or a characteristic, offers another kind, or negotiated an MTU below the declared minimum.
    pub fn open(backend: B, ble: &BleSettings) -> Result<GattTransport<B>> {
        let services = backend.services();
        let refuse = |what: String| Err(IoError::Unsupported(format!("gatt-layout: {what}")));
        if !services
            .iter()
            .any(|s| s.uuid.eq_ignore_ascii_case(&ble.service))
        {
            return refuse(format!("the service {} is not offered", ble.service));
        }
        let write = match ble.write_kind {
            BleWriteKind::WithResponse => GattProperty::WriteWithResponse,
            BleWriteKind::WithoutResponse => GattProperty::WriteWithoutResponse,
        };
        let reply = match ble.reply_kind {
            BleReplyKind::Notify => GattProperty::Notify,
            BleReplyKind::Indicate => GattProperty::Indicate,
        };
        for (uuid, want) in [
            (&ble.write_characteristic, write),
            (&ble.reply_characteristic, reply),
        ] {
            match has(&services, &ble.service, uuid, want) {
                None => return refuse(format!("the characteristic {uuid} is not offered")),
                Some(false) => {
                    return refuse(format!("the characteristic {uuid} does not offer {want:?}"))
                }
                Some(true) => {}
            }
        }
        let mtu = backend.mtu();
        if mtu < ble.min_mtu {
            return Err(IoError::Unsupported(format!(
                "gatt-mtu: the negotiated MTU {mtu} is below the declared minimum {}",
                ble.min_mtu
            )));
        }
        Ok(GattTransport {
            backend,
            ble: ble.clone(),
            slice: usize::from(mtu) - 3,
            read_timeout: None,
        })
    }

    /// The largest value a send writes: the negotiated MTU minus 3.
    pub fn slice_len(&self) -> usize {
        self.slice
    }

    /// The read timeout last set with `Control::Timeout`.
    pub fn read_timeout(&self) -> Option<Millis> {
        self.read_timeout
    }

    /// The backend.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// The backend, handed back.
    pub fn into_inner(self) -> B {
        self.backend
    }
}

impl<B: GattBackend> PacketTransport for GattTransport<B> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        for (i, part) in frame.bytes().chunks(self.slice).enumerate() {
            let from = i * self.slice;
            let to = from + part.len();
            let secret = frame
                .secret_ranges()
                .iter()
                .filter(|r| r.start < to && r.end > from)
                .map(|r| r.start.max(from) - from..r.end.min(to) - from)
                .collect();
            self.backend.write(GattValue {
                bytes: part.to_vec(),
                characteristic: self.ble.write_characteristic.clone(),
                kind: self.ble.write_kind,
                path: frame.path(),
                entry: frame.entry().to_string(),
                secret,
            })?;
        }
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        let mut value = self.backend.recv(timeout)?;
        value.truncate(max_len);
        Ok(value)
    }

    fn now(&self) -> Millis {
        self.backend.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        match control {
            Control::Timeout(ms) => {
                self.read_timeout = Some(ms);
                Ok(())
            }
            Control::Purge => self.backend.purge(),
            other => Err(IoError::Unsupported(format!(
                "{} control on a GATT link",
                other.name()
            ))),
        }
    }

    fn reset(&mut self) -> Result<()> {
        Err(IoError::Unsupported(format!(
            "{} control on a GATT link",
            Control::Reset.name()
        )))
    }
}

/// A fake GATT peer for tests, scripted by a packet-kind transcript: each `send` event is one written value, each
/// `recv` event one notification at its time. It runs on a virtual clock that moves only inside the fake, and it offers
/// the layout and the MTU it is configured with.
pub struct GattFake {
    events: Vec<Event>,
    pos: usize,
    sends: usize,
    now: Millis,
    disconnected: bool,
    written: Vec<SentFrame>,
    services: Vec<GattService>,
    mtu: u16,
}

impl GattFake {
    /// A peer that plays `transcript`, offers `services` and negotiated `mtu`.
    pub fn new(transcript: &Transcript, services: Vec<GattService>, mtu: u16) -> Result<GattFake> {
        if transcript.kind != Kind::Packet {
            return Err(IoError::transcript(
                0,
                "a GATT fake needs a packet transcript",
            ));
        }
        Ok(GattFake {
            events: transcript.restored_fixed().events,
            pos: 0,
            sends: 0,
            now: 0,
            disconnected: false,
            written: Vec::new(),
            services,
            mtu,
        })
    }

    /// A peer that offers exactly what `ble` declares, at `mtu`.
    pub fn for_settings(transcript: &Transcript, ble: &BleSettings, mtu: u16) -> Result<GattFake> {
        GattFake::new(transcript, declared_layout(ble), mtu)
    }

    /// The values written so far, with the gate's verdict of their frame.
    pub fn written(&self) -> &[SentFrame] {
        &self.written
    }

    /// How many `send` events of the script have not been consumed yet.
    pub fn unconsumed_sends(&self) -> usize {
        self.events[self.pos..]
            .iter()
            .filter(|e| matches!(e, Event::Send(_)))
            .count()
    }

    /// True after a disconnect.
    pub fn is_disconnected(&self) -> bool {
        self.disconnected
    }
}

impl GattBackend for GattFake {
    fn services(&self) -> Vec<GattService> {
        self.services.clone()
    }

    fn mtu(&self) -> u16 {
        self.mtu
    }

    fn write(&mut self, value: GattValue) -> Result<()> {
        if self.disconnected {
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
                return Err(IoError::Disconnected);
            }
            Some(Event::Send(b)) => Some(b.as_slice()),
            _ => None,
        };
        if expected != Some(value.bytes()) {
            return Err(IoError::UnexpectedFrame {
                index: self.pos,
                expected: expected
                    .map(|e| {
                        // the secret parts show as placeholder bytes in both (ADR 0040)
                        let mut e = e.to_vec();
                        for r in &value.secret {
                            if let Some(s) = e.get_mut(r.clone()) {
                                s.fill(crate::transcript::PLACEHOLDER);
                            }
                        }
                        hex::encode(&e)
                    })
                    .unwrap_or_default(),
                got: hex::encode(&value.masked()),
            });
        }
        self.pos += 1;
        self.sends += 1;
        self.written.push(SentFrame {
            bytes: value.bytes,
            path: value.path,
            entry: value.entry,
        });
        Ok(())
    }

    fn recv(&mut self, timeout: Millis) -> Result<Vec<u8>> {
        if self.disconnected {
            return Err(IoError::Disconnected);
        }
        let deadline = self.now.saturating_add(timeout);
        loop {
            match self.events.get(self.pos) {
                Some(Event::Control(_)) => self.pos += 1,
                Some(Event::Disconnect) => {
                    self.disconnected = true;
                    return Err(IoError::Disconnected);
                }
                Some(Event::Recv { at, bytes }) if *at <= deadline => {
                    let (at, bytes) = (*at, bytes.clone());
                    self.pos += 1;
                    self.now = self.now.max(at);
                    return Ok(bytes);
                }
                Some(Event::Tick(t)) if *t <= deadline => {
                    self.pos += 1;
                    self.now = self.now.max(deadline);
                    return Err(IoError::Timeout);
                }
                _ => {
                    self.now = self.now.max(deadline);
                    return Err(IoError::Timeout);
                }
            }
        }
    }

    fn now(&self) -> Millis {
        self.now
    }

    fn purge(&mut self) -> Result<()> {
        if self.disconnected {
            return Err(IoError::Disconnected);
        }
        loop {
            match self.events.get(self.pos) {
                Some(Event::Control(_)) => self.pos += 1,
                Some(Event::Recv { at, .. }) if *at <= self.now => self.pos += 1,
                _ => break,
            }
        }
        Ok(())
    }
}

/// A packet opener over the fake GATT peer, for tests: each open is the next transcript on a new peer that offers what
/// `ble` declares, behind a [`GattTransport`]. An open past the last transcript fails.
pub struct GattFakeOpener {
    scripts: std::collections::VecDeque<Transcript>,
    ble: BleSettings,
    mtu: u16,
}

impl GattFakeOpener {
    /// An opener that plays `scripts` in order at the negotiated `mtu`.
    pub fn new(scripts: Vec<Transcript>, ble: &BleSettings, mtu: u16) -> GattFakeOpener {
        GattFakeOpener {
            scripts: scripts.into(),
            ble: ble.clone(),
            mtu,
        }
    }
}

impl PacketOpener for GattFakeOpener {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>> {
        let script = self
            .scripts
            .pop_front()
            .ok_or_else(|| IoError::Unsupported("no further GATT transcript".to_string()))?;
        let peer = GattFake::for_settings(&script, &self.ble, self.mtu)?;
        Ok(Box::new(GattTransport::open(peer, &self.ble)?))
    }
}

/// A [`GattFake`] shared between an opener and the run that uses it, so the peer can be inspected afterwards.
struct SharedGattFake(Rc<RefCell<GattFake>>);

impl GattBackend for SharedGattFake {
    fn services(&self) -> Vec<GattService> {
        self.0.borrow().services()
    }
    fn mtu(&self) -> u16 {
        self.0.borrow().mtu()
    }
    fn write(&mut self, value: GattValue) -> Result<()> {
        self.0.borrow_mut().write(value)
    }
    fn recv(&mut self, timeout: Millis) -> Result<Vec<u8>> {
        self.0.borrow_mut().recv(timeout)
    }
    fn now(&self) -> Millis {
        self.0.borrow().now()
    }
    fn purge(&mut self) -> Result<()> {
        self.0.borrow_mut().purge()
    }
}

/// A [`GattOpener`] over scripted fake peers, for tests: each open attempt takes the next transcript. A transcript
/// whose first event is a `disconnect`, or no transcript left, is a failed attempt (`Disconnected`).
pub struct GattPeerOpener {
    queue: VecDeque<Transcript>,
    services: Vec<GattService>,
    mtu: u16,
    attempts: usize,
    links: Vec<Rc<RefCell<GattFake>>>,
}

impl GattPeerOpener {
    /// Peers that offer `services` at the negotiated `mtu` and play `transcripts` in order.
    pub fn new(transcripts: Vec<Transcript>, services: Vec<GattService>, mtu: u16) -> Self {
        GattPeerOpener {
            queue: transcripts.into(),
            services,
            mtu,
            attempts: 0,
            links: Vec::new(),
        }
    }

    /// The open attempts so far, failed ones included.
    pub fn attempts(&self) -> usize {
        self.attempts
    }

    /// The peers handed out so far, in order.
    pub fn links(&self) -> &[Rc<RefCell<GattFake>>] {
        &self.links
    }
}

impl GattOpener for GattPeerOpener {
    fn open(&mut self) -> Result<Box<dyn GattBackend>> {
        self.attempts += 1;
        let t = self
            .queue
            .pop_front()
            .filter(|t| t.events.first() != Some(&Event::Disconnect))
            .ok_or(IoError::Disconnected)?;
        let peer = Rc::new(RefCell::new(GattFake::new(
            &t,
            self.services.clone(),
            self.mtu,
        )?));
        self.links.push(Rc::clone(&peer));
        Ok(Box::new(SharedGattFake(peer)))
    }
}
