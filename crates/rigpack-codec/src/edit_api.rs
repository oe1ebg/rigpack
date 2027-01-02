//! The edit API of the shells (ADR 0030, delivery step 1): six sans-IO functions over a parsed file and its pack's
//! dictionary. `channel_lists`, `channels_get`, `channels_set`, `channels_delete`, `settings_get` and `settings_set`
//! give a UI the data of a grid and a form, and change a document without a second copy of the rules.
//!
//! * A list is a table of the dictionary (`tables` of `fields.json`). Its entries are named by the table's identity:
//!   a slot, a position or an id (`slot` in these functions).
//! * A setting is a field of the document's `settings` section.
//! * A delete, and a set that creates an entry, go through [`Kit::edit`] (ADR 0016), so that references are
//!   renumbered and derived values are recomputed. A set on a live entry changes its fields in place, recomputes the
//!   derived values and builds the file again with the secrets of the original.
//! * A refusal by the dictionary's rules (a dangling reference, a full table, `min_live`) is a result with
//!   `applied: false`, findings and no document. An invalid request (an unknown or read-only key, a value of another
//!   JSON kind, outside the choices or the range) is an [`Error::Request`]. No message holds a value of the document.
//!
//! The module names no radio, list, setting or model: everything comes from the pack's compiled spec. The input is
//! never changed.

use std::collections::BTreeSet;

use serde::Serialize;
use serde_json::{Map, Value};

use rigpack_spec::{
    AttributeDef, DisplayFormat, Error, Field, Identity, OnDelete, RefDef, Result, Spec, TableDef,
};

use crate::attributes;
use crate::check::{codes, Finding, Severity};
use crate::dependencies::{self, AppliedEffect, ConditionInfo, EffectInfo};
use crate::document::{Document, ExportOptions, ImportOptions, Parsed};
use crate::edit::{id_key_refusal, Edit, EditOutcome, Engine, Locator};
use crate::edit_limits::{file_capacity, Change};
use crate::format::walker::{get_path, set_path};
use crate::pack::{Kit, Pack};
use crate::secrets::SecretsSource;
use crate::tag;

pub use crate::edit_limits::ListLimits;

/// A list (a table of the dictionary).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelList {
    /// The key of the table.
    pub list: String,
    /// The document path of the list.
    pub path: String,
    /// What names an entry: `slot`, `position` or `id`.
    pub address: String,
    /// The number of entries of a slot table; `None` when it is known only at run time.
    pub fixed_size: Option<usize>,
    /// Whether `channels_set` can add an entry.
    pub create: bool,
    /// Whether `channels_delete` can remove an entry.
    pub delete: bool,
    /// The limits that hold for every file of the pack (ADR 0046).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<ListLimits>,
}

/// The dictionary data of one field: what a grid column or a form control needs.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FieldInfo {
    pub key: String,
    #[serde(rename = "type")]
    pub ty: String,
    pub choices: Option<Vec<String>>,
    pub range: Option<Value>,
    pub unit: Option<String>,
    pub read_only: bool,
    /// Whether the field can be set (schema 0.1.12, ADR 0033): false for a read-only field and, for a setting, while
    /// its condition does not hold. A grid column is editable unless it is read-only; the entries that lock a field are
    /// listed by `channels_get` in `locked`.
    pub editable: bool,
    /// The document key of the condition field that blocks the field (`None` when it is editable).
    pub blocked_by: Option<String>,
    /// The declared condition of the field (dictionary data).
    pub condition: Option<ConditionInfo>,
    /// The declared side effects of a change of the field (dictionary data).
    pub effects: Vec<EffectInfo>,
    /// Presentation data (schema 1.1.0, ADR 0043): each key is present only when the field declares it. None of them
    /// changes a value, a built byte, a check result or an edit result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_unit: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub display_format: Option<DisplayFormat>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub order: Option<i64>,
    /// The limits of a member list (ADR 0046).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<ListLimits>,
    /// The references of the field (ADR 0046): what a picker needs to offer the targets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub references: Option<Vec<ReferenceInfo>>,
}

/// One reference of a column or a setting (`column_reference` of `cli_results`). Keys are document keys.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReferenceInfo {
    /// The list that holds the targets.
    pub list: String,
    /// The stored value that names a target is its address in the list plus this number.
    pub base: i64,
    /// The values that name no target.
    pub none: Vec<i64>,
    /// Values that name no entry and have a meaning of their own.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub keep: Vec<i64>,
    /// A list of member records: the key of the reference in a member.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_key: Option<String>,
    /// The tag value under which the reference applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tag: Option<TagInfo>,
    /// The key of the target entry's name.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name_key: Option<String>,
    /// The key of the target entry's substitute, shown when the name is empty (ADR 0048).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub substitute_key: Option<String>,
    /// The conditions a target must meet to be set.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub eligible: Vec<ConditionInfo>,
}

/// The tag of a reference.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TagInfo {
    pub key: String,
    pub value: Value,
}

/// The references of the field `f` at the document path pattern `path`, in dictionary order.
fn reference_infos(spec: &Spec, f: &Field, path: &str) -> Option<Vec<ReferenceInfo>> {
    let doc_key = |key: &str| spec.field(key).and_then(|f| f.doc_key.clone());
    let lists = spec.member_lists();
    let mut out = Vec::new();
    for r in &spec.references {
        let target_key = lists
            .iter()
            .find(|l| l.reference.key == r.key && l.field.key == f.key && l.path == path)
            .and_then(|l| l.target)
            .and_then(|t| t.doc_key.clone());
        if target_key.is_none() && !(r.field == f.key && r.path == path) {
            continue;
        }
        let Some(t) = spec.table(&r.table) else {
            continue;
        };
        out.push(ReferenceInfo {
            list: r.table.clone(),
            base: base(t, r),
            none: r.none.clone(),
            keep: r.keep.clone(),
            target_key,
            tag: r.tag.as_ref().and_then(|t| {
                Some(TagInfo {
                    key: name_of(spec, spec.field(&t.field)?)?.to_string(),
                    value: tag::document_value(spec, &t.field, t.value)?,
                })
            }),
            name_key: t
                .name
                .as_ref()
                .map(|n| n.field.as_str())
                .or(r.name_field.as_deref())
                .and_then(doc_key),
            substitute_key: t
                .name
                .as_ref()
                .and_then(|n| n.substitute.as_deref())
                .and_then(doc_key),
            eligible: r
                .eligible
                .iter()
                .filter_map(|c| {
                    Some(ConditionInfo {
                        field: doc_key(&c.field)?,
                        comparison: (&c.comparison).into(),
                    })
                })
                .collect(),
        });
    }
    (!out.is_empty()).then_some(out)
}

/// An entry field that its condition locks.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Locked {
    pub slot: i64,
    pub key: String,
    /// The document key of the condition field.
    pub blocked_by: String,
}

/// A setting: its field data and its value.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingInfo {
    #[serde(flatten)]
    pub field: FieldInfo,
    pub value: Value,
}

/// The result of [`channels_get`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ChannelsGet {
    pub pack: String,
    pub list: String,
    pub count: usize,
    pub columns: Vec<FieldInfo>,
    pub entries: Vec<Value>,
    /// The fields of the live entries that their condition locks.
    pub locked: Vec<Locked>,
    /// The limits of the list in this file (ADR 0046).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limits: Option<ListLimits>,
}

/// The result of [`settings_get`].
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SettingsGet {
    pub pack: String,
    pub setting: Option<String>,
    pub settings: Vec<SettingInfo>,
}

/// What an edit gave: a new document and its bytes, or the findings that refused it.
#[derive(Debug, Clone, Serialize)]
pub struct Outcome {
    pub applied: bool,
    pub findings: Vec<Finding>,
    pub document: Option<Document>,
    /// The file built from the document (not part of the JSON form: a shell hands it over as bytes).
    #[serde(skip)]
    pub bytes: Option<Vec<u8>>,
}

impl Outcome {
    fn refused(findings: Vec<Finding>) -> Outcome {
        Outcome {
            applied: false,
            findings,
            document: None,
            bytes: None,
        }
    }

    fn done(document: Document, bytes: Vec<u8>) -> Outcome {
        Outcome {
            applied: true,
            findings: Vec::new(),
            document: Some(document),
            bytes: Some(bytes),
        }
    }
}

