//! The radio side of the shell: the radios a product declares, the transports a run uses, and the `ports` and `read`
//! `identify` and `read` subcommands (SPEC R13, ADR 0020, ADR 0023).
//!
//! * A product lists its radios as [`RadioEntry`] values, each made with [`RadioEntry::of`] for one compiled pack
//!   type. The entry's id is the pack's `GatePack::ID`; no caller supplies it. The entry holds the driver functions
//!   of that pack type and nothing else, so the shell sends frames only through the public driver.
//! * `identify` asks the radio who it is over the driver's read-only identity read: no backup folder, no write path.
//! * [`RadioIo`] is what a run talks through: the port lister, the stream and packet openers and the clock. The
//!   system value ([`RadioIo::system`]) uses the serial transport and, with the `usb` feature, the USB transport.
//!   A test passes its own value to [`crate::run_with`].

use std::cell::RefCell;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Instant;

use rigpack_codec::Kit;
use rigpack_io::capture::Tap;
use rigpack_io::capture_import::ImportReport;
use rigpack_io::device_info::{DeviceInfo, DeviceInfoError, PrivateMask};
use rigpack_io::report::{
    error_json, event_lines_with, identify_json_with, read_json_with, run_error_json_with,
    DiagnosticBlob, RecordBytes,
};
use rigpack_io::transport::{Opener, PacketOpener, PacketTransport, StreamTransport};
use rigpack_io::RadioEvent;
use rigpack_io::{
    pack_gate, Clock, Driver, DriverError, DriverOptions, DynPacket, DynStream, EventLog,
    Interrupt, IoError, Kind, ReadImage, Report, RestoreError, RestoreReport, SerialOpener,
    SystemClock,
};
use rigpack_proto::{
    classify_ports, DriverPack, FlowControl, GatePath, Identity, LinkPack, Protocol, ReadMode,
    SecretValue, TransportSettings, UsbSettings,
};
use serde_json::Value;

