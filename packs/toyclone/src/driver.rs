//! The TC-1 as a [`DriverPack`] (ADR 0014): what the radio-neutral driver of `rigpack-io` needs from this pack.
//!
//! * The identity of an image: the model code and the firmware of its header, and the size of the model's layout.
//!   An image without the magic or with a model code the spec does not list has none.
//! * The read machine is [`crate::proto::clone_read`]; the write machine is the `clone_write` sequence over an
//!   [`ApprovedImage`]. The protocol has one block plan (layout `a`): a radio of layout `b` is read with it, so its
//!   backup has the plan's size, and the driver's size check refuses the write.
//! * The gate session targets the identity's model and caps block addresses with the session bound `image_length`
//!   (the image size of the block plan).
//! * The regions are those of the identity's layout of `tc_image` (the spare region of layout `a` has a volatile
//!   range).
//! * The live machines are the `live_get` and `live_set` sequences ([`crate::proto::live_get`], [`crate::proto::live_set`],
//!   ADR 0017).
//! * The probe machine of the rate search is [`crate::proto::probe`] (the ident of the `probe` sequence).
//! * The identify machine (ADR 0023) runs the ident and the variant query and nothing else: a block read names the
//!   session bound `image_length`, which the empty session of an identify lacks, so its gate would refuse it. The
//!   generation 1 ident answer names the model only, so the identity has the model, the firmware `""` (unknown) and the
//!   size of the model's layout; the generation 2 answer names the firmware too.
//! * Two generations (schema 0.3.11, capability P29): firmware from 2.00 on is generation 2, which has its own ident
//!   request and end frame (the `clone_read_g2` and `clone_write_g2` sequences). The generation of an identity picks the
//!   machines and the gate target: the model code in generation 1, the model code and `/2` in generation 2. The entries
//!   of `protocol.json` that carry such targets are the only rules of a generation. The minimum firmware is 0.90.
//! * Read-back declarations (schema 0.3.13, capability P32): masks and commit-rewritten ranges of `TC1A`, a secret view
//!   and a drift check of the made-up model `TC1E` (layout a, read only: no write-set rule names it). The pack hands
//!   them to the driver ([`DriverPack::readback`]).
//! * One declared variant pair (schema 0.3.12, capability P34): `TC1A` and the made-up model `TC1D`, which share layout
//!   a and its size and differ only in the made-up variant fields of the protocol's `variant_set`. The pack hands that
//!   set to the driver ([`DriverPack::variants`]); nothing else declares a pair.
//! * Two declared model-compatibility pairs (schema 0.3.25, capability P45): the image model `TC1E` to the radio model
//!   `TC1A` (write as is) and `TC1F` to `TC1A` (convert by the rule `image_scaled`, `offset_scale` 1), all in layout a,
//!   with the model code of the image header as the one model-string position. The pack hands the set to the driver
//!   ([`DriverPack::compat`]) and runs the named rule over the radio's backup ([`DriverPack::convert_image`]).
//! * One declared radio-owned set and the parts of the write kind `clone` (schema 0.3.26, capability P44): a radio
//!   whose backup carries the made-up build number 1337 owns the reserved trailer bytes and parts of the first channel
//!   record, and a clone write also takes the spare bytes and two nibbles of the second channel record. The pack hands
//!   the declaration to the driver ([`DriverPack::radio_owned`]).

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rigpack_codec::{ConvertBase, Kit};

use rigpack_proto::{
    ApprovedImage, Choice, CompatSet, DriverPack, Identity, LiveSetOptions, Machine, ProtoError,
    RadioOwned, Readback, Restore, SequenceKind, Session, VariantSet,
};
use rigpack_spec::Region;

use crate::gate::TcGate;
use crate::proto::{
    clone_read, clone_read_g2, clone_read_radio_started, clone_write, clone_write_g2,
    identify_machine, live_get, live_set, probe, protocol, IMAGE_LENGTH,
};
use crate::{layout_of, toyclone_spec, IMAGE};

/// The text of a header field of the image, if the bytes hold it.
fn header_text<'a>(image: &'a [u8], key: &str) -> Option<&'a str> {
    let f = toyclone_spec().field(key)?;
    std::str::from_utf8(image.get(f.offset..f.offset + f.size)?).ok()
}

/// The identity of a TC-1 image: model code, firmware (without its padding) and the size of the model's layout.
pub fn identity(image: &[u8]) -> Option<Identity> {
    let spec = toyclone_spec();
    layout_of(spec, IMAGE, image)?;
    let model = header_text(image, "tc.header.model_code")?;
    let layout = spec
        .format(IMAGE)?
        .layouts
        .iter()
        .find(|l| l.models.iter().any(|m| m == model))?;
    let firmware = header_text(image, "tc.header.firmware")?;
    Some(Identity {
        model: model.to_string(),
        firmware: firmware.trim_end().to_string(),
        size: layout.size,
    })
}

