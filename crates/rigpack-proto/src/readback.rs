//! The read-back refinements of a pack (schema 0.3.13, capability P32, ADR 0032, owner approval (c)).
//!
//! A pack's protocol may declare, each scoped by a list of model codes:
//!
//! * **masks**: per-bit read-back masks. From an image offset, one mask byte per covered byte; the set bits of a mask
//!   byte may differ in the read-back compare.
//! * **rewritten ranges**: image ranges whose bytes the radio may rewrite at commit.
//! * a **secret view**: ranges that the normal read returns as a fill byte, and the privileged read (a read-only
//!   opt-in and read-allowlist entries) that returns them in full. A secret range is compared, never tolerated.
//! * a **drift check**: a read-path session between the backup and the write that reads declared ranges, sends one
//!   declared read-only opt-in command and reads the ranges again.
//!
//! The declarations reach the driver only through [`crate::DriverPack::readback`]: they are compile-time pack data, and
//! no file, environment variable, option or client adds, widens or switches off one. The compare ([`compare`]) leaves
//! out the volatile ranges first (the caller's predicate), then tolerates a differing byte only inside a rewritten
//! range or inside a mask with every differing bit set in the mask byte. Each tolerated byte is counted per entry.
//!
//! Schema 0.3.29 (ADR 0039) adds the record-class scope of masks and rewritten ranges, the verification read and the
//! verify-pass marker (see [`crate::readback_scope`]). They only keep the compare as strict or make it stricter:
//! [`compare_verified`] compares the bytes of the verification read exactly, once, with no tolerance.

use std::collections::BTreeSet;

use rigpack_spec::{Region, Spec};
use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};
use crate::readback_scope::{
    covered, field_ref, instances, model_instances, spec_err as scope_err, uint, FieldRef, Layout,
    Pass, PassDecl, PassScope, ScopedMask, ScopedRewritten, VerificationDecl, VerificationRead,
    VerifyPass,
};

fn spec_err(message: String) -> ProtoError {
    ProtoError::Spec {
        step: "readback".to_string(),
        message,
    }
}

/// The kind of a tolerance entry, as the write report spells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToleranceKind {
    /// A per-bit mask.
    Mask,
    /// A commit-rewritten range.
    CommitRewritten,
}

impl ToleranceKind {
    /// The name in the JSON of the write report.
    pub fn name(self) -> &'static str {
        match self {
            ToleranceKind::Mask => "mask",
            ToleranceKind::CommitRewritten => "commit-rewritten",
        }
    }
}

/// An image range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct Span {
    /// The first byte.
    pub offset: usize,
    /// The number of bytes.
    pub size: usize,
}

impl Span {
    fn overlaps(&self, other: &Span) -> bool {
        self.offset < other.offset + other.size && other.offset < self.offset + self.size
    }
}

/// A per-bit read-back mask.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mask {
    /// The key of the entry.
    pub key: String,
    /// The image offset of the first mask byte.
    pub offset: usize,
    /// One mask byte per covered byte; a set bit may differ.
    pub mask: Vec<u8>,
}

/// A commit-rewritten range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rewritten {
    /// The key of the entry.
    pub key: String,
    /// The image range.
    pub span: Span,
}

/// A secret view: ranges the normal read masks and the privileged read returns in full.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretView {
    /// The key of the entry.
    pub key: String,
    /// The secret ranges.
    pub ranges: Vec<Span>,
    /// The byte the normal read returns in the secret ranges.
    pub fill: u8,
    /// The read-only opt-in the privileged read enables (read path only).
    pub opt_in: String,
    /// The `read_allowlist` entry ids the privileged read sends.
    pub entries: Vec<String>,
}

/// A drift check: the ranges read before and after one read-path command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DriftCheck {
    /// The key of the entry.
    pub key: String,
    /// The ranges read before and after the command.
    pub ranges: Vec<Span>,
    /// The read-only opt-in the check enables (read path only).
    pub opt_in: String,
    /// The `read_allowlist` entry id of the command.
    pub entry: String,
}

/// One tolerance entry of the write report: a declared mask or rewritten range with the number of tolerated bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tolerance {
    /// Mask or commit-rewritten range.
    pub kind: ToleranceKind,
    /// The key of the entry.
    pub key: String,
    /// The image offset.
    pub offset: usize,
    /// The covered bytes.
    pub size: usize,
    /// The bytes of the read-back that differed and were tolerated in this entry.
    pub count: usize,
}

/// The first byte that the compare does not tolerate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Difference {
    /// The image offset.
    pub offset: usize,
    /// The byte of the approved image.
    pub expected: u8,
    /// The byte the read-back returned.
    pub read: u8,
}

