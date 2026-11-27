//! Protocol generations, the minimum firmware and the variant query (schema 0.3.11, capability P29, ADR 0032).
//!
//! A pack's protocol may declare
//!
//! * a **minimum firmware**: a known firmware below it is refused by the driver (`firmware-below-minimum`) before any
//!   write-path frame;
//! * an ordered list of **generations**, each with an inclusive lower firmware threshold and the sequences that make up
//!   its command set. [`Generations::choose`] picks the last generation whose threshold is at or below the firmware. An
//!   empty (unknown) firmware selects the first generation and is never below the minimum;
//! * a **variant query**: a read-path frame that the identify exchange sends, for the declared models only, after the
//!   identity answer. A declared error reply selects its declared variant model code, the normal answer keeps the
//!   model, any other reply ends the run with a failure ([`Identify`]).
//!
//! Everything here is a pure function of compile-time declarations and the identity. A generation adds no gate rule:
//! it reaches the gate only through the session that the pack derives from the identity (`DriverPack::session`), so it
//! only selects among entries the pack declared, and nothing at run time widens a gate. Firmware versions are
//! dot-separated unsigned decimal components compared numerically, a missing component counting as 0
//! ([`rigpack_spec::spec::FirmwareVersion`]).

use std::collections::BTreeSet;

use rigpack_spec::spec::FirmwareVersion;
use serde::Deserialize;
use serde_json::Value;

use crate::action::{Action, Millis, Outcome, Reason};
use crate::driver_pack::Identity;
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{Protocol, SequenceDef, StepDef};

fn spec_err(section: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: section.to_string(),
        message,
    }
}

#[derive(Deserialize)]
struct MinimumDecl {
    version: String,
}

#[derive(Deserialize)]
struct GenerationDecl {
    key: String,
    threshold: String,
    sequences: Vec<String>,
}

#[derive(Deserialize)]
struct ReplyDecl {
    reply: String,
    variant: String,
}

#[derive(Deserialize)]
struct QueryDecl {
    entry: String,
    models: Vec<String>,
    step: String,
    error_replies: Vec<ReplyDecl>,
}

#[derive(Deserialize)]
struct EntryDecl {
    id: String,
    #[serde(default)]
    opt_in: Option<String>,
    #[serde(default)]
    targets: Option<Vec<String>>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    minimum_firmware: Option<MinimumDecl>,
    #[serde(default)]
    generations: Vec<GenerationDecl>,
    #[serde(default)]
    variant_query: Option<QueryDecl>,
    #[serde(default)]
    read_allowlist: Vec<EntryDecl>,
}

/// A protocol generation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Generation {
    /// The key of the generation.
    pub key: String,
    /// The inclusive lower firmware threshold, as declared.
    pub threshold: String,
    /// The keys of the sequences that make up the command set.
    pub sequences: Vec<String>,
    version: FirmwareVersion,
}

/// A declared error reply of the variant query and the variant model code it selects.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantReply {
    /// The whole reply frame.
    pub reply: Vec<u8>,
    /// The variant model code the reply selects.
    pub variant: String,
}

/// The variant query of a protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantQuery {
    /// The id of the `read_allowlist` entry that admits the query frame.
    pub entry: String,
    /// The models the query applies to.
    pub models: Vec<String>,
    /// The step the query runs in.
    pub step: String,
    /// The declared error replies.
    pub error_replies: Vec<VariantReply>,
}

/// Where a firmware stands against the declared minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// The firmware is empty or does not parse: it is not known.
    Unknown,
    /// A known firmware below the minimum.
    Below,
    /// A known firmware at or above the minimum.
    AtOrAbove,
}

/// Where `firmware` stands against `minimum` (a declared version). An unparsable `minimum` never refuses anything: the
/// loader has refused it already.
pub fn standing(minimum: &str, firmware: &str) -> Standing {
    let Some(f) = FirmwareVersion::parse(firmware.trim()) else {
        return Standing::Unknown;
    };
    match FirmwareVersion::parse(minimum) {
        Some(m) if f < m => Standing::Below,
        _ => Standing::AtOrAbove,
    }
}