/// The identity a read expects of a radio of the model code `model`: the model, no firmware (a read reports the
/// firmware, it does not compare it) and the size of the model's layout. A code the spec does not list has none.
pub fn expected_identity(model: &str) -> Option<Identity> {
    let layout = toyclone_spec()
        .format(IMAGE)?
        .layouts
        .iter()
        .find(|l| l.models.iter().any(|m| m == model))?;
    Some(Identity {
        model: model.to_string(),
        firmware: String::new(),
        size: layout.size,
    })
}

/// The regions of every layout of `tc_image`, by layout name, sorted by offset.
fn layouts() -> &'static BTreeMap<String, Vec<Region>> {
    static R: OnceLock<BTreeMap<String, Vec<Region>>> = OnceLock::new();
    R.get_or_init(|| {
        let spec = toyclone_spec();
        spec.format(IMAGE)
            .map(|f| f.layouts.as_slice())
            .unwrap_or_default()
            .iter()
            .map(|l| {
                let mut v: Vec<Region> = spec.regions_of(IMAGE, &l.name).cloned().collect();
                v.sort_by_key(|r| r.offset);
                (l.name.clone(), v)
            })
            .collect()
    })
}

/// The regions of the layout of a model (none for a model the spec does not list).
pub fn regions_of_model(model: &str) -> &'static [Region] {
    let spec = toyclone_spec();
    spec.format(IMAGE)
        .and_then(|f| {
            f.layouts
                .iter()
                .find(|l| l.models.iter().any(|m| m == model))
        })
        .and_then(|l| layouts().get(&l.name))
        .map_or(&[], Vec::as_slice)
}