/// The result of [`channels_set`].
#[derive(Debug, Clone, Serialize)]
pub struct ChannelsSet {
    pub list: String,
    pub slot: i64,
    pub created: bool,
    /// The keys whose value changed (a created entry: all its keys).
    pub changed: Vec<String>,
    /// The side effects that the edit applied.
    pub effects: Vec<AppliedEffect>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The result of [`channels_add`].
#[derive(Debug, Clone, Serialize)]
pub struct ChannelsAdd {
    pub list: String,
    /// The entry that was added, named as `channels_get` names it (`None` when refused).
    pub slot: Option<i64>,
    /// The keys of the new entry (empty when refused).
    pub changed: Vec<String>,
    pub effects: Vec<AppliedEffect>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The result of [`channels_duplicate`].
#[derive(Debug, Clone, Serialize)]
pub struct ChannelsDuplicate {
    pub list: String,
    /// The source entry, as named in the call.
    pub from: i64,
    /// The copy (`None` when refused).
    pub slot: Option<i64>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The result of [`channels_move`].
#[derive(Debug, Clone, Serialize)]
pub struct ChannelsMove {
    pub list: String,
    pub from: i64,
    pub to: i64,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// What one item of [`channels_set_many`] changed.
#[derive(Debug, Clone, Serialize)]
pub struct SetManyEntry {
    pub slot: i64,
    pub changed: Vec<String>,
    pub effects: Vec<AppliedEffect>,
}

/// The result of [`channels_set_many`].
#[derive(Debug, Clone, Serialize)]
pub struct ChannelsSetMany {
    pub list: String,
    /// One element per item, in the order of the call (empty when refused).
    pub entries: Vec<SetManyEntry>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The result of [`channels_delete`].
#[derive(Debug, Clone, Serialize)]
pub struct ChannelsDelete {
    pub list: String,
    /// How many entries were removed (0 when refused).
    pub removed: usize,
    pub slots: Vec<i64>,
    /// The dependency effects of the referrers that the delete cleared (empty when refused or when nothing was cleared).
    pub effects: Vec<AppliedEffect>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

/// The result of [`settings_set`].
#[derive(Debug, Clone, Serialize)]
pub struct SettingsSet {
    pub setting: String,
    pub old: Value,
    pub new: Value,
    /// The side effects that the edit applied.
    pub effects: Vec<AppliedEffect>,
    #[serde(flatten)]
    pub outcome: Outcome,
}

// ---------------------------------------------------------------------------------------------- helpers

fn request(msg: impl Into<String>) -> Error {
    Error::Request(msg.into())
}

fn address(t: &TableDef) -> &'static str {
    match t.identity {
        Identity::Slot => "slot",
        Identity::Position => "position",
        Identity::Id => "id",
    }
}

fn table_of<'a>(spec: &'a Spec, list: &str) -> Result<&'a TableDef> {
    spec.table(list).ok_or_else(|| {
        request(format!(
            "unknown list {list:?}; the known lists are: {}",
            spec.tables
                .iter()
                .map(|t| t.key.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })
}

fn pack_of(kit: &Kit, parsed: &Parsed) -> Result<&'static dyn Pack> {
    Ok(kit.format_of(parsed)?.0)
}

fn dotted<'a>(doc: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.')
        .try_fold(doc, |cur, seg| cur.as_object()?.get(seg))
}

/// The value that `entry` holds at the document key `key`. A dotted key (`a.b`) nests in a document.
pub(crate) fn held<'a>(entry: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    match key.split_once('.') {
        None => entry.get(key),
        Some((head, rest)) => get_path(entry.get(head)?, rest),
    }
}

/// The values of a call (by document key) in the form of a document entry: dotted keys nest.
fn nested(values: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    // a whole object goes in first, so that a dotted key sets its value inside it
    for dotted_keys in [false, true] {
        for (k, v) in values
            .iter()
            .filter(|(k, _)| k.contains('.') == dotted_keys)
        {
            set_path(&mut out, k, v.clone());
        }
    }
    out
}

fn entries<'a>(t: &TableDef, doc: &'a Value) -> Result<&'a Vec<Value>> {
    dotted(doc, &t.path)
        .and_then(Value::as_array)
        .ok_or_else(|| request(format!("list {}: the document has no such list", t.key)))
}

fn live_slots(t: &TableDef, doc: &Value) -> Vec<i64> {
    t.live
        .as_deref()
        .and_then(|p| dotted(doc, p))
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

/// A place number as an index: None for a negative number or one that does not fit `usize`. The only conversion of
/// a signed 64-bit place to an index in the edit API.
pub(crate) fn index_of(n: i64) -> Option<usize> {
    usize::try_from(n).ok()
}

fn id_key(spec: &Spec, t: &TableDef) -> Option<String> {
    if let Some(k) = &t.id_key {
        return Some(k.key.clone());
    }
    t.id_field
        .as_deref()
        .and_then(|k| spec.field(k))
        .and_then(|f| f.doc_key.clone())
}

/// `values` without the number of an entry of a list with an `id_key`: the number is no field of the record. A number
/// that is no integer is a request error.
fn without_number(t: &TableDef, values: &Map<String, Value>) -> Result<Map<String, Value>> {
    let mut out = values.clone();
    if let Some(k) = &t.id_key {
        if let Some(v) = out.remove(&k.key) {
            if v.as_i64().is_none() {
                return Err(request(format!("list {}: {} is no integer", t.key, k.key)));
            }
        }
    }
    Ok(out)
}

/// The live entries of a table: (index in the list, the key that names it).
pub(crate) fn live_entries(spec: &Spec, t: &TableDef, doc: &Value) -> Result<Vec<(usize, i64)>> {
    let all = entries(t, doc)?;
    Ok(match t.identity {
        Identity::Slot => {
            let mut live: Vec<i64> = live_slots(t, doc)
                .into_iter()
                .filter(|&s| index_of(s).is_some_and(|i| i < all.len()))
                .collect();
            live.sort_unstable();
            live.dedup();
            live.into_iter().map(|s| (s as usize, s)).collect()
        }
        Identity::Position => (0..all.len()).map(|i| (i, i as i64)).collect(),
        Identity::Id => {
            let k = id_key(spec, t).unwrap_or_default();
            all.iter()
                .enumerate()
                .filter_map(|(i, e)| Some((i, e.get(&k)?.as_i64()?)))
                .collect()
        }
    })
}

fn derived_fields(spec: &Spec) -> BTreeSet<&str> {
    let mut out = BTreeSet::new();
    for d in &spec.derived {
        out.insert(d.field.as_str());
        for c in &d.classes {
            out.insert(c.field.as_str());
        }
        if let Some(a) = &d.any {
            out.insert(a.field.as_str());
        }
    }
    out
}

fn field_info(spec: &Spec, f: &Field, derived: &BTreeSet<&str>) -> FieldInfo {
    let en = f.enum_key.as_deref().and_then(|k| spec.enumeration(k));
    FieldInfo {
        key: f.doc_key.clone().unwrap_or_else(|| f.key.clone()),
        ty: f.ty.clone(),
        choices: en.map(|e| e.values.iter().map(|v| v.name.clone()).collect()),
        range: f.range.clone(),
        unit: f.unit.clone().or_else(|| en.and_then(|e| e.unit.clone())),
        read_only: f.derived || derived.contains(f.key.as_str()),
        editable: !(f.derived || derived.contains(f.key.as_str())),
        blocked_by: None,
        condition: dependencies::condition_info(spec, f),
        effects: dependencies::effect_infos(spec, f),
        label: f.label.clone(),
        display_unit: f.display_unit.clone(),
        display_format: f.display_format.clone(),
        group: f.group.clone(),
        order: f.order,
        limits: is_member_list(spec, f)
            .then(|| ListLimits::new(f.count, f.min_members.as_ref().map(|m| m.count)))
            .flatten(),
        references: None,
    }
}

fn is_member_list(spec: &Spec, f: &Field) -> bool {
    spec.member_lists().iter().any(|l| l.field.key == f.key)
}

/// The fields of a record that the document names, once per document key, in dictionary order.
fn record_fields<'a>(spec: &'a Spec, record: &'a str) -> Vec<&'a Field> {
    let mut seen = BTreeSet::new();
    spec.fields_of(record)
        .filter(|f| f.doc_key.as_deref().is_some_and(|k| seen.insert(k)))
        .collect()
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Whether `f` is the seed field of a mask (schema 0.1.13).
fn is_seed(spec: &Spec, f: &Field) -> bool {
    spec.masks.iter().any(|m| m.seed == f.key)
}

/// The name of a field in the document: its doc_key without a leading `settings.` for a field of a settings record,
/// the full doc_key for any other field (ADR 0057). `settings.level` and `level` name the same setting `level`;
/// `settings.audio.level` and `audio.level` name `audio.level`.
pub(crate) fn name_of<'a>(spec: &Spec, f: &'a Field) -> Option<&'a str> {
    spec.doc_name(f)
}

/// The field of the document's `settings` section named `key`.
pub(crate) fn setting_field<'a>(spec: &'a Spec, key: &str) -> Option<&'a Field> {
    let table_records: Vec<&str> = spec.tables.iter().map(|t| t.record.as_str()).collect();
    let mut hits = spec
        .fields
        .iter()
        .filter(|f| name_of(spec, f) == Some(key) && !table_records.contains(&f.record.as_str()));
    let first = hits.next()?;
    let own = |f: &&Field| f.record.rsplit('.').next() == Some("settings");
    Some(
        std::iter::once(first)
            .chain(hits)
            .find(|f| own(f))
            .unwrap_or(first),
    )
}

