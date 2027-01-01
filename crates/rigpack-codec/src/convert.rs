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

use rigpack_spec::{
    Calculated, ConversionMap, ConversionRule, Error, Field, Operand, Result, Scale, Spec,
};

use crate::defaults::{parts, record_keys, Params};
use crate::detect::Detected;
use crate::document::{ExportMode, ExportOptions, ImportOptions, Parsed};
use crate::format::copies::derived_fields;
use crate::format::walker::{get_path, set_path};
use crate::notes::{code, Note};
use crate::options::{self, PackOptions};
use crate::pack::Kit;
use crate::secrets::is_marker;
use crate::template::merged_document;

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

/// The source field that the document path `from` names (ADR 0052): the one field at that path in the records that the
/// layout of the file `d` places, whose record keys the section of the path holds in `doc`. `None`: no such field, or
/// more than one.
fn source_field<'a>(spec: &'a Spec, d: &Detected, doc: &Value, from: &str) -> Option<&'a Field> {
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
    let first = *found.first()?;
    found.iter().all(|f| f.key == first.key).then_some(first)
}

/// The `unset_value` of the source field of `from` (ADR 0052). `None`: no such field, or it has none; the value then
/// converts as any other.
fn source_unset(spec: &Spec, d: &Detected, doc: &Value, from: &str) -> Option<i64> {
    source_field(spec, d, doc, from)?.unset_value
}

/// A note text of a rule with its placeholder `{value}` filled in. A secret value is never shown.
fn render(text: &str, v: Option<&Value>, secret: bool) -> String {
    let shown = match v {
        _ if secret => "(value not shown)".to_owned(),
        Some(Value::String(s)) => s.clone(),
        Some(x) => x.to_string(),
        None => String::new(),
    };
    text.replace("{value}", &shown)
}

