//! Table edits (SPEC R21, ADR 0016): add, delete and move an entry of a table that the field dictionary names
//! (`tables`, `references`, `derived` of `fields.json`). An edit works on the lossless document of a parsed file, as
//! one atomic step: the edits apply in order, every reference to a table is renumbered or follows its delete
//! policy, derived values are recomputed, and the bytes are built from the edited document with the secrets of the
//! original. The result is applied (document, bytes, notes) or refused (findings, no bytes).
//!
//! The rules are the dictionary's; this module knows no radio. An invalid request is an [`Error`] that names the
//! table and the index and never holds a value of the document.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use rigpack_spec::{
    DerivedDef, DerivedKind, Error, Identity, OnDelete, OnMove, RefDef, Region, Result, Spec,
    TableDef,
};

use crate::check::{codes, Finding, Severity};
use crate::document::Document;
use crate::dump::{resolve_all, View};
use crate::edit_limits::{member_lists_in_file, Change};
use crate::eligible;
use crate::format::walker::stored_index;
use crate::tag;

/// One edit of a table.
#[derive(Debug, Clone, PartialEq)]
pub enum Edit {
    /// Insert `entry` at `at` (default: the end; a slot table: the lowest free slot; a sorted table: sorted).
    Add {
        table: String,
        at: Option<usize>,
        entry: Value,
    },
    /// Remove the entry at `index`.
    Delete { table: String, index: usize },
    /// Move the entry at `from` to `to`.
    Move {
        table: String,
        from: usize,
        to: usize,
    },
    /// Set fields in place (ADR 0053): of a table entry or of a record outside a table. It is no edit of the
    /// bindings: the shells do not name it, `apply` uses it.
    Set {
        target: SetTarget,
        values: Map<String, Value>,
    },
}

/// Where a [`Edit::Set`] writes.
#[derive(Debug, Clone, PartialEq)]
pub enum SetTarget {
    /// The entry at `index` of a table: its position, its slot or its place in the list of an id table.
    Entry { table: String, index: usize },
    /// The record at the document path `path` (dotted, a list element by its number).
    /// `record` names the spec record of the fields, when it is known; the values are then checked against it.
    Record {
        path: String,
        record: Option<String>,
    },
}

impl Edit {
    /// The edit of a conformance case (`edit_case.schema.json`).
    pub fn from_json(v: &Value) -> Result<Edit> {
        let bad = || Error::Request("an edit needs op, table and its positions".into());
        let table = v
            .get("table")
            .and_then(Value::as_str)
            .ok_or_else(bad)?
            .to_owned();
        let num = |k: &str| v.get(k).and_then(Value::as_u64).map(|n| n as usize);
        match v.get("op").and_then(Value::as_str) {
            Some("add") => Ok(Edit::Add {
                table,
                at: num("at"),
                entry: v.get("entry").cloned().ok_or_else(bad)?,
            }),
            Some("delete") => Ok(Edit::Delete {
                table,
                index: num("index").ok_or_else(bad)?,
            }),
            Some("move") => Ok(Edit::Move {
                table,
                from: num("from").ok_or_else(bad)?,
                to: num("to").ok_or_else(bad)?,
            }),
            _ => Err(bad()),
        }
    }

    pub fn table(&self) -> &str {
        match self {
            Edit::Add { table, .. } | Edit::Delete { table, .. } | Edit::Move { table, .. } => {
                table
            }
            Edit::Set { target, .. } => match target {
                SetTarget::Entry { table, .. } => table,
                SetTarget::Record { path, .. } => path,
            },
        }
    }
}

/// An applied edit.
#[derive(Clone)]
pub struct Applied {
    /// The edited lossless document.
    pub document: Document,
    /// The file built from it with the secrets of the original.
    pub bytes: Vec<u8>,
    /// What changed besides the edits themselves.
    pub notes: Vec<String>,
    /// The secrets of the file, at the places of the entries after the edits.
    pub(crate) secrets: crate::secrets::Secrets,
}

impl std::fmt::Debug for Applied {
    /// The size of the file, never its bytes: they hold the secrets.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Applied")
            .field("bytes", &format_args!("{} bytes", self.bytes.len()))
            .field("notes", &self.notes)
            .finish_non_exhaustive()
    }
}

/// The result of [`Kit::edit`](crate::Kit::edit).
#[derive(Debug, Clone)]
pub enum EditOutcome {
    Applied(Applied),
    /// The edit is refused: findings, no bytes.
    Refused(Vec<Finding>),
}

/// Where a record of the file lies: for the offsets of findings.
pub struct Locator {
    /// (record, region key, first region offset in the file, count, stride, region)
    regions: Vec<(String, String, usize, Option<usize>, usize, Region)>,
}

impl Locator {
    pub fn new(spec: &Spec, views: &[View]) -> Locator {
        let mut regions = Vec::new();
        for r in resolve_all(spec, views) {
            let Some(rec) = r.region.record.clone() else {
                continue;
            };
            let base = views[r.view].base;
            let stride = r.region.count.filter(|&n| n > 0).map(|n| r.region.size / n);
            regions.push((
                rec,
                r.region.key.clone(),
                base + r.region.offset,
                r.region.count,
                stride.unwrap_or(r.region.size),
                r.region.clone(),
            ));
        }
        Locator { regions }
    }

    /// Whether a region of the file holds `record`, as its record or through the fields of its record.
    pub(crate) fn holds(&self, spec: &Spec, record: &str) -> bool {
        let mut seen: Vec<&str> = self.regions.iter().map(|r| r.0.as_str()).collect();
        let mut next = 0;
        while let Some(&r) = seen.get(next) {
            next += 1;
            for el in spec.fields_of(r).filter_map(|f| f.element.as_deref()) {
                if !seen.contains(&el) {
                    seen.push(el);
                }
            }
        }
        seen.contains(&record)
    }

    /// (offset, region key) of a field of `record` in the element `index` of its region.
    pub(crate) fn field(
        &self,
        record: &str,
        index: usize,
        field_offset: usize,
    ) -> Option<(usize, String)> {
        let r = self.regions.iter().find(|r| r.0 == record)?;
        // the document lists the logical entries; the file holds the stored records (record order)
        let idx = if r.3.is_some() {
            stored_index(&r.5, index)
        } else {
            0
        };
        Some((r.2 + idx * r.4 + field_offset, r.1.clone()))
    }

    /// (offset, region key) of the start of the region of `record`.
    fn table(&self, record: &str) -> (usize, String) {
        self.regions
            .iter()
            .find(|r| r.0 == record)
            .map_or((0, String::new()), |r| (r.2, r.1.clone()))
    }
}

