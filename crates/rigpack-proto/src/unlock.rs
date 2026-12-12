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
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::credential::SecretValue;
use crate::driver_pack::Identity;
use crate::error::{ProtoError, Result};
use crate::operator_value::{chain, fill_with, split, Layouts};

/// The schema version that introduced `secret` slots and `unlock`.
const SINCE: (u64, u64, u64) = (0, 3, 31);

/// The schema version that introduced `credential_allowlist` (ADR 0040 WP-A2).
const CREDENTIAL_SINCE: (u64, u64, u64) = (0, 3, 33);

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

impl SecretSlot {
    /// Whether `secret` fits the slot: the declared encoding and a length inside the declared range.
    pub fn accepts(&self, secret: &SecretValue) -> bool {
        let n = secret.len() as u64;
        let encoded = match self.encoding {
            SecretEncoding::Ascii => secret.is_ascii(),
            SecretEncoding::Utf8 => secret.is_utf8(),
        };
        encoded && (self.min..=self.max).contains(&n)
    }

    /// The name of the slot's encoding, as the dictionary spells it.
    pub fn encoding_name(&self) -> &'static str {
        match self.encoding {
            SecretEncoding::Ascii => "ascii",
            SecretEncoding::Utf8 => "utf-8",
        }
    }
}

/// How the kit fills the secret into the unlock frame: the layouts and the chain to the target field. It carries no
/// secret value.
#[derive(Debug, Clone)]
struct Fill {
    layouts: Arc<Layouts>,
    chain: Vec<String>,
}

impl PartialEq for Fill {
    fn eq(&self, other: &Fill) -> bool {
        self.chain == other.chain
    }
}

impl Eq for Fill {}

#[derive(Debug, Clone, Deserialize)]
struct RawField {
    name: String,
    offset: usize,
    width: usize,
}

#[derive(Debug, Clone, Deserialize)]
struct RawChecksum {
    start: i64,
    end: i64,
    at: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct RawPayload {
    start: i64,
    end: i64,
}

#[derive(Debug, Clone, Deserialize)]
struct RawLayout {
    key: String,
    #[serde(default)]
    fields: Vec<RawField>,
    #[serde(default)]
    checksum: Option<RawChecksum>,
    #[serde(default)]
    payload: Option<RawPayload>,
}

/// One layout of the chain to the secret field, as far as the secret ranges need it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct RangeLevel {
    payload: Option<(i64, i64)>,
    checksum: Option<(i64, i64, i64)>,
}

/// Where the secret lives in a frame: the field and the layouts' checksums above it. It carries no secret value.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Where {
    offset: usize,
    width: usize,
    levels: Vec<RangeLevel>,
}

fn rel(v: i64, n: usize) -> i64 {
    if v < 0 {
        v + n as i64
    } else {
        v
    }
}

fn rel_span(start: i64, end: i64, n: usize) -> Option<(usize, usize)> {
    let (s, e) = (rel(start, n), rel(end, n));
    (0 <= s && s <= e && e <= n as i64).then_some((s as usize, e as usize))
}

fn where_of(raw: &[RawLayout], chain: &[String], field: &str) -> Option<Where> {
    let (_, name) = split(field);
    let mut levels = Vec::new();
    let mut found = None;
    for (i, key) in chain.iter().enumerate() {
        let l = raw.iter().find(|l| &l.key == key)?;
        levels.push(RangeLevel {
            payload: l.payload.as_ref().map(|p| (p.start, p.end)),
            checksum: l.checksum.as_ref().map(|c| (c.start, c.end, c.at)),
        });
        if i + 1 == chain.len() {
            let f = l.fields.iter().find(|f| f.name == name)?;
            found = Some((f.offset, f.width));
        }
    }
    let (offset, width) = found?;
    Some(Where {
        offset,
        width,
        levels,
    })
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
    fill: Fill,
    place: Where,
}

