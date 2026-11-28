//! The restore declarations of a pack (schema 0.3.17, capability P31, ADR 0032).
//!
//! A pack's protocol may declare, scoped by model codes, the order in which a restore run sets the live items after the
//! image write, and the bounds of the wait for the radio's restart. The declarations reach the driver only through
//! [`crate::DriverPack::restore`]: they are compile-time pack data, and no file, environment variable, option, client or
//! binding call adds, widens or reorders one. A model without a declaration has no restore run.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};
use crate::live_set::LiveSetSet;

/// The schema version that introduced `restore`.
const RESTORE_SINCE: (u64, u64, u64) = (0, 3, 17);

fn spec_err(step: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("restore {step}"),
        message,
    }
}

/// The restore declaration of one model: the live items in the order they are set, and the restart wait bounds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restore {
    /// The key of the declaration.
    pub key: String,
    /// The live item keys, in the order the restore run sets them.
    pub items: Vec<String>,
    /// The longest the restart wait may take, in milliseconds.
    pub limit_ms: u64,
    /// The spacing of the restart probes, in milliseconds.
    pub poll_ms: u64,
}

#[derive(Deserialize)]
struct Restart {
    limit_ms: u64,
    poll_ms: u64,
}

#[derive(Deserialize)]
struct Decl {
    key: String,
    models: Vec<String>,
    items: Vec<String>,
    restart: Restart,
}

#[derive(Deserialize)]
struct Item {
    key: String,
    #[serde(default)]
    set: String,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    restore: Vec<Decl>,
    #[serde(default)]
    items: Vec<Item>,
}

/// The restore declarations of a whole protocol, each with the models it applies to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RestoreSet {
    entries: Vec<(Vec<String>, Restore)>,
}

impl RestoreSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The declaration of `model`, or `None` for a model none names.
    pub fn for_model(&self, model: &str) -> Option<Restore> {
        self.entries
            .iter()
            .find(|(m, _)| m.iter().any(|x| x == model))
            .map(|(_, r)| r.clone())
    }

    /// Every model code a declaration names, sorted.
    pub fn models(&self) -> Vec<String> {
        let all: BTreeSet<&String> = self.entries.iter().flat_map(|(m, _)| m).collect();
        all.into_iter().cloned().collect()
    }
}

/// The restore declarations of a `protocol.json` value, checked (schema 0.3.17). `live_set` is the already loaded
/// live-set options: a link item of a model must be the last item of its restore. A dictionary without the section
/// yields an empty set.
pub(crate) fn load(v: &Value, live_set: &LiveSetSet) -> Result<RestoreSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    if f.restore.is_empty() {
        return Ok(RestoreSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < RESTORE_SINCE) {
        return Err(spec_err(
            &f.restore[0].key,
            "restore needs a schema_version of 0.3.17 or above".to_string(),
        ));
    }
    let mut keys = BTreeSet::new();
    let mut models = BTreeSet::new();
    let mut set = RestoreSet::default();
    for d in f.restore {
        let k = d.key.as_str();
        if !keys.insert(d.key.clone()) {
            return Err(spec_err(k, "listed twice".to_string()));
        }
        if d.models.is_empty() {
            return Err(spec_err(k, "names no model".to_string()));
        }
        for m in &d.models {
            if !models.insert(m.clone()) {
                return Err(spec_err(
                    k,
                    format!("the model {m:?} is listed twice (duplicate model scope)"),
                ));
            }
        }
        if d.items.is_empty() {
            return Err(spec_err(k, "lists no item".to_string()));
        }
        let mut listed = BTreeSet::new();
        for item in &d.items {
            let Some(def) = f.items.iter().find(|i| i.key == *item) else {
                return Err(spec_err(
                    k,
                    format!("the item {item:?} is not a key of items"),
                ));
            };
            if def.set.is_empty() {
                return Err(spec_err(k, format!("the item {item:?} has no set command")));
            }
            if !listed.insert(item.clone()) {
                return Err(spec_err(k, format!("the item {item:?} is listed twice")));
            }
        }
        if d.restart.limit_ms == 0 {
            return Err(spec_err(k, "restart.limit_ms is 0".to_string()));
        }
        if d.restart.poll_ms == 0 || d.restart.poll_ms >= d.restart.limit_ms {
            return Err(spec_err(
                k,
                "restart.poll_ms must be above 0 and below restart.limit_ms".to_string(),
            ));
        }
        for m in &d.models {
            for l in live_set.for_model(m).link() {
                if d.items.last() != Some(&l.item) {
                    return Err(spec_err(
                        k,
                        format!(
                            "the link item {:?} of the model {m:?} must be the last item",
                            l.item
                        ),
                    ));
                }
            }
        }
        set.entries.push((
            d.models,
            Restore {
                key: d.key,
                items: d.items,
                limit_ms: d.restart.limit_ms,
                poll_ms: d.restart.poll_ms,
            },
        ));
    }
    Ok(set)
}
