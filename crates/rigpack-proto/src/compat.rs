//! The model compatibility declaration of a pack (schema 0.3.25, capability P45, ADR 0033 approval (e)).
//!
//! A pack's protocol may declare the fixed **positions** of the model string in an image and directed **pairs** of an
//! image model and a radio model. A pair has one of two outcomes: `write_as_is` (the image is written as it is, the
//! bytes at the declared positions come from the radio's backup so that the radio keeps its model string) or `convert`
//! (the image is converted by a named rule of the pack's conversion dictionary with fixed parameters, over the radio's
//! backup as template). Every undeclared pair stays a `model-mismatch`. The set is a compile-time declaration of the
//! pack: it reaches the driver only through [`crate::DriverPack::compat`], and nothing at run time (file, environment,
//! configuration, client) adds a pair, changes an outcome or selects a conversion. The decision itself is the pure
//! function of `write_policy`; this module holds the data, the loader's rules and the byte helpers.

use std::collections::{BTreeMap, BTreeSet};

use rigpack_spec::{ModelStatus, Spec};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};
use crate::variant::VariantSet;

/// The schema version that introduced `model_compatibility`.
const SINCE: (u64, u64, u64) = (0, 3, 25);

fn spec_err(what: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("model_compatibility {what}"),
        message,
    }
}

/// A fixed position of the model string in an image.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelPosition {
    /// The offset of the model string.
    pub offset: usize,
    /// Its size in bytes.
    pub size: usize,
}

/// What the driver does with a declared pair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompatOutcome {
    /// Write the image as it is, with the radio's own bytes at the declared model-string positions.
    WriteAsIs,
    /// Convert the image by the named rule of the pack's conversion dictionary, with fixed integer parameters.
    Convert {
        /// The key of the rule.
        conversion: String,
        /// The fixed values of the rule's parameters.
        params: BTreeMap<String, i64>,
    },
}

impl CompatOutcome {
    /// The conversion key of a convert outcome.
    pub fn conversion(&self) -> Option<&str> {
        match self {
            CompatOutcome::WriteAsIs => None,
            CompatOutcome::Convert { conversion, .. } => Some(conversion),
        }
    }
}

/// A declared directed pair: an image of model `image` may be written to a radio of model `radio`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatPair {
    /// The model code of the image.
    pub image: String,
    /// The model code of the radio.
    pub radio: String,
    /// What the driver does.
    pub outcome: CompatOutcome,
}

/// How the driver settled the model difference of a write, as a report names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CompatKind {
    /// The models are equal.
    SameModel,
    /// A declared variant pair, confirmed by the operator.
    Variant,
    /// A declared write-as-is pair.
    WriteAsIs,
    /// A declared convert pair.
    Convert,
}

impl CompatKind {
    /// The name in the results schema.
    pub fn name(self) -> &'static str {
        match self {
            CompatKind::SameModel => "same-model",
            CompatKind::Variant => "variant",
            CompatKind::WriteAsIs => "write-as-is",
            CompatKind::Convert => "convert",
        }
    }
}

/// The result of a write's model decision as the report shows it (`compatibility` of a written or unchanged report).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompatResult {
    /// The model of the image.
    pub image_model: String,
    /// The model of the radio (its backup).
    pub radio_model: String,
    /// How the difference was settled.
    pub kind: CompatKind,
    /// The conversion key (convert only).
    pub conversion: Option<String>,
}

/// A pair declared for the image's model, as the dry run reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedCompat {
    /// The radio model.
    pub radio: String,
    /// The outcome.
    pub kind: CompatKind,
    /// The conversion key (convert only).
    pub conversion: Option<String>,
}

#[derive(Deserialize)]
struct PositionDecl {
    offset: usize,
    size: usize,
}

#[derive(Deserialize)]
struct PairDecl {
    image: String,
    radio: String,
    outcome: String,
    #[serde(default)]
    conversion: Option<String>,
    #[serde(default)]
    params: Option<BTreeMap<String, i64>>,
}

#[derive(Deserialize)]
struct SetDecl {
    positions: Vec<PositionDecl>,
    pairs: Vec<PairDecl>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    model_compatibility: Option<SetDecl>,
}

/// The compatibility set of a pack (empty for a pack without one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompatSet {
    positions: Vec<ModelPosition>,
    pairs: Vec<CompatPair>,
}