// ---------------------------------------------------------------------------------------------- paths

pub(crate) type Path = Vec<String>;

pub(crate) fn split(p: &str) -> Path {
    p.split('.').map(str::to_owned).collect()
}

pub(crate) fn get<'a>(v: &'a Value, p: &[String]) -> Option<&'a Value> {
    let mut cur = v;
    for s in p {
        cur = match cur {
            Value::Array(a) => a.get(s.parse::<usize>().ok()?)?,
            Value::Object(m) => m.get(s)?,
            _ => return None,
        };
    }
    Some(cur)
}

pub(crate) fn get_mut<'a>(v: &'a mut Value, p: &[String]) -> Option<&'a mut Value> {
    let mut cur = v;
    for s in p {
        cur = match cur {
            Value::Array(a) => a.get_mut(s.parse::<usize>().ok()?)?,
            Value::Object(m) => m.get_mut(s)?,
            _ => return None,
        };
    }
    Some(cur)
}

/// The concrete paths of a pattern: `*` stands for every element of a list.
pub(crate) fn expand(doc: &Value, pattern: &str) -> Vec<Path> {
    let mut out: Vec<Path> = vec![Vec::new()];
    for seg in pattern.split('.') {
        let mut next = Vec::new();
        for p in out {
            if seg == "*" {
                if let Some(Value::Array(a)) = get(doc, &p) {
                    for i in 0..a.len() {
                        let mut q = p.clone();
                        q.push(i.to_string());
                        next.push(q);
                    }
                }
            } else {
                let mut q = p;
                q.push(seg.to_owned());
                next.push(q);
            }
        }
        out = next;
    }
    out.retain(|p| get(doc, p).is_some());
    out
}

/// The indexes a concrete path took at the `*` of its pattern.
fn bindings(pattern: &str, concrete: &[String]) -> Vec<String> {
    pattern
        .split('.')
        .zip(concrete)
        .filter(|(p, _)| *p == "*")
        .map(|(_, c)| c.clone())
        .collect()
}

/// Replace the `*` of a pattern, one by one, with the bound indexes.
fn bind(pattern: &str, idx: &[String]) -> Path {
    let mut k = 0;
    pattern
        .split('.')
        .map(|s| {
            if s == "*" {
                k += 1;
                idx.get(k - 1).cloned().unwrap_or_else(|| "*".into())
            } else {
                s.to_owned()
            }
        })
        .collect()
}

fn set_at(doc: &mut Value, p: &[String], v: Value) {
    if let Some(slot) = get_mut(doc, p) {
        *slot = v;
    } else if let Some((last, parent)) = p.split_last() {
        if let Some(Value::Object(m)) = get_mut(doc, parent) {
            m.insert(last.clone(), v);
        }
    }
}

fn ints(v: &Value) -> Vec<i64> {
    v.as_array()
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

fn int_list(a: Vec<i64>) -> Value {
    Value::Array(a.into_iter().map(Value::from).collect())
}

/// The place of a member record: the depth of its list, the path of the list and the index in it.
type RecordPlace = (usize, Path, usize);

/// The member record that holds the value at the concrete path `p` of `r`, the
/// document key of the list with the bytes of one element.
fn member_record(
    spec: &Spec,
    loc: &Locator,
    r: &RefDef,
    p: &[String],
) -> Option<(RecordPlace, (String, usize))> {
    let l = member_lists_in_file(spec, loc)
        .into_iter()
        .find(|l| l.reference.key == r.key && l.target.is_some())?;
    let n = l.path.split('.').count();
    let list = p.get(..n)?.to_vec();
    let at = p.get(n)?.parse().ok()?;
    let each = (l.field.size / l.field.count.unwrap_or(1).max(1)).max(1);
    let doc_key = l.field.doc_key.clone().unwrap_or_default();
    Some(((n, list, at), (doc_key, each)))
}

// ---------------------------------------------------------------------------------------------- the engine

/// What happened to a key of a table.
enum Remap {
    Same,
    To(i64),
    Gone,
}

#[derive(Clone, Copy)]
enum Ev {
    Add { pos: i64 },
    Delete { key: i64 },
    Move { from: i64, to: i64 },
}

pub struct Engine<'a> {
    pub(crate) spec: &'a Spec,
    pub doc: Document,
    pub(crate) loc: &'a Locator,
    /// The capacity of the position and id lists of the file, by table key (none: not enforced).
    pub(crate) capacity: BTreeMap<String, usize>,
    pub notes: Vec<String>,
    pub findings: Vec<Finding>,
    /// The table of the last edit, for the error of a build that fails.
    pub last_table: String,
    /// The entry that the current edit added.
    added: Option<Path>,
    /// The values that the current edit set to a fallback of a reference with conditions.
    fallbacks: Vec<(&'a RefDef, Path, i64)>,
    /// A batch (R21.7): rules that look at the result are checked when the batch ends, not after each edit.
    batch: Option<Batch>,
    /// For each table whose entries moved (position and id identity): the entry of the document at the start that
    /// each entry of the result comes from (`None`: added). A table that no edit changed has no item.
    origins: BTreeMap<String, Vec<Option<usize>>>,
}

/// A change of the places of the entries of one list.
#[derive(Clone, Copy)]
pub(crate) enum Shift {
    Insert(usize),
    Remove(usize),
    Move { from: usize, to: usize },
}

/// The path after `shift` of the list at `list`; `None` when the path lies in a removed entry.
pub(crate) fn shifted(p: &[String], list: &[String], shift: Shift) -> Option<Path> {
    let n = list.len();
    if p.len() <= n || !p.starts_with(list) {
        return Some(p.to_vec());
    }
    let Ok(i) = p[n].parse::<usize>() else {
        return Some(p.to_vec());
    };
    let j = match shift {
        Shift::Insert(at) => i + usize::from(i >= at),
        Shift::Remove(at) => match i.cmp(&at) {
            Ordering::Equal => return None,
            Ordering::Greater => i - 1,
            Ordering::Less => i,
        },
        Shift::Move { from, to } => {
            if i == from {
                to
            } else if from < to && i > from && i <= to {
                i - 1
            } else if from > to && i >= to && i < from {
                i + 1
            } else {
                i
            }
        }
    };
    let mut q = p.to_vec();
    q[n] = j.to_string();
    Some(q)
}

/// What a batch collects: the tables it changed, the referrers of deleted entries (a delete is checked when the
/// batch ends) and the places that a set wrote.
#[derive(Default)]
struct Batch {
    tables: BTreeSet<String>,
    pending: Vec<(String, Path, usize, String)>,
    written: Vec<Path>,
    /// The entries that the batch added: their values are the caller's, in the numbering of the result.
    added: Vec<Path>,
}

fn invalid(table: &str, what: impl std::fmt::Display) -> Error {
    Error::Request(format!("table {table}: {what}"))
}

fn cmp_values(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64()?.partial_cmp(&y.as_f64()?),
        (Value::String(x), Value::String(y)) => Some(x.cmp(y)),
        (Value::Bool(x), Value::Bool(y)) => Some(x.cmp(y)),
        _ => None,
    }
}

