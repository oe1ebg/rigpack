//! Operator-supplied per-write values as declared slots (schema 0.3.27, capability P52, ADR 0033 WP20).
//!
//! A pack's protocol may declare **operator value slots**: a `key`, an unsigned integer range, a `required` flag, a
//! model and firmware scope, and a target field of a frame that a named `write_set` rule already admits. The driver
//! checks the values the operator supplied for one write against the slots of the run's identity
//! ([`check`]); the pack's write machine then fills each checked value into the declared field of its frame
//! ([`OperatorSlot::fill`]), and that frame still passes the unchanged write-path gate.
//!
//! * A slot is a refusal and a filling inside an admitted frame, never a permission: the loader proves that the
//!   slot's range lies inside every range the rule puts on the field and that the rule does not pin the field.
//!   Operator values never enter a gate rule, an allowlist, a write set, an opt-in, the image policy or the approved
//!   image.
//! * Nothing is remembered: there is no counter, no next value and no default taken from an earlier run. A value comes
//!   only from the explicit option of the run; an optional slot's declared `default` is compile-time pack data.
//! * The declaration is compile-time pack data. This module is sans-IO.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use crate::driver_pack::Identity;
use crate::error::{ProtoError, Result};

/// The schema version that introduced `operator_values`.
const SINCE: (u64, u64, u64) = (0, 3, 27);

/// The deepest chain of payload layouts a declaration may walk.
const MAX_DEPTH: usize = 8;

/// The error code of a required value that was not supplied.
pub const MISSING: &str = "operator-value-missing";
/// The error code of a value that is not a decimal unsigned integer or lies outside the declared range.
pub const INVALID: &str = "operator-value-invalid";
/// The error code of a key that the identity does not declare.
pub const UNKNOWN: &str = "operator-value-unknown";

