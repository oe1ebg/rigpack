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

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};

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
}

impl Readback {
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
        }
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
    }

    /// Every mask and rewritten range with count 0, masks first, each in declaration order.
    pub fn tolerances(&self) -> Vec<Tolerance> {
        let masks = self.masks.iter().map(|m| Tolerance {
            kind: ToleranceKind::Mask,
            key: m.key.clone(),
            offset: m.offset,
            size: m.mask.len(),
            count: 0,
        });
        let ranges = self.rewritten.iter().map(|r| Tolerance {
            kind: ToleranceKind::CommitRewritten,
            key: r.key.clone(),
            offset: r.span.offset,
            size: r.span.size,
            count: 0,
        });
        masks.chain(ranges).collect()
    }

    /// The index into [`Readback::tolerances`] of the entry that tolerates the differing byte at `offset`, or `None`.
    /// A rewritten range tolerates any difference; a mask tolerates a difference only when every differing bit is a
    /// set bit of its mask byte. A rewritten range is tried first.
    fn tolerated_by(&self, offset: usize, expected: u8, read: u8) -> Option<usize> {
        if let Some(i) = self
            .rewritten
            .iter()
            .position(|r| (r.span.offset..r.span.offset + r.span.size).contains(&offset))
        {
            return Some(self.masks.len() + i);
        }
        self.masks.iter().position(|m| {
            offset
                .checked_sub(m.offset)
                .and_then(|i| m.mask.get(i))
                .is_some_and(|b| (expected ^ read) & !b == 0)
        })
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
pub fn compare(
    expected: &[u8],
    read: &[u8],
    volatile: impl Fn(usize) -> bool,
    decls: &Readback,
) -> std::result::Result<Vec<Tolerance>, Difference> {
    let mut out = decls.tolerances();
    for (offset, (&e, &r)) in expected.iter().zip(read).enumerate() {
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
    offset: usize,
    mask: Vec<u8>,
}

#[derive(Deserialize)]
struct RangeDecl {
    key: String,
    models: Vec<String>,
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
    }

    /// The declarations that apply to `model`, in declaration order (empty for a model none names).
    pub fn for_model(&self, model: &str) -> Readback {
        Readback {
            masks: pick(&self.masks, model),
            rewritten: pick(&self.rewritten, model),
            secret: pick(&self.secret, model).into_iter().next(),
            drift: pick(&self.drift, model).into_iter().next(),
        }
    }

    /// Every model code a declaration names, sorted.
    pub fn models(&self) -> Vec<String> {
        let mut all: BTreeSet<&String> = BTreeSet::new();
        all.extend(self.masks.iter().flat_map(|(m, _)| m));
        all.extend(self.rewritten.iter().flat_map(|(m, _)| m));
        all.extend(self.secret.iter().flat_map(|(m, _)| m));
        all.extend(self.drift.iter().flat_map(|(m, _)| m));
        all.into_iter().cloned().collect()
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
    unique("mask", d.masks.iter().map(|m| &m.key))?;
    unique("range", d.rewritten.iter().map(|m| &m.key))?;
    unique("secret view", d.secret_views.iter().map(|m| &m.key))?;
    unique("drift check", d.drift_checks.iter().map(|m| &m.key))?;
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
    for model in set.models() {
        let one = set.for_model(&model);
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
