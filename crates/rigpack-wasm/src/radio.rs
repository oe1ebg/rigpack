//! The radio part of the binding's plain-data core (SPEC R12, G3, R10; ADR 0028 step 2): compile-time radio
//! registration and the session core of rigpack-io for identify, read and write, as plain data.
//!
//! A product hands the binding its radios once, as a static list of [`RadioEntry`]. The only way to make an entry is
//! [`RadioEntry::of`] for one compiled pack type, so an entry's id is `P::ID` and no caller supplies one. A
//! [`RadioSession`] wraps one [`rigpack_io::driver::step::Core`] (identify, read or write, over a stream, a USB packet or a Bluetooth
//! GATT link). The
//! pump in JavaScript answers each step with one event. A step carries the bytes of a gated frame, a gated control or a
//! gated vendor request that the core made, copied out of that value; nothing here takes bytes to send (a write takes
//! the image as the core's input file), and there is no live get or set or rate-search session. Every rule (identity,
//! size, firmware, backup folder, gate) is the core's.
//!
//! The functions work on [`serde_json::Value`] plus one byte buffer, so they run natively in the unit tier; `lib.rs`
//! converts to and from JavaScript objects.

use std::path::PathBuf;
use std::sync::OnceLock;

use rigpack_codec::Kit;
use rigpack_io::backup_dir::Os;
use rigpack_io::driver::step::{Core, Event, GatedControl, Output, Step, StoreFailure};
use rigpack_io::report::{
    exit_of_code, identify_json_with, read_json_with, report_json_with, run_error_json_with,
};
use rigpack_io::{Control, DriverError, DriverOptions, IoError, RadioEvent, ReadImage, Report};
use rigpack_proto::{
    BleReplyKind, BleSettings, BleWriteKind, DriverPack, GatedVendorRequest, Identity, Parity,
    Protocol, ReadMode, TransportSettings, UsbSettings, VendorData, VendorRequest,
};
use serde_json::{json, Value};

use crate::api::BindError;

type Expected = fn(&str) -> Option<Identity>;
type IdentifyFn = fn() -> Core<'static, Identity>;
type ReadFn = fn(&DriverOptions, &Identity, ReadMode) -> Core<'static, ReadImage>;
type WriteFn = fn(&DriverOptions, bool, Vec<u8>) -> Core<'static, Report>;
/// The gate verdicts of `command_describe`: `(read, write)`, the shared glue of `rigpack_io::explain`.
type DescribeFn = fn(&[u8]) -> Result<(Value, Value), String>;

fn identify_of<P: DriverPack + 'static>() -> Core<'static, Identity> {
    rigpack_io::driver::step::identify_interruptible::<P>()
}

fn identify_packets_of<P: DriverPack + 'static>() -> Core<'static, Identity> {
    rigpack_io::driver::step::identify_packets_interruptible::<P>()
}

fn read_of<P: DriverPack + 'static>(
    o: &DriverOptions,
    i: &Identity,
    m: ReadMode,
) -> Core<'static, ReadImage> {
    rigpack_io::driver::step::read_with_interruptible::<P>(o, i, m)
}

fn read_packets_of<P: DriverPack + 'static>(
    o: &DriverOptions,
    i: &Identity,
    m: ReadMode,
) -> Core<'static, ReadImage> {
    rigpack_io::driver::step::read_packets_with_interruptible::<P>(o, i, m)
}

fn write_of<P: DriverPack + 'static>(
    o: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    rigpack_io::driver::step::write_variant_interruptible::<P>(o, variant_confirmed, image)
}

fn write_packets_of<P: DriverPack + 'static>(
    o: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    rigpack_io::driver::step::write_packets_variant_interruptible::<P>(o, variant_confirmed, image)
}

fn identify_gatt_of<P: DriverPack + 'static>() -> Core<'static, Identity> {
    rigpack_io::driver::step::identify_gatt_interruptible::<P>()
}

fn read_gatt_of<P: DriverPack + 'static>(
    o: &DriverOptions,
    i: &Identity,
    m: ReadMode,
) -> Core<'static, ReadImage> {
    rigpack_io::driver::step::read_gatt_with_interruptible::<P>(o, i, m)
}

fn write_gatt_of<P: DriverPack + 'static>(
    o: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    rigpack_io::driver::step::write_gatt_variant_interruptible::<P>(o, variant_confirmed, image)
}