/// The declarations that apply to one model. The default declares nothing: the compare is then exactly the volatile-only
/// compare.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Readback {
    masks: Vec<Mask>,
    rewritten: Vec<Rewritten>,
    secret: Option<SecretView>,
    drift: Option<DriftCheck>,
    scoped_masks: Vec<ScopedMask>,
    scoped_rewritten: Vec<ScopedRewritten>,
    verification: Option<VerificationRead>,
    passes: Vec<VerifyPass>,
    layout: Layout,
}

impl Readback {
    /// Whether `other` makes the same declarations as `self`: every mask, commit-rewritten range, scoped entry, secret
    /// view, drift check, verification read and verify-pass marker. The layout that the pack adds from its spec
    /// ([`Readback::with_layout`]) is left out. The driver compares a pack's hook with its dictionary with this
    /// (R10.16).
    pub fn same_declaration(&self, other: &Readback) -> bool {
        let Readback {
            masks,
            rewritten,
            secret,
            drift,
            scoped_masks,
            scoped_rewritten,
            verification,
            passes,
            layout: _,
        } = self;
        *masks == other.masks
            && *rewritten == other.rewritten
            && *secret == other.secret
            && *drift == other.drift
            && *scoped_masks == other.scoped_masks
            && *scoped_rewritten == other.scoped_rewritten
            && *verification == other.verification
            && *passes == other.passes
    }

    /// Declarations built in code, unchecked (a pack that builds them itself). The loader checks a dictionary's.
    pub fn new(
        masks: Vec<Mask>,
        rewritten: Vec<Rewritten>,
        secret: Option<SecretView>,
        drift: Option<DriftCheck>,
    ) -> Readback {
        Readback {
            masks,
            rewritten,
            secret,
            drift,
            ..Readback::default()
        }
    }

    /// These declarations with the record-class scoped masks and rewritten ranges (schema 0.3.29), unchecked.
    pub fn with_scoped(
        mut self,
        masks: Vec<ScopedMask>,
        rewritten: Vec<ScopedRewritten>,
    ) -> Readback {
        self.scoped_masks = masks;
        self.scoped_rewritten = rewritten;
        self
    }

    /// These declarations with a verification read and verify-pass markers (schema 0.3.29), unchecked.
    pub fn with_verification(
        mut self,
        verification: Option<VerificationRead>,
        passes: Vec<VerifyPass>,
    ) -> Readback {
        self.verification = verification;
        self.passes = passes;
        self
    }

    /// The scoped masks, in declaration order.
    pub fn scoped_masks(&self) -> &[ScopedMask] {
        &self.scoped_masks
    }

    /// The scoped commit-rewritten ranges, in declaration order.
    pub fn scoped_rewritten(&self) -> &[ScopedRewritten] {
        &self.scoped_rewritten
    }

    /// The verification read, when the model has one.
    pub fn verification_read(&self) -> Option<&VerificationRead> {
        self.verification.as_ref()
    }

    /// The verify-pass markers, in declaration order.
    pub fn pass_markers(&self) -> &[VerifyPass] {
        &self.passes
    }

    /// The number of bytes the verification read returns (the sum of its ranges), 0 without one.
    pub fn verification_size(&self) -> usize {
        self.verification
            .as_ref()
            .map_or(0, |v| v.ranges.iter().map(|r| r.size).sum())
    }

    /// These declarations with the layout of the image the pack's driver works on: the instances of every record class
    /// that a scoped entry or a marker names, and the marker fields. `regions` are the regions of the identity's layout.
    /// A pack calls it from [`crate::DriverPack::readback`]. A name the spec does not know leaves the entry without
    /// instances, so it tolerates nothing (the compare stays strict); the loader refuses such a dictionary first.
    pub fn with_layout(mut self, spec: &Spec, regions: &[Region]) -> Readback {
        let mut layout = Layout::default();
        let classes = self
            .scoped_masks
            .iter()
            .map(|m| m.record.as_str())
            .chain(self.scoped_rewritten.iter().map(|r| r.record.as_str()))
            .chain(self.passes.iter().flat_map(VerifyPass::records));
        for c in classes {
            layout
                .instances
                .insert(c.to_string(), instances(spec, regions, c));
        }
        for p in &self.passes {
            if let PassScope::Field { record, field, .. } = &p.scope {
                if let Ok(f) = field_ref(spec, record, field) {
                    layout.fields.insert(p.key.clone(), f);
                }
            }
        }
        self.layout = layout;
        self
    }

    /// The per-bit masks, in declaration order.
    pub fn masks(&self) -> &[Mask] {
        &self.masks
    }

    /// The commit-rewritten ranges, in declaration order.
    pub fn rewritten(&self) -> &[Rewritten] {
        &self.rewritten
    }

