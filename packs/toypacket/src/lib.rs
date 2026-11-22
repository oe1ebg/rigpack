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
//! This part has the file side only; the protocol side follows. See `docs/PACKS.md`.

use std::sync::OnceLock;

use rigpack_codec::format::walker::Codec;
use rigpack_codec::{embed_spec, CheckRule, FieldType, FieldTypes, Format, Pack, Spec};

mod formats;
pub mod image;
mod rules;
pub mod seal;

pub use formats::{TpContainer, TpImage, IMAGE_MAGIC};
pub use image::IMAGE;
pub use rules::{TpChecksum, TpImageRule};
pub use seal::CONTAINER;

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
                "version.json"
            ]
        )
        .expect("the toypacket spec is valid")
    })
}

static TYPES: [&dyn FieldType; 0] = [];
static FORMATS: [&dyn Format; 2] = [&TpImage, &TpContainer];
static RULES: [&dyn CheckRule; 2] = [&TpImageRule, &TpChecksum];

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
mod tests;
