//! `toyclone`: a synthetic pack of the kit (SPEC R11). The radio "TC-1" is made up: its image layouts, its container
//! and every value in them are invented for the kit's tests and documentation. They describe no real radio.
//!
//! The pack is the reference for the ADR 0008 interface: a [`Pack`] with a spec embedded by `embed_spec!`, two
//! [`Format`]s, one pack [`FieldType`] (`tc_digits`) and four [`CheckRule`]s. See `docs/PACKS.md`.
//!
//! * `tc_image`: the raw image. Layout `a` (1734 bytes, 16-byte channel records) or `b` (3334 bytes, 32-byte
//!   records with more fields); the model code in the header selects the layout.
//! * `proto`: the made-up serial protocol (a block clone and live get and set) as machines of `rigpack-proto`,
//!   defined once in `spec/protocol.json`, each behind the gate of its path; a write goes through the image policy.
//! * `gate`: the gate pack type [`gate::TcGate`]: the rules and the image policy of `spec/protocol.json`, one
//!   refinement (backlight codes) and one resolver (the vendor bytes of the backup's layout).
//! * `driver`: the pack as a [`rigpack_proto::DriverPack`] for the driver of `rigpack-io` (identity, machine
//!   factories, gate session, regions).
//! * `fake_radio`: a stateful, sans-IO fake TC-1 for the driver's tests, with error injection.
//! * `tc_zones` (`.tcz`): a header with a region code and three zones whose values are coded by that code
//!   (`value_select`, fields schema 0.1.16).
//! * `tc_container` (`.tcx`): a header (magic `TOYC`, container version, model code, tool version), a 192-byte
//!   blob, the embedded image and a u16 sum.

use std::sync::OnceLock;

use rigpack_codec::format::walker::Codec;
use rigpack_codec::{embed_spec, CheckRule, FieldType, FieldTypes, Format, Pack, PackOption, Spec};

pub mod diag;
mod digits;
pub mod driver;
pub mod fake_radio;
mod formats;
pub mod gate;
pub mod image;
pub mod notes_file;
pub mod proto;
mod region;
mod rules;

pub use digits::TcDigits;
pub use formats::{
    banner_image_base, container_sum, image_base, layout_of, resolve_layout, TcBanner,
    TcBannerRule, TcContainer, TcImage, TcLinked, TcLinkedCopy, TcLinks, TcZones, BANNER,
    CONTAINER, CONTAINER_STATE_AT, IMAGE, LINKED, STATE_RADIO_READ, ZONES,
};
pub use notes_file::{TcNotes, NOTES, NOTES_ATTRIBUTE};
pub use rules::{TcAccounting, TcBitmap, TcChecksum, TcCopy, TcLoadLength};

/// The id of the pack.
pub const PACK_ID: &str = "toyclone";
/// The radio the pack describes (made up).
pub const RADIO: &str = "TC-1";

/// The spec of the pack, built once from the embedded dictionaries.
pub fn toyclone_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        embed_spec!(
            "../spec",
            [
                "fields.json",
                "enums.json",
                "undecoded.json",
                "check.json",
                "conversion.json",
                "normalisation.json",
                "version.json",
                "protocol.json"
            ]
        )
        .expect("the toyclone spec is valid")
    })
}

static TYPES: [&dyn FieldType; 1] = [&TcDigits];
static FORMATS: [&dyn Format; 6] = [
    &TcImage,
    &TcContainer,
    &TcBanner,
    &TcLinked,
    &TcNotes,
    &TcZones,
];
static RULES: [&dyn CheckRule; 8] = [
    &TcAccounting,
    &TcCopy,
    &TcChecksum,
    &TcLoadLength,
    &TcBitmap,
    &TcBannerRule,
    &TcLinkedCopy,
    &TcLinks,
];

/// The codec of the pack: its spec and its field type.
pub fn toyclone_codec() -> Codec<'static> {
    Codec::new(toyclone_spec(), FieldTypes::new(&TYPES))
}

/// The pack.
pub struct ToyClone;

/// The pack as a static value, for `Kit::new(&[&TOYCLONE])`.
pub static TOYCLONE: ToyClone = ToyClone;

impl Pack for ToyClone {
    fn id(&self) -> &'static str {
        PACK_ID
    }

    fn display_name(&self) -> &'static str {
        "TC-1 (toyclone, synthetic)"
    }

    fn spec(&self) -> &'static Spec {
        toyclone_spec()
    }

    fn formats(&self) -> &'static [&'static dyn Format] {
        &FORMATS
    }

    fn options(&self) -> &'static [PackOption] {
        &region::OPTIONS
    }

    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        &TYPES
    }

    fn check_rules(&self) -> &'static [&'static dyn CheckRule] {
        &RULES
    }
}

#[cfg(test)]
mod notes_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod live_set_tests;

#[cfg(test)]
mod restore_tests;
