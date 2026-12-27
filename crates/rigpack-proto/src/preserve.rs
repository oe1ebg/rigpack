//! The radio-owned parts of a pack (schema 0.3.26, capability P44, ADR 0033 approval (d)).
//!
//! A pack's protocol may declare **radio-owned parts**: ordered *sets*, each chosen by *markers* (a declared field of
//! the image or of the radio's backup that must hold a raw value), each with whole *ranges* (taken from the backup) and
//! bit *merges* (offset, length, mask: only the masked bits are taken from the backup). A per-write-kind entry (only
//! `clone` exists) adds a wider set of parts when the operator names that kind for the run. The pure function that lays
//! the parts into the image is `write_policy::preserve::build`; this module holds the data, the loader's rules and the
//! record that reports see.
//!
//! The declaration is compile-time pack data. It reaches the driver only through [`crate::DriverPack::radio_owned`],
//! and nothing at run time (file, environment, configuration, binding argument, client) adds a set, a part, a marker or
//! a write kind. The merge only moves bytes toward the radio's backup; the merged image still passes the unchanged
//! image policy, the gate and the write set.

use std::collections::BTreeSet;

use rigpack_spec::Spec;
use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

/// The schema version that introduced `radio_owned`.
const SINCE: (u64, u64, u64) = (0, 3, 26);

fn spec_err(what: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: format!("radio_owned {what}"),
        message,
    }
}

/// A kit-defined write kind that adds parts to the chosen set. Only `clone` exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum WriteKind {
    /// A clone write: the operator names it with the explicit `clone` option of the run.
    Clone,
}

impl WriteKind {
    /// The name in the declaration and in the results.
    pub fn name(self) -> &'static str {
        match self {
            WriteKind::Clone => "clone",
        }
    }

    /// The kind of a declared name.
    pub fn parse(name: &str) -> Option<WriteKind> {
        match name {
            "clone" => Some(WriteKind::Clone),
            _ => None,
        }
    }
}

/// Where a marker reads its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerSource {
    /// The user's image.
    Image,
    /// The radio's backup.
    Radio,
}

impl MarkerSource {
    /// The name in the declaration and in the results.
    pub fn name(self) -> &'static str {
        match self {
            MarkerSource::Image => "image",
            MarkerSource::Radio => "radio",
        }
    }
}

/// A condition of a set: the raw bytes of a declared field equal `value`.
///
/// The parts are private to this crate. Code outside it reads a marker through the accessors and builds a new one with
/// [`Marker::new`], which has no position. Only [`RadioOwned::resolve`] sets the position, from the pack's spec (R10.18),
/// so no code can give a marker a position that does not belong to its field.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Marker {
    /// Whose bytes the marker reads.
    pub(crate) source: MarkerSource,
    /// The key of the spec field.
    pub(crate) field: String,
    /// The raw value the field's bytes must equal.
    pub(crate) value: Vec<u8>,
    /// The image offset and size of the field, resolved against the pack's spec (`None` before that).
    pub(crate) at: Option<(usize, usize)>,
}

impl Marker {
    /// A marker without a resolved position. [`RadioOwned::resolve`] gives it one.
    pub fn new(source: MarkerSource, field: impl Into<String>, value: Vec<u8>) -> Marker {
        Marker {
            source,
            field: field.into(),
            value,
            at: None,
        }
    }

    /// Whose bytes the marker reads.
    pub fn source(&self) -> MarkerSource {
        self.source
    }

    /// The key of the spec field.
    pub fn field(&self) -> &str {
        &self.field
    }

    /// The raw value the field's bytes must equal.
    pub fn value(&self) -> &[u8] {
        &self.value
    }

    /// The image offset and size of the field, or `None` while the marker is not resolved.
    pub fn at(&self) -> Option<(usize, usize)> {
        self.at
    }
}

/// A whole range taken from the radio's backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedRange {
    /// The id of the part.
    pub id: String,
    /// The first byte.
    pub start: usize,
    /// The number of bytes.
    pub length: usize,
}

/// A bit merge: only the bits of `mask` are taken from the radio's backup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedMerge {
    /// The id of the part.
    pub id: String,
    /// The first byte.
    pub start: usize,
    /// The number of bytes.
    pub length: usize,
    /// One mask byte per byte of the merge.
    pub mask: Vec<u8>,
}

/// A set of parts, chosen by its markers.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OwnedSet {
    /// The id of the set.
    pub id: String,
    /// The markers; all must hold. A set without markers is the default and must be the last.
    pub markers: Vec<Marker>,
    /// The whole ranges.
    pub ranges: Vec<OwnedRange>,
    /// The bit merges.
    pub merges: Vec<OwnedMerge>,
}