    /// The secret view, when the model has one.
    pub fn secret_view(&self) -> Option<&SecretView> {
        self.secret.as_ref()
    }

    /// The drift check, when the model has one.
    pub fn drift_check(&self) -> Option<&DriftCheck> {
        self.drift.as_ref()
    }

    /// Whether the model declares nothing.
    pub fn is_empty(&self) -> bool {
        self.masks.is_empty()
            && self.rewritten.is_empty()
            && self.secret.is_none()
            && self.drift.is_none()
            && self.scoped_masks.is_empty()
            && self.scoped_rewritten.is_empty()
            && self.verification.is_none()
            && self.passes.is_empty()
    }

    /// Every mask and rewritten range with count 0: the masks (the unscoped ones, then the scoped ones), then the
    /// rewritten ranges (the unscoped ones, then the scoped ones), each in declaration order. A scoped entry has its
    /// offset relative to the record and one count for all instances.
    pub fn tolerances(&self) -> Vec<Tolerance> {
        let entry = |kind, key: &str, offset, size| Tolerance {
            kind,
            key: key.to_string(),
            offset,
            size,
            count: 0,
        };
        let masks = self
            .masks
            .iter()
            .map(|m| entry(ToleranceKind::Mask, &m.key, m.offset, m.mask.len()));
        let scoped_masks = self
            .scoped_masks
            .iter()
            .map(|m| entry(ToleranceKind::Mask, &m.key, m.offset, m.mask.len()));
        let ranges = self.rewritten.iter().map(|r| {
            entry(
                ToleranceKind::CommitRewritten,
                &r.key,
                r.span.offset,
                r.span.size,
            )
        });
        let scoped_ranges = self.scoped_rewritten.iter().map(|r| {
            entry(
                ToleranceKind::CommitRewritten,
                &r.key,
                r.span.offset,
                r.span.size,
            )
        });
        masks
            .chain(scoped_masks)
            .chain(ranges)
            .chain(scoped_ranges)
            .collect()
    }

    /// The index into [`Readback::tolerances`] of the entry that tolerates the differing byte at `offset`, or `None`.
    /// A rewritten range tolerates any difference; a mask tolerates a difference only when every differing bit is a
    /// set bit of its mask byte. A rewritten range is tried first; an unscoped entry before a scoped one. A scoped entry
    /// applies only inside an instance of its record class.
    fn tolerated_by(&self, offset: usize, expected: u8, read: u8) -> Option<usize> {
        let first_range = self.masks.len() + self.scoped_masks.len();
        if let Some(i) = self
            .rewritten
            .iter()
            .position(|r| (r.span.offset..r.span.offset + r.span.size).contains(&offset))
        {
            return Some(first_range + i);
        }
        if let Some(i) = self.scoped_rewritten.iter().position(|r| {
            self.instance_at(&r.record, offset)
                .is_some_and(|rel| (r.span.offset..r.span.offset + r.span.size).contains(&rel))
        }) {
            return Some(first_range + self.rewritten.len() + i);
        }
        if let Some(i) = self.masks.iter().position(|m| {
            offset
                .checked_sub(m.offset)
                .and_then(|i| m.mask.get(i))
                .is_some_and(|b| (expected ^ read) & !b == 0)
        }) {
            return Some(i);
        }
        self.scoped_masks
            .iter()
            .position(|m| {
                self.instance_at(&m.record, offset)
                    .and_then(|rel| rel.checked_sub(m.offset))
                    .and_then(|i| m.mask.get(i))
                    .is_some_and(|b| (expected ^ read) & !b == 0)
            })
            .map(|i| self.masks.len() + i)
    }

    /// The offset of `offset` relative to the start of the instance of `record` that holds it, if one does.
    fn instance_at(&self, record: &str, offset: usize) -> Option<usize> {
        self.layout
            .instances_of(record)
            .iter()
            .find(|s| (s.offset..s.offset + s.size).contains(&offset))
            .map(|s| offset - s.offset)
    }

    /// The pass of every byte of the approved image: `None` for a byte that no marker governs. A marker governs the
    /// instances of its record classes; a field marker reads the field of each instance in the approved image. A
    /// marker whose field cannot be read takes the verification pass (the strict one).
    fn pass_map(&self, expected: &[u8]) -> Vec<Option<Pass>> {
        let mut map = vec![
            None;
            if self.passes.is_empty() {
                0
            } else {
                expected.len()
            }
        ];
        for p in &self.passes {
            for class in p.records() {
                for inst in self.layout.instances_of(class) {
                    let pass = match &p.scope {
                        PassScope::Records(_) => p.pass,
                        PassScope::Field { values, .. } => {
                            let value = self.layout.fields.get(&p.key).and_then(|f: &FieldRef| {
                                uint(expected, inst.offset + f.offset, f.size, f.big_endian)
                            });
                            match value {
                                Some(v) if values.contains(&v) => p.pass,
                                Some(_) => Pass::Normal,
                                None => Pass::Verification,
                            }
                        }
                    };
                    for slot in map.iter_mut().skip(inst.offset).take(inst.size) {
                        slot.get_or_insert(pass);
                    }
                }
            }
        }
        map
    }

