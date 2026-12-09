//! The mirrored live item (schema 0.3.30).
//!
//! A live item may declare that it mirrors one field of the currently selected channel. The `selector` is another
//! declared item whose decimal value is the number of the selected channel, counted from 1. This is a declaration only:
//! live get and set, the driver and the write path do not change. The loader checks the references inside the protocol
//! ([`check`]); [`check_spec`] checks the record and the field against the pack's spec; [`mirror_target`] maps the
//! selector value and the mirrored value to the channel instance and the field.

use rigpack_spec::Spec;
use serde::Deserialize;
use serde_json::Value;
use thiserror::Error;

use crate::error::{ProtoError, Result};
use crate::plan::ItemDef;

/// The `mirror` declaration of an item.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Mirror {
    /// The key of the record of the fields dictionary (the channel record).
    pub record: String,
    /// The key of the field of that record.
    pub field: String,
    /// The key of the item whose decimal value is the number of the selected channel, counted from 1.
    pub selector: String,
}

/// What a mirrored item stands for right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MirrorTarget {
    /// The record.
    pub record: String,
    /// The 0-based instance of the record: the channel number minus 1.
    pub instance: usize,
    /// The key of the field.
    pub field: String,
    /// The value the mirrored item answered.
    pub value: Value,
}

/// Why an answer does not map to a channel field.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum MirrorError {
    /// The item does not mirror anything.
    #[error("mirror: the item {0:?} does not mirror a channel field")]
    NotMirrored(String),
    /// The selector's value is not a decimal number.
    #[error(
        "mirror: the item {item:?}: the value of the selector {selector:?} is not a decimal number"
    )]
    NotDecimal {
        /// The mirrored item.
        item: String,
        /// The selector item.
        selector: String,
    },
    /// The selector's value is 0 (the channels count from 1).
    #[error("mirror: the item {item:?}: the value of the selector {selector:?} is 0, channels count from 1")]
    Zero {
        /// The mirrored item.
        item: String,
        /// The selector item.
        selector: String,
    },
    /// The selector's value is past the number of instances of the record.
    #[error("mirror: the item {item:?}: channel {channel} is past the {instances} instances of the record {record:?}")]
    PastEnd {
        /// The mirrored item.
        item: String,
        /// The record.
        record: String,
        /// The channel number the selector holds.
        channel: u64,
        /// The number of instances the record has.
        instances: usize,
    },
}

/// The channel number in a selector answer: an unsigned number, or text of ASCII digits only.
fn decimal(v: &Value) -> Option<u64> {
    match v {
        Value::Number(n) => n.as_u64(),
        Value::String(s)
            if !s.is_empty() && s.len() <= 18 && s.bytes().all(|b| b.is_ascii_digit()) =>
        {
            s.parse().ok()
        }
        _ => None,
    }
}

/// The target of a mirrored `item`, from the answer value of its selector item (`selector`), the answer value of the
/// item itself (`value`) and the number of instances of the record in the image (`instances`). Selector value 1 maps to
/// instance 0, value N to instance N-1.
pub fn mirror_target(
    item: &ItemDef,
    selector: &Value,
    value: &Value,
    instances: usize,
) -> std::result::Result<MirrorTarget, MirrorError> {
    let m = item
        .mirror
        .as_ref()
        .ok_or_else(|| MirrorError::NotMirrored(item.key.clone()))?;
    let channel = decimal(selector).ok_or_else(|| MirrorError::NotDecimal {
        item: item.key.clone(),
        selector: m.selector.clone(),
    })?;
    if channel == 0 {
        return Err(MirrorError::Zero {
            item: item.key.clone(),
            selector: m.selector.clone(),
        });
    }
    let instance = match usize::try_from(channel - 1) {
        Ok(i) if i < instances => i,
        _ => {
            return Err(MirrorError::PastEnd {
                item: item.key.clone(),
                record: m.record.clone(),
                channel,
                instances,
            })
        }
    };
    Ok(MirrorTarget {
        record: m.record.clone(),
        instance,
        field: m.field.clone(),
        value: value.clone(),
    })
}

fn err(item: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("items {item}"),
        message,
    }
}

/// The loader checks of the mirrors of a `protocol.json` value: the schema version, and that every selector is a
/// declared item that is neither the item itself nor a mirror.
pub(crate) fn check(v: &Value) -> Result<()> {
    let items = v["items"].as_array().cloned().unwrap_or_default();
    let key = |i: &Value| i["key"].as_str().unwrap_or("-").to_string();
    for i in items.iter().filter(|i| i.get("mirror").is_some()) {
        let k = key(i);
        if crate::link::version_of(v).is_some_and(|x| x < crate::bit_fields::SINCE) {
            return Err(err(
                &k,
                "the property mirror needs a schema_version of 0.3.30 or above".to_string(),
            ));
        }
        let sel = i["mirror"]["selector"].as_str().unwrap_or("-");
        if sel == k {
            return Err(err(
                &k,
                "the mirror selector is the item itself".to_string(),
            ));
        }
        let Some(s) = items.iter().find(|x| x["key"] == sel) else {
            return Err(err(
                &k,
                format!("the mirror selector {sel:?} is not a declared item"),
            ));
        };
        if s.get("mirror").is_some() {
            return Err(err(
                &k,
                format!("the mirror selector {sel:?} is itself a mirror"),
            ));
        }
    }
    Ok(())
}

/// The checks of the mirrors against the pack's spec: the record is a record of the pack and the field a field of that
/// record. Every refusal names the item.
pub(crate) fn check_spec(items: &[ItemDef], spec: &Spec) -> Result<()> {
    for i in items {
        let Some(m) = &i.mirror else { continue };
        if spec.record(&m.record).is_none() {
            return Err(err(
                &i.key,
                format!(
                    "the mirror record {:?} is not a record of the pack",
                    m.record
                ),
            ));
        }
        match spec.field(&m.field) {
            Some(f) if f.record == m.record => {}
            _ => {
                return Err(err(
                    &i.key,
                    format!(
                        "the mirror field {:?} is not a field of the record {:?}",
                        m.field, m.record
                    ),
                ))
            }
        }
    }
    Ok(())
}