/// The generation that a firmware selects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Choice<'a> {
    /// The protocol declares no generation.
    None,
    /// The generation of the firmware.
    Generation(&'a Generation),
    /// The firmware is below the declared minimum, which is named.
    BelowMinimum(&'a str),
}

/// The generations, the minimum firmware and the variant query of a protocol (all empty for a protocol without them).
#[derive(Debug, Clone, Default)]
pub struct Generations {
    minimum: Option<String>,
    list: Vec<Generation>,
    query: Option<VariantQuery>,
}

impl Generations {
    /// The declared minimum firmware.
    pub fn minimum(&self) -> Option<&str> {
        self.minimum.as_deref()
    }

    /// The generations, in ascending order of their thresholds.
    pub fn list(&self) -> &[Generation] {
        &self.list
    }

    /// The variant query.
    pub fn variant_query(&self) -> Option<&VariantQuery> {
        self.query.as_ref()
    }

    /// The generation for `firmware`: the last one whose threshold is at or below it. An unknown firmware selects the
    /// first generation and is never below the minimum. A firmware below the minimum is reported as such.
    pub fn choose(&self, firmware: &str) -> Choice<'_> {
        if let Some(m) = &self.minimum {
            if standing(m, firmware) == Standing::Below {
                return Choice::BelowMinimum(m);
            }
        }
        let Some(first) = self.list.first() else {
            return Choice::None;
        };
        let Some(f) = FirmwareVersion::parse(firmware.trim()) else {
            return Choice::Generation(first);
        };
        let at = self.list.iter().rev().find(|g| g.version <= f);
        Choice::Generation(at.unwrap_or(first))
    }

    /// The variant model code a reply selects, when the reply is a declared error reply of the query.
    pub fn variant_of(&self, reply: &[u8]) -> Option<&str> {
        self.query
            .as_ref()?
            .error_replies
            .iter()
            .find(|r| r.reply == reply)
            .map(|r| r.variant.as_str())
    }
}