use crate::backup_dir;
use crate::progress::{Progress, ProgressLine};
use crate::util::line;
use crate::{Call, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

type Result<T> = std::result::Result<T, u8>;

type ReadFn = fn(
    DriverOptions,
    Option<SecretValue>,
    &Identity,
    ReadMode,
    &mut dyn Opener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<ReadImage, DriverError>;
type ReadPacketsFn = fn(
    DriverOptions,
    Option<SecretValue>,
    &Identity,
    ReadMode,
    &mut dyn PacketOpener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<ReadImage, DriverError>;
type DiagnosticFn = fn(
    DriverOptions,
    &Identity,
    u32,
    &mut dyn Opener,
    &mut dyn Clock,
    &mut Vec<RadioEvent>,
) -> std::result::Result<DiagnosticBlob, DriverError>;
type DiagnosticPacketsFn = fn(
    DriverOptions,
    &Identity,
    u32,
    &mut dyn PacketOpener,
    &mut dyn Clock,
    &mut Vec<RadioEvent>,
) -> std::result::Result<DiagnosticBlob, DriverError>;
type RecordFn = fn(
    &Identity,
    u32,
    u32,
    &mut dyn Opener,
    &mut dyn Clock,
    &mut Vec<RadioEvent>,
) -> std::result::Result<RecordBytes, DriverError>;
type RecordPacketsFn = fn(
    &Identity,
    u32,
    u32,
    &mut dyn PacketOpener,
    &mut dyn Clock,
    &mut Vec<RadioEvent>,
) -> std::result::Result<RecordBytes, DriverError>;
type FilesFn = fn(
    &Identity,
    &rigpack_io::FileRequest,
    &mut dyn Opener,
    &mut dyn Clock,
) -> std::result::Result<rigpack_io::FileResult, DriverError>;
type FilesPacketsFn = fn(
    &Identity,
    &rigpack_io::FileRequest,
    &mut dyn PacketOpener,
    &mut dyn Clock,
) -> std::result::Result<rigpack_io::FileResult, DriverError>;
type DeviceInfoFn = fn(
    &Identity,
    bool,
    &mut dyn Opener,
    &mut dyn Clock,
) -> std::result::Result<DeviceInfo, DeviceInfoError>;
type DeviceInfoPacketsFn = fn(
    &Identity,
    bool,
    &mut dyn PacketOpener,
    &mut dyn Clock,
) -> std::result::Result<DeviceInfo, DeviceInfoError>;
type IdentifyFn = fn(
    &mut dyn Opener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<Identity, DriverError>;
type IdentifyPacketsFn = fn(
    &mut dyn PacketOpener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<Identity, DriverError>;
type WriteFn = fn(
    DriverOptions,
    Option<SecretValue>,
    bool,
    Vec<u8>,
    &mut dyn Opener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<Report, DriverError>;
type WritePacketsFn = fn(
    DriverOptions,
    Option<SecretValue>,
    bool,
    Vec<u8>,
    &mut dyn PacketOpener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<Report, DriverError>;
type RestoreFn = fn(
    DriverOptions,
    Vec<u8>,
    Vec<(String, Value)>,
    &mut dyn Opener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<RestoreReport, RestoreError>;
type RestorePacketsFn = fn(
    DriverOptions,
    Vec<u8>,
    Vec<(String, Value)>,
    &mut dyn PacketOpener,
    &mut dyn Clock,
    Option<&mut dyn Interrupt>,
    &mut Vec<RadioEvent>,
) -> std::result::Result<RestoreReport, RestoreError>;
/// The backup-file hook of a pack: the embedded image and whether the state marker is radio-read.
type BackupStateFn = fn(&[u8]) -> Option<(Vec<u8>, bool)>;
type VerdictFn = fn(GatePath, &Identity, &[u8]) -> std::result::Result<String, String>;
/// The gate verdicts of `command_describe` for a frame: `(read, write)` (the glue of `rigpack_io::explain`).
type DescribeFn = fn(&[u8]) -> std::result::Result<(Value, Value), String>;
/// The offline import of a foreign capture for an identity (`rigpack_io::capture_import`): no link, no gate.
type ImportFn = fn(&str, &Identity) -> std::result::Result<ImportReport, IoError>;

/// The driver with `secret` as the secret of its next run, when there is one.
fn with_secret<P: DriverPack + 'static>(d: Driver<P>, secret: Option<SecretValue>) -> Driver<P> {
    match secret {
        Some(s) => d.with_secret(s),
        None => d,
    }
}

#[allow(clippy::too_many_arguments)]
fn read_of<P: DriverPack + 'static>(
    o: DriverOptions,
    secret: Option<SecretValue>,
    i: &Identity,
    m: ReadMode,
    op: &mut dyn Opener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<ReadImage, DriverError> {
    let d = with_secret(Driver::<P>::new(o), secret);
    let result = match int {
        Some(h) => d.read_with_interruptible(i, m, op, c, h),
        None => d.read_with(i, m, op, c),
    };
    *events = d.take_events();
    result
}

#[allow(clippy::too_many_arguments)]
fn read_packets_of<P: DriverPack + 'static>(
    o: DriverOptions,
    secret: Option<SecretValue>,
    i: &Identity,
    m: ReadMode,
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<ReadImage, DriverError> {
    let d = with_secret(Driver::<P>::new(o), secret);
    let result = match int {
        Some(h) => d.read_packets_with_interruptible(i, m, op, c, h),
        None => d.read_packets_with(i, m, op, c),
    };
    *events = d.take_events();
    result
}

fn read_diagnostic_of<P: DriverPack + 'static>(
    o: DriverOptions,
    i: &Identity,
    region: u32,
    op: &mut dyn Opener,
    c: &mut dyn Clock,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<DiagnosticBlob, DriverError> {
    let d = Driver::<P>::new(o);
    let result = d.read_diagnostic(i, region, op, c);
    *events = d.take_events();
    result
}

fn read_diagnostic_packets_of<P: DriverPack + 'static>(
    o: DriverOptions,
    i: &Identity,
    region: u32,
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<DiagnosticBlob, DriverError> {
    let d = Driver::<P>::new(o);
    let result = d.read_diagnostic_packets(i, region, op, c);
    *events = d.take_events();
    result
}

fn read_record_of<P: DriverPack + 'static>(
    i: &Identity,
    id: u32,
    sub: u32,
    op: &mut dyn Opener,
    c: &mut dyn Clock,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<RecordBytes, DriverError> {
    let d = Driver::<P>::new(DriverOptions::default());
    let result = d.read_record(i, id, sub, op, c);
    *events = d.take_events();
    result
}

fn read_record_packets_of<P: DriverPack + 'static>(
    i: &Identity,
    id: u32,
    sub: u32,
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<RecordBytes, DriverError> {
    let d = Driver::<P>::new(DriverOptions::default());
    let result = d.read_record_packets(i, id, sub, op, c);
    *events = d.take_events();
    result
}

fn files_of<P: DriverPack + 'static>(
    i: &Identity,
    req: &rigpack_io::FileRequest,
    op: &mut dyn Opener,
    c: &mut dyn Clock,
) -> std::result::Result<rigpack_io::FileResult, DriverError> {
    Driver::<P>::new(DriverOptions::default()).files(i, req, op, c)
}

fn files_packets_of<P: DriverPack + 'static>(
    i: &Identity,
    req: &rigpack_io::FileRequest,
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
) -> std::result::Result<rigpack_io::FileResult, DriverError> {
    Driver::<P>::new(DriverOptions::default()).files_packets(i, req, op, c)
}

fn identify_of<P: DriverPack + 'static>(
    op: &mut dyn Opener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<Identity, DriverError> {
    let d = Driver::<P>::new(DriverOptions::default());
    let result = match int {
        Some(h) => d.identify_interruptible(op, c, h),
        None => d.identify(op, c),
    };
    *events = d.take_events();
    result
}

fn identify_packets_of<P: DriverPack + 'static>(
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<Identity, DriverError> {
    let d = Driver::<P>::new(DriverOptions::default());
    let result = match int {
        Some(h) => d.identify_packets_interruptible(op, c, h),
        None => d.identify_packets(op, c),
    };
    *events = d.take_events();
    result
}

#[allow(clippy::too_many_arguments)]
fn write_of<P: DriverPack + 'static>(
    o: DriverOptions,
    secret: Option<SecretValue>,
    variant_confirmed: bool,
    image: Vec<u8>,
    op: &mut dyn Opener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<Report, DriverError> {
    let d = with_secret(Driver::<P>::new(o), secret).confirm_variant(variant_confirmed);
    let result = match int {
        Some(h) => d.write_interruptible(image, op, c, h),
        None => d.write(image, op, c),
    };
    *events = d.take_events();
    result
}

fn restore_of<P: DriverPack + 'static>(
    o: DriverOptions,
    file: Vec<u8>,
    items: Vec<(String, Value)>,
    op: &mut dyn Opener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<RestoreReport, RestoreError> {
    let pairs: Vec<(&str, Value)> = items.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let d = Driver::<P>::new(o);
    let result = match int {
        // the caller's handle is asked at every step of the run (the interruptible restore entry)
        Some(h) => d.restore_interruptible(&file, &pairs, op, c, h),
        None => {
            let mut never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            d.restore(&file, &pairs, op, c, &mut never)
        }
    };
    *events = d.take_events();
    result
}

fn restore_packets_of<P: DriverPack + 'static>(
    o: DriverOptions,
    file: Vec<u8>,
    items: Vec<(String, Value)>,
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<RestoreReport, RestoreError> {
    let pairs: Vec<(&str, Value)> = items.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let d = Driver::<P>::new(o);
    let result = match int {
        Some(h) => d.restore_packets_interruptible(&file, &pairs, op, c, h),
        None => {
            let mut never = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            d.restore_packets(&file, &pairs, op, c, &mut never)
        }
    };
    *events = d.take_events();
    result
}

#[allow(clippy::too_many_arguments)]
fn write_packets_of<P: DriverPack + 'static>(
    o: DriverOptions,
    secret: Option<SecretValue>,
    variant_confirmed: bool,
    image: Vec<u8>,
    op: &mut dyn PacketOpener,
    c: &mut dyn Clock,
    int: Option<&mut dyn Interrupt>,
    events: &mut Vec<RadioEvent>,
) -> std::result::Result<Report, DriverError> {
    let d = with_secret(Driver::<P>::new(o), secret).confirm_variant(variant_confirmed);
    let result = match int {
        Some(h) => d.write_packets_interruptible(image, op, c, h),
        None => d.write_packets(image, op, c),
    };
    *events = d.take_events();
    result
}

/// The verdict of the pack gate of `path` for `identity` on `frame`: the admitting entry, or the refusal.
fn verdict_of<P: DriverPack>(
    path: GatePath,
    identity: &Identity,
    frame: &[u8],
) -> std::result::Result<String, String> {
    pack_gate::<P>(path, identity)
        .map_err(|e| e.to_string())
        .and_then(|g| g.check(frame).map_err(|r| r.to_string()))
        .map(|f| f.entry().to_string())
}

/// A radio of a product: one compiled pack type with its driver functions.
///
/// There is no other constructor than [`RadioEntry::of`], so the id of an entry is the id of its pack type and
/// never a value that a caller or a run supplies.
pub struct RadioEntry {
    id: &'static str,
    expected: fn(&str) -> Option<Identity>,
    image_identity: fn(&[u8]) -> Option<Identity>,
    protocol: &'static str,
    read: ReadFn,
    read_packets: ReadPacketsFn,
    read_diagnostic: DiagnosticFn,
    read_diagnostic_packets: DiagnosticPacketsFn,
    read_record: RecordFn,
    read_record_packets: RecordPacketsFn,
    files: FilesFn,
    files_packets: FilesPacketsFn,
    device_info: DeviceInfoFn,
    device_info_packets: DeviceInfoPacketsFn,
    declares_device_info: fn() -> bool,
    device_info_names: fn() -> Vec<String>,
    holds_private: fn(u32, u32) -> bool,
    private_mask: fn() -> Option<PrivateMask>,
    hints: fn() -> Vec<String>,
    identify: IdentifyFn,
    identify_packets: IdentifyPacketsFn,
    write: WriteFn,
    write_packets: WritePacketsFn,
    restore: RestoreFn,
    restore_packets: RestorePacketsFn,
    backup_state: BackupStateFn,
    verdict: VerdictFn,
    describe: DescribeFn,
    import: ImportFn,
    hosts: fn(&Identity, &rigpack_proto::Snapshot) -> Vec<rigpack_proto::HostValue>,
    event_defs: fn() -> Vec<rigpack_proto::EventDef>,
}

impl RadioEntry {
    /// The entry of the pack type `P`. `expected` is the pack's function from a model code to the identity a read
    /// expects (the model and the size, no firmware); it is `None` for a code the pack does not know.
    pub const fn of<P: DriverPack + 'static>(expected: fn(&str) -> Option<Identity>) -> RadioEntry {
        RadioEntry {
            id: P::ID,
            expected,
            image_identity: P::identity,
            protocol: P::PROTOCOL,
            read: read_of::<P>,
            read_packets: read_packets_of::<P>,
            read_diagnostic: read_diagnostic_of::<P>,
            read_diagnostic_packets: read_diagnostic_packets_of::<P>,
            read_record: read_record_of::<P>,
            read_record_packets: read_record_packets_of::<P>,
            files: files_of::<P>,
            files_packets: files_packets_of::<P>,
            device_info: rigpack_io::device_info::read_device_info::<P>,
            device_info_packets: rigpack_io::device_info::read_device_info_packets::<P>,
            declares_device_info: || P::device_info_decl().is_some(),
            device_info_names: || {
                P::device_info_decl()
                    .map(|d| d.entries.iter().map(|e| e.name.clone()).collect())
                    .unwrap_or_default()
            },
            holds_private: rigpack_io::device_info::holds_private::<P>,
            private_mask: PrivateMask::of_pack::<P>,
            hints: P::radio_started_hints,
            identify: identify_of::<P>,
            identify_packets: identify_packets_of::<P>,
            write: write_of::<P>,
            write_packets: write_packets_of::<P>,
            restore: restore_of::<P>,
            restore_packets: restore_packets_of::<P>,
            backup_state: P::backup_state,
            verdict: verdict_of::<P>,
            describe: rigpack_io::explain::gate_verdicts::<P>,
            import: rigpack_io::capture_import::import_text::<P>,
            hosts: hosts_of::<P>,
            event_defs: P::event_defs,
        }
    }

    /// The event definitions of the entry's pack type, for the decoded bodies of the outputs (ADR 0040, information
    /// only). They come from the pack type, never from a caller.
    pub(crate) fn event_defs(&self) -> Vec<rigpack_proto::EventDef> {
        (self.event_defs)()
    }

    /// The id of the entry: the id of its pack type.
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// Whether the pack declares a device-info list (schema 0.3.21, P47).
    pub(crate) fn declares_device_info(&self) -> bool {
        (self.declares_device_info)()
    }

    /// The names of the declared device-info entries, in declaration order (empty without a list).
    pub(crate) fn device_info_names(&self) -> Vec<String> {
        (self.device_info_names)()
    }

    /// The keys of the steps of the pack's protocol, in declaration order (empty when the protocol cannot be read).
    pub(crate) fn step_keys(&self) -> Vec<String> {
        let Ok(v) = serde_json::from_str::<Value>(self.protocol) else {
            return Vec::new();
        };
        v["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|s| s["key"].as_str().map(str::to_owned))
            .collect()
    }

    /// The private device-info spans of the pack, as a mask for the taps of a run: `None` without private entries.
    pub(crate) fn private_mask(&self) -> Option<PrivateMask> {
        (self.private_mask)()
    }

    /// Whether the record `(id, sub)` holds a private device-info entry.
    pub(crate) fn holds_private(&self, id: u32, sub: u32) -> bool {
        (self.holds_private)(id, sub)
    }

    /// The operator hints of the pack's radio-started read: what the person at the radio does, in order.
    pub(crate) fn radio_started_hints(&self) -> Vec<String> {
        (self.hints)()
    }

    pub(crate) fn expected(&self, model: &str) -> Option<Identity> {
        (self.expected)(model)
    }

    /// The host values (host name, adapter address, local time) of the identity's generated values under `snapshot`:
    /// what a capture of the run replaces with the placeholder (P33). Empty for a model that declares none, or when a
    /// value is missing (the driver refuses that run before any line opens).
    pub(crate) fn hosts(
        &self,
        identity: &Identity,
        snapshot: &rigpack_proto::Snapshot,
    ) -> Vec<rigpack_proto::HostValue> {
        (self.hosts)(identity, snapshot)
    }

    /// The unlock slot that applies to `identity` on a path of a read run (`write` false) or of a write run (both
    /// paths), as `(key, required)`; `None` when no unlock entry applies. The same rule as the driver's own check.
    pub(crate) fn unlock_slot(&self, identity: &Identity, write: bool) -> Option<(String, bool)> {
        let v: Value = serde_json::from_str(self.protocol).ok()?;
        let p = Protocol::from_value(&v).ok()?;
        let paths: &[rigpack_proto::UnlockPath] = if write {
            &[
                rigpack_proto::UnlockPath::Read,
                rigpack_proto::UnlockPath::Write,
            ]
        } else {
            &[rigpack_proto::UnlockPath::Read]
        };
        paths.iter().find_map(|path| {
            p.unlock()
                .for_identity(identity, *path)
                .map(|e| (e.secret.key.clone(), e.secret.required))
        })
    }

    /// The embedded image of a backup file of the pack's container format, when the file has one (the hook of F25).
    pub(crate) fn backup_image(&self, file: &[u8]) -> Option<Vec<u8>> {
        (self.backup_state)(file).map(|(image, _)| image)
    }

    /// Whether `file` is a container of the pack that is not in the radio-read state (the driver refuses it with
    /// `backup-not-radio-read`).
    pub(crate) fn backup_not_radio_read(&self, file: &[u8]) -> bool {
        (self.backup_state)(file).is_some_and(|(_, radio_read)| !radio_read)
    }

    pub(crate) fn image_identity(&self, image: &[u8]) -> Option<Identity> {
        (self.image_identity)(image)
    }

    pub(crate) fn verdict(
        &self,
        path: GatePath,
        identity: &Identity,
        frame: &[u8],
    ) -> std::result::Result<String, String> {
        (self.verdict)(path, identity, frame)
    }

    /// The verdicts of the read and the write gate of this pack type for `frame` under the empty session, for
    /// `command_describe`: the shared glue of `rigpack_io::explain`, read only.
    pub fn describe(&self, frame: &[u8]) -> std::result::Result<(Value, Value), String> {
        (self.describe)(frame)
    }

    /// The offline import of a foreign capture for `identity` (`capture import`): it sends nothing.
    pub(crate) fn import(
        &self,
        text: &str,
        identity: &Identity,
    ) -> std::result::Result<ImportReport, IoError> {
        (self.import)(text, identity)
    }

    /// How the radio is reached: a serial line when the pack has a `transport`, else a USB device when it has `usb`
    /// settings, else a Bluetooth link when it has `ble` settings.
    pub(crate) fn link(&self) -> std::result::Result<Link, String> {
        let v: Value = serde_json::from_str(self.protocol).map_err(|e| e.to_string())?;
        let p = Protocol::from_value(&v).map_err(|e| e.to_string())?;
        match (p.transport.clone(), p.usb().cloned(), p.ble()) {
            (Some(t), _, _) => Ok(Link::Stream(t, p.flow_control)),
            (None, Some(u), _) => Ok(Link::Packet(u)),
            (None, None, Some(_)) => Ok(Link::Bluetooth),
            (None, None, None) => Err(format!("{}: the pack declares no transport", self.id)),
        }
    }
}

/// How a radio is reached.
pub(crate) enum Link {
    /// The line settings and the flow control the pack declares.
    Stream(TransportSettings, FlowControl),
    Packet(UsbSettings),
    /// A pack with `ble` settings only. This shell has no Bluetooth transport and refuses it.
    Bluetooth,
}

/// The ids of the radios, comma separated.
fn ids(radios: &[RadioEntry]) -> String {
    let all: Vec<&str> = radios.iter().map(RadioEntry::id).collect();
    all.join(", ")
}

/// The entry for a command. With `radio` it is the entry of that id. Without, it is the single entry whose pack
/// tells an identity of `image` (when an image is given) or the single entry of the product.
pub(crate) fn pick<'a>(
    call: &mut Call,
    radios: &'a [RadioEntry],
    radio: Option<&str>,
    image: Option<&[u8]>,
) -> Result<&'a RadioEntry> {
    if let Some(id) = radio {
        return match radios.iter().find(|r| r.id == id) {
            Some(r) => Ok(r),
            None => {
                line(
                    call.err,
                    &format!("unknown radio {id:?}; the radios are: {}", ids(radios)),
                );
                Err(NOT_IMPLEMENTED)
            }
        };
    }
    let found: Vec<&RadioEntry> = radios
        .iter()
        .filter(|r| image.is_none_or(|i| r.image_identity(i).is_some()))
        .collect();
    match found.as_slice() {
        [one] => Ok(one),
        _ => {
            line(
                call.err,
                &format!(
                    "{} radios match; name one with --radio (the radios are: {})",
                    found.len(),
                    ids(radios)
                ),
            );
            Err(NOT_IMPLEMENTED)
        }
    }
}

/// Makes the opener of a serial line from its port name, the pack's line settings and the pack's flow control.
pub type StreamMaker = Box<dyn FnMut(&str, &TransportSettings, FlowControl) -> Box<dyn Opener>>;

/// Makes the opener of a USB device from the pack's USB settings, when this build has a USB transport.
pub type PacketMaker = Option<Box<dyn FnMut(&UsbSettings) -> Box<dyn PacketOpener>>>;

/// What a run talks through. [`RadioIo::system`] is the real one; a test supplies its own.
pub struct RadioIo {
    /// The serial ports as port descriptions (`name`, and the optional `kind`, `usb_vendor`, `usb_product` and
    /// `description`; see `rigpack_io::describe_ports`).
    pub list_ports: Box<dyn FnMut() -> std::result::Result<Vec<Value>, String>>,
    /// The opener of the serial line `port` with the pack's line settings.
    pub stream: StreamMaker,
    /// The opener of the USB device with the pack's USB settings. `None` when this build has no USB transport: a
    /// packet radio is then refused before anything is opened.
    pub packet: PacketMaker,
    /// What the driver waits on.
    pub clock: Box<dyn Clock>,
    /// Where `--progress` is drawn live. When `None` the progress is shown on the diagnostics stream at the end.
    pub progress_out: Option<Box<dyn Write>>,
    /// Is the progress stream a terminal?
    pub progress_terminal: bool,
    /// The data base of the user, under which the product's default backup folder lies (ADR 0022). A test supplies
    /// a folder of its own or an error here; no option and no environment variable does.
    pub data_base: Box<dyn FnMut() -> std::result::Result<PathBuf, String>>,
    /// The sources of a live write (schema 0.3.14, P33): from the caller's host name and adapter address, one
    /// snapshot. [`RadioIo::system`] takes the system time and a random nonce; a test supplies the fixed sources.
    pub sources: Sources,
    /// The caller's interrupt handle for the radio runs (ADR 0033 WP14). `None` is never interrupted. The CLI binary
    /// sets it, also for the product commands that declare a radio, so that Ctrl-C reaches the run; the MCP server
    /// leaves it unset. It is asked at progress points only, through the session core.
    pub interrupt: Option<Box<dyn Interrupt>>,
    /// Where a run takes the per-run secret from when the caller names a source (ADR 0040 WP-A4). Nothing is read from
    /// it unless a run names a source; no default variable exists.
    pub secrets: crate::secret::SecretIo,
}

/// The sources of a live write: the snapshot for the caller's host name and adapter address (values only).
pub type Sources = Box<dyn FnMut(Option<Vec<u8>>, Option<Vec<u8>>) -> rigpack_proto::Snapshot>;

/// An interrupt handle made of a function: the binding's own check, asked at each progress point.
struct FnInterrupt(Box<dyn FnMut() -> bool>);

impl Interrupt for FnInterrupt {
    fn interrupted(&mut self) -> bool {
        (self.0)()
    }
}

impl RadioIo {
    /// Set the interrupt handle of the radio runs to `check`: it is asked at each progress point of the run and
    /// returns `true` to interrupt (ADR 0033 WP14). The CLI binary calls it for the commands that run a radio session,
    /// also for the product commands that declare a radio. The run still ends only through the session core.
    pub fn set_interrupt(&mut self, check: Box<dyn FnMut() -> bool>) {
        self.interrupt = Some(Box::new(FnInterrupt(check)));
    }

    /// The system transports: the serial ports of the machine and, with the `usb` feature, USB.
    pub fn system() -> RadioIo {
        RadioIo {
            list_ports: Box::new(|| rigpack_io::describe_ports().map_err(|e| e.to_string())),
            stream: Box::new(|port, settings, flow| {
                Box::new(SerialOpener::with_flow(port, settings.clone(), flow)) as Box<dyn Opener>
            }),
            packet: system_packet(),
            clock: Box::new(SystemClock),
            progress_out: Some(Box::new(std::io::stderr())),
            progress_terminal: std::io::stderr().is_terminal(),
            data_base: Box::new(crate::backup_dir::system_data_base),
            sources: Box::new(rigpack_io::sources::system),
            interrupt: None,
            secrets: crate::secret::SecretIo::system(),
        }
    }
}

#[cfg(feature = "usb")]
fn system_packet() -> PacketMaker {
    Some(Box::new(|settings: &UsbSettings| {
        Box::new(rigpack_io::usb::UsbOpener::system(
            settings.clone(),
            Box::new(SystemClock),
        )) as Box<dyn PacketOpener>
    }))
}

#[cfg(not(feature = "usb"))]
fn system_packet() -> PacketMaker {
    None
}

/// The exit code of a driver error: 3 for a read-back that differs, 4 for a refusal, else 1.
pub(crate) fn exit_of(e: &DriverError) -> u8 {
    exit_of_code(e.code())
}

/// The exit code of a driver error code: the one table lives in `rigpack_io::report`.
pub(crate) fn exit_of_code(code: &str) -> u8 {
    rigpack_io::report::exit_of_code(code)
}

/// Report a driver error: `error_json` on stdout with `--json`, the message on stderr otherwise.
pub(crate) fn driver_failed(call: &mut Call, e: &DriverError) -> u8 {
    if call.json {
        line(call.out, &error_json(e).to_string());
    } else {
        line(call.err, &e.to_string());
    }
    exit_of(e)
}

/// [`driver_failed`] for an identify, read or write run: the JSON carries the `events` collected before the failure,
/// the text output one line per event after the message.
pub(crate) fn run_failed(
    call: &mut Call,
    e: &DriverError,
    events: &[RadioEvent],
    defs: &[rigpack_proto::EventDef],
) -> u8 {
    if call.json {
        line(call.out, &run_error_json_with(e, events, defs).to_string());
    } else {
        line(call.err, &e.to_string());
        for l in event_lines_with(events, defs) {
            line(call.err, &l);
        }
    }
    exit_of(e)
}

/// The subscription warnings of a side read that succeeded, one text line each on stderr. The result JSON of a
/// diagnostic or record read has no member for them (schema 0.1.22), so stdout stays as the schema says.
pub(crate) fn warn_lines(call: &mut Call, events: &[RadioEvent]) {
    for l in event_lines_with(events, &[]) {
        if l.starts_with("warning: ") {
            line(call.err, &l);
        }
    }
}

/// The ports of the system, classified under the port rules of the kit's packs (`only` limits them to one pack):
/// the entries of `rigpack_proto::classify_ports`, which carry no USB id.
pub(crate) fn classified(
    kit: &Kit,
    io: &mut RadioIo,
    only: Option<&str>,
) -> std::result::Result<Vec<Value>, String> {
    let ports = (io.list_ports)()?;
    let packs: Vec<LinkPack> = kit
        .packs()
        .iter()
        .filter(|p| only.is_none_or(|id| p.id() == id))
        .map(|p| LinkPack {
            id: p.id(),
            spec: p.spec(),
        })
        .collect();
    match classify_ports(&packs, &Value::Array(ports)).map_err(|e| e.to_string())? {
        Value::Array(v) => Ok(v),
        other => Err(format!("unexpected classification {other}")),
    }
}

/// `ports`: the serial ports with their class under the packs' rules. Without `--all` only the offered ports
/// (programming and candidate) are listed. A line has no USB id.
pub(crate) fn ports(call: &mut Call, io: &mut RadioIo) -> u8 {
    let found = match classified(call.kit, io, None) {
        Ok(n) => n,
        Err(e) => {
            line(call.err, &format!("ports: {e}"));
            return FAILED;
        }
    };
    let all = call.values.flag("all");
    for p in found.iter().filter(|p| all || p["offered"] == true) {
        if call.json {
            let v = serde_json::json!({
                "port": p["name"], "class": p["class"], "offered": p["offered"],
                "reason": p["reason"], "packs": p["packs"],
            });
            line(call.out, &v.to_string());
        } else {
            let text = |k: &str| p[k].as_str().unwrap_or_default().to_string();
            line(
                call.out,
                &format!("{}\t{}\t{}", text("name"), text("class"), text("reason")),
            );
        }
    }
    OK
}

/// The serial port of a read-only run (`identify`, `read`): the one named with `--port`; without it, the one port
/// that the pack's own rules class as programming, announced on the diagnostics stream. With none or several the
/// run is refused with `refusal` before any opener exists. A listing error counts as none. A packet radio, and a
/// run that names its port, are passed through unchanged. A write never comes here: it needs an explicit port.
pub(crate) fn resolve_port(
    call: &mut Call,
    io: &mut RadioIo,
    entry: &RadioEntry,
    refusal: u8,
) -> Result<Option<String>> {
    let named = call.values.one("port").map(str::to_string);
    if named.is_some() || !matches!(entry.link(), Ok(Link::Stream(..))) {
        return Ok(named);
    }
    let (found, problem) = match classified(call.kit, io, Some(entry.id)) {
        Ok(f) => (f, String::new()),
        Err(e) => (Vec::new(), format!(" (listing the ports failed: {e})")),
    };
    let programming: Vec<&str> = found
        .iter()
        .filter(|p| p["class"] == "programming")
        .filter_map(|p| p["name"].as_str())
        .collect();
    if let [one] = programming.as_slice() {
        line(
            call.err,
            &format!("{}: using the programming port {one}", entry.id),
        );
        return Ok(Some((*one).to_string()));
    }
    line(
        call.err,
        &format!(
            "{}: {} programming ports for this pack{problem}; name the serial port with --port",
            entry.id,
            programming.len()
        ),
    );
    Err(refusal)
}

// --- what a session is watched with ---------------------------------------------------------------------------

/// A buffer two owners write to and read from.
#[derive(Clone, Default)]
pub(crate) struct SharedBuf(Rc<RefCell<Vec<u8>>>);

impl Write for SharedBuf {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuf {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.borrow_mut())
    }
}

/// Counts what a session moves and draws the progress.
struct Meter {
    phases: &'static [&'static str],
    total: usize,
    opens: usize,
    sent: usize,
    received: usize,
    started: Instant,
    line: ProgressLine,
    out: Box<dyn Write>,
}