/// One value (or each element of a list) against the choices and the range of its field.
fn check_value(spec: &Spec, f: &Field, key: &str, v: &Value) -> Result<()> {
    let elements: Vec<&Value> = match v {
        Value::Array(a) => a.iter().collect(),
        other => vec![other],
    };
    for e in elements {
        if let Some(en) = f.enum_key.as_deref().and_then(|k| spec.enumeration(k)) {
            let ok = match e {
                Value::String(s) => en.values.iter().any(|x| &x.name == s),
                Value::Number(n) => n.as_i64().is_some_and(|c| en.raw_values.contains(&c)),
                _ => false,
            };
            if !ok {
                return Err(request(format!(
                    "{key}: not one of the choices: {}",
                    en.values
                        .iter()
                        .map(|x| x.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )));
            }
        } else if let (Some(r), Some(n)) = (&f.range, e.as_f64()) {
            let lo = r.get("min").and_then(Value::as_f64);
            let hi = r.get("max").and_then(Value::as_f64);
            if !f.in_range_or_unset(n, false) {
                let show = |x: Option<f64>| x.map_or("-".to_owned(), |x| x.to_string());
                return Err(request(format!(
                    "{key}: outside the range {} to {}",
                    show(lo),
                    show(hi)
                )));
            }
        }
    }
    Ok(())
}

/// A set of `values` into the fields of `record`: every key a writable field, of the kind of the old value (when
/// there is one), inside the choices and the range.
fn validate(
    spec: &Spec,
    record: &str,
    values: &Map<String, Value>,
    old: Option<&Value>,
    derived: &BTreeSet<&str>,
) -> Result<()> {
    for (k, v) in values {
        let f = spec
            .fields_of(record)
            .find(|f| f.doc_key.as_deref() == Some(k.as_str()))
            .ok_or_else(|| request(format!("unknown key {k:?}")))?;
        if field_info(spec, f, derived).read_only {
            return Err(request(format!("{k}: the key is read-only")));
        }
        if let Some(o) = old.and_then(Value::as_object).and_then(|o| held(o, k)) {
            // a tag may give or take the name of a reference: the value is then an object or a bare integer
            let by_tag = spec
                .references
                .iter()
                .any(|r| r.field == f.key && r.tag.is_some() && r.name_field.is_some())
                && [kind(o), kind(v)].contains(&"object")
                && (o.is_i64() || v.is_i64());
            if !o.is_null() && kind(o) != kind(v) && !by_tag {
                return Err(request(format!(
                    "{k}: expected a value of kind {}, got {}",
                    kind(o),
                    kind(v)
                )));
            }
        }
        check_value(spec, f, k, v)?;
    }
    Ok(())
}

fn finding(spec: &Spec, code: &str, rule: &str, at: (usize, String), message: String) -> Finding {
    let severity = spec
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

/// One finding per changed field whose condition does not hold on the record `next`. The message names the field and
/// the condition field, never a value.
#[allow(clippy::too_many_arguments)]
fn not_editable(
    spec: &Spec,
    loc: &Locator,
    record: &str,
    element: usize,
    path: &str,
    changed: &[String],
    next: &Map<String, Value>,
) -> Vec<Finding> {
    let mut out = Vec::new();
    for k in changed {
        let Some(b) = dependencies::blocked_by(spec, record, k, next) else {
            continue;
        };
        let at = spec
            .fields_of(record)
            .find(|f| name_of(spec, f) == Some(k.as_str()))
            .and_then(|f| loc.field(record, element, f.offset))
            .unwrap_or((0, String::new()));
        let mut fi = finding(
            spec,
            codes::FIELD_NOT_EDITABLE,
            &b.rule,
            at,
            format!(
                "{path}.{k} is not editable: the condition on {} does not hold",
                b.by
            ),
        );
        fi.path = Some(format!("{path}.{k}"));
        out.push(fi);
    }
    out
}

/// The integers that a value of a reference holds: a number, `{index, name}`, or a list of them.
fn named_by(v: &Value) -> Vec<i64> {
    let one = |v: &Value| v.as_i64().or_else(|| v.get("index")?.as_i64());
    match v {
        Value::Array(a) => a.iter().filter_map(one).collect(),
        other => one(other).into_iter().collect(),
    }
}

/// Whether `n` is a value of `r` that names no live entry of its table.
fn names_no_live_entry(spec: &Spec, doc: &Value, r: &RefDef, n: i64) -> Result<bool> {
    if r.none.contains(&n) || r.keep.contains(&n) {
        return Ok(false);
    }
    let target = table_of(spec, &r.table)?;
    let key = n - base(target, r);
    Ok(!live_entries(spec, target, doc)?
        .iter()
        .any(|(_, k)| *k == key))
}

/// Whether the concrete document path `path` is one of the pattern.
fn matches_pattern(pattern: &str, path: &str) -> bool {
    pattern.split('.').count() == path.split('.').count()
        && pattern
            .split('.')
            .zip(path.split('.'))
            .all(|(p, c)| p == "*" || p == c)
}

/// The values that name no live entry of the table a reference points to, the targets of member records included. A
/// member record whose tag chooses a table and that has no target is a request error.
/// `element` is the index of the entry that holds the value in its record's region, `path` the document path of the
/// entry (or of the settings section), `resulting` the entry as the edit leaves it: its tags choose the tables.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dangling(
    spec: &Spec,
    doc: &Value,
    loc: &Locator,
    record: &str,
    element: usize,
    path: &str,
    values: &Map<String, Value>,
    resulting: &Map<String, Value>,
) -> Result<Vec<Finding>> {
    let mut out = Vec::new();
    let holder = Value::Object(resulting.clone());
    for (k, v) in values {
        let Some(f) = spec
            .fields_of(record)
            .find(|f| name_of(spec, f) == Some(k.as_str()))
        else {
            continue;
        };
        let at = || {
            loc.field(record, element, f.offset)
                .unwrap_or((0, String::new()))
        };
        let here = format!("{path}.{k}");
        let report = |r: &RefDef, out: &mut Vec<Finding>| {
            let mut fi = finding(
                spec,
                codes::DANGLING_REFERENCE,
                &r.key,
                at(),
                format!("{here} names an entry that is not live in list {}", r.table),
            );
            fi.path = Some(here.clone());
            out.push(fi);
        };
        for r in spec
            .references
            .iter()
            .filter(|r| r.field == f.key && (r.tag.is_none() || matches_pattern(&r.path, &here)))
        {
            if !tag::applies(spec, r, Some(&holder)) {
                continue;
            }
            for n in named_by(v) {
                if names_no_live_entry(spec, doc, r, n)? {
                    report(r, &mut out);
                    break;
                }
            }
        }
        // member records: each against the table of its own tag
        let mut bad: Vec<&str> = Vec::new();
        for l in spec.member_lists() {
            let Some(target) = l.target.and_then(|t| t.doc_key.as_deref()) else {
                continue;
            };
            // two tables can share a record: only the list at this path is meant
            if l.field.key != f.key
                || !matches_pattern(l.path, &here)
                || bad.contains(&l.reference.path.as_str())
            {
                continue;
            }
            for m in v.as_array().into_iter().flatten() {
                if !tag::applies(spec, l.reference, Some(m)) {
                    continue;
                }
                // the encoder must never see a tag without its target: one that keeps missing keys would write 0
                let given = get_path(m, target).filter(|v| !v.is_null());
                if let (Some(t), None) = (&l.reference.tag, given) {
                    let tag_key = spec.field(&t.field).and_then(|f| name_of(spec, f));
                    return Err(request(format!(
                        "{here}: a member with the tag field {} needs the target field {target}",
                        tag_key.unwrap_or_default()
                    )));
                }
                let Some(n) = given.map(named_by).and_then(|n| n.first().copied()) else {
                    continue;
                };
                if names_no_live_entry(spec, doc, l.reference, n)? {
                    report(l.reference, &mut out);
                    bad.push(&l.reference.path);
                    break;
                }
            }
        }
    }
    Ok(out)
}

/// A call that changes the tag of an existing entry or setting, itself or by a side effect, gives the target (or the
/// target list) too. A change of the tag alone is not built yet.
fn tag_needs_target(
    spec: &Spec,
    path: &str,
    old: &Map<String, Value>,
    next: &Map<String, Value>,
    given: &Map<String, Value>,
) -> Result<()> {
    let old = Value::Object(old.clone());
    let new = Value::Object(next.clone());
    for r in &spec.references {
        let Some(t) = &r.tag else {
            continue;
        };
        let (Some(tag_key), Some(target)) = (
            spec.field(&t.field).and_then(|f| name_of(spec, f)),
            spec.field(&r.field).and_then(|f| name_of(spec, f)),
        ) else {
            continue;
        };
        if !matches_pattern(&r.path, &format!("{path}.{target}"))
            || tag::stored(spec, &t.field, Some(&old)) == tag::stored(spec, &t.field, Some(&new))
        {
            continue;
        }
        if !given.contains_key(target) {
            return Err(request(format!(
                "{tag_key}: changing it needs {target} in the same call"
            )));
        }
    }
    Ok(())
}

fn base(t: &TableDef, r: &RefDef) -> i64 {
    if t.identity == Identity::Id {
        0
    } else {
        r.base
    }
}

/// Build the file of an edited document with the secrets of the original.
fn rebuild(kit: &Kit, parsed: &Parsed, doc: &Document, what: &str) -> Result<Vec<u8>> {
    // an applied edit re-masks with a fresh seed: the stored seeds are dropped first
    let mut doc = doc.clone();
    if let Ok((p, _)) = kit.format_of(parsed) {
        crate::mask::drop_seeds(p.spec(), &mut doc);
    }
    kit.import(
        &doc,
        &ImportOptions {
            secrets: SecretsSource::Original(parsed.secrets()),
            ..ImportOptions::default()
        },
    )
    .map_err(|_| request(format!("{what}: the edited document does not build")))
}

/// Recompute the derived values of an edited document and build it.
fn finish(kit: &Kit, parsed: &Parsed, spec: &Spec, doc: Document, what: &str) -> Result<Outcome> {
    let loc = kit.locator(parsed)?;
    let before = stored(spec, &parsed.export(ExportOptions::default())?)?;
    let mut engine = Engine::new(spec, crate::names::stripped(spec, &doc)?, &loc);
    engine.member_rules(&Change::Since {
        before: &before,
        deleted: None,
    });
    if !engine.findings.is_empty() {
        return Ok(Outcome::refused(engine.findings));
    }
    engine.recompute()?;
    if engine.has_eligible_rules() {
        // judged on recomputed values: a stale stored derived value is not a change that this call makes
        let before = Engine::new(spec, before, &loc).recomputed()?;
        engine.eligible_rules(&before);
    }
    if !engine.findings.is_empty() {
        return Ok(Outcome::refused(engine.findings));
    }
    crate::names::annotate(spec, &mut engine.doc)?;
    // the edit re-masks with a fresh seed: the document an applied edit returns has no stored seed
    crate::mask::drop_seeds(spec, &mut engine.doc);
    let bytes = rebuild(kit, parsed, &engine.doc, what)?;
    Ok(Outcome::done(engine.doc, bytes))
}

/// Whether the `eligible` rules refused the edit.
fn ineligible(outcome: &Outcome) -> bool {
    outcome
        .findings
        .iter()
        .any(|f| f.code == codes::INELIGIBLE_TARGET)
}

fn from_edit(outcome: EditOutcome) -> Outcome {
    match outcome {
        EditOutcome::Applied(a) => Outcome::done(a.document, a.bytes),
        EditOutcome::Refused(f) => Outcome::refused(f),
    }
}

// ---------------------------------------------------------------------------------------------- file-only columns

/// The file-only attributes of the format of `parsed` that belong to the table `t`: extra columns of its entries.
fn attributes_of<'a>(spec: &'a Spec, parsed: &Parsed, t: &TableDef) -> Vec<&'a AttributeDef> {
    let format = &parsed.detected().format;
    spec.attributes
        .iter()
        .filter(|a| a.format == *format && a.table == t.key)
        .collect()
}

