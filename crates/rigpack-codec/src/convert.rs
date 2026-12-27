//! Conversion with notes (ADR 0018): the plain document of a parsed file becomes a document of another format by the
//! rule of the target pack (`conversion.json`), and the document is built over defaults or over a template.
//!
//! Notes never block: a value outside the target's range is set to the nearest allowed one, an enum name the target
//! lacks takes the target's default or the template's value, text the target cannot hold is replaced or cut, and a
//! source field the rule does not map is reported. Only a `refuse` entry of the rule turns a note code (optionally
//! at one path) into a refusal. A secret field has no value in a note. Nothing here is used on a write path to a
//! radio.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use rigpack_spec::{ConversionMap, ConversionRule, Error, Field, Result, Spec};

use crate::defaults::{parts, record_keys, Params};
use crate::detect::Detected;
use crate::document::{ExportMode, ExportOptions, Parsed};
use crate::format::copies::derived_fields;
use crate::format::walker::{get_path, set_path};
use crate::notes::{code, Note};
use crate::pack::Kit;
use crate::secrets::is_marker;

/// What a converted document is built over.
#[derive(Debug, Clone, Copy)]
pub enum ConvertBase<'a> {
    /// The defaults of the target spec, for a model and with the caller's parameters.
    Defaults { model: &'a str, params: &'a Params },
    /// A template: a parsed file of the target format, and the caller's parameters. The rule's declared `params`
    /// are read from them; any other parameter is ignored.
    Template(&'a Parsed, &'a Params),
}

impl ConvertBase<'_> {
    /// The caller's parameters, whichever base is used.
    fn params(&self) -> &Params {
        match self {
            ConvertBase::Defaults { params, .. } | ConvertBase::Template(_, params) => params,
        }
    }
}

/// The values of the caller parameters that `rule` declares. A missing parameter, a value that is not an integer or
/// one outside `min`/`max` is a request error that names the rule and the key (never the value).
fn rule_params(rule: &ConversionRule, given: &Params) -> Result<BTreeMap<String, i64>> {
    let mut out = BTreeMap::new();
    for p in &rule.params {
        let bad = |why: &str| {
            Err(Error::Request(format!(
                "conversion rule {}: parameter {} {why}",
                rule.key, p.key
            )))
        };
        let Some(v) = given.get(&p.key) else {
            return bad("is required and not given");
        };
        let Some(n) = v.as_i64() else {
            return bad("must be an integer");
        };
        if p.min.is_some_and(|m| n < m) || p.max.is_some_and(|m| n > m) {
            return bad("is outside the allowed range");
        }
        out.insert(p.key.clone(), n);
    }
    Ok(out)
}

/// `channels[].name` -> (`channels`, `name`); a path without a list -> (None, path).
fn split_path(p: &str) -> (Option<&str>, &str) {
    match p.split_once("[]") {
        Some((prefix, rest)) => (Some(prefix), rest.strip_prefix('.').unwrap_or(rest)),
        None => (None, p),
    }
}

/// The path with the first `[]` replaced by `[i]`.
fn concrete(p: &str, i: usize) -> String {
    p.replacen("[]", &format!("[{i}]"), 1)
}

/// The path with every `[N]` replaced by `[]`.
fn generic(p: &str) -> String {
    let mut out = String::new();
    let mut chars = p.chars().peekable();
    while let Some(c) = chars.next() {
        out.push(c);
        if c == '[' {
            let mut digits = String::new();
            while let Some(d) = chars.next_if(char::is_ascii_digit) {
                digits.push(d);
            }
            if chars.peek() != Some(&']') {
                out.push_str(&digits);
            }
        }
    }
    out
}