impl Meter {
    fn phase(&self) -> &'static str {
        let i = self.opens.saturating_sub(1).min(self.phases.len() - 1);
        self.phases[i]
    }

    fn opened(&mut self) {
        self.opens += 1;
        self.sent = 0;
        self.received = 0;
    }

    /// One line of the debug capture: `<ms> send <hex> ...` or `<ms> recv <hex>`.
    fn event(&mut self, text: &str) {
        let mut words = text.split(' ');
        let (kind, hex) = (words.nth(1), words.next().unwrap_or_default());
        match kind {
            Some("send") => self.sent += hex.len() / 2,
            Some("recv") => self.received += hex.len() / 2,
            _ => return,
        }
        let phase = self.phase();
        let moved = if phase == "write" {
            self.sent
        } else {
            self.received
        };
        let p = Progress {
            phase,
            unit: "bytes",
            done: moved.min(self.total),
            total: self.total,
        };
        self.line.update(&mut self.out, &p, self.started.elapsed());
    }
}

/// What the capture writer of a session feeds: the capture text, kept when `--capture` asks, and the meter.
#[derive(Default)]
struct SinkState {
    pending: Vec<u8>,
    kept: Option<Vec<u8>>,
    meter: Option<Meter>,
}

/// The writer of the debug capture of every transport of a run. It tees the lines to the capture buffer and to the
/// progress meter.
#[derive(Clone, Default)]
struct Sink(Rc<RefCell<SinkState>>);

impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let mut st = self.0.borrow_mut();
        if let Some(kept) = st.kept.as_mut() {
            kept.extend_from_slice(b);
        }
        for &byte in b {
            if byte != b'\n' {
                st.pending.push(byte);
                continue;
            }
            let text = String::from_utf8_lossy(&std::mem::take(&mut st.pending)).into_owned();
            if let Some(m) = st.meter.as_mut() {
                m.event(&text);
            }
        }
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Sink {
    fn opened(&self) {
        if let Some(m) = self.0.borrow_mut().meter.as_mut() {
            m.opened();
        }
    }
}

fn hosts_of<P: DriverPack>(
    identity: &Identity,
    snapshot: &rigpack_proto::Snapshot,
) -> Vec<rigpack_proto::HostValue> {
    P::generated(identity)
        .host_values(snapshot)
        .unwrap_or_default()
}

/// An opener that hands out the transports of another opener, each with a capture tap on it: the tap feeds the
/// capture file and the progress. The tap replaces the host values of the run with the placeholder (P33).
struct Watched<O> {
    inner: O,
    sink: Sink,
    hosts: Vec<rigpack_proto::HostValue>,
    /// The wire log of the run (P50), a passive second tap.
    wire: Option<EventLog<std::fs::File>>,
    /// The private device-info spans that every tap replaces with the placeholder (P47).
    private: Option<PrivateMask>,
}