fn attribute_info(a: &AttributeDef) -> FieldInfo {
    FieldInfo {
        key: a.column.clone(),
        ty: "string".into(),
        choices: None,
        range: Some(serde_json::json!({"min": 0, "max": a.max_bytes})),
        unit: None,
        read_only: false,
        editable: true,
        blocked_by: None,
        condition: None,
        effects: Vec::new(),
        label: None,
        display_unit: None,
        display_format: None,
        group: None,
        order: None,
        limits: None,
        references: None,
    }
}

/// Take the attribute columns out of `values`: for each, `Some(text)` sets it, `None` (an empty string or null) clears
/// it. A value that is not a string, is too long or cannot be held by the encoding is an invalid request that names the
/// column and holds no document value.
fn take_attributes(
    attrs: &[&AttributeDef],
    values: &mut Map<String, Value>,
) -> Result<Vec<(usize, Option<String>)>> {
    let mut out = Vec::new();
    for (i, a) in attrs.iter().enumerate() {
        let Some(v) = values.remove(&a.column) else {
            continue;
        };
        match v {
            Value::Null => out.push((i, None)),
            Value::String(s) if s.is_empty() => out.push((i, None)),
            Value::String(s) => {
                if s.len() > a.max_bytes {
                    return Err(request(format!(
                        "{}: the value is longer than {} bytes",
                        a.column, a.max_bytes
                    )));
                }
                if a.encoding == "ascii" && !s.is_ascii() {
                    return Err(request(format!("{}: the value is not ascii", a.column)));
                }
                out.push((i, Some(s)));
            }
            _ => return Err(request(format!("{}: the value is not a string", a.column))),
        }
    }
    Ok(out)
}

/// Build the file of `doc` again after file-only values changed, with the secrets of the original.
fn rebuilt(kit: &Kit, parsed: &Parsed, outcome: &mut Outcome, what: &str) -> Result<()> {
    if let Some(doc) = &outcome.document {
        outcome.bytes = Some(rebuild(kit, parsed, doc, what)?);
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------- the functions

/// The parsed file of a lossless document, for the edit functions of a shell that holds documents. The document is built
/// through the kit and the bytes are parsed. A document with redacted secret values needs `template`, the original file
/// that holds them (SPEC R20); without it the build is refused with a document error. A document that lacks what a
/// lossless export adds is a document error too.
pub fn parsed_document(kit: &Kit, document: &Document, template: Option<&[u8]>) -> Result<Parsed> {
    let secrets = match template {
        Some(t) => SecretsSource::Original(kit.parse(t)?.secrets()),
        None => SecretsSource::Refuse,
    };
    let bytes = kit.import(
        document,
        &ImportOptions {
            secrets,
            ..ImportOptions::default()
        },
    )?;
    let parsed = kit.parse(&bytes)?;
    if let Some(d) = parsed.decoded() {
        if let Some((path, _)) = d
            .lossless_extra
            .iter()
            .find(|(path, _)| get_path(document, path).is_none())
        {
            return Err(Error::Document(format!(
                "the document is not lossless: it has no key {path}"
            )));
        }
    }
    Ok(parsed)
}

/// The lists of a pack: every table of its field dictionary.
pub fn channel_lists(kit: &Kit, pack_id: &str) -> Result<Vec<ChannelList>> {
    let pack = kit.pack(pack_id).ok_or_else(|| {
        request(format!(
            "pack: the kit has no such pack; the packs are {}",
            kit.packs()
                .iter()
                .map(|p| p.id())
                .collect::<Vec<_>>()
                .join(", ")
        ))
    })?;
    let spec = pack.spec();
    Ok(spec
        .tables
        .iter()
        .map(|t| {
            let fixed_size = (t.identity == Identity::Slot)
                .then(|| {
                    spec.regions
                        .iter()
                        .find(|r| r.record.as_deref() == Some(t.record.as_str()))
                        .and_then(|r| r.count)
                })
                .flatten();
            ChannelList {
                list: t.key.clone(),
                path: t.path.clone(),
                address: address(t).into(),
                fixed_size,
                create: true,
                delete: t.min_live.is_none_or(|m| fixed_size.is_none_or(|n| m < n)),
                limits: ListLimits::new(pack_capacity(spec, t), t.min_live),
            }
        })
        .collect())
}

/// The capacity of a list that holds in every file of the pack.
fn pack_capacity(spec: &Spec, t: &TableDef) -> Option<usize> {
    if let Some(k) = &t.id_key {
        return Some(k.size());
    }
    match &t.capacity {
        None => spec.common_stored_count_of_table(t),
        Some(c) => {
            let models = &spec.info.models;
            let first = c.for_model(models.first().map(|m| m.code.as_str()))?;
            models
                .iter()
                .all(|m| c.for_model(Some(&m.code)) == Some(first))
                .then_some(first)
        }
    }
}

/// The live entries of a list with their document values, and the columns of the list.
pub fn channels_get(kit: &Kit, parsed: &Parsed, list: &str) -> Result<ChannelsGet> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    let doc = parsed.export(ExportOptions::default())?;
    let all = entries(t, &doc)?;
    let derived = derived_fields(spec);
    let attrs = attributes_of(spec, parsed, t);
    let out: Vec<Value> = live_entries(spec, t, &doc)?
        .into_iter()
        .map(|(i, key)| {
            let mut e = all[i].clone();
            if let Value::Object(m) = &mut e {
                m.insert("slot".into(), key.into());
                for a in &attrs {
                    let v = attributes::get_value(a, &doc, key).unwrap_or_default();
                    m.insert(a.column.clone(), v.into());
                }
            }
            e
        })
        .collect();
    let fields = record_fields(spec, &t.record);
    let mut locked = Vec::new();
    for (i, key) in live_entries(spec, t, &doc)? {
        let Some(rec) = all[i].as_object() else {
            continue;
        };
        for f in &fields {
            let Some(k) = f.doc_key.as_deref() else {
                continue;
            };
            if let Some(b) = dependencies::blocked_by(spec, &t.record, k, rec) {
                locked.push(Locked {
                    slot: key,
                    key: k.to_owned(),
                    blocked_by: b.by,
                });
            }
        }
    }
    let capacity = if t.identity == Identity::Slot {
        Some(all.len()).filter(|&n| n > 0)
    } else {
        file_capacity(kit, parsed, spec, t)?
    };
    Ok(ChannelsGet {
        limits: ListLimits::new(capacity, t.min_live),
        pack: pack.id().into(),
        list: list.into(),
        count: out.len(),
        columns: record_fields(spec, &t.record)
            .into_iter()
            .map(|f| {
                let mut info = field_info(spec, f, &derived);
                let path = format!("{}.*.{}", t.path, info.key);
                info.references = reference_infos(spec, f, &path);
                info
            })
            .chain(attrs.iter().map(|a| attribute_info(a)))
            .collect(),
        entries: out,
        locked,
    })
}

/// Set fields of the entry named `slot`, or create it when no live entry has that name.
pub fn channels_set(
    kit: &Kit,
    parsed: &Parsed,
    list: &str,
    slot: i64,
    values: &Value,
) -> Result<ChannelsSet> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    let mut values = values
        .as_object()
        .ok_or_else(|| request(format!("list {list}: the values are not an object")))?
        .clone();
    // the number of an entry of an id_key list is its slot: the values may hold the same number and no other
    without_number(t, &values)?;
    if let Some(k) = &t.id_key {
        if values.get(&k.key).is_some_and(|v| v.as_i64() == Some(slot)) {
            values.remove(&k.key);
        } else if values.contains_key(&k.key) {
            return Err(id_key_refusal(
                list,
                slot,
                k,
                &format!("differs from the value under {}", k.key),
            ));
        }
    }
    let attrs = attributes_of(spec, parsed, t);
    let notes = take_attributes(&attrs, &mut values)?;
    let values = &values;
    let doc = parsed.export(ExportOptions::default())?;
    let all = entries(t, &doc)?;
    let live = live_entries(spec, t, &doc)?;
    let derived = derived_fields(spec);
    let loc = kit.locator(parsed)?;
    let result = |created: bool, changed: Vec<String>, outcome: Outcome| ChannelsSet {
        list: list.into(),
        slot,
        created,
        changed,
        effects: Vec::new(),
        outcome,
    };

    if let Some(&(index, _)) = live.iter().find(|(_, key)| *key == slot) {
        validate(spec, &t.record, values, Some(&all[index]), &derived)?;
        let path = format!("{}.{index}", t.path);
        // the entry as the call leaves it, declared side effects included: its tags choose the target tables
        let current = all[index].as_object().cloned().unwrap_or_default();
        let mut resulting = current.clone();
        let mut pairs = Vec::new();
        for (k, v) in values {
            if held(&current, k) != Some(v) {
                pairs.push((k.clone(), v.clone()));
            }
            set_path(&mut resulting, k, v.clone());
        }
        let applied = dependencies::side_effects(spec, &t.record, &pairs, values, &current);
        for a in &applied {
            set_path(&mut resulting, &a.target, a.new.clone());
        }
        tag_needs_target(spec, &path, &current, &resulting, values)?;
        // a target that a side effect sets is checked too
        let mut checked = values.clone();
        for a in &applied {
            checked.insert(a.target.clone(), a.new.clone());
        }
        checked.retain(|k, _| {
            values.contains_key(k)
                || spec
                    .fields_of(&t.record)
                    .filter(|f| f.doc_key.as_deref() == Some(k.as_str()))
                    .any(|f| {
                        spec.references
                            .iter()
                            .any(|r| r.field == f.key && r.tag.is_some())
                    })
        });
        let found = dangling(
            spec, &doc, &loc, &t.record, index, &path, &checked, &resulting,
        )?;
        if !found.is_empty() {
            return Ok(result(false, Vec::new(), Outcome::refused(found)));
        }
        let mut next = doc.clone();
        let mut changed = Vec::new();
        let mut effects = Vec::new();
        if let Some(Value::Object(e)) = dotted_mut(&mut next, &t.path)
            .and_then(Value::as_array_mut)
            .and_then(|a| a.get_mut(index))
        {
            let current = e.clone();
            let mut pairs = Vec::new();
            for (k, v) in values {
                if held(e, k) != Some(v) {
                    changed.push(k.clone());
                    pairs.push((k.clone(), v.clone()));
                }
                set_path(e, k, v.clone());
            }
            // a changed field whose condition does not hold on the resulting entry is refused
            let locked = not_editable(spec, &loc, &t.record, index, &path, &changed, e);
            if !locked.is_empty() {
                return Ok(result(false, Vec::new(), Outcome::refused(locked)));
            }
            effects = dependencies::side_effects(spec, &t.record, &pairs, values, &current);
            for a in &effects {
                set_path(e, &a.target, a.new.clone());
                changed.push(a.target.clone());
            }
        }
        for (i, v) in &notes {
            let a = attrs[*i];
            if attributes::get_value(a, &next, slot) != v.as_deref() {
                changed.push(a.column.clone());
            }
            attributes::set_value(a, &mut next, slot, v.as_deref());
        }
        let outcome = finish(kit, parsed, spec, next, &format!("list {list}"))?;
        if ineligible(&outcome) {
            return Ok(result(false, Vec::new(), outcome));
        }
        let mut done = result(false, changed, outcome);
        done.effects = effects;
        return Ok(done);
    }

    // a slot that names no live entry creates one
    if slot < 0 {
        return Err(match &t.id_key {
            Some(k) => id_key_refusal(list, slot, k, "is negative"),
            None => request(format!("list {list}: the slot is negative")),
        });
    }
    let len = all.len();
    let (at, element, id) = match t.identity {
        Identity::Slot => {
            if let Some(i) = index_of(slot).filter(|&i| i < len) {
                (Some(i), i, None)
            } else if live.len() >= len {
                // no free slot at all: the edit answers with the table-full finding
                (None, len, None)
            } else {
                return Err(request(format!(
                    "list {list}: slot {slot} is out of range (0..{len})"
                )));
            }
        }
        Identity::Position => {
            if index_of(slot) != Some(len) {
                return Err(request(format!(
                    "list {list}: a new entry goes at the end, slot {len}"
                )));
            }
            (Some(len), len, None)
        }
        Identity::Id => (None, len, Some(slot)),
    };
    let idk = id_key(spec, t);
    let mut entry = values.clone();
    if let (Some(k), Some(n)) = (&idk, id) {
        match entry.get(k) {
            Some(v) if v.as_i64() != Some(n) => {
                return Err(match &t.id_key {
                    Some(ik) => {
                        id_key_refusal(list, n, ik, &format!("differs from the value under {k}"))
                    }
                    None => request(format!("{k}: the id differs from the slot")),
                })
            }
            _ => {
                entry.insert(k.clone(), n.into());
            }
        }
    }
    validate(spec, &t.record, &without_number(t, &entry)?, None, &derived)?;
    let missing_ok = |f: &Field| {
        f.derived
            || derived.contains(f.key.as_str())
            || (t.identity == Identity::Id && f.doc_key == idk)
    };
    for f in record_fields(spec, &t.record) {
        let k = f.doc_key.clone().unwrap_or_default();
        if entry.contains_key(&k) || missing_ok(f) {
            continue;
        }
        match &f.default {
            Some(d) => {
                entry.insert(k, d.clone());
            }
            None => return Err(request(format!("{k}: the entry needs a value"))),
        }
    }
    let path = format!("{}.{element}", t.path);
    let document_entry = nested(&entry);
    let found = dangling(
        spec,
        &doc,
        &loc,
        &t.record,
        element,
        &path,
        &entry,
        &document_entry,
    )?;
    if !found.is_empty() {
        return Ok(result(true, Vec::new(), Outcome::refused(found)));
    }
    // a given field that differs from its default must be editable on the new entry
    let given: Vec<String> = values
        .iter()
        .filter(|(k, v)| {
            let default = spec
                .fields_of(&t.record)
                .find(|f| f.doc_key.as_deref() == Some(k.as_str()))
                .and_then(|f| f.default.as_ref());
            default != Some(*v)
        })
        .map(|(k, _)| k.clone())
        .collect();
    let locked = not_editable(spec, &loc, &t.record, element, &path, &given, &entry);
    if !locked.is_empty() {
        return Ok(result(true, Vec::new(), Outcome::refused(locked)));
    }
    let mut changed: Vec<String> = entry.keys().cloned().collect();
    let mut outcome = from_edit(kit.edit(
        parsed,
        &[Edit::Add {
            table: t.key.clone(),
            at,
            entry: Value::Object(document_entry),
        }],
    )?);
    // the created entry carries its file-only values
    if outcome.applied && notes.iter().any(|(_, v)| v.is_some()) {
        if let Some(doc) = outcome.document.as_mut() {
            for (i, v) in notes.iter().filter(|(_, v)| v.is_some()) {
                let a = attrs[*i];
                attributes::set_value(a, doc, slot, v.as_deref());
                changed.push(a.column.clone());
            }
        }
        rebuilt(kit, parsed, &mut outcome, &format!("list {list}"))?;
    }
    Ok(result(true, changed, outcome))
}

