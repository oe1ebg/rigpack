//! The two transport traits (ADR 0013) and the typed [`Control`].
//!
//! Every send takes a [`GatedFrame`] by value: a frame that the gate created (SPEC R9, ADR 0012). No item of this
//! crate sends raw bytes, takes control-transfer request, value, index or data bytes, or exposes the port inside a
//! wrapper.
//!
//! A transport behind a bridge maps a typed [`Control`] to inert [`VendorRequest`]s
//! ([`StreamTransport::vendor_requests`]); the one session loop gates them, and the transport performs only the
//! [`GatedVendorRequest`]s the gate created ([`StreamTransport::vendor`], ADR 0015). A transport without a bridge
//! maps no control to vendor requests and performs none.
//!
//! ```compile_fail
//! use rigpack_io::StreamTransport;
//! fn raw(t: &mut impl StreamTransport) {
//!     let _ = t.send(vec![0x01u8]);
//! }
//! ```
//!
//! ```compile_fail
//! use rigpack_io::PacketTransport;
//! fn raw(t: &mut impl PacketTransport) {
//!     let _ = t.send(&[0x01u8][..]);
//! }
//! ```
//!
//! A vendor control request goes only as a gated value; an inert request is refused by the compiler:
//!
//! ```compile_fail,E0308
//! use rigpack_io::StreamTransport;
//! use rigpack_proto::VendorRequest;
//! fn raw(t: &mut impl StreamTransport) {
//!     let _ = t.vendor(VendorRequest::out(0x31, 192, 0, vec![]));
//! }
//! ```
//!
//! ```compile_fail,E0308
//! use rigpack_io::PacketTransport;
//! use rigpack_proto::VendorRequest;
//! fn raw(t: &mut impl PacketTransport) {
//!     let _ = t.vendor(VendorRequest::read(0x34, 0, 0, 2));
//! }
//! ```
//!
//! and nothing takes the raw fields of a control transfer:
//!
//! ```compile_fail,E0061
//! use rigpack_io::PacketTransport;
//! fn raw(t: &mut impl PacketTransport) {
//!     let _ = t.vendor(0x40, 0x31, 192, 0, &[]);
//! }
//! ```
//!
//! A frame cannot be built by hand:
//!
//! ```compile_fail,E0451
//! use rigpack_proto::gate::{GatePath, GatedFrame};
//! let forged = GatedFrame { bytes: vec![1], path: GatePath::Read, entry: "any".to_string() };
//! ```
//!
//! A frame the gate admitted goes to a fake:
//!
//! ```
//! use rigpack_io::{StreamTransport, Transcript};
//! use rigpack_pack_toyclone::gate::TcGate;
//! use rigpack_proto::{Gate, GatePath, Session};
//!
//! let gate = Gate::<TcGate>::new(GatePath::Read, &Session::default()).unwrap();
//! let frame = gate.check(b"TC?\r\n").unwrap();
//! let script = r#"{"schema_version": "1.0.0", "events": [{"send": "54433f0d0a"}]}"#;
//! let mut fake = Transcript::from_json_str(script).unwrap().stream_fake();
//! fake.send(frame).unwrap();
//! assert_eq!(fake.unconsumed_sends(), 0);
//! ```

use rigpack_proto::{GatedFrame, GatedVendorRequest, Millis, TransportSettings, VendorRequest};

use crate::error::{IoError, Result};

/// The default of [`StreamTransport::vendor`] and [`PacketTransport::vendor`]: a transport without a bridge performs
/// no vendor request.
fn no_vendor(request: GatedVendorRequest) -> Result<Vec<u8>> {
    Err(IoError::Unsupported(format!(
        "vendor request {} ({}) on a transport without a bridge",
        request.request(),
        request.entry()
    )))
}

/// A typed setting of a transport. There is no raw control transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    /// Line rate, data bits, parity and stop bits (from `Action::Configure`; `inter_frame_ms` is for the session
    /// loop, not the transport).
    Line(TransportSettings),
    /// The modem lines DTR and RTS.
    ModemLines {
        /// Data terminal ready.
        dtr: bool,
        /// Request to send.
        rts: bool,
    },
    /// The read timeout in milliseconds.
    Timeout(Millis),
    /// Reset the device (packet transports only).
    Reset,
    /// Discard the received input. Nothing is sent. The session core receives and keeps the pending bytes first
    /// (a drain), so nothing is discarded unseen.
    Purge,
}