impl Opener for Watched<Box<dyn Opener>> {
    fn open(&mut self) -> std::result::Result<Box<dyn StreamTransport>, IoError> {
        let t = self.inner.open()?;
        self.sink.opened();
        let t: Box<dyn StreamTransport> =
            Box::new(Tap::capture(DynStream(t), self.sink.clone()).redacting(self.hosts.clone()));
        match &self.wire {
            Some(log) => Ok(Box::new(
                Tap::wire(DynStream(t), log, Kind::Stream)?
                    .redacting(self.hosts.clone())
                    .masking(self.private.clone()),
            )),
            None => Ok(t),
        }
    }
}

impl PacketOpener for Watched<Box<dyn PacketOpener>> {
    fn open(&mut self) -> std::result::Result<Box<dyn PacketTransport>, IoError> {
        let t = self.inner.open()?;
        self.sink.opened();
        let t: Box<dyn PacketTransport> =
            Box::new(Tap::capture(DynPacket(t), self.sink.clone()).redacting(self.hosts.clone()));
        match &self.wire {
            Some(log) => Ok(Box::new(
                Tap::wire(DynPacket(t), log, Kind::Packet)?
                    .redacting(self.hosts.clone())
                    .masking(self.private.clone()),
            )),
            None => Ok(t),
        }
    }
}