/// The parts that a write kind adds to the chosen set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KindParts {
    /// The kind.
    pub kind: WriteKind,
    /// The whole ranges.
    pub ranges: Vec<OwnedRange>,
    /// The bit merges.
    pub merges: Vec<OwnedMerge>,
}

/// The radio-owned declaration of a pack (empty for a pack without one).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RadioOwned {
    sets: Vec<OwnedSet>,
    kinds: Vec<KindParts>,
}

/// What a part is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartKind {
    /// A whole range.
    Range,
    /// A bit merge.
    Merge,
}

impl PartKind {
    /// The name in the results.
    pub fn name(self) -> &'static str {
        match self {
            PartKind::Range => "range",
            PartKind::Merge => "merge",
        }
    }
}

/// A part that a write applied, with the number of image bytes it changed (0 included).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedPart {
    /// The id of the part.
    pub id: String,
    /// A range or a merge.
    pub kind: PartKind,
    /// The first byte.
    pub start: usize,
    /// The number of bytes.
    pub length: usize,
    /// The number of image bytes the part changed.
    pub changed: usize,
}

/// What a write laid into the image: the chosen set (or none), the write kind (or none) and the applied parts. Empty
/// for a pack without a declaration.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PreserveRecord {
    /// The id of the chosen set.
    pub set: Option<String>,
    /// The write kind of the run.
    pub kind: Option<WriteKind>,
    /// The applied parts, the set's ranges and merges first, then the kind's.
    pub parts: Vec<AppliedPart>,
}

/// What a dry run reports, because it reads nothing: the declared sets in order and the parts of the run's write kind.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlannedPreserve {
    /// The write kind of the run.
    pub kind: Option<WriteKind>,
    /// The declared sets, in order.
    pub sets: Vec<OwnedSet>,
    /// The parts of the run's write kind (empty without a kind).
    pub kind_parts: Option<KindParts>,
}

#[derive(Deserialize)]
struct MarkerDecl {
    source: String,
    field: String,
    value: String,
}

#[derive(Deserialize)]
struct RangeDecl {
    id: String,
    start: usize,
    length: usize,
}

#[derive(Deserialize)]
struct MergeDecl {
    id: String,
    start: usize,
    length: usize,
    mask: String,
}

#[derive(Deserialize)]
struct SetDecl {
    id: String,
    #[serde(default)]
    markers: Vec<MarkerDecl>,
    #[serde(default)]
    ranges: Vec<RangeDecl>,
    #[serde(default)]
    merges: Vec<MergeDecl>,
}

#[derive(Deserialize)]
struct KindDecl {
    kind: String,
    #[serde(default)]
    ranges: Vec<RangeDecl>,
    #[serde(default)]
    merges: Vec<MergeDecl>,
}

#[derive(Deserialize)]
struct SectionDecl {
    sets: Vec<SetDecl>,
    #[serde(default)]
    write_kinds: Vec<KindDecl>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    radio_owned: Option<SectionDecl>,
}

fn hex_bytes(what: &str, text: &str) -> Result<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(spec_err(
            what,
            format!("{text:?} is not an even number of hex digits"),
        ));
    }
    Ok((0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap_or(0))
        .collect())
}

fn ranges_of(list: Vec<RangeDecl>) -> Vec<OwnedRange> {
    list.into_iter()
        .map(|r| OwnedRange {
            id: r.id,
            start: r.start,
            length: r.length,
        })
        .collect()
}

fn merges_of(what: &str, list: Vec<MergeDecl>) -> Result<Vec<OwnedMerge>> {
    list.into_iter()
        .map(|m| {
            Ok(OwnedMerge {
                mask: hex_bytes(&format!("{what} merge {}", m.id), &m.mask)?,
                id: m.id,
                start: m.start,
                length: m.length,
            })
        })
        .collect()
}

/// The pieces of one set or kind entry as `(id, start, length)`.
fn spans<'a>(ranges: &'a [OwnedRange], merges: &'a [OwnedMerge]) -> Vec<(&'a str, usize, usize)> {
    ranges
        .iter()
        .map(|r| (r.id.as_str(), r.start, r.length))
        .chain(merges.iter().map(|m| (m.id.as_str(), m.start, m.length)))
        .collect()
}