impl<'a> Engine<'a> {
    pub fn new(spec: &'a Spec, doc: Document, loc: &'a Locator) -> Self {
        Engine {
            spec,
            doc,
            loc,
            capacity: BTreeMap::new(),
            notes: Vec::new(),
            findings: Vec::new(),
            last_table: String::new(),
            added: None,
            fallbacks: Vec::new(),
            batch: None,
            origins: BTreeMap::new(),
        }
    }

    /// The entry of the document at the start that each entry of the table now holds (`None`: an added entry).
    /// A table that no edit shifted is not in the map.
    pub(crate) fn origins(&self) -> &BTreeMap<String, Vec<Option<usize>>> {
        &self.origins
    }

    /// Start tracking the places of the entries of `t` (before its first shift).
    fn track(&mut self, t: &TableDef) {
        if !self.origins.contains_key(&t.key) {
            let len = self.entries(t).map_or(0, Vec::len);
            self.origins
                .insert(t.key.clone(), (0..len).map(Some).collect());
        }
    }

    /// The paths that a batch keeps follow the entries that shift.
    fn shift_paths(&mut self, t: &TableDef, shift: Shift) {
        let list = split(&t.path);
        let Some(b) = self.batch.as_mut() else { return };
        b.pending = std::mem::take(&mut b.pending)
            .into_iter()
            .filter_map(|(r, p, i, k)| shifted(&p, &list, shift).map(|p| (r, p, i, k)))
            .collect();
        for v in [&mut b.written, &mut b.added] {
            *v = std::mem::take(v)
                .into_iter()
                .filter_map(|p| shifted(&p, &list, shift))
                .collect();
        }
    }

    /// The document `before` with the entries of the tables that shifted at the places of the result: the entry of
    /// the result at a place is the entry of `before` that it comes from, and an added entry is null.
    pub(crate) fn aligned(&self, before: &Value) -> Value {
        let mut out = before.clone();
        for (key, origin) in &self.origins {
            let Some(t) = self.spec.table(key) else {
                continue;
            };
            let path = split(&t.path);
            let Some(old) = get(before, &path).and_then(Value::as_array) else {
                continue;
            };
            let list: Vec<Value> = origin
                .iter()
                .map(|o| o.and_then(|i| old.get(i).cloned()).unwrap_or(Value::Null))
                .collect();
            if let Some(slot) = get_mut(&mut out, &path) {
                *slot = Value::Array(list);
            }
        }
        out
    }