    /// Check the rules of the schema on these declarations of one model: no size 0, no empty or all-zero mask, no
    /// overlapping masks, no overlapping rewritten ranges, no drift range inside a secret range.
    pub fn check(&self) -> Result<()> {
        let mut spans: Vec<(&str, Span)> = Vec::new();
        for m in &self.masks {
            if m.mask.is_empty() {
                return Err(spec_err(format!("mask {:?} has no mask byte", m.key)));
            }
            if m.mask.iter().all(|b| *b == 0) {
                return Err(spec_err(format!("mask {:?} is all zero", m.key)));
            }
            let s = Span {
                offset: m.offset,
                size: m.mask.len(),
            };
            if let Some((k, _)) = spans.iter().find(|(_, o)| o.overlaps(&s)) {
                return Err(spec_err(format!("mask {:?} overlaps mask {k:?}", m.key)));
            }
            spans.push((&m.key, s));
        }
        let mut spans: Vec<(&str, Span)> = Vec::new();
        for r in &self.rewritten {
            if r.span.size == 0 {
                return Err(spec_err(format!("range {:?} has size 0", r.key)));
            }
            if let Some((k, _)) = spans.iter().find(|(_, o)| o.overlaps(&r.span)) {
                return Err(spec_err(format!("range {:?} overlaps range {k:?}", r.key)));
            }
            spans.push((&r.key, r.span));
        }
        let mut scoped: Vec<(&str, &str, Span)> = Vec::new();
        for m in &self.scoped_masks {
            if m.mask.is_empty() {
                return Err(spec_err(format!("mask {:?} has no mask byte", m.key)));
            }
            if m.mask.iter().all(|b| *b == 0) {
                return Err(spec_err(format!("mask {:?} is all zero", m.key)));
            }
            let s = Span {
                offset: m.offset,
                size: m.mask.len(),
            };
            if let Some((_, k, _)) = scoped
                .iter()
                .find(|(c, _, o)| *c == m.record && o.overlaps(&s))
            {
                return Err(spec_err(format!(
                    "mask {:?} overlaps mask {k:?} inside the record {:?}",
                    m.key, m.record
                )));
            }
            scoped.push((&m.record, &m.key, s));
        }
        let mut scoped: Vec<(&str, &str, Span)> = Vec::new();
        for r in &self.scoped_rewritten {
            if r.span.size == 0 {
                return Err(spec_err(format!("range {:?} has size 0", r.key)));
            }
            if let Some((_, k, _)) = scoped
                .iter()
                .find(|(c, _, o)| *c == r.record && o.overlaps(&r.span))
            {
                return Err(spec_err(format!(
                    "range {:?} overlaps range {k:?} inside the record {:?}",
                    r.key, r.record
                )));
            }
            scoped.push((&r.record, &r.key, r.span));
        }
        if let Some(v) = &self.verification {
            for (i, r) in v.ranges.iter().enumerate() {
                if r.size == 0 {
                    return Err(spec_err(format!(
                        "verification read {:?} has a range of size 0 at {}",
                        v.key, r.offset
                    )));
                }
                if v.ranges[..i].iter().any(|o| o.overlaps(r)) {
                    return Err(spec_err(format!(
                        "verification read {:?} has overlapping ranges at {}",
                        v.key, r.offset
                    )));
                }
            }
        }
        for (i, p) in self.passes.iter().enumerate() {
            let mine = p.records();
            if let Some(o) = self.passes[..i]
                .iter()
                .find(|o| o.records().iter().any(|c| mine.contains(c)))
            {
                return Err(spec_err(format!(
                    "verify pass {:?} marks a record class that verify pass {:?} marks too",
                    p.key, o.key
                )));
            }
        }
        if self.verification.is_none() && self.passes.iter().any(|p| p.pass == Pass::Verification) {
            return Err(spec_err(
                "a verify pass selects the verification pass, but the model has no verification read".to_string(),
            ));
        }
        if let Some(s) = &self.secret {
            if let Some(z) = s.ranges.iter().find(|r| r.size == 0) {
                return Err(spec_err(format!(
                    "secret view {:?} has a range of size 0 at {}",
                    s.key, z.offset
                )));
            }
        }
        if let Some(d) = &self.drift {
            if let Some(z) = d.ranges.iter().find(|r| r.size == 0) {
                return Err(spec_err(format!(
                    "drift check {:?} has a range of size 0 at {}",
                    d.key, z.offset
                )));
            }
            if let Some(s) = &self.secret {
                if d.ranges
                    .iter()
                    .any(|a| s.ranges.iter().any(|b| a.overlaps(b)))
                {
                    return Err(spec_err(format!(
                        "drift check {:?} overlaps the secret view {:?}",
                        d.key, s.key
                    )));
                }
            }
        }
        Ok(())
    }
}

