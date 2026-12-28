//! The protocol of a pack as the machines use it: `protocol.json` parsed once, every reference resolved, the block
//! plan expanded into blocks and checked.

use std::collections::BTreeSet;

use rigpack_spec::Spec;
use serde::Deserialize;
use serde_json::Value;

use crate::action::{Millis, TransportSettings};
use crate::error::{ProtoError, Result};
use crate::usb_settings::UsbSettings;
use crate::write_policy::ApprovedImage;

/// The kit schema that `protocol.json` follows.
pub const SCHEMA: &str = "protocol.schema.json";

/// Byte order of a length field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ByteOrder {
    /// Big endian.
    Be,
    /// Little endian.
    Le,
}

/// The kind and the parameters of a framing.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FramingKind {
    /// A frame ends with the terminator bytes.
    Terminator {
        /// The terminator.
        #[serde(deserialize_with = "hex_bytes")]
        terminator: Vec<u8>,
        /// Longest frame, terminator included.
        max_length: usize,
    },
    /// A frame holds its length.
    LengthPrefixed {
        /// Offset of the length field in the frame.
        length_offset: usize,
        /// Width of the field: 1, 2 or 4.
        length_width: usize,
        /// Byte order of the field.
        byte_order: ByteOrder,
        /// Added to the field's value to get the frame length.
        adjust: i64,
        /// Longest frame.
        max_length: usize,
        /// The radio pads its answer after the frame (schema 0.3.6, capability P27).
        #[serde(default)]
        padding: Option<Padding>,
    },
    /// Every frame has this size.
    FixedSize {
        /// The size.
        size: usize,
    },
    /// Every frame has this size, a valid-length field and padding up to a trailing sum8 (schema 0.3.18, P38).
    FixedPadded(crate::fixed_padded::FixedPaddedDef),
}

/// The padding of a length-prefixed answer (schema 0.3.6): the frame is released when the line has been idle for
/// `idle_ms`, and at most `max_padding` bytes follow the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Padding {
    /// The idle gap that releases the frame, in milliseconds.
    pub idle_ms: Millis,
    /// The most padding bytes after the frame.
    pub max_padding: usize,
}

/// A read whose total size comes from a size field in the first block (schema 0.3.6, capability P28).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ReadGrowth {
    /// Offset of the size field in the first block.
    pub size_offset: usize,
    /// Width of the size field: 1, 2 or 4.
    pub size_width: usize,
    /// Byte order of the size field.
    pub byte_order: ByteOrder,
    /// The smallest total size that is accepted.
    pub min_size: usize,
    /// The largest total size that is accepted.
    pub max_size: usize,
    /// The size of every block, and of the first block.
    pub block_size: usize,
}

pub(crate) fn hex_bytes<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<u8>, D::Error> {
    let s = String::deserialize(d)?;
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).map_err(serde::de::Error::custom))
        .collect()
}

/// A framing entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FramingDef {
    /// The key steps refer to.
    pub key: String,
    /// Kind and parameters.
    #[serde(flatten)]
    pub kind: FramingKind,
}

/// A step: the framing of its answer and the time the machine waits for it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct StepDef {
    /// The step name.
    pub key: String,
    /// The framing key of the answer.
    pub framing: String,
    /// The wait for the answer, in milliseconds.
    pub timeout_ms: Millis,
}

/// Which machine runs a sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SequenceKind {
    /// The block-clone machine.
    BlockClone,
    /// The live-memory machine.
    LiveMemory,
    /// A packet sequence of a pack's own machines (schema 0.3.1). The kit's two machines refuse it.
    Packet,
    /// A radio-started clone read (schema 0.3.10): the radio sends first, the machine acknowledges.
    RadioStartedClone,
}

