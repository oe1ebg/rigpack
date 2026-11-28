//! The variant set: the soft model mismatch (schema 0.3.12, capability P34, ADR 0027, ADR 0032).
//!
//! A pack's protocol may declare **variant fields** and **model pairs** that differ only in them. A pair is unordered.
//! The driver compares the image model with the radio model: equal models pass; a declared pair passes only when the
//! operator confirmed that difference for this write (otherwise `variant-confirmation-required`); every other
//! difference is a `model-mismatch`. The set is a compile-time declaration of the pack: it reaches the driver only
//! through [`crate::DriverPack::variants`], and nothing at run time (file, environment, configuration, client) adds a
//! field or a pair. The set widens no gate rule and changes no image policy decision.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

fn spec_err(message: String) -> ProtoError {
    ProtoError::Spec {
        step: "variant_set".to_string(),
        message,
    }
}

#[derive(Deserialize)]
struct FieldDecl {
    key: String,
}

#[derive(Deserialize)]
struct PairDecl {
    models: Vec<String>,
    fields: Vec<String>,
}

#[derive(Deserialize)]
struct SetDecl {
    fields: Vec<FieldDecl>,
    pairs: Vec<PairDecl>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    variant_set: Option<SetDecl>,
}

/// A declared pair of models and the variant fields they differ in. The pair is unordered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VariantPair {
    /// The two model codes, in the declared order (the pair is unordered).
    pub models: [String; 2],
    /// The variant field keys the two models differ in.
    pub fields: Vec<String>,
}

/// A model that differs from another only in declared variant fields, as the dry run reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedVariant {
    /// The other model.
    pub model: String,
    /// The variant fields the two models differ in.
    pub fields: Vec<String>,
}

/// The variant set of a pack (empty for a pack without one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VariantSet {
    fields: Vec<String>,
    pairs: Vec<VariantPair>,
}

impl VariantSet {
    /// A set from declared fields and pairs, unchecked (a pack that builds its set in code). The loader checks a
    /// dictionary's set; use [`VariantSet::check`] for the same rules on a set built in code.
    pub fn new(fields: Vec<String>, pairs: Vec<VariantPair>) -> VariantSet {
        VariantSet { fields, pairs }
    }

    /// The declared variant field keys.
    pub fn fields(&self) -> &[String] {
        &self.fields
    }

    /// The declared pairs.
    pub fn pairs(&self) -> &[VariantPair] {
        &self.pairs
    }

    /// Whether the set declares nothing.
    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// The fields in which `a` and `b` differ when they form a declared pair, in either order.
    pub fn pair_fields(&self, a: &str, b: &str) -> Option<&[String]> {
        self.pairs
            .iter()
            .find(|p| {
                (p.models[0] == a && p.models[1] == b) || (p.models[0] == b && p.models[1] == a)
            })
            .map(|p| p.fields.as_slice())
    }

    /// Every model that forms a declared pair with `model`, with the fields they differ in, in declaration order.
    pub fn variants_of(&self, model: &str) -> Vec<PlannedVariant> {
        self.pairs
            .iter()
            .filter_map(|p| {
                let other = if p.models[0] == model {
                    &p.models[1]
                } else if p.models[1] == model {
                    &p.models[0]
                } else {
                    return None;
                };
                Some(PlannedVariant {
                    model: other.clone(),
                    fields: p.fields.clone(),
                })
            })
            .collect()
    }

    /// Check the rules of the schema on this set: unique field keys, two different models per pair, no pair twice (in
    /// either order), at least one field per pair and only declared field keys.
    pub fn check(&self) -> Result<()> {
        let mut keys = BTreeSet::new();
        for k in &self.fields {
            if !keys.insert(k) {
                return Err(spec_err(format!("variant field {k:?} is listed twice")));
            }
        }
        let mut seen: BTreeSet<(&str, &str)> = BTreeSet::new();
        for p in &self.pairs {
            let [a, b] = &p.models;
            if a == b {
                return Err(spec_err(format!("a pair names the model {a:?} twice")));
            }
            let order = if a <= b {
                (a.as_str(), b.as_str())
            } else {
                (b.as_str(), a.as_str())
            };
            if !seen.insert(order) {
                return Err(spec_err(format!(
                    "the pair of {a:?} and {b:?} is listed twice"
                )));
            }
            if p.fields.is_empty() {
                return Err(spec_err(format!(
                    "the pair of {a:?} and {b:?} has no variant field"
                )));
            }
            if let Some(f) = p.fields.iter().find(|f| !keys.contains(f)) {
                return Err(spec_err(format!(
                    "the pair of {a:?} and {b:?} names the field {f:?}, which the set does not declare"
                )));
            }
        }
        Ok(())
    }
}

/// The variant set of a `protocol.json` value, checked (schema 0.3.12). A dictionary without the section yields an
/// empty set.
pub(crate) fn load(v: &Value) -> Result<VariantSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err(e.to_string()))?;
    let Some(decl) = f.variant_set else {
        return Ok(VariantSet::default());
    };
    let mut pairs = Vec::new();
    for p in decl.pairs {
        let [a, b]: [String; 2] = p.models.try_into().map_err(|m: Vec<String>| {
            spec_err(format!("a pair names {} models, not two", m.len()))
        })?;
        pairs.push(VariantPair {
            models: [a, b],
            fields: p.fields,
        });
    }
    let set = VariantSet {
        fields: decl.fields.into_iter().map(|f| f.key).collect(),
        pairs,
    };
    set.check()?;
    Ok(set)
}