/// The read-back compare. `volatile` says which offsets the layout's volatile ranges (F23) leave out; they are never
/// counted. Every other differing byte is tolerated by a declared rewritten range or mask, and counted there, or it is
/// the returned [`Difference`] (the first one). On success the list has every declared entry, count 0 included.
/// It is [`compare_verified`] without verification bytes.
pub fn compare(
    expected: &[u8],
    read: &[u8],
    volatile: impl Fn(usize) -> bool,
    decls: &Readback,
) -> std::result::Result<Vec<Tolerance>, Difference> {
    compare_verified(expected, read, None, volatile, decls)
}

/// The read-back compare with the verification read (schema 0.3.29, ADR 0039). `verification` is what the verification
/// read returned: the bytes of the declared ranges, in range order ([`gather`] order). A byte in a replaced range is
/// compared from the verification bytes instead of the read-back, **exactly**: no volatile range, rewritten range or
/// mask tolerates it. The replaced ranges of a record class that a verify-pass marker governs are the instances of the
/// verification pass; an instance of the normal pass is compared as the normal read-back is. Every byte is compared once.
/// A model that declares a verification read and gets no bytes, or too few, ends at the first byte the verification read
/// did not return (the compare never passes without it). A model without a verification read ignores `verification`.
pub fn compare_verified(
    expected: &[u8],
    read: &[u8],
    verification: Option<&[u8]>,
    volatile: impl Fn(usize) -> bool,
    decls: &Readback,
) -> std::result::Result<Vec<Tolerance>, Difference> {
    let mut out = decls.tolerances();
    let replaced = decls.replaced_offsets(expected.len());
    let passes = decls.pass_map(expected);
    for (offset, (&e, &r)) in expected.iter().zip(read).enumerate() {
        let exact = replaced
            .get(offset)
            .copied()
            .flatten()
            .filter(|_| passes.get(offset).copied().flatten() != Some(Pass::Normal));
        if let Some(at) = exact {
            let v = verification.and_then(|b| b.get(at)).copied();
            if v != Some(e) {
                return Err(Difference {
                    offset,
                    expected: e,
                    // a byte that the verification read did not return can never equal the approved one
                    read: v.unwrap_or(!e),
                });
            }
            continue;
        }
        if e == r || volatile(offset) {
            continue;
        }
        match decls.tolerated_by(offset, e, r) {
            Some(i) => out[i].count += 1,
            None => {
                return Err(Difference {
                    offset,
                    expected: e,
                    read: r,
                })
            }
        }
    }
    Ok(out)
}

impl Readback {
    /// For every image offset below `len`, the index into the verification bytes if a verification range replaces it.
    fn replaced_offsets(&self, len: usize) -> Vec<Option<usize>> {
        let Some(v) = &self.verification else {
            return Vec::new();
        };
        let mut map = vec![None; len];
        let mut next = 0;
        for r in &v.ranges {
            for i in 0..r.size {
                if let Some(slot) = map.get_mut(r.offset + i) {
                    slot.get_or_insert(next + i);
                }
            }
            next += r.size;
        }
        map
    }
}

/// The bytes of `image` inside `ranges`, in range order (what a drift check compares).
pub fn gather(image: &[u8], ranges: &[Span]) -> Vec<u8> {
    ranges
        .iter()
        .flat_map(|s| image.iter().skip(s.offset).take(s.size).copied())
        .collect()
}

/// The first offset at which two gathered reads of `ranges` differ, with both bytes (a drift), or `None`.
pub fn first_drift(ranges: &[Span], before: &[u8], after: &[u8]) -> Option<Difference> {
    let offsets = ranges.iter().flat_map(|s| s.offset..s.offset + s.size);
    offsets
        .zip(before.iter().zip(after))
        .find(|(_, (a, b))| a != b)
        .map(|(offset, (&expected, &read))| Difference {
            offset,
            expected,
            read,
        })
}

#[derive(Deserialize)]
struct MaskDecl {
    key: String,
    models: Vec<String>,
    #[serde(default)]
    record: Option<String>,
    offset: usize,
    mask: Vec<u8>,
}

#[derive(Deserialize)]
struct RangeDecl {
    key: String,
    models: Vec<String>,
    #[serde(default)]
    record: Option<String>,
    offset: usize,
    size: usize,
}

