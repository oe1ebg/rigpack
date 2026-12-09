//! MSB-first bit fields and the short and long forms of a binary frame layout (schema 0.3.30).
//!
//! * A field of a binary layout may carry `bit_offset` and `bit_count`. Bits are numbered across the field's bytes in
//!   frame order and bit 0 is the most significant bit of the field's first byte; the value is the unsigned integer
//!   that the bits form, most significant first ([`msb_bits`]).
//! * A layout may declare `forms`: a short and a long frame length. A field marked `long_only` exists only in the long
//!   form. A frame of the short length has the other fields, a frame of the long length has every field, a frame of any
//!   other length does not parse ([`Forms::admits`]).
//!
//! The request-driven write decoder reads both. The operator value fill and the gate do not: [`check`] refuses, at load
//! time, an operator value or a gate entry whose layout (or one of its payload layouts) uses them. Everything here is
//! sans-IO and the gate's matcher is untouched.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

/// The schema version that introduced bit ranges, short and long forms and the item mirror.
pub(crate) const SINCE: (u64, u64, u64) = (0, 3, 30);

/// The deepest chain of payload layouts that is followed.
const MAX_DEPTH: usize = 8;

/// The unsigned integer formed by `count` bits of `raw` from bit `first`, most significant first. Bit 0 is the most
/// significant bit of `raw[0]`. `None` for a count of 0 or above 64 and for a range past the last bit.
pub fn msb_bits(raw: &[u8], first: u32, count: u32) -> Option<u64> {
    if count == 0 || count > 64 {
        return None;
    }
    let end = first.checked_add(count)?;
    if usize::try_from(end).ok()? > raw.len().checked_mul(8)? {
        return None;
    }
    let mut v = 0u64;
    for bit in first..end {
        let byte = raw[(bit / 8) as usize];
        v = (v << 1) | u64::from((byte >> (7 - bit % 8)) & 1);
    }
    Some(v)
}

/// The two exact frame lengths of a layout with short and long forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Forms {
    /// The length of a short frame.
    pub short_length: usize,
    /// The length of a long frame.
    pub long_length: usize,
}

impl Forms {
    /// Whether a frame of `len` bytes is a long frame (`Some(true)`), a short frame (`Some(false)`) or neither (`None`).
    pub fn admits(&self, len: usize) -> Option<bool> {
        if len == self.long_length {
            Some(true)
        } else if len == self.short_length {
            Some(false)
        } else {
            None
        }
    }
}

fn spec_err(step: String, message: String) -> ProtoError {
    ProtoError::Spec { step, message }
}

fn uses_new_forms(layout: &Value) -> bool {
    layout.get("forms").is_some()
        || layout["fields"].as_array().is_some_and(|fs| {
            fs.iter()
                .any(|f| f.get("bit_offset").is_some() || f.get("bit_count").is_some())
        })
}

/// The keys of `key` and of the layouts that its payloads name, in order (a cycle or a missing layout ends the chain).
fn chain<'a>(layouts: &'a [Value], key: &str) -> Vec<&'a Value> {
    let mut out: Vec<&Value> = Vec::new();
    let mut seen = BTreeSet::new();
    let mut cur = key.to_string();
    for _ in 0..MAX_DEPTH {
        let Some(l) = layouts.iter().find(|l| l["key"] == cur.as_str()) else {
            break;
        };
        if !seen.insert(cur.clone()) {
            break;
        }
        out.push(l);
        match l["payload"]["layout"].as_str() {
            Some(next) => cur = next.to_string(),
            None => break,
        }
    }
    out
}

/// The key of the first layout of the chain from `key` that has a bit range or forms.
fn offending(layouts: &[Value], key: &str) -> Option<String> {
    chain(layouts, key)
        .into_iter()
        .find(|l| uses_new_forms(l))
        .and_then(|l| l["key"].as_str().map(str::to_string))
}

