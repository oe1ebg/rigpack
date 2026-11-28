//! The live-set options of a pack (schema 0.3.16, capability P30, ADR 0032, owner approval (d)).
//!
//! A pack's protocol may declare, scoped by model codes, which live items a live set restores to their backup value
//! when it ends (the temporary items) and which items change the link parameters (the link items, each with an opt-in
//! flag). The declarations reach the driver only through [`crate::DriverPack::live_set_options`]: they are compile-time
//! pack data, and no file, environment variable, option, client or binding call adds, widens, moves or switches off
//! one. A model without a declaration has [`LiveSetOptions::default`], and its live set keeps the rules it had before.
//!
//! The restore of a temporary item is its own declared set command filled with the value read before the set. There is
//! no other restore frame: the driver builds it with the pack's live-set machine for the pairs to restore, so the
//! frames pass the write-path gate like every other live-set frame.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

/// The schema version that introduced `live_set`.
const LIVE_SET_SINCE: (u64, u64, u64) = (0, 3, 16);

fn spec_err(step: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("live_set {step}"),
        message,
    }
}

/// A link-changing item of a model with its opt-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkItem {
    /// The key of the live item.
    pub item: String,
    /// Whether the pack lets a request set this item. Without it the request is refused before anything is opened.
    pub opt_in: bool,
}

/// The live-set options of one model: the items restored at the end of a live set and the link items.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveSetOptions {
    temporary: Vec<String>,
    link: Vec<LinkItem>,
}

impl LiveSetOptions {
    /// Options of a pack, for a pack that builds them in code (its tests).
    pub fn new(temporary: Vec<String>, link: Vec<LinkItem>) -> LiveSetOptions {
        LiveSetOptions { temporary, link }
    }

    /// Whether the model declares nothing. Such a model keeps the live-set rules without the options.
    pub fn is_empty(&self) -> bool {
        self.temporary.is_empty() && self.link.is_empty()
    }

    /// The keys of the temporary items, in declaration order.
    pub fn temporary(&self) -> &[String] {
        &self.temporary
    }

    /// The link items, in declaration order.
    pub fn link(&self) -> &[LinkItem] {
        &self.link
    }

    /// Whether `key` is a temporary item.
    pub fn is_temporary(&self, key: &str) -> bool {
        self.temporary.iter().any(|k| k == key)
    }

    /// The link declaration of `key`, when it is a link item.
    pub fn link_item(&self, key: &str) -> Option<&LinkItem> {
        self.link.iter().find(|l| l.item == key)
    }
}

#[derive(Deserialize)]
struct Temporary {
    item: String,
    restore: String,
}

#[derive(Deserialize)]
struct Link {
    item: String,
    opt_in: bool,
}

#[derive(Deserialize)]
struct Decl {
    key: String,
    models: Vec<String>,
    #[serde(default)]
    temporary: Vec<Temporary>,
    #[serde(default)]
    link: Vec<Link>,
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
    live_set: Vec<Decl>,
    #[serde(default)]
    items: Vec<Item>,
}

/// The live-set declarations of a whole protocol, each with the models it applies to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LiveSetSet {
    entries: Vec<(Vec<String>, LiveSetOptions)>,
}

impl LiveSetSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// The options of `model`: empty for a model none names.
    pub fn for_model(&self, model: &str) -> LiveSetOptions {
        self.entries
            .iter()
            .find(|(m, _)| m.iter().any(|x| x == model))
            .map(|(_, o)| o.clone())
            .unwrap_or_default()
    }

    /// Every model code a declaration names, sorted.
    pub fn models(&self) -> Vec<String> {
        let all: BTreeSet<&String> = self.entries.iter().flat_map(|(m, _)| m).collect();
        all.into_iter().cloned().collect()
    }
}

/// The live-set options of a `protocol.json` value, checked (schema 0.3.16). A dictionary without the section yields
/// an empty set.
pub(crate) fn load(v: &Value) -> Result<LiveSetSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    if f.live_set.is_empty() {
        return Ok(LiveSetSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < LIVE_SET_SINCE) {
        return Err(spec_err(
            &f.live_set[0].key,
            "live_set needs a schema_version of 0.3.16 or above".to_string(),
        ));
    }
    let mut keys = BTreeSet::new();
    let mut models = BTreeSet::new();
    let mut set = LiveSetSet::default();
    for d in f.live_set {
        let k = d.key.as_str();
        if !keys.insert(d.key.clone()) {
            return Err(spec_err(k, "listed twice".to_string()));
        }
        if d.models.is_empty() {
            return Err(spec_err(k, "names no model".to_string()));
        }
        let mut own = BTreeSet::new();
        for m in &d.models {
            if !own.insert(m.clone()) || !models.insert(m.clone()) {
                return Err(spec_err(
                    k,
                    format!("the model {m:?} is listed twice (duplicate model scope)"),
                ));
            }
        }
        let mut listed = BTreeSet::new();
        let mut check = |item: &str| -> Result<()> {
            let Some(def) = f.items.iter().find(|i| i.key == item) else {
                return Err(spec_err(
                    k,
                    format!("the item {item:?} is not a key of items"),
                ));
            };
            if def.set.is_empty() {
                return Err(spec_err(k, format!("the item {item:?} has no set command")));
            }
            if !listed.insert(item.to_string()) {
                return Err(spec_err(k, format!("the item {item:?} is listed twice")));
            }
            Ok(())
        };
        let mut temporary = Vec::new();
        for t in &d.temporary {
            check(&t.item)?;
            if t.restore != "set" {
                return Err(spec_err(
                    k,
                    format!(
                        "the item {:?} names the restore {:?}; only `set` exists",
                        t.item, t.restore
                    ),
                ));
            }
            temporary.push(t.item.clone());
        }
        let mut link = Vec::new();
        for l in &d.link {
            if temporary.contains(&l.item) {
                return Err(spec_err(
                    k,
                    format!("the item {:?} is both temporary and link-changing", l.item),
                ));
            }
            check(&l.item)?;
            link.push(LinkItem {
                item: l.item.clone(),
                opt_in: l.opt_in,
            });
        }
        set.entries
            .push((d.models, LiveSetOptions { temporary, link }));
    }
    Ok(set)
}