fn spec_err(key: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("operator_values {key}"),
        message,
    }
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct FieldDef {
    pub(crate) name: String,
    pub(crate) offset: usize,
    pub(crate) width: usize,
    #[serde(default)]
    byte_order: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ChecksumDef {
    pub(crate) kind: String,
    start: i64,
    end: i64,
    at: i64,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct PayloadDef {
    start: i64,
    end: i64,
    #[serde(default)]
    layout: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub(crate) struct LayoutDef {
    pub(crate) key: String,
    pub(crate) kind: String,
    #[serde(default)]
    pub(crate) fields: Vec<FieldDef>,
    #[serde(default)]
    pub(crate) checksum: Option<ChecksumDef>,
    #[serde(default)]
    pub(crate) payload: Option<PayloadDef>,
}

pub(crate) type Layouts = BTreeMap<String, LayoutDef>;

fn at(v: i64, n: usize) -> i64 {
    if v < 0 {
        v + n as i64
    } else {
        v
    }
}

fn span(start: i64, end: i64, n: usize) -> Option<(usize, usize)> {
    let (s, e) = (at(start, n), at(end, n));
    (0 <= s && s <= e && e <= n as i64).then_some((s as usize, e as usize))
}

/// A field reference: `name`, or `layout.name` when the field name is not unique along the payload layouts.
pub(crate) fn split(reference: &str) -> (Option<&str>, &str) {
    match reference.split_once('.') {
        Some((layout, name)) => (Some(layout), name),
        None => (None, reference),
    }
}

/// The chain of layout keys from `key` through the payload layouts, to and including the layout that holds the field
/// `reference`; `None` when no layout of the chain holds it.
pub(crate) fn chain(layouts: &Layouts, key: &str, reference: &str) -> Option<Vec<String>> {
    let (only, field) = split(reference);
    let mut out = Vec::new();
    let mut cur = key;
    for _ in 0..MAX_DEPTH {
        let l = layouts.get(cur)?;
        if l.kind != "binary" {
            return None;
        }
        out.push(l.key.clone());
        if only.is_none_or(|o| o == l.key) && l.fields.iter().any(|f| f.name == field) {
            return Some(out);
        }
        cur = l.payload.as_ref()?.layout.as_deref()?;
    }
    None
}

/// One operator value slot for an identity.
#[derive(Debug, Clone)]
pub struct OperatorSlot {
    /// The name the operator uses.
    pub key: String,
    /// The protocol step that sends the frame.
    pub step: String,
    /// The id of the `write_set` rule that admits the frame.
    pub rule: String,
    /// The match layout of the rule.
    pub layout: String,
    /// The target field: `name`, or `layout.name`.
    pub field: String,
    /// The smallest value.
    pub min: u64,
    /// The largest value.
    pub max: u64,
    /// Whether the operator must supply the value.
    pub required: bool,
    /// The value used when an optional slot is not supplied.
    pub default: Option<u64>,
    /// The one-line explanation of the slot.
    pub doc: String,
    models: Vec<String>,
    firmware: Vec<String>,
    chain: Vec<String>,
    layouts: Arc<Layouts>,
}

impl OperatorSlot {
    /// Whether `other` declares the same slot as `self`: key, step, rule, layout, field, bounds, requirement, default,
    /// text, models and firmware. The layouts that the slot resolves its field against are left out. The driver
    /// compares a pack's hook with its dictionary with this (R10.16).
    pub fn same_declaration(&self, other: &OperatorSlot) -> bool {
        self.key == other.key
            && self.step == other.step
            && self.rule == other.rule
            && self.layout == other.layout
            && self.field == other.field
            && self.min == other.min
            && self.max == other.max
            && self.required == other.required
            && self.default == other.default
            && self.doc == other.doc
            && self.models == other.models
            && self.firmware == other.firmware
    }

    /// The type name in the results.
    pub fn type_name(&self) -> &'static str {
        "uint"
    }

    /// `frame` (a whole frame of the slot's match layout) with `value` encoded into the declared field at the declared
    /// width and byte order, and the declared checksum of every layout of the chain recomputed. `None` when the frame
    /// does not follow the layouts or the value does not fit the field.
    pub fn fill(&self, frame: &[u8], value: u64) -> Option<Vec<u8>> {
        fill_with(
            &self.layouts,
            &self.chain,
            &self.field,
            frame,
            &|f, bytes| {
                if f.width < 8 && value >> (8 * f.width) != 0 {
                    return None;
                }
                for (i, b) in bytes.iter_mut().enumerate() {
                    let shift = if f.byte_order.as_deref() == Some("le") {
                        i
                    } else {
                        f.width - 1 - i
                    };
                    *b = (value >> (8 * shift)) as u8;
                }
                Some(())
            },
        )
    }
}

/// `frame` with the field `field` of the layout chain `chain` written by `write` (given the field and its bytes), and
/// the declared sum8 checksum of every layout of the chain recomputed. `None` when the frame does not follow the layouts
/// or `write` refuses.
pub(crate) fn fill_with(
    layouts: &Layouts,
    chain: &[String],
    field: &str,
    frame: &[u8],
    write: &dyn Fn(&FieldDef, &mut [u8]) -> Option<()>,
) -> Option<Vec<u8>> {
    let mut out = frame.to_vec();
    let n = out.len();
    fill_at(layouts, chain, field, 0, (0, n), &mut out, write)?;
    Some(out)
}

fn fill_at(
    layouts: &Layouts,
    chain: &[String],
    field: &str,
    depth: usize,
    (start, end): (usize, usize),
    out: &mut [u8],
    write: &dyn Fn(&FieldDef, &mut [u8]) -> Option<()>,
) -> Option<()> {
    let l = layouts.get(chain.get(depth)?)?;
    let n = end - start;
    if depth + 1 == chain.len() {
        let (_, name) = split(field);
        let f = l.fields.iter().find(|f| f.name == name)?;
        let bytes = out.get_mut(start + f.offset..start + f.offset + f.width)?;
        write(f, bytes)?;
    } else {
        let p = l.payload.as_ref()?;
        let (s, e) = span(p.start, p.end, n)?;
        fill_at(
            layouts,
            chain,
            field,
            depth + 1,
            (start + s, start + e),
            out,
            write,
        )?;
    }
    if let Some(c) = &l.checksum {
        let (s, e) = span(c.start, c.end, n)?;
        let a = at(c.at, n);
        if c.kind != "sum8" || a < 0 || a >= n as i64 {
            return None;
        }
        let sum = out[start + s..start + e]
            .iter()
            .fold(0u8, |x, &y| x.wrapping_add(y));
        out[start + a as usize] = sum;
    }
    Some(())
}

/// The operator value slots of a whole protocol.
#[derive(Debug, Clone, Default)]
pub struct OperatorSlotSet {
    items: Vec<OperatorSlot>,
}

impl OperatorSlotSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The slots in declaration order.
    pub fn slots(&self) -> &[OperatorSlot] {
        &self.items
    }

    /// The slots that apply to an identity: its model is in the slot's models and its firmware in the slot's firmware
    /// list (a slot without a firmware list applies to every firmware). An identity out of scope has none.
    pub fn for_identity(&self, identity: &Identity) -> Vec<OperatorSlot> {
        self.items
            .iter()
            .filter(|s| {
                s.models.contains(&identity.model)
                    && (s.firmware.is_empty() || s.firmware.contains(&identity.firmware))
            })
            .cloned()
            .collect()
    }
}

/// The checked values of one write: for every slot of the identity the value that the machine fills in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OperatorValues {
    values: BTreeMap<String, u64>,
}