/// One radio of a product. There is no other constructor than [`RadioEntry::of`].
pub struct RadioEntry {
    id: &'static str,
    expected: Expected,
    protocol: &'static str,
    identify: IdentifyFn,
    identify_packets: IdentifyFn,
    identify_gatt: IdentifyFn,
    read: ReadFn,
    read_packets: ReadFn,
    read_gatt: ReadFn,
    write: WriteFn,
    write_packets: WriteFn,
    write_gatt: WriteFn,
    describe: DescribeFn,
    event_defs: fn() -> Vec<rigpack_proto::EventDef>,
}

impl RadioEntry {
    /// The entry of the pack type `P`. `expected` is the pack's function from a model code to the identity a read
    /// expects (the model and the size, no firmware); it is `None` for a code the pack does not know.
    pub const fn of<P: DriverPack + 'static>(expected: Expected) -> RadioEntry {
        RadioEntry {
            id: P::ID,
            expected,
            protocol: P::PROTOCOL,
            identify: identify_of::<P>,
            identify_packets: identify_packets_of::<P>,
            identify_gatt: identify_gatt_of::<P>,
            read: read_of::<P>,
            read_packets: read_packets_of::<P>,
            read_gatt: read_gatt_of::<P>,
            write: write_of::<P>,
            write_packets: write_packets_of::<P>,
            write_gatt: write_gatt_of::<P>,
            describe: rigpack_io::explain::gate_verdicts::<P>,
            event_defs: P::event_defs,
        }
    }

    /// The id of the entry: the id of its pack type.
    pub fn id(&self) -> &'static str {
        self.id
    }

    /// The verdicts of the read and the write gate of this pack type for `frame` under the empty session, for
    /// `command_describe`: the shared glue of `rigpack_io::explain`, read only.
    pub fn describe(&self, frame: &[u8]) -> Result<(Value, Value), String> {
        (self.describe)(frame)
    }
}

/// How a radio is reached.
enum Link {
    Stream(TransportSettings),
    /// A packet link with USB, and with Bluetooth GATT when the pack declares it too.
    Packet(UsbSettings, Option<BleSettings>),
    /// A packet link that is reached only over Bluetooth GATT.
    Gatt(BleSettings),
}

impl RadioEntry {
    fn link(&self) -> Result<Link, BindError> {
        let v: Value = serde_json::from_str(self.protocol)
            .map_err(|e| BindError::internal(format!("{}: {e}", self.id)))?;
        let p = Protocol::from_value(&v)
            .map_err(|e| BindError::internal(format!("{}: {e}", self.id)))?;
        match (p.transport.clone(), p.usb().cloned(), p.ble().cloned()) {
            (Some(t), _, _) => Ok(Link::Stream(t)),
            (None, Some(u), ble) => Ok(Link::Packet(u, ble)),
            (None, None, Some(ble)) => Ok(Link::Gatt(ble)),
            (None, None, None) => Err(BindError::internal(format!(
                "{}: the pack declares no transport",
                self.id
            ))),
        }
    }
}

/// A product's registered radios.
pub struct Registry {
    product: &'static str,
    radios: &'static [RadioEntry],
}

static REGISTRY: OnceLock<Registry> = OnceLock::new();

/// Give the binding the product's name and radios, once. A second, different registration is refused; the same one
/// again changes nothing.
pub fn register(product: &'static str, radios: &'static [RadioEntry]) -> Result<(), String> {
    register_in(&REGISTRY, product, radios)
}

pub(crate) fn register_in(
    cell: &OnceLock<Registry>,
    product: &'static str,
    radios: &'static [RadioEntry],
) -> Result<(), String> {
    let set = cell.get_or_init(|| Registry { product, radios });
    let same = set.product == product
        && set.radios.len() == radios.len()
        && set.radios.iter().zip(radios).all(|(a, b)| a.id == b.id);
    if same {
        Ok(())
    } else {
        Err("the binding already serves other radios".into())
    }
}

/// The `command_describe` verdicts of the registered radio with this pack id (`None` when no entry has it, or no
/// radios were registered): read only, the shared glue of `rigpack_io::explain` through the entry's function.
pub(crate) fn explain_in(
    cell: &OnceLock<Registry>,
    pack: &str,
    frame: &[u8],
) -> Option<Result<(Value, Value), String>> {
    let reg = cell.get()?;
    reg.radios
        .iter()
        .find(|r| r.id == pack)
        .map(|r| r.describe(frame))
}

/// [`explain_in`] on the product's registered radios.
pub(crate) fn explain_registered(
    pack: &str,
    frame: &[u8],
) -> Option<Result<(Value, Value), String>> {
    explain_in(&REGISTRY, pack, frame)
}