/// The session bounds of every toyclone driver session: `image_length` is the image size of the block plan.
fn bounds() -> &'static [(&'static str, u64)] {
    static B: OnceLock<[(&'static str, u64); 1]> = OnceLock::new();
    B.get_or_init(|| {
        let size = protocol().block_plan().map_or(0, |p| p.image_size as u64);
        [(IMAGE_LENGTH, size)]
    })
}

/// The write machine of the `clone_write` sequence over an approved image.
fn write_machine(image: ApprovedImage) -> Result<Box<dyn Machine>, ProtoError> {
    clone_write(image).map(|m| Box::new(m) as _)
}

/// The identify machine of the TC-1 (ADR 0023): the ident of the probe sequence, answered `TCOK TC1A` (no firmware) or
/// `TCOK2 <model> <firmware>`, and the variant query for the models the protocol declares (schema 0.3.11).
pub fn identify() -> Result<Box<dyn Machine>, ProtoError> {
    identify_machine().map(|m| Box::new(m) as _)
}

/// The key of the generation a firmware selects, or the refusal of a firmware below the minimum. A protocol that
/// declares generations always yields one for a firmware at or above the minimum.
fn generation_key(identity: &Identity) -> Result<&'static str, ProtoError> {
    match protocol().generations().choose(&identity.firmware) {
        Choice::Generation(g) if g.key == "g2" => Ok("g2"),
        Choice::Generation(_) => Ok("g1"),
        Choice::BelowMinimum(minimum) => Err(ProtoError::Spec {
            step: "generations".to_string(),
            message: format!(
                "the firmware {:?} is below the minimum {minimum}",
                identity.firmware
            ),
        }),
        Choice::None => Ok("g1"),
    }
}

/// The gate targets of generation 2 sessions: the model code of the identity with the suffix of its generation. The
/// `targets` of the generation 2 entries of `protocol.json` list them.
const TARGETS_G2: [(&str, &str); 4] = [
    ("TC1A", "TC1A/2"),
    ("TC1B", "TC1B/2"),
    ("TC1C", "TC1C/2"),
    ("TC1F", "TC1F/2"),
];

/// The gate target of a session of `identity`: the model code in generation 1, the model code with `/2` in generation 2.
/// A model that has no generation 2 target keeps its model code, so no generation 2 entry admits it.
fn target_of(identity: &Identity) -> &str {
    match generation_key(identity) {
        Ok("g2") => TARGETS_G2
            .iter()
            .find(|(m, _)| *m == identity.model)
            .map_or(identity.model.as_str(), |(_, t)| t),
        _ => identity.model.as_str(),
    }
}

impl DriverPack for TcGate {
    fn identity(image: &[u8]) -> Option<Identity> {
        identity(image)
    }

    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        protocol()
            .model_access()
            .access(model, toyclone_spec().model_status(model))
    }

    fn spec() -> &'static rigpack_spec::Spec {
        toyclone_spec()
    }

    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        match generation_key(identity)? {
            "g2" => clone_read_g2().map(|m| Box::new(m) as _),
            _ => clone_read().map(|m| Box::new(m) as _),
        }
    }

    fn minimum_firmware() -> Option<String> {
        protocol().generations().minimum().map(str::to_string)
    }

    fn variants() -> VariantSet {
        protocol().variants().clone()
    }

    fn compat() -> CompatSet {
        protocol().compat().clone()
    }

    fn radio_owned() -> RadioOwned {
        protocol().radio_owned().clone()
    }

    fn convert_image(
        conversion: &str,
        params: &BTreeMap<String, i64>,
        image: &[u8],
        template: &[u8],
    ) -> Result<Vec<u8>, ProtoError> {
        static KIT: Kit = Kit::new(&[&crate::TOYCLONE]);
        let fail = |e: rigpack_codec::Error| ProtoError::Spec {
            step: "model_compatibility".to_string(),
            message: e.to_string(),
        };
        let source = KIT.parse(image).map_err(fail)?;
        let base = KIT.parse(template).map_err(fail)?;
        let given = params
            .iter()
            .map(|(k, v)| (k.clone(), serde_json::Value::from(*v)))
            .collect();
        KIT.convert_by_key(
            &source,
            crate::PACK_ID,
            IMAGE,
            conversion,
            &ConvertBase::Template(&base, &given),
        )
        .map(|(bytes, _notes)| bytes)
        .map_err(fail)
    }

    fn readback(identity: &Identity) -> Readback {
        protocol().readback().for_model_in(
            &identity.model,
            toyclone_spec(),
            regions_of_model(&identity.model),
        )
    }

    fn verification_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        let decls = protocol().readback().for_model(&identity.model);
        match decls.verification_read() {
            Some(v) => crate::diag::verification(&v.ranges),
            None => Err(ProtoError::Spec {
                step: "readback".to_string(),
                message: format!("the model {:?} has no verification read", identity.model),
            }),
        }
    }

    fn privileged_read_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        let view = protocol().readback().for_model(&identity.model);
        match view.secret_view() {
            Some(_) => crate::diag::privileged_read().map(|m| Box::new(m) as _),
            None => Err(ProtoError::Spec {
                step: "readback".to_string(),
                message: format!("the model {:?} has no secret view", identity.model),
            }),
        }
    }

    fn drift_machine(identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        let check = protocol().readback().for_model(&identity.model);
        match check.drift_check() {
            Some(c) => crate::diag::drift(&c.ranges),
            None => Err(ProtoError::Spec {
                step: "readback".to_string(),
                message: format!("the model {:?} has no drift check", identity.model),
            }),
        }
    }

    fn prepared_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        crate::proto::prepared_read().map(|m| Box::new(m) as _)
    }

    fn radio_started_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        clone_read_radio_started().map(|m| Box::new(m) as _)
    }

    fn radio_started_hints() -> Vec<String> {
        protocol()
            .sequence("clone_read_radio_started", SequenceKind::RadioStartedClone)
            .map(|q| q.hints.clone())
            .unwrap_or_default()
    }

    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        match generation_key(identity)? {
            "g2" => clone_write_g2(image).map(|m| Box::new(m) as _),
            _ => write_machine(image),
        }
    }

    fn session(identity: &Identity) -> Session<'_> {
        Session {
            opt_ins: &[],
            target: Some(target_of(identity)),
            bounds: bounds(),
        }
    }

    fn regions(identity: &Identity) -> &'static [Region] {
        regions_of_model(&identity.model)
    }

    fn live_get_machine(
        identity: &Identity,
        keys: &[&str],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        let m = live_get(keys)?;
        // a model with live-set options (schema 0.3.16) gets the tolerant machine
        Ok(if Self::live_set_options(identity).is_empty() {
            Box::new(m)
        } else {
            Box::new(m.tolerant())
        })
    }

    fn live_set_machine(
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        let m = live_set(pairs)?;
        Ok(if Self::live_set_options(identity).is_empty() {
            Box::new(m)
        } else {
            Box::new(m.tolerant())
        })
    }

    fn live_set_options(identity: &Identity) -> LiveSetOptions {
        protocol().live_set().for_model(&identity.model)
    }

    fn restore(identity: &Identity) -> Option<Restore> {
        protocol().restore().for_model(&identity.model)
    }

    fn backup_state(file: &[u8]) -> Option<(Vec<u8>, bool)> {
        if !file.starts_with(b"TOYC") {
            return None;
        }
        let base = toyclone_spec()
            .region("tc_container.image")
            .map_or(0, |r| r.offset);
        let end = file.len().saturating_sub(2);
        let image = file.get(base..end).map(<[u8]>::to_vec).unwrap_or_default();
        let state = file.get(crate::CONTAINER_STATE_AT).copied();
        Some((image, state == Some(crate::STATE_RADIO_READ)))
    }

    fn probe_machine() -> Result<Box<dyn Machine>, ProtoError> {
        probe().map(|m| Box::new(m) as _)
    }

    fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
        identify()
    }
}