impl CompatSet {
    /// A set from declared positions and pairs, unchecked (a pack that builds its set in code). The loader checks a
    /// dictionary's set; use [`CompatSet::check`] for the same rules on a set built in code.
    pub fn new(positions: Vec<ModelPosition>, pairs: Vec<CompatPair>) -> CompatSet {
        CompatSet { positions, pairs }
    }

    /// The declared model-string positions.
    pub fn positions(&self) -> &[ModelPosition] {
        &self.positions
    }

    /// The declared pairs, in declaration order.
    pub fn pairs(&self) -> &[CompatPair] {
        &self.pairs
    }

    /// Whether the set declares nothing.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty() && self.positions.is_empty()
    }

    /// The declared pair of an image model and a radio model (directed).
    pub fn pair(&self, image: &str, radio: &str) -> Option<&CompatPair> {
        self.pairs
            .iter()
            .find(|p| p.image == image && p.radio == radio)
    }

    /// The pairs declared for `image` as image model, as the dry run reports them, in declaration order.
    pub fn planned_for(&self, image: &str) -> Vec<PlannedCompat> {
        self.pairs
            .iter()
            .filter(|p| p.image == image)
            .map(|p| PlannedCompat {
                radio: p.radio.clone(),
                kind: match p.outcome {
                    CompatOutcome::WriteAsIs => CompatKind::WriteAsIs,
                    CompatOutcome::Convert { .. } => CompatKind::Convert,
                },
                conversion: p.outcome.conversion().map(str::to_string),
            })
            .collect()
    }

    /// The texts of `image` at the declared positions: the bytes of a position with trailing NUL and space bytes
    /// trimmed. A position that ends past the image yields the bytes that exist.
    pub fn texts(&self, image: &[u8]) -> Vec<Vec<u8>> {
        self.positions
            .iter()
            .map(|p| {
                let start = p.offset.min(image.len());
                let end = (p.offset + p.size).min(image.len());
                let mut t = image[start..end].to_vec();
                while matches!(t.last(), Some(0 | b' ')) {
                    t.pop();
                }
                t
            })
            .collect()
    }

    /// The image of a write-as-is outcome: `image` with the bytes at every declared position replaced by the bytes at
    /// the same position of `backup`. Every other byte is `image` unchanged. A position that does not fit one of the
    /// two images is left as it is in `image`.
    pub fn transfer(&self, image: &[u8], backup: &[u8]) -> Vec<u8> {
        let mut out = image.to_vec();
        for p in &self.positions {
            let end = p.offset + p.size;
            if end <= out.len() && end <= backup.len() {
                out[p.offset..end].copy_from_slice(&backup[p.offset..end]);
            }
        }
        out
    }

    /// Check the rules that need only the set and the variant set: a position for the pairs, no empty or overlapping
    /// position, two different models per pair, no pair twice, no pair that is a declared variant pair, and the shape
    /// of each outcome.
    pub fn check(&self, variants: &VariantSet) -> Result<()> {
        if self.pairs.is_empty() && self.positions.is_empty() {
            return Ok(());
        }
        if !self.pairs.is_empty() && self.positions.is_empty() {
            return Err(spec_err(
                "positions",
                "pairs are declared without a model-string position".to_string(),
            ));
        }
        for p in &self.positions {
            if p.size == 0 {
                return Err(spec_err(
                    &format!("position {}", p.offset),
                    format!("the position at offset {} has size 0", p.offset),
                ));
            }
        }
        for (i, a) in self.positions.iter().enumerate() {
            for b in &self.positions[i + 1..] {
                if a.offset < b.offset + b.size && b.offset < a.offset + a.size {
                    return Err(spec_err(
                        &format!("position {}", a.offset),
                        format!(
                            "the position at offset {} (size {}) overlaps the position at offset {} (size {})",
                            a.offset, a.size, b.offset, b.size
                        ),
                    ));
                }
            }
        }
        let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
        for p in &self.pairs {
            let what = format!("pair {} to {}", p.image, p.radio);
            if p.image == p.radio {
                return Err(spec_err(
                    &what,
                    format!("a pair names the model {:?} twice", p.image),
                ));
            }
            if !seen.insert((p.image.as_str(), p.radio.as_str())) {
                return Err(spec_err(
                    &what,
                    format!(
                        "the pair of image {:?} and radio {:?} is listed twice",
                        p.image, p.radio
                    ),
                ));
            }
            if variants.pair_fields(&p.image, &p.radio).is_some() {
                return Err(spec_err(
                    &what,
                    format!(
                        "the pair of {:?} and {:?} is also a declared variant pair",
                        p.image, p.radio
                    ),
                ));
            }
        }
        Ok(())
    }

    /// Check the rules that need the pack's spec: every model is a model of the pack's version dictionary and every
    /// convert pair names a rule of the conversion dictionary that converts the image format to itself, with exactly
    /// the rule's parameters, each inside its range.
    pub fn check_spec(&self, spec: &Spec) -> Result<()> {
        for p in &self.pairs {
            let what = format!("pair {} to {}", p.image, p.radio);
            for m in [&p.image, &p.radio] {
                if matches!(spec.model_status(m), ModelStatus::Unknown) {
                    return Err(spec_err(
                        &what,
                        format!("the model {m:?} is not a model of the pack"),
                    ));
                }
            }
            let CompatOutcome::Convert { conversion, params } = &p.outcome else {
                continue;
            };
            let Some(rule) = spec.conversions.iter().find(|r| &r.key == conversion) else {
                return Err(spec_err(
                    &what,
                    format!("the conversion {conversion:?} is not a rule of the pack"),
                ));
            };
            if rule.source.format != rule.target {
                return Err(spec_err(
                    &what,
                    format!(
                        "the conversion {conversion:?} converts {} to {}, not an image format to itself",
                        rule.source.format, rule.target
                    ),
                ));
            }
            for d in &rule.params {
                let Some(v) = params.get(&d.key) else {
                    return Err(spec_err(
                        &what,
                        format!(
                            "the conversion {conversion:?} needs the parameter {:?}",
                            d.key
                        ),
                    ));
                };
                if d.min.is_some_and(|m| *v < m) || d.max.is_some_and(|m| *v > m) {
                    return Err(spec_err(
                        &what,
                        format!(
                            "the parameter {:?} of the conversion {conversion:?} is outside the rule's range",
                            d.key
                        ),
                    ));
                }
            }
            if let Some(k) = params
                .keys()
                .find(|k| !rule.params.iter().any(|d| &d.key == *k))
            {
                return Err(spec_err(
                    &what,
                    format!("the conversion {conversion:?} declares no parameter {k:?}"),
                ));
            }
        }
        Ok(())
    }

    /// Every model code a pair names, sorted.
    pub fn models(&self) -> Vec<String> {
        let all: BTreeSet<&String> = self
            .pairs
            .iter()
            .flat_map(|p| [&p.image, &p.radio])
            .collect();
        all.into_iter().cloned().collect()
    }
}