fn registry_in(cell: &OnceLock<Registry>) -> Result<&Registry, BindError> {
    cell.get()
        .ok_or_else(|| BindError::internal("the module registered no radios"))
}

fn entry<'a>(reg: &'a Registry, id: &str) -> Result<&'a RadioEntry, BindError> {
    reg.radios.iter().find(|r| r.id == id).ok_or_else(|| {
        let all: Vec<&str> = reg.radios.iter().map(|r| r.id).collect();
        BindError::request(format!(
            "unknown radio {id:?}; this product has: {}",
            all.join(", ")
        ))
    })
}

fn parity(p: Parity) -> &'static str {
    match p {
        Parity::None => "none",
        Parity::Even => "even",
        Parity::Odd => "odd",
    }
}

fn settings_json(t: &TransportSettings) -> Value {
    json!({
        "rate": t.rate,
        "dataBits": t.data_bits,
        "parity": parity(t.parity),
        "stopBits": t.stop_bits,
        "interFrameMs": t.inter_frame_ms,
    })
}

fn usb_json(u: &UsbSettings) -> Value {
    json!({
        "match": {"vendorId": u.device.vendor_id, "productId": u.device.product_id},
        "interface": u.interface,
        "endpointOut": u.endpoint_out,
        "endpointIn": u.endpoint_in,
        "inBufferSize": u.in_buffer_size,
        "inHeaderBytes": u.in_header_bytes,
        "sendTimeoutMs": u.send_timeout_ms,
        "recvTimeoutMs": u.recv_timeout_ms,
        "zeroLengthPackets": u.zero_length_packets,
        "resetOnStart": u.reset_on_start,
    })
}

/// The `ble` object of a packet link: the pack's GATT declaration (ADR 0037).
fn ble_json(b: &BleSettings) -> Value {
    let write = match b.write_kind {
        BleWriteKind::WithResponse => "withResponse",
        BleWriteKind::WithoutResponse => "withoutResponse",
    };
    let reply = match b.reply_kind {
        BleReplyKind::Notify => "notify",
        BleReplyKind::Indicate => "indicate",
    };
    json!({
        "service": b.service,
        "writeCharacteristic": b.write_characteristic,
        "replyCharacteristic": b.reply_characteristic,
        "writeKind": write,
        "replyKind": reply,
        "minMtu": b.min_mtu,
    })
}

/// The product name and its radios: `{product, radios: [{id, link, name, models}]}` (the `RadioDescriptor` of the
/// contract). `link` is `{kind: "stream", serial: {...}}` or `{kind: "packet", usb: {...}}` from the pack's compiled
/// protocol; a packet link of a pack that declares `ble` also has `ble: {...}`, and that of a pack without `usb` has
/// only `ble`. `name` is the display name of the pack of the kit whose id is the radio's id, and `models` lists
/// `{code, name}` from that pack's version data, in spec order (a model without a name shows its code).
pub fn radios() -> Result<Value, BindError> {
    radios_in(&REGISTRY, crate::api::kit()?)
}

pub(crate) fn radios_in(cell: &OnceLock<Registry>, kit: &Kit) -> Result<Value, BindError> {
    let reg = registry_in(cell)?;
    let mut list = Vec::new();
    for r in reg.radios {
        let link = match r.link()? {
            Link::Stream(t) => json!({"kind": "stream", "serial": settings_json(&t)}),
            Link::Packet(u, ble) => {
                let mut link = json!({"kind": "packet", "usb": usb_json(&u)});
                if let Some(b) = ble {
                    link["ble"] = ble_json(&b);
                }
                link
            }
            Link::Gatt(b) => json!({"kind": "packet", "ble": ble_json(&b)}),
        };
        let pack = kit.pack(r.id).ok_or_else(|| {
            BindError::internal(format!("the kit has no pack for the radio {}", r.id))
        })?;
        let models: Vec<Value> = pack
            .spec()
            .info
            .models
            .iter()
            .map(|m| json!({"code": m.code, "name": m.name.as_deref().unwrap_or(&m.code)}))
            .collect();
        list.push(json!({
            "id": r.id,
            "link": link,
            "name": pack.display_name(),
            "models": models,
        }));
    }
    Ok(json!({"product": reg.product, "radios": list}))
}

/// The default backup folder of the registered product (ADR 0022): `<data base>/<product>/backups`, by the OS family of
/// `platform` (a `process.platform` name) and only the three variables that locate the user's folder. The rules live in
/// `rigpack_io::backup_dir`; an unresolvable folder is a request error naming `--backup-dir`'s counterpart.
pub fn default_backup_dir(
    platform: &str,
    home: Option<&str>,
    xdg_data_home: Option<&str>,
    app_data: Option<&str>,
) -> Result<String, BindError> {
    default_backup_dir_in(&REGISTRY, platform, home, xdg_data_home, app_data)
}