// ---------------------------------------------------------------------------------------------- add, duplicate, move

/// The key of a secret field of the record of `t` (such a list keeps its entries where they are: secrets are restored
/// by path).
fn secret_key(spec: &Spec, t: &TableDef) -> Option<String> {
    record_fields(spec, &t.record)
        .into_iter()
        .find(|f| f.secret)
        .and_then(|f| f.doc_key.clone())
}

fn secret_refusal(list: &str, key: &str) -> Error {
    request(format!(
        "list {list}: the edit would carry or shift the secret field {key}; secrets are restored by path"
    ))
}

/// The document with its references as stored values (what the edit engine works on).
fn stored(spec: &Spec, doc: &Value) -> Result<Value> {
    crate::names::stripped(spec, doc)
}

/// Where a new entry goes: the `at` the engine takes, the element index for finding offsets, the id to give, and the
/// name of the entry when it is known before the edit.
struct Place {
    at: Option<usize>,
    element: usize,
    id: Option<i64>,
    slot: Option<i64>,
}

fn place_of(spec: &Spec, t: &TableDef, doc: &Value, at: Option<i64>) -> Result<Place> {
    let all = entries(t, doc)?;
    let len = all.len();
    let live = live_entries(spec, t, doc)?;
    let list = &t.key;
    if let Some(a) = at {
        if a < 0 {
            return Err(match &t.id_key {
                Some(k) => id_key_refusal(list, a, k, "is negative"),
                None => request(format!("list {list}: the place is negative")),
            });
        }
    }
    Ok(match t.identity {
        Identity::Slot => match at {
            Some(a) if index_of(a).is_none_or(|i| i >= len) => {
                return Err(request(format!(
                    "list {list}: slot {a} is out of range (0..{len})"
                )))
            }
            Some(a) if live.iter().any(|(_, k)| *k == a) => {
                return Err(request(format!("list {list}: slot {a} is in use")))
            }
            Some(a) => Place {
                at: index_of(a),
                element: index_of(a).unwrap_or(len),
                id: None,
                slot: Some(a),
            },
            None => match (0..len as i64).find(|i| !live.iter().any(|(_, k)| k == i)) {
                Some(i) => Place {
                    at: Some(i as usize),
                    element: i as usize,
                    id: None,
                    slot: Some(i),
                },
                None => Place {
                    at: None,
                    element: len,
                    id: None,
                    slot: None,
                },
            },
        },
        Identity::Position => {
            if t.sort.is_some() {
                if at.is_some() {
                    return Err(request(format!(
                        "list {list}: a sorted list takes no place; its sort rule gives it"
                    )));
                }
                Place {
                    at: None,
                    element: len,
                    id: None,
                    slot: None,
                }
            } else {
                let a = match at {
                    None => len,
                    Some(a) => index_of(a).filter(|&i| i <= len).ok_or_else(|| {
                        request(format!(
                            "list {list}: place {a} is out of range (0..={len})"
                        ))
                    })?,
                };
                Place {
                    at: Some(a),
                    element: a,
                    id: None,
                    slot: Some(a as i64),
                }
            }
        }
        Identity::Id => match at {
            Some(a) if live.iter().any(|(_, k)| *k == a) => {
                return Err(match &t.id_key {
                    Some(k) => id_key_refusal(list, a, k, "is in use"),
                    None => request(format!("list {list}: id {a} is in use")),
                })
            }
            Some(a) => Place {
                at: None,
                element: len,
                id: Some(a),
                slot: Some(a),
            },
            None => Place {
                at: None,
                element: len,
                id: None,
                slot: None,
            },
        },
    })
}

