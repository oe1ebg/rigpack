//! Secret operator values and unlock declarations (schema 0.3.31, capability P57, ADR 0040 WP-A1).
//!
//! A pack's protocol may declare a **secret slot** (an operator value of the type `secret`: a length range in encoded
//! bytes, an encoding and an optional pad byte, no rule and no default) and an **unlock** list: per model scope and per
//! path (read and/or write), the step and frame layout that carry one secret slot and an optional re-lock step and
//! layout.
//!
//! * This is a declaration and its loader checks only. The gate, the driver, the redaction and the shell option come
//!   in later packages. The loader keeps every unlock and re-lock layout out of every `read_allowlist` and `write_set`
//!   rule, so no ordinary rule can admit a credential frame; the gate refuses such a frame by default.
//! * Secret slots are not part of the uint operator value slots ([`crate::operator_value`]): write and restore runs
//!   never see them, and a secret key supplied as an ordinary operator value is refused as unknown.
//! * No secret value is ever held here. This module is sans-IO.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::driver_pack::Identity;
use crate::error::{ProtoError, Result};
use crate::operator_value::{chain, split, Layouts};

/// The schema version that introduced `secret` slots and `unlock`.
const SINCE: (u64, u64, u64) = (0, 3, 31);

fn slot_err(key: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("operator_values {key}"),
        message,
    }
}

fn entry_err(key: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("unlock {key}"),
        message,
    }
}

/// The path of a session that an unlock entry applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum UnlockPath {
    /// A read session.
    Read,
    /// A write session.
    Write,
}

impl UnlockPath {
    fn parse(text: &str) -> Option<UnlockPath> {
        match text {
            "read" => Some(UnlockPath::Read),
            "write" => Some(UnlockPath::Write),
            _ => None,
        }
    }
}

/// The encoding of a secret's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretEncoding {
    /// ASCII bytes.
    Ascii,
    /// UTF-8 bytes.
    Utf8,
}

/// A secret operator value slot: the declaration only, never a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretSlot {
    /// The name the operator would use.
    pub key: String,
    /// The protocol step that sends the frame.
    pub step: String,
    /// The frame layout.
    pub layout: String,
    /// The target field: `name`, or `layout.name`.
    pub field: String,
    /// The smallest length of the secret in encoded bytes.
    pub min: u64,
    /// The largest length of the secret in encoded bytes.
    pub max: u64,
    /// The encoding of the secret.
    pub encoding: SecretEncoding,
    /// The byte that fills the rest of the field, when declared.
    pub pad: Option<u8>,
    /// Whether the operator must supply the secret.
    pub required: bool,
    /// The one-line explanation of the slot.
    pub doc: String,
}

/// A step and the frame layout it sends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockStep {
    /// The protocol step.
    pub step: String,
    /// The frame layout.
    pub layout: String,
}

/// One unlock declaration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnlockEntry {
    /// The key of the entry.
    pub key: String,
    /// The paths the entry applies to.
    pub paths: Vec<UnlockPath>,
    /// The secret slot the unlock frame carries.
    pub secret: SecretSlot,
    /// The unlock step and layout.
    pub unlock: UnlockStep,
    /// The leave step and layout that lock the radio again, when declared.
    pub relock: Option<UnlockStep>,
    /// The one-line explanation of the entry.
    pub doc: String,
    models: Vec<String>,
    firmware: Vec<String>,
}

impl UnlockEntry {
    /// The models the entry applies to.
    pub fn models(&self) -> &[String] {
        &self.models
    }

    /// The firmware list of the entry (empty: every firmware).
    pub fn firmware(&self) -> &[String] {
        &self.firmware
    }

    fn applies(&self, identity: &Identity) -> bool {
        self.models.contains(&identity.model)
            && (self.firmware.is_empty() || self.firmware.contains(&identity.firmware))
    }
}

/// The unlock declarations of a whole protocol.
#[derive(Debug, Clone, Default)]
pub struct UnlockSet {
    items: Vec<UnlockEntry>,
}

impl UnlockSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The entries in declaration order.
    pub fn entries(&self) -> &[UnlockEntry] {
        &self.items
    }

    /// The entry that applies to an identity on a path, or `None` when the identity or the path is out of scope.
    pub fn for_identity(&self, identity: &Identity, path: UnlockPath) -> Option<&UnlockEntry> {
        self.items
            .iter()
            .find(|e| e.paths.contains(&path) && e.applies(identity))
    }
}

#[derive(Deserialize)]
struct Named {
    key: String,
}

#[derive(Deserialize)]
struct SlotDecl {
    key: String,
    models: Vec<String>,
    #[serde(default)]
    firmware: Vec<String>,
    step: String,
    layout: String,
    field: String,
    #[serde(rename = "type")]
    kind: String,
    min: u64,
    max: u64,
    required: bool,
    #[serde(default)]
    encoding: Option<String>,
    #[serde(default)]
    pad: Option<u8>,
    #[serde(default)]
    doc: String,
}