/// Put `value` at `path` of the target document; `idx` is the entry of the list that `[]` stands for.
fn put(target: &mut Map<String, Value>, path: &str, idx: Option<usize>, value: Value) {
    let (Some(prefix), Some(i)) = (split_path(path).0, idx) else {
        set_path(target, path, value);
        return;
    };
    let rest = split_path(path).1;
    let parts: Vec<&str> = prefix.split('.').collect();
    let mut cur = target;
    for (n, part) in parts.iter().enumerate() {
        let slot = cur
            .entry((*part).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if n + 1 == parts.len() {
            if !slot.is_array() {
                *slot = Value::Array(Vec::new());
            }
            let Value::Array(list) = slot else { return };
            while list.len() <= i {
                list.push(Value::Object(Map::new()));
            }
            if let Value::Object(m) = &mut list[i] {
                set_path(m, rest, value);
            }
            return;
        }
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        let Value::Object(m) = slot else { return };
        cur = m;
    }
}

/// How many entries the target table of `field` has (the `count` of its region), if it has one.
fn capacity(spec: &Spec, format: &str, field: &Field) -> Option<usize> {
    spec.regions
        .iter()
        .filter(|r| r.format == format)
        .filter(|r| {
            r.record.as_deref().is_some_and(|rec| {
                rec == field.record
                    || spec
                        .fields_of(rec)
                        .any(|f| f.element.as_deref() == Some(&field.record))
            })
        })
        .filter_map(|r| r.count)
        .max()
}

/// The fields at the document key path `rest` below a record (`[]` stands for the element of a counted sub-record).
fn fields_at<'a>(spec: &'a Spec, record: &str, rest: &str, out: &mut Vec<&'a Field>) {
    for f in spec.record_fields(record) {
        let key = f.doc_key.as_deref();
        match (&f.element, key) {
            (Some(el), None) if f.ty == "record" => fields_at(spec, el, rest, out),
            (Some(el), Some(k)) if f.ty == "record" => {
                let sub = rest.strip_prefix(k).and_then(|r| match f.count {
                    Some(_) => r.strip_prefix("[]."),
                    None => r.strip_prefix('.'),
                });
                if let Some(sub) = sub {
                    fields_at(spec, el, sub, out);
                }
            }
            _ if key == Some(rest) => out.push(f),
            _ => {}
        }
    }
}

/// The `unset_value` of the source field that the document path `from` of a rule line names (ADR 0052): the one field
/// at that path in the records that the layout of the file `d` places, whose record keys the section of the path
/// holds in `doc`. `None`: no such field, more than one, or it has no `unset_value`; the value then converts as any
/// other.
fn source_unset(spec: &Spec, d: &Detected, doc: &Value, from: &str) -> Option<i64> {
    let (section, rest) = from.split_at(from.find(['.', '['])?);
    let (list, rest) = match rest.strip_prefix("[]") {
        Some(r) => (true, r),
        None => (false, rest),
    };
    let rest = rest.strip_prefix('.')?;
    // a key counts when any entry of a list has it: an entry can lack a key
    let entries: Vec<&Value> = match doc.get(section)? {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    let mut found: Vec<&Field> = Vec::new();
    for (format, _, _) in parts(spec, &d.format, &d.layout) {
        let regions = spec.regions_of(format, &d.layout);
        for r in regions.filter(|r| r.copy_of.is_none()) {
            let Some(record) = r.record.as_deref().filter(|_| r.count.is_some() == list) else {
                continue;
            };
            let mut keys = Vec::new();
            record_keys(spec, record, &mut keys);
            // a plain document leaves the derived keys out
            for f in derived_fields(spec, r, d.model.as_deref().unwrap_or_default()) {
                keys.retain(|k| f.doc_key.as_ref() != Some(k));
            }
            if keys
                .iter()
                .all(|k| entries.iter().any(|e| e.get(k).is_some()))
            {
                fields_at(spec, record, rest, &mut found);
            }
        }
    }
    let first = found.first()?;
    found
        .iter()
        .all(|f| f.key == first.key)
        .then_some(first.unset_value)?
}

struct Ctx<'a> {
    spec: &'a Spec,
    rule: &'a ConversionRule,
    /// The values of the rule's caller parameters.
    factors: BTreeMap<String, i64>,
    notes: Vec<Note>,
}