/// An ordered list of steps.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct SequenceDef {
    /// The sequence name.
    pub key: String,
    /// The machine kind.
    pub kind: SequenceKind,
    /// The step keys, in order.
    pub steps: Vec<String>,
    /// The answer text that means the radio refused a command (live sequences).
    pub nak: Option<String>,
    /// Operator hints: what the person at the radio does, in order, while the sequence runs.
    #[serde(default)]
    pub hints: Vec<String>,
    /// Where the session core purges stray serial input before and during the sequence (schema 0.3.8).
    #[serde(default)]
    pub purge: Option<crate::purge::PurgeDecl>,
    /// The timing of the sequence (schema 0.3.9).
    #[serde(default)]
    pub timing: Option<crate::timing::TimingDecl>,
    /// The retry of the sequence (schema 0.3.9).
    #[serde(default)]
    pub retry: Option<crate::timing::RetryDecl>,
    /// The radio-started declaration (schema 0.3.10).
    #[serde(default)]
    pub radio_started: Option<crate::radio_clone::RadioStartedDecl>,
}

/// A live item.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ItemDef {
    /// The item key.
    pub key: String,
    /// The get command text.
    pub get: String,
    /// The set command text, with `{value}` where the encoded value goes.
    pub set: String,
    /// The prefix of a get answer.
    pub answer_prefix: String,
    /// `echo` (the radio answers with the command) or the literal answer text.
    pub set_answer: String,
    /// The channel field the item mirrors (schema 0.3.30), when it declares one.
    #[serde(default)]
    pub mirror: Option<crate::mirror::Mirror>,
}

/// A block of the image: its address and its length in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    /// Image offset of the first byte.
    pub address: u32,
    /// Number of bytes.
    pub length: usize,
}

/// The clone plan: the blocks to read and to write, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockPlan {
    /// Size of the image.
    pub image_size: usize,
    /// The blocks of a read, in order.
    pub read: Vec<Block>,
    /// The blocks of a write, in order.
    pub write: Vec<Block>,
    /// The pack sends only the changed write blocks (schema 0.3.4, capability P8).
    pub partial_write: bool,
    /// A read whose total size comes from the first block (schema 0.3.6, capability P28).
    pub growth: Option<ReadGrowth>,
}

