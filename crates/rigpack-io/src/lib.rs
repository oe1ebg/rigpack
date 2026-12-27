//! `rigpack-io`: the transports of rigpack (SPEC R10, ADR 0013).
//!
//! * [`transport`]: two traits, a byte-stream transport and a packet transport, and the typed [`Control`]. Every
//!   send takes a [`rigpack_proto::GatedFrame`] by value (ADR 0012); nothing here sends raw bytes.
//! * [`serial`] (feature `serial`, on by default): the stream transport over a serial port.
//! * [`packet_stream`]: [`PacketStream`], a stream transport over any packet transport: a stream protocol over a USB
//!   bridge, with the pack's per-packet IN header stripped (ADR 0015).
//! * [`fake`]: a stream fake and a packet fake with a virtual clock, scripted by a transcript, with error
//!   injection and several ways to deliver bytes.
//! * [`transcript`]: the transcript format (`spec/schema/transcript.schema.json`), load, save and replay.
//! * [`capture`]: a recorder and a debug capture, with the gate's verdict for each sent frame (P12).
//! * [`capture_import`]: the offline import of a foreign capture (a USB monitor capture or a wire log): frames, pairs, the
//!   frames no step explains, the rebuilt image and the compare with the read plan; it sends nothing (P37).
//! * [`pcapng`] and [`wire_log`]: pcapng export and import of transcripts, and a crash-safe wire log that writes and
//!   flushes one block per event (P50).
//! * [`usb`] (feature `usb`, off by default): the USB packet transport, its opener and the adapter trait.
//! * [`backup_dir`]: the default backup folder rules of ADR 0022, pure and usable from wasm.
//! * [`ble`]: a GATT link as a packet transport ([`GattTransport`], ADR 0037), and the opener of such links
//!   ([`GattOpener`]).
//! * [`hex`]: the hex encoding of both.
//! * [`explain`]: the gate verdicts of `command_describe`, read only, under the empty session (ADR 0031).
//! * [`report`]: the JSON forms of the driver's results (`spec/schema/machine_results.schema.json`).
//!
//! * [`driver`]: the radio-neutral driver ([`Driver`]): dry run by default, backup, identity checks, the image
//!   policy, the gated write with run-time narrowing of an announced bound, a bounded reconnect and the read-back
//!   compare, over stream or packet transports (SPEC R10, ADR 0014; a safety path), and the serial rate search
//!   ([`Driver::search_rate`], [`RateFound`]) on the read-path gate of the empty session, and the read entry
//!   ([`Driver::read`], [`Driver::read_packets`], [`ReadImage`]).
//! * The one session loop, public: [`run_session`] runs one machine on one gate path for one identity over a
//!   [`SessionLink`] ([`StreamLink`] over a stream transport, [`PacketLink`] over a packet transport), with the gate
//!   of [`pack_gate`]. A write-path session ([`SessionPath::Write`]) needs a [`SavedBackup`], which only
//!   [`save_backup`] (the driver's backup save) creates. It returns a [`SessionEnd`].
//!
//! The transports do not apply `inter_frame_ms`; the session loop does.

// `IoError::from_os` is used by the serial transport only (error.rs stays as it is)
#![cfg_attr(not(feature = "serial"), allow(dead_code))]

pub mod backup_dir;
pub mod ble;
pub mod capture;
pub mod capture_import;
pub mod device_info;
pub mod driver;
pub mod error;
pub mod explain;
pub mod fake;
pub mod hex;
pub mod operator;
pub mod packet_stream;
pub mod pcapng;
pub mod report;
#[cfg(feature = "serial")]
pub mod serial;
pub mod sources;
pub mod transcript;
pub mod transport;
#[cfg(feature = "usb")]
pub mod usb;
pub mod wire_log;