impl Ctx<'_> {
    /// Keep a note, or refuse when the rule says so.
    fn note(&mut self, n: Note) -> Result<()> {
        let path = generic(&n.path);
        for r in &self.rule.refuse {
            if r.code == n.code && r.path.as_ref().is_none_or(|p| *p == path) {
                return Err(Error::Request(format!(
                    "conversion rule {} refuses {} at {}",
                    self.rule.key, n.code, n.path
                )));
            }
        }
        self.notes.push(n);
        Ok(())
    }

    fn make(&self, f: &Field, c: &str, path: &str, from: &Value, to: &Value, text: String) -> Note {
        if f.secret {
            Note::secret(c, path, text)
        } else {
            Note::new(c, path, from.clone(), to.clone(), text)
        }
    }

    /// The target value of source value `v` for field `f` (`None`: the target's default or the template's value
    /// stays).
    fn value(
        &mut self,
        f: &Field,
        m: &ConversionMap,
        v: &Value,
        (path, src_unset): (&str, Option<i64>),
    ) -> Result<Option<Value>> {
        if v.is_null() || is_marker(v) {
            return Ok(None);
        }
        // a source value that is the source field's unset_value means not set (ADR 0052)
        if src_unset.is_some() && v.as_i64() == src_unset {
            if let Some(u) = f.unset_value {
                return Ok(Some(Value::from(u)));
            }
            let text = format!(
                "{path}: the source value is not set and the target has no value for that; the default or the template's value is used"
            );
            let n = self.make(f, code::OUT_OF_RANGE, path, v, &Value::Null, text);
            self.note(n)?;
            return Ok(None);
        }
        if let Some(e) = f.enum_key.as_deref() {
            let name = match v {
                Value::String(s) => Some(m.enum_map.get(s).cloned().unwrap_or_else(|| s.clone())),
                Value::Number(n) => n
                    .as_i64()
                    .and_then(|c| self.spec.enum_name(e, c))
                    .map(str::to_owned),
                _ => None,
            };
            return match name.filter(|n| self.spec.enum_code(e, n).is_some()) {
                Some(n) => Ok(Some(Value::String(n))),
                None => {
                    let text = format!("{path}: no value of enum {e} for it; the default or the template's value is used");
                    let n = self.make(f, code::ENUM_UNMAPPED, path, v, &Value::Null, text);
                    self.note(n)?;
                    Ok(None)
                }
            };
        }
        match (v, f.ty.as_str()) {
            (Value::Number(n), _) => {
                let mut x = n
                    .as_i64()
                    .map_or_else(|| n.as_f64().unwrap_or(0.0), |i| i as f64);
                if let Some(k) = m.multiply {
                    x *= k as f64;
                } else if let Some(k) = m.multiply_param.as_ref().and_then(|p| self.factors.get(p))
                {
                    x *= *k as f64;
                }
                let r = f.range.as_ref();
                let min = r.and_then(|r| r.get("min")).and_then(Value::as_f64);
                let max = r.and_then(|r| r.get("max")).and_then(Value::as_f64);
                let clamped = x.max(min.unwrap_or(f64::MIN)).min(max.unwrap_or(f64::MAX));
                let out = Value::from(clamped as i64);
                if clamped != x {
                    let text = if f.secret {
                        format!("{path}: outside the target range (value not shown)")
                    } else {
                        format!(
                            "{path}: {} is outside the target range; {out} is used",
                            x as i64
                        )
                    };
                    let n = self.make(
                        f,
                        code::OUT_OF_RANGE,
                        path,
                        &Value::from(x as i64),
                        &out,
                        text,
                    );
                    self.note(n)?;
                }
                Ok(Some(out))
            }
            (Value::String(s), "ascii" | "utf8" | "utf16le" | "utf16be") => {
                self.text(f, m, s, path)
            }
            _ => Ok(Some(v.clone())),
        }
    }

    fn text(&mut self, f: &Field, m: &ConversionMap, s: &str, path: &str) -> Result<Option<Value>> {
        let allowed = |c: char| match f.ty.as_str() {
            "ascii" => {
                (' '..='~').contains(&c)
                    || f.char_map
                        .as_ref()
                        .is_some_and(|cm| cm.values().any(|v| v.chars().eq([c])))
            }
            "utf8" => true,
            _ => u32::from(c) <= 0xFFFF,
        };
        let filtered: String = s
            .chars()
            .filter_map(|c| {
                if allowed(c) {
                    Some(c)
                } else {
                    m.replacement.as_deref().and_then(|r| r.chars().next())
                }
            })
            .collect();
        if filtered != s {
            let text = format!("{path}: characters the target cannot hold are replaced or removed");
            let n = self.make(
                f,
                code::TEXT_CHARSET,
                path,
                &Value::from(s),
                &Value::from(filtered.clone()),
                text,
            );
            self.note(n)?;
        }
        let units = |c: char| match f.ty.as_str() {
            "utf8" => c.len_utf8(),
            "ascii" => 1,
            _ => 2,
        };
        let limit = f.chars.map_or(f.size, |n| n * units(' '));
        let mut used = 0;
        let cut: String = filtered
            .chars()
            .take_while(|&c| {
                used += units(c);
                used <= limit
            })
            .collect();
        if cut != filtered {
            let text = format!("{path}: the text is longer than the target holds and is cut");
            let n = self.make(
                f,
                code::TEXT_TRUNCATED,
                path,
                &Value::from(filtered),
                &Value::from(cut.clone()),
                text,
            );
            self.note(n)?;
        }
        Ok(Some(Value::from(cut)))
    }
}