#[derive(Deserialize, Clone)]
struct StepRef {
    step: String,
    layout: String,
}

#[derive(Deserialize)]
struct EntryDecl {
    key: String,
    models: Vec<String>,
    #[serde(default)]
    firmware: Vec<String>,
    paths: Vec<String>,
    secret: String,
    unlock: StepRef,
    #[serde(default)]
    relock: Option<StepRef>,
    #[serde(default)]
    doc: String,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    operator_values: Vec<SlotDecl>,
    #[serde(default)]
    unlock: Vec<EntryDecl>,
    #[serde(default)]
    frame_layouts: Vec<crate::operator_value::LayoutDef>,
    #[serde(default)]
    steps: Vec<Named>,
}

fn overlap(a: &[String], b: &[String]) -> bool {
    a.is_empty() || b.is_empty() || a.iter().any(|x| b.contains(x))
}

/// The checks of one secret slot against the layouts; the width in bytes of its field.
fn check_slot(d: &SlotDecl, steps: &BTreeSet<&String>, layouts: &Layouts) -> Result<SecretSlot> {
    let bad = |m: String| slot_err(&d.key, m);
    if !steps.contains(&d.step) {
        return Err(bad(format!("{:?} is not a step of the protocol", d.step)));
    }
    let Some(layout) = layouts.get(&d.layout) else {
        return Err(bad(format!("{:?} is not a frame layout", d.layout)));
    };
    if layout.kind != "binary" {
        return Err(bad(format!(
            "the layout {:?} is not a binary layout",
            d.layout
        )));
    }
    let Some(ch) = chain(layouts, &d.layout, &d.field) else {
        return Err(bad(format!(
            "{:?} is not a field of the layout {:?} or of its payload layouts",
            d.field, d.layout
        )));
    };
    if d.min > d.max {
        return Err(bad(format!("min {} is greater than max {}", d.min, d.max)));
    }
    let (_, name) = split(&d.field);
    let width = ch
        .last()
        .and_then(|k| layouts.get(k))
        .and_then(|l| l.fields.iter().find(|f| f.name == name))
        .map_or(0, |f| f.width);
    if d.max > width as u64 {
        return Err(bad(format!(
            "max {} is above the {width} byte field {:?}",
            d.max, d.field
        )));
    }
    if let Some(c) = ch
        .iter()
        .filter_map(|k| layouts.get(k).and_then(|l| l.checksum.as_ref()))
        .find(|c| c.kind != "sum8")
    {
        return Err(bad(format!(
            "the checksum kind {:?} cannot be recomputed",
            c.kind
        )));
    }
    let encoding = match d.encoding.as_deref() {
        Some("ascii") => SecretEncoding::Ascii,
        Some("utf-8") => SecretEncoding::Utf8,
        other => return Err(bad(format!("the encoding {other:?} is not ascii or utf-8"))),
    };
    Ok(SecretSlot {
        key: d.key.clone(),
        step: d.step.clone(),
        layout: d.layout.clone(),
        field: d.field.clone(),
        min: d.min,
        max: d.max,
        encoding,
        pad: d.pad,
        required: d.required,
        doc: d.doc.clone(),
    })
}