/// The shared tail of add and duplicate: validate `entry` against the dictionary, fill defaults, check references and
/// conditions, add it through the edit engine and set the file-only columns of the new entry.
#[allow(clippy::too_many_arguments)]
fn add_core(
    kit: &Kit,
    parsed: &Parsed,
    t: &TableDef,
    mut entry: Map<String, Value>,
    notes: &[(usize, Option<String>)],
    attrs: &[&AttributeDef],
    at: Option<i64>,
    check_editable: bool,
) -> Result<(Option<i64>, Vec<String>, Outcome)> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let list = &t.key;
    let doc = parsed.export(ExportOptions::default())?;
    let loc = kit.locator(parsed)?;
    let derived = derived_fields(spec);
    let sdoc = stored(spec, &doc)?;
    let all_len = entries(t, &doc)?.len();
    without_number(t, &entry)?;
    let place = place_of(spec, t, &doc, at)?;
    let idk = id_key(spec, t);
    if let (Some(k), Some(n)) = (&idk, place.id) {
        match entry.get(k) {
            Some(v) if v.as_i64() != Some(n) => {
                return Err(match &t.id_key {
                    Some(ik) => {
                        id_key_refusal(list, n, ik, &format!("differs from the value under {k}"))
                    }
                    None => request(format!("{k}: the id differs from the place")),
                })
            }
            _ => {
                entry.insert(k.clone(), n.into());
            }
        }
    }
    // stored values of a duplicate are not user input: they may hold lossless keys or values with no listed code
    if check_editable {
        validate(spec, &t.record, &without_number(t, &entry)?, None, &derived)?;
    } else if let (Some(k), Some(n)) = (&idk, place.id) {
        // the requested id of a duplicate is user input: it keeps to the declared range, as in an add
        if let Some(f) = spec
            .fields_of(&t.record)
            .find(|f| f.doc_key.as_deref() == Some(k.as_str()))
        {
            check_value(spec, f, k, &Value::from(n))?;
        }
    }
    let missing_ok = |f: &Field| {
        f.derived
            || derived.contains(f.key.as_str())
            || (t.identity == Identity::Id && f.doc_key == idk)
    };
    let given: Vec<String> = entry
        .iter()
        .filter(|(k, v)| {
            let default = spec
                .fields_of(&t.record)
                .find(|f| f.doc_key.as_deref() == Some(k.as_str()))
                .and_then(|f| f.default.as_ref());
            default != Some(*v)
        })
        .map(|(k, _)| k.clone())
        .collect();
    // the record's own fields, then the fields of its inline sub-records at any depth (K20)
    let mut handled: BTreeSet<String> = BTreeSet::new();
    let mut fields = record_fields(spec, &t.record);
    for (rec, _) in spec.inline_records(&t.record).into_iter().skip(1) {
        fields.extend(record_fields(spec, rec));
    }
    for f in fields {
        let k = f.doc_key.clone().unwrap_or_default();
        if !handled.insert(k.clone()) {
            continue;
        }
        // the entry of a duplicate is a document entry: it holds a dotted key nested
        if held(&entry, &k).is_some() || entry.contains_key(&k) || missing_ok(f) {
            continue;
        }
        match &f.default {
            Some(d) => {
                entry.insert(k, d.clone());
            }
            None => return Err(request(format!("{k}: the entry needs a value"))),
        }
    }
    // the place of an entry of a sorted list comes from its sort rule
    let mut slot = place.slot;
    // an id list sorted by its own id: the id comes first, from the engine's rule, then the position from the id
    if t.identity == Identity::Id && t.sort.is_some() && place.id.is_none() {
        if let Some(k) = &idk {
            if !entry.contains_key(k) {
                let engine = Engine::new(spec, sdoc.clone(), &loc);
                let id = if t.id_key.is_some() {
                    match engine.chosen_number(t, &engine.numbers_in_use(t)) {
                        Some(n) => n,
                        None => {
                            let f = finding(
                                spec,
                                codes::TABLE_FULL,
                                &t.key,
                                loc.table(&t.record),
                                format!("table {} has no free number", t.key),
                            );
                            return Ok((None, Vec::new(), Outcome::refused(vec![f])));
                        }
                    }
                } else {
                    engine.next_id(t)
                };
                entry.insert(k.clone(), id.into());
                slot = Some(id);
            } else {
                slot = entry.get(k).and_then(Value::as_i64);
            }
        }
    }
    let document_entry = nested(&entry);
    let mut shifts = match t.identity {
        Identity::Slot => false,
        _ => place.at.is_some_and(|a| a < all_len),
    };
    if t.sort.is_some() {
        let engine = Engine::new(spec, sdoc.clone(), &loc);
        let pos = engine.sorted_position(t, &Value::Object(document_entry.clone()))?;
        shifts = pos < all_len;
        if t.identity == Identity::Position {
            slot = Some(pos as i64);
        }
    }
    if shifts {
        if let Some(k) = secret_key(spec, t) {
            return Err(secret_refusal(list, &k));
        }
        if !attrs.is_empty() && t.identity != Identity::Slot {
            return Err(request(format!(
                "list {list}: the file-only columns cannot follow a shifted entry"
            )));
        }
    }
    let path = format!("{}.{}", t.path, place.element);
    let found = dangling(
        spec,
        &doc,
        &loc,
        &t.record,
        place.element,
        &path,
        &entry,
        &document_entry,
    )?;
    if !found.is_empty() {
        return Ok((None, Vec::new(), Outcome::refused(found)));
    }
    if check_editable {
        let locked = not_editable(spec, &loc, &t.record, place.element, &path, &given, &entry);
        if !locked.is_empty() {
            return Ok((None, Vec::new(), Outcome::refused(locked)));
        }
    }
    let mut changed: Vec<String> = entry.keys().cloned().collect();
    let before_ids: Vec<i64> = match (&idk, t.identity) {
        (Some(k), Identity::Id) => entries(t, &doc)?
            .iter()
            .filter_map(|e| e.get(k)?.as_i64())
            .collect(),
        _ => Vec::new(),
    };
    let mut outcome = from_edit(kit.edit(
        parsed,
        &[Edit::Add {
            table: t.key.clone(),
            at: place.at,
            entry: Value::Object(document_entry),
        }],
    )?);
    if !outcome.applied {
        return Ok((None, Vec::new(), outcome));
    }
    if t.identity == Identity::Id && slot.is_none() {
        let k = idk.clone().unwrap_or_default();
        if let Some(doc) = &outcome.document {
            slot = entries(t, doc)?
                .iter()
                .filter_map(|e| e.get(&k)?.as_i64())
                .find(|id| !before_ids.contains(id));
        }
    }
    // the id that the engine assigned is a changed key too
    if let (Some(k), Identity::Id) = (&idk, t.identity) {
        if !changed.contains(k) {
            changed.push(k.clone());
        }
    }
    if notes.iter().any(|(_, v)| v.is_some()) {
        if let (Some(doc), Some(key)) = (outcome.document.as_mut(), slot) {
            for (i, v) in notes.iter().filter(|(_, v)| v.is_some()) {
                let a = attrs[*i];
                attributes::set_value(a, doc, key, v.as_deref());
                changed.push(a.column.clone());
            }
        }
        rebuilt(kit, parsed, &mut outcome, &format!("list {list}"))?;
    }
    Ok((slot, changed, outcome))
}

/// Add one entry from `values` and the dictionary defaults, at the next free place or at `at`.
pub fn channels_add(
    kit: &Kit,
    parsed: &Parsed,
    list: &str,
    values: &Value,
    at: Option<i64>,
) -> Result<ChannelsAdd> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    let mut values = values
        .as_object()
        .ok_or_else(|| request(format!("list {list}: the values are not an object")))?
        .clone();
    let attrs = attributes_of(spec, parsed, t);
    let notes = take_attributes(&attrs, &mut values)?;
    let (slot, changed, outcome) = add_core(kit, parsed, t, values, &notes, &attrs, at, true)?;
    Ok(ChannelsAdd {
        list: list.into(),
        slot,
        changed,
        effects: Vec::new(),
        outcome,
    })
}

/// The live entry named `slot` as stored values, with the keys of its identity and its derived values left out.
fn live_index(spec: &Spec, t: &TableDef, doc: &Value, slot: i64) -> Result<usize> {
    live_entries(spec, t, doc)?
        .iter()
        .find(|(_, key)| *key == slot)
        .map(|(i, _)| *i)
        .ok_or_else(|| request(format!("list {}: the slot is not a live entry", t.key)))
}

/// Add a copy of the live entry named `slot`, at the next free place or at `at`.
pub fn channels_duplicate(
    kit: &Kit,
    parsed: &Parsed,
    list: &str,
    slot: i64,
    at: Option<i64>,
) -> Result<ChannelsDuplicate> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    let doc = parsed.export(ExportOptions::default())?;
    let index = live_index(spec, t, &doc, slot)?;
    if let Some(k) = secret_key(spec, t) {
        return Err(secret_refusal(list, &k));
    }
    let derived = derived_fields(spec);
    let sdoc = stored(spec, &doc)?;
    let mut entry = entries(t, &sdoc)?[index]
        .as_object()
        .cloned()
        .ok_or_else(|| request(format!("list {list}: the entry is not an object")))?;
    entry.remove("index");
    if let Some(k) = id_key(spec, t).filter(|_| t.identity == Identity::Id) {
        entry.remove(&k);
    }
    for f in record_fields(spec, &t.record) {
        if f.derived || derived.contains(f.key.as_str()) {
            if let Some(k) = &f.doc_key {
                entry.remove(k);
            }
        }
    }
    let attrs = attributes_of(spec, parsed, t);
    let notes: Vec<(usize, Option<String>)> = attrs
        .iter()
        .enumerate()
        .filter_map(|(i, a)| attributes::get_value(a, &doc, slot).map(|v| (i, Some(v.to_owned()))))
        .collect();
    let (new, _, outcome) = add_core(kit, parsed, t, entry, &notes, &attrs, at, false)?;
    Ok(ChannelsDuplicate {
        list: list.into(),
        from: slot,
        slot: new,
        outcome,
    })
}

/// Move the live entry named `slot` to the place `to`.
pub fn channels_move(
    kit: &Kit,
    parsed: &Parsed,
    list: &str,
    slot: i64,
    to: i64,
) -> Result<ChannelsMove> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    if t.sort.is_some() {
        return Err(request(format!(
            "list {list}: a sorted list cannot be reordered"
        )));
    }
    if t.identity == Identity::Id {
        return Err(request(format!(
            "list {list}: an entry of an id list is named by its id, not by its place"
        )));
    }
    let doc = parsed.export(ExportOptions::default())?;
    let from = live_index(spec, t, &doc, slot)?;
    let len = entries(t, &doc)?.len();
    let Some(to_index) = index_of(to).filter(|&i| i < len) else {
        return Err(request(format!(
            "list {list}: the place {to} is out of range (0..{len})"
        )));
    };
    if to == slot {
        return Err(request(format!(
            "list {list}: the entry is already at the place {to}"
        )));
    }
    if t.identity == Identity::Slot && live_entries(spec, t, &doc)?.iter().any(|(_, k)| *k == to) {
        return Err(request(format!("list {list}: slot {to} is in use")));
    }
    if let Some(k) = secret_key(spec, t) {
        return Err(secret_refusal(list, &k));
    }
    let attrs = attributes_of(spec, parsed, t);
    if !attrs.is_empty() && t.identity != Identity::Slot {
        return Err(request(format!(
            "list {list}: the file-only columns cannot follow a moved entry"
        )));
    }
    let mut outcome = from_edit(kit.edit(
        parsed,
        &[Edit::Move {
            table: t.key.clone(),
            from,
            to: to_index,
        }],
    )?);
    if outcome.applied && !attrs.is_empty() {
        let values: Vec<Option<String>> = attrs
            .iter()
            .map(|a| attributes::get_value(a, &doc, slot).map(str::to_owned))
            .collect();
        if let Some(d) = outcome.document.as_mut() {
            for (a, v) in attrs.iter().zip(values) {
                attributes::set_value(a, d, slot, None);
                attributes::set_value(a, d, to, v.as_deref());
            }
        }
        rebuilt(kit, parsed, &mut outcome, &format!("list {list}"))?;
    }
    Ok(ChannelsMove {
        list: list.into(),
        from: slot,
        to,
        outcome,
    })
}