/// An opener that refuses to open: what a dry run passes, which opens nothing.
pub(crate) struct NoOpener;

impl Opener for NoOpener {
    fn open(&mut self) -> std::result::Result<Box<dyn StreamTransport>, IoError> {
        Err(IoError::Unsupported("a dry run opens nothing".into()))
    }
}

impl PacketOpener for NoOpener {
    fn open(&mut self) -> std::result::Result<Box<dyn PacketTransport>, IoError> {
        Err(IoError::Unsupported("a dry run opens nothing".into()))
    }
}

/// What `--capture` and `--progress` ask for, and the state they leave.
pub(crate) struct Watch {
    capture_to: Option<String>,
    sink: Sink,
    /// The progress, when no live stream takes it.
    buffered: Option<SharedBuf>,
    /// The host values of this run, replaced with the placeholder in the capture (P33).
    hosts: Vec<rigpack_proto::HostValue>,
    /// The wire log of the run, when `--wire-log` asks (P50).
    wire: Option<EventLog<std::fs::File>>,
    /// The private device-info spans of the run (P47).
    private: Option<PrivateMask>,
}

impl Watch {
    /// `capture` is the file to record into. `progress` is `Some((phases, total))` for `--progress`.
    pub(crate) fn new(
        io: &mut RadioIo,
        capture: Option<&str>,
        progress: Option<(&'static [&'static str], usize)>,
    ) -> Watch {
        let mut buffered = None;
        let meter = progress.map(|(phases, total)| {
            let out: Box<dyn Write> = match io.progress_out.take() {
                Some(live) => live,
                None => {
                    let b = SharedBuf::default();
                    buffered = Some(b.clone());
                    Box::new(b)
                }
            };
            Meter {
                phases,
                total,
                opens: 0,
                sent: 0,
                received: 0,
                started: Instant::now(),
                line: ProgressLine::new(io.progress_terminal),
                out,
            }
        });
        let sink = Sink::default();
        *sink.0.borrow_mut() = SinkState {
            pending: Vec::new(),
            kept: capture.map(|_| Vec::new()),
            meter,
        };
        Watch {
            capture_to: capture.map(str::to_owned),
            sink,
            buffered,
            hosts: Vec::new(),
            wire: None,
            private: None,
        }
    }

    /// `--wire-log FILE` (P50): create the log (its section header is written and flushed now) so that every
    /// transport of the run appends to it. The caller has refused an existing file already ([`overwrite_ok`]).
    pub(crate) fn wire_log(mut self, call: &mut Call, path: Option<&str>) -> Result<Watch> {
        let Some(path) = path else {
            return Ok(self);
        };
        let made = std::fs::File::create(path)
            .map_err(|e| IoError::Io {
                operation: "wire-log".into(),
                source: e,
            })
            .and_then(|f| EventLog::create(f, None));
        match made {
            Ok(log) => {
                self.wire = Some(log);
                Ok(self)
            }
            Err(e) => {
                line(call.err, &format!("{path}: {e}"));
                Err(FAILED)
            }
        }
    }

    /// Keep the capture text of the run in memory, without a capture file ([`Watch::captured`]): what `report` reads.
    pub(crate) fn keeping(self) -> Watch {
        self.sink.0.borrow_mut().kept = Some(Vec::new());
        self
    }

    /// The capture text of the run so far. Call it before [`Watch::finish`], which takes the kept text.
    pub(crate) fn captured(&self) -> String {
        let st = self.sink.0.borrow();
        String::from_utf8_lossy(st.kept.as_deref().unwrap_or_default()).into_owned()
    }

    /// The host values of the run: every capture of this watch replaces them with the placeholder.
    pub(crate) fn redacting(mut self, hosts: Vec<rigpack_proto::HostValue>) -> Watch {
        self.hosts = hosts;
        self
    }

    /// The private device-info spans of the run: every capture and wire log of this watch holds placeholder bytes
    /// there (P47).
    pub(crate) fn masking(mut self, mask: Option<PrivateMask>) -> Watch {
        self.private = mask;
        self
    }

    pub(crate) fn stream(&self, inner: Box<dyn Opener>) -> Box<dyn Opener> {
        Box::new(Watched {
            inner,
            sink: self.sink.clone(),
            hosts: self.hosts.clone(),
            wire: self.wire.clone(),
            private: self.private.clone(),
        })
    }

    pub(crate) fn packet(&self, inner: Box<dyn PacketOpener>) -> Box<dyn PacketOpener> {
        Box::new(Watched {
            inner,
            sink: self.sink.clone(),
            hosts: self.hosts.clone(),
            wire: self.wire.clone(),
            private: self.private.clone(),
        })
    }

    /// The session ended: clear the progress, show buffered progress on `err` and write the capture file. Returns
    /// false when the capture file could not be written.
    pub(crate) fn finish(&self, err: &mut dyn Write) -> bool {
        let mut st = self.sink.0.borrow_mut();
        if let Some(Meter { line, out, .. }) = st.meter.as_mut() {
            line.finish(out);
        }
        if let Some(b) = &self.buffered {
            let _ = err.write_all(&b.take());
        }
        let (Some(path), Some(kept)) = (&self.capture_to, st.kept.take()) else {
            return true;
        };
        match std::fs::write(path, kept) {
            Ok(()) => true,
            Err(e) => {
                line(err, &format!("{path}: {e}"));
                false
            }
        }
    }
}

/// The opener of the radio for a run.
pub(crate) enum Opened {
    Stream(Box<dyn Opener>),
    Packet(Box<dyn PacketOpener>),
}

