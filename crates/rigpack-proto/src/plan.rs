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
    },
    /// Every frame has this size.
    FixedSize {
        /// The size.
        size: usize,
    },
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
        Protocol::from_value(v)
    }

    /// The protocol from a `protocol.json` value: validated against the kit schema, references resolved, the block
    /// plan expanded and checked.
    pub fn from_value(v: &Value) -> Result<Protocol> {
        rigpack_spec::schema::validate(SCHEMA, v, "protocol.json")
            .map_err(|e| spec_err("protocol.json", e.to_string()))?;
        crate::gate::rules::Rules::load(v)?;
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
        let plan = match &f.block_plan {
            None => None,
            Some(p) => Some(BlockPlan {
                image_size: p.image_size,
                read: blocks("block_plan.read", &p.read, p.block_size, p.image_size)?,
                write: blocks("block_plan.write", &p.write, p.block_size, p.image_size)?,
                partial_write: p.partial_write,
            }),
        };
        let usb = UsbSettings::from_protocol(v)?;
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
        })
    }

    /// The USB settings, when the spec has a `usb` object.
    pub fn usb(&self) -> Option<&UsbSettings> {
        self.usb.as_ref()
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
