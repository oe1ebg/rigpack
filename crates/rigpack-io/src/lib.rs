//! `rigpack-io`: the transports of rigpack (SPEC R10, ADR 0013).
//!
//! * [`transport`]: two traits, a byte-stream transport and a packet transport, and the typed [`Control`]. Every
//!   send takes a [`rigpack_proto::GatedFrame`] by value (ADR 0012); nothing here sends raw bytes.
//! * [`serial`]: the stream transport over a serial port.
//! * [`fake`]: a stream fake and a packet fake with a virtual clock, scripted by a transcript, with error
//!   injection and several ways to deliver bytes.
//! * [`transcript`]: the transcript format (`spec/schema/transcript.schema.json`), load, save and replay.
//! * [`capture`]: a recorder and a debug capture, with the gate's verdict for each sent frame (P12).
//! * [`usb`] (feature `usb`, off by default): the USB packet transport, its opener and the adapter trait.
//! * [`hex`]: the hex encoding of both.
//!
//! * [`driver`]: the radio-neutral driver ([`Driver`]): dry run by default, backup, identity checks, the image
//!   policy, the gated write with run-time narrowing of an announced bound, a bounded reconnect and the read-back
//!   compare, over stream or packet transports (SPEC R10, ADR 0014; a safety path), and the serial rate search
//!   ([`Driver::search_rate`], [`RateFound`]) on the read-path gate of the empty session.
//!
//! The transports do not apply `inter_frame_ms`; the session loop of the driver does.

pub mod capture;
pub mod driver;
pub mod error;
pub mod fake;
pub mod hex;
pub mod serial;
pub mod transcript;
pub mod transport;
#[cfg(feature = "usb")]
pub mod usb;

pub use capture::{parse_capture, Capture, Recorder, Tap};
pub use driver::{
    Clock, Driver, DriverOptions, DryRunPlan, PlannedSession, RateFound, Report, SystemClock,
    Written,
};
pub use error::{DriverError, IoError, Result};
pub use fake::{
    Delivery, FakeOpener, FakePacketOpener, Injection, InjectionKind, PacketFake, SentFrame,
    SharedFake, SharedPacketFake, StreamFake,
};
pub use hex::HexError;
pub use serial::{SerialOpener, SerialTransport};
pub use transcript::{Event, Kind, Transcript};
pub use transport::{Control, Opener, PacketOpener, PacketTransport, StreamTransport};

#[cfg(test)]
mod tests;
