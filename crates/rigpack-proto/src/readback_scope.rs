//! The record-class scope, the verification read and the verify-pass marker of the read-back (schema 0.3.29, ADR 0039,
//! extending ADR 0032).
//!
//! * A **scoped** mask or rewritten range names a record class (the key of a record of the fields dictionary). Its
//!   offset counts from the start of the record, and it applies in every instance of that record in the image and
//!   nowhere else.
//! * A **verification read** is a read-path step (`read_allowlist` frames only, a read-only opt-in) that runs after the
//!   normal read-back. Its bytes replace declared image ranges of the read-back, and inside the replaced ranges the
//!   compare is exact: no mask, no rewritten range and no volatile range tolerates a byte there.
//! * A **verify-pass marker** selects the pass of each instance of a record class: `normal` or `verification`. A record
//!   of the verification pass has its normal-read bytes replaced by the verification bytes, so each of its bytes is
//!   compared exactly once. An unmarked record takes the normal pass. No marker value removes a record from the compare.
//!
//! None of it widens the compare: the declarations are compile-time pack data, and the compare of every write stays
//! mandatory. The layout (the instances of a record class and the marker field) is attached by the pack at run time
//! through [`crate::Readback::with_layout`]; a scoped entry without an attached layout tolerates nothing.

use std::collections::BTreeMap;

use rigpack_spec::{Region, Spec};
use serde::Deserialize;

use crate::error::{ProtoError, Result};
use crate::readback::Span;

pub(crate) fn spec_err(message: String) -> ProtoError {
    ProtoError::Spec {
        step: "readback".to_string(),
        message,
    }
}

/// A per-bit mask of a record class: the offset counts from the start of the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedMask {
    /// The key of the entry.
    pub key: String,
    /// The record class (the key of a record of the fields dictionary).
    pub record: String,
    /// The offset of the first mask byte, relative to the start of the record.
    pub offset: usize,
    /// One mask byte per covered byte; a set bit may differ.
    pub mask: Vec<u8>,
}

/// A commit-rewritten range of a record class: the span counts from the start of the record.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScopedRewritten {
    /// The key of the entry.
    pub key: String,
    /// The record class.
    pub record: String,
    /// The range, relative to the start of the record.
    pub span: Span,
}

/// A verification read: the read-only opt-in, the `read_allowlist` entries it sends and the image ranges its bytes replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerificationRead {
    /// The key of the entry.
    pub key: String,
    /// The read-only opt-in the verification read enables (read path only).
    pub opt_in: String,
    /// The `read_allowlist` entry ids the verification read sends.
    pub entries: Vec<String>,
    /// The image ranges the verification bytes replace, in the order the verification read returns them.
    pub ranges: Vec<Span>,
}

/// The pass of a record instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pass {
    /// The normal read-back compare (with the declared tolerances).
    Normal,
    /// The verification read's bytes, compared exactly.
    Verification,
}

impl Pass {
    /// The pass of its name in a dictionary.
    pub fn parse(name: &str) -> Option<Pass> {
        match name {
            "normal" => Some(Pass::Normal),
            "verification" => Some(Pass::Verification),
            _ => None,
        }
    }
}

/// What a marker selects the pass of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PassScope {
    /// Every instance of each listed record class takes the pass.
    Records(Vec<String>),
    /// An instance whose field holds one of the values (in the approved image) takes the pass; every other instance of
    /// the class is normal.
    Field {
        /// The record class.
        record: String,
        /// The key of the unsigned integer field of the record.
        field: String,
        /// The field values.
        values: Vec<u64>,
    },
}

/// A verify-pass marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifyPass {
    /// The key of the entry.
    pub key: String,
    /// The pass the marked instances take.
    pub pass: Pass,
    /// What it marks.
    pub scope: PassScope,
}

impl VerifyPass {
    /// The record classes the marker governs.
    pub fn records(&self) -> Vec<&str> {
        match &self.scope {
            PassScope::Records(r) => r.iter().map(String::as_str).collect(),
            PassScope::Field { record, .. } => vec![record.as_str()],
        }
    }
}

/// Where a marker field sits in a record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FieldRef {
    pub offset: usize,
    pub size: usize,
    pub big_endian: bool,
}

/// The run-time layout of one model: the instances of each record class and the marker fields.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Layout {
    pub instances: BTreeMap<String, Vec<Span>>,
    pub fields: BTreeMap<String, FieldRef>,
}

impl Layout {
    pub(crate) fn instances_of(&self, record: &str) -> &[Span] {
        self.instances.get(record).map_or(&[], Vec::as_slice)
    }
}

/// The integer of `size` bytes at `at` in `bytes`, or `None` when it does not fit.
pub(crate) fn uint(bytes: &[u8], at: usize, size: usize, big_endian: bool) -> Option<u64> {
    let b = bytes.get(at..at.checked_add(size)?)?;
    let fold = |acc: u64, x: &u8| (acc << 8) | u64::from(*x);
    Some(match big_endian {
        true => b.iter().fold(0, fold),
        false => b.iter().rev().fold(0, fold),
    })
}

