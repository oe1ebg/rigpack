//! A configuration applied over a base image (ADR 0053, SPEC R5.10, R5.11, R21.7, R21.8).
//!
//! [`Kit::apply`] walks a plain document over a parsed base file. It changes the base only through the edit core: the
//! edits `add`, `delete` and `set`, run as one batch that is checked against its result. It never moves an entry, and
//! it does not use the template merge. The deletes and adds of the batch run first; the values of the configuration
//! are then compared with the document that they left, so that the references of the configuration count in the
//! numbering of the result. A secret goes to an entry only when it is certain which entry of the base it came from
//! (ADR 0053). This module also holds the one filter of the
//! configuration form of the plain export ([`configuration_form`]) and the test for a short slot table
//! ([`short_slot_table`]).
//!
//! Notes follow ADR 0050: a code and a path, never a value of the file. No note, error or finding names a secret.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use rigpack_spec::{Error, Identity, Region, Result, Spec, TableDef};

use crate::check::Finding;
use crate::document::{Document, ImportOptions, Parsed};
use crate::dump::resolve_all;
use crate::edit::{get, split, Edit, Engine, SetTarget};
use crate::mask;
use crate::notes::Note;
use crate::options::PackOptions;
use crate::pack::Kit;
use crate::secrets::{self, Secrets, SecretsSource};

/// The note codes of apply.
pub mod code {
    /// A key that apply ignores: a lossless-only key, the source section, a tail key, a liveness list.
    pub const IGNORED: &str = "ignored";
    /// A derived field whose value differs from the result: apply does not set it.
    pub const DERIVED: &str = "derived-not-set";
    /// The firmware of the configuration differs from the base.
    pub const FIRMWARE: &str = "firmware-differs";
    /// A secret in clear was set.
    pub const SECRET_SET: &str = "secret-set";
    /// An entry kept the secret of its place although its values changed: the user checks it.
    pub const SECRET_KEPT: &str = "secret-kept";
    /// A value that apply sets would fire a declared effect on a target that the configuration does not name, and
    /// the effect would change the target. Apply does not run the effect: the target keeps the value of the base.
    pub const EFFECT_NOT_RUN: &str = "effect-not-run";
}

/// What [`Kit::apply`] gives.
#[derive(Clone)]
pub enum ApplyOutcome {
    /// The built bytes and the notes.
    Applied { bytes: Vec<u8>, notes: Vec<Note> },
    /// The batch is refused: findings, no bytes.
    Refused(Vec<Finding>),
}

impl std::fmt::Debug for ApplyOutcome {
    /// The size of the built file, never its bytes: they hold the secrets of the file.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApplyOutcome::Applied { bytes, notes } => f
                .debug_struct("Applied")
                .field("bytes", &format_args!("{} bytes", bytes.len()))
                .field("notes", notes)
                .finish(),
            ApplyOutcome::Refused(findings) => f.debug_tuple("Refused").field(findings).finish(),
        }
    }
}

/// Options of [`Kit::apply`].
#[derive(Debug, Clone, Default)]
pub struct ApplyOptions {
    /// Options of the pack that owns the base (ADR 0047).
    pub options: PackOptions,
}

fn refuse(msg: impl Into<String>) -> Error {
    Error::Document(msg.into())
}

// ------------------------------------------------------------------------------------------------ plain export

fn drop_tails(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|k, _| !k.ends_with("_tail_hex"));
            m.values_mut().for_each(drop_tails);
        }
        Value::Array(a) => a.iter_mut().for_each(drop_tails),
        _ => {}
    }
}

fn int_list(v: Option<&Value>) -> Vec<i64> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

/// The configuration form of a plain export (R5.3): no tail keys, no `source.file`, and a table with slot identity
/// lists only its live entries, each with its `index`, without its liveness list. The full plain form that
/// `Parsed::export` gives is what the kit reads internally.
pub(crate) fn configuration_form(spec: &Spec, doc: &mut Value) {
    drop_tails(doc);
    if let Some(Value::Object(s)) = doc.get_mut("source") {
        s.remove("file");
    }
    for t in spec.tables.iter().filter(|t| t.identity == Identity::Slot) {
        let Some(live_path) = t.live.as_deref() else {
            continue;
        };
        let live = int_list(get(doc, &split(live_path)));
        if let Some(Value::Array(a)) = crate::edit::get_mut(doc, &split(&t.path)) {
            let kept: Vec<Value> = a
                .iter()
                .enumerate()
                .filter(|(i, _)| live.contains(&(*i as i64)))
                .map(|(i, e)| {
                    let mut e = e.clone();
                    if let Value::Object(m) = &mut e {
                        m.insert("index".into(), i.into());
                    }
                    e
                })
                .collect();
            *a = kept;
        }
        // the liveness list is a key of its section: take it out of the section
        if let Some((last, parent)) = split(live_path).split_last() {
            if let Some(Value::Object(m)) = crate::edit::get_mut(doc, parent) {
                m.remove(last);
            }
        }
    }
}

/// The key of a table with slot identity that the document lists short, and whether an entry of it carries the
/// identity key `index` (or lists nothing). A table is short when it lists fewer entries than its record has slots.
pub(crate) fn short_slot_table(spec: &Spec, doc: &Value) -> Option<(String, bool)> {
    for t in spec.tables.iter().filter(|t| t.identity == Identity::Slot) {
        let Some(Value::Array(list)) = get(doc, &split(&t.path)) else {
            continue;
        };
        let slots = spec
            .regions
            .iter()
            .filter(|r| r.record.as_deref() == Some(t.record.as_str()))
            .filter_map(|r| r.count)
            .max();
        if slots.is_some_and(|n| list.len() < n) {
            // an empty list has no entry that the position could match: a merge would only empty the table
            let keyed = list.is_empty() || list.iter().any(|e| e.get("index").is_some());
            return Some((t.key.clone(), keyed));
        }
    }
    None
}

/// The refusal of a short slot table (R5.11).
pub(crate) fn short_table_error(table: &str) -> Error {
    refuse(format!(
        "table {table}: the document lists fewer entries than the table has slots; build it with apply over a base image"
    ))
}

// ------------------------------------------------------------------------------------------------ the rules

/// A table of the configuration, planned.
struct TablePlan<'a> {
    t: &'a TableDef,
    entries: Vec<Map<String, Value>>,
    ids: Vec<i64>,
    id_key: Option<String>,
    shape: BTreeSet<String>,
}

/// A set of keys that a condition may lock, judged on the result.
struct Lock {
    /// The entry (table, identity, place in the configuration) or the path of the record.
    entry: Option<(String, i64, usize)>,
    path: Vec<String>,
    record: String,
    keys: Vec<String>,
}