    fn table(&self, key: &str) -> Result<&'a TableDef> {
        self.spec
            .table(key)
            .ok_or_else(|| Error::Request(format!("table {key}: the spec has no such table")))
    }

    pub(crate) fn finding(
        &self,
        code: &str,
        rule: &str,
        at: (usize, String),
        message: String,
    ) -> Finding {
        let severity = self
            .spec
            .check_rules
            .iter()
            .find(|r| r.code == code)
            .map_or(Severity::Error, |r| {
                if r.severity == "warning" {
                    Severity::Warning
                } else {
                    Severity::Error
                }
            });
        Finding::new(code, severity, rule, Some(at.0), at.1, message)
    }

    pub(crate) fn entries(&self, t: &TableDef) -> Result<&Vec<Value>> {
        get(&self.doc, &split(&t.path))
            .and_then(Value::as_array)
            .ok_or_else(|| invalid(&t.key, "the document has no such list"))
    }

    pub(crate) fn live(&self, t: &TableDef) -> Vec<i64> {
        t.live
            .as_deref()
            .and_then(|p| get(&self.doc, &split(p)))
            .map(ints)
            .unwrap_or_default()
    }

    fn live_count(&self, t: &TableDef) -> usize {
        if t.identity == Identity::Slot {
            self.live(t).len()
        } else {
            self.entries(t).map_or(0, Vec::len)
        }
    }

    pub(crate) fn id_key(&self, t: &TableDef) -> Option<String> {
        t.id_field
            .as_deref()
            .and_then(|k| self.spec.field(k))
            .and_then(|f| f.doc_key.clone())
    }

    fn refs_to(&self, t: &TableDef) -> impl Iterator<Item = &'a RefDef> {
        let key = t.key.clone();
        let spec: &'a Spec = self.spec;
        spec.references.iter().filter(move |r| r.table == key)
    }

    // ------------------------------------------------------------------------------------------ remapping

    fn remap(t: &TableDef, r: &RefDef, ev: Ev, k: i64) -> Remap {
        match (t.identity, ev) {
            (Identity::Position, Ev::Add { pos }) => {
                if k >= pos {
                    Remap::To(k + 1)
                } else {
                    Remap::Same
                }
            }
            (Identity::Position, Ev::Delete { key }) => match k.cmp(&key) {
                Ordering::Equal => Remap::Gone,
                Ordering::Greater => Remap::To(k - 1),
                Ordering::Less => Remap::Same,
            },
            (_, Ev::Delete { key }) => {
                if k == key {
                    Remap::Gone
                } else {
                    Remap::Same
                }
            }
            (Identity::Position, Ev::Move { from, to }) if r.on_move == OnMove::Follow => {
                if k == from {
                    Remap::To(to)
                } else if from < to && k > from && k <= to {
                    Remap::To(k - 1)
                } else if from > to && k >= to && k < from {
                    Remap::To(k + 1)
                } else {
                    Remap::Same
                }
            }
            (Identity::Slot, Ev::Move { from, to }) if r.on_move == OnMove::Follow => {
                if k == from {
                    Remap::To(to)
                } else {
                    Remap::Same
                }
            }
            _ => Remap::Same,
        }
    }

    pub(crate) fn base(t: &TableDef, r: &RefDef) -> i64 {
        if t.identity == Identity::Id {
            0
        } else {
            r.base
        }
    }

    /// The fallback target of a delete, renumbered like any reference.
    fn fallback_value(t: &TableDef, r: &RefDef, key: i64, len_after: i64) -> i64 {
        let fb = r.fallback.unwrap_or(0);
        let base = Self::base(t, r);
        if t.identity != Identity::Position {
            return fb;
        }
        let k = fb - base;
        let k = match k.cmp(&key) {
            Ordering::Greater => k - 1,
            _ => k,
        };
        k.min(len_after - 1).max(0) + base
    }

    /// The referrers that name the entry `key` and whose reference refuses a delete.
    fn dangling(&self, t: &TableDef, key: i64) -> Vec<(&'a RefDef, Path)> {
        let mut out = Vec::new();
        for r in self.refs_to(t).filter(|r| r.on_delete == OnDelete::Refuse) {
            let base = Self::base(t, r);
            for p in expand(&self.doc, &r.path) {
                let Some(v) = get(&self.doc, &p) else {
                    continue;
                };
                if !tag::applies_at(self.spec, r, &self.doc, &p) {
                    continue;
                }
                let hit = |n: i64| !r.none.contains(&n) && !r.keep.contains(&n) && n - base == key;
                let named = match v {
                    Value::Array(a) => a.iter().filter_map(Value::as_i64).any(hit),
                    other => other.as_i64().is_some_and(hit),
                };
                if named {
                    out.push((r, p));
                }
            }
        }
        out
    }

    /// Apply an event to every referrer of the table.
    fn apply_event(&mut self, t: &TableDef, ev: Ev, len_after: i64) {
        let refs: Vec<&RefDef> = self.refs_to(t).collect();
        let spec: &'a Spec = self.spec;
        // member records that `drop` removes, by list and place: removed after every renumbering, so that the paths
        // stay valid meanwhile
        let mut dropped: BTreeMap<(usize, Path, usize), (String, usize)> = BTreeMap::new();
        let mut fallbacks = Vec::new();
        // the values of an entry that the batch added are the caller's, in the numbering of the result
        let own: Vec<Path> = match (ev, self.batch.as_ref()) {
            (Ev::Add { .. }, Some(b)) => b.added.clone(),
            _ => Vec::new(),
        };
        for r in refs {
            let Some(f) = spec.field(&r.field) else {
                continue;
            };
            let is_bitmap = f.ty == "bitmap";
            let each = f.count.map_or(1, |c| (f.size / c.max(1)).max(1));
            let base = Self::base(t, r);
            for p in expand(&self.doc, &r.path) {
                let Some(node) = get(&self.doc, &p).cloned() else {
                    continue;
                };
                if !tag::applies_at(spec, r, &self.doc, &p) || own.iter().any(|a| p.starts_with(a))
                {
                    continue;
                }
                let judged = r.on_delete == OnDelete::Fallback
                    && !r.eligible.is_empty()
                    && !self.in_dead_slot(&p);
                let step = |v: i64| -> Remap {
                    if r.none.contains(&v) || r.keep.contains(&v) {
                        return Remap::Same;
                    }
                    match Self::remap(t, r, ev, v - base) {
                        Remap::To(k) => Remap::To(k + base),
                        o => o,
                    }
                };
                let gone = |ev: Ev| -> Option<i64> {
                    // the new value of a value that names a deleted entry
                    let Ev::Delete { key } = ev else {
                        return None;
                    };
                    match r.on_delete {
                        OnDelete::Clear | OnDelete::Gap => r.none.first().copied(),
                        OnDelete::Fallback => Some(Self::fallback_value(t, r, key, len_after)),
                        _ => None,
                    }
                };
                match node {
                    Value::Array(a) => {
                        let mut out: Vec<i64> = Vec::new();
                        let mut removed = 0usize;
                        for v in a.iter().filter_map(Value::as_i64) {
                            match step(v) {
                                Remap::Same => out.push(v),
                                Remap::To(n) => out.push(n),
                                Remap::Gone => match gone(ev) {
                                    Some(n) => {
                                        if judged {
                                            fallbacks.push((r, p.clone(), n));
                                        }
                                        out.push(n);
                                    }
                                    None => removed += 1,
                                },
                            }
                        }
                        if is_bitmap {
                            out.sort_unstable();
                            out.dedup();
                        }
                        set_at(&mut self.doc, &p, int_list(out));
                        if removed > 0 {
                            self.grow_tail(
                                &p,
                                f.doc_key.as_deref().unwrap_or_default(),
                                removed * each,
                            );
                        }
                    }
                    Value::Number(n) => {
                        if let Some(v) = n.as_i64() {
                            let step = step(v);
                            if matches!(step, Remap::Gone)
                                && r.on_delete == OnDelete::Drop
                                && f.count.is_none()
                            {
                                if let Some((key, list)) = member_record(spec, self.loc, r, &p) {
                                    dropped.insert(key, list);
                                }
                                continue;
                            }
                            let new = match step {
                                Remap::Same => v,
                                Remap::To(n) => n,
                                Remap::Gone => {
                                    let new = gone(ev);
                                    if let Some(n) = new.filter(|_| judged) {
                                        fallbacks.push((r, p.clone(), n));
                                    }
                                    new.unwrap_or(v)
                                }
                            };
                            set_at(&mut self.doc, &p, Value::from(new));
                        }
                    }
                    _ => {}
                }
            }
        }
        self.fallbacks.extend(fallbacks);
        // the deepest lists first, and each list from its back
        for ((_, list, at), (doc_key, bytes)) in dropped.into_iter().rev() {
            if let Some(Value::Array(a)) = get_mut(&mut self.doc, &list) {
                if at < a.len() {
                    a.remove(at);
                    self.grow_tail(&list, &doc_key, bytes);
                }
            }
        }
    }

    /// A counted list got shorter: the freed elements are zero bytes in front of its stale tail.
    fn grow_tail(&mut self, list_path: &[String], doc_key: &str, bytes: usize) {
        let Some((_, parent)) = list_path.split_last() else {
            return;
        };
        let name = format!("{doc_key}_tail_hex");
        if let Some(Value::Object(m)) = get_mut(&mut self.doc, parent) {
            if let Some(Value::String(h)) = m.get_mut(&name) {
                let mut s = "00".repeat(bytes);
                s.push_str(h);
                *h = s;
            }
        }
    }

    // ------------------------------------------------------------------------------------------ the edits

    pub fn apply(&mut self, edit: &Edit) -> Result<()> {
        self.last_table = edit.table().to_owned();
        self.added = None;
        self.fallbacks.clear();
        // a stale stored derived value must not count as a change that this edit makes
        if self.has_eligible_rules() {
            self.recompute()?;
        }
        match edit {
            Edit::Add { table, at, entry } => self.add(table, *at, entry),
            Edit::Delete { table, index } => self.delete(table, *index),
            Edit::Move { table, from, to } => self.mv(table, *from, *to),
            Edit::Set { target, values } => self.set(target, values),
        }?;
        if self.findings.is_empty() && self.batch.is_none() {
            self.eligible_after_step()?;
        }
        Ok(())
    }

    /// Apply a batch of edits (R21.7): reference validity, eligibility, delete policies and the limits of a table
    /// (capacity, `min_live`) are checked against the result of the whole batch, not after each edit. The edits run
    /// in order. `before` is the document before the batch. A refusal leaves findings and the document half done.
    pub fn apply_batch(&mut self, edits: &[Edit], before: &Value) -> Result<()> {
        self.begin_batch();
        let run = (|| {
            for e in edits {
                self.apply(e)?;
                if !self.findings.is_empty() {
                    return Ok(());
                }
            }
            Ok(())
        })();
        self.end_batch(before, run)
    }

    /// Start a batch: the edits that follow are checked together by [`Engine::end_batch`].
    pub fn begin_batch(&mut self) {
        self.batch = Some(Batch::default());
    }

    /// End a batch. `run` is what the edits gave; with no error and no finding, the checks of the result run.
    pub fn end_batch(&mut self, before: &Value, run: Result<()>) -> Result<()> {
        let run = match run {
            Ok(()) if self.findings.is_empty() => self.batch_checks(before),
            other => other,
        };
        self.batch = None;
        run
    }

    fn batch_checks(&mut self, before: &Value) -> Result<()> {
        let batch = self.batch.take().unwrap_or_default();
        let spec: &'a Spec = self.spec;
        // the limits of every table that changed
        for tkey in &batch.tables {
            let t = self.table(tkey)?;
            if let Some(min) = t.min_live {
                if self.live_count(t) < min {
                    let f = self.finding(
                        codes::MIN_LIVE,
                        tkey,
                        self.loc.table(&t.record),
                        format!("table {tkey} must keep {min} live entries"),
                    );
                    self.findings.push(f);
                }
            }
            if let (Some(&cap), Ok(a)) = (self.capacity.get(&t.key), self.entries(t)) {
                if a.len() > cap {
                    let f = self.finding(
                        codes::TABLE_FULL,
                        tkey,
                        self.loc.table(&t.record),
                        format!("table {tkey} holds at most {cap} entries"),
                    );
                    self.findings.push(f);
                }
            }
        }
        // a referrer of a deleted entry that the batch left alone
        for (rkey, path, index, tkey) in &batch.pending {
            let written = batch
                .written
                .iter()
                .any(|w| w.starts_with(path) || path.starts_with(w));
            if written {
                continue;
            }
            if let Some(r) = spec.references.iter().find(|r| &r.key == rkey) {
                let f = self.field_finding(codes::DANGLING_REFERENCE, r, path, tkey, *index);
                self.findings.push(f);
            }
        }
        // a reference that the batch changed names an entry of the result
        for r in &spec.references {
            let Some(t) = spec.table(&r.table) else {
                continue;
            };
            let base = Self::base(t, r);
            for p in expand(&self.doc, &r.path) {
                let Some(v) = get(&self.doc, &p) else {
                    continue;
                };
                // a value that the engine renumbered is valid by construction; a value that a set wrote, or that lies
                // in an added entry, is the caller's and is checked
                let written = batch
                    .written
                    .iter()
                    .chain(&batch.added)
                    .any(|w| w.starts_with(&p) || p.starts_with(w));
                if !written || !tag::applies_at(spec, r, &self.doc, &p) {
                    continue;
                }
                let named: Vec<i64> = match v {
                    Value::Array(a) => a.iter().filter_map(Value::as_i64).collect(),
                    other => other.as_i64().into_iter().collect(),
                };
                for n in named {
                    if r.none.contains(&n) || r.keep.contains(&n) {
                        continue;
                    }
                    if !self.names_entry(t, n - base) {
                        let f = self.field_finding(
                            codes::DANGLING_REFERENCE,
                            r,
                            &p,
                            &t.key,
                            (n - base).max(0) as usize,
                        );
                        if !self.findings.contains(&f) {
                            self.findings.push(f);
                        }
                    }
                }
            }
        }
        if self.findings.is_empty() {
            // the entries of the result are judged against the same entries of the document before
            let aligned = self.aligned(before);
            self.eligible_rules(&aligned);
        }
        Ok(())
    }

    /// A counted list got another length: the tail of its field takes the bytes (a shorter list leaves zero bytes in
    /// front of the stale tail, a longer one takes bytes of it).
    fn fit_tail(&mut self, list_path: &[String], old: usize, new: usize) {
        let Some(name) = list_path.last() else { return };
        let Some(f) = self
            .spec
            .fields
            .iter()
            .find(|f| f.doc_key.as_deref() == Some(name.as_str()) && f.count.is_some())
        else {
            return;
        };
        let each = (f.size / f.count.unwrap_or(1).max(1)).max(1);
        if new < old {
            self.grow_tail(list_path, name, (old - new) * each);
        } else {
            let tail = format!("{name}_tail_hex");
            if let Some((_, parent)) = list_path.split_last() {
                if let Some(Value::Object(m)) = get_mut(&mut self.doc, parent) {
                    if let Some(Value::String(h)) = m.get_mut(&tail) {
                        let cut = ((new - old) * each * 2).min(h.len());
                        h.drain(..cut);
                    }
                }
            }
        }
    }

    /// Whether the entry with the key `key` (position, slot or id) exists in the table.
    fn names_entry(&self, t: &TableDef, key: i64) -> bool {
        match t.identity {
            Identity::Slot => self.live(t).contains(&key),
            Identity::Position => self
                .entries(t)
                .is_ok_and(|a| key >= 0 && (key as usize) < a.len()),
            Identity::Id => {
                let idk = self.id_key(t).unwrap_or_default();
                self.entries(t).is_ok_and(|a| {
                    a.iter()
                        .any(|e| e.get(&idk).and_then(Value::as_i64) == Some(key))
                })
            }
        }
    }

    /// Set fields in place. A value is checked as `channels_set` and `settings_set` check it (choices and range of its
    /// field); the entry's other bits stay as they are.
    fn set(&mut self, target: &SetTarget, values: &Map<String, Value>) -> Result<()> {
        let spec: &'a Spec = self.spec;
        let (path, record, table) = match target {
            SetTarget::Entry { table, index } => {
                let t = self.table(table)?;
                let len = self.entries(t)?.len();
                // a table with id identity names the entry by its id
                let at = if t.identity == Identity::Id {
                    let idk = self.id_key(t).unwrap_or_default();
                    self.entries(t)?
                        .iter()
                        .position(|e| e.get(&idk).and_then(Value::as_i64) == Some(*index as i64))
                        .ok_or_else(|| invalid(table, format!("no entry has the id {index}")))?
                } else {
                    *index
                };
                if at >= len {
                    return Err(invalid(
                        table,
                        format!("index {index} is out of range (0..{len})"),
                    ));
                }
                if t.identity == Identity::Slot && !self.live(t).contains(&(at as i64)) {
                    return Err(invalid(table, format!("slot {index} is not in use")));
                }
                let mut p = split(&t.path);
                p.push(at.to_string());
                (p, Some(t.record.as_str()), Some(t.key.clone()))
            }
            SetTarget::Record { path, record } => (split(path), record.as_deref(), None),
        };
        if let Some(tk) = &table {
            if let Some(b) = self.batch.as_mut() {
                b.tables.insert(tk.clone());
            }
        }
        for (k, v) in values {
            if let Some(rec) = record {
                if let Some(f) = spec
                    .fields_of(rec)
                    .find(|f| f.doc_key.as_deref() == Some(k.as_str()))
                {
                    crate::edit_api::check_value(spec, f, k, v)?;
                }
            }
            let mut at = path.clone();
            at.extend(split(k));
            match get_mut(&mut self.doc, &at) {
                Some(slot) => {
                    let old_len = slot.as_array().map(Vec::len);
                    *slot = v.clone();
                    if let (Some(o), Some(n)) = (old_len, v.as_array().map(Vec::len)) {
                        if o != n {
                            self.fit_tail(&at, o, n);
                        }
                    }
                }
                None => {
                    return Err(Error::Request(format!(
                        "set: the document has no place {}",
                        at.join(".")
                    )))
                }
            }
            if let Some(b) = self.batch.as_mut() {
                b.written.push(at);
            }
        }
        Ok(())
    }

    pub(crate) fn has_eligible_rules(&self) -> bool {
        self.spec.references.iter().any(|r| !r.eligible.is_empty())
    }

    /// The `eligible` rules after one add, delete or move. The document holds the renumbered references and, not yet,
    /// the derived values of this edit: what was eligible before it is judged on it.
    fn eligible_after_step(&mut self) -> Result<()> {
        if !self.has_eligible_rules() {
            return Ok(());
        }
        let spec: &'a Spec = self.spec;
        let after = self.recomputed()?;
        let mut found = eligible::broken(spec, &self.doc, &after);
        // every value of a new entry is newly named
        if let Some(added) = &self.added {
            found.extend(eligible::in_entry(spec, &after, added));
        }
        for (r, p, value) in &self.fallbacks {
            if eligible::judge(spec, &after, r, *value) == Some(false) {
                found.push(eligible::Broken {
                    r,
                    at: p.clone(),
                    path: p.clone(),
                });
            }
        }
        self.ineligible_findings(found);
        Ok(())
    }

    /// The document with its derived values, this one unchanged.
    pub(crate) fn recomputed(&self) -> Result<Value> {
        let mut probe = Engine::new(self.spec, self.doc.clone(), self.loc);
        probe.recompute()?;
        Ok(probe.doc)
    }

    /// The `eligible` rules of a set: `before` is the document before the call, with entries at the same places.
    pub(crate) fn eligible_rules(&mut self, before: &Value) {
        let found = eligible::broken(self.spec, before, &self.doc);
        self.ineligible_findings(found);
    }

    fn ineligible_findings(&mut self, found: Vec<eligible::Broken>) {
        for b in found {
            let at = self.reference_at(b.r, &b.at);
            let path = b.path.join(".");
            let mut f = self.finding(
                codes::INELIGIBLE_TARGET,
                &b.r.key,
                at,
                format!(
                    "{path} names an entry that is not eligible in list {}",
                    b.r.table
                ),
            );
            f.path = Some(path);
            if !self.findings.contains(&f) {
                self.findings.push(f);
            }
        }
    }

    fn reindex(&mut self, t: &TableDef) {
        if let Some(Value::Array(a)) = get_mut(&mut self.doc, &split(&t.path)) {
            for (i, e) in a.iter_mut().enumerate() {
                if let Value::Object(m) = e {
                    if m.contains_key("index") {
                        m.insert("index".into(), i.into());
                    }
                }
            }
        }
    }

    pub(crate) fn sorted_position(&self, t: &TableDef, entry: &Value) -> Result<usize> {
        let s = t.sort.as_ref().expect("sorted");
        let new = entry
            .get(&s.key)
            .ok_or_else(|| invalid(&t.key, format!("the entry has no sort key {}", s.key)))?;
        let desc = s.direction == "desc";
        for (i, e) in self.entries(t)?.iter().enumerate() {
            let Some(cur) = e.get(&s.key) else { continue };
            let o = cmp_values(cur, new)
                .ok_or_else(|| invalid(&t.key, "the sort keys cannot be compared"))?;
            if (!desc && o == Ordering::Greater) || (desc && o == Ordering::Less) {
                return Ok(i);
            }
        }
        Ok(self.entries(t)?.len())
    }

    pub(crate) fn next_id(&self, t: &TableDef) -> i64 {
        let used: Vec<i64> = match (self.id_key(t), self.entries(t)) {
            (Some(k), Ok(a)) => a.iter().filter_map(|e| e.get(&k)?.as_i64()).collect(),
            _ => Vec::new(),
        };
        let mut n = self
            .refs_to(t)
            .flat_map(|r| r.none.iter().copied())
            .max()
            .map_or(0, |m| m + 1);
        while used.contains(&n) {
            n += 1;
        }
        n
    }

    fn add(&mut self, tkey: &str, at: Option<usize>, entry: &Value) -> Result<()> {
        let t = self.table(tkey)?;
        let mut entry = entry.clone();
        if !entry.is_object() {
            return Err(invalid(tkey, "the entry is not an object"));
        }
        if let Some(b) = self.batch.as_mut() {
            b.tables.insert(t.key.clone());
        }
        let len = self.entries(t)?.len();
        let has_index = entry.get("index").is_some()
            || self
                .entries(t)?
                .first()
                .is_some_and(|e| e.get("index").is_some());
        if t.identity == Identity::Slot {
            let live = self.live(t);
            let slot = match at {
                Some(a) if a >= len => {
                    return Err(invalid(
                        tkey,
                        format!("slot {a} is out of range (0..{len})"),
                    ))
                }
                Some(a) if live.contains(&(a as i64)) => {
                    return Err(invalid(tkey, format!("slot {a} is in use")))
                }
                Some(a) => a,
                None => match (0..len).find(|i| !live.contains(&(*i as i64))) {
                    Some(i) => i,
                    None => {
                        let f = self.finding(
                            codes::TABLE_FULL,
                            tkey,
                            self.loc.table(&t.record),
                            format!("table {tkey} has no free slot"),
                        );
                        self.findings.push(f);
                        return Ok(());
                    }
                },
            };
            if has_index {
                entry["index"] = slot.into();
            }
            let live_path = split(t.live.as_deref().unwrap_or_default());
            if let Some(Value::Array(a)) = get_mut(&mut self.doc, &split(&t.path)) {
                a[slot] = entry;
            }
            let mut l = live;
            l.push(slot as i64);
            l.sort_unstable();
            set_at(&mut self.doc, &live_path, int_list(l));
            self.note_added(t, slot);
            self.new_entry_rules(t, slot);
            return Ok(());
        }
        if let Some(idk) = self.id_key(t).filter(|_| t.identity == Identity::Id) {
            match entry.get(&idk).and_then(Value::as_i64) {
                Some(id) => {
                    let dup = self
                        .entries(t)?
                        .iter()
                        .any(|e| e.get(&idk).and_then(Value::as_i64) == Some(id));
                    if dup {
                        return Err(invalid(tkey, format!("the id {id} is already in use")));
                    }
                }
                None => {
                    entry[&idk] = self.next_id(t).into();
                }
            }
        }
        let pos = if t.sort.is_some() {
            self.sorted_position(t, &entry)?
        } else {
            match at {
                Some(a) if a > len => {
                    return Err(invalid(
                        tkey,
                        format!("position {a} is out of range (0..={len})"),
                    ))
                }
                Some(a) => a,
                None => len,
            }
        };
        // after the checks of the request, so that an invalid place stays an error
        if let Some(&cap) = self
            .capacity
            .get(&t.key)
            .filter(|&&cap| len >= cap && self.batch.is_none())
        {
            let f = self.finding(
                codes::TABLE_FULL,
                tkey,
                self.loc.table(&t.record),
                format!("table {tkey} holds at most {cap} entries"),
            );
            self.findings.push(f);
            return Ok(());
        }
        if has_index {
            entry["index"] = pos.into();
        }
        self.track(t);
        if let Some(Value::Array(a)) = get_mut(&mut self.doc, &split(&t.path)) {
            a.insert(pos, entry);
        }
        if let Some(o) = self.origins.get_mut(&t.key) {
            o.insert(pos.min(o.len()), None);
        }
        self.shift_paths(t, Shift::Insert(pos));
        self.note_added(t, pos);
        self.reindex(t);
        self.apply_event(t, Ev::Add { pos: pos as i64 }, (len + 1) as i64);
        self.new_entry_rules(t, pos);
        Ok(())
    }

    /// An entry of the batch's own: its values are checked when the batch ends.
    fn note_added(&mut self, t: &TableDef, at: usize) {
        let mut path = split(&t.path);
        path.push(at.to_string());
        if let Some(b) = self.batch.as_mut() {
            b.added.push(path);
        }
    }

    fn new_entry_rules(&mut self, t: &TableDef, at: usize) {
        let mut path = split(&t.path);
        path.push(at.to_string());
        self.added = Some(path.clone());
        self.member_rules(&Change::New(path));
    }

    fn delete(&mut self, tkey: &str, index: usize) -> Result<()> {
        let t = self.table(tkey)?;
        let len = self.entries(t)?.len();
        if index >= len {
            return Err(invalid(
                tkey,
                format!("index {index} is out of range (0..{len})"),
            ));
        }
        if t.identity == Identity::Slot && !self.live(t).contains(&(index as i64)) {
            return Err(invalid(tkey, format!("slot {index} is not in use")));
        }
        // the key that references name
        let key = if t.identity == Identity::Id {
            let idk = self.id_key(t).unwrap_or_default();
            self.entries(t)?[index]
                .get(&idk)
                .and_then(Value::as_i64)
                .ok_or_else(|| invalid(tkey, format!("the entry at {index} has no id")))?
        } else {
            index as i64
        };
        if let Some(b) = self.batch.as_mut() {
            b.tables.insert(t.key.clone());
        }
        if let Some(min) = t.min_live.filter(|_| self.batch.is_none()) {
            if self.live_count(t) - 1 < min {
                let f = self.finding(
                    codes::MIN_LIVE,
                    tkey,
                    self.loc.table(&t.record),
                    format!("table {tkey} must keep {min} live entries"),
                );
                self.findings.push(f);
                return Ok(());
            }
        }
        let dangling = self.dangling(t, key);
        if !dangling.is_empty() {
            for (r, p) in dangling {
                if let Some(b) = self.batch.as_mut() {
                    // checked when the batch ends: the batch may point the referrer elsewhere
                    b.pending.push((r.key.clone(), p, index, tkey.to_owned()));
                    continue;
                }
                let f = self.field_finding(codes::DANGLING_REFERENCE, r, &p, tkey, index);
                self.findings.push(f);
            }
            if self.batch.is_none() {
                return Ok(());
            }
        }
        if t.identity == Identity::Slot {
            let live: Vec<i64> = self
                .live(t)
                .into_iter()
                .filter(|&s| s != index as i64)
                .collect();
            set_at(
                &mut self.doc,
                &split(t.live.as_deref().unwrap_or_default()),
                int_list(live),
            );
        } else {
            self.track(t);
            if let Some(Value::Array(a)) = get_mut(&mut self.doc, &split(&t.path)) {
                a.remove(index);
            }
            if let Some(o) = self.origins.get_mut(&t.key) {
                if index < o.len() {
                    o.remove(index);
                }
            }
            self.shift_paths(t, Shift::Remove(index));
        }
        self.reindex(t);
        let after = if t.identity == Identity::Slot {
            len
        } else {
            len - 1
        };
        let before = self.doc.clone();
        self.apply_event(t, Ev::Delete { key }, after as i64);
        self.member_rules(&Change::Since {
            before: &before,
            deleted: Some((t, key)),
        });
        Ok(())
    }

    /// The offset and region of the value of `r` at the concrete path `p`.
    fn reference_at(&self, r: &RefDef, p: &[String]) -> (usize, String) {
        let f = self.spec.field(&r.field);
        let rec = f.map(|f| f.record.as_str()).unwrap_or_default();
        let el = p.iter().find_map(|s| s.parse::<usize>().ok()).unwrap_or(0);
        // a value of a member record lies where its member list is
        let list = member_lists_in_file(self.spec, self.loc)
            .into_iter()
            .find(|l| l.reference.key == r.key && l.target.is_some());
        match list {
            Some(l) => self.loc.field(l.place.0, el, l.place.1),
            None => self.loc.field(rec, el, f.map_or(0, |f| f.offset)),
        }
        .unwrap_or((0, String::new()))
    }

    fn field_finding(
        &self,
        code: &str,
        r: &RefDef,
        p: &[String],
        tkey: &str,
        index: usize,
    ) -> Finding {
        let at = self.reference_at(r, p);
        let mut fi = self.finding(
            code,
            &r.key,
            at,
            format!("{} names entry {index} of table {tkey}", p.join(".")),
        );
        fi.path = Some(p.join("."));
        fi
    }

    fn mv(&mut self, tkey: &str, from: usize, to: usize) -> Result<()> {
        let t = self.table(tkey)?;
        if t.sort.is_some() {
            return Err(invalid(
                tkey,
                "a sorted table cannot be reordered by a move",
            ));
        }
        let len = self.entries(t)?.len();
        if from >= len || to >= len {
            return Err(invalid(
                tkey,
                format!("move {from} to {to} is out of range (0..{len})"),
            ));
        }
        if t.identity == Identity::Slot {
            let live = self.live(t);
            if !live.contains(&(from as i64)) {
                return Err(invalid(tkey, format!("slot {from} is not in use")));
            }
            if live.contains(&(to as i64)) {
                return Err(invalid(tkey, format!("slot {to} is in use")));
            }
            let mut moved = self.entries(t)?[from].clone();
            if moved.get("index").is_some() {
                moved["index"] = to.into();
            }
            if let Some(Value::Array(a)) = get_mut(&mut self.doc, &split(&t.path)) {
                a[to] = moved;
            }
            let mut l: Vec<i64> = live.into_iter().filter(|&s| s != from as i64).collect();
            l.push(to as i64);
            l.sort_unstable();
            set_at(
                &mut self.doc,
                &split(t.live.as_deref().unwrap_or_default()),
                int_list(l),
            );
        } else {
            self.track(t);
            if let Some(Value::Array(a)) = get_mut(&mut self.doc, &split(&t.path)) {
                let e = a.remove(from);
                a.insert(to, e);
            }
            if let Some(o) = self.origins.get_mut(&t.key) {
                let e = o.remove(from);
                o.insert(to, e);
            }
            self.shift_paths(t, Shift::Move { from, to });
            self.reindex(t);
        }
        self.apply_event(
            t,
            Ev::Move {
                from: from as i64,
                to: to as i64,
            },
            len as i64,
        );
        Ok(())
    }

    // ------------------------------------------------------------------------------------------ derived values

    /// Recompute every derived value, in dictionary order.
    pub fn recompute(&mut self) -> Result<()> {
        for d in &self.spec.derived {
            match d.kind {
                DerivedKind::ClassBitmap => self.class_bitmap(d),
                _ => {
                    let target = d.target.as_deref().unwrap_or_default();
                    let paths = if target.contains('*') {
                        // the targets may not exist yet: enumerate the list before the first `*`
                        let head = target.split(".*").next().unwrap_or_default();
                        let n = get(&self.doc, &split(head))
                            .and_then(Value::as_array)
                            .map_or(0, Vec::len);
                        (0..n).map(|i| bind(target, &[i.to_string()])).collect()
                    } else {
                        vec![split(target)]
                    };
                    for p in paths {
                        let idx: Vec<String> = bindings(target, &p);
                        if let Some(v) = self.derive_one(d, &idx) {
                            set_at(&mut self.doc, &p, v);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn value_at(&self, pat: &Option<String>, idx: &[String]) -> Option<&Value> {
        get(&self.doc, &bind(pat.as_deref()?, idx))
    }

    fn derive_one(&self, d: &DerivedDef, idx: &[String]) -> Option<Value> {
        let at = |pat: &Option<String>| -> Option<&Value> { self.value_at(pat, idx) };
        match d.kind {
            DerivedKind::Count => match &d.of_table {
                Some(t) => Some(self.live_count(self.spec.table(t)?).into()),
                None => Some(at(&d.of)?.as_array()?.len().into()),
            },
            DerivedKind::Copy => at(&d.from).cloned(),
            DerivedKind::MemberAt => {
                let list = at(&d.list)?.as_array()?;
                let v = list.get(d.at?).cloned();
                Some(v.unwrap_or_else(|| Value::from(d.none.unwrap_or(0))))
            }
            DerivedKind::Compare => {
                let l = at(&d.left)?;
                let r = match (&d.right, &d.constant) {
                    (Some(_), _) => at(&d.right)?,
                    (None, Some(c)) => c,
                    _ => return None,
                };
                Some(((l == r) == (d.op.as_deref() == Some("eq"))).into())
            }
            DerivedKind::Referenced => {
                let r = self.spec.reference(d.reference.as_deref()?)?;
                let t = self.spec.table(&r.table)?;
                let i: usize = idx.first()?.parse().ok()?;
                let entries = self.entries(t).ok()?;
                if t.identity == Identity::Slot && !self.live(t).contains(&(i as i64)) {
                    return Some(false.into());
                }
                let key = match t.identity {
                    Identity::Id => entries.get(i)?.get(self.id_key(t)?)?.as_i64()?,
                    _ => i as i64 + r.base,
                };
                let named = expand(&self.doc, &r.path)
                    .iter()
                    .filter(|p| tag::applies_at(self.spec, r, &self.doc, p))
                    .any(|p| match get(&self.doc, p) {
                        Some(Value::Array(a)) => ints(&Value::Array(a.clone())).contains(&key),
                        Some(v) => v.as_i64() == Some(key),
                        None => false,
                    });
                Some(named.into())
            }
            DerivedKind::ClassBitmap => None,
        }
    }

    fn class_bitmap(&mut self, d: &DerivedDef) {
        let Some(pattern) = d.value.as_deref() else {
            return;
        };
        let mut sets: Vec<Vec<i64>> = vec![Vec::new(); d.classes.len()];
        let mut any = Vec::new();
        for (i, p) in expand(&self.doc, pattern).iter().enumerate() {
            let Some(v) = get(&self.doc, p).and_then(Value::as_i64) else {
                continue;
            };
            if let Some(c) = d.classes.iter().position(|c| c.min <= v && v <= c.max) {
                sets[c].push(i as i64);
                any.push(i as i64);
            }
        }
        for (c, set) in d.classes.iter().zip(sets) {
            set_at(&mut self.doc, &split(&c.path), int_list(set));
        }
        if let Some(a) = &d.any {
            set_at(&mut self.doc, &split(&a.path), int_list(any));
        }
    }
}

/// A note for a document that holds derived values the dictionary names (used by the result of an edit).
pub(crate) fn note_derived(spec: &Spec) -> Option<String> {
    (!spec.derived.is_empty()).then(|| {
        format!(
            "derived values recomputed: {}",
            spec.derived
                .iter()
                .map(|d| d.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )
    })
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