/// The key of a selector value in a `sign_map`: a text as it is, an integer in decimal digits, a boolean as `true` or
/// `false`.
fn selector_key(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => n.as_i64().map(|i| i.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A number as a JSON value: a whole number as an integer (11, not 11.0).
fn number_value(x: f64) -> Value {
    if x.fract() == 0.0 && x.abs() < 9.0e15 {
        Value::from(x as i64)
    } else {
        Value::from(x)
    }
}

/// The value of target field `f` for number `x` (R5.19), and whether `x` is outside the range. The steps are the
/// scale of the field counted from its bias. A value on a step stays; one between two steps takes the nearest step at
/// or below; below the minimum it is the lowest step at or above the minimum; above the maximum it is the nearest step
/// at or below the maximum. A field of a pack type takes no steps: only its range applies.
fn fit(f: &Field, x: f64) -> (f64, bool) {
    let r = f.range.as_ref();
    let min = r.and_then(|r| r.get("min")).and_then(Value::as_f64);
    let max = r.and_then(|r| r.get("max")).and_then(Value::as_f64);
    let outside = min.is_some_and(|m| x < m) || max.is_some_and(|m| x > m);
    let numeric = matches!(f.ty.as_str(), "bits" | "bcd_le" | "bcd_be")
        || rigpack_spec::container::int_type_width(&f.ty).is_some();
    if !numeric {
        let clamped = x.max(min.unwrap_or(f64::MIN)).min(max.unwrap_or(f64::MAX));
        return (clamped, outside);
    }
    let size = match f.scale {
        Some(Scale::Int(n)) => (n as f64).abs(),
        Some(Scale::Half) => 0.5,
        None => 1.0,
    };
    let bias = f.bias.unwrap_or(0) as f64;
    let below = |v: f64| bias + ((v - bias) / size + 1e-9).floor() * size;
    let above = |v: f64| bias + ((v - bias) / size - 1e-9).ceil() * size;
    let mut v = below(x);
    if min.is_some_and(|m| v < m) {
        v = above(min.unwrap_or(v));
    }
    if max.is_some_and(|m| v > m) {
        v = below(max.unwrap_or(v));
    }
    // a value on a step is kept as it is
    if (x - v).abs() < 1e-9 {
        v = x;
    }
    (v, outside)
}

/// The integer at a source path. A path with `[]` is read in `entry`, any other in the whole document.
fn int_at(sdoc: &Value, entry: Option<&Value>, path: &str) -> Option<i64> {
    let v = match (split_path(path), entry) {
        ((Some(_), rest), Some(e)) => get_path(e, rest)?,
        _ => get_path(sdoc, path)?,
    };
    if is_marker(v) {
        return None;
    }
    v.as_i64()
}

struct Ctx<'a> {
    spec: &'a Spec,
    rule: &'a ConversionRule,
    /// The values of the rule's caller parameters.
    factors: BTreeMap<String, i64>,
    notes: Vec<Note>,
    /// The source field of the value at hand is secret: no note shows its value.
    src_secret: bool,
    /// Target list -> the places of its converted entries: the source entries that no filter, map or capacity dropped.
    kept: BTreeMap<String, BTreeSet<usize>>,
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
        if f.secret || self.src_secret {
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
                None if m.enum_fallback.is_some() => {
                    let fb = m.enum_fallback.clone().unwrap_or_default();
                    let secret = f.secret || self.src_secret;
                    let text = match &m.enum_note {
                        Some(t) => render(t, Some(v), secret),
                        None => format!("{path}: no value of enum {e} for it; {fb} is used"),
                    };
                    let to = Value::String(fb);
                    let n = self.make(f, code::ENUM_UNMAPPED, path, v, &to, text);
                    self.note(n)?;
                    Ok(Some(to))
                }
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
                self.clamp(f, x, path).map(Some)
            }
            (Value::String(s), "ascii" | "utf8" | "utf16le" | "utf16be") => {
                self.text(f, m, s, path)
            }
            _ => Ok(Some(v.clone())),
        }
    }

    /// `x` as a value on a step of the target field and inside its range (R5.19), with an out-of-range note when the
    /// value changes. The note holds the true value `x`.
    fn clamp(&mut self, f: &Field, x: f64, path: &str) -> Result<Value> {
        let (fitted, outside) = fit(f, x);
        let out = number_value(fitted);
        if fitted != x {
            let shown = number_value(x);
            let text = match (f.secret || self.src_secret, outside) {
                (true, true) => format!("{path}: outside the target range (value not shown)"),
                (true, false) => {
                    format!("{path}: between two steps of the target (value not shown)")
                }
                (false, true) => {
                    format!("{path}: {shown} is outside the target range; {out} is used")
                }
                (false, false) => {
                    format!("{path}: {shown} is between two steps of the target; {out} is used")
                }
            };
            let n = self.make(f, code::OUT_OF_RANGE, path, &shown, &out, text);
            self.note(n)?;
        }
        Ok(out)
    }

    fn text(&mut self, f: &Field, m: &ConversionMap, s: &str, path: &str) -> Result<Option<Value>> {
        // the text rule of the line: upper case, then the declared characters
        let mut ruled = s.to_owned();
        if let Some(t) = &m.text {
            if t.upper {
                ruled = ruled.to_uppercase();
            }
            if let Some(cs) = &t.charset {
                ruled.retain(|c| cs.contains(c));
            }
        }
        let by_rule = ruled != s;
        let s_in = s;
        let s = ruled.as_str();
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
        if filtered != s_in {
            let rule_text = m.text.as_ref().and_then(|t| t.note.as_deref());
            let text = match rule_text {
                Some(t) if by_rule => {
                    render(t, Some(&Value::from(s_in)), f.secret || self.src_secret)
                }
                _ if by_rule => {
                    format!("{path}: the text is changed to the characters of the rule")
                }
                _ => format!("{path}: characters the target cannot hold are replaced or removed"),
            };
            let n = self.make(
                f,
                code::TEXT_CHARSET,
                path,
                &Value::from(s_in),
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

/// One mapped list: the source entries with their target numbers and positions.
struct MappedList {
    target_list: String,
    target_key: String,
    /// The first field line from the list: it gives the capacity of the target.
    cap: Option<usize>,
    /// The target number of each accepted source entry (before the checks).
    numbers: BTreeMap<usize, i64>,
    /// Fixed entries of the target list, by number.
    fixed: Vec<(i64, Value)>,
    /// Source entry -> (position in the target list, number).
    entries: BTreeMap<usize, (usize, i64)>,
    /// Position -> fixed entry that stays.
    placed_fixed: Vec<(usize, Value)>,
}

struct Plan {
    dropped: BTreeSet<(String, usize)>,
    slots: BTreeMap<String, MappedList>,
}

/// The entries that a calculated value skips.
struct Skip<'a> {
    slots: &'a BTreeMap<String, MappedList>,
    dropped: &'a BTreeSet<(String, usize)>,
    beyond: &'a BTreeSet<(String, usize)>,
}

fn sel_at<'a>(sdoc: &'a Value, entry: Option<&'a Value>, path: &str) -> Option<&'a Value> {
    match (split_path(path), entry) {
        ((Some(_), rest), Some(e)) => get_path(e, rest),
        _ => get_path(sdoc, path),
    }
}

impl Ctx<'_> {
    /// The number maps: the target number of each source entry; an entry outside every range, and a second entry with
    /// a number that an earlier one has, is dropped with one entry-dropped note. A list the source lacks has no map.
    fn plan_lists(&mut self, sdoc: &Value, target_format: &str) -> Result<Plan> {
        let rule = self.rule;
        let mut plan = Plan {
            dropped: BTreeSet::new(),
            slots: BTreeMap::new(),
        };
        for nm in &rule.number_map {
            let Some(Value::Array(list)) = get_path(sdoc, &nm.list) else {
                continue;
            };
            let Some(target_list) = self.spec.conversion_target_list(rule, &nm.list) else {
                continue;
            };
            let prefix = format!("{}[]", nm.list);
            let cap = rule
                .fields
                .iter()
                .find(|m| m.from.starts_with(&prefix))
                .and_then(|m| self.spec.field(&m.to))
                .and_then(|f| capacity(self.spec, target_format, f));
            let fixed = rule
                .fixed_entries
                .iter()
                .filter(|e| e.list == target_list)
                .filter_map(|e| Some((e.entry.get(&nm.target_key)?.as_i64()?, e.entry.clone())))
                .collect();
            let mut ml = MappedList {
                target_list,
                target_key: nm.target_key.clone(),
                cap,
                numbers: BTreeMap::new(),
                fixed,
                entries: BTreeMap::new(),
                placed_fixed: Vec::new(),
            };
            let mut taken: BTreeSet<i64> = BTreeSet::new();
            for (i, e) in list.iter().enumerate() {
                let n = e.get(&nm.source_key).and_then(Value::as_i64);
                let target = n.and_then(|n| {
                    nm.ranges.iter().find_map(|g| {
                        let off = i128::from(n) - i128::from(g.from);
                        (0..i128::from(g.count))
                            .contains(&off)
                            .then(|| i64::try_from(i128::from(g.to) + off).ok())
                            .flatten()
                    })
                });
                let why = match target {
                    None => "is outside every range of the number map",
                    Some(t) if !taken.insert(t) => "has a target number that an earlier entry has",
                    Some(t) => {
                        ml.numbers.insert(i, t);
                        continue;
                    }
                };
                plan.dropped.insert((nm.list.clone(), i));
                let value = e.get(&nm.source_key);
                let text = match &nm.note {
                    Some(t) => render(t, value, value.is_some_and(is_marker)),
                    None => format!("{}[{i}]: the number {why}", nm.list),
                };
                self.note(Note::new(
                    code::ENTRY_DROPPED,
                    format!("{}[{i}]", nm.list),
                    Value::Null,
                    Value::Null,
                    text,
                ))?;
            }
            plan.slots.insert(nm.list.clone(), ml);
        }
        Ok(plan)
    }

    /// The positions in the target lists: the entries that the checks keep, and the fixed entries that no mapped entry
    /// replaces, in ascending order of number. A mapped entry beyond the capacity of the target is dropped.
    fn place(
        &mut self,
        slots: &mut BTreeMap<String, MappedList>,
        dropped: &mut BTreeSet<(String, usize)>,
        _target_format: &str,
    ) -> Result<()> {
        for (list, ml) in slots.iter_mut() {
            // (number, source entry or fixed entry)
            let mut rows: Vec<(i64, std::result::Result<usize, usize>)> = Vec::new();
            for (&i, &n) in &ml.numbers {
                if !dropped.contains(&(list.clone(), i)) {
                    rows.push((n, Ok(i)));
                }
            }
            for (k, (n, _)) in ml.fixed.iter().enumerate() {
                if !rows.iter().any(|(m, _)| m == n) {
                    rows.push((*n, Err(k)));
                }
            }
            rows.sort_by_key(|(n, _)| *n);
            for (pos, (n, what)) in rows.into_iter().enumerate() {
                match what {
                    Ok(i) if ml.cap.is_some_and(|c| pos >= c) => {
                        dropped.insert((list.clone(), i));
                        let text = format!(
                            "{list}[{i}]: the target table has {} entries",
                            ml.cap.unwrap_or(0)
                        );
                        self.note(Note::new(
                            code::ENTRY_DROPPED,
                            format!("{list}[{i}]"),
                            Value::Null,
                            Value::Null,
                            text,
                        ))?;
                    }
                    Ok(i) => {
                        ml.entries.insert(i, (pos, n));
                    }
                    Err(_) if ml.cap.is_some_and(|c| pos >= c) => {
                        let target = &ml.target_list;
                        let text = format!(
                            "{target}: the fixed entry {n} is beyond the target table of {} entries",
                            ml.cap.unwrap_or(0)
                        );
                        self.note(Note::new(
                            code::ENTRY_DROPPED,
                            target.clone(),
                            Value::Null,
                            Value::Null,
                            text,
                        ))?;
                    }
                    Err(k) => ml.placed_fixed.push((pos, ml.fixed[k].1.clone())),
                }
            }
        }
        Ok(())
    }

    /// A calculated integer: the first source that applies gives the value; with none, the target keeps its default or
    /// the template's value and the conversion gives a field-missing note.
    fn calculate(
        &mut self,
        c: &Calculated,
        sdoc: &Value,
        skip: &Skip,
        secret: bool,
        target: &mut Map<String, Value>,
    ) -> Result<()> {
        let f = self.spec.field(&c.to).ok_or_else(|| {
            Error::Spec(format!("rule {}: unknown field {}", self.rule.key, c.to))
        })?;
        match c.sources.first().and_then(|s| split_path(&s.from).0) {
            Some(prefix) => {
                let Some(Value::Array(list)) = get_path(sdoc, prefix) else {
                    return Ok(());
                };
                for (i, e) in list.iter().enumerate() {
                    let key = (prefix.to_owned(), i);
                    if skip.dropped.contains(&key) || skip.beyond.contains(&key) {
                        continue;
                    }
                    let at = match skip.slots.get(prefix) {
                        Some(l) => match l.entries.get(&i) {
                            Some(&(p, _)) => p,
                            None => continue,
                        },
                        None => i,
                    };
                    if let Some(l) = split_path(&c.to_path).0 {
                        self.kept.entry(l.to_owned()).or_default().insert(at);
                    }
                    let path = concrete(&c.to_path, at);
                    if let Some(v) = self.calc_one(c, f, sdoc, Some(e), &path, secret)? {
                        put(target, &c.to_path, Some(at), v);
                    }
                }
            }
            None => {
                if let Some(v) = self.calc_one(c, f, sdoc, None, &c.to_path, secret)? {
                    put(target, &c.to_path, None, v);
                }
            }
        }
        Ok(())
    }

    fn calc_one(
        &mut self,
        c: &Calculated,
        f: &Field,
        sdoc: &Value,
        entry: Option<&Value>,
        path: &str,
        secret: bool,
    ) -> Result<Option<Value>> {
        for src in &c.sources {
            let Some(a) = int_at(sdoc, entry, &src.from) else {
                continue;
            };
            let has_op = src.plus.is_some() || src.minus.is_some();
            let b = match src.plus.as_ref().or(src.minus.as_ref()) {
                Some(Operand::Number(n)) => Some(*n),
                Some(Operand::Path(p)) => int_at(sdoc, entry, p),
                None => None,
            };
            if has_op && b.is_none() {
                continue;
            }
            let minus = match &src.sign_by {
                Some(sb) => {
                    let sign = sel_at(sdoc, entry, sb)
                        .and_then(selector_key)
                        .and_then(|k| src.sign_map.get(&k));
                    match sign.map(String::as_str) {
                        Some("plus") => false,
                        Some("minus") => true,
                        _ => continue,
                    }
                }
                None => src.minus.is_some(),
            };
            let result = match (b, minus) {
                (None, _) => Some(a),
                (Some(b), false) => a.checked_add(b),
                (Some(b), true) => a.checked_sub(b),
            };
            let Some(result) = result else { continue };
            self.src_secret = secret;
            let out = self.clamp(f, result as f64, path);
            self.src_secret = false;
            return out.map(Some);
        }
        let first = c.sources.first().and_then(|s| sel_at(sdoc, entry, &s.from));
        let text = match &c.note {
            Some(t) => render(t, first, secret || first.is_some_and(is_marker)),
            None => format!("{path}: no source of the rule applies; the default or the template's value is used"),
        };
        let n = self.make(
            f,
            code::FIELD_MISSING,
            path,
            &Value::Null,
            &Value::Null,
            text,
        );
        self.note(n)?;
        Ok(None)
    }

    /// The constants of the rule: a value from the source stays; a key without one takes the constant.
    fn constants(&self, slots: &BTreeMap<String, MappedList>, target: &mut Map<String, Value>) {
        for c in &self.rule.constants {
            let (list, rest) = split_path(&c.to_path);
            match list {
                Some(prefix) => {
                    // only converted entries take the constant: the places of kept source entries, never a place
                    // that a filter or a map dropped, and never a fixed entry
                    let mut places: BTreeSet<usize> =
                        self.kept.get(prefix).cloned().unwrap_or_default();
                    for l in slots.values().filter(|l| l.target_list == prefix) {
                        places.extend(l.entries.values().map(|&(p, _)| p));
                        for (p, _) in &l.placed_fixed {
                            places.remove(p);
                        }
                    }
                    let doc = Value::Object(target.clone());
                    let list = get_path(&doc, prefix).and_then(Value::as_array);
                    let missing: Vec<usize> = places
                        .into_iter()
                        .filter(|&i| {
                            !list
                                .and_then(|l| l.get(i))
                                .and_then(|e| get_path(e, rest))
                                .is_some()
                        })
                        .collect();
                    for i in missing {
                        put(target, &c.to_path, Some(i), c.value.clone());
                    }
                }
                None => {
                    if get_path(&Value::Object(target.clone()), &c.to_path).is_none() {
                        put(target, &c.to_path, None, c.value.clone());
                    }
                }
            }
        }
    }

    /// The target numbers of the mapped entries, and the fixed entries that stay, at their positions.
    fn numbers_and_fixed(
        &self,
        slots: &BTreeMap<String, MappedList>,
        target: &mut Map<String, Value>,
    ) {
        for ml in slots.values() {
            for &(pos, n) in ml.entries.values() {
                let path = format!("{}[].{}", ml.target_list, ml.target_key);
                put(target, &path, Some(pos), Value::from(n));
            }
            for (pos, entry) in &ml.placed_fixed {
                if let Value::Object(m) = entry {
                    for (k, v) in m {
                        let path = format!("{}[].{k}", ml.target_list);
                        put(target, &path, Some(*pos), v.clone());
                    }
                }
            }
        }
    }

    /// The source paths that the new parts of the rule read.
    fn used_paths(&self) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for n in &self.rule.number_map {
            out.insert(format!("{}[].{}", n.list, n.source_key));
        }
        for c in &self.rule.calculated {
            for s in &c.sources {
                out.insert(s.from.clone());
                out.extend(s.sign_by.clone());
                for o in [&s.plus, &s.minus].into_iter().flatten() {
                    if let Operand::Path(p) = o {
                        out.insert(p.clone());
                    }
                }
            }
        }
        out
    }

    /// Over a template, a mapped list replaces the template's list as a whole: every key of an entry that the rule gives
    /// no value takes the default of its target field, with a defaulted note, and never the template's value.
    fn fill_mapped(
        &mut self,
        target: &mut Map<String, Value>,
        lists: &[String],
        caps: &BTreeMap<String, usize>,
        template: &Parsed,
        params: &Params,
    ) -> Result<()> {
        if lists.is_empty() {
            return Ok(());
        }
        let tdoc = template.export(ExportOptions {
            mode: ExportMode::Lossless,
        })?;
        let mut notes: BTreeMap<String, Note> = BTreeMap::new();
        for list in lists {
            let keys: Vec<String> = match get_path(&tdoc, list).and_then(|l| l.get(0)) {
                Some(Value::Object(m)) => m
                    .keys()
                    .filter(|k| !matches!(k.as_str(), "unknown_hex") && !k.ends_with("_tail_hex"))
                    .cloned()
                    .collect(),
                _ => Vec::new(),
            };
            // the fields of the record of this list, never those of another counted list
            let list_fields: Vec<&Field> = self
                .spec
                .conversion_list_fields(self.rule, list)
                .into_iter()
                .filter(|f| !f.derived)
                .collect();
            // a mapped list that kept no entry (all dropped, or an empty source list) still replaces the template's
            // list, at its own place in the document
            let Some(entries) = list_at(target, list) else {
                continue;
            };
            // a list of a fixed count has all its entries: the entries after the mapped ones hold only defaults
            while caps.get(list).is_some_and(|&c| entries.len() < c) {
                entries.push(Value::Object(Map::new()));
            }
            for (pos, entry) in entries.iter_mut().enumerate() {
                let Value::Object(e) = entry else { continue };
                for k in &keys {
                    if e.contains_key(k) {
                        continue;
                    }
                    if k == "index" {
                        e.insert(k.clone(), Value::from(pos));
                        continue;
                    }
                    let Some(&f) = list_fields.iter().find(|f| f.doc_key.as_deref() == Some(k))
                    else {
                        continue;
                    };
                    let (v, text) = match (&f.default, &f.default_param) {
                        (Some(v), _) => (
                            v.clone(),
                            format!("{}: the default of the spec is used", f.key),
                        ),
                        (None, Some(p)) => match params.get(p) {
                            Some(v) => (v.clone(), format!("{}: the parameter {p} is used", f.key)),
                            None => {
                                return Err(Error::Request(format!(
                                    "conversion rule {}: the parameter {p:?} is not given (default_param of field {})",
                                    self.rule.key, f.key
                                )))
                            }
                        },
                        (None, None) => {
                            return Err(Error::Request(format!(
                                "conversion rule {}: the target field {} has no default and the rule gives no value for it in a mapped entry",
                                self.rule.key, f.key
                            )))
                        }
                    };
                    let note = if f.secret {
                        Note::secret(code::DEFAULTED, &f.key, text)
                    } else {
                        Note::new(code::DEFAULTED, &f.key, Value::Null, v.clone(), text)
                    };
                    notes.insert(f.key.clone(), note);
                    e.insert(k.clone(), v);
                }
            }
        }
        self.notes.extend(notes.into_values());
        Ok(())
    }
}