fn hex(text: &str) -> Vec<u8> {
    (0..text.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

fn check_generations(f: &File, sequences: &[SequenceDef]) -> Result<Vec<Generation>> {
    let mut keys = BTreeSet::new();
    let mut list: Vec<Generation> = Vec::new();
    let minimum = match &f.minimum_firmware {
        None => None,
        Some(m) => Some(FirmwareVersion::parse(&m.version).ok_or_else(|| {
            spec_err(
                "minimum_firmware",
                format!("version {:?} does not parse", m.version),
            )
        })?),
    };
    for g in &f.generations {
        if !keys.insert(g.key.clone()) {
            return Err(spec_err(
                "generations",
                format!("generation {:?} is listed twice", g.key),
            ));
        }
        let version = FirmwareVersion::parse(&g.threshold).ok_or_else(|| {
            spec_err(
                "generations",
                format!(
                    "generation {:?}: threshold {:?} does not parse",
                    g.key, g.threshold
                ),
            )
        })?;
        if let Some(q) = list.last() {
            if version <= q.version {
                return Err(spec_err(
                    "generations",
                    format!(
                        "generation {:?}: threshold {:?} is not above the threshold {:?} of {:?}",
                        g.key, g.threshold, q.threshold, q.key
                    ),
                ));
            }
        } else if matches!(&minimum, Some(m) if version < *m) {
            return Err(spec_err(
                "generations",
                format!(
                    "generation {:?}: threshold {:?} is below the minimum firmware",
                    g.key, g.threshold
                ),
            ));
        }
        if let Some(s) = g
            .sequences
            .iter()
            .find(|s| !sequences.iter().any(|q| &q.key == *s))
        {
            return Err(spec_err(
                "generations",
                format!("generation {:?}: no sequence {s:?}", g.key),
            ));
        }
        list.push(Generation {
            key: g.key.clone(),
            threshold: g.threshold.clone(),
            sequences: g.sequences.clone(),
            version,
        });
    }
    Ok(list)
}

fn check_query(f: &File, steps: &[StepDef]) -> Result<Option<VariantQuery>> {
    let Some(q) = &f.variant_query else {
        return Ok(None);
    };
    let bad = |m: String| spec_err("variant_query", m);
    let Some(entry) = f.read_allowlist.iter().find(|e| e.id == q.entry) else {
        return Err(bad(format!("entry {:?} is not in read_allowlist", q.entry)));
    };
    if entry.opt_in.is_some() || entry.targets.is_some() {
        return Err(bad(format!(
            "entry {:?} has an opt_in or targets, but the identify exchange runs in the empty session",
            q.entry
        )));
    }
    if !steps.iter().any(|s| s.key == q.step) {
        return Err(bad(format!("no step {:?}", q.step)));
    }
    let mut replies = BTreeSet::new();
    let mut variants = BTreeSet::new();
    for r in &q.error_replies {
        if !replies.insert(&r.reply) {
            return Err(bad(format!("error reply {:?} is listed twice", r.reply)));
        }
        if !variants.insert(&r.variant) {
            return Err(bad(format!(
                "two error replies select the variant {:?}",
                r.variant
            )));
        }
        if q.models.contains(&r.variant) {
            return Err(bad(format!(
                "the variant {:?} is one of the models of the query",
                r.variant
            )));
        }
    }
    Ok(Some(VariantQuery {
        entry: q.entry.clone(),
        models: q.models.clone(),
        step: q.step.clone(),
        error_replies: q
            .error_replies
            .iter()
            .map(|r| VariantReply {
                reply: hex(&r.reply),
                variant: r.variant.clone(),
            })
            .collect(),
    }))
}

/// The generations of a `protocol.json` value, checked (schema 0.3.11): the sections parse, and keys, thresholds,
/// references and replies hold the rules of the schema's descriptions. Ids are unique over `read_allowlist` and
/// `write_set` (the gate loader refuses a repeat), so an entry of the read list is never also a write entry. A dictionary without the sections yields none.
pub(crate) fn load(v: &Value, sequences: &[SequenceDef], steps: &[StepDef]) -> Result<Generations> {
    let f: File =
        serde_json::from_value(v.clone()).map_err(|e| spec_err("generations", e.to_string()))?;
    let list = check_generations(&f, sequences)?;
    let query = check_query(&f, steps)?;
    Ok(Generations {
        minimum: f.minimum_firmware.map(|m| m.version),
        list,
        query,
    })
}

/// What the pack supplies in code to the identify machine: the frames and the answer forms.
pub trait IdentifyHooks {
    /// The ident request.
    fn ident_request(&self) -> Vec<u8>;
    /// The model and the firmware an ident answer names; the firmware is `""` where the answer does not tell it.
    fn check_ident(&self, answer: &[u8]) -> std::result::Result<(String, String), AnswerError>;
    /// The size of the read plan of a model, for the identity.
    fn size_of(&self, model: &str) -> usize;
    /// The frame of the variant query.
    fn query_request(&self) -> Vec<u8>;
    /// Whether `answer` is the normal answer of the variant query.
    fn normal_answer(&self, answer: &[u8]) -> bool;
}

enum Phase {
    Ident,
    Query { model: String, firmware: String },
}

/// The identify machine of a pack with generations (schema 0.3.11): the ident exchange, then the variant query when the
/// identified model is one the query applies to. It ends with `Done(Outcome::Identity(..))`. It sends the query for no
/// other model, and it ends with a failure on a reply that is neither declared nor normal.
pub struct Identify<H: IdentifyHooks> {
    core: Core,
    hooks: H,
    generations: Generations,
    ident: Resolved,
    query: Option<Resolved>,
    phase: Phase,
}

impl<H: IdentifyHooks> Identify<H> {
    /// The identify machine over the protocol's `ident` step and its variant query.
    pub fn new(protocol: &Protocol, hooks: H) -> Result<Identify<H>> {
        let generations = protocol.generations().clone();
        let query = match generations.variant_query() {
            Some(q) => Some(protocol.resolve(&q.step)?),
            None => None,
        };
        Ok(Identify {
            core: Core::new(protocol.clone()),
            hooks,
            generations,
            ident: protocol.resolve("ident")?,
            query,
            phase: Phase::Ident,
        })
    }

    fn identity(&self, model: String, firmware: String) -> Identity {
        let size = self.hooks.size_of(&model);
        Identity {
            model,
            firmware,
            size,
        }
    }
}

impl<H: IdentifyHooks> Flow for Identify<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        let f = self.hooks.ident_request();
        self.core.send(out, now, &self.ident, f, (None, None));
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        match std::mem::replace(&mut self.phase, Phase::Ident) {
            Phase::Ident => match self.hooks.check_ident(&frame) {
                Err(e) => self.core.fail(out, Reason::from(e)),
                Ok((model, firmware)) => {
                    let applies = self
                        .generations
                        .variant_query()
                        .is_some_and(|q| q.models.contains(&model));
                    match (&self.query, applies) {
                        (Some(step), true) => {
                            let f = self.hooks.query_request();
                            self.core.send(out, now, step, f, (None, None));
                            self.phase = Phase::Query { model, firmware };
                        }
                        _ => {
                            let id = self.identity(model, firmware);
                            self.core.finish(out, Outcome::Identity(id));
                        }
                    }
                }
            },
            Phase::Query { model, firmware } => {
                if let Some(variant) = self.generations.variant_of(&frame) {
                    let id = self.identity(variant.to_string(), firmware);
                    self.core.finish(out, Outcome::Identity(id));
                } else if self.hooks.normal_answer(&frame) {
                    let id = self.identity(model, firmware);
                    self.core.finish(out, Outcome::Identity(id));
                } else {
                    self.core.fail(out, Reason::UnexpectedAnswer);
                }
            }
        }
    }
}