impl OperatorValues {
    /// No values (a pack without slots, or a write that fills nothing).
    pub fn none() -> OperatorValues {
        OperatorValues::default()
    }

    /// The value of a slot, if the run has one.
    pub fn get(&self, key: &str) -> Option<u64> {
        self.values.get(key).copied()
    }

    /// The values by key.
    pub fn iter(&self) -> impl Iterator<Item = (&str, u64)> {
        self.values.iter().map(|(k, v)| (k.as_str(), *v))
    }

    /// Whether the run has no value.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// A refusal of the operator values of a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OperatorRefusal {
    /// `operator-value-missing`, `operator-value-invalid` or `operator-value-unknown`.
    pub code: &'static str,
    /// The slot key (or the unknown key).
    pub key: String,
    /// What is wrong, naming the slot, its type and its range where they apply.
    pub message: String,
}

impl std::fmt::Display for OperatorRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for OperatorRefusal {}

/// The value of a decimal unsigned integer text, or `None`.
pub fn parse_decimal(text: &str) -> Option<u64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// Check the values `supplied` (key to decimal text) against the `slots` of an identity. Every required slot needs a
/// value; every value must be a decimal unsigned integer inside its slot's range; a key that no slot declares is
/// refused. An optional slot that is not supplied takes its declared default. Nothing else supplies a value.
pub fn check(
    slots: &[OperatorSlot],
    supplied: &BTreeMap<String, String>,
) -> std::result::Result<OperatorValues, OperatorRefusal> {
    if let Some(k) = supplied
        .keys()
        .find(|k| !slots.iter().any(|s| &s.key == *k))
    {
        return Err(OperatorRefusal {
            code: UNKNOWN,
            key: k.clone(),
            message: format!("this identity declares no operator value {k:?}"),
        });
    }
    let mut values = BTreeMap::new();
    for s in slots {
        let value = match supplied.get(&s.key) {
            Some(text) => {
                let v = parse_decimal(text).filter(|v| (s.min..=s.max).contains(v));
                v.ok_or_else(|| OperatorRefusal {
                    code: INVALID,
                    key: s.key.clone(),
                    message: format!(
                        "the value {text:?} of the operator value {:?} is not a decimal unsigned integer in {}..={} (type {})",
                        s.key, s.min, s.max, s.type_name()
                    ),
                })?
            }
            None if s.required => {
                return Err(OperatorRefusal {
                    code: MISSING,
                    key: s.key.clone(),
                    message: format!(
                        "the operator value {:?} (type {}, range {}..={}) is required and was not supplied",
                        s.key, s.type_name(), s.min, s.max
                    ),
                })
            }
            None => s.default.unwrap_or(s.min),
        };
        values.insert(s.key.clone(), value);
    }
    Ok(OperatorValues { values })
}

#[derive(Deserialize)]
struct Decl {
    key: String,
    models: Vec<String>,
    #[serde(default)]
    firmware: Vec<String>,
    step: String,
    #[serde(default)]
    rule: String,
    layout: String,
    field: String,
    #[serde(rename = "type")]
    kind: String,
    min: u64,
    max: u64,
    required: bool,
    #[serde(default)]
    default: Option<u64>,
    #[serde(default)]
    doc: String,
}

#[derive(Deserialize)]
struct Named {
    key: String,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    operator_values: Vec<Decl>,
    #[serde(default)]
    frame_layouts: Vec<LayoutDef>,
    #[serde(default)]
    steps: Vec<Named>,
}