impl BlockPlan {
    /// The blocks a write run sends, in plan order. With `partial_write` on and the image not marked all-blocks,
    /// these are the write blocks whose bytes in the approved image differ from the approved backup; otherwise
    /// every write block. This is the one place that computes the set.
    pub fn write_blocks(&self, image: &ApprovedImage) -> Vec<Block> {
        let partial = self.partial_write && !image.is_all_blocks();
        self.write
            .iter()
            .copied()
            .filter(|b| {
                if !partial {
                    return true;
                }
                let r = b.address as usize..b.address as usize + b.length;
                image.image().get(r.clone()) != image.backup().get(r)
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct RangeDef {
    start: usize,
    length: usize,
}

#[derive(Deserialize)]
struct PlanDef {
    image_size: usize,
    block_size: usize,
    read: Vec<RangeDef>,
    write: Vec<RangeDef>,
    #[serde(default)]
    partial_write: bool,
    #[serde(default)]
    read_growth: Option<ReadGrowth>,
}

/// A serial rate search (schema 0.3.2): the candidate rates, tried in order, the probe sequence, the probes per
/// candidate and the pause before each repeated probe.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RateSearch {
    /// The candidate rates, in order.
    pub rates: Vec<u32>,
    /// The key of the probe sequence (its first step is `ident`).
    pub probe: String,
    /// Probes per candidate.
    pub attempts: u32,
    /// The pause before each repeated probe, in milliseconds on the caller's clock.
    pub pause_ms: Millis,
}

/// A rate change inside a session (schema 0.3.2): the step whose frame asks for the new rate, and that rate.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RateChange {
    /// The key of the rate-change step.
    pub step: String,
    /// The new rate.
    pub rate: u32,
}

/// The most candidate rates a rate search may have.
pub const MAX_RATES: usize = 16;

/// The step key the kit's block-clone machine knows as the rate change.
pub const RATE_CHANGE_STEP: &str = "rate_change";

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    transport: Option<TransportSettings>,
    #[serde(default)]
    rate_search: Option<RateSearch>,
    #[serde(default)]
    rate_change: Option<RateChange>,
    framings: Vec<FramingDef>,
    #[serde(default)]
    block_plan: Option<PlanDef>,
    #[serde(default)]
    items: Vec<ItemDef>,
    steps: Vec<StepDef>,
    sequences: Vec<SequenceDef>,
}

fn blocks(step: &str, ranges: &[RangeDef], block_size: usize, image: usize) -> Result<Vec<Block>> {
    let bad = |address: usize, message: &str| ProtoError::Plan {
        step: step.to_string(),
        address: address as u32,
        message: message.to_string(),
    };
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for r in ranges {
        let end = r.start.saturating_add(r.length);
        if end > image {
            return Err(bad(
                r.start,
                &format!("range of {} bytes leaves the {image}-byte image", r.length),
            ));
        }
        spans.push((r.start, end));
    }
    let mut sorted = spans.clone();
    sorted.sort_unstable();
    for w in sorted.windows(2) {
        if w[1].0 < w[0].1 {
            return Err(bad(w[1].0, "range overlaps another range"));
        }
    }
    let mut out = Vec::new();
    for (start, end) in spans {
        let mut a = start;
        while a < end {
            let length = block_size.min(end - a);
            out.push(Block {
                address: a as u32,
                length,
            });
            a += length;
        }
    }
    Ok(out)
}

/// The references of `rate_search` and `rate_change` (schema 0.3.2): the probe names a sequence whose first step is
/// `ident`, a rate search needs a serial transport, the rate-change step exists, and a sequence uses the step
/// `rate_change` only when the file has a `rate_change` object.
fn check_rates(f: &File) -> Result<()> {
    if let Some(r) = &f.rate_search {
        if r.rates.len() > MAX_RATES {
            return Err(spec_err(
                "rate_search",
                format!(
                    "rates has {} candidates, at most {MAX_RATES} are allowed",
                    r.rates.len()
                ),
            ));
        }
        let probe = f
            .sequences
            .iter()
            .find(|q| q.key == r.probe)
            .ok_or_else(|| {
                spec_err(
                    "rate_search",
                    format!("probe {:?} names no sequence", r.probe),
                )
            })?;
        if probe.steps.first().map(String::as_str) != Some("ident") {
            return Err(spec_err(
                "rate_search",
                format!(
                    "the probe sequence {:?} does not start with the step \"ident\"",
                    r.probe
                ),
            ));
        }
        if f.transport.is_none() {
            return Err(spec_err(
                "rate_search",
                "a rate search needs a serial transport".to_string(),
            ));
        }
    }
    match &f.rate_change {
        None => {
            if let Some(q) = f
                .sequences
                .iter()
                .find(|q| q.steps.iter().any(|s| s == RATE_CHANGE_STEP))
            {
                return Err(spec_err(
                    &q.key,
                    format!("the sequence uses the step {RATE_CHANGE_STEP:?}, but the file has no rate_change object"),
                ));
            }
        }
        Some(c) => {
            if !f.steps.iter().any(|s| s.key == c.step) {
                return Err(spec_err(
                    "rate_change",
                    format!("step {:?} names no step", c.step),
                ));
            }
        }
    }
    Ok(())
}

/// The schema version that introduced `padding` and `read_growth`.
const PADDING_SINCE: (u64, u64, u64) = (0, 3, 6);

/// The checks of the 0.3.6 members, once: the schema version, `idle_ms` below the timeout of every step that uses the
/// framing, and the limits of `read_growth`.
fn check_0_3_6(v: &Value, f: &File) -> Result<()> {
    let old = crate::link::version_of(v).is_some_and(|x| x < PADDING_SINCE);
    for d in &f.framings {
        let FramingKind::LengthPrefixed {
            padding: Some(p), ..
        } = &d.kind
        else {
            continue;
        };
        if old {
            return Err(spec_err(
                &d.key,
                "padding needs a schema_version of 0.3.6 or above".to_string(),
            ));
        }
        if let Some(s) = f
            .steps
            .iter()
            .find(|s| s.framing == d.key && p.idle_ms >= s.timeout_ms)
        {
            return Err(spec_err(
                &s.key,
                format!(
                    "framing {:?}: padding idle_ms {} is not below the timeout_ms {} of the step",
                    d.key, p.idle_ms, s.timeout_ms
                ),
            ));
        }
    }
    let Some(p) = &f.block_plan else {
        return Ok(());
    };
    let Some(g) = &p.read_growth else {
        return Ok(());
    };
    let bad = |message: String| spec_err("block_plan.read_growth", message);
    if old {
        return Err(bad(
            "read_growth needs a schema_version of 0.3.6 or above".to_string()
        ));
    }
    if !(g.block_size <= g.min_size && g.min_size <= g.max_size && g.max_size <= p.image_size) {
        return Err(bad(format!(
            "block_size {} <= min_size {} <= max_size {} <= image_size {} must hold",
            g.block_size, g.min_size, g.max_size, p.image_size
        )));
    }
    if g.size_offset + g.size_width > g.block_size {
        return Err(bad(format!(
            "the size field (offset {}, width {}) ends past the first block of {} bytes",
            g.size_offset, g.size_width, g.block_size
        )));
    }
    Ok(())
}

/// `protocol.json`, parsed and checked.
#[derive(Debug, Clone)]
pub struct Protocol {
    /// The serial settings; `None` for a pack that has only a `usb` object (schema 0.3.1).
    pub transport: Option<TransportSettings>,
    framings: Vec<FramingDef>,
    steps: Vec<StepDef>,
    sequences: Vec<SequenceDef>,
    items: Vec<ItemDef>,
    plan: Option<BlockPlan>,
    usb: Option<UsbSettings>,
    /// The serial rate search, when the spec has one (schema 0.3.2).
    pub rate_search: Option<RateSearch>,
    /// The rate change inside a session, when the spec has one (schema 0.3.2).
    pub rate_change: Option<RateChange>,
    /// The port rules, in spec order (schema 0.3.5); empty when the spec has none.
    pub ports: Vec<crate::link::PortRule>,
    /// The flow control of the serial line (schema 0.3.5); none when the spec says nothing.
    pub flow_control: crate::link::FlowControl,
    generations: crate::generation::Generations,
    variants: crate::variant::VariantSet,
    readback: crate::readback::ReadbackSet,
    generated: crate::generated::GeneratedSet,
    request_write: crate::request_write::RequestWriteSet,
    live_set: crate::live_set::LiveSetSet,
    restore: crate::restore::RestoreSet,
    diagnostic: Option<crate::diagnostic_read::DiagnosticDecl>,
    prepared: Option<crate::prepared_read::PreparedDecl>,
    record: Option<crate::record_read::RecordDecl>,
    files: Option<crate::file_session::FileDecl>,
    model_access: crate::model_access::ModelAccessSet,
    compat: crate::compat::CompatSet,
    radio_owned: crate::preserve::RadioOwned,
    operator_values: crate::operator_value::OperatorSlotSet,
    unlock: crate::unlock::UnlockSet,
    device_info: Option<crate::device_info::DeviceInfoDecl>,
    ble: Option<crate::ble_settings::BleSettings>,
    events: Vec<crate::events::EventDef>,
    subscriptions: crate::subscriptions::SubscriptionSet,
}

fn spec_err(step: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: step.to_string(),
        message,
    }
}