fn check_parts(
    what: &str,
    ranges: &[OwnedRange],
    merges: &[OwnedMerge],
    image_size: usize,
) -> Result<()> {
    for (id, start, length) in spans(ranges, merges) {
        if length == 0 {
            return Err(spec_err(
                &format!("{what} part {id}"),
                format!("the part {id:?} has length 0"),
            ));
        }
        if start.checked_add(length).is_none_or(|end| end > image_size) {
            return Err(spec_err(
                &format!("{what} part {id}"),
                format!(
                    "the part {id:?} (start {start}, length {length}) lies outside the image of {image_size} bytes"
                ),
            ));
        }
    }
    for m in merges {
        if m.mask.len() != m.length {
            return Err(spec_err(
                &format!("{what} part {}", m.id),
                format!(
                    "the mask of the merge {:?} has {} bytes, its length is {}",
                    m.id,
                    m.mask.len(),
                    m.length
                ),
            ));
        }
        if m.mask.iter().all(|b| *b == 0) {
            return Err(spec_err(
                &format!("{what} part {}", m.id),
                format!("the mask of the merge {:?} is all zero", m.id),
            ));
        }
    }
    let all = spans(ranges, merges);
    for (i, (a, a_start, a_len)) in all.iter().enumerate() {
        for (b, b_start, b_len) in &all[i + 1..] {
            if a_start < &(b_start + b_len) && b_start < &(a_start + a_len) {
                return Err(spec_err(
                    &format!("{what} part {a}"),
                    format!("the part {a:?} overlaps the part {b:?}"),
                ));
            }
        }
    }
    Ok(())
}

impl RadioOwned {
    /// A declaration from sets and kind entries, unchecked (a pack that builds its declaration in code). The loader
    /// checks a dictionary's declaration; use [`RadioOwned::check`] for the same rules on one built in code.
    pub fn new(sets: Vec<OwnedSet>, kinds: Vec<KindParts>) -> RadioOwned {
        RadioOwned { sets, kinds }
    }

    /// The declared sets, in order.
    pub fn sets(&self) -> &[OwnedSet] {
        &self.sets
    }

    /// The declared write-kind entries.
    pub fn kinds(&self) -> &[KindParts] {
        &self.kinds
    }

    /// The entry of a write kind.
    pub fn kind(&self, kind: WriteKind) -> Option<&KindParts> {
        self.kinds.iter().find(|k| k.kind == kind)
    }

    /// Whether the pack declares nothing.
    pub fn is_empty(&self) -> bool {
        self.sets.is_empty() && self.kinds.is_empty()
    }

    /// Whether every marker has a resolved position ([`Marker::at`]). Only [`RadioOwned::resolve`] resolves one. The
    /// driver refuses a hook that returns an unresolved marker (R10.18).
    pub fn is_resolved(&self) -> bool {
        self.sets
            .iter()
            .all(|s| s.markers.iter().all(|m| m.at.is_some()))
    }