impl UnlockEntry {
    /// The byte ranges of an unlock frame of `frame_len` bytes that hold the secret: the declared field over its full
    /// width (padding included) and every checksum byte that the layouts compute over it. The ranges are sorted and do
    /// not depend on the secret's value or length. `None` when the frame is too short for the layouts.
    pub fn secret_ranges(&self, frame_len: usize) -> Option<Vec<std::ops::Range<usize>>> {
        let w = &self.place;
        // The absolute span of every level, outer to inner.
        let mut spans = Vec::with_capacity(w.levels.len());
        let mut cur = (0usize, frame_len);
        for (i, level) in w.levels.iter().enumerate() {
            spans.push(cur);
            if i + 1 < w.levels.len() {
                let (ps, pe) = level.payload?;
                let (s, e) = rel_span(ps, pe, cur.1 - cur.0)?;
                cur = (cur.0 + s, cur.0 + e);
            }
        }
        let inner = spans.last().copied()?;
        let start = inner.0 + w.offset;
        let end = start + w.width;
        if end > inner.1 || end > frame_len {
            return None;
        }
        let mut out = Vec::with_capacity(2);
        out.push(start..end);
        for (level, &(base, stop)) in w.levels.iter().zip(&spans).rev() {
            let Some((cs, ce, ca)) = level.checksum else {
                continue;
            };
            let n = stop - base;
            let (s, e) = rel_span(cs, ce, n)?;
            let a = rel(ca, n);
            if a < 0 || a >= n as i64 {
                return None;
            }
            let at = base + a as usize;
            let (s, e) = (base + s, base + e);
            if out.iter().any(|r| r.start < e && s < r.end) && !out.iter().any(|r| r.start == at) {
                out.push(at..at + 1);
            }
        }
        out.sort_by_key(|r| (r.start, r.end));
        Some(out)
    }

    /// `frame` (the unlock frame of the entry's layout, built by the pack without the secret) with the encoded
    /// `secret` in the declared field, padded to the field width with the declared pad byte (zero when none is
    /// declared), and the declared checksum recomputed. `None` when the secret does not fit the slot, the frame does
    /// not follow the layouts, or the field is narrower than the secret.
    pub fn fill_secret(&self, frame: &[u8], secret: &SecretValue) -> Option<Vec<u8>> {
        if !self.secret.accepts(secret) {
            return None;
        }
        let pad = self.secret.pad.unwrap_or(0);
        fill_with(
            &self.fill.layouts,
            &self.fill.chain,
            &self.secret.field,
            frame,
            &|f, bytes| {
                let _ = f;
                let value = secret.bytes();
                if value.len() > bytes.len() {
                    return None;
                }
                bytes.fill(pad);
                bytes[..value.len()].copy_from_slice(value);
                Some(())
            },
        )
    }

    /// The secret as the declared field holds it: the encoded bytes padded to the field width with the declared pad
    /// byte (zero when none is declared). `None` when the field is narrower than the secret. The capture taps scan
    /// received bytes for this form and for the plain encoded form (`secret.bytes()`).
    pub fn padded_secret(&self, secret: &SecretValue) -> Option<Vec<u8>> {
        let value = secret.bytes();
        let width = self.place.width;
        (value.len() <= width).then(|| {
            let mut bytes = vec![self.secret.pad.unwrap_or(0); width];
            bytes[..value.len()].copy_from_slice(value);
            bytes
        })
    }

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

/// Which frame of an unlock entry a credential entry admits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialFrame {
    /// The unlock frame.
    Unlock,
    /// The re-lock frame.
    Relock,
}

/// One entry of the `credential_allowlist` (schema 0.3.33): it admits only the unlock or the re-lock frame of one
/// declared unlock entry, and only in a gate that was built after a secret was supplied. The loader has checked that
/// its match is a structured match of exactly that frame layout with no predicate on the secret field.
#[derive(Debug, Clone)]
pub struct CredentialEntry {
    /// The stable id of the entry.
    pub id: String,
    /// The key of the unlock entry.
    pub unlock: String,
    /// The frame of that entry the entry admits.
    pub frame: CredentialFrame,
    /// The frame layout of the match.
    pub layout: String,
    paths: Vec<UnlockPath>,
    match_spec: Value,
}

impl CredentialEntry {
    /// The paths of the unlock entry: the only paths on which this entry admits a frame.
    pub fn paths(&self) -> &[UnlockPath] {
        &self.paths
    }

    /// The structured `match` object of the dictionary, for the gate's matcher builder. It holds no secret.
    pub fn match_spec(&self) -> &Value {
        &self.match_spec
    }
}

/// The unlock declarations of a whole protocol.
#[derive(Debug, Clone, Default)]
pub struct UnlockSet {
    items: Vec<UnlockEntry>,
    credentials: Vec<CredentialEntry>,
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

    /// The credential entries in declaration order (schema 0.3.33).
    pub fn credentials(&self) -> &[CredentialEntry] {
        &self.credentials
    }

