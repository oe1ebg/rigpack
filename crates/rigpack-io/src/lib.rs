//! `rigpack-io`: the transports of rigpack (SPEC R10, ADR 0013).
//!
//! * [`transport`]: two traits, a byte-stream transport and a packet transport, and the typed [`Control`]. Every
//!   send takes a [`rigpack_proto::GatedFrame`] by value (ADR 0012); nothing here sends raw bytes.
//! * [`serial`]: the stream transport over a serial port.
//! * [`fake`]: a stream fake and a packet fake with a virtual clock, scripted by a transcript, with error
//!   injection and several ways to deliver bytes.
//! * [`transcript`]: the transcript format (`spec/schema/transcript.schema.json`), load, save and replay.
//! * [`capture`]: a recorder and a debug capture, with the gate's verdict for each sent frame (P12).
//! * [`hex`]: the hex encoding of both.
//!
//! The transports do not apply `inter_frame_ms`; the session loop of the driver does. No driver lives here yet.

pub mod capture;
pub mod error;
pub mod fake;
pub mod hex;
pub mod serial;
pub mod transcript;
pub mod transport;

pub use capture::{parse_capture, Capture, Recorder, Tap};
pub use error::{IoError, Result};
pub use fake::{Delivery, Injection, InjectionKind, PacketFake, SentFrame, StreamFake};
pub use hex::HexError;
pub use serial::SerialTransport;
pub use transcript::{Event, Kind, Transcript};
pub use transport::{Control, PacketTransport, StreamTransport};

#[cfg(test)]
mod tests;
