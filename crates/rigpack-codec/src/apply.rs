//! A configuration applied over a base image (ADR 0053, SPEC R5.10, R5.11, R21.7, R21.8).
//!
//! [`Kit::apply`] walks a plain document over a parsed base file. It changes the base only through the edit core: the
//! edits `add`, `delete` and `set`, run as one batch that is checked against its result. It never moves an entry, and
//! it does not use the template merge. This module also holds the one filter of the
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
use crate::secrets::{self, SecretsSource};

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
    /// A value that apply sets would fire a declared effect on a target that the configuration does not name, and
    /// the effect would change the target. Apply does not run the effect: the target keeps the value of the base.
    pub const EFFECT_NOT_RUN: &str = "effect-not-run";
}

/// What [`Kit::apply`] gives.
#[derive(Debug, Clone)]
pub enum ApplyOutcome {
    /// The built bytes and the notes.
    Applied { bytes: Vec<u8>, notes: Vec<Note> },
    /// The batch is refused: findings, no bytes.
    Refused(Vec<Finding>),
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

struct Ctx<'a> {
    spec: &'a Spec,
    base: &'a Value,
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

    /// The rules for a value that is no table entry. `path` names it in the document.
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
        // the envelope: a model or a firmware that a field holds
        if key == "model_code" || key == "model" {
            if base.is_some_and(|b| b != cfg) {
                return Err(refuse(format!(
                    "the model at {} differs from the base",
                    dotted(path)
                )));
            }
            return Ok(());
        }
        if key == "firmware" {
            if base.is_some_and(|b| b != cfg) {
                self.note(code::FIRMWARE, path, "the firmware differs from the base");
            }
            return Ok(());
        }
        let fields = self.candidates(&section, &key);
        if self.is_derived(path, fields.first().copied()) {
            if base != Some(cfg) {
                self.note(code::DERIVED, path, "a derived value is not set");
            }
            return Ok(());
        }
        if fields.is_empty() {
            return Err(refuse(format!("unknown key {}", dotted(path))));
        }
        let redacted = secrets::is_marker(cfg);
        let in_links = fields.iter().any(|f| self.links.contains(&f.key));
        if in_links || !self.settable(&fields) {
            // not set: an equal value or a redacted secret has no effect, a different value is refused
            if redacted || base == Some(cfg) {
                return Ok(());
            }
            return Err(self.refuse_key(path));
        }
        if redacted {
            return Ok(());
        }
        if base == Some(cfg) {
            return Ok(());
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

    /// An object or a list of the document outside every table.
    fn walk(&mut self, path: &mut Vec<String>, cfg: &Value, base: Option<&Value>) -> Result<()> {
        let dotted_path = dotted(path);
        if path.last().is_some_and(|k| is_tail(k)) {
            self.note(code::IGNORED, path, "a tail key is ignored");
            return Ok(());
        }
        // a table is handled by its own rules; the liveness list is ignored
        if self.spec.tables.iter().any(|t| t.path == dotted_path) {
            return Ok(());
        }
        if self
            .spec
            .tables
            .iter()
            .any(|t| t.live.as_deref() == Some(dotted_path.as_str()))
        {
            self.note(code::IGNORED, path, "a liveness list is ignored");
            return Ok(());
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
            let current = get(self.base, &split(parent))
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

    fn table(&mut self, t: &'a TableDef, cfg: &Value) -> Result<()> {
        let Value::Array(entries) = cfg else {
            return Err(refuse(format!("table {} is not a list", t.key)));
        };
        let base_list = get(self.base, &split(&t.path))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if let Some(e) = entries.iter().find(|e| !e.is_object()) {
            let _ = e;
            return Err(refuse(format!(
                "table {} holds an entry that is no object",
                t.key
            )));
        }
        let id_key = t
            .id_field
            .as_deref()
            .and_then(|k| self.spec.field(k))
            .and_then(|f| f.doc_key.clone());
        // identity of each entry of the configuration, and of the base: slot, position or id
        let ident = |e: &Value, pos: usize| -> Result<i64> {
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
        };
        let live: Vec<i64> = t
            .live
            .as_deref()
            .map(|p| int_list(get(self.base, &split(p))))
            .unwrap_or_default();
        let mut base_ids: Vec<(i64, usize)> = Vec::new(); // identity, position in the list
        for (pos, e) in base_list.iter().enumerate() {
            match t.identity {
                Identity::Slot => {
                    if live.contains(&(pos as i64)) {
                        base_ids.push((pos as i64, pos));
                    }
                }
                _ => base_ids.push((ident(e, pos)?, pos)),
            }
        }
        let mut cfg_ids: Vec<i64> = Vec::new();
        for (pos, e) in entries.iter().enumerate() {
            let id = ident(e, pos)?;
            if cfg_ids.contains(&id) {
                return Err(refuse(format!(
                    "table {}: the entry {id} is listed twice",
                    t.key
                )));
            }
            cfg_ids.push(id);
        }
        if t.identity == Identity::Slot {
            if let Some(&bad) = cfg_ids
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
            .filter(|(id, _)| !cfg_ids.contains(id))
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
        for (pos, e) in entries.iter().enumerate() {
            let id = cfg_ids[pos];
            let Value::Object(m) = e else { continue };
            let known = base_ids.iter().find(|(i, _)| *i == id).map(|&(_, p)| p);
            match known {
                Some(bpos) => {
                    let set =
                        self.entry_values(t, &id_key, m, Some(&base_list[bpos]), &shape, pos)?;
                    if !set.is_empty() {
                        self.entry_effects.push(EntrySet {
                            path: format!("{}.{pos}", t.path),
                            record: t.record.clone(),
                            set: set.clone(),
                            named: m.clone(),
                            current: base_list[bpos].as_object().cloned().unwrap_or_default(),
                        });
                        self.entry_sets.push(Edit::Set {
                            target: SetTarget::Entry {
                                table: t.key.clone(),
                                index: if t.identity == Identity::Position {
                                    pos
                                } else {
                                    id as usize
                                },
                            },
                            values: set,
                        });
                    }
                }
                None => {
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
            }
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

    /// The values of an entry that apply sets (against the base entry when there is one).
    fn entry_values(
        &mut self,
        t: &TableDef,
        id_key: &Option<String>,
        cfg: &Map<String, Value>,
        base: Option<&Value>,
        shape: &BTreeSet<String>,
        pos: usize,
    ) -> Result<Map<String, Value>> {
        let mut out = Map::new();
        let at = |k: &str| vec![t.path.clone(), pos.to_string(), k.to_owned()];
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
            let pattern_path = vec![t.path.clone(), "0".into(), k.clone()];
            if self.is_derived(&pattern_path, fields.first().copied()) {
                if base.and_then(|b| b.get(k)) != Some(v) && base.is_some() {
                    self.note(code::DERIVED, &at(k), "a derived value is not set");
                }
                continue;
            }
            let old = base.and_then(|b| b.get(k));
            if fields.iter().any(|f| self.links.contains(&f.key)) {
                if secrets::is_marker(v) || old == Some(v) {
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
            if secrets::is_marker(v) {
                continue;
            }
            if old == Some(v) {
                continue;
            }
            if fields.iter().any(|f| f.secret) {
                self.note(code::SECRET_SET, &at(k), "a secret in clear is set");
            }
            out.insert(k.clone(), v.clone());
        }
        Ok(out)
    }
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
    Ok(())
}

impl Kit {
    /// Apply a configuration (a plain document) over a base image (ADR 0053). The undecoded bytes come from the
    /// base. The configuration names the pack, the model and the layout, and each must equal the base. Tables in
    /// the configuration are complete; a table that it lacks stays as it is. The result is checked as one batch
    /// (R21.7). A refusal gives no bytes: an [`Error`] that names the key, or [`ApplyOutcome::Refused`] with the
    /// findings of the batch.
    pub fn apply(
        &self,
        base: &Parsed,
        config: &Document,
        options: &ApplyOptions,
    ) -> Result<ApplyOutcome> {
        let (p, _) = self.format_of(base)?;
        let spec = p.spec();
        let before = crate::names::stripped(spec, &base.export(Default::default())?)?;
        envelope(p.id(), &before, config)?;
        let cfg = crate::names::stripped(spec, config)?;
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
            base: &before,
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
        };
        let Value::Object(top) = &cfg else {
            return Err(refuse("the configuration is not an object"));
        };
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
                        cx.table(t, v)?;
                    } else {
                        cx.walk(&mut vec![k.clone()], v, before.get(k))?;
                    }
                }
            }
        }
        cx.effect_notes();
        let mut edits = std::mem::take(&mut cx.deletes);
        edits.append(&mut cx.adds);
        edits.append(&mut cx.entry_sets);
        for (path, values) in std::mem::take(&mut cx.record_sets) {
            let record = cx.record_of.get(&path).cloned();
            edits.push(Edit::Set {
                target: SetTarget::Record { path, record },
                values,
            });
        }
        let mut notes = std::mem::take(&mut cx.notes);
        let seeds = self.seed_source();
        let _ = seeds;
        if edits.is_empty() {
            return Ok(ApplyOutcome::Applied {
                bytes: base.bytes().to_vec(),
                notes,
            });
        }
        let loc = self.locator(base)?;
        let mut engine = Engine::new(spec, before.clone(), &loc);
        engine.capacity = crate::edit_limits::file_capacities(self, base, spec)?;
        engine.apply_batch(&edits, &before)?;
        if !engine.findings.is_empty() {
            return Ok(ApplyOutcome::Refused(engine.findings));
        }
        engine.recompute()?;
        crate::names::annotate(spec, &mut engine.doc)?;
        mask::drop_seeds(spec, &mut engine.doc);
        let import = ImportOptions {
            secrets: SecretsSource::Original(base.secrets()),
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