pub use ble::{
    declared_layout, GattBackend, GattCharacteristic, GattFake, GattFakeOpener, GattOpener,
    GattPeerOpener, GattProperty, GattService, GattTransport, GattValue, GATT_MAX_RECEIVE,
};
pub use capture::{parse_capture, Capture, Recorder, Tap};
pub use driver::{
    pack_gate, plan_digest, probe_backup_dir, refuse_file_change, run_session, save_backup, Clock,
    Driver, DriverOptions, DryRunPlan, FileRequest, FileResult, Interrupt, PacketLink,
    PlannedSecretView, PlannedSession, RateFound, ReadImage, Report, SavedBackup, SecretDiff,
    SecretGuardRecord, SessionEnd, SessionLink, SessionPath, StreamLink, SystemClock, Unchanged,
    Written,
};
pub use error::{
    DriverError, IoError, LeaveOutcome, RadioEvent, RestoreError, RestoreStep, Result,
    SubscriptionFrameKind, SubscriptionOutcome, SubscriptionWarning,
};
pub use fake::{
    Delivery, FakeOpener, FakePacketOpener, Injection, InjectionKind, PacketFake, SentFrame,
    SharedFake, SharedPacketFake, StreamFake,
};
pub use hex::HexError;
pub use packet_stream::PacketStream;
pub use pcapng::PcapngRead;
pub use report::{
    diagnostic_json, file_export_json, files_json, record_json, DiagnosticBlob, FileExport,
    FileItem, FileList, RecordBytes, RestartWait, RestoreDone, RestorePlan, RestoreReport,
};
#[cfg(feature = "serial")]
pub use serial::{describe_ports, list_ports, SerialOpener, SerialTransport};
pub use transcript::{Event, Kind, Redaction, RedactionKind, Transcript};
pub use transport::{Control, Opener, PacketOpener, PacketTransport, StreamTransport};
pub use wire_log::{EventLog, WireSink};

/// An owned stream transport of any kind, as a transport itself: what an [`Opener`] hands out, ready to be wrapped
/// (a [`Tap`] around it, say). It forwards every operation; it adds no way to send around the gate.
pub struct DynStream(pub Box<dyn StreamTransport>);

impl StreamTransport for DynStream {
    fn send(&mut self, frame: rigpack_proto::GatedFrame) -> Result<()> {
        self.0.send(frame)
    }
    fn recv(&mut self, deadline: rigpack_proto::Millis) -> Result<Vec<u8>> {
        self.0.recv(deadline)
    }
    fn now(&self) -> rigpack_proto::Millis {
        self.0.now()
    }
    fn apply(&mut self, control: Control) -> Result<()> {
        self.0.apply(control)
    }
    fn vendor_requests(&self, control: &Control) -> Result<Vec<rigpack_proto::VendorRequest>> {
        self.0.vendor_requests(control)
    }
    fn vendor(&mut self, request: rigpack_proto::GatedVendorRequest) -> Result<Vec<u8>> {
        self.0.vendor(request)
    }
}

/// An owned packet transport of any kind, as a transport itself (see [`DynStream`]).
pub struct DynPacket(pub Box<dyn PacketTransport>);

impl PacketTransport for DynPacket {
    fn send(&mut self, frame: rigpack_proto::GatedFrame) -> Result<()> {
        self.0.send(frame)
    }
    fn recv(&mut self, timeout: rigpack_proto::Millis, max_len: usize) -> Result<Vec<u8>> {
        self.0.recv(timeout, max_len)
    }
    fn now(&self) -> rigpack_proto::Millis {
        self.0.now()
    }
    fn apply(&mut self, control: Control) -> Result<()> {
        self.0.apply(control)
    }
    fn reset(&mut self) -> Result<()> {
        self.0.reset()
    }
    fn vendor_requests(&self, control: &Control) -> Result<Vec<rigpack_proto::VendorRequest>> {
        self.0.vendor_requests(control)
    }
    fn vendor(&mut self, request: rigpack_proto::GatedVendorRequest) -> Result<Vec<u8>> {
        self.0.vendor(request)
    }
    fn observed(&mut self) -> Vec<(u8, rigpack_proto::Millis, Vec<u8>)> {
        self.0.observed()
    }
}

#[cfg(test)]
mod tests;