#[derive(Deserialize)]
struct SecretDecl {
    key: String,
    models: Vec<String>,
    ranges: Vec<Span>,
    fill: u8,
    opt_in: String,
    entries: Vec<String>,
}

#[derive(Deserialize)]
struct DriftDecl {
    key: String,
    models: Vec<String>,
    ranges: Vec<Span>,
    opt_in: String,
    entry: String,
}

#[derive(Deserialize, Default)]
struct Decl {
    #[serde(default)]
    masks: Vec<MaskDecl>,
    #[serde(default)]
    rewritten: Vec<RangeDecl>,
    #[serde(default)]
    secret_views: Vec<SecretDecl>,
    #[serde(default)]
    drift_checks: Vec<DriftDecl>,
    #[serde(default)]
    verification_reads: Vec<VerificationDecl>,
    #[serde(default)]
    pass_markers: Vec<PassDecl>,
}

#[derive(Deserialize, Default)]
struct File {
    #[serde(default)]
    readback: Option<Decl>,
    #[serde(default)]
    opt_ins: Vec<OptIn>,
    #[serde(default)]
    read_allowlist: Vec<Entry>,
    #[serde(default)]
    write_set: Vec<Entry>,
}

#[derive(Deserialize)]
struct OptIn {
    id: String,
    #[serde(default)]
    paths: Vec<String>,
}

#[derive(Deserialize)]
struct Entry {
    id: String,
}

/// The declarations of a whole protocol, each with the models it applies to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReadbackSet {
    masks: Vec<(Vec<String>, Mask)>,
    rewritten: Vec<(Vec<String>, Rewritten)>,
    secret: Vec<(Vec<String>, SecretView)>,
    drift: Vec<(Vec<String>, DriftCheck)>,
    scoped_masks: Vec<(Vec<String>, ScopedMask)>,
    scoped_rewritten: Vec<(Vec<String>, ScopedRewritten)>,
    verification: Vec<(Vec<String>, VerificationRead)>,
    passes: Vec<(Vec<String>, VerifyPass)>,
}

fn pick<T: Clone>(v: &[(Vec<String>, T)], model: &str) -> Vec<T> {
    v.iter()
        .filter(|(m, _)| m.iter().any(|x| x == model))
        .map(|(_, t)| t.clone())
        .collect()
}

impl ReadbackSet {
    /// Whether the protocol declares nothing.
    pub fn is_empty(&self) -> bool {
        self.masks.is_empty()
            && self.rewritten.is_empty()
            && self.secret.is_empty()
            && self.drift.is_empty()
            && self.scoped_masks.is_empty()
            && self.scoped_rewritten.is_empty()
            && self.verification.is_empty()
            && self.passes.is_empty()
    }

    /// The declarations that apply to `model`, in declaration order (empty for a model none names).
    pub fn for_model(&self, model: &str) -> Readback {
        Readback {
            masks: pick(&self.masks, model),
            rewritten: pick(&self.rewritten, model),
            secret: pick(&self.secret, model).into_iter().next(),
            drift: pick(&self.drift, model).into_iter().next(),
            scoped_masks: pick(&self.scoped_masks, model),
            scoped_rewritten: pick(&self.scoped_rewritten, model),
            verification: pick(&self.verification, model).into_iter().next(),
            passes: pick(&self.passes, model),
            layout: Layout::default(),
        }
    }

    /// The declarations that apply to `model`, with the layout of the image attached (see [`Readback::with_layout`]).
    pub fn for_model_in(&self, model: &str, spec: &Spec, regions: &[Region]) -> Readback {
        self.for_model(model).with_layout(spec, regions)
    }

    /// Every model code a declaration names, sorted.
    pub fn models(&self) -> Vec<String> {
        let mut all: BTreeSet<&String> = BTreeSet::new();
        all.extend(self.masks.iter().flat_map(|(m, _)| m));
        all.extend(self.rewritten.iter().flat_map(|(m, _)| m));
        all.extend(self.secret.iter().flat_map(|(m, _)| m));
        all.extend(self.drift.iter().flat_map(|(m, _)| m));
        all.extend(self.scoped_masks.iter().flat_map(|(m, _)| m));
        all.extend(self.scoped_rewritten.iter().flat_map(|(m, _)| m));
        all.extend(self.verification.iter().flat_map(|(m, _)| m));
        all.extend(self.passes.iter().flat_map(|(m, _)| m));
        all.into_iter().cloned().collect()
    }
}

fn fail<T>(model: &str, m: String) -> Result<T> {
    Err(scope_err(format!("model {model:?}: {m}")))
}