fn check_layout(l: &Value, since_ok: bool) -> Result<()> {
    if l["kind"] != "binary" {
        return Ok(());
    }
    let key = l["key"].as_str().unwrap_or("-");
    let step = format!("frame_layouts {key}");
    let fields = l["fields"].as_array().cloned().unwrap_or_default();
    if !since_ok {
        let used = fields
            .iter()
            .find_map(|f| {
                ["bit_offset", "bit_count", "long_only"]
                    .into_iter()
                    .find(|p| f.get(p).is_some())
                    .map(|p| (p, f["name"].as_str().unwrap_or("-")))
            })
            .or_else(|| l.get("forms").map(|_| ("forms", "")));
        if let Some((prop, field)) = used {
            let at = if field.is_empty() {
                String::new()
            } else {
                format!(" (field {field})")
            };
            return Err(spec_err(
                step,
                format!("the property {prop}{at} needs a schema_version of 0.3.30 or above"),
            ));
        }
    }
    for f in &fields {
        let name = f["name"].as_str().unwrap_or("-");
        let width = f["width"].as_u64().unwrap_or(0);
        let bad = |m: String| spec_err(step.clone(), format!("field {name}: {m}"));
        let (first, count) = (f["bit_offset"].as_u64(), f["bit_count"].as_u64());
        if first.is_some() != count.is_some() {
            return Err(bad(
                "bit_offset and bit_count are given together".to_string()
            ));
        }
        if let (Some(first), Some(count)) = (first, count) {
            if count == 0 || count > 64 {
                return Err(bad(format!("the bit count {count} is not in 1..=64")));
            }
            if first
                .checked_add(count)
                .is_none_or(|end| end > width.saturating_mul(8))
            {
                return Err(bad(format!(
                    "the bit range {first}+{count} reaches past the last bit ({}) of the {width} byte field",
                    width * 8
                )));
            }
            if f["byte_order"] == "le" {
                return Err(bad(
                    "a bit field is read MSB first and cannot be little-endian".to_string(),
                ));
            }
        } else if !matches!(width, 1 | 2 | 4) {
            return Err(bad(format!(
                "the width {width} needs a bit range (1, 2 and 4 byte fields have none)"
            )));
        }
    }
    let long_only: Vec<&str> = fields
        .iter()
        .filter(|f| f["long_only"] == true)
        .filter_map(|f| f["name"].as_str())
        .collect();
    let Some(forms) = l.get("forms") else {
        if let Some(n) = long_only.first() {
            return Err(spec_err(
                step,
                format!("field {n} is long_only in a layout without forms"),
            ));
        }
        return Ok(());
    };
    let forms: Forms = serde_json::from_value(forms.clone())
        .map_err(|e| spec_err(step.clone(), format!("forms: {e}")))?;
    if forms.short_length >= forms.long_length {
        return Err(spec_err(
            step,
            format!(
                "the short length {} is not below the long length {}",
                forms.short_length, forms.long_length
            ),
        ));
    }
    for f in &fields {
        let name = f["name"].as_str().unwrap_or("-");
        let end = (f["offset"].as_u64().unwrap_or(0) + f["width"].as_u64().unwrap_or(0)) as usize;
        if f["long_only"] == true {
            if end > forms.long_length {
                return Err(spec_err(
                    step,
                    format!(
                        "the long-only field {name} ends at {end}, past the long length {}",
                        forms.long_length
                    ),
                ));
            }
        } else if end > forms.short_length {
            return Err(spec_err(
                step,
                format!(
                    "the common field {name} ends at {end}, past the short length {}",
                    forms.short_length
                ),
            ));
        }
    }
    if let Some(n) = l["length"]["field"]
        .as_str()
        .filter(|n| long_only.contains(n))
    {
        return Err(spec_err(step, format!("the length field {n} is long_only")));
    }
    Ok(())
}

/// The checks of schema 0.3.30 on the layouts of a `protocol.json` value: the version, the bit ranges and the forms of
/// every binary layout, and the refusal of an operator value or a gate entry (read allowlist, write set, deny) whose
/// structured matcher reads a layout with a bit range or forms, also through a payload layout.
pub(crate) fn check(v: &Value) -> Result<()> {
    let layouts = v["frame_layouts"].as_array().cloned().unwrap_or_default();
    let since_ok = crate::link::version_of(v).is_none_or(|x| x >= SINCE);
    for l in &layouts {
        check_layout(l, since_ok)?;
    }
    if !layouts.iter().any(uses_new_forms) {
        return Ok(());
    }
    for d in v["operator_values"].as_array().into_iter().flatten() {
        let key = d["key"].as_str().unwrap_or("-");
        let Some(layout) = d["layout"].as_str() else {
            continue;
        };
        if let Some(bad) = offending(&layouts, layout) {
            return Err(spec_err(
                format!("operator_values {key}"),
                format!(
                    "the layout {layout} (through {bad}) has a bit range or short and long forms, which the operator value fill does not read"
                ),
            ));
        }
    }
    for section in ["read_allowlist", "write_set", "deny"] {
        for e in v[section].as_array().into_iter().flatten() {
            let id = e["id"].as_str().unwrap_or("-");
            let Some(layout) = e["match"]["layout"].as_str() else {
                continue;
            };
            if let Some(bad) = offending(&layouts, layout) {
                return Err(ProtoError::Rules {
                    id: id.to_string(),
                    message: format!(
                        "the entry in {section} matches the layout {layout} (through {bad}), which has a bit range or short and long forms: the gate does not read them"
                    ),
                });
            }
        }
    }
    Ok(())
}
