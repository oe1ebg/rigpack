//! The TP-1 as a [`DriverPack`] (ADR 0014): what the radio-neutral driver of `rigpack-io` needs from this pack.
//!
//! * The identity of an image: the model code and the firmware of its header, and the size of the pack's read plan.
//!   An image without the magic, of another size than the plan, or with a model code the spec does not list (the
//!   maintenance identity is one) has none.
//! * The read machine is [`crate::proto::read_image`]; the write machine is [`crate::proto::write_image`], which takes
//!   only an [`ApprovedImage`]. The only way to one is `ImagePolicy::<TpGate>::load()?.approve(backup, image)`: a
//!   change outside the writable ranges, in a preserved part or in a record the backup marks as radio-owned is
//!   refused there, before any machine or frame exists.
//! * A request-driven write (schema 0.3.15, P26): for an identity that the protocol's `request_write` declares (the model
//!   TP1A with the made-up firmware RQ-1.0), `write_machine` is [`crate::proto::write_requested`] and
//!   [`DriverPack::request_write`] returns the declaration the driver checks each data frame with. Every other identity
//!   keeps the host-driven [`crate::proto::write_image`].
//! * A padded write (schema 0.3.22, P38): for the model TP1A with the made-up firmware PD-1.0, `write_machine` is
//!   [`crate::proto::write_padded`], which sends the stream blocks in the padded request framing. Every other identity
//!   keeps [`crate::proto::write_image`].
//! * A stamped write (schema 0.3.27, P52): for the model TP1A with the made-up firmware ID-1.0 the protocol declares the
//!   operator value `tp_unit_id`; [`DriverPack::operator_slots`] returns it and `write_machine_with` is
//!   [`crate::proto::write_stamped`], which fills the checked value into the stamp frame after the image. Every other
//!   identity declares no slot and writes as before.
//! * A restore run (schema 0.3.17, P31): the protocol declares the made-up restore entry of the model TP1A (tone,
//!   then gain; made-up restart bounds), which [`DriverPack::restore`] returns for any firmware of that model.
//! * The grown identity ([`grown_identity`], ADR 0032) is the identity of an image whose length the header declares
//!   within the limits of `read_growth`; the growing read machine is [`crate::proto::read_sized`]. The plan identity
//!   keeps its size rule, so a write of a shortened image is refused.
//! * The gate session targets the identity's model and carries two static session bounds: `image_length`, the size of
//!   the image, and `transfer_length`, the worst-case size of its compressed stream. A write run narrows
//!   `transfer_length` to the announced length: [`announced`] reads it from the announce frame, and the driver
//!   rebuilds its write gate with the smaller bound; a bound only narrows. The pack has no gate builder of its own:
//!   the kit builds the gate from [`DriverPack::session`] (`rigpack_io::pack_gate`), and a test that needs another
//!   session (an opt-in, no target) calls `Gate::<TpGate>::new(path, &Session { .. })`.
//! * The identify machine is [`crate::proto::identify`] (enter, ident, leave, ADR 0023): its identity is read from the
//!   ident answer, which holds the header bytes 4 to 16 (the model code and the firmware).
//! * The live machines (ADR 0017) are [`crate::proto::live_get`] and [`crate::proto::live_set`], for the made-up model
//!   TP1A only; every other model gets a pack error. The model declares no live-set options.
//!   [`DriverPack::live_set_frames`] lists the set frames of that machine for the driver's pre-flight gate.
//! * The regions are those the spec lists for `tp_image` (the regions of an image that has run-time tables are
//!   found from its directory, see `TpImage`).

use std::sync::OnceLock;

use rigpack_proto::{
    ApprovedImage, DriverPack, GeneratedValues, Identity, Machine, OperatorSlot, OperatorValues,
    ProtoError, Readback, RequestWrite, Restore, Session, UnlockEntry,
};
use rigpack_spec::{ModelStatus, Region};

use crate::gate::TpGate;
use crate::proto::{
    accepts_relock, accepts_unlock, cmd, diagnostic_read, files_export, files_list, identify,
    live_get, live_set, live_set_frames, protocol, read_image, read_sized, record_read,
    relock_request, unlock_request, write_image, write_padded, write_requested, write_stamped,
    writes_padded, IMAGE_LENGTH, LIVE_MODEL, LOCKED_FIRMWARE, SELECTOR, SYNC, TRANSFER_LENGTH,
};
use crate::{tp_spec, IMAGE, IMAGE_MAGIC};

/// The text of a header field of the image, if the bytes hold it.
fn header_text<'a>(image: &'a [u8], key: &str) -> Option<&'a str> {
    let f = tp_spec().field(key)?;
    std::str::from_utf8(image.get(f.offset..f.offset + f.size)?).ok()
}

/// The size of the plan's image.
fn image_size() -> usize {
    protocol().block_plan().map_or(0, |p| p.image_size)
}

/// The worst-case size of the compressed stream of an image of `size` bytes: literal tokens only, one control byte
/// for every 128 bytes.
pub fn worst_case_stream(size: usize) -> usize {
    size + size.div_ceil(128)
}

