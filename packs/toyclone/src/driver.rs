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
//! * The identify machine (ADR 0023) runs that same ident and nothing else: a block read names the session bound
//!   `image_length`, which the empty session of an identify lacks, so its gate would refuse it. The ident answer names
//!   the model only, so the identity has the model, the firmware `""` (unknown) and the size of the model's layout.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use rigpack_proto::{
    Action, ApprovedImage, DriverPack, Identity, Machine, Millis, Outcome, ProtoError,
    SequenceKind, Session,
};
use rigpack_spec::Region;

use crate::gate::TcGate;
use crate::proto::{
    clone_read, clone_read_radio_started, clone_write, live_get, live_set, probe, protocol,
    IDENT_MODEL, IMAGE_LENGTH,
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

/// The identify machine: the ident exchange of the probe machine, whose end carries the identity.
struct Identify {
    inner: Box<dyn Machine>,
    identity: Identity,
}

impl Identify {
    /// The inner machine's actions, with its plain end replaced by the identity.
    fn mapped(&self, actions: Vec<Action>) -> Vec<Action> {
        actions
            .into_iter()
            .map(|a| match a {
                Action::Done(_) => Action::Done(Outcome::Identity(self.identity.clone())),
                other => other,
            })
            .collect()
    }
}

impl Machine for Identify {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        // the line of the spec's serial settings first, as every session of the pack does (the probe leaves it to the
        // rate search, which has set the line itself)
        let line = protocol().transport.clone().map(Action::Configure);
        let actions = line.into_iter().chain(self.inner.start(now)).collect();
        self.mapped(actions)
    }

    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let actions = self.inner.feed(bytes, now);
        self.mapped(actions)
    }

    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let actions = self.inner.tick(now);
        self.mapped(actions)
    }

    fn disconnected(&mut self) -> Vec<Action> {
        let actions = self.inner.disconnected();
        self.mapped(actions)
    }
}

/// The identify machine of the TC-1: the ident of the probe sequence, ending with the identity of the ident's model.
pub fn identify() -> Result<Box<dyn Machine>, ProtoError> {
    let identity = expected_identity(IDENT_MODEL).ok_or_else(|| ProtoError::Spec {
        step: "identify".to_string(),
        message: "the ident model has no layout".to_string(),
    })?;
    let inner = probe().map(|m| Box::new(m) as Box<dyn Machine>)?;
    Ok(Box::new(Identify { inner, identity }))
}

impl DriverPack for TcGate {
    fn identity(image: &[u8]) -> Option<Identity> {
        identity(image)
    }

    fn read_machine(_identity: &Identity) -> Result<Box<dyn Machine>, ProtoError> {
        clone_read().map(|m| Box::new(m) as _)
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
        _identity: &Identity,
        image: ApprovedImage,
    ) -> Result<Box<dyn Machine>, ProtoError> {
        write_machine(image)
    }

    fn session(identity: &Identity) -> Session<'_> {
        Session {
            opt_ins: &[],
            target: Some(&identity.model),
            bounds: bounds(),
        }
    }

    fn regions(identity: &Identity) -> &'static [Region] {
        regions_of_model(&identity.model)
    }

    fn live_get_machine(
        _identity: &Identity,
        keys: &[&str],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        live_get(keys).map(|m| Box::new(m) as _)
    }

    fn live_set_machine(
        _identity: &Identity,
        pairs: &[(&str, serde_json::Value)],
    ) -> Result<Box<dyn Machine>, ProtoError> {
        live_set(pairs).map(|m| Box::new(m) as _)
    }

    fn probe_machine() -> Result<Box<dyn Machine>, ProtoError> {
        probe().map(|m| Box::new(m) as _)
    }

    fn identify_machine() -> Result<Box<dyn Machine>, ProtoError> {
        identify()
    }
}