pub(crate) fn default_backup_dir_in(
    cell: &OnceLock<Registry>,
    platform: &str,
    home: Option<&str>,
    xdg_data_home: Option<&str>,
    app_data: Option<&str>,
) -> Result<String, BindError> {
    let reg = registry_in(cell)?;
    let var = |name: &str| match name {
        "HOME" => home.map(str::to_owned),
        "XDG_DATA_HOME" => xdg_data_home.map(str::to_owned),
        "APPDATA" => app_data.map(str::to_owned),
        _ => None,
    };
    rigpack_io::backup_dir::default_dir_for(Os::from_platform(platform), reg.product, &var)
        .map_err(BindError::request)
}

enum Run {
    Identify(Core<'static, Identity>),
    Read(Core<'static, ReadImage>),
    Write(Core<'static, Report>),
}

/// One identify, read or write of a registered radio.
pub struct RadioSession {
    run: Option<Run>,
    /// The event definitions of the pack type, for the decoded bodies of the end (ADR 0040, information only).
    defs: Vec<rigpack_proto::EventDef>,
}

/// What a step or an end hands to the pump: a plain object and, for a send, a store or a read result, bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Out {
    pub value: Value,
    /// The bytes of the step (`bytes`), or the image of a read end (`image`).
    pub bytes: Option<(&'static str, Vec<u8>)>,
}

impl RadioSession {
    /// An identify of the registered radio.
    pub fn identify(radio: &str) -> Result<RadioSession, BindError> {
        Self::identify_in(&REGISTRY, radio)
    }

    pub(crate) fn identify_in(
        cell: &OnceLock<Registry>,
        radio: &str,
    ) -> Result<RadioSession, BindError> {
        let e = entry(registry_in(cell)?, radio)?;
        let core = match e.link()? {
            Link::Stream(_) => (e.identify)(),
            Link::Packet(..) => (e.identify_packets)(),
            Link::Gatt(_) => (e.identify_gatt)(),
        };
        Ok(RadioSession {
            run: Some(Run::Identify(core)),
            defs: (e.event_defs)(),
        })
    }

    /// A read of the registered radio of this model code, with the backup folder the caller names (`None` or an
    /// empty name leaves the folder to the core, which then ends with `backup-dir-missing`).
    pub fn read(
        radio: &str,
        model: &str,
        backup_dir: Option<&str>,
    ) -> Result<RadioSession, BindError> {
        Self::read_in(&REGISTRY, radio, model, backup_dir)
    }

    pub(crate) fn read_in(
        cell: &OnceLock<Registry>,
        radio: &str,
        model: &str,
        backup_dir: Option<&str>,
    ) -> Result<RadioSession, BindError> {
        Self::read_mode_in(cell, radio, model, backup_dir, ReadMode::Plan)
    }

    /// [`RadioSession::read`] with the read mode named by the caller: `plan` (the default), `radio-started`, `grown`, `prepared` or `prepared-announced`
    /// (ADR 0032). `None` is `plan`; another text is a request error before anything is made.
    pub fn read_mode(
        radio: &str,
        model: &str,
        backup_dir: Option<&str>,
        mode: Option<&str>,
    ) -> Result<RadioSession, BindError> {
        let mode = match mode {
            None => ReadMode::Plan,
            Some(m) => ReadMode::parse(m).ok_or_else(|| {
                BindError::request(format!(
                    "unknown read mode {m:?}; use {}",
                    ReadMode::NAMES.join(", ")
                ))
            })?,
        };
        Self::read_mode_in(&REGISTRY, radio, model, backup_dir, mode)
    }

    pub(crate) fn read_mode_in(
        cell: &OnceLock<Registry>,
        radio: &str,
        model: &str,
        backup_dir: Option<&str>,
        mode: ReadMode,
    ) -> Result<RadioSession, BindError> {
        let e = entry(registry_in(cell)?, radio)?;
        let identity = (e.expected)(model).ok_or_else(|| {
            BindError::request(format!("unknown model {model:?} for the radio {radio:?}"))
        })?;
        let options = DriverOptions {
            backup_dir: backup_dir.filter(|d| !d.is_empty()).map(PathBuf::from),
            ..DriverOptions::default()
        };
        let core = match e.link()? {
            Link::Stream(_) => (e.read)(&options, &identity, mode),
            Link::Packet(..) => (e.read_packets)(&options, &identity, mode),
            Link::Gatt(_) => (e.read_gatt)(&options, &identity, mode),
        };
        Ok(RadioSession {
            run: Some(Run::Read(core)),
            defs: (e.event_defs)(),
        })
    }

    /// A write of `image` to the registered radio. `live` and `all_blocks` are true only for the boolean true (the
    /// caller decides that); `backup_dir` is the folder the pump named (`None` or an empty name leaves the folder to
    /// the core, which then ends a live write with `backup-dir-missing`). The image is the core's input file: it
    /// holds every rule (pack id, image checks, dry run, folder, backup, identity, size, firmware, policy, gate).
    pub fn write(
        radio: &str,
        image: Vec<u8>,
        live: bool,
        backup_dir: Option<&str>,
        all_blocks: bool,
    ) -> Result<RadioSession, BindError> {
        Self::write_confirming(radio, image, live, backup_dir, all_blocks, false)
    }

    /// [`RadioSession::write`] with the per-write confirmation of a variant difference (P34, ADR 0027): `true` only
    /// for the boolean true (the caller decides that). It lets a model pair the pack declares pass step 5 of this
    /// write and nothing else.
    pub fn write_confirming(
        radio: &str,
        image: Vec<u8>,
        live: bool,
        backup_dir: Option<&str>,
        all_blocks: bool,
        variant_confirmed: bool,
    ) -> Result<RadioSession, BindError> {
        Self::write_sourced(
            radio,
            image,
            live,
            backup_dir,
            all_blocks,
            variant_confirmed,
            false,
            false,
            false,
            Default::default(),
            None,
            None,
        )
    }

    /// [`RadioSession::write_confirming`] with the sources of this run (schema 0.3.14, P33): one snapshot, taken by
    /// the caller before the session starts (`crypto.getRandomValues` and `Date` in a browser or Node, with the
    /// caller's host name and adapter address as values only). `None` is no sources: a live write of a model that
    /// declares generated values is then refused with `generated-source-missing`.
    ///
    /// `allow_unverified` is the explicit per-write flag (P43, ADR 0033 approval (c)): `true` only for the boolean
    /// true. It lets a model that is listed but not verified be written in this run and nothing else; the driver
    /// checks it, the gate never sees it. `clone` is the explicit write kind of this run (P44), off by default; the
    /// driver checks it too and refuses it for a pack that declares no clone parts. `allow_secret_change` is the
    /// explicit per-write flag (P48): it lets an image whose secret bytes differ from the radio's be written in this run,
    /// reaches only the driver's secret guard and the reports, and is never remembered. `operator_values` are the operator
    /// values of this write only (P52): slot key to decimal text, checked by the driver against the slots of the image's
    /// identity before anything is opened, and never remembered. `expected_plan` is the `plan_digest` of the confirmed
    /// dry run (ADR 0044 S2): the driver refuses a live write whose own plan differs, and nothing else reads it.
    #[allow(clippy::too_many_arguments)]
    pub fn write_sourced(
        radio: &str,
        image: Vec<u8>,
        live: bool,
        backup_dir: Option<&str>,
        all_blocks: bool,
        variant_confirmed: bool,
        allow_unverified: bool,
        clone: bool,
        allow_secret_change: bool,
        operator_values: std::collections::BTreeMap<String, String>,
        sources: Option<rigpack_proto::Snapshot>,
        expected_plan: Option<String>,
    ) -> Result<RadioSession, BindError> {
        Self::write_in_confirming(
            &REGISTRY,
            radio,
            image,
            live,
            backup_dir,
            all_blocks,
            variant_confirmed,
            allow_unverified,
            clone,
            allow_secret_change,
            operator_values,
            sources,
            expected_plan,
        )
    }

    #[cfg(test)]
    pub(crate) fn write_in(
        cell: &OnceLock<Registry>,
        radio: &str,
        image: Vec<u8>,
        live: bool,
        backup_dir: Option<&str>,
        all_blocks: bool,
    ) -> Result<RadioSession, BindError> {
        Self::write_in_confirming(
            cell,
            radio,
            image,
            live,
            backup_dir,
            all_blocks,
            false,
            false,
            false,
            false,
            Default::default(),
            None,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn write_in_confirming(
        cell: &OnceLock<Registry>,
        radio: &str,
        image: Vec<u8>,
        live: bool,
        backup_dir: Option<&str>,
        all_blocks: bool,
        variant_confirmed: bool,
        allow_unverified: bool,
        clone: bool,
        allow_secret_change: bool,
        operator_values: std::collections::BTreeMap<String, String>,
        sources: Option<rigpack_proto::Snapshot>,
        expected_plan: Option<String>,
    ) -> Result<RadioSession, BindError> {
        let e = entry(registry_in(cell)?, radio)?;
        let options = DriverOptions {
            live,
            backup_dir: backup_dir.filter(|d| !d.is_empty()).map(PathBuf::from),
            all_blocks,
            allow_unverified,
            clone,
            allow_secret_change,
            operator_values,
            sources,
            expected_plan,
            ..DriverOptions::default()
        };
        let core = match e.link()? {
            Link::Stream(_) => (e.write)(&options, variant_confirmed, image),
            Link::Packet(..) => (e.write_packets)(&options, variant_confirmed, image),
            Link::Gatt(_) => (e.write_gatt)(&options, variant_confirmed, image),
        };
        Ok(RadioSession {
            run: Some(Run::Write(core)),
            defs: (e.event_defs)(),
        })
    }

    /// This session with `secret` as the secret of its run only (ADR 0040 WP-A4): handed to the session core, which
    /// checks it before anything opens, holds it for this run and drops it at the run's end. An identify takes none
    /// (the secret is dropped). The secret is never part of a step, an event, an end or an error.
    pub fn with_secret(mut self, secret: &str) -> RadioSession {
        let secret = rigpack_proto::SecretValue::new(secret);
        self.run = self.run.take().map(|run| match run {
            Run::Read(core) => Run::Read(core.with_secret(secret)),
            Run::Write(core) => Run::Write(core.with_secret(secret)),
            other => other,
        });
        self
    }

    /// The first step (or the end).
    pub fn start(&mut self) -> Out {
        self.advance(None)
    }

    /// The next step (or the end) after `event` (and its `bytes`) answered the last step.
    pub fn step(&mut self, event: &Value, bytes: Option<Vec<u8>>) -> Result<Out, BindError> {
        let event = event_of(event, bytes)?;
        Ok(self.advance(Some(event)))
    }

    fn advance(&mut self, event: Option<Event>) -> Out {
        let defs = &self.defs;
        let Some(run) = self.run.as_mut() else {
            return end_error(
                &DriverError::Io(IoError::Unsupported(
                    "the session core has ended".to_string(),
                )),
                &[],
            );
        };
        // each arm takes the events of a core that ended: its end object carries them (ADR 0037)
        let out = match run {
            Run::Identify(core) => {
                let out = match event {
                    None => core.start(),
                    Some(e) => core.step(e),
                };
                let events = ended_events(core, &out);
                out.map_end(events, |i, events| Out {
                    value: json!({"kind": "end", "ok": true, "result": identify_json_with(&i, events, defs)}),
                    bytes: None,
                })
            }
            Run::Read(core) => {
                let out = match event {
                    None => core.start(),
                    Some(e) => core.step(e),
                };
                let events = ended_events(core, &out);
                out.map_end(events, |r, events| Out {
                    value: json!({"kind": "end", "ok": true, "result": read_json_with(&r, events, defs)}),
                    bytes: Some(("image", r.image)),
                })
            }
            Run::Write(core) => {
                let out = match event {
                    None => core.start(),
                    Some(e) => core.step(e),
                };
                let events = ended_events(core, &out);
                out.map_end(events, |r, events| Out {
                    value: json!({"kind": "end", "ok": true, "result": report_json_with(&r, events, defs)}),
                    bytes: None,
                })
            }
        };
        match out {
            Ended::Step(step) => step_out(step),
            Ended::Done(out) => {
                self.run = None;
                out
            }
            Ended::Failed(e, events) => {
                self.run = None;
                end_error_with(&e, &events, defs)
            }
        }
    }
}

enum Ended {
    Step(Step),
    Done(Out),
    Failed(DriverError, Vec<RadioEvent>),
}

/// The events of a core whose output is its end; none before that.
fn ended_events<T>(core: &mut Core<'static, T>, out: &Output<T>) -> Vec<RadioEvent> {
    match out {
        Output::Step(_) => Vec::new(),
        Output::End(_) => core.take_events(),
    }
}

trait MapEnd<T> {
    fn map_end(self, events: Vec<RadioEvent>, f: impl FnOnce(T, &[RadioEvent]) -> Out) -> Ended;
}

impl<T> MapEnd<T> for Output<T> {
    fn map_end(self, events: Vec<RadioEvent>, f: impl FnOnce(T, &[RadioEvent]) -> Out) -> Ended {
        match self {
            Output::Step(s) => Ended::Step(s),
            Output::End(Ok(t)) => Ended::Done(f(t, &events)),
            Output::End(Err(e)) => Ended::Failed(e, events),
        }
    }
}

/// The end of a session that failed: `{kind: "end", ok: false, error: {code, message, events}, exit}`, `exit` being
/// the shared exit code of the error's code (`rigpack_io::report::exit_of_code`).
pub fn end_error(e: &DriverError, events: &[RadioEvent]) -> Out {
    end_error_with(e, events, &[])
}

/// [`end_error`] with the decoded event bodies of `defs` (information only).
pub(crate) fn end_error_with(
    e: &DriverError,
    events: &[RadioEvent],
    defs: &[rigpack_proto::EventDef],
) -> Out {
    Out {
        value: json!({"kind": "end", "ok": false, "error": run_error_json_with(e, events, defs), "exit": exit_of_code(e.code())}),
        bytes: None,
    }
}

fn path_name(p: rigpack_proto::GatePath) -> &'static str {
    match p {
        rigpack_proto::GatePath::Read => "read",
        rigpack_proto::GatePath::Write => "write",
    }
}

/// The plain form of a control.
pub fn control_json(c: &Control) -> Value {
    match c {
        Control::Line(t) => {
            json!({"kind": "line", "rate": t.rate, "dataBits": t.data_bits, "parity": parity(t.parity),
                   "stopBits": t.stop_bits})
        }
        Control::ModemLines { dtr, rts } => json!({"kind": "modem", "dtr": dtr, "rts": rts}),
        Control::Timeout(ms) => json!({"kind": "timeout", "ms": ms}),
        Control::Reset => json!({"kind": "reset"}),
        Control::Purge => json!({"kind": "purge"}),
    }
}

/// A control from its plain form (for the inert `map` step of a fake, and for the unit tier).
pub fn control_of(v: &Value) -> Result<Control, BindError> {
    let num = |k: &str| {
        v.get(k)
            .and_then(Value::as_u64)
            .ok_or_else(|| BindError::request(format!("control: {k} is not a number")))
    };
    match v.get("kind").and_then(Value::as_str) {
        Some("line") => Ok(Control::Line(TransportSettings {
            rate: num("rate")? as u32,
            data_bits: num("dataBits")? as u8,
            parity: match v.get("parity").and_then(Value::as_str) {
                Some("none") => Parity::None,
                Some("even") => Parity::Even,
                Some("odd") => Parity::Odd,
                _ => return Err(BindError::request("control: unknown parity")),
            },
            stop_bits: num("stopBits")? as u8,
            inter_frame_ms: 0,
        })),
        Some("modem") => Ok(Control::ModemLines {
            dtr: v.get("dtr").and_then(Value::as_bool).unwrap_or(false),
            rts: v.get("rts").and_then(Value::as_bool).unwrap_or(false),
        }),
        Some("timeout") => Ok(Control::Timeout(num("ms")?)),
        Some("reset") => Ok(Control::Reset),
        Some("purge") => Ok(Control::Purge),
        _ => Err(BindError::request("control: unknown kind")),
    }
}

fn vendor_json(r: &GatedVendorRequest) -> (Value, Option<Vec<u8>>) {
    let mut v = json!({"kind": "vendor", "request": r.request(), "value": r.value(), "index": r.index(),
                       "path": path_name(r.path())});
    match r.data() {
        VendorData::Out(d) => {
            v["direction"] = json!("out");
            (v, Some(d.clone()))
        }
        VendorData::In(n) => {
            v["direction"] = json!("in");
            v["length"] = json!(n);
            (v, None)
        }
    }
}

fn step_out(step: Step) -> Out {
    let plain = |value| Out { value, bytes: None };
    match step {
        Step::Folder(p) => plain(json!({"kind": "folder", "path": p.display().to_string()})),
        Step::Open { receive } => plain(json!({"kind": "open", "receive": receive})),
        Step::Sleep(ms) => plain(json!({"kind": "sleep", "ms": ms})),
        Step::Clock => plain(json!({"kind": "clock"})),
        Step::Send { frame, not_before } => {
            let value =
                json!({"kind": "send", "notBefore": not_before, "path": path_name(frame.path())});
            let bytes = frame.bytes().to_vec();
            #[cfg(feature = "fake-radios")]
            crate::fake::stash(frame);
            Out {
                value,
                bytes: Some(("bytes", bytes)),
            }
        }
        Step::Receive { deadline } => plain(json!({"kind": "receive", "deadline": deadline})),
        Step::Map(c) => plain(json!({"kind": "map", "control": control_json(&c)})),
        Step::Control(g) => {
            plain(json!({"kind": "control", "control": control_json(&g_control(g))}))
        }
        Step::Vendor(g) => {
            let (value, bytes) = vendor_json(&g);
            Out {
                value,
                bytes: bytes.map(|b| ("bytes", b)),
            }
        }
        Step::Store { path, bytes } => Out {
            value: json!({"kind": "store", "path": path.display().to_string()}),
            bytes: Some(("bytes", bytes)),
        },
        Step::Progress(p) => plain(
            json!({"kind": "progress", "session": p.session, "step": p.step,
                                          "done": p.done, "total": p.total}),
        ),
    }
}

fn g_control(g: GatedControl) -> Control {
    g.into_control()
}

fn request_of(v: &Value) -> Result<VendorRequest, BindError> {
    let num = |k: &str| {
        v.get(k)
            .and_then(Value::as_u64)
            .ok_or_else(|| BindError::request(format!("event: request.{k} is not a number")))
    };
    let (request, value, index) = (
        num("request")? as u8,
        num("value")? as u16,
        num("index")? as u16,
    );
    match v.get("direction").and_then(Value::as_str) {
        Some("in") => Ok(VendorRequest::read(
            request,
            value,
            index,
            num("length")? as u16,
        )),
        Some("out") => {
            let data = v
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| BindError::request("event: request.data is not a list"))?
                .iter()
                .map(|b| b.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect::<Option<Vec<u8>>>()
                .ok_or_else(|| BindError::request("event: request.data holds a non-byte"))?;
            Ok(VendorRequest::out(request, value, index, data))
        }
        _ => Err(BindError::request(
            "event: request.direction is not in or out",
        )),
    }
}

fn io_error(v: &Value) -> IoError {
    let message = v
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("the transport failed")
        .to_owned();
    match v.get("reason").and_then(Value::as_str) {
        Some("timeout") => IoError::Timeout,
        Some("disconnected") => IoError::Disconnected,
        Some("unsupported") => IoError::Unsupported(message),
        _ => IoError::Io {
            operation: v
                .get("operation")
                .and_then(Value::as_str)
                .unwrap_or("transport")
                .to_owned(),
            source: std::io::Error::other(message),
        },
    }
}

/// An event from its plain form (`kind` and the fields of the table in `rigpack_io::driver::step`) and the bytes of a
/// `received` event. A malformed object is a request error.
pub fn event_of(v: &Value, bytes: Option<Vec<u8>>) -> Result<Event, BindError> {
    let kind = v
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| BindError::request("event: no kind"))?;
    let now = || {
        v.get("now")
            .and_then(Value::as_u64)
            .ok_or_else(|| BindError::request("event: now is not a number"))
    };
    Ok(match kind {
        "folder" => Event::Folder {
            usable: v
                .get("usable")
                .and_then(Value::as_bool)
                .ok_or_else(|| BindError::request("event: usable is not a boolean"))?,
        },
        "opened" => Event::Opened,
        "slept" => Event::Slept,
        "tick" => Event::Tick { now: now()? },
        "sent" => Event::Sent { now: now()? },
        "received" => Event::Received {
            bytes: bytes.ok_or_else(|| BindError::request("event: received has no bytes"))?,
            now: now()?,
        },
        "requests" => Event::Requests(
            v.get("requests")
                .and_then(Value::as_array)
                .ok_or_else(|| BindError::request("event: requests is not a list"))?
                .iter()
                .map(request_of)
                .collect::<Result<Vec<_>, _>>()?,
        ),
        "applied" => Event::Applied,
        "stored" => Event::Stored,
        "storeFailed" => Event::StoreFailed(match v.get("reason").and_then(Value::as_str) {
            Some("different") => StoreFailure::Different,
            Some("io") => StoreFailure::Io(std::io::Error::other(
                v.get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("the file was not stored")
                    .to_owned(),
            )),
            _ => {
                return Err(BindError::request(
                    "event: storeFailed reason is not different or io",
                ))
            }
        }),
        "noted" => Event::Noted,
        "interrupted" => Event::Interrupted,
        "disconnected" => Event::Disconnected,
        "failed" => Event::Failed(io_error(v)),
        other => return Err(BindError::request(format!("event: unknown kind {other:?}"))),
    })
}

/// The names of every step kind and every event kind (for the exhaustive unit tests).
pub const STEP_KINDS: [&str; 11] = [
    "folder", "open", "sleep", "clock", "send", "receive", "map", "control", "vendor", "store",
    "progress",
];

#[cfg(test)]
#[path = "radio_tests.rs"]
mod tests;