struct Ctx<'a> {
    spec: &'a Spec,
    /// The document of the base.
    before: &'a Value,
    /// The document after the deletes and adds of the batch: what the values of the configuration are compared with.
    base: Value,
    /// The secrets of the base.
    secrets: Secrets,
    /// The places that the entries of the tables took (see [`Engine::origins`]).
    origins: BTreeMap<String, Vec<Option<usize>>>,
    /// The kinds of the regions of each record that the file holds.
    kinds: BTreeMap<String, BTreeSet<String>>,
    /// The keys of the fields that a region names in `links`.
    links: BTreeSet<String>,
    notes: Vec<Note>,
    adds: Vec<Edit>,
    deletes: Vec<Edit>,
    entry_sets: Vec<Edit>,
    record_sets: BTreeMap<String, Map<String, Value>>,
    /// The record of each section that a value is set in, and the keys that the configuration names there.
    record_of: BTreeMap<String, String>,
    named: BTreeMap<String, BTreeSet<String>>,
    /// The sets of table entries: where, the record, the values set, the keys named, the entry of the base.
    entry_effects: Vec<EntrySet>,
    /// The derived values that the configuration holds: where in the result, and the value.
    derived: Vec<(Vec<String>, Value)>,
    locks: Vec<Lock>,
}

struct EntrySet {
    path: String,
    record: String,
    set: Map<String, Value>,
    named: Map<String, Value>,
    current: Map<String, Value>,
}

fn matches(pattern: &str, path: &[String]) -> bool {
    let segs: Vec<&str> = pattern.split('.').collect();
    segs.len() == path.len() && segs.iter().zip(path).all(|(s, p)| *s == "*" || s == p)
}

fn leaf_name(path: &[String]) -> &str {
    path.last().map_or("", String::as_str)
}

fn dotted(path: &[String]) -> String {
    path.join(".")
}

/// A key that only a lossless document holds: a tail, or the bytes that no field decodes.
fn is_tail(k: &str) -> bool {
    k.ends_with("_tail_hex") || k.ends_with("unknown_hex")
}

/// A value of another form than the marker that names `redacted`: apply takes no such form.
fn is_odd_marker(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|m| m.contains_key("redacted") && !secrets::is_marker(v))
}

/// Whether `a` and `b` are equal when the keys of `skip` are left out and a marker equals any value.
fn eq_masked(a: &Value, b: &Value, skip: &BTreeSet<String>) -> bool {
    if secrets::is_marker(a) || secrets::is_marker(b) {
        return true;
    }
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            let keys: BTreeSet<&String> = x.keys().chain(y.keys()).collect();
            keys.into_iter()
                .filter(|k| !skip.contains(*k))
                .all(|k| match (x.get(k), y.get(k)) {
                    (Some(p), Some(q)) => eq_masked(p, q, skip),
                    (None, None) => true,
                    // a key that only one side holds: a marker or a missing secret stays open
                    (Some(p), None) | (None, Some(p)) => secrets::is_marker(p),
                })
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq_masked(p, q, skip))
        }
        _ => a == b,
    }
}

/// Whether the value `cfg` of the configuration equals the value `base` of the base: a marker of the configuration
/// matches only a marker of the base. A clear value never matches a marker of the base.
fn eq_config(base: &Value, cfg: &Value) -> bool {
    if secrets::is_marker(base) || secrets::is_marker(cfg) {
        return secrets::is_marker(base) && secrets::is_marker(cfg);
    }
    match (base, cfg) {
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(k, p)| y.get(k).is_some_and(|q| eq_config(p, q)))
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| eq_config(p, q))
        }
        _ => base == cfg,
    }
}

impl<'a> Ctx<'a> {
    fn note(&mut self, code: &str, path: &[String], text: &str) {
        self.notes
            .push(Note::secret(code, dotted(path), text.to_owned()));
    }

    fn is_derived(&self, path: &[String], field: Option<&rigpack_spec::Field>) -> bool {
        field.is_some_and(|f| f.derived)
            || self
                .spec
                .derived
                .iter()
                .any(|d| d.target.as_deref().is_some_and(|t| matches(t, path)))
    }