impl Control {
    /// The name of the control, for messages.
    pub fn name(&self) -> &'static str {
        match self {
            Control::Line(_) => "line",
            Control::ModemLines { .. } => "modem",
            Control::Timeout(_) => "timeout",
            Control::Reset => "reset",
            Control::Purge => "purge",
        }
    }
}

/// A byte-stream transport (a serial line). Time is in milliseconds on the transport's own clock.
pub trait StreamTransport {
    /// Send one gated frame.
    fn send(&mut self, frame: GatedFrame) -> Result<()>;
    /// Receive whatever bytes arrive until `deadline` on the transport's clock. The bytes can be a part of a
    /// frame. Fails with `Timeout` when nothing arrives by the deadline, and with `Disconnected` when the line is gone.
    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>>;
    /// The transport's clock now.
    fn now(&self) -> Millis;
    /// Apply a typed setting.
    fn apply(&mut self, control: Control) -> Result<()>;
    /// The inert vendor requests that carry out `control` on a bridge, in order; empty when the transport applies it
    /// with [`StreamTransport::apply`] (the default). The session loop gates them before it performs any of them.
    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        let _ = control;
        Ok(Vec::new())
    }
    /// Perform one vendor request that the gate admitted: the IN data (at most its length), empty for OUT. The
    /// default refuses it (no bridge).
    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        no_vendor(request)
    }
}

/// A packet transport (a bulk endpoint). One receive returns one packet.
pub trait PacketTransport {
    /// Send one gated frame as one packet.
    fn send(&mut self, frame: GatedFrame) -> Result<()>;
    /// Receive one packet, waiting at most `timeout` milliseconds, into a buffer of `max_len` bytes: a longer
    /// packet is truncated. A zero-length packet is a packet, not an error. Fails with `Timeout` when none arrives.
    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>>;
    /// The transport's clock now (for captures and recordings).
    fn now(&self) -> Millis;
    /// Apply a typed setting.
    fn apply(&mut self, control: Control) -> Result<()>;
    /// Reset the device.
    fn reset(&mut self) -> Result<()>;
    /// The inert vendor requests that carry out `control` on a bridge, in order; empty when the transport applies it
    /// with [`PacketTransport::apply`] (the default). The session loop gates them before it performs any of them.
    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        let _ = control;
        Ok(Vec::new())
    }
    /// Perform one vendor request that the gate admitted: the IN data (at most its length), empty for OUT. The
    /// default refuses it (no bridge).
    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        no_vendor(request)
    }
    /// The packets collected on an observed endpoint since the last call, as `(endpoint, time, bytes)` in arrival
    /// order, and cleared. They are no receive and never reach the protocol: only a capture lists them (a debug
    /// line `observe`). A transport without an observed endpoint, the default, has none.
    fn observed(&mut self) -> Vec<(u8, Millis, Vec<u8>)> {
        Vec::new()
    }
}

/// A borrowed stream transport is one: a caller keeps its transport and lends it to a session link.
impl<T: StreamTransport + ?Sized> StreamTransport for &mut T {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        (**self).send(frame)
    }
    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        (**self).recv(deadline)
    }
    fn now(&self) -> Millis {
        (**self).now()
    }
    fn apply(&mut self, control: Control) -> Result<()> {
        (**self).apply(control)
    }
    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        (**self).vendor_requests(control)
    }
    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        (**self).vendor(request)
    }
}

/// A borrowed packet transport is one.
impl<T: PacketTransport + ?Sized> PacketTransport for &mut T {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        (**self).send(frame)
    }
    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        (**self).recv(timeout, max_len)
    }
    fn now(&self) -> Millis {
        (**self).now()
    }
    fn apply(&mut self, control: Control) -> Result<()> {
        (**self).apply(control)
    }
    fn reset(&mut self) -> Result<()> {
        (**self).reset()
    }
    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        (**self).vendor_requests(control)
    }
    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        (**self).vendor(request)
    }
    fn observed(&mut self) -> Vec<(u8, Millis, Vec<u8>)> {
        (**self).observed()
    }
}

/// Opens a stream transport: the first time, and again after the radio went away (a reconnect). The serial
/// opener opens its port path again; the fake opener hands out the next scripted fake.
pub trait Opener {
    /// Open the line. An error is a failed attempt.
    fn open(&mut self) -> Result<Box<dyn StreamTransport>>;
}

/// Opens a packet transport: the first time, and again after the device went away. The USB opener finds the device
/// by its declared match and re-finds it within the declared bounds (ADR 0013).
pub trait PacketOpener {
    /// Open the device. An error is a failed attempt.
    fn open(&mut self) -> Result<Box<dyn PacketTransport>>;
}