/// The list at the dotted `path` of `m`; objects and the list are made when they are missing.
fn list_at<'a>(m: &'a mut Map<String, Value>, path: &str) -> Option<&'a mut Vec<Value>> {
    let parts: Vec<&str> = path.split('.').collect();
    let mut cur = m;
    for (n, part) in parts.iter().enumerate() {
        let last = n + 1 == parts.len();
        let slot = cur.entry((*part).to_owned()).or_insert_with(|| {
            if last {
                Value::Array(Vec::new())
            } else {
                Value::Object(Map::new())
            }
        });
        if last {
            if !slot.is_array() {
                *slot = Value::Array(Vec::new());
            }
            return slot.as_array_mut();
        }
        if !slot.is_object() {
            *slot = Value::Object(Map::new());
        }
        cur = slot.as_object_mut()?;
    }
    None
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

    /// Like [`Kit::convert_by_key`] (`key` is optional), with the options of the target pack (ADR 0047). They are
    /// checked as an export and an import check them and reach the build from defaults and the merge into a template.
    /// [`Kit::convert`] and [`Kit::convert_by_key`] use the defaults of the target pack.
    pub fn convert_with_options(
        &self,
        source: &Parsed,
        target_pack: &str,
        target_format: &str,
        key: Option<&str>,
        base: &ConvertBase,
        given: &PackOptions,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        self.convert_inner(source, target_pack, target_format, key, base, given)
    }

    fn convert_with(
        &self,
        source: &Parsed,
        target_pack: &str,
        target_format: &str,
        key: Option<&str>,
        base: &ConvertBase,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        self.convert_inner(
            source,
            target_pack,
            target_format,
            key,
            base,
            &PackOptions::new(),
        )
    }

    fn convert_inner(
        &self,
        source: &Parsed,
        target_pack: &str,
        target_format: &str,
        key: Option<&str>,
        base: &ConvertBase,
        given: &PackOptions,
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
        // the options are checked first: an unknown name or value is a request error that names the option
        let resolved = options::resolve(tp.id(), tp.options(), given)?;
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
        let sspec = self.pack(&d.pack).map(|p| p.spec());
        let mut cx = Ctx {
            spec,
            rule,
            factors,
            notes: Vec::new(),
            src_secret: false,
            kept: BTreeMap::new(),
        };
        let mut target = Map::new();
        let plan = cx.plan_lists(&sdoc, target_format)?;
        let mut dropped = plan.dropped;
        let mut slots = plan.slots;
        // the entries a filter leaves out
        for flt in &rule.filters {
            let (Some(prefix), rest) = split_path(&flt.path) else {
                continue;
            };
            let Some(Value::Array(list)) = get_path(&sdoc, prefix) else {
                continue;
            };
            let secret = sspec
                .and_then(|s| source_field(s, d, &sdoc, &flt.path))
                .is_some_and(|f| f.secret);
            for (i, e) in list.iter().enumerate() {
                let v = get_path(e, rest);
                let drop = if let Some(eq) = &flt.equals {
                    v == Some(eq)
                } else {
                    let int = v.and_then(Value::as_i64);
                    let in_range = int.is_some_and(|n| {
                        flt.min.is_none_or(|m| n >= m) && flt.max.is_none_or(|m| n <= m)
                    });
                    let listed = flt
                        .accept
                        .as_ref()
                        .is_none_or(|a| v.is_some_and(|v| a.contains(v)));
                    if flt.accept.is_some() {
                        !listed
                    } else {
                        !in_range
                    }
                };
                if drop && dropped.insert((prefix.to_owned(), i)) {
                    let text = match &flt.note {
                        Some(t) => render(t, v, secret || v.is_some_and(is_marker)),
                        None => format!("{prefix}[{i}]: left out by the filter {}", flt.path),
                    };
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
        // the positions of the mapped entries in the target lists, after the checks
        cx.place(&mut slots, &mut dropped, target_format)?;
        let mut beyond: BTreeSet<(String, usize)> = BTreeSet::new();
        for m in &rule.fields {
            let unset = sspec.and_then(|s| source_unset(s, d, &sdoc, &m.from));
            let f = spec
                .field(&m.to)
                .ok_or_else(|| Error::Spec(format!("rule {}: unknown field {}", rule.key, m.to)))?;
            cx.src_secret = sspec
                .and_then(|s| source_field(s, d, &sdoc, &m.from))
                .is_some_and(|f| f.secret);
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
                        let at = match slots.get(prefix) {
                            Some(l) => match l.entries.get(&i) {
                                Some(&(p, _)) => p,
                                None => continue,
                            },
                            None => {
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
                                i
                            }
                        };
                        if let Some(l) = split_path(&m.to_path).0 {
                            cx.kept.entry(l.to_owned()).or_default().insert(at);
                        }
                        let Some(v) = get_path(e, rest) else { continue };
                        if let Some(out) = cx.value(f, m, v, (&concrete(&m.to_path, at), unset))? {
                            put(&mut target, &m.to_path, Some(at), out);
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
        cx.src_secret = false;
        for c in &rule.calculated {
            let secret = sspec.is_some_and(|s| {
                c.sources
                    .iter()
                    .any(|x| source_field(s, d, &sdoc, &x.from).is_some_and(|f| f.secret))
            });
            let skip = Skip {
                slots: &slots,
                dropped: &dropped,
                beyond: &beyond,
            };
            cx.calculate(c, &sdoc, &skip, secret, &mut target)?;
        }
        cx.constants(&slots, &mut target);
        cx.numbers_and_fixed(&slots, &mut target);
        // the source fields no rule line maps
        let mut all = BTreeSet::new();
        leaves(&sdoc, "", &mut all);
        let used = cx.used_paths();
        for p in all {
            if rule.fields.iter().any(|m| m.from == p)
                || rule.ignore.contains(&p)
                || used.contains(&p)
            {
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
        let replaced: Vec<String> = slots.values().map(|l| l.target_list.clone()).collect();
        let caps: BTreeMap<String, usize> = slots
            .values()
            .filter_map(|l| Some((l.target_list.clone(), l.cap?)))
            .collect();
        let mut notes = cx.notes;
        let built = match base {
            ConvertBase::Defaults { model, params } => {
                let doc = Value::Object(target);
                self.build_from_defaults_with(
                    target_pack,
                    target_format,
                    model,
                    params,
                    &doc,
                    given,
                )?
            }
            ConvertBase::Template(t, params) => {
                let mut cx2 = Ctx {
                    spec,
                    rule,
                    factors: BTreeMap::new(),
                    notes: Vec::new(),
                    src_secret: false,
                    kept: BTreeMap::new(),
                };
                cx2.fill_mapped(&mut target, &replaced, &caps, t, params)?;
                notes.extend(cx2.notes);
                let doc = Value::Object(target);
                let (p, f) = self.format_of(t)?;
                let mut merged = merged_document(p.spec(), t, &doc)?;
                // a mapped list replaces the template's list as a whole
                for list in &replaced {
                    if let (Some(v), Some(m)) = (get_path(&doc, list), merged.as_object_mut()) {
                        set_path(m, list, v.clone());
                    }
                }
                let import = ImportOptions {
                    options: resolved,
                    ..ImportOptions::default()
                };
                f.import_with_notes(&merged, &import, None)?
            }
        };
        let (bytes, built) = built;
        notes.extend(built);
        Ok((bytes, notes))
    }
}

#[cfg(test)]
#[path = "convert_tests.rs"]
mod tests;