impl ReadbackSet {
    /// The checks that need the pack's layout (schema 0.3.29): every record class of a scoped entry or a marker is a record
    /// of the fields dictionary with instances in the image layout of the model (the layouts that list the model and have
    /// the image size `image_size`), a scoped entry fits inside the record, a marker field is an unmasked unsigned
    /// integer field of the record, a verification range lies inside the image, and a record that a marker can select
    /// for the verification pass lies inside the verification read's ranges.
    pub fn check_spec(&self, spec: &Spec, image_size: Option<usize>) -> Result<()> {
        for model in self.models() {
            let one = self.for_model(&model);
            let wants_layout = !one.scoped_masks.is_empty()
                || !one.scoped_rewritten.is_empty()
                || !one.passes.is_empty()
                || one.verification.is_some();
            if !wants_layout {
                continue;
            }
            let Some(size) = image_size else {
                return Err(scope_err(format!(
                    "model {model:?}: the declarations need the image size of a block plan"
                )));
            };
            let class = |record: &str| -> Result<Vec<Span>> {
                let Some(r) = spec.record(record) else {
                    return fail(
                        &model,
                        format!("the record class {record:?} is not a record of the pack"),
                    );
                };
                let inst = model_instances(spec, &model, size, record);
                if inst.is_empty() {
                    return fail(&model, format!(
                        "the record class {record:?} has no instance in the image layout of the model"
                    ));
                }
                if r.size == 0 {
                    return fail(&model, format!("the record class {record:?} has size 0"));
                }
                Ok(inst)
            };
            for m in &one.scoped_masks {
                class(&m.record)?;
                let size = spec.record(&m.record).map_or(0, |r| r.size);
                if m.offset + m.mask.len() > size {
                    return fail(
                        &model,
                        format!(
                            "mask {:?} does not fit inside the record {:?} of {size} bytes",
                            m.key, m.record
                        ),
                    );
                }
            }
            for r in &one.scoped_rewritten {
                class(&r.record)?;
                let size = spec.record(&r.record).map_or(0, |r| r.size);
                if r.span.offset + r.span.size > size {
                    return fail(
                        &model,
                        format!(
                            "range {:?} does not fit inside the record {:?} of {size} bytes",
                            r.key, r.record
                        ),
                    );
                }
            }
            if let Some(v) = &one.verification {
                if let Some(r) = v.ranges.iter().find(|r| r.offset + r.size > size) {
                    return fail(&model, format!(
                        "verification read {:?} has a range at {} of size {} outside the image of {size} bytes",
                        v.key, r.offset, r.size
                    ));
                }
            }
            for p in &one.passes {
                for c in p.records() {
                    let inst = class(c)?;
                    if let PassScope::Field { record, field, .. } = &p.scope {
                        if let Err(e) = field_ref(spec, record, field) {
                            return fail(&model, format!("verify pass {:?}: {e}", p.key));
                        }
                    }
                    if p.pass == Pass::Verification {
                        let ranges = one.verification.as_ref().map_or(&[][..], |v| &v.ranges);
                        if let Some(i) = inst.iter().find(|i| !covered(i, ranges)) {
                            return fail(&model, format!(
                                "verify pass {:?}: an instance of the record {c:?} at {} may be marked for the verification pass but lies outside the ranges of the verification read",
                                p.key, i.offset
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

fn unique<'a>(what: &str, keys: impl Iterator<Item = &'a String>) -> Result<()> {
    let mut seen = BTreeSet::new();
    for k in keys {
        if !seen.insert(k) {
            return Err(spec_err(format!("{what} {k:?} is listed twice")));
        }
    }
    Ok(())
}

fn check_models(what: &str, key: &str, models: &[String]) -> Result<()> {
    if models.is_empty() {
        return Err(spec_err(format!("{what} {key:?} names no model")));
    }
    Ok(())
}

/// The read-back declarations of a `protocol.json` value, checked (schema 0.3.13). A dictionary without the section
/// yields an empty set.
pub(crate) fn load(v: &Value) -> Result<ReadbackSet> {
    let f: File = serde_json::from_value(v.clone()).map_err(|e| spec_err(e.to_string()))?;
    let Some(d) = f.readback else {
        return Ok(ReadbackSet::default());
    };
    let new = d.masks.iter().any(|m| m.record.is_some())
        || d.rewritten.iter().any(|m| m.record.is_some())
        || !d.verification_reads.is_empty()
        || !d.pass_markers.is_empty();
    if new && crate::link::version_of(v).is_some_and(|x| x < (0, 3, 29)) {
        return Err(spec_err(
            "a record class, a verification read or a verify pass needs a schema_version of 0.3.29 or above"
                .to_string(),
        ));
    }
    unique("mask", d.masks.iter().map(|m| &m.key))?;
    unique("range", d.rewritten.iter().map(|m| &m.key))?;
    unique("secret view", d.secret_views.iter().map(|m| &m.key))?;
    unique("drift check", d.drift_checks.iter().map(|m| &m.key))?;
    unique(
        "verification read",
        d.verification_reads.iter().map(|m| &m.key),
    )?;
    unique("verify pass", d.pass_markers.iter().map(|m| &m.key))?;
    let read_only = |what: &str, key: &str, opt_in: &str| -> Result<()> {
        match f.opt_ins.iter().find(|o| o.id == opt_in) {
            None => Err(spec_err(format!(
                "{what} {key:?} names the opt-in {opt_in:?}, which the protocol does not declare"
            ))),
            Some(o) if o.paths != ["read"] => Err(spec_err(format!(
                "{what} {key:?} names the opt-in {opt_in:?}, which is not read-path only"
            ))),
            Some(_) => Ok(()),
        }
    };
    let on_read_path = |what: &str, key: &str, entry: &str| -> Result<()> {
        if f.write_set.iter().any(|e| e.id == entry) {
            return Err(spec_err(format!(
                "{what} {key:?} names the entry {entry:?}, which is a write_set entry"
            )));
        }
        if !f.read_allowlist.iter().any(|e| e.id == entry) {
            return Err(spec_err(format!(
                "{what} {key:?} names the entry {entry:?}, which is not in the read_allowlist"
            )));
        }
        Ok(())
    };
    let mut set = ReadbackSet::default();
    for m in d.masks {
        check_models("mask", &m.key, &m.models)?;
        if let Some(record) = m.record {
            set.scoped_masks.push((
                m.models,
                ScopedMask {
                    key: m.key,
                    record,
                    offset: m.offset,
                    mask: m.mask,
                },
            ));
            continue;
        }
        set.masks.push((
            m.models,
            Mask {
                key: m.key,
                offset: m.offset,
                mask: m.mask,
            },
        ));
    }
    for r in d.rewritten {
        check_models("range", &r.key, &r.models)?;
        if let Some(record) = r.record {
            set.scoped_rewritten.push((
                r.models,
                ScopedRewritten {
                    key: r.key,
                    record,
                    span: Span {
                        offset: r.offset,
                        size: r.size,
                    },
                },
            ));
            continue;
        }
        set.rewritten.push((
            r.models,
            Rewritten {
                key: r.key,
                span: Span {
                    offset: r.offset,
                    size: r.size,
                },
            },
        ));
    }
    for s in d.secret_views {
        check_models("secret view", &s.key, &s.models)?;
        read_only("secret view", &s.key, &s.opt_in)?;
        for e in &s.entries {
            on_read_path("secret view", &s.key, e)?;
        }
        set.secret.push((
            s.models,
            SecretView {
                key: s.key,
                ranges: s.ranges,
                fill: s.fill,
                opt_in: s.opt_in,
                entries: s.entries,
            },
        ));
    }
    for c in d.drift_checks {
        check_models("drift check", &c.key, &c.models)?;
        read_only("drift check", &c.key, &c.opt_in)?;
        on_read_path("drift check", &c.key, &c.entry)?;
        set.drift.push((
            c.models,
            DriftCheck {
                key: c.key,
                ranges: c.ranges,
                opt_in: c.opt_in,
                entry: c.entry,
            },
        ));
    }
    for c in d.verification_reads {
        check_models("verification read", &c.key, &c.models)?;
        read_only("verification read", &c.key, &c.opt_in)?;
        for e in &c.entries {
            on_read_path("verification read", &c.key, e)?;
        }
        set.verification.push((
            c.models,
            VerificationRead {
                key: c.key,
                opt_in: c.opt_in,
                entries: c.entries,
                ranges: c.ranges,
            },
        ));
    }
    for c in d.pass_markers {
        check_models("verify pass", &c.key, &c.models)?;
        set.passes.push((c.models.clone(), c.marker()?));
    }
    for model in set.models() {
        let one = set.for_model(&model);
        let verifications = pick(&set.verification, &model).len();
        if verifications > 1 {
            return Err(spec_err(format!(
                "model {model:?} has {verifications} verification reads, at most one is allowed"
            )));
        }
        one.check()
            .map_err(|e| spec_err(format!("model {model:?}: {e}")))?;
        let secrets = pick(&set.secret, &model).len();
        if secrets > 1 {
            return Err(spec_err(format!(
                "model {model:?} has {secrets} secret views, at most one is allowed"
            )));
        }
        let drifts = pick(&set.drift, &model).len();
        if drifts > 1 {
            return Err(spec_err(format!(
                "model {model:?} has {drifts} drift checks, at most one is allowed"
            )));
        }
    }
    Ok(set)
}