    /// The unlock entry of a key.
    pub fn entry(&self, key: &str) -> Option<&UnlockEntry> {
        self.items.iter().find(|e| e.key == key)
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

#[derive(Deserialize)]
struct CredentialDecl {
    id: String,
    unlock: String,
    frame: String,
    #[serde(rename = "match")]
    matcher: Value,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    credential_allowlist: Vec<CredentialDecl>,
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
    if !has_secret && f.unlock.is_empty() && f.credential_allowlist.is_empty() {
        return Ok(UnlockSet::default());
    }
    if !f.credential_allowlist.is_empty()
        && crate::link::version_of(v).is_some_and(|x| x < CREDENTIAL_SINCE)
    {
        return Err(ProtoError::Spec {
            step: "credential_allowlist".to_string(),
            message: "the section credential_allowlist needs a schema_version of 0.3.33 or above"
                .to_string(),
        });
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

    let raw_layouts: Vec<RawLayout> =
        serde_json::from_value(v["frame_layouts"].clone()).unwrap_or_default();
    let shared = Arc::new(layouts.clone());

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
            fill: Fill {
                layouts: Arc::clone(&shared),
                chain: chain(&layouts, &slot.layout, &slot.field).unwrap_or_default(),
            },
            place: where_of(
                &raw_layouts,
                &chain(&layouts, &slot.layout, &slot.field).unwrap_or_default(),
                &slot.field,
            )
            .ok_or_else(|| bad("the secret field has no place in the layouts".to_string()))?,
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
    let credentials = load_credentials(v, &f.credential_allowlist, &items)?;
    Ok(UnlockSet { items, credentials })
}

fn cred_err(id: &str, message: String) -> ProtoError {
    ProtoError::Rules {
        id: id.to_string(),
        message,
    }
}

/// Whether a `where` value holds a predicate on the field `reference` (a `field` member, or an address range that names
/// it as its address or length), at any depth.
fn names_field(v: &Value, reference: &str) -> bool {
    let name = split(reference).1;
    match v {
        Value::Object(o) => {
            o.get("field")
                .and_then(Value::as_str)
                .is_some_and(|f| f == reference || split(f).1 == name)
                || o.get("address_range").is_some_and(|r| {
                    [&r["address"], &r["length"]].iter().any(|x| {
                        x.as_str()
                            .is_some_and(|f| f == reference || split(f).1 == name)
                    })
                })
                || o.values().any(|x| names_field(x, reference))
        }
        Value::Array(a) => a.iter().any(|x| names_field(x, reference)),
        _ => false,
    }
}

/// The checks of the `credential_allowlist` (schema 0.3.33, REQ-2): every refusal names the entry id.
fn load_credentials(
    v: &Value,
    decls: &[CredentialDecl],
    items: &[UnlockEntry],
) -> Result<Vec<CredentialEntry>> {
    let mut used: BTreeSet<String> = BTreeSet::new();
    for section in ["read_allowlist", "write_set", "deny"] {
        for r in v[section].as_array().into_iter().flatten() {
            if let Some(id) = r["id"].as_str() {
                used.insert(id.to_string());
            }
        }
    }
    for section in ["requests", "deny"] {
        for r in v["vendor_control"][section]
            .as_array()
            .into_iter()
            .flatten()
        {
            if let Some(id) = r["id"].as_str() {
                used.insert(id.to_string());
            }
        }
    }
    let mut out = Vec::new();
    for d in decls {
        let bad = |m: String| cred_err(&d.id, m);
        if !used.insert(d.id.clone()) {
            return Err(bad("the id is already used in a gate section".to_string()));
        }
        let Some(entry) = items.iter().find(|e| e.key == d.unlock) else {
            return Err(bad(format!(
                "{:?} is not a declared unlock entry",
                d.unlock
            )));
        };
        let (frame, step) = match d.frame.as_str() {
            "unlock" => (CredentialFrame::Unlock, Some(&entry.unlock)),
            "relock" => (CredentialFrame::Relock, entry.relock.as_ref()),
            other => return Err(bad(format!("the frame {other:?} is not unlock or relock"))),
        };
        let Some(step) = step else {
            return Err(bad(format!(
                "the unlock entry {:?} declares no re-lock",
                entry.key
            )));
        };
        if d.matcher["kind"].as_str() != Some("structured") {
            return Err(bad(
                "a credential entry needs a structured match of the layout of its frame"
                    .to_string(),
            ));
        }
        let layout = d.matcher["layout"].as_str().unwrap_or("");
        if layout != step.layout {
            return Err(bad(format!(
                "the match layout {layout:?} is not the {} layout {:?} of the unlock entry {:?}",
                d.frame, step.layout, entry.key
            )));
        }
        if names_field(&d.matcher["where"], &entry.secret.field) {
            return Err(bad(format!(
                "a where predicate names the secret field {:?}",
                entry.secret.field
            )));
        }
        out.push(CredentialEntry {
            id: d.id.clone(),
            unlock: d.unlock.clone(),
            frame,
            layout: step.layout.clone(),
            paths: entry.paths.clone(),
            match_spec: d.matcher.clone(),
        });
    }
    Ok(out)
}