    /// The fields of the document key `key` in a record of the file, the record of a section named `section`
    /// first.
    fn candidates(&self, section: &str, key: &str) -> Vec<&'a rigpack_spec::Field> {
        let named: Vec<&rigpack_spec::Field> = self
            .spec
            .fields
            .iter()
            .filter(|f| f.doc_key.as_deref() == Some(key))
            .collect();
        // the records that the file holds first; a field of no record of the file is never set
        let held: Vec<&rigpack_spec::Field> = named
            .iter()
            .copied()
            .filter(|f| self.kinds.contains_key(&f.record))
            .collect();
        let all = if held.is_empty() { named } else { held };
        let own: Vec<&rigpack_spec::Field> = all
            .iter()
            .copied()
            .filter(|f| f.record.rsplit('.').next() == Some(section))
            .collect();
        if own.is_empty() {
            all
        } else {
            own
        }
    }

    /// Decision 6: may apply set a field of these records? Every region of every record must be `decoded`.
    fn settable(&self, fields: &[&rigpack_spec::Field]) -> bool {
        !fields.is_empty()
            && fields.iter().all(|f| {
                self.kinds
                    .get(&f.record)
                    .is_some_and(|k| !k.contains("structure") && k.contains("decoded"))
            })
    }

    fn refuse_key(&self, path: &[String]) -> Error {
        refuse(format!(
            "the key {} is not set by apply and differs from the base",
            dotted(path)
        ))
    }

    /// The secret that the base holds at the document path `path`, when the value of the base there is redacted.
    fn base_secret(&self, path: &[String]) -> Option<&Value> {
        self.secrets.get(&secrets::path_of(path))
    }

    /// The rules for a value that is no table entry. `path` names it in the document; `base` is its value after the
    /// deletes and adds of the batch.
    fn leaf(&mut self, path: &[String], cfg: &Value, base: Option<&Value>) -> Result<()> {
        let key = leaf_name(path).to_owned();
        let section = path.first().cloned().unwrap_or_default();
        if let Some((_, parent)) = path.split_last() {
            self.named
                .entry(dotted(parent))
                .or_default()
                .insert(key.clone());
        }
        if is_tail(&key) {
            self.note(code::IGNORED, path, "a tail key is ignored");
            return Ok(());
        }
        // the key that gives an entry of a list its place is read, never set
        if key == "index" && path.len() > 1 && path[path.len() - 2].parse::<usize>().is_ok() {
            return Ok(());
        }
        if is_odd_marker(cfg) {
            return Err(refuse(format!(
                "the key {} holds a form that apply does not take",
                dotted(path)
            )));
        }
        // the envelope: a model or a firmware that a field holds
        if key == "model_code" || key == "model" || key == "firmware" {
            let Some(b) = base else {
                return Err(refuse(format!("unknown key {}", dotted(path))));
            };
            if b != cfg {
                if key == "firmware" {
                    self.note(code::FIRMWARE, path, "the firmware differs from the base");
                } else {
                    return Err(refuse(format!(
                        "the model at {} differs from the base",
                        dotted(path)
                    )));
                }
            }
            return Ok(());
        }
        let fields = self.candidates(&section, &key);
        if self.is_derived(path, fields.first().copied()) {
            self.derived.push((path.to_vec(), cfg.clone()));
            return Ok(());
        }
        if fields.is_empty() {
            return Err(refuse(format!("unknown key {}", dotted(path))));
        }
        let redacted = secrets::is_marker(cfg);
        let held_secret = base.is_some_and(secrets::is_marker);
        if redacted {
            // a marker stands for a secret that the base holds: nowhere else
            if held_secret {
                return Ok(());
            }
            return Err(refuse(format!(
                "the key {} holds a redacted marker and the base holds no secret there",
                dotted(path)
            )));
        }
        // a secret in clear that equals the base secret is no change
        if held_secret && self.base_secret(path) == Some(cfg) {
            return Ok(());
        }
        let in_links = fields.iter().any(|f| self.links.contains(&f.key));
        if in_links || !self.settable(&fields) {
            // not set: an equal value has no effect, a different value is refused
            if base == Some(cfg) {
                return Ok(());
            }
            return Err(self.refuse_key(path));
        }
        if base == Some(cfg) {
            return Ok(());
        }
        if let Some(f) = fields.first() {
            self.check_one(f, &key, cfg)?;
        }
        if fields.iter().any(|f| f.secret) {
            self.note(code::SECRET_SET, path, "a secret in clear is set");
        }
        let Some((parent, name)) = path.split_last().map(|(l, p)| (dotted(p), l.clone())) else {
            return Ok(());
        };
        if let Some(f) = fields.first() {
            self.record_of
                .entry(parent.clone())
                .or_insert_with(|| f.record.clone());
        }
        self.record_sets
            .entry(parent)
            .or_default()
            .insert(name, cfg.clone());
        Ok(())
    }

    /// A value against the choices and the range of its field. The error names the key and no value.
    fn check_one(&self, f: &rigpack_spec::Field, key: &str, v: &Value) -> Result<()> {
        crate::edit_api::check_value(self.spec, f, key, v)
            .map_err(|e| refuse(format!("the value of {key} is refused: {e}")))
    }

    /// The members of a value that is a list of records, or a record: every key a field of the element, every value
    /// inside its choices and range. `at` names the value in an error.
    fn check_nested(&self, f: &rigpack_spec::Field, v: &Value, at: &str) -> Result<()> {
        let Some(el) = f.element.as_deref().filter(|_| f.ty == "record") else {
            return Ok(());
        };
        let items: Vec<&Value> = match v {
            Value::Array(a) => a.iter().collect(),
            other => vec![other],
        };
        for (i, item) in items.into_iter().enumerate() {
            let Value::Object(m) = item else { continue };
            for (k, x) in m {
                if k == "index" || is_tail(k) || secrets::is_marker(x) {
                    continue;
                }
                let here = format!("{at}.{i}.{k}");
                let Some(sub) = self
                    .spec
                    .fields_of(el)
                    .find(|g| g.doc_key.as_deref() == Some(k.as_str()))
                else {
                    return Err(refuse(format!("unknown key {here}")));
                };
                if is_odd_marker(x) {
                    return Err(refuse(format!(
                        "the key {here} holds a form that apply does not take"
                    )));
                }
                self.check_one(sub, k, x)?;
                self.check_nested(sub, x, &here)?;
            }
        }
        Ok(())
    }

    /// An object or a list of the document outside every table.
    fn walk(&mut self, path: &mut Vec<String>, cfg: &Value, base: Option<&Value>) -> Result<()> {
        let dotted_path = dotted(path);
        if path.last().is_some_and(|k| is_tail(k)) {
            self.note(code::IGNORED, path, "a tail key is ignored");
            return Ok(());
        }
        // a table is handled by its own rules
        if self.spec.tables.iter().any(|t| t.path == dotted_path) {
            return Ok(());
        }
        // the liveness list is a form of an older export
        if self
            .spec
            .tables
            .iter()
            .any(|t| t.live.as_deref() == Some(dotted_path.as_str()))
        {
            return Err(refuse(format!(
                "the key {dotted_path} is a liveness list of an older export; export the configuration again"
            )));
        }
        if is_odd_marker(cfg) {
            return Err(refuse(format!(
                "the key {dotted_path} holds a form that apply does not take"
            )));
        }
        match (cfg, base) {
            // an empty list that the base also has empty (or lacks) holds no value
            (Value::Array(c), b) if c.is_empty() && b.is_none_or(|b| b == cfg) => Ok(()),
            (Value::Object(c), Some(Value::Object(b))) if !secrets::is_marker(cfg) => {
                for (k, v) in c {
                    path.push(k.clone());
                    self.walk(path, v, b.get(k))?;
                    path.pop();
                }
                Ok(())
            }
            (Value::Object(c), None) if !secrets::is_marker(cfg) => {
                let k = c.keys().next().cloned().unwrap_or_default();
                path.push(k);
                let e = refuse(format!("unknown key {}", dotted(path)));
                path.pop();
                Err(e)
            }
            (Value::Array(c), Some(Value::Array(b))) if c.iter().any(Value::is_object) => {
                if c.len() != b.len() {
                    return Err(refuse(format!(
                        "the list {dotted_path} has another length than the base and is no table"
                    )));
                }
                for (i, v) in c.iter().enumerate() {
                    path.push(i.to_string());
                    self.walk(path, v, b.get(i))?;
                    path.pop();
                }
                Ok(())
            }
            _ => self.leaf(path, cfg, base),
        }
    }

    /// A note for each declared effect that a set value would fire on a target that the configuration does not name,
    /// when the effect would change the target. The effect is found, never applied. A note names the path of the
    /// target and no value (ADR 0050).
    fn effect_notes(&mut self) {
        let mut found: Vec<String> = Vec::new();
        let mut check = |spec: &Spec,
                         prefix: &str,
                         record: &str,
                         set: &Map<String, Value>,
                         named: &Map<String, Value>,
                         current: &Map<String, Value>| {
            let pairs: Vec<(String, Value)> =
                set.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            for a in crate::dependencies::side_effects(spec, record, &pairs, named, current) {
                found.push(format!("{prefix}.{}", a.target));
            }
        };
        for e in &self.entry_effects {
            check(self.spec, &e.path, &e.record, &e.set, &e.named, &e.current);
        }
        for (parent, set) in &self.record_sets {
            let Some(record) = self.record_of.get(parent) else {
                continue;
            };
            let named: Map<String, Value> = self
                .named
                .get(parent)
                .into_iter()
                .flatten()
                .map(|k| (k.clone(), Value::Null))
                .collect();
            let current = get(&self.base, &split(parent))
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            check(self.spec, parent, record, set, &named, &current);
        }
        for path in found {
            self.notes.push(Note::secret(
                code::EFFECT_NOT_RUN,
                path,
                "a declared effect of a set value is not run and the target keeps its value"
                    .to_owned(),
            ));
        }
    }

    // ------------------------------------------------------------------------------------------ tables

    fn id_key_of(&self, t: &TableDef) -> Option<String> {
        t.id_field
            .as_deref()
            .and_then(|k| self.spec.field(k))
            .and_then(|f| f.doc_key.clone())
    }

    /// The identity of an entry of the configuration at `pos`.
    fn ident(t: &TableDef, id_key: &Option<String>, e: &Value, pos: usize) -> Result<i64> {
        match t.identity {
            Identity::Position => Ok(pos as i64),
            Identity::Slot => e
                .get("index")
                .and_then(Value::as_i64)
                .ok_or_else(|| refuse(format!("table {}: an entry has no key index", t.key))),
            Identity::Id => id_key
                .as_deref()
                .and_then(|k| e.get(k))
                .and_then(Value::as_i64)
                .ok_or_else(|| refuse(format!("table {}: an entry has no id", t.key))),
        }
    }

    /// Plan the deletes and adds of a table of the configuration.
    fn plan_table(&mut self, t: &'a TableDef, cfg: &Value) -> Result<TablePlan<'a>> {
        let Value::Array(items) = cfg else {
            return Err(refuse(format!("table {} is not a list", t.key)));
        };
        let base_list = get(self.before, &split(&t.path))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut entries = Vec::new();
        for e in items {
            match e {
                Value::Object(m) => entries.push(m.clone()),
                _ => {
                    return Err(refuse(format!(
                        "table {} holds an entry that is no object",
                        t.key
                    )))
                }
            }
        }
        let id_key = self.id_key_of(t);
        let live: Vec<i64> = t
            .live
            .as_deref()
            .map(|p| int_list(get(self.before, &split(p))))
            .unwrap_or_default();
        let mut base_ids: Vec<(i64, usize)> = Vec::new(); // identity, position in the list
        for (pos, e) in base_list.iter().enumerate() {
            match t.identity {
                Identity::Slot => {
                    if live.contains(&(pos as i64)) {
                        base_ids.push((pos as i64, pos));
                    }
                }
                _ => base_ids.push((Self::ident(t, &id_key, e, pos)?, pos)),
            }
        }
        let mut ids: Vec<i64> = Vec::new();
        for (pos, e) in items.iter().enumerate() {
            let id = Self::ident(t, &id_key, e, pos)?;
            if ids.contains(&id) {
                return Err(refuse(format!(
                    "table {}: the entry {id} is listed twice",
                    t.key
                )));
            }
            ids.push(id);
        }
        if t.identity == Identity::Slot {
            if let Some(&bad) = ids
                .iter()
                .find(|&&i| i < 0 || i as usize >= base_list.len())
            {
                return Err(refuse(format!(
                    "table {}: slot {bad} is out of range",
                    t.key
                )));
            }
        }
        // deletes, from the back
        let mut gone: Vec<usize> = base_ids
            .iter()
            .filter(|(id, _)| !ids.contains(id))
            .map(|&(_, pos)| pos)
            .collect();
        gone.sort_unstable_by(|a, b| b.cmp(a));
        for pos in gone {
            self.deletes.push(Edit::Delete {
                table: t.key.clone(),
                index: pos,
            });
        }
        // the first entry of the base shows the keys that an entry has
        let shape: BTreeSet<String> = base_list
            .first()
            .and_then(Value::as_object)
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        for (pos, m) in entries.iter().enumerate() {
            let id = ids[pos];
            if base_ids.iter().any(|(i, _)| *i == id) {
                continue;
            }
            let mut entry = self.entry_values(t, &id_key, m, None, &shape, pos)?;
            // a new entry holds every key of an entry
            for k in self.required_keys(t, &id_key, &shape) {
                if !entry.contains_key(&k) {
                    return Err(refuse(format!(
                        "table {}: a new entry lacks the key {k}",
                        t.key
                    )));
                }
            }
            self.locks.push(Lock {
                entry: Some((t.key.clone(), id, pos)),
                path: Vec::new(),
                record: t.record.clone(),
                keys: entry.keys().cloned().collect(),
            });
            match t.identity {
                Identity::Slot => {
                    entry.insert("index".into(), id.into());
                }
                Identity::Id => {
                    if let Some(k) = &id_key {
                        entry.insert(k.clone(), id.into());
                    }
                }
                Identity::Position => {}
            }
            self.adds.push(Edit::Add {
                table: t.key.clone(),
                at: (t.identity == Identity::Slot).then_some(id as usize),
                entry: Value::Object(entry),
            });
        }
        Ok(TablePlan {
            t,
            entries,
            ids,
            id_key,
            shape,
        })
    }

    /// The place in `doc` of the entry of the configuration that has the identity `id` and stands at `pos`.
    fn place(
        &self,
        doc: &Value,
        t: &TableDef,
        id_key: &Option<String>,
        id: i64,
        pos: usize,
    ) -> Option<usize> {
        let list = get(doc, &split(&t.path))?.as_array()?;
        match t.identity {
            Identity::Position => (pos < list.len()).then_some(pos),
            Identity::Slot => (id >= 0 && (id as usize) < list.len()).then_some(id as usize),
            Identity::Id => {
                let k = id_key.as_deref()?;
                list.iter()
                    .position(|e| e.get(k).and_then(Value::as_i64) == Some(id))
            }
        }
    }

    /// Plan the sets of the entries that the batch holds after its deletes and adds. The values of the configuration
    /// are compared with the entry that stands at the place of the result.
    fn plan_sets(&mut self, plan: &TablePlan<'a>) -> Result<()> {
        let t = plan.t;
        for (pos, m) in plan.entries.iter().enumerate() {
            let id = plan.ids[pos];
            let Some(mp) = self.place(&self.base, t, &plan.id_key, id, pos) else {
                continue;
            };
            let current = get(&self.base, &split(&t.path))
                .and_then(Value::as_array)
                .and_then(|a| a.get(mp))
                .cloned();
            let Some(current) = current else { continue };
            let set = self.entry_values(t, &plan.id_key, m, Some(&current), &plan.shape, mp)?;
            if set.is_empty() {
                continue;
            }
            self.entry_effects.push(EntrySet {
                path: format!("{}.{mp}", t.path),
                record: t.record.clone(),
                set: set.clone(),
                named: m.clone(),
                current: current.as_object().cloned().unwrap_or_default(),
            });
            self.locks.push(Lock {
                entry: Some((t.key.clone(), id, pos)),
                path: Vec::new(),
                record: t.record.clone(),
                keys: set.keys().cloned().collect(),
            });
            self.entry_sets.push(Edit::Set {
                target: SetTarget::Entry {
                    table: t.key.clone(),
                    index: if t.identity == Identity::Position {
                        mp
                    } else {
                        id as usize
                    },
                },
                values: set,
            });
        }
        Ok(())
    }

    fn required_keys(
        &self,
        t: &TableDef,
        id_key: &Option<String>,
        shape: &BTreeSet<String>,
    ) -> Vec<String> {
        let mut out: Vec<String> = self
            .spec
            .fields_of(&t.record)
            .filter(|f| !f.derived && !f.secret)
            .filter_map(|f| f.doc_key.clone())
            .filter(|k| shape.is_empty() || shape.contains(k))
            .filter(|k| k != "index" && Some(k) != id_key.as_ref() && !is_tail(k))
            .filter(|k| !self.is_derived(&[t.path.clone(), "0".into(), k.clone()], None))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// The position in the base of the entry that stands at the place `mp` of the table after the batch's deletes
    /// and adds.
    fn base_position(&self, t: &TableDef, mp: usize) -> Option<usize> {
        match (t.identity, self.origins.get(&t.key)) {
            (Identity::Slot, _) | (_, None) => Some(mp),
            (_, Some(o)) => o.get(mp).copied().flatten(),
        }
    }

    /// The values of an entry that apply sets (against the entry that stands at the place `mp` when there is one).
    fn entry_values(
        &mut self,
        t: &TableDef,
        id_key: &Option<String>,
        cfg: &Map<String, Value>,
        base: Option<&Value>,
        shape: &BTreeSet<String>,
        mp: usize,
    ) -> Result<Map<String, Value>> {
        let mut out = Map::new();
        let at = |k: &str| vec![t.path.clone(), mp.to_string(), k.to_owned()];
        for (k, v) in cfg {
            if k == "index" || Some(k) == id_key.as_ref() {
                continue;
            }
            if is_tail(k) {
                self.note(code::IGNORED, &at(k), "a tail key is ignored");
                continue;
            }
            let fields: Vec<&rigpack_spec::Field> = self
                .spec
                .fields_of(&t.record)
                .filter(|f| f.doc_key.as_deref() == Some(k.as_str()))
                .collect();
            if fields.is_empty() && !shape.contains(k) {
                return Err(refuse(format!("unknown key {}.{k}", t.path)));
            }
            if is_odd_marker(v) {
                return Err(refuse(format!(
                    "the key {}.{k} holds a form that apply does not take",
                    t.path
                )));
            }
            let pattern_path = vec![t.path.clone(), "0".into(), k.clone()];
            if self.is_derived(&pattern_path, fields.first().copied()) {
                let mut p = split(&t.path);
                p.push(mp.to_string());
                p.push(k.clone());
                self.derived.push((p, v.clone()));
                continue;
            }
            let old = base.and_then(|b| b.get(k));
            let held = old.is_some_and(secrets::is_marker);
            if secrets::is_marker(v) {
                // a marker stands for a secret that the base holds, or for the secret of an entry that the rules of
                // the secrets find; an added entry keeps it
                if base.is_none() && fields.iter().any(|f| f.secret) {
                    out.insert(k.clone(), v.clone());
                    continue;
                }
                if held {
                    continue;
                }
                return Err(refuse(format!(
                    "the key {}.{k} holds a redacted marker and the base holds no secret there",
                    t.path
                )));
            }
            if fields.iter().any(|f| self.links.contains(&f.key)) {
                if old == Some(v) {
                    continue;
                }
                if base.is_some() {
                    return Err(refuse(format!(
                        "the key {}.{k} is not set by apply and differs from the base",
                        t.path
                    )));
                }
                continue;
            }
            if let Some(o) = old {
                if o == v
                    || (!secrets::is_marker(o)
                        && !secrets::markers(o).is_empty()
                        && eq_config(o, v))
                {
                    continue;
                }
            }
            // a secret in clear that equals the secret of the entry is no change
            if held {
                if let Some(bp) = self.base_position(t, mp) {
                    let sp = format!("{}[{bp}].{k}", t.path);
                    if self.secrets.get(&sp) == Some(v) {
                        continue;
                    }
                }
            }
            if let Some(f) = fields.first() {
                self.check_one(f, k, v)?;
                self.check_nested(f, v, &format!("{}.{k}", t.path))?;
            } else if !shape.contains(k) {
                return Err(refuse(format!("unknown key {}.{k}", t.path)));
            }
            if fields.iter().any(|f| f.secret) {
                self.note(code::SECRET_SET, &at(k), "a secret in clear is set");
            }
            out.insert(k.clone(), v.clone());
        }
        Ok(out)
    }

    // ------------------------------------------------------------------------------------------ secrets

    /// The keys that the comparison of two entries of a table leaves out: its identity, the derived values and the
    /// secrets.
    fn skip_keys(&self, t: &TableDef) -> BTreeSet<String> {
        let mut skip: BTreeSet<String> = ["index".to_owned()].into();
        skip.extend(self.id_key_of(t));
        for f in self.spec.fields_of(&t.record) {
            if f.derived || f.secret {
                skip.extend(f.doc_key.clone());
            }
        }
        skip
    }

    /// The secrets of the entry `i` of the base of `t`, without the entry's place.
    fn entry_secrets(&self, t: &TableDef, i: usize) -> Vec<(String, Value)> {
        let head = format!("{}[{i}]", t.path);
        self.secrets
            .iter()
            .filter_map(|(p, v)| {
                let tail = p.strip_prefix(&head)?;
                (tail.starts_with('.') || tail.starts_with('['))
                    .then(|| (tail.to_owned(), v.clone()))
            })
            .collect()
    }

    /// For each entry of the result of `t` that holds a redacted marker, the entry of the base that its secret comes
    /// from (ADR 0053). Rules: the entry of the same identity when its values are equal; else the one unclaimed entry
    /// of the base with equal values; else, for the only changed entry of a table by position with no add or delete,
    /// the secret of its place. Every other case is refused.
    fn assign(&mut self, t: &TableDef, result: &Value) -> Result<Vec<Option<usize>>> {
        let path = split(&t.path);
        let rlist: Vec<Value> = get(result, &path)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mid: Vec<Value> = get(&self.base, &path)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let nbase = get(self.before, &path)
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        let live: Vec<i64> = t
            .live
            .as_deref()
            .map(|p| int_list(get(self.before, &split(p))))
            .unwrap_or_default();
        let is_live = |i: usize| t.identity != Identity::Slot || live.contains(&(i as i64));
        let skip = self.skip_keys(t);
        let len = rlist.len();
        let origin: Vec<Option<usize>> = match (t.identity, self.origins.get(&t.key)) {
            (Identity::Slot, _) => (0..len)
                .map(|j| (j < nbase && is_live(j)).then_some(j))
                .collect(),
            (_, Some(o)) => o.clone(),
            (_, None) => (0..len).map(|j| (j < nbase).then_some(j)).collect(),
        };
        let midpos = |i: usize| -> Option<usize> {
            match t.identity {
                Identity::Slot => Some(i),
                _ => origin.iter().position(|o| *o == Some(i)),
            }
        };
        let before_list: Vec<Value> = get(self.before, &path)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // the entry of the base `i`: as the batch's deletes and adds left it, or, when they deleted it, as it was
        let base_entry = |i: usize| -> Option<&Value> {
            match midpos(i) {
                Some(m) => mid.get(m),
                None => before_list.get(i),
            }
        };
        let same = |j: usize, i: usize| -> bool {
            base_entry(i).is_some_and(|m| eq_masked(&rlist[j], m, &skip))
        };
        let needs: Vec<usize> = (0..len)
            .filter(|&j| !secrets::markers(&rlist[j]).is_empty())
            .collect();
        let mut out: Vec<Option<usize>> = vec![None; len];
        if needs.is_empty() {
            return Ok(out);
        }
        let kept = |this: &mut Self, j: usize| {
            this.notes.push(Note::secret(
                code::SECRET_KEPT,
                format!("{}.{j}", t.path),
                "the entry changed and keeps the secret of its place: check the secret; if this is another entry, give its secret in clear".to_owned(),
            ));
        };
        let nope =
            |what: &str| refuse(format!("table {}: {what}; give the secret in clear", t.key));
        if t.identity != Identity::Position {
            for &j in &needs {
                let Some(own) = origin[j] else {
                    return Err(nope(
                        "an entry with a redacted secret has no entry of the base to take it from",
                    ));
                };
                if same(j, own) {
                    out[j] = Some(own);
                } else if (0..nbase).any(|i| i != own && is_live(i) && same(j, i)) {
                    return Err(nope(
                        "an entry with a redacted secret matches another entry of the base",
                    ));
                } else {
                    out[j] = Some(own);
                    kept(self, j);
                }
            }
            return Ok(out);
        }
        // a table by position
        let structural = self.origins.contains_key(&t.key);
        let a_ok: Vec<bool> = (0..len)
            .map(|j| origin[j].is_some_and(|own| same(j, own)))
            .collect();
        let moved =
            (0..len).any(|j| !a_ok[j] && (0..nbase).any(|i| Some(i) != origin[j] && same(j, i)));
        let ambiguous = (0..nbase).any(|i| {
            ((i + 1)..nbase).any(|k| match (base_entry(i), base_entry(k)) {
                (Some(x), Some(y)) => {
                    eq_masked(x, y, &skip) && self.entry_secrets(t, i) != self.entry_secrets(t, k)
                }
                _ => false,
            })
        });
        if ambiguous && (structural || moved) {
            return Err(nope("entries with equal values hold different secrets, so the place does not tell which entry is meant"));
        }
        let mut claimed: BTreeSet<usize> = (0..len)
            .filter(|&j| a_ok[j])
            .filter_map(|j| origin[j])
            .collect();
        let mut unresolved = Vec::new();
        for &j in &needs {
            if a_ok[j] {
                out[j] = origin[j];
            }
        }
        for &j in needs.iter().filter(|&&j| !a_ok[j]) {
            let cands: Vec<usize> = (0..nbase)
                .filter(|i| !claimed.contains(i) && same(j, *i))
                .collect();
            match cands.as_slice() {
                [one] => {
                    claimed.insert(*one);
                    out[j] = Some(*one);
                }
                [] => unresolved.push(j),
                _ => {
                    return Err(nope(
                        "the secret of an entry matches more than one entry of the base",
                    ))
                }
            }
        }
        let changed = a_ok.iter().filter(|ok| !**ok).count();
        match unresolved.as_slice() {
            [] => {}
            [j] if !structural
                && changed == 1
                && origin[*j].is_some_and(|o| !claimed.contains(&o)) =>
            {
                out[*j] = origin[*j];
                kept(self, *j);
            }
            _ => {
                return Err(nope(
                    "an entry with a redacted secret changed and no entry of the base is certain",
                ))
            }
        }
        Ok(out)
    }

    /// The secrets of the result: each secret goes with its entry (see [`Ctx::assign`]); the secrets of a member list
    /// follow their members only when each is certain.
    fn resolve_secrets(&mut self, result: &Value) -> Result<Secrets> {
        let mut out = self.secrets.follow(self.spec, &self.origins);
        let mut assigned: BTreeMap<String, Vec<Option<usize>>> = BTreeMap::new();
        let tables: Vec<&'a TableDef> = self.spec.tables.iter().collect();
        for t in tables {
            let head = format!("{}[", t.path);
            if !self.secrets.paths().any(|p| p.starts_with(&head)) {
                continue;
            }
            let map = self.assign(t, result)?;
            let mut fresh = Secrets::new();
            for (j, i) in map.iter().enumerate() {
                if let Some(i) = i {
                    for (tail, v) in self.entry_secrets(t, *i) {
                        fresh.insert(format!("{}[{j}]{tail}", t.path), v);
                    }
                }
            }
            // entries without a marker need no secret: what the origin gave them stays unused
            out.retain(|p| !p.starts_with(&head));
            for (p, v) in fresh.iter() {
                out.insert(p.clone(), v.clone());
            }
            assigned.insert(t.key.clone(), map);
        }
        self.member_lists(out, result, &assigned)
    }

    /// The secrets of the member lists (see [`member_list_secrets`]).
    fn member_lists(
        &self,
        out: Secrets,
        result: &Value,
        assigned: &BTreeMap<String, Vec<Option<usize>>>,
    ) -> Result<Secrets> {
        let tables: Vec<&TableDef> = self.spec.tables.iter().collect();
        member_list_secrets(&tables, out, result, &|seg| {
            self.reference_list(seg, assigned)
        })
    }

    /// The list at `seg` of the result as the base had it: the document after the deletes and adds, and for a list
    /// in a table entry the entry that the secrets of the table took.
    fn reference_list(
        &self,
        seg: &[String],
        assigned: &BTreeMap<String, Vec<Option<usize>>>,
    ) -> Option<Vec<Value>> {
        for t in &self.spec.tables {
            let head = split(&t.path);
            let Some(rest) = seg.strip_prefix(head.as_slice()) else {
                continue;
            };
            let Some((first, tail)) = rest.split_first() else {
                continue;
            };
            let j: usize = first.parse().ok()?;
            let list = get(&self.base, &head)?.as_array()?;
            let m = match assigned
                .get(&t.key)
                .and_then(|a| a.get(j))
                .copied()
                .flatten()
            {
                Some(i) => match (t.identity, self.origins.get(&t.key)) {
                    (Identity::Slot, _) | (_, None) => i,
                    (_, Some(o)) => o.iter().position(|x| *x == Some(i))?,
                },
                None => j,
            };
            return get(list.get(m)?, tail)?.as_array().cloned();
        }
        get(&self.base, seg)?.as_array().cloned()
    }
}

/// The secrets of the member lists. A list that the configuration did not change keeps them in place. In a changed
/// list each member with a redacted secret takes the secret of the one member of the base list with equal values;
/// any other case is refused. `reference` gives the list of the base at a document path.
fn member_list_secrets(
    tables: &[&TableDef],
    mut out: Secrets,
    result: &Value,
    reference: &dyn Fn(&[String]) -> Option<Vec<Value>>,
) -> Result<Secrets> {
    let mut lists: BTreeSet<String> = BTreeSet::new();
    for p in out.paths() {
        if let Some(at) = p.rfind('[') {
            let list = &p[..at];
            if !list.is_empty() && !tables.iter().any(|t| t.path == list) {
                lists.insert(list.to_owned());
            }
        }
    }
    let none = BTreeSet::new();
    for list in lists {
        let seg = parse_secret_path(&list);
        let Some(rl) = get(result, &seg).and_then(Value::as_array) else {
            continue;
        };
        let Some(bl) = reference(&seg) else { continue };
        if rl.len() == bl.len() && rl.iter().zip(&bl).all(|(a, b)| eq_masked(a, b, &none)) {
            continue;
        }
        let head = format!("{list}[");
        let old: Vec<(String, Value)> = out
            .iter()
            .filter(|(p, _)| p.starts_with(&head))
            .map(|(p, v)| (p.clone(), v.clone()))
            .collect();
        out.retain(|p| !p.starts_with(&head));
        let mut claimed: BTreeSet<usize> = BTreeSet::new();
        for (idx, member) in rl.iter().enumerate() {
            if secrets::markers(member).is_empty() {
                continue;
            }
            let cands: Vec<usize> = (0..bl.len())
                .filter(|k| eq_masked(member, &bl[*k], &none))
                .collect();
            let [k] = cands.as_slice() else {
                return Err(refuse(format!(
                    "the list {list}: a member with a redacted secret has no certain member of the base; give the secret in clear"
                )));
            };
            if !claimed.insert(*k) {
                return Err(refuse(format!(
                    "the list {list}: two members take the secret of one member of the base; give the secret in clear"
                )));
            }
            let from = format!("{list}[{k}]");
            for (p, v) in &old {
                if let Some(tail) = p.strip_prefix(&from) {
                    if tail.starts_with('.') || tail.starts_with('[') || tail.is_empty() {
                        out.insert(format!("{list}[{idx}]{tail}"), v.clone());
                    }
                }
            }
        }
    }
    Ok(out)
}

/// The document path of a secret path: `a.b[2].c` is `a`, `b`, `2`, `c`.
fn parse_secret_path(p: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in p.split('.') {
        let mut rest = part;
        if let Some(at) = rest.find('[') {
            if at > 0 {
                out.push(rest[..at].to_owned());
            }
            rest = &rest[at..];
            while let Some(end) = rest.find(']') {
                out.push(rest[1..end].to_owned());
                rest = &rest[end + 1..];
            }
        } else {
            out.push(rest.to_owned());
        }
    }
    out
}

/// The kinds of the regions of each record of the file, with the records of their sub-records: the regions of the
/// dictionary, those that the format finds at run time, and those of the images inside the file.
fn region_kinds(
    kit: &Kit,
    base: &Parsed,
    spec: &Spec,
) -> Result<BTreeMap<String, BTreeSet<String>>> {
    let (_, f) = kit.format_of(base)?;
    let mut views = kit.views(base)?;
    if let Ok(regions) = f.regions(spec, base.bytes()) {
        for v in views
            .iter_mut()
            .filter(|v| v.regions.is_none() && v.format == f.key() && !v.derived && v.base == 0)
        {
            v.regions = Some(regions.clone());
        }
    }
    let mut regions: Vec<Region> = spec.regions.clone();
    regions.extend(resolve_all(spec, &views).into_iter().map(|r| r.region));
    let mut kinds: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for r in regions.iter().filter(|r| r.copy_of.is_none()) {
        let Some(rec) = r.record.clone() else {
            continue;
        };
        let mut todo = vec![rec];
        while let Some(rec) = todo.pop() {
            if kinds.entry(rec.clone()).or_default().insert(r.kind.clone()) {
                todo.extend(spec.fields_of(&rec).filter_map(|f| f.element.clone()));
            }
        }
    }
    Ok(kinds)
}

fn envelope(spec_pack: &str, base_doc: &Value, cfg: &Value) -> Result<()> {
    for (key, want) in [
        ("pack", Some(spec_pack)),
        ("radio", base_doc.get("radio").and_then(Value::as_str)),
        ("layout", base_doc.get("layout").and_then(Value::as_str)),
    ] {
        let got = cfg
            .get(key)
            .and_then(Value::as_str)
            .ok_or_else(|| refuse(format!("the configuration does not name its {key}")))?;
        if Some(got) != want {
            return Err(refuse(format!(
                "the {key} of the configuration differs from the base"
            )));
        }
    }
    // the model: wherever the base names it, the configuration names it too
    let mut places = Vec::new();
    model_places(base_doc, &mut Vec::new(), &mut places);
    for (path, value) in places {
        if get(cfg, &path) != Some(&value) {
            return Err(refuse(format!(
                "the configuration does not name the model of the base at {}",
                dotted(&path)
            )));
        }
    }
    Ok(())
}

/// The places in the document of the base that name its model.
fn model_places(v: &Value, path: &mut Vec<String>, out: &mut Vec<(Vec<String>, Value)>) {
    if let Value::Object(m) = v {
        for (k, x) in m {
            path.push(k.clone());
            if (k == "model_code" || k == "model") && x.is_string() {
                out.push((path.clone(), x.clone()));
            } else if x.is_object() && !secrets::is_marker(x) {
                model_places(x, path, out);
            }
            path.pop();
        }
    }
}

/// A name that the configuration gives to an entry that a reference names, and that the result does not hold. Apply
/// never sets a name, so the change would be lost without a word. Only the values of a reference that names its
/// entries are compared, each at its own place.
fn changed_name(spec: &Spec, cfg: &Value, result: &Value) -> Option<String> {
    for r in spec.references.iter().filter(|r| r.name_field.is_some()) {
        for p in crate::edit::expand(cfg, &r.path) {
            let (Some(c), Some(res)) = (get(cfg, &p), get(result, &p)) else {
                continue;
            };
            let (Some(ci), Some(ri)) = (c.get("index"), res.get("index")) else {
                continue;
            };
            if ci == ri && c.get("name").is_some() && c.get("name") != res.get("name") {
                let mut at = p.clone();
                at.push("name".into());
                return Some(dotted(&at));
            }
        }
    }
    None
}

impl Kit {
    /// Apply a configuration (a plain document) over a base image (ADR 0053). The undecoded bytes come from the
    /// base. The configuration names the pack, the model and the layout, and each must equal the base. Tables in
    /// the configuration are complete; a table that it lacks stays as it is. The references of the configuration
    /// count in the numbering of the result. The result is checked as one batch (R21.7). A refusal gives no bytes: an
    /// [`Error`] that names the key, or [`ApplyOutcome::Refused`] with the findings of the batch.
    pub fn apply(
        &self,
        base: &Parsed,
        config: &Document,
        options: &ApplyOptions,
    ) -> Result<ApplyOutcome> {
        let (p, _) = self.format_of(base)?;
        let spec = p.spec();
        let before = crate::names::stripped(spec, &base.export(Default::default())?)?;
        let cfg = crate::names::stripped(spec, config)?;
        envelope(p.id(), &before, &cfg)?;
        let mut links = BTreeSet::new();
        for r in &spec.regions {
            if let Some(l) = &r.links {
                if let Some(s) = &l.self_index {
                    links.insert(s.clone());
                }
                if let Some(ring) = &l.ring {
                    links.insert(ring.next.clone());
                    links.insert(ring.previous.clone());
                    links.extend(ring.in_use.clone());
                }
            }
        }
        let mut cx = Ctx {
            spec,
            before: &before,
            base: before.clone(),
            secrets: base.secrets(),
            origins: BTreeMap::new(),
            kinds: region_kinds(self, base, spec)?,
            links,
            notes: Vec::new(),
            adds: Vec::new(),
            deletes: Vec::new(),
            entry_sets: Vec::new(),
            record_sets: BTreeMap::new(),
            record_of: BTreeMap::new(),
            named: BTreeMap::new(),
            entry_effects: Vec::new(),
            derived: Vec::new(),
            locks: Vec::new(),
        };
        let Value::Object(top) = &cfg else {
            return Err(refuse("the configuration is not an object"));
        };
        // the plan of the deletes and adds
        let mut plans: Vec<TablePlan> = Vec::new();
        let mut rest: Vec<(&String, &Value)> = Vec::new();
        for (k, v) in top {
            match k.as_str() {
                "pack" | "radio" | "layout" => {}
                "source" => {
                    // the format names the file: facts about the file itself are ignored
                    if v.get("file").is_some() {
                        cx.note(
                            code::IGNORED,
                            &[k.clone(), "file".into()],
                            "the facts of the source file are ignored",
                        );
                    }
                }
                _ => {
                    // a document form that no rule covers is refused as a whole
                    if spec
                        .attributes
                        .iter()
                        .any(|a| a.format == base.detected().format && a.doc_key == *k)
                    {
                        return Err(refuse(format!(
                            "the attribute table {k} has no apply rule; the format is not supported"
                        )));
                    }
                    if let Some(t) = spec.tables.iter().find(|t| t.path == *k) {
                        plans.push(cx.plan_table(t, v)?);
                    } else {
                        rest.push((k, v));
                    }
                }
            }
        }
        let loc = self.locator(base)?;
        let mut engine = Engine::new(spec, before.clone(), &loc);
        engine.capacity = crate::edit_limits::file_capacities(self, base, spec)?;
        engine.begin_batch();
        let structure: Vec<Edit> = std::mem::take(&mut cx.deletes)
            .into_iter()
            .chain(std::mem::take(&mut cx.adds))
            .collect();
        let mut run = Ok(());
        for e in &structure {
            run = engine.apply(e);
            if run.is_err() || !engine.findings.is_empty() {
                break;
            }
        }
        if run.is_err() || !engine.findings.is_empty() {
            engine.end_batch(&before, run)?;
            return Ok(ApplyOutcome::Refused(engine.findings));
        }
        // the values of the configuration, against the document that the deletes and adds left
        cx.base = engine.doc.clone();
        cx.origins = engine.origins().clone();
        for (k, v) in rest {
            let b = cx.base.get(k).cloned();
            cx.walk(&mut vec![k.clone()], v, b.as_ref())?;
        }
        for plan in &plans {
            cx.plan_sets(plan)?;
        }
        cx.effect_notes();
        let mut edits = std::mem::take(&mut cx.entry_sets);
        for (path, values) in std::mem::take(&mut cx.record_sets) {
            let record = cx.record_of.get(&path).cloned();
            cx.locks.push(Lock {
                entry: None,
                path: split(&path),
                record: record.clone().unwrap_or_default(),
                keys: values.keys().cloned().collect(),
            });
            edits.push(Edit::Set {
                target: SetTarget::Record { path, record },
                values,
            });
        }
        let mut run = Ok(());
        for e in &edits {
            run = engine.apply(e);
            if run.is_err() || !engine.findings.is_empty() {
                break;
            }
        }
        // a member list below its minimum is refused: apply never fills it with a fallback member
        if run.is_ok() && engine.findings.is_empty() {
            let held = engine.doc.clone();
            engine.member_rules(&crate::edit_limits::Change::Since {
                before: &before,
                deleted: None,
            });
            if engine.findings.is_empty() && engine.doc != held {
                return Err(refuse(
                    "a member list holds fewer members than its minimum; apply does not fill it",
                ));
            }
        }
        engine.end_batch(&before, run)?;
        if !engine.findings.is_empty() {
            return Ok(ApplyOutcome::Refused(engine.findings));
        }
        // a key of an entry that a condition locks is not set, unless the value is the default
        for l in cx.locks.iter().filter(|l| l.entry.is_some()) {
            // the entry of the base that the entry of the result came from, when there is one
            let mut origin: Option<&Value> = None;
            let (path, id_key) = match &l.entry {
                Some((tkey, id, pos)) => {
                    let Some(t) = spec.table(tkey) else { continue };
                    let ik = cx.id_key_of(t);
                    let Some(at) = cx.place(&engine.doc, t, &ik, *id, *pos) else {
                        continue;
                    };
                    // a free slot of a slot table has no origin: its leftover values are not an entry
                    let live_slot = t.identity != Identity::Slot
                        || t.live.as_deref().is_none_or(|lp| {
                            int_list(get(&before, &split(lp))).contains(&(at as i64))
                        });
                    origin = cx
                        .base_position(t, at)
                        .filter(|_| live_slot)
                        .and_then(|bp| get(&before, &split(&t.path))?.as_array()?.get(bp));
                    let mut p = split(&t.path);
                    p.push(at.to_string());
                    (p, ik)
                }
                None => (l.path.clone(), None),
            };
            let Some(Value::Object(next)) = get(&engine.doc, &path) else {
                continue;
            };
            for k in &l.keys {
                if Some(k) == id_key.as_ref() || k == "index" {
                    continue;
                }
                let Some(b) = crate::dependencies::blocked_by(spec, &l.record, k, next) else {
                    continue;
                };
                // an entry of the base keeps its value; a new entry may hold the default
                if let Some(o) = origin {
                    if o.get(k) == next.get(k) {
                        continue;
                    }
                } else {
                    let default = spec
                        .fields_of(&l.record)
                        .find(|f| f.doc_key.as_deref() == Some(k.as_str()))
                        .and_then(|f| f.default.as_ref());
                    if default.is_some() && default == next.get(k) {
                        continue;
                    }
                }
                return Err(refuse(format!(
                    "the key {}.{k} is locked: the condition on {} does not hold",
                    dotted(&path),
                    b.by
                )));
            }
        }
        let unchanged = edits.is_empty() && structure.is_empty();
        if !unchanged {
            engine.recompute()?;
        }
        // a derived value of the configuration that differs from the derived value of the result
        let derived = std::mem::take(&mut cx.derived);
        for (path, value) in derived {
            if get(&engine.doc, &path) != Some(&value) {
                cx.note(code::DERIVED, &path, "a derived value is not set");
            }
        }
        let secrets_of_result = cx.resolve_secrets(&engine.doc)?;
        crate::names::annotate(spec, &mut engine.doc)?;
        if let Some(at) = changed_name(spec, config, &engine.doc) {
            return Err(refuse(format!(
                "the key {at} gives another name to an entry; apply does not set names"
            )));
        }
        mask::drop_seeds(spec, &mut engine.doc);
        let mut notes = std::mem::take(&mut cx.notes);
        if unchanged {
            return Ok(ApplyOutcome::Applied {
                bytes: base.bytes().to_vec(),
                notes,
            });
        }
        let import = ImportOptions {
            secrets: SecretsSource::Original(secrets_of_result),
            options: options.options.clone(),
            ..ImportOptions::default()
        };
        let (bytes, built) = self
            .import_with_notes(&engine.doc, &import)
            .map_err(|e| refuse(format!("the result does not build: {e}")))?;
        notes.extend(built);
        Ok(ApplyOutcome::Applied { bytes, notes })
    }
}

#[cfg(test)]
#[path = "apply_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "apply_secret_tests.rs"]
mod secret_tests;
