//! The two transport traits (ADR 0013) and the typed [`Control`].
//!
//! Every send takes a [`GatedFrame`] by value: a frame that the gate created (SPEC R9, ADR 0012). No item of this
//! crate sends raw bytes, takes control-transfer request, value, index or data bytes, or exposes the port inside a
//! wrapper.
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
//! let script = r#"{"schema_version": "0.1.0", "events": [{"send": "54433f0d0a"}]}"#;
//! let mut fake = Transcript::from_json_str(script).unwrap().stream_fake();
//! fake.send(frame).unwrap();
//! assert_eq!(fake.unconsumed_sends(), 0);
//! ```

use rigpack_proto::{GatedFrame, Millis, TransportSettings};

use crate::error::Result;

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
}

impl Control {
    /// The name of the control, for messages.
    pub fn name(&self) -> &'static str {
        match self {
            Control::Line(_) => "line",
            Control::ModemLines { .. } => "modem",
            Control::Timeout(_) => "timeout",
            Control::Reset => "reset",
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