/// The paths of the leaves of a plain document, with `[]` for the entries of a list of objects.
fn leaves(v: &Value, path: &str, out: &mut BTreeSet<String>) {
    match v {
        Value::Object(m) if !is_marker(v) => {
            for (k, x) in m {
                let hidden =
                    path.is_empty() && matches!(k.as_str(), "radio" | "pack" | "layout" | "source");
                if hidden || k == "index" || k == "unknown_hex" || k.ends_with("_tail_hex") {
                    continue;
                }
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                leaves(x, &p, out);
            }
        }
        Value::Array(a) if !a.is_empty() && a.iter().all(Value::is_object) => {
            for e in a {
                leaves(e, &format!("{path}[]"), out);
            }
        }
        _ => {
            out.insert(path.to_owned());
        }
    }
}

impl Kit {
    /// Convert `source` into a file of `target_format` of `target_pack` by the target pack's rule for the source's
    /// pack and format, built over `base`. Returns the bytes and every note of the mapping and of the build.
    /// Refused (no bytes): no rule matches, the source pack is not in the kit, or the rule refuses a note.
    pub fn convert(
        &self,
        source: &Parsed,
        target_pack: &str,
        target_format: &str,
        base: &ConvertBase,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        self.convert_with(source, target_pack, target_format, None, base)
    }

    /// Like [`Kit::convert`], but runs exactly the rule `key` of the target pack (it must convert the source's pack and
    /// format to `target_format`). A pack with several rules between the same two formats stays unambiguous.
    pub fn convert_by_key(
        &self,
        source: &Parsed,
        target_pack: &str,
        target_format: &str,
        key: &str,
        base: &ConvertBase,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        self.convert_with(source, target_pack, target_format, Some(key), base)
    }