/// The field of a marker: an unmasked unsigned integer field of the record. `(size, big_endian)` or why not.
pub(crate) fn field_ref(
    spec: &Spec,
    record: &str,
    field: &str,
) -> std::result::Result<FieldRef, String> {
    let Some(f) = spec.field(field) else {
        return Err(format!("the field {field:?} is not a field of the pack"));
    };
    if f.record != record {
        return Err(format!(
            "the field {field:?} belongs to the record {:?}, not to {record:?}",
            f.record
        ));
    }
    if f.mask.is_some() {
        return Err(format!("the field {field:?} has a bit mask"));
    }
    let (size, big_endian) = match f.ty.as_str() {
        "u8" => (1, false),
        "u16le" => (2, false),
        "u16be" => (2, true),
        "u32le" => (4, false),
        "u32be" => (4, true),
        t => {
            return Err(format!(
                "the field {field:?} has the type {t:?}, a marker field is u8, u16le, u16be, u32le or u32be"
            ))
        }
    };
    if f.size != size {
        return Err(format!(
            "the field {field:?} has size {}, not {size}",
            f.size
        ));
    }
    Ok(FieldRef {
        offset: f.offset,
        size,
        big_endian,
    })
}

/// The instances of `record` in `regions`: a counted region has `count` records of the record's size from its offset.
pub(crate) fn instances(spec: &Spec, regions: &[Region], record: &str) -> Vec<Span> {
    let Some(size) = spec.record(record).map(|r| r.size).filter(|s| *s > 0) else {
        return Vec::new();
    };
    let mut out: Vec<Span> = regions
        .iter()
        .filter(|r| r.record.as_deref() == Some(record))
        .flat_map(|r| {
            (0..r.count.unwrap_or(1)).map(move |i| Span {
                offset: r.offset + i * size,
                size,
            })
        })
        .collect();
    out.sort_by_key(|s| s.offset);
    out
}

/// The image layouts of `model`: the regions of every layout that lists the model and has the image size.
fn image_regions<'a>(spec: &'a Spec, model: &str, image_size: usize) -> Vec<&'a Region> {
    let mut out = Vec::new();
    for f in &spec.formats {
        for l in f
            .layouts
            .iter()
            .filter(|l| l.size == image_size && l.models.iter().any(|m| m == model))
        {
            out.extend(spec.regions_of(&f.key, &l.name));
        }
    }
    out
}

/// The instances of `record` in the image layouts of `model` (see [`image_regions`]).
pub(crate) fn model_instances(
    spec: &Spec,
    model: &str,
    image_size: usize,
    record: &str,
) -> Vec<Span> {
    let regions: Vec<Region> = image_regions(spec, model, image_size)
        .into_iter()
        .cloned()
        .collect();
    instances(spec, &regions, record)
}

/// Whether every byte of `inside` lies in the union of `ranges`.
pub(crate) fn covered(inside: &Span, ranges: &[Span]) -> bool {
    let mut at = inside.offset;
    let end = inside.offset + inside.size;
    let mut sorted: Vec<&Span> = ranges.iter().collect();
    sorted.sort_by_key(|s| s.offset);
    for s in sorted {
        if s.offset <= at && at < s.offset + s.size {
            at = s.offset + s.size;
        }
    }
    at >= end
}

// ------------------------------------------------------------------------------------------------ the dictionary

#[derive(Deserialize)]
pub(crate) struct VerificationDecl {
    pub key: String,
    pub models: Vec<String>,
    pub opt_in: String,
    pub entries: Vec<String>,
    pub ranges: Vec<Span>,
}

#[derive(Deserialize)]
pub(crate) struct PassDecl {
    pub key: String,
    pub models: Vec<String>,
    pub pass: String,
    #[serde(default)]
    pub records: Option<Vec<String>>,
    #[serde(default)]
    pub record: Option<String>,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub values: Option<Vec<u64>>,
}

impl PassDecl {
    /// The marker of a declaration: exactly one of the two forms, and a known pass.
    pub(crate) fn marker(&self) -> Result<VerifyPass> {
        let pass = Pass::parse(&self.pass).ok_or_else(|| {
            spec_err(format!(
                "verify pass {:?} names the unknown pass {:?}, the passes are normal and verification",
                self.key, self.pass
            ))
        })?;
        let scope = match (&self.records, &self.record, &self.field, &self.values) {
            (Some(r), None, None, None) => PassScope::Records(r.clone()),
            (None, Some(record), Some(field), Some(values)) => PassScope::Field {
                record: record.clone(),
                field: field.clone(),
                values: values.clone(),
            },
            _ => {
                return Err(spec_err(format!(
                    "verify pass {:?} needs either records, or record, field and values",
                    self.key
                )))
            }
        };
        Ok(VerifyPass {
            key: self.key.clone(),
            pass,
            scope,
        })
    }
}