impl Opened {
    /// Read over the transport kind of the radio.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn read(
        &mut self,
        entry: &RadioEntry,
        options: DriverOptions,
        secret: Option<SecretValue>,
        expected: &Identity,
        mode: ReadMode,
        clock: &mut dyn Clock,
        interrupt: Option<&mut dyn Interrupt>,
        events: &mut Vec<RadioEvent>,
    ) -> std::result::Result<ReadImage, DriverError> {
        match self {
            Opened::Stream(o) => (entry.read)(
                options, secret, expected, mode, &mut **o, clock, interrupt, events,
            ),
            Opened::Packet(o) => (entry.read_packets)(
                options, secret, expected, mode, &mut **o, clock, interrupt, events,
            ),
        }
    }

    /// Read a diagnostic region over the transport kind of the radio.
    pub(crate) fn read_diagnostic(
        &mut self,
        entry: &RadioEntry,
        options: DriverOptions,
        identity: &Identity,
        region: u32,
        clock: &mut dyn Clock,
        events: &mut Vec<RadioEvent>,
    ) -> std::result::Result<DiagnosticBlob, DriverError> {
        match self {
            Opened::Stream(o) => {
                (entry.read_diagnostic)(options, identity, region, &mut **o, clock, events)
            }
            Opened::Packet(o) => {
                (entry.read_diagnostic_packets)(options, identity, region, &mut **o, clock, events)
            }
        }
    }

    /// Read a record over the transport kind of the radio.
    pub(crate) fn read_record(
        &mut self,
        entry: &RadioEntry,
        identity: &Identity,
        id: u32,
        sub: u32,
        clock: &mut dyn Clock,
        events: &mut Vec<RadioEvent>,
    ) -> std::result::Result<RecordBytes, DriverError> {
        match self {
            Opened::Stream(o) => (entry.read_record)(identity, id, sub, &mut **o, clock, events),
            Opened::Packet(o) => {
                (entry.read_record_packets)(identity, id, sub, &mut **o, clock, events)
            }
        }
    }

    /// A file request over the transport kind of the radio.
    pub(crate) fn files(
        &mut self,
        entry: &RadioEntry,
        identity: &Identity,
        request: &rigpack_io::FileRequest,
        clock: &mut dyn Clock,
    ) -> std::result::Result<rigpack_io::FileResult, DriverError> {
        match self {
            Opened::Stream(o) => (entry.files)(identity, request, &mut **o, clock),
            Opened::Packet(o) => (entry.files_packets)(identity, request, &mut **o, clock),
        }
    }

    /// The device-info read over the transport kind of the radio.
    pub(crate) fn device_info(
        &mut self,
        entry: &RadioEntry,
        identity: &Identity,
        include_private: bool,
        clock: &mut dyn Clock,
    ) -> std::result::Result<DeviceInfo, DeviceInfoError> {
        match self {
            Opened::Stream(o) => (entry.device_info)(identity, include_private, &mut **o, clock),
            Opened::Packet(o) => {
                (entry.device_info_packets)(identity, include_private, &mut **o, clock)
            }
        }
    }

    /// Ask the radio who it is over the transport kind of the radio.
    pub(crate) fn identify(
        &mut self,
        entry: &RadioEntry,
        clock: &mut dyn Clock,
        interrupt: Option<&mut dyn Interrupt>,
        events: &mut Vec<RadioEvent>,
    ) -> std::result::Result<Identity, DriverError> {
        match self {
            Opened::Stream(o) => (entry.identify)(&mut **o, clock, interrupt, events),
            Opened::Packet(o) => (entry.identify_packets)(&mut **o, clock, interrupt, events),
        }
    }

    /// Restore (or plan) over the transport kind of the radio.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn restore(
        &mut self,
        entry: &RadioEntry,
        options: DriverOptions,
        file: Vec<u8>,
        items: Vec<(String, Value)>,
        clock: &mut dyn Clock,
        interrupt: Option<&mut dyn Interrupt>,
        events: &mut Vec<RadioEvent>,
    ) -> std::result::Result<RestoreReport, RestoreError> {
        match self {
            Opened::Stream(o) => {
                (entry.restore)(options, file, items, &mut **o, clock, interrupt, events)
            }
            Opened::Packet(o) => {
                (entry.restore_packets)(options, file, items, &mut **o, clock, interrupt, events)
            }
        }
    }

    /// Write (or plan) over the transport kind of the radio.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write(
        &mut self,
        entry: &RadioEntry,
        options: DriverOptions,
        secret: Option<SecretValue>,
        variant_confirmed: bool,
        image: Vec<u8>,
        clock: &mut dyn Clock,
        interrupt: Option<&mut dyn Interrupt>,
        events: &mut Vec<RadioEvent>,
    ) -> std::result::Result<Report, DriverError> {
        match self {
            Opened::Stream(o) => (entry.write)(
                options,
                secret,
                variant_confirmed,
                image,
                &mut **o,
                clock,
                interrupt,
                events,
            ),
            Opened::Packet(o) => (entry.write_packets)(
                options,
                secret,
                variant_confirmed,
                image,
                &mut **o,
                clock,
                interrupt,
                events,
            ),
        }
    }
}

fn refuse(call: &mut Call, entry: &RadioEntry, message: &str) -> u8 {
    line(call.err, &format!("{}: {message}", entry.id));
    NOT_IMPLEMENTED
}

/// The opener of the radio of `entry`: the system's, watched. A packet radio on a build without the USB transport
/// is `Err(2)`, and so is a serial radio without a port (unless `dry`, which opens nothing). A Bluetooth link is
/// always `Err(2)`, dry or not. Nothing is opened here.
pub(crate) fn openers(
    call: &mut Call,
    io: &mut RadioIo,
    entry: &RadioEntry,
    port: Option<&str>,
    watch: &Watch,
    dry: bool,
) -> Result<Opened> {
    let link = entry.link().map_err(|m| refuse(call, entry, &m))?;
    match (link, io.packet.as_mut(), port) {
        (Link::Bluetooth, _, _) => Err(refuse(
            call,
            entry,
            "this pack reaches its radio over a Bluetooth link, and this shell has no Bluetooth transport",
        )),
        (Link::Packet(_), None, _) => Err(refuse(
            call,
            entry,
            "this pack reaches its radio over USB, and this build has no USB transport (the `usb` feature)",
        )),
        (Link::Packet(u), Some(make), _) => {
            let inner: Box<dyn PacketOpener> = if dry { Box::new(NoOpener) } else { make(&u) };
            Ok(Opened::Packet(watch.packet(inner)))
        }
        (Link::Stream(..), _, None) if !dry => {
            Err(refuse(call, entry, "a serial radio needs --port"))
        }
        (Link::Stream(s, flow), _, port) => {
            let inner: Box<dyn Opener> = match (dry, port) {
                (false, Some(p)) => (io.stream)(p, &s, flow),
                _ => Box::new(NoOpener),
            };
            Ok(Opened::Stream(watch.stream(inner)))
        }
    }
}

/// A path that exists may be overwritten only with the force flag: a message and `Err(1)` otherwise.
pub(crate) fn overwrite_ok(call: &mut Call, path: &str, force: bool, flag: &str) -> Result<()> {
    if Path::new(path).exists() && !force {
        line(call.err, &format!("{path} exists; {flag} overwrites it"));
        return Err(FAILED);
    }
    Ok(())
}