    fn convert_with(
        &self,
        source: &Parsed,
        target_pack: &str,
        target_format: &str,
        key: Option<&str>,
        base: &ConvertBase,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        let d = source.detected();
        let names = format!("{}/{} to {target_pack}/{target_format}", d.pack, d.format);
        if self.pack(&d.pack).is_none() {
            return Err(Error::Request(format!(
                "cannot convert {names}: the source pack is not in this kit"
            )));
        }
        let tp = self.pack(target_pack).ok_or_else(|| {
            Error::Request(format!(
                "cannot convert {names}: the target pack is not in this kit"
            ))
        })?;
        let spec = tp.spec();
        let rule = spec
            .conversions
            .iter()
            .find(|r| {
                r.source.pack == d.pack
                    && r.source.format == d.format
                    && r.target == target_format
                    && key.is_none_or(|k| r.key == k)
            })
            .ok_or_else(|| Error::Request(format!("no conversion rule for {names}")))?;
        if let ConvertBase::Template(t, _) = base {
            let td = t.detected();
            if td.pack != target_pack || td.format != target_format {
                return Err(Error::Request(format!(
                    "the template is a {}/{} file, not a {target_pack}/{target_format} file",
                    td.pack, td.format
                )));
            }
        }
        let factors = rule_params(rule, base.params())?;
        let sdoc = source.export(ExportOptions {
            mode: ExportMode::Plain,
        })?;
        let mut cx = Ctx {
            spec,
            rule,
            factors,
            notes: Vec::new(),
        };
        let mut target = Map::new();
        // the entries a filter leaves out
        let mut dropped: BTreeSet<(String, usize)> = BTreeSet::new();
        for flt in &rule.filters {
            let (Some(prefix), rest) = split_path(&flt.path) else {
                continue;
            };
            let Some(Value::Array(list)) = get_path(&sdoc, prefix) else {
                continue;
            };
            for (i, e) in list.iter().enumerate() {
                if get_path(e, rest) == Some(&flt.equals) && dropped.insert((prefix.to_owned(), i))
                {
                    let text = format!("{prefix}[{i}]: left out by the filter {}", flt.path);
                    cx.note(Note::new(
                        code::ENTRY_DROPPED,
                        format!("{prefix}[{i}]"),
                        Value::Null,
                        Value::Null,
                        text,
                    ))?;
                }
            }
        }
        let mut beyond: BTreeSet<(String, usize)> = BTreeSet::new();
        let sspec = self.pack(&d.pack).map(|p| p.spec());
        for m in &rule.fields {
            let unset = sspec.and_then(|s| source_unset(s, d, &sdoc, &m.from));
            let f = spec
                .field(&m.to)
                .ok_or_else(|| Error::Spec(format!("rule {}: unknown field {}", rule.key, m.to)))?;
            match split_path(&m.from) {
                (Some(prefix), rest) => {
                    let Some(Value::Array(list)) = get_path(&sdoc, prefix) else {
                        continue;
                    };
                    let cap = capacity(spec, target_format, f);
                    for (i, e) in list.iter().enumerate() {
                        if dropped.contains(&(prefix.to_owned(), i)) {
                            continue;
                        }
                        if cap.is_some_and(|c| i >= c) {
                            if beyond.insert((prefix.to_owned(), i)) {
                                let text = format!(
                                    "{prefix}[{i}]: the target table has {} entries",
                                    cap.unwrap_or(0)
                                );
                                cx.note(Note::new(
                                    code::ENTRY_DROPPED,
                                    format!("{prefix}[{i}]"),
                                    Value::Null,
                                    Value::Null,
                                    text,
                                ))?;
                            }
                            continue;
                        }
                        let Some(v) = get_path(e, rest) else { continue };
                        if let Some(out) = cx.value(f, m, v, (&concrete(&m.to_path, i), unset))? {
                            put(&mut target, &m.to_path, Some(i), out);
                        }
                    }
                }
                (None, _) => {
                    let Some(v) = get_path(&sdoc, &m.from) else {
                        continue;
                    };
                    if let Some(out) = cx.value(f, m, v, (&m.to_path, unset))? {
                        put(&mut target, &m.to_path, None, out);
                    }
                }
            }
        }
        // the source fields no rule line maps
        let mut all = BTreeSet::new();
        leaves(&sdoc, "", &mut all);
        for p in all {
            if rule.fields.iter().any(|m| m.from == p) || rule.ignore.contains(&p) {
                continue;
            }
            let text = format!("{p}: the rule does not map this field");
            cx.note(Note::new(
                code::FIELD_MISSING,
                p,
                Value::Null,
                Value::Null,
                text,
            ))?;
        }
        let mut notes = cx.notes;
        let doc = Value::Object(target);
        let (bytes, built) = match base {
            ConvertBase::Defaults { model, params } => {
                self.build_from_defaults(target_pack, target_format, model, params, &doc)?
            }
            ConvertBase::Template(t, _) => self.merge_into_template(t, &doc)?,
        };
        notes.extend(built);
        Ok((bytes, notes))
    }
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;