/// The inclusive limits that a rule's predicates put on `field`, as `(lo, hi)` pairs, or the reason the rule fixes the
/// field in a way that a slot cannot respect.
fn limits(entry: &Value, field: &str) -> std::result::Result<Vec<(u64, u64)>, String> {
    let mut out = Vec::new();
    let clauses = entry["match"]["where"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut preds = Vec::new();
    for c in &clauses {
        if let Some(o) = c.as_object() {
            for v in o.values() {
                if let Some(a) = v.as_array() {
                    preds.extend(a.iter().filter(|p| p.is_object()).cloned());
                }
            }
        }
    }
    for p in &preds {
        if let Some(r) = p.get("address_range") {
            if r["address"] == field || r["length"] == field {
                return Err("the rule bounds the field with an address_range".to_string());
            }
        }
        if p.get("field").and_then(Value::as_str) != Some(field) {
            continue;
        }
        if p.get("equals").is_some() {
            return Err("the rule pins the field with equals".to_string());
        }
        if let Some(r) = p.get("range").and_then(Value::as_array) {
            if let [Some(lo), Some(hi)] = [r.first(), r.get(1)].map(|x| x.and_then(Value::as_u64)) {
                out.push((lo, hi));
                continue;
            }
        }
        if let Some(list) = p.get("one_of").and_then(Value::as_array) {
            let set: BTreeSet<u64> = list.iter().filter_map(Value::as_u64).collect();
            let (Some(lo), Some(hi)) = (set.first().copied(), set.last().copied()) else {
                return Err("the rule has an empty one_of on the field".to_string());
            };
            if (hi - lo + 1) as usize != set.len() {
                return Err("the rule restricts the field to a set with gaps".to_string());
            }
            out.push((lo, hi));
            continue;
        }
        return Err("the rule has a predicate on the field that a slot cannot respect".to_string());
    }
    Ok(out)
}

/// The operator value slots of a `protocol.json` value (schema 0.3.27). A dictionary without the section yields an
/// empty set. Every refusal names the slot key and the reason.
pub(crate) fn load(v: &Value) -> Result<OperatorSlotSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    if f.operator_values.is_empty() {
        return Ok(OperatorSlotSet::default());
    }
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(spec_err(
            "-",
            "the section operator_values needs a schema_version of 0.3.27 or above".to_string(),
        ));
    }
    let steps: BTreeSet<&String> = f.steps.iter().map(|s| &s.key).collect();
    let layouts: Layouts = f
        .frame_layouts
        .iter()
        .map(|l| (l.key.clone(), l.clone()))
        .collect();
    let layouts = Arc::new(layouts);
    let rules = v["write_set"].as_array().cloned().unwrap_or_default();
    let mut keys = BTreeSet::new();
    let mut items = Vec::new();
    // A secret slot (schema 0.3.31) is not a uint slot: the unlock loader checks it, and it never enters this set.
    for d in f.operator_values.into_iter().filter(|d| d.kind != "secret") {
        let bad = |m: String| spec_err(&d.key, m);
        if !keys.insert(d.key.clone()) {
            return Err(bad("the key is listed twice".to_string()));
        }
        if !steps.contains(&d.step) {
            return Err(bad(format!("{:?} is not a step of the protocol", d.step)));
        }
        let Some(rule) = rules.iter().find(|r| r["id"] == d.rule.as_str()) else {
            return Err(bad(format!("{:?} is not a write_set entry", d.rule)));
        };
        if rule["match"]["layout"] != d.layout.as_str() {
            return Err(bad(format!(
                "{:?} is not the match layout of the rule {:?}",
                d.layout, d.rule
            )));
        }
        if d.kind != "uint" {
            return Err(bad(format!("the type {:?} is not uint", d.kind)));
        }
        let Some(ch) = chain(&layouts, &d.layout, &d.field) else {
            return Err(bad(format!(
                "{:?} is not a field of the layout {:?} or of its payload layouts",
                d.field, d.layout
            )));
        };
        let (_, name) = split(&d.field);
        let lim = limits(rule, name).map_err(bad)?;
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
        if d.min > d.max {
            return Err(bad(format!("min {} is greater than max {}", d.min, d.max)));
        }
        let width = ch
            .last()
            .and_then(|k| layouts.get(k))
            .and_then(|l| l.fields.iter().find(|f| f.name == name))
            .map_or(0, |f| f.width);
        if width < 8 && d.max >> (8 * width) != 0 {
            return Err(bad(format!(
                "the range {}..={} does not fit the {width} byte field {:?}",
                d.min, d.max, d.field
            )));
        }
        if let Some((lo, hi)) = lim.iter().find(|(lo, hi)| d.min < *lo || d.max > *hi) {
            return Err(bad(format!(
                "the range {}..={} is not inside the range {lo}..={hi} that the rule {:?} puts on the field",
                d.min, d.max, d.rule
            )));
        }
        if let Some(targets) = rule["targets"].as_array() {
            if let Some(m) = d
                .models
                .iter()
                .find(|m| !targets.iter().any(|t| t == m.as_str()))
            {
                return Err(bad(format!(
                    "the model {m:?} is not a target of the rule {:?}",
                    d.rule
                )));
            }
        }
        if !d.required {
            match d.default {
                None => return Err(bad("an optional slot needs a default".to_string())),
                Some(x) if x < d.min || x > d.max => {
                    return Err(bad(format!(
                        "the default {x} is outside the range {}..={}",
                        d.min, d.max
                    )))
                }
                Some(_) => {}
            }
        }
        items.push(OperatorSlot {
            key: d.key,
            step: d.step,
            rule: d.rule,
            layout: d.layout,
            field: d.field,
            min: d.min,
            max: d.max,
            required: d.required,
            default: d.default,
            doc: d.doc,
            models: d.models,
            firmware: d.firmware,
            chain: ch,
            layouts: Arc::clone(&layouts),
        });
    }
    Ok(OperatorSlotSet { items })
}