/// The items of a [`channels_set_many`] call as a shell hands them over: a JSON list of `{slot, values}` objects.
/// Anything else is a request error.
pub fn parse_items(v: &Value) -> Result<Vec<(i64, Value)>> {
    let bad = || request("items: expected a list of {slot, values} objects");
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|i| {
            let o = i.as_object().ok_or_else(bad)?;
            if o.len() != 2 {
                return Err(bad());
            }
            let slot = o.get("slot").and_then(Value::as_i64).ok_or_else(bad)?;
            let values = o.get("values").filter(|v| v.is_object()).ok_or_else(bad)?;
            Ok((slot, values.clone()))
        })
        .collect()
}

/// Change several live entries in one atomic step: every item is applied, or none.
pub fn channels_set_many(
    kit: &Kit,
    parsed: &Parsed,
    list: &str,
    items: &[(i64, Value)],
) -> Result<ChannelsSetMany> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    if items.is_empty() {
        return Err(request(format!("list {list}: no items to set")));
    }
    let doc = parsed.export(ExportOptions::default())?;
    let live = live_entries(spec, t, &doc)?;
    for (i, (s, _)) in items.iter().enumerate() {
        if items[..i].iter().any(|(o, _)| o == s) {
            return Err(request(format!("list {list}: a slot is named twice")));
        }
        if !live.iter().any(|(_, k)| k == s) {
            return Err(request(format!("list {list}: a slot is not a live entry")));
        }
    }
    let mut entries_out = Vec::new();
    let mut refused: Vec<Finding> = Vec::new();
    let mut current: Option<(Parsed, Outcome)> = None;
    for (slot, values) in items {
        let step = {
            let base = current.as_ref().map_or(parsed, |(p, _)| p);
            channels_set(kit, base, list, *slot, values)?
        };
        if step.outcome.applied {
            let bytes = step.outcome.bytes.clone().unwrap_or_default();
            entries_out.push(SetManyEntry {
                slot: *slot,
                changed: step.changed,
                effects: step.effects,
            });
            current = Some((kit.parse(&bytes)?, step.outcome));
        } else {
            refused.extend(step.outcome.findings);
        }
    }
    if !refused.is_empty() {
        return Ok(ChannelsSetMany {
            list: list.into(),
            entries: Vec::new(),
            outcome: Outcome::refused(refused),
        });
    }
    let outcome = current
        .map(|(_, o)| o)
        .ok_or_else(|| request(format!("list {list}: no items to set")))?;
    Ok(ChannelsSetMany {
        list: list.into(),
        entries: entries_out,
        outcome,
    })
}

/// Remove the entries named by `slots`, in one atomic step.
pub fn channels_delete(
    kit: &Kit,
    parsed: &Parsed,
    list: &str,
    slots: &[i64],
) -> Result<ChannelsDelete> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let t = table_of(spec, list)?;
    if slots.is_empty() {
        return Err(request(format!("list {list}: no slots to delete")));
    }
    let doc = parsed.export(ExportOptions::default())?;
    let live = live_entries(spec, t, &doc)?;
    let mut indexes = Vec::new();
    for (i, s) in slots.iter().enumerate() {
        if slots[..i].contains(s) {
            return Err(request(format!("list {list}: a slot is named twice")));
        }
        let (index, _) = live
            .iter()
            .find(|(_, key)| key == s)
            .ok_or_else(|| request(format!("list {list}: a slot is not a live entry")))?;
        indexes.push(*index);
    }
    // from the back, so that the indexes of the entries still to remove stay valid
    indexes.sort_unstable_by(|a, b| b.cmp(a));
    let removed_at = indexes.clone();
    let edits: Vec<Edit> = indexes
        .into_iter()
        .map(|index| Edit::Delete {
            table: t.key.clone(),
            index,
        })
        .collect();
    let mut outcome = from_edit(kit.edit(parsed, &edits)?);
    // a deleted slot loses its file-only values
    let attrs = attributes_of(spec, parsed, t);
    // the dependency effects of the referrers that the delete cleared (no cascade)
    let mut effects = Vec::new();
    if outcome.applied {
        let loc = kit.locator(parsed)?;
        if let Some(after) = outcome.document.as_mut() {
            match clearing_effects(spec, &loc, t, &doc, after, &removed_at) {
                Ok(done) => effects = done,
                Err(found) => {
                    return Ok(ChannelsDelete {
                        list: list.into(),
                        removed: 0,
                        slots: slots.to_vec(),
                        effects: Vec::new(),
                        outcome: Outcome::refused(found),
                    });
                }
            }
        }
    }
    if outcome.applied && (!attrs.is_empty() || !effects.is_empty()) {
        if let Some(doc) = outcome.document.as_mut() {
            for a in &attrs {
                for s in slots {
                    attributes::set_value(a, doc, *s, None);
                }
            }
        }
        rebuilt(kit, parsed, &mut outcome, &format!("list {list}"))?;
    }
    Ok(ChannelsDelete {
        list: list.into(),
        removed: if outcome.applied { slots.len() } else { 0 },
        slots: slots.to_vec(),
        effects,
        outcome,
    })
}

/// The effects that the referrers cleared by a delete fire, applied to `after` (the document the delete made). A
/// referrer is cleared when its value was a live entry before and is its `none` value after, by `on_delete` clear or gap.
/// Each referrer record gets its own effects; they do not cascade. A companion that a lock forbids to change refuses the
/// delete: the findings come back as the error side.
fn clearing_effects(
    spec: &Spec,
    loc: &Locator,
    t: &TableDef,
    before: &Value,
    after: &mut Value,
    removed_at: &[usize],
) -> std::result::Result<Vec<AppliedEffect>, Vec<Finding>> {
    use crate::edit::{expand, get, get_mut};
    let table_path: Vec<&str> = t.path.split('.').collect();
    // the place that a path of the edited document had before: the entries of a removed index shift
    let was = |p: &[String]| -> Vec<String> {
        let mut q = p.to_vec();
        if t.identity != Identity::Slot
            && q.len() > table_path.len()
            && q.iter().zip(&table_path).all(|(a, b)| a == b)
        {
            if let Ok(i) = q[table_path.len()].parse::<usize>() {
                let mut sorted = removed_at.to_vec();
                sorted.sort_unstable();
                let mut before_i = i;
                for r in sorted {
                    if r <= before_i {
                        before_i += 1;
                    }
                }
                q[table_path.len()] = before_i.to_string();
            }
        }
        q
    };
    // (record path, record, [(document key, new value)])
    type Group = (Vec<String>, String, Vec<(String, Value)>);
    let mut groups: Vec<Group> = Vec::new();
    for r in spec
        .references
        .iter()
        .filter(|r| r.table == t.key && matches!(r.on_delete, OnDelete::Clear | OnDelete::Gap))
    {
        let Some(f) = spec.field(&r.field) else {
            continue;
        };
        // the name in the document: a setting is a key below `settings`, whichever way the dictionary spells it
        let Some(key) = name_of(spec, f) else {
            continue;
        };
        let Some(&none) = r.none.first() else {
            continue;
        };
        let depth = key.split('.').count();
        for p in expand(after, &r.path) {
            let (Some(now), Some(was_v)) = (get(after, &p), get(before, &was(&p))) else {
                continue;
            };
            let (now_n, was_n) = (named_by(now), named_by(was_v));
            let cleared = if matches!(now, Value::Array(_)) {
                // a list: per element, a live entry that is now the `none` value
                now_n.len() == was_n.len()
                    && now_n
                        .iter()
                        .zip(&was_n)
                        .any(|(n, w)| *n == none && !r.none.contains(w))
            } else {
                now_n == [none] && was_n.len() == 1 && !r.none.contains(&was_n[0])
            };
            if !cleared {
                continue;
            }
            if p.len() < depth {
                continue;
            }
            let rp = p[..p.len() - depth].to_vec();
            let new = now.clone();
            match groups.iter_mut().find(|g| g.0 == rp) {
                Some(g) => g.2.push((key.to_owned(), new)),
                None => groups.push((rp, f.record.clone(), vec![(key.to_owned(), new)])),
            }
        }
    }
    let mut out = Vec::new();
    let mut found = Vec::new();
    for (rp, record, pairs) in groups {
        let Some(Value::Object(entry)) = get_mut(after, &rp) else {
            continue;
        };
        let applied = dependencies::side_effects(spec, &record, &pairs, &Map::new(), entry);
        if applied.is_empty() {
            continue;
        }
        let mut next = entry.clone();
        for a in &applied {
            set_path(&mut next, &a.target, a.new.clone());
        }
        let targets: Vec<String> = applied.iter().map(|a| a.target.clone()).collect();
        let element = rp
            .iter()
            .rev()
            .find_map(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        found.extend(not_editable(
            spec,
            loc,
            &record,
            element,
            &rp.join("."),
            &targets,
            &next,
        ));
        *entry = next;
        out.extend(applied);
    }
    if found.is_empty() {
        Ok(out)
    } else {
        Err(found)
    }
}

/// The settings of the document (or the one named `setting`) with their field data and values.
pub fn settings_get(kit: &Kit, parsed: &Parsed, setting: Option<&str>) -> Result<SettingsGet> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let doc = parsed.export(ExportOptions::default())?;
    let section = doc.get("settings").and_then(Value::as_object);
    let derived = derived_fields(spec);
    let mut settings = Vec::new();
    let mut seen = BTreeSet::new();
    for f in &spec.fields {
        let Some(k) = name_of(spec, f) else {
            continue;
        };
        // the seed of a masked field is file bookkeeping, never a setting
        if is_seed(spec, f) {
            continue;
        }
        let Some(value) = section.and_then(|s| held(s, k)) else {
            continue;
        };
        if setting_field(spec, k).map(|g| g.key.as_str()) != Some(f.key.as_str())
            || !seen.insert(k.to_owned())
        {
            continue;
        }
        if setting.is_some_and(|s| s != k) {
            continue;
        }
        let mut info = field_info(spec, f, &derived);
        info.key = k.to_owned();
        info.references = reference_infos(spec, f, &format!("settings.{k}"));
        if let Some(b) = section.and_then(|s| dependencies::blocked_by(spec, &f.record, k, s)) {
            if info.editable {
                info.editable = false;
                info.blocked_by = Some(b.by);
            }
        }
        settings.push(SettingInfo {
            field: info,
            value: value.clone(),
        });
    }
    if let Some(s) = setting {
        if settings.is_empty() {
            return Err(request(format!("unknown setting {s:?}")));
        }
    }
    Ok(SettingsGet {
        pack: pack.id().into(),
        setting: setting.map(str::to_owned),
        settings,
    })
}