impl Protocol {
    /// The protocol of a pack's spec (its `protocol.json`).
    pub fn from_spec(spec: &Spec) -> Result<Protocol> {
        let v = spec
            .dictionary("protocol.json")
            .map_err(|e| spec_err("protocol.json", e.to_string()))?;
        Protocol::from_value_in(v, spec)
    }

    /// The protocol from a `protocol.json` value, loaded together with the pack's spec: every check of
    /// [`Protocol::from_value`] and every check against the spec's dictionaries (models, compat, mirror, readback,
    /// radio-owned fields and the event bodies).
    pub fn from_value_in(v: &Value, spec: &Spec) -> Result<Protocol> {
        let mut p = Protocol::from_value(v)?;
        crate::events::check_spec(&mut p.events, spec)?;
        p.check_models(spec)?;
        p.compat.check_spec(spec)?;
        crate::mirror::check_spec(&p.items, spec)?;
        p.readback
            .check_spec(spec, p.plan.as_ref().map(|b| b.image_size))?;
        p.radio_owned = std::mem::take(&mut p.radio_owned).resolve(spec)?;
        Ok(p)
    }

    /// Every model code that a restore declaration or a model access entry names is a model of the pack's version
    /// dictionary.
    pub(crate) fn check_models(&self, spec: &Spec) -> Result<()> {
        let named = [
            ("restore", self.restore.models()),
            ("model_access", self.model_access.models()),
        ];
        for (step, models) in named {
            for m in models {
                if matches!(spec.model_status(&m), rigpack_spec::ModelStatus::Unknown) {
                    return Err(spec_err(
                        step,
                        format!("the model {m:?} is not a model of the pack"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// The protocol from a `protocol.json` value: validated against the kit schema, references resolved, the block
    /// plan expanded and checked.
    pub fn from_value(v: &Value) -> Result<Protocol> {
        crate::gate::rules::checksum_kinds(v)?;
        rigpack_spec::schema::validate(SCHEMA, v, "protocol.json")
            .map_err(|e| spec_err("protocol.json", e.to_string()))?;
        crate::gate::rules::Rules::load(v)?;
        crate::bit_fields::check(v)?;
        crate::mirror::check(v)?;
        let f: File = serde_json::from_value(v.clone())
            .map_err(|e| spec_err("protocol.json", e.to_string()))?;
        let mut keys = BTreeSet::new();
        for k in f.framings.iter().map(|x| &x.key) {
            if !keys.insert(k) {
                return Err(spec_err(
                    "framings",
                    format!("framing {k:?} is listed twice"),
                ));
            }
        }
        for s in &f.steps {
            if !keys.contains(&s.framing) {
                return Err(spec_err(&s.key, format!("no framing {:?}", s.framing)));
            }
        }
        let step_keys: BTreeSet<&String> = f.steps.iter().map(|s| &s.key).collect();
        if step_keys.len() != f.steps.len() {
            return Err(spec_err("steps", "a step is listed twice".to_string()));
        }
        for q in &f.sequences {
            if let Some(s) = q.steps.iter().find(|s| !step_keys.contains(s)) {
                return Err(spec_err(&q.key, format!("no step {s:?}")));
            }
        }
        check_rates(&f)?;
        check_0_3_6(v, &f)?;
        crate::purge::check(
            v,
            &f.sequences,
            f.transport.is_some(),
            f.rate_change.as_ref().map(|c| c.step.as_str()),
        )?;
        crate::fixed_padded::check(v, &f.framings)?;
        crate::timing::check(v, &f.sequences, f.transport.is_some(), &f.steps)?;
        crate::radio_clone::check(v, &f.sequences, &f.steps)?;
        let plan = match &f.block_plan {
            None => None,
            Some(p) => Some(BlockPlan {
                image_size: p.image_size,
                read: blocks("block_plan.read", &p.read, p.block_size, p.image_size)?,
                write: blocks("block_plan.write", &p.write, p.block_size, p.image_size)?,
                partial_write: p.partial_write,
                growth: p.read_growth,
            }),
        };
        let generations = crate::generation::load(v, &f.sequences, &f.steps)?;
        let variants = crate::variant::load(v)?;
        let readback = crate::readback::load(v)?;
        let generated = crate::generated::load(v, &readback)?;
        let request_write = crate::request_write::load(v)?;
        let live_set = crate::live_set::load(v)?;
        let restore = crate::restore::load(v, &live_set)?;
        let diagnostic = crate::diagnostic_read::check(v, &f.steps, &f.framings)?;
        let prepared = crate::prepared_read::check(v, &f.steps, &f.framings)?;
        let record = crate::record_read::check(v, &f.steps)?;
        let files = crate::file_session::check(v, &f.steps)?;
        let model_access = crate::model_access::load(v)?;
        let compat = crate::compat::load(v)?;
        compat.check(&variants)?;
        let radio_owned = crate::preserve::load(v)?;
        if !radio_owned.is_empty() {
            let Some(p) = &plan else {
                return Err(spec_err(
                    "radio_owned",
                    "the section needs a block plan for the image size".to_string(),
                ));
            };
            radio_owned.check(p.image_size)?;
        }
        let operator_values = crate::operator_value::load(v)?;
        let unlock = crate::unlock::load(v)?;
        let device_info = crate::device_info::check(v, record.as_ref())?;
        let usb = UsbSettings::from_protocol(v)?;
        let ble = crate::ble_settings::load(v)?;
        let events = crate::events::load(v)?;
        let subscriptions = crate::subscriptions::load(v)?;
        let blocks = crate::link::load_blocks(v)?;
        Ok(Protocol {
            transport: f.transport,
            framings: f.framings,
            steps: f.steps,
            sequences: f.sequences,
            items: f.items,
            plan,
            usb,
            rate_search: f.rate_search,
            rate_change: f.rate_change,
            ports: blocks.ports,
            flow_control: blocks.flow_control,
            generations,
            variants,
            readback,
            generated,
            request_write,
            live_set,
            restore,
            diagnostic,
            prepared,
            record,
            files,
            model_access,
            compat,
            radio_owned,
            operator_values,
            unlock,
            device_info,
            ble,
            events,
            subscriptions,
        })
    }

    /// The protocol generations, the minimum firmware and the variant query (schema 0.3.11); all empty when the spec
    /// declares none.
    pub fn generations(&self) -> &crate::generation::Generations {
        &self.generations
    }

    /// The variant set (schema 0.3.12): the declared variant fields and model pairs; empty when the spec declares
    /// none.
    pub fn variants(&self) -> &crate::variant::VariantSet {
        &self.variants
    }

    /// The read-back declarations (schema 0.3.13): masks, commit-rewritten ranges, secret views and drift checks, each
    /// scoped by model; empty when the spec declares none.
    pub fn readback(&self) -> &crate::readback::ReadbackSet {
        &self.readback
    }

    /// The generated values (schema 0.3.14): each scoped by model; empty when the spec declares none.
    pub fn generated(&self) -> &crate::generated::GeneratedSet {
        &self.generated
    }

    /// The request-driven write declarations (schema 0.3.15): each scoped by model and firmware; empty when the spec
    /// declares none.
    pub fn request_write(&self) -> &crate::request_write::RequestWriteSet {
        &self.request_write
    }

    /// The live-set options (schema 0.3.16): each scoped by model; empty when the spec declares none.
    pub fn live_set(&self) -> &crate::live_set::LiveSetSet {
        &self.live_set
    }

    /// The restore declarations (schema 0.3.17): each scoped by model; empty when the spec declares none.
    pub fn restore(&self) -> &crate::restore::RestoreSet {
        &self.restore
    }

    /// The diagnostic read declaration (schema 0.3.19, P40), when the spec has one.
    pub fn diagnostic_read(&self) -> Option<&crate::diagnostic_read::DiagnosticDecl> {
        self.diagnostic.as_ref()
    }

    /// The prepared read declaration (schema 0.3.19, P41), when the spec has one.
    pub fn prepared_read(&self) -> Option<&crate::prepared_read::PreparedDecl> {
        self.prepared.as_ref()
    }

    /// The record read declaration (schema 0.3.19, P46), when the spec has one.
    pub fn record_read(&self) -> Option<&crate::record_read::RecordDecl> {
        self.record.as_ref()
    }

    /// The file session declaration (schema 0.3.23, P42), when the spec has one.
    pub fn file_session(&self) -> Option<&crate::file_session::FileDecl> {
        self.files.as_ref()
    }

    /// The per-model access declarations (schema 0.3.24, P43); empty when the spec declares none: every model is then
    /// allowed on both paths.
    pub fn model_access(&self) -> &crate::model_access::ModelAccessSet {
        &self.model_access
    }

    /// The model compatibility declarations (schema 0.3.25, P45); empty when the spec declares none: every model
    /// difference but a declared variant pair is then a `model-mismatch`.
    pub fn compat(&self) -> &crate::compat::CompatSet {
        &self.compat
    }

    /// The radio-owned declaration (schema 0.3.26, P44), its markers resolved against the pack's spec by
    /// [`Protocol::from_spec`]; empty when the spec declares none.
    pub fn radio_owned(&self) -> &crate::preserve::RadioOwned {
        &self.radio_owned
    }

    /// The operator value slots (schema 0.3.27, P52); empty when the spec declares none.
    pub fn operator_values(&self) -> &crate::operator_value::OperatorSlotSet {
        &self.operator_values
    }

    /// The unlock declarations (schema 0.3.31, P57), without any secret value; empty when the spec declares none.
    pub fn unlock(&self) -> &crate::unlock::UnlockSet {
        &self.unlock
    }

    /// The device-info declaration (schema 0.3.21, P47), when the spec has one.
    pub fn device_info(&self) -> Option<&crate::device_info::DeviceInfoDecl> {
        self.device_info.as_ref()
    }

    /// The USB settings, when the spec has a `usb` object.
    pub fn usb(&self) -> Option<&UsbSettings> {
        self.usb.as_ref()
    }

    /// The GATT link settings (schema 0.3.28), when the spec has a `ble` object.
    pub fn ble(&self) -> Option<&crate::ble_settings::BleSettings> {
        self.ble.as_ref()
    }

    /// The subscription declarations (schema 0.3.32, P58); empty when the spec declares none.
    pub fn subscriptions(&self) -> &crate::subscriptions::SubscriptionSet {
        &self.subscriptions
    }

    /// The declared unsolicited events (schema 0.3.28); empty when the spec declares none. Their bodies (schema 0.3.32)
    /// carry the resolved bits and flag fields when the protocol was loaded with the pack's spec.
    pub fn events(&self) -> &[crate::events::EventDef] {
        &self.events
    }

    /// A framing by key.
    pub fn framing(&self, key: &str) -> Result<&FramingDef> {
        self.framings
            .iter()
            .find(|f| f.key == key)
            .ok_or_else(|| spec_err("framings", format!("no framing {key:?}")))
    }

    /// A step by key.
    pub fn step(&self, key: &str) -> Result<&StepDef> {
        self.steps
            .iter()
            .find(|s| s.key == key)
            .ok_or_else(|| spec_err("steps", format!("no step {key:?}")))
    }

    /// A sequence by key, of the given machine kind.
    pub fn sequence(&self, key: &str, kind: SequenceKind) -> Result<&SequenceDef> {
        let q = self
            .sequences
            .iter()
            .find(|s| s.key == key)
            .ok_or_else(|| spec_err("sequences", format!("no sequence {key:?}")))?;
        if q.kind != kind {
            return Err(spec_err(key, format!("is not a {kind:?} sequence")));
        }
        Ok(q)
    }

    /// An item by key.
    pub fn item(&self, key: &str) -> Option<&ItemDef> {
        self.items.iter().find(|i| i.key == key)
    }

    /// The block plan, when the spec has one.
    pub fn block_plan(&self) -> Result<&BlockPlan> {
        self.plan
            .as_ref()
            .ok_or_else(|| spec_err("block_plan", "the spec has no block plan".to_string()))
    }
}