/// The identity of a TP-1 image: model code, firmware (without its padding) and the size of the plan's image. A
/// maintenance-identity image has none.
pub fn identity(image: &[u8]) -> Option<Identity> {
    let spec = tp_spec();
    if !image.starts_with(IMAGE_MAGIC) || image.len() != image_size() {
        return None;
    }
    let model = header_text(image, "tp.header.model_code")?;
    if spec.model_status(model) == ModelStatus::Unknown {
        return None;
    }
    let firmware = header_text(image, "tp.header.firmware")?;
    Some(Identity {
        model: model.to_string(),
        firmware: firmware.trim_end().to_string(),
        size: image_size(),
    })
}

/// The identity of a grown image (schema 0.3.6, ADR 0032): the magic, a listed model code, a length inside the limits of
/// `read_growth` and a header size field equal to that length. Its size is the length. For the image of the plan's size
/// it equals [`identity`]. An image of another length that the header does not declare, or outside the limits, has none.
pub fn grown_identity(image: &[u8]) -> Option<Identity> {
    let growth = protocol().block_plan().ok()?.growth?;
    let len = image.len();
    if !image.starts_with(IMAGE_MAGIC) || !(growth.min_size..=growth.max_size).contains(&len) {
        return None;
    }
    let f = tp_spec().field("tp.header.total_size")?;
    let declared = image.get(f.offset..f.offset + f.size)?;
    if declared
        .iter()
        .rev()
        .fold(0usize, |a, &b| (a << 8) | usize::from(b))
        != len
    {
        return None;
    }
    let model = header_text(image, "tp.header.model_code")?;
    if tp_spec().model_status(model) == ModelStatus::Unknown {
        return None;
    }
    let firmware = header_text(image, "tp.header.firmware")?;
    Some(Identity {
        model: model.to_string(),
        firmware: firmware.trim_end().to_string(),
        size: len,
    })
}

/// The identity an ident answer tells: `body` holds the image header bytes 4 to 16 (the model code and the firmware).
/// The size is the size of the plan's image. A model code the spec does not list has none.
pub(crate) fn ident_identity(body: &[u8]) -> Option<Identity> {
    let mut header = vec![0u8; 4];
    header.extend_from_slice(body);
    let model = header_text(&header, "tp.header.model_code")?;
    if tp_spec().model_status(model) == ModelStatus::Unknown {
        return None;
    }
    let firmware = header_text(&header, "tp.header.firmware")?;
    Some(Identity {
        model: model.to_string(),
        firmware: firmware.trim_end().to_string(),
        size: image_size(),
    })
}

/// The identity a read expects of a radio of the model code `model`: the model, no firmware (a read reports the
/// firmware, it does not compare it) and the size of the plan's image. A code the spec does not list has none.
pub fn expected_identity(model: &str) -> Option<Identity> {
    (tp_spec().model_status(model) != ModelStatus::Unknown).then(|| Identity {
        model: model.to_string(),
        firmware: String::new(),
        size: image_size(),
    })
}

/// The bound an announce frame announces: (`transfer_length`, the length of the compressed stream it announces).
/// Every other frame announces nothing. The driver calls it only for frames its write gate admitted.
pub fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
    let n = frame.len();
    let payload = frame.get(3..n.checked_sub(1)?)?;
    let is_announce = frame[0] == SYNC
        && payload.len() == 12
        && payload[..2] == cmd::ANNOUNCE.to_be_bytes()
        && payload[2] == SELECTOR;
    let length = payload.get(4..8).filter(|_| is_announce)?;
    let value = length.iter().fold(0u64, |a, &b| (a << 8) | u64::from(b));
    Some((TRANSFER_LENGTH, value))
}