/// Change one setting.
pub fn settings_set(
    kit: &Kit,
    parsed: &Parsed,
    setting: &str,
    value: &Value,
) -> Result<SettingsSet> {
    let pack = pack_of(kit, parsed)?;
    let spec = pack.spec();
    let doc = parsed.export(ExportOptions::default())?;
    let old = doc
        .get("settings")
        .and_then(|s| dotted(s, setting))
        .cloned()
        .ok_or_else(|| request(format!("unknown setting {setting:?}")))?;
    let f = setting_field(spec, setting)
        .filter(|f| !is_seed(spec, f))
        .ok_or_else(|| request(format!("unknown setting {setting:?}")))?;
    let derived = derived_fields(spec);
    if field_info(spec, f, &derived).read_only {
        return Err(request(format!("{setting}: the setting is read-only")));
    }
    if !old.is_null() && kind(&old) != kind(value) {
        return Err(request(format!(
            "{setting}: expected a value of kind {}, got {}",
            kind(&old),
            kind(value)
        )));
    }
    check_value(spec, f, setting, value)?;
    let result = |effects: Vec<AppliedEffect>, outcome| SettingsSet {
        setting: setting.into(),
        old: old.clone(),
        new: value.clone(),
        effects,
        outcome,
    };
    let loc = kit.locator(parsed)?;
    let mut one = Map::new();
    one.insert(setting.to_owned(), value.clone());
    let current = doc
        .get("settings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut resulting = current.clone();
    set_path(&mut resulting, setting, value.clone());
    let applied = if old != *value {
        let pairs = [(setting.to_owned(), value.clone())];
        dependencies::side_effects(spec, &f.record, &pairs, &one, &current)
    } else {
        Vec::new()
    };
    let mut checked = one.clone();
    for a in &applied {
        set_path(&mut resulting, &a.target, a.new.clone());
        let tagged = spec
            .fields_of(&f.record)
            .filter(|f| name_of(spec, f) == Some(a.target.as_str()))
            .any(|f| {
                spec.references
                    .iter()
                    .any(|r| r.field == f.key && r.tag.is_some())
            });
        if tagged {
            checked.insert(a.target.clone(), a.new.clone());
        }
    }
    tag_needs_target(spec, "settings", &current, &resulting, &one)?;
    let found = dangling(
        spec, &doc, &loc, &f.record, 0, "settings", &checked, &resulting,
    )?;
    if !found.is_empty() {
        return Ok(result(Vec::new(), Outcome::refused(found)));
    }
    let mut next = doc;
    let mut effects = Vec::new();
    if let Some(Value::Object(s)) = next.get_mut("settings") {
        let current = s.clone();
        set_path(s, setting, value.clone());
        if old != *value {
            // a changed setting whose condition does not hold on the resulting section is refused
            let locked = not_editable(
                spec,
                &loc,
                &f.record,
                0,
                "settings",
                &[setting.to_owned()],
                s,
            );
            if !locked.is_empty() {
                return Ok(result(Vec::new(), Outcome::refused(locked)));
            }
            let pairs = [(setting.to_owned(), value.clone())];
            effects = dependencies::side_effects(spec, &f.record, &pairs, &one, &current);
            for a in &effects {
                set_path(s, &a.target, a.new.clone());
            }
        }
    }
    let outcome = finish(kit, parsed, spec, next, "settings")?;
    if ineligible(&outcome) {
        return Ok(result(Vec::new(), outcome));
    }
    let held = outcome
        .document
        .as_ref()
        .filter(|_| is_member_list(spec, f))
        .and_then(|d| dotted(d.get("settings")?, setting))
        .cloned();
    let mut done = result(effects, outcome);
    if let Some(v) = held {
        done.new = v;
    }
    Ok(done)
}

fn dotted_mut<'a>(doc: &'a mut Value, path: &str) -> Option<&'a mut Value> {
    path.split('.')
        .try_fold(doc, |cur, seg| cur.as_object_mut()?.get_mut(seg))
}

#[cfg(test)]
mod tag_call_tests {
    use super::*;

    /// A setting, and a tag that only a side effect changes.
    #[test]
    fn a_setting_or_a_side_effect_that_changes_only_the_tag_is_refused() {
        let mut files = crate::testkit::mini::files();
        let f = &mut files[0].1;
        f["schema_version"] = serde_json::json!("1.2.0");
        f["tables"] = serde_json::json!([{"key": "t.rows", "path": "rows", "record": "mini.row",
            "identity": "position", "evidence": "E", "source": ["capture"]}]);
        f["references"] = serde_json::json!([{"key": "r.a", "field": "mini.header.level", "path": "settings.level",
            "table": "t.rows", "on_delete": "refuse", "tag": {"field": "mini.header.mode", "value": 0},
            "evidence": "E", "source": ["capture"]}]);
        let spec = crate::testkit::mini::spec(files).expect("loads");
        let map = |v: Value| v.as_object().cloned().unwrap_or_default();
        let old = map(serde_json::json!({"mode": "a", "level": 1}));
        let next = map(serde_json::json!({"mode": "b", "level": 1}));
        let check = |given: Value| tag_needs_target(spec, "settings", &old, &next, &map(given));
        let e = check(serde_json::json!({"mode": "b"}))
            .unwrap_err()
            .to_string();
        assert!(e.contains("mode") && e.contains("level"), "{e}");
        // a side effect of another call changes the tag alone
        assert!(check(serde_json::json!({"name": "n"})).is_err());
        assert!(check(serde_json::json!({"mode": "b", "level": 1})).is_ok());
    }

    /// Two tables share a record with a member list: each list is checked against its own table only.
    #[test]
    fn a_member_record_is_checked_against_the_table_of_its_own_list() {
        let mut files = crate::testkit::mini::files();
        let f = &mut files[0].1;
        f["schema_version"] = serde_json::json!("1.2.0");
        let marked = |mut v: Value| {
            v["evidence"] = "E".into();
            v["source"] = serde_json::json!(["capture"]);
            v
        };
        let records = f["records"].as_array_mut().expect("records");
        for (key, size) in [("mini.holder", 3), ("mini.ref", 1)] {
            records.push(marked(
                serde_json::json!({"key": key, "name": "R", "size": size}),
            ));
        }
        let fields = f["fields"].as_array_mut().expect("fields");
        for v in [
            serde_json::json!({"key": "mini.holder.n", "record": "mini.holder", "offset": 2,
                "size": 1, "type": "u8"}),
            serde_json::json!({"key": "mini.holder.m", "record": "mini.holder", "offset": 0,
                "size": 1, "count": 2, "count_from": "mini.holder.n", "type": "record",
                "element": "mini.ref", "doc_key": "m"}),
            serde_json::json!({"key": "mini.ref.v", "record": "mini.ref", "offset": 0, "size": 1,
                "type": "u8", "doc_key": "v"}),
        ] {
            let mut v = marked(v);
            v["kind"] = "decoded".into();
            fields.push(v);
        }
        let table = |key: &str, path: &str, record: &str| {
            marked(
                serde_json::json!({"key": key, "path": path, "record": record,
                "identity": "position"}),
            )
        };
        f["tables"] = serde_json::json!([
            table("t.a", "a", "mini.holder"),
            table("t.b", "b", "mini.holder"),
            table("t.x", "x", "mini.row"),
            table("t.y", "y", "mini.row"),
        ]);
        let reference = |key: &str, path: &str, target: &str| {
            marked(
                serde_json::json!({"key": key, "field": "mini.ref.v", "path": path,
                "table": target, "on_delete": "refuse"}),
            )
        };
        f["references"] = serde_json::json!([
            reference("r.a", "a.*.m.*.v", "t.x"),
            reference("r.b", "b.*.m.*.v", "t.y"),
        ]);
        let spec = crate::testkit::mini::spec(files).expect("loads");
        // two items and no other: 1 is live for the list of `a` only
        let doc = serde_json::json!({"x": [{}, {}], "y": []});
        let loc = crate::edit::Locator::new(spec, &[]);
        let values = serde_json::json!({"m": [{"v": 1}]});
        let values = values.as_object().expect("an object");
        let found = |path: &str| {
            dangling(spec, &doc, &loc, "mini.holder", 0, path, values, values)
                .expect("checks")
                .into_iter()
                .map(|f| f.rule)
                .collect::<Vec<_>>()
        };
        assert_eq!(found("a.0"), Vec::<String>::new());
        assert_eq!(found("b.0"), ["r.b"]);
    }
}

#[cfg(test)]
#[path = "edit_api_tests.rs"]
mod tests;