/// `identify`.
pub(crate) fn identify(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> u8 {
    match identify_run(call, io, radios) {
        Ok(code) | Err(code) => code,
    }
}

/// The identity read: no backup folder, no write path (ADR 0023). Without `--port` a serial radio uses the one
/// programming port of its pack ([`resolve_port`]); with none or several it is refused with exit 1, and no opener is made.
fn identify_run(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> Result<u8> {
    let v = call.values;
    let entry = pick(call, radios, v.one("radio"), None)?;
    if let Some(c) = v.one("capture") {
        overwrite_ok(call, c, v.flag("force"), "--force")?;
    }
    if let Some(c) = v.one("wire-log") {
        overwrite_ok(call, c, v.flag("force"), "--force")?;
    }
    let port = resolve_port(call, io, entry, FAILED)?;
    let watch = Watch::new(io, v.one("capture"), None).wire_log(call, v.one("wire-log"))?;
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;
    let mut events = Vec::new();
    let result = opened.identify(
        entry,
        &mut *io.clock,
        io.interrupt
            .as_mut()
            .map(|b| &mut **b as &mut dyn rigpack_io::Interrupt),
        &mut events,
    );
    let saved = watch.finish(call.err);
    let identity = match result {
        Ok(i) => i,
        Err(e) => return Ok(run_failed(call, &e, &events, &entry.event_defs())),
    };
    if call.json {
        line(
            call.out,
            &identify_json_with(&identity, &events, &entry.event_defs()).to_string(),
        );
    } else {
        let firmware = match identity.firmware.as_str() {
            "" => "unknown".to_string(),
            f => f.to_string(),
        };
        let size = match identity.size {
            0 => "unknown".to_string(),
            n => n.to_string(),
        };
        line(
            call.out,
            &format!(
                "{}: model {} firmware {firmware} size {size}",
                entry.id, identity.model
            ),
        );
        for l in event_lines_with(&events, &entry.event_defs()) {
            line(call.out, &l);
        }
    }
    Ok(if saved { OK } else { FAILED })
}

const READ_PHASES: &[&str] = &["read"];

/// `read`.
pub(crate) fn read(call: &mut Call, io: &mut RadioIo, name: &str, radios: &[RadioEntry]) -> u8 {
    match read_run(call, io, name, radios) {
        Ok(code) | Err(code) => code,
    }
}

/// The read mode of `--mode` (`plan` without it). An unknown mode is a usage error, before any port is opened.
fn read_mode(call: &mut Call) -> Result<ReadMode> {
    let Some(text) = call.values.one("mode") else {
        return Ok(ReadMode::default());
    };
    ReadMode::parse(text).ok_or_else(|| {
        line(
            call.err,
            &format!(
                "--mode: unknown mode {text:?}; use {}",
                ReadMode::NAMES.join(", ")
            ),
        );
        NOT_IMPLEMENTED
    })
}

/// The plain notice of a radio-started read, before the wait begins: the operator starts the send on the radio. It
/// carries the operator hints of the pack's sequence.
pub(crate) fn radio_started_notice(hints: &[String]) -> String {
    let mut text = String::from(
        "Start the send on the radio now; the read waits for the radio's first frame.",
    );
    for h in hints {
        text.push_str("\n  - ");
        text.push_str(h);
    }
    text
}

fn read_run(call: &mut Call, io: &mut RadioIo, name: &str, radios: &[RadioEntry]) -> Result<u8> {
    let v = call.values;
    let mode = read_mode(call)?;
    let entry = pick(call, radios, v.one("radio"), None)?;
    let model = v.one("model").unwrap_or_default();
    let Some(expected) = entry.expected(model) else {
        line(
            call.err,
            &format!("{}: unknown model code {model:?}", entry.id),
        );
        return Err(NOT_IMPLEMENTED);
    };
    // the run's secret from the one source the caller named, before anything is opened or written
    let hint = entry.unlock_slot(&expected, false).map(|(k, _)| k);
    let secret = crate::secret::take(call, io, hint.as_deref())?;
    let out_path = v.one("out").unwrap_or_default();
    overwrite_ok(call, out_path, v.flag("force"), "--force")?;
    if let Some(c) = v.one("capture") {
        overwrite_ok(call, c, v.flag("force"), "--force")?;
    }
    if let Some(c) = v.one("wire-log") {
        overwrite_ok(call, c, v.flag("force"), "--force")?;
    }
    let port = resolve_port(call, io, entry, NOT_IMPLEMENTED)?;
    let dir = backup_dir::prepare(io, name, v.one("backup-dir")).map_err(|m| {
        line(call.err, &format!("refused: {m}"));
        REFUSED
    })?;
    let watch = Watch::new(
        io,
        v.one("capture"),
        v.flag("progress").then_some((READ_PHASES, expected.size)),
    )
    .wire_log(call, v.one("wire-log"))?;
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;
    let options = DriverOptions {
        backup_dir: Some(dir),
        ..DriverOptions::default()
    };
    if mode == ReadMode::RadioStarted {
        line(
            call.err,
            &radio_started_notice(&entry.radio_started_hints()),
        );
    }
    let mut events = Vec::new();
    let result = opened.read(
        entry,
        options,
        secret,
        &expected,
        mode,
        &mut *io.clock,
        io.interrupt
            .as_mut()
            .map(|b| &mut **b as &mut dyn rigpack_io::Interrupt),
        &mut events,
    );
    let saved = watch.finish(call.err);
    let image = match result {
        Ok(i) => i,
        Err(e) => return Ok(run_failed(call, &e, &events, &entry.event_defs())),
    };
    if let Err(e) = std::fs::write(out_path, &image.image) {
        line(call.err, &format!("{out_path}: {e}"));
        return Ok(FAILED);
    }
    if call.json {
        line(
            call.out,
            &read_json_with(&image, &events, &entry.event_defs()).to_string(),
        );
    } else {
        line(
            call.out,
            &format!(
                "read {} bytes of model {} firmware {} into {out_path}; backup {}",
                image.image.len(),
                image.identity.model,
                image.identity.firmware,
                image.backup.display()
            ),
        );
        for l in event_lines_with(&events, &entry.event_defs()) {
            line(call.out, &l);
        }
    }
    Ok(if saved { OK } else { FAILED })
}

/// For the unit tests: an entry whose link is read from another protocol text than its pack's.
#[cfg(test)]
impl RadioEntry {
    pub(crate) fn with_protocol(mut self, protocol: &'static str) -> RadioEntry {
        self.protocol = protocol;
        self
    }

    /// An entry of the same pack type whose event definitions are `defs` (a pack type that declares an event body).
    pub(crate) fn with_event_defs(
        mut self,
        defs: fn() -> Vec<rigpack_proto::EventDef>,
    ) -> RadioEntry {
        self.event_defs = defs;
        self
    }
}

#[cfg(test)]
#[path = "radio_events_tests.rs"]
mod radio_events_tests;

#[cfg(test)]
mod describe_tests {
    use super::*;
    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_proto::GatePack;

    #[test]
    fn the_entry_stores_the_shared_verdict_glue() {
        static RADIOS: [RadioEntry; 1] = [RadioEntry::of::<TcGate>(|_| None)];
        let frame = [0x54, 0x43, 0x3f, 0x0d, 0x0a];
        assert_eq!(RADIOS[0].id(), TcGate::ID);
        assert_eq!(
            RADIOS[0].describe(&frame).unwrap(),
            rigpack_io::explain::gate_verdicts::<TcGate>(&frame).unwrap()
        );
        assert_eq!(RADIOS[0].describe(&frame).unwrap().0["rule"], "rd_ident");
    }
}
