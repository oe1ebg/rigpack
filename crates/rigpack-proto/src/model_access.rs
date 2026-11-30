//! The per-model access declaration of a pack (schema 0.3.24, capability P43, ADR 0033 approval (c)).
//!
//! A pack's protocol may declare, per model code, whether the image read and the write are allowed for it. A model
//! without an entry is allowed on both paths. The verification status of a model is not declared here: it comes only
//! from the pack's version dictionary ([`rigpack_spec::Spec::model_status`]). The declarations reach the driver only
//! through [`crate::DriverPack::model_access`]: they are compile-time pack data, and nothing at run time supplies or
//! changes one.

use std::collections::BTreeSet;

use rigpack_spec::ModelStatus;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

/// The schema version that introduced `model_access`.
const SINCE: (u64, u64, u64) = (0, 3, 24);

fn spec_err(step: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("model_access {step}"),
        message,
    }
}

/// What the driver learns about a model code: its verification status and its two allowances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelAccess {
    /// The verification status, from the pack's version dictionary.
    pub status: ModelStatus,
    /// Whether the image read of the model is allowed.
    pub read: bool,
    /// Whether a write to the model is allowed.
    pub write: bool,
}

#[derive(Deserialize)]
struct Entry {
    model: String,
    read: bool,
    write: bool,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    model_access: Vec<Entry>,
}

/// The access declarations of a whole protocol.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModelAccessSet {
    entries: Vec<(String, bool, bool)>,
}

impl ModelAccessSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The `(read, write)` allowances of `model`: both true for a model without an entry.
    pub fn allowances(&self, model: &str) -> (bool, bool) {
        self.entries
            .iter()
            .find(|(m, _, _)| m == model)
            .map_or((true, true), |(_, r, w)| (*r, *w))
    }

    /// The access of `model` with the status the caller got from the pack's version dictionary.
    pub fn access(&self, model: &str, status: ModelStatus) -> ModelAccess {
        let (read, write) = self.allowances(model);
        ModelAccess {
            status,
            read,
            write,
        }
    }

    /// Every model code an entry names, sorted.
    pub fn models(&self) -> Vec<String> {
        let all: BTreeSet<&String> = self.entries.iter().map(|(m, _, _)| m).collect();
        all.into_iter().cloned().collect()
    }
}

/// The access declarations of a `protocol.json` value, checked (schema 0.3.24). A dictionary without the section yields
/// an empty set. Whether a model is a model of the pack is checked by [`crate::Protocol::from_spec`].
pub(crate) fn load(v: &Value) -> Result<ModelAccessSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    if f.model_access.is_empty() {
        return Ok(ModelAccessSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(spec_err(
            &f.model_access[0].model,
            "model_access needs a schema_version of 0.3.24 or above".to_string(),
        ));
    }
    let mut seen = BTreeSet::new();
    let mut set = ModelAccessSet::default();
    for e in f.model_access {
        if !seen.insert(e.model.clone()) {
            return Err(spec_err(
                &e.model,
                format!("the model {:?} is listed twice", e.model),
            ));
        }
        if e.write && !e.read {
            return Err(spec_err(
                &e.model,
                format!(
                    "the model {:?} allows the write but not the read, and a write needs its backup read",
                    e.model
                ),
            ));
        }
        set.entries.push((e.model, e.read, e.write));
    }
    Ok(set)
}
