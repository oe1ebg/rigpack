//! `toypacket`: the second synthetic pack of the kit (SPEC R11). The radio "TP-1" is made up: its image, its container
//! and every value in them are invented for the kit's tests and documentation. They describe no real radio.
//!
//! Where toyclone has fixed layouts, toypacket's image starts with a directory of tables whose offsets, record sizes
//! and record counts are read at run time (capability F5). The pack hands them to the codec through
//! [`Format::regions`] and `Codec::decode_record_sized` / `encode_record_sized`.
//!
//! * `tp_image`: the raw image: a 32-byte header, a directory, then the tables (`channels`, `zones`, `settings`).
//! * `tp_container` (`.tpc`): a plain header, then the image compressed with a made-up run-length scheme that has one
//!   canonical encoding (F4) and XORed with a repeating key (F3). A stream that is valid but not canonical keeps
//!   its bytes in the lossless document, so a build gives the file back.
//!
//! * `tp_named` (`.tpn`): groups and members whose group is named by position. `tp_masked` (`.tpk`): a settings record
//!   whose text and secret are stored masked with a seed beside each (keyed masking, schema 0.1.13).
//!   `tp_dual` (`.tpd`): a settings record with prefixed and grouped doc_keys and a list whose record a second region
//!   stores too (ADR 0057). `tp_numbered` (`.tpq`): six places numbered 1 to 6 whose number the format gives each entry
//!   through the `id_key` of the table (ADR 0059).
//!
//! The radio side is a packet protocol over USB (`spec/protocol.json`, schema 0.3.1, no serial transport):
//!
//! * [`proto`]: the frames and the sans-IO machines (`read_image`, `read_entries`, `write_image`).
//! * [`gate`]: [`TpGate`], the compiled-in gate pack type: rules, image policy and one resolver.
//! * [`driver`]: `DriverPack` for [`TpGate`], the image approval and the session gate.
//! * [`fake_radio`]: a stateful, sans-IO fake TP-1 with error injection.
//!
//! [`ble_only`] is a variant of the pack that is reached only over Bluetooth GATT: its own id and format names, and a
//! protocol derived from this one without `usb`.
//!
//! See `docs/PACKS.md`.

use std::sync::OnceLock;

use rigpack_codec::check::accounting::ByteAccounting;
use rigpack_codec::format::walker::Codec;
use rigpack_codec::{embed_spec, CheckRule, FieldType, FieldTypes, Format, Pack, Spec};

pub mod ble_only;
pub mod driver;
pub mod dual;
pub mod fake_radio;
mod formats;
pub mod gate;
pub mod image;
pub mod masked;
pub mod named;
pub mod numbered;
pub mod proto;
mod rules;
pub mod seal;

pub use ble_only::{ToyPacketBle, TpBleGate, TOYPACKET_BLE};
pub use dual::{TpDual, DUAL, DUAL_MAGIC};
pub use formats::{TpContainer, TpImage, TpSealed, IMAGE_MAGIC};
pub use gate::TpGate;
pub use image::IMAGE;
pub use masked::{TpMasked, MASKED, MASKED_MAGIC};
pub use named::{TpNamed, NAMED, NAMED_MAGIC};
pub use numbered::{TpNumbered, NUMBERED, NUMBERED_MAGIC};
pub use rules::{TpChecksum, TpImageRule};
pub use seal::{TpSealedRule, CONTAINER, SEALED};

/// The id of the pack.
pub const PACK_ID: &str = "toypacket";
/// The radio the pack describes (made up).
pub const RADIO: &str = "TP-1";

/// The spec of the pack, built once from the embedded dictionaries.
pub fn tp_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        embed_spec!(
            "../spec",
            [
                "fields.json",
                "enums.json",
                "undecoded.json",
                "check.json",
                "version.json",
                "protocol.json"
            ]
        )
        .expect("the toypacket spec is valid")
    })
}

static TYPES: [&dyn FieldType; 0] = [];
static FORMATS: [&dyn Format; 7] = [
    &TpImage,
    &TpContainer,
    &TpSealed,
    &TpNamed,
    &TpMasked,
    &TpDual,
    &TpNumbered,
];
static RULES: [&dyn CheckRule; 4] = [&TpImageRule, &ByteAccounting, &TpChecksum, &TpSealedRule];

/// The codec of the pack: its spec (no pack field types).
pub fn tp_codec() -> Codec<'static> {
    Codec::new(tp_spec(), FieldTypes::new(&TYPES))
}

/// The pack.
pub struct ToyPacket;

/// The pack as a static value, for `Kit::new(&[&TOYPACKET])`.
pub static TOYPACKET: ToyPacket = ToyPacket;

impl Pack for ToyPacket {
    fn id(&self) -> &'static str {
        PACK_ID
    }

    fn display_name(&self) -> &'static str {
        "TP-1 (toypacket, synthetic)"
    }

    fn spec(&self) -> &'static Spec {
        tp_spec()
    }

    fn formats(&self) -> &'static [&'static dyn Format] {
        &FORMATS
    }

    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        &TYPES
    }

    fn check_rules(&self) -> &'static [&'static dyn CheckRule] {
        &RULES
    }
}

#[cfg(test)]
mod radio_tests;
#[cfg(test)]
mod tests;