/// The session bounds of every driver session: the image size and the worst-case stream size of it.
fn bounds() -> &'static [(&'static str, u64)] {
    static B: OnceLock<[(&'static str, u64); 2]> = OnceLock::new();
    B.get_or_init(|| {
        let size = image_size();
        [
            (IMAGE_LENGTH, size as u64),
            (TRANSFER_LENGTH, worst_case_stream(size) as u64),
        ]
    })
}

/// The regions the spec lists for `tp_image`.
fn regions() -> &'static [Region] {
    static R: OnceLock<Vec<Region>> = OnceLock::new();
    R.get_or_init(|| {
        let mut v: Vec<Region> = tp_spec().regions_of(IMAGE, "main").cloned().collect();
        v.sort_by_key(|r| r.offset);
        v
    })
}

/// Whether the identity is the made-up locked radio (the model TP1A with the firmware [`LOCKED_FIRMWARE`]).
fn locked(identity: &Identity) -> bool {
    identity.model == LIVE_MODEL && identity.firmware == LOCKED_FIRMWARE
}

/// Only the made-up model [`LIVE_MODEL`] has live items.
fn live_model(identity: &Identity) -> Result<(), ProtoError> {
    if identity.model == LIVE_MODEL {
        Ok(())
    } else {
        Err(ProtoError::Spec {
            step: "live".to_string(),
            message: format!("the model {:?} has no live items", identity.model),
        })
    }
}

impl DriverPack for TpGate {
    fn identity(image: &[u8]) -> Option<Identity> {
        identity(image)
    }

    fn model_access(model: &str) -> rigpack_proto::ModelAccess {
        protocol()
            .model_access()
            .access(model, tp_spec().model_status(model))
    }

    fn spec() -> &'static rigpack_spec::Spec {
        tp_spec()
    }

    fn event_defs() -> Vec<rigpack_proto::EventDef> {
        protocol().events().to_vec()
    }

    fn readback(identity: &Identity) -> Readback {
        protocol().readback().for_model(&identity.model)
    }

    fn generated(identity: &Identity) -> GeneratedValues {
        protocol().generated().for_model(&identity.model)
    }

    fn read_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        read_image().map(|m| Box::new(m) as _)
    }

    fn growing_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        read_sized().map(|m| Box::new(m) as _)
    }

    fn diagnostic_machine(region: u32) -> Result<Box<dyn Machine>, ProtoError> {
        diagnostic_read(region).map(|m| Box::new(m) as _)
    }

    fn record_machine(id: u32, sub: u32) -> Result<Box<dyn Machine>, ProtoError> {
        record_read(id, sub).map(|m| Box::new(m) as _)
    }

    fn diagnostic_decl() -> Option<rigpack_proto::DiagnosticDecl> {
        protocol().diagnostic_read().cloned()
    }

    fn files_list_machine() -> Result<Box<dyn Machine>, ProtoError> {
        files_list().map(|m| Box::new(m) as _)
    }

    fn files_export_machine(
        index: usize,
    ) -> Result<(Box<dyn Machine>, rigpack_proto::FileName), ProtoError> {
        files_export(index).map(|m| {
            let name = m.name();
            (Box::new(m) as Box<dyn Machine>, name)
        })
    }

    fn file_decl() -> Option<rigpack_proto::FileDecl> {
        protocol().file_session().cloned()
    }

    fn record_decl() -> Option<rigpack_proto::RecordDecl> {
        protocol().record_read().cloned()
    }

    fn device_info_decl() -> Option<rigpack_proto::DeviceInfoDecl> {
        protocol().device_info().cloned()
    }

    fn grown_identity(image: &[u8]) -> Option<Identity> {
        grown_identity(image)
    }

    fn request_write(identity: &Identity) -> Option<RequestWrite> {
        protocol().request_write().for_identity(identity)
    }

    fn operator_slots(identity: &Identity) -> Vec<OperatorSlot> {
        protocol().operator_values().for_identity(identity)
    }

    fn write_machine_with(
        identity: &Identity,
        image: ApprovedImage,
        values: &OperatorValues,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        let slot = <Self as DriverPack>::operator_slots(identity)
            .into_iter()
            .next();
        match slot.and_then(|s| values.get(&s.key).map(|v| (s, v))) {
            Some((slot, value)) => write_stamped(image, slot, value).map(|m| Box::new(m) as _),
            None => <Self as DriverPack>::write_machine(identity, image),
        }
    }

    fn write_machine(
        identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        match protocol().request_write().for_identity(identity) {
            Some(decl) => write_requested(decl, image).map(|m| Box::new(m) as _),
            None if writes_padded(identity) => write_padded(image).map(|m| Box::new(m) as _),
            None => write_image(image).map(|m| Box::new(m) as _),
        }
    }

    fn session(identity: &Identity) -> Session<'_> {
        Session {
            opt_ins: &[],
            target: Some(&identity.model),
            bounds: bounds(),
        }
    }

    fn regions(_identity: &Identity) -> &'static [Region] {
        regions()
    }

    fn announced(frame: &[u8]) -> Option<(&'static str, u64)> {
        announced(frame)
    }

    fn live_get_machine(
        identity: &Identity,
        keys: &[&str],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        live_model(identity)?;
        live_get(keys).map(|m| Box::new(m) as _)
    }

    fn live_set_machine(
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        live_model(identity)?;
        live_set(pairs).map(|m| Box::new(m) as _)
    }

    fn live_set_frames(
        identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> Result<Vec<Vec<u8>>, ProtoError> {
        live_model(identity)?;
        live_set_frames(pairs)
    }

    fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
        identify().map(|m| Box::new(m) as _)
    }

    fn restore(identity: &Identity) -> Option<Restore> {
        protocol().restore().for_model(&identity.model)
    }

    fn unlock_frame(identity: &Identity, _entry: &UnlockEntry) -> Option<Vec<u8>> {
        locked(identity).then(unlock_request)
    }

    fn relock_frame(identity: &Identity, _entry: &UnlockEntry) -> Option<Vec<u8>> {
        locked(identity).then(relock_request)
    }

    fn accepts_unlock_answer(_entry: &UnlockEntry, answer: &[u8]) -> bool {
        accepts_unlock(answer)
    }

    fn accepts_relock_answer(_entry: &UnlockEntry, answer: &[u8]) -> bool {
        accepts_relock(answer)
    }
}