    /// Whether `other` declares the same sets, parts, masks, markers and write kinds as `self`, in the same order. The
    /// resolved marker position ([`Marker::at`]) is left out: it follows from the field and the pack's spec. The driver
    /// compares a pack's hook with its dictionary with this (R10.16).
    pub fn same_declaration(&self, other: &RadioOwned) -> bool {
        fn markers_eq(a: &[Marker], b: &[Marker]) -> bool {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| x.source == y.source && x.field == y.field && x.value == y.value)
        }
        self.sets.len() == other.sets.len()
            && self.kinds.len() == other.kinds.len()
            && self.sets.iter().zip(&other.sets).all(|(a, b)| {
                a.id == b.id
                    && markers_eq(&a.markers, &b.markers)
                    && a.ranges == b.ranges
                    && a.merges == b.merges
            })
            && self.kinds == other.kinds
    }

    /// What a dry run reports for a run with `kind`: every declared set in order, and the parts of the kind's entry.
    pub fn planned(&self, kind: Option<WriteKind>) -> PlannedPreserve {
        PlannedPreserve {
            kind,
            sets: self.sets.clone(),
            kind_parts: kind.and_then(|k| self.kind(k).cloned()),
        }
    }

    /// Check the rules that need only the declaration and the image size of the pack's plan: every part has a length
    /// above zero and lies inside the image; no two parts of one set, and none of one kind entry, overlap; every mask
    /// has exactly the length of its merge and is not all zero; set and part ids are unique; only the last set may
    /// have no markers; every kind appears at most once.
    pub fn check(&self, image_size: usize) -> Result<()> {
        let mut set_ids = BTreeSet::new();
        let mut part_ids = BTreeSet::new();
        for (i, s) in self.sets.iter().enumerate() {
            if !set_ids.insert(s.id.as_str()) {
                return Err(spec_err(
                    &format!("set {}", s.id),
                    format!("the set id {:?} is used twice", s.id),
                ));
            }
            if s.markers.is_empty() && i + 1 != self.sets.len() {
                return Err(spec_err(
                    &format!("set {}", s.id),
                    format!(
                        "the set {:?} has no markers but is not the last set; only the last set may be the default",
                        s.id
                    ),
                ));
            }
            check_parts(&format!("set {}", s.id), &s.ranges, &s.merges, image_size)?;
            for (id, _, _) in spans(&s.ranges, &s.merges) {
                if !part_ids.insert(id) {
                    return Err(spec_err(
                        &format!("part {id}"),
                        format!("the part id {id:?} is used twice"),
                    ));
                }
            }
        }
        let mut kinds = BTreeSet::new();
        for k in &self.kinds {
            let what = format!("write kind {}", k.kind.name());
            if !kinds.insert(k.kind) {
                return Err(spec_err(
                    &what,
                    format!("the write kind {:?} is declared twice", k.kind.name()),
                ));
            }
            check_parts(&what, &k.ranges, &k.merges, image_size)?;
            for (id, _, _) in spans(&k.ranges, &k.merges) {
                if !part_ids.insert(id) {
                    return Err(spec_err(
                        &format!("part {id}"),
                        format!("the part id {id:?} is used twice"),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Resolve every marker against the pack's spec: the field is declared, its record is placed exactly once in the
    /// image (one region of one format, not counted), and the marker's value has the field's size. Returns the
    /// declaration with the markers' positions filled.
    pub fn resolve(mut self, spec: &Spec) -> Result<RadioOwned> {
        for s in &mut self.sets {
            for (n, m) in s.markers.iter_mut().enumerate() {
                let what = format!("set {} marker {}", s.id, n + 1);
                let Some(f) = spec.field(&m.field) else {
                    return Err(spec_err(
                        &what,
                        format!(
                            "the marker names the field {:?}, which the pack does not declare",
                            m.field
                        ),
                    ));
                };
                let mut places = spec
                    .regions
                    .iter()
                    .filter(|r| r.record.as_deref() == Some(f.record.as_str()));
                let (Some(region), None) = (places.next(), places.next()) else {
                    return Err(spec_err(
                        &what,
                        format!(
                            "the field {:?} is not placed exactly once in the image (its record {:?} has no or several regions)",
                            m.field, f.record
                        ),
                    ));
                };
                if region.count.is_some_and(|c| c != 1) {
                    return Err(spec_err(
                        &what,
                        format!(
                            "the record {:?} of the field {:?} is a counted region",
                            f.record, m.field
                        ),
                    ));
                }
                if m.value.len() != f.size {
                    return Err(spec_err(
                        &what,
                        format!(
                            "the value has {} bytes, the field {:?} has {}",
                            m.value.len(),
                            m.field,
                            f.size
                        ),
                    ));
                }
                m.at = Some((region.offset + f.offset, f.size));
            }
        }
        Ok(self)
    }
}

/// The radio-owned declaration of a `protocol.json` value (schema 0.3.26): the shape rules. The rules that need the
/// image size or the pack's spec are [`RadioOwned::check`] and [`RadioOwned::resolve`], which [`crate::Protocol`]
/// applies. A dictionary without the section yields an empty declaration.
pub(crate) fn load(v: &Value) -> Result<RadioOwned> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err("-", e.to_string()))?;
    let Some(decl) = f.radio_owned else {
        return Ok(RadioOwned::default());
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(spec_err(
            "-",
            "the section radio_owned needs a schema_version of 0.3.26 or above".to_string(),
        ));
    }
    let mut sets = Vec::new();
    for s in decl.sets {
        let what = format!("set {}", s.id);
        let mut markers = Vec::new();
        for m in s.markers {
            let source = match m.source.as_str() {
                "image" => MarkerSource::Image,
                "radio" => MarkerSource::Radio,
                other => {
                    return Err(spec_err(
                        &what,
                        format!("the marker source {other:?} is not image or radio"),
                    ))
                }
            };
            markers.push(Marker {
                source,
                value: hex_bytes(&format!("{what} marker {}", m.field), &m.value)?,
                field: m.field,
                at: None,
            });
        }
        sets.push(OwnedSet {
            merges: merges_of(&what, s.merges)?,
            ranges: ranges_of(s.ranges),
            id: s.id,
            markers,
        });
    }
    let mut kinds = Vec::new();
    for k in decl.write_kinds {
        let Some(kind) = WriteKind::parse(&k.kind) else {
            return Err(spec_err(
                &format!("write kind {}", k.kind),
                format!("{:?} is not a kit-defined write kind (only clone)", k.kind),
            ));
        };
        let what = format!("write kind {}", k.kind);
        kinds.push(KindParts {
            kind,
            merges: merges_of(&what, k.merges)?,
            ranges: ranges_of(k.ranges),
        });
    }
    Ok(RadioOwned { sets, kinds })
}
