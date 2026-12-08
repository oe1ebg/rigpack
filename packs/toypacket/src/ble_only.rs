//! The Bluetooth-only variant of toypacket (SPEC R11): the made-up TP-1 reached over Bluetooth GATT and nothing else.
//! Everything in it is synthetic and describes no real radio.
//!
//! [`TpBleGate`] is toypacket's gate pack type under its own id, with toypacket's protocol without `usb`. The protocol
//! and the spec files are derived at build time (`build.rs`); what the radio does is [`TpGate`]'s. The pack
//! [`ToyPacketBle`] has its own format names, so a kit can hold it beside toypacket. Its formats match no file: a file
//! of this radio is a toypacket file, and detection stays unambiguous.

use std::sync::OnceLock;

use rigpack_codec::format::Format;
use rigpack_codec::{Detected, Document, FieldType, ImportOptions, Pack, Parsed};
use rigpack_proto::{
    ApprovedImage, DeviceInfoDecl, DiagnosticDecl, DriverPack, FileDecl, FileName, GatePack,
    GeneratedValues, Identity, Machine, ModelAccess, OperatorSlot, OperatorValues, ProtoError,
    Readback, RecordDecl, Refinement, RequestWrite, Resolver, Session,
};
use rigpack_spec::{Error, Region, Result, Spec};

use crate::gate::TpGate;

/// The gate pack type of the Bluetooth-only variant.
pub struct TpBleGate;

impl GatePack for TpBleGate {
    const ID: &'static str = "toypacketble";
    const PROTOCOL: &'static str =
        include_str!(concat!(env!("OUT_DIR"), "/ble_only/protocol.json"));
    const REFINEMENTS: &'static [Refinement] = <TpGate as GatePack>::REFINEMENTS;
    const RESOLVERS: &'static [Resolver] = <TpGate as GatePack>::RESOLVERS;
}

impl DriverPack for TpBleGate {
    fn identity(image: &[u8]) -> Option<Identity> {
        <TpGate as DriverPack>::identity(image)
    }

    fn model_access(model: &str) -> ModelAccess {
        <TpGate as DriverPack>::model_access(model)
    }

    fn readback(identity: &Identity) -> Readback {
        <TpGate as DriverPack>::readback(identity)
    }

    fn generated(identity: &Identity) -> GeneratedValues {
        <TpGate as DriverPack>::generated(identity)
    }

    fn read_machine(identity: &Identity) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::read_machine(identity)
    }

    fn growing_machine(identity: &Identity) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::growing_machine(identity)
    }

    fn diagnostic_machine(region: u32) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::diagnostic_machine(region)
    }

    fn record_machine(id: u32, sub: u32) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::record_machine(id, sub)
    }

    fn diagnostic_decl() -> Option<DiagnosticDecl> {
        <TpGate as DriverPack>::diagnostic_decl()
    }

    fn files_list_machine() -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::files_list_machine()
    }

    fn files_export_machine(
        index: usize,
    ) -> std::result::Result<(Box<dyn Machine>, FileName), ProtoError> {
        <TpGate as DriverPack>::files_export_machine(index)
    }

    fn file_decl() -> Option<FileDecl> {
        <TpGate as DriverPack>::file_decl()
    }

    fn record_decl() -> Option<RecordDecl> {
        <TpGate as DriverPack>::record_decl()
    }

    fn device_info_decl() -> Option<DeviceInfoDecl> {
        <TpGate as DriverPack>::device_info_decl()
    }

    fn grown_identity(image: &[u8]) -> Option<Identity> {
        <TpGate as DriverPack>::grown_identity(image)
    }

    fn request_write(identity: &Identity) -> Option<RequestWrite> {
        <TpGate as DriverPack>::request_write(identity)
    }

    fn operator_slots(identity: &Identity) -> Vec<OperatorSlot> {
        <TpGate as DriverPack>::operator_slots(identity)
    }

    fn write_machine_with(
        identity: &Identity,
        image: ApprovedImage,
        values: &OperatorValues,
    ) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::write_machine_with(identity, image, values)
    }

    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::write_machine(identity, image)
    }

    fn session(identity: &Identity) -> Session<'_> {
        <TpGate as DriverPack>::session(identity)
    }

    fn regions(identity: &Identity) -> &'static [Region] {
        <TpGate as DriverPack>::regions(identity)
    }

    fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
        <TpGate as DriverPack>::announced(frame)
    }

    fn live_get_machine(
        identity: &Identity,
        keys: &[&str],
    ) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::live_get_machine(identity, keys)
    }

    fn live_set_machine(
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::live_set_machine(identity, pairs)
    }

    fn live_set_frames(
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> std::result::Result<Vec<Vec<u8>>, ProtoError> {
        <TpGate as DriverPack>::live_set_frames(identity, pairs)
    }

    fn identify_machine() -> std::result::Result<Box<dyn Machine>, ProtoError> {
        <TpGate as DriverPack>::identify_machine()
    }
}

/// The spec of the variant pack, built once from toypacket's dictionaries and the ones derived from them.
pub fn tp_ble_spec() -> &'static Spec {
    const FILES: &[(&str, &str)] = &[
        (
            "fields.json",
            include_str!(concat!(env!("OUT_DIR"), "/ble_only/fields.json")),
        ),
        ("enums.json", include_str!("../spec/enums.json")),
        (
            "undecoded.json",
            include_str!(concat!(env!("OUT_DIR"), "/ble_only/undecoded.json")),
        ),
        (
            "check.json",
            include_str!(concat!(env!("OUT_DIR"), "/ble_only/check.json")),
        ),
        ("version.json", include_str!("../spec/version.json")),
        (
            "protocol.json",
            include_str!(concat!(env!("OUT_DIR"), "/ble_only/pack_protocol.json")),
        ),
    ];
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| Spec::new(FILES).expect("the toypacketble spec is valid"))
}

/// A format of the variant: a name in its spec that no file matches.
pub struct TpBleFormat(&'static str);

impl TpBleFormat {
    fn no_files(&self) -> Error {
        Error::Document(format!(
            "{} has no files: use the formats of toypacket",
            self.0
        ))
    }
}

impl Format for TpBleFormat {
    fn key(&self) -> &'static str {
        self.0
    }

    fn detect(&self, _bytes: &[u8]) -> Option<Detected> {
        None
    }

    fn parse(&self, _d: Detected, _bytes: &[u8]) -> Result<Parsed> {
        Err(self.no_files())
    }

    fn import(&self, _doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Err(self.no_files())
    }
}

static FORMATS: [&dyn Format; 5] = [
    &TpBleFormat("tpble_image"),
    &TpBleFormat("tpble_container"),
    &TpBleFormat("tpble_sealed"),
    &TpBleFormat("tpble_named"),
    &TpBleFormat("tpble_masked"),
];
static TYPES: [&dyn FieldType; 0] = [];

/// The variant pack.
pub struct ToyPacketBle;

/// The variant pack as a static value, for a kit.
pub static TOYPACKET_BLE: ToyPacketBle = ToyPacketBle;

impl Pack for ToyPacketBle {
    fn id(&self) -> &'static str {
        <TpBleGate as GatePack>::ID
    }

    fn display_name(&self) -> &'static str {
        "TP-1 BLE (toypacketble, synthetic)"
    }

    fn spec(&self) -> &'static Spec {
        tp_ble_spec()
    }

    fn formats(&self) -> &'static [&'static dyn Format] {
        &FORMATS
    }

    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        &TYPES
    }
}

#[cfg(test)]
#[path = "ble_only_tests.rs"]
mod tests;