/// The compatibility set of a `protocol.json` value (schema 0.3.25): the shape rules of each pair. The rules that need
/// the variant set or the pack's spec are [`CompatSet::check`] and [`CompatSet::check_spec`], which
/// [`crate::Protocol`] applies. A dictionary without the section yields an empty set.
pub(crate) fn load(v: &Value) -> Result<CompatSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    let Some(decl) = f.model_compatibility else {
        return Ok(CompatSet::default());
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(spec_err(
            "-",
            "model_compatibility needs a schema_version of 0.3.25 or above".to_string(),
        ));
    }
    let mut pairs = Vec::new();
    for p in decl.pairs {
        let what = format!("pair {} to {}", p.image, p.radio);
        let outcome = match p.outcome.as_str() {
            "write_as_is" => {
                if p.conversion.is_some() || p.params.is_some() {
                    return Err(spec_err(
                        &what,
                        "a write_as_is pair carries no conversion and no params".to_string(),
                    ));
                }
                CompatOutcome::WriteAsIs
            }
            "convert" => CompatOutcome::Convert {
                conversion: p.conversion.ok_or_else(|| {
                    spec_err(&what, "a convert pair needs a conversion".to_string())
                })?,
                params: p.params.unwrap_or_default(),
            },
            other => {
                return Err(spec_err(
                    &what,
                    format!("the outcome {other:?} is not write_as_is or convert"),
                ))
            }
        };
        pairs.push(CompatPair {
            image: p.image,
            radio: p.radio,
            outcome,
        });
    }
    Ok(CompatSet {
        positions: decl
            .positions
            .into_iter()
            .map(|p| ModelPosition {
                offset: p.offset,
                size: p.size,
            })
            .collect(),
        pairs,
    })
}