/// The unlock declarations of a `protocol.json` value (schema 0.3.31). A dictionary without secret slots and without
/// the section yields an empty set. Every refusal names the slot key or the entry key and the reason.
pub(crate) fn load(v: &Value) -> Result<UnlockSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| slot_err("-", e.to_string()))?;
    let has_secret = f.operator_values.iter().any(|d| d.kind == "secret");
    if !has_secret && f.unlock.is_empty() {
        return Ok(UnlockSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(
            match f.operator_values.iter().find(|d| d.kind == "secret") {
                Some(d) => slot_err(
                    &d.key,
                    "a secret slot needs a schema_version of 0.3.31 or above".to_string(),
                ),
                None => ProtoError::Spec {
                    step: "unlock".to_string(),
                    message: "the section unlock needs a schema_version of 0.3.31 or above"
                        .to_string(),
                },
            },
        );
    }
    let steps: BTreeSet<&String> = f.steps.iter().map(|s| &s.key).collect();
    let layouts: Layouts = f
        .frame_layouts
        .iter()
        .map(|l| (l.key.clone(), l.clone()))
        .collect();

    // The slots: unique among every operator value slot, then the checks of each secret slot.
    let mut keys = BTreeSet::new();
    let mut slots = Vec::new();
    for d in &f.operator_values {
        if !keys.insert(d.key.clone()) {
            return Err(slot_err(&d.key, "the key is listed twice".to_string()));
        }
        if d.kind == "secret" {
            slots.push(check_slot(d, &steps, &layouts)?);
        }
    }

    // The entries.
    let mut entry_keys = BTreeSet::new();
    let mut items: Vec<UnlockEntry> = Vec::new();
    for e in &f.unlock {
        let bad = |m: String| entry_err(&e.key, m);
        if !entry_keys.insert(e.key.clone()) {
            return Err(bad("the key is listed twice".to_string()));
        }
        let Some(slot) = slots.iter().find(|s| s.key == e.secret) else {
            return Err(bad(if keys.contains(&e.secret) {
                format!("{:?} is not a secret operator value slot", e.secret)
            } else {
                format!("{:?} is not a declared operator value slot", e.secret)
            }));
        };
        if !steps.contains(&e.unlock.step) {
            return Err(bad(format!(
                "the unlock step {:?} is not a step of the protocol",
                e.unlock.step
            )));
        }
        if !layouts.contains_key(&e.unlock.layout) {
            return Err(bad(format!(
                "the unlock layout {:?} is not a frame layout",
                e.unlock.layout
            )));
        }
        if let Some(r) = &e.relock {
            if !steps.contains(&r.step) {
                return Err(bad(format!(
                    "the relock step {:?} is not a step of the protocol",
                    r.step
                )));
            }
            if !layouts.contains_key(&r.layout) {
                return Err(bad(format!(
                    "the relock layout {:?} is not a frame layout",
                    r.layout
                )));
            }
            if r.step == e.unlock.step {
                return Err(bad(format!(
                    "the relock step {:?} is the unlock step",
                    r.step
                )));
            }
        }
        if e.unlock.step != slot.step || e.unlock.layout != slot.layout {
            return Err(bad(format!(
                "the unlock step {:?} and layout {:?} differ from the step {:?} and layout {:?} of the secret slot {:?}",
                e.unlock.step, e.unlock.layout, slot.step, slot.layout, slot.key
            )));
        }
        let decl = f
            .operator_values
            .iter()
            .find(|d| d.key == slot.key)
            .expect("the slot has a declaration");
        if let Some(m) = e.models.iter().find(|m| !decl.models.contains(m)) {
            return Err(bad(format!(
                "the model {m:?} is not a model of the secret slot {:?}",
                slot.key
            )));
        }
        if !decl.firmware.is_empty() {
            if e.firmware.is_empty() {
                return Err(bad(format!(
                    "the secret slot {:?} has a firmware list and the entry has none",
                    slot.key
                )));
            }
            if let Some(x) = e.firmware.iter().find(|x| !decl.firmware.contains(x)) {
                return Err(bad(format!(
                    "the firmware {x:?} is not a firmware of the secret slot {:?}",
                    slot.key
                )));
            }
        }
        let paths: Vec<UnlockPath> = e
            .paths
            .iter()
            .filter_map(|p| UnlockPath::parse(p))
            .collect();
        for other in &items {
            if !overlap(&other.firmware, &e.firmware) {
                continue;
            }
            if let Some(m) = e.models.iter().find(|m| other.models.contains(m)) {
                if let Some(p) = paths.iter().find(|p| other.paths.contains(p)) {
                    return Err(bad(format!(
                        "the model {m:?} and the path {p:?} are also declared by the entry {:?}",
                        other.key
                    )));
                }
            }
        }
        items.push(UnlockEntry {
            key: e.key.clone(),
            paths,
            secret: slot.clone(),
            unlock: UnlockStep {
                step: e.unlock.step.clone(),
                layout: e.unlock.layout.clone(),
            },
            relock: e.relock.as_ref().map(|r| UnlockStep {
                step: r.step.clone(),
                layout: r.layout.clone(),
            }),
            doc: e.doc.clone(),
            models: e.models.clone(),
            firmware: e.firmware.clone(),
        });
    }

    // Every secret slot is named by exactly one entry.
    for s in &slots {
        let named = f.unlock.iter().filter(|e| e.secret == s.key).count();
        if named != 1 {
            return Err(slot_err(
                &s.key,
                format!("{named} unlock entries name the slot, exactly one is needed"),
            ));
        }
    }

    // No ordinary rule admits an unlock or re-lock frame.
    for section in ["read_allowlist", "write_set"] {
        for r in v[section].as_array().into_iter().flatten() {
            let Some(layout) = r["match"]["layout"].as_str() else {
                continue;
            };
            let hit = items.iter().find(|e| {
                e.unlock.layout == layout || e.relock.as_ref().is_some_and(|x| x.layout == layout)
            });
            if let Some(e) = hit {
                return Err(ProtoError::Rules {
                    id: r["id"].as_str().unwrap_or("-").to_string(),
                    message: format!(
                        "the entry in {section} matches the layout {layout}, which the unlock entry {:?} uses for a credential frame: no ordinary rule may admit it",
                        e.key
                    ),
                });
            }
        }
    }
    Ok(UnlockSet { items })
}
