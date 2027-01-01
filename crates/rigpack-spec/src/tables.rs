//! Tables, references and derived values of `fields.json` (schema 0.1.5, ADR 0016): the rules an edit of a table
//! (add, delete, move) follows. They are loaded into typed values by [`Spec::new`](crate::Spec::new), which makes
//! every semantic check of them here, once. Every error names the key of the entry.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use crate::dependencies::Condition;
use crate::error::{Error, Result};
use crate::schema::check_property_version;
use crate::spec::{mask_of, Field, Spec};

/// How a reference names an entry of a table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Identity {
    /// The place of the entry in the list.
    Position,
    /// The slot of the entry: the list holds every slot, a liveness bitmap says which are live.
    Slot,
    /// A stable id that is a field of the entry.
    Id,
}

/// What a delete does to a value that names the deleted entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnDelete {
    Refuse,
    Clear,
    Drop,
    Gap,
    Fallback,
}

/// What a move does to a value that names the moved entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OnMove {
    #[default]
    Follow,
    Stay,
}

/// The sort order of a table.
#[derive(Debug, Clone, Deserialize)]
pub struct SortDef {
    /// `doc_key` of a field of the table's record.
    pub key: String,
    pub direction: String,
}

/// A table: a list of the document whose entries an edit adds, deletes and moves.
#[derive(Debug, Clone, Deserialize)]
pub struct TableDef {
    pub key: String,
    /// Document path of the list.
    pub path: String,
    pub record: String,
    pub identity: Identity,
    /// Field key of the id (identity `id`).
    #[serde(default)]
    pub id_field: Option<String>,
    /// The number of an entry that the format gives, not a field of the record (identity `id`, schema 1.5.0, ADR 0059).
    #[serde(default)]
    pub id_key: Option<IdKey>,
    /// Document path of the liveness bitmap (slot tables).
    #[serde(default)]
    pub live: Option<String>,
    #[serde(default)]
    pub sort: Option<SortDef>,
    #[serde(default)]
    pub min_live: Option<usize>,
    /// The most entries a position or id list can hold (schema 1.2.0, ADR 0046).
    #[serde(default)]
    pub capacity: Option<Capacity>,
    /// How a person names an entry of the table (schema 1.3.0, ADR 0048).
    #[serde(default)]
    pub name: Option<TableName>,
}

/// The number of an entry of a table whose format gives each entry its number: the document key that holds it and the
/// range of the list, both ends included. The size of the range is the capacity of the list.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct IdKey {
    pub key: String,
    pub min: i64,
    pub max: i64,
}

impl IdKey {
    /// The numbers of the range.
    pub fn numbers(&self) -> impl Iterator<Item = i64> {
        self.min..=self.max
    }

    /// How many places the range holds.
    pub fn size(&self) -> usize {
        let n = i128::from(self.max) - i128::from(self.min) + 1;
        usize::try_from(n).unwrap_or(usize::MAX)
    }
}

/// The name declaration of a table: the field that names an entry, and the field shown when that name is empty.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TableName {
    /// Key of a text field of the table's record.
    pub field: String,
    /// Key of a text or number field of the same record, other than `field`.
    #[serde(default)]
    pub substitute: Option<String>,
}

/// The declared capacity of a table: one number for every file, or one per model.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum Capacity {
    All(usize),
    PerModel(Vec<ModelCapacity>),
}

/// The capacity of a list in the files of some models.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ModelCapacity {
    pub models: Vec<String>,
    pub capacity: usize,
}

/// A place where a layout holds the records of a list.
struct Place<'a> {
    /// `None`: stored without a count.
    count: Option<usize>,
    /// The record of the region that holds it.
    root: &'a str,
    /// The document keys from that record to the list; empty for a region of the record itself.
    chain: Vec<&'a str>,
}

/// The count when every place has the same one.
fn common_count<'a>(places: impl Iterator<Item = Place<'a>>) -> Option<usize> {
    let all: Vec<Option<usize>> = places.map(|p| p.count).collect();
    let first = *all.first()?;
    first.filter(|n| all.iter().all(|c| *c == Some(*n)))
}

impl Capacity {
    /// The capacity of a file that reports `model`; `None` when nothing is declared for it.
    pub fn for_model(&self, model: Option<&str>) -> Option<usize> {
        match self {
            Capacity::All(n) => Some(*n),
            Capacity::PerModel(list) => {
                let model = model?;
                list.iter()
                    .find(|e| e.models.iter().any(|m| m == model))
                    .map(|e| e.capacity)
            }
        }
    }
}

/// What an edit does when a member list would hold fewer members than its minimum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Below {
    Refuse,
    Fallback,
}

/// The member that `below: fallback` sets.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FallbackMember {
    /// The stored reference value.
    pub target: i64,
    #[serde(default)]
    pub tag: Option<i64>,
}

/// The minimum of a member list (schema 1.2.0, ADR 0046).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MinMembers {
    pub count: usize,
    pub below: Below,
    #[serde(default)]
    pub fallback: Option<FallbackMember>,
}

/// A member list: a counted field whose elements a reference names.
#[derive(Debug, Clone, Copy)]
pub struct MemberList<'a> {
    /// The counted field.
    pub field: &'a Field,
    pub reference: &'a RefDef,
    /// Member records: the field of the element record that holds the reference. `None`: a list of plain values.
    pub target: Option<&'a Field>,
    /// Document path pattern of the list.
    pub path: &'a str,
    /// Where a file holds the field: a record and the offset in it. For a field of a record inside a table record,
    /// these are the table record and the offset from its start. For a field of a record that holds the table record,
    /// these are the holding record and the offset from its start.
    pub place: (&'a str, usize),
}

/// A root record and the records at one document path of it, each with its offset in the root. A root is the table
/// record or a record that holds the table record inline.
type RecordsAt<'a> = (&'a str, Vec<(&'a str, usize)>);

/// A value of the document that names an entry of a table.
#[derive(Debug, Clone, Deserialize)]
pub struct RefDef {
    pub key: String,
    /// Key of the referring field.
    pub field: String,
    /// Document path of the referring value; `*` stands for any element of a list.
    pub path: String,
    pub table: String,
    #[serde(default)]
    pub base: i64,
    #[serde(default)]
    pub none: Vec<i64>,
    #[serde(default)]
    pub keep: Vec<i64>,
    pub on_delete: OnDelete,
    #[serde(default)]
    pub fallback: Option<i64>,
    #[serde(default)]
    pub on_move: OnMove,
    /// Key of the text field of the target table's record that names an entry (schema 0.1.11).
    #[serde(default)]
    pub name_field: Option<String>,
    /// The tag that chooses this reference (schema 1.2.0, ADR 0046): it applies only where the tag field beside the
    /// value holds this stored integer. Absent: it always applies.
    #[serde(default)]
    pub tag: Option<RefTag>,
    /// The conditions that a target entry must meet for an edit to name it (schema 1.2.0, ADR 0046). Empty: every
    /// entry is eligible.
    #[serde(default)]
    pub eligible: Vec<Condition>,
}

/// A tag value that chooses the target table of a reference.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RefTag {
    /// Key of the tag field, a field of the same record as the reference's field.
    pub field: String,
    /// The stored integer of the tag field (a flag: 0 or 1).
    pub value: i64,
}

/// One class of a `class_bitmap`: the bitmap and the range of values it takes.
#[derive(Debug, Clone, Deserialize)]
pub struct ClassDef {
    pub field: String,
    pub path: String,
    pub min: i64,
    pub max: i64,
}

/// The target of a bitmap or flag, by field key and document path.
#[derive(Debug, Clone, Deserialize)]
pub struct FieldPath {
    pub field: String,
    pub path: String,
}

/// The kinds of derived value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DerivedKind {
    Count,
    Copy,
    MemberAt,
    Compare,
    ClassBitmap,
    Referenced,
}

/// A value an edit recomputes. Which parameters are set depends on the kind.
#[derive(Debug, Clone, Deserialize)]
pub struct DerivedDef {
    pub key: String,
    pub kind: DerivedKind,
    /// Key of the target field (`class_bitmap`: of the first class).
    pub field: String,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub of_table: Option<String>,
    #[serde(default)]
    pub of: Option<String>,
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub list: Option<String>,
    #[serde(default)]
    pub at: Option<usize>,
    #[serde(default)]
    pub none: Option<i64>,
    #[serde(default)]
    pub left: Option<String>,
    #[serde(default)]
    pub right: Option<String>,
    #[serde(default)]
    pub constant: Option<serde_json::Value>,
    #[serde(default)]
    pub op: Option<String>,
    #[serde(default)]
    pub value: Option<String>,
    #[serde(default)]
    pub classes: Vec<ClassDef>,
    #[serde(default)]
    pub any: Option<FieldPath>,
    #[serde(default)]
    pub reference: Option<String>,
}

/// The list rules of fields schema 1.2.0 (ADR 0046): the list of `fields.json` whose entries have the property, and the
/// property.
const LIST_RULES: [(&str, &str); 4] = [
    ("tables", "capacity"),
    ("fields", "min_members"),
    ("references", "tag"),
    ("references", "eligible"),
];

/// Check the version that the list rules need. `fields` is the `fields.json` that passed its schema and `declared` its
/// `schema_version`.
pub(crate) fn check_list_rule_versions(fields: &Value, declared: &str) -> Result<()> {
    for (list, property) in LIST_RULES {
        let used_at = fields[list]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x.get(property).is_some())
            .and_then(|x| x["key"].as_str());
        check_property_version("fields.json", declared, (1, 2, 0), property, used_at)?;
    }
    // the table name needs schema 1.3.0 (ADR 0048)
    let used_at = fields["tables"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x.get("name").is_some())
        .and_then(|x| x["key"].as_str());
    check_property_version("fields.json", declared, (1, 3, 0), "name", used_at)?;
    // the id_key of a table needs schema 1.5.0 (ADR 0059)
    let used_at = fields["tables"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x.get("id_key").is_some())
        .and_then(|x| x["key"].as_str());
    check_property_version("fields.json", declared, (1, 5, 0), "id_key", used_at)?;
    Ok(())
}

/// Is `ty` a built-in text type?
fn is_text_type(ty: &str) -> bool {
    matches!(ty, "ascii" | "utf8" | "utf16le" | "utf16be")
}

/// Is `ty` a number type: an integer, bits or packed BCD?
fn is_number_type(ty: &str) -> bool {
    matches!(ty, "bits" | "bcd_le" | "bcd_be") || crate::container::int_type_width(ty).is_some()
}

/// Is `ty` an integer type that a reference can be stored in?
fn is_integer_type(ty: &str) -> bool {
    let t = ty
        .strip_suffix("le")
        .or_else(|| ty.strip_suffix("be"))
        .unwrap_or(ty);
    (t.starts_with('u') || t.starts_with('i'))
        && t.len() > 1
        && t[1..].chars().all(|c| c.is_ascii_digit())
}

/// The stored range of an integer or bits field. For a counted field the size is that of the whole list.
fn stored_range(spec: &Spec, key: &str) -> Result<(i128, i128)> {
    let f = spec
        .field(key)
        .ok_or_else(|| Error::Spec(format!("{key}: unknown field")))?;
    range_of(f, f.size)
}

/// The stored range of one element of an integer or bits field.
fn element_range(spec: &Spec, key: &str) -> Result<(i128, i128)> {
    let f = spec
        .field(key)
        .ok_or_else(|| Error::Spec(format!("{key}: unknown field")))?;
    range_of(f, (f.size / f.count.unwrap_or(1).max(1)).max(1))
}

fn range_of(f: &Field, size: usize) -> Result<(i128, i128)> {
    let bits = match mask_of(f)? {
        Some(m) => m.count_ones(),
        None => (size.min(8) * 8) as u32,
    };
    let signed = f.ty.starts_with('i');
    Ok(if signed {
        (-(1i128 << (bits - 1)), (1i128 << (bits - 1)) - 1)
    } else {
        (0, (1i128 << bits) - 1)
    })
}

fn last_segment(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

/// Whether the doc_key of a field of a settings record ends a document path: it is the last segment, or the whole
/// path, or its end after a dot. A doc_key `settings.audio.level` is the whole path of the setting `audio.level`
/// (ADR 0057).
fn ends_path(doc_key: &str, path: &str) -> bool {
    doc_key == last_segment(path) || path == doc_key || path.ends_with(&format!(".{doc_key}"))
}

impl Spec {
    /// The records that are not settings records: the record of a table, the record of a region with a `count`, a
    /// record that a field with a doc_key holds (as `element` or as a union case), and each record inline in one of
    /// these. Computed once when the spec is built (ADR 0057).
    pub(crate) fn compute_non_settings(&self) -> HashSet<String> {
        let roots = self
            .tables
            .iter()
            .map(|t| t.record.as_str())
            .chain(
                self.regions
                    .iter()
                    .filter(|r| r.count.is_some())
                    .filter_map(|r| r.record.as_deref()),
            )
            .chain(
                self.fields
                    .iter()
                    .filter(|f| f.doc_key.is_some())
                    .flat_map(|f| {
                        f.element.as_deref().into_iter().chain(
                            f.union
                                .iter()
                                .flat_map(|u| u.cases.iter().map(|c| c.record.as_str())),
                        )
                    }),
            );
        roots
            .flat_map(|r| self.inline_records(r))
            .map(|(r, _)| r.to_string())
            .collect()
    }

    /// Whether the fields of `record` are settings: the record is not in the set that was computed when the spec was
    /// built. Only the doc_keys of such fields lose a leading `settings.` (ADR 0057).
    pub fn is_settings_record(&self, record: &str) -> bool {
        !self.non_settings.contains(record)
    }

    /// The name of the field in the document: for a field of a settings record, its doc_key without a leading
    /// `settings.`; for any other field, its full doc_key (ADR 0057).
    pub fn doc_name<'a>(&self, f: &'a Field) -> Option<&'a str> {
        let k = f.doc_key.as_deref()?;
        Some(match k.strip_prefix("settings.") {
            Some(rest) if self.is_settings_record(&f.record) => rest,
            _ => k,
        })
    }

    /// Whether the doc_key of the field `f` ends the document path `path`. A field of a table record ends it only as
    /// its last segment.
    fn field_ends_path(&self, f: &Field, path: &str) -> bool {
        f.doc_key.as_deref().is_some_and(|k| {
            if self.is_settings_record(&f.record) {
                ends_path(k, path)
            } else {
                k == last_segment(path)
            }
        })
    }

    /// The semantic checks of `tables`, `references` and `derived`.
    pub(crate) fn check_edit_rules(&self) -> Result<()> {
        let mut seen: HashSet<&str> = HashSet::new();
        let keys = self
            .tables
            .iter()
            .map(|t| t.key.as_str())
            .chain(self.references.iter().map(|r| r.key.as_str()))
            .chain(self.derived.iter().map(|d| d.key.as_str()));
        for k in keys {
            if !seen.insert(k) {
                return Err(Error::Spec(format!(
                    "table, reference or derived rule {k:?} is defined twice"
                )));
            }
        }
        for t in &self.tables {
            self.check_table(t)?;
        }
        for r in &self.references {
            self.check_reference(r)?;
            self.check_eligible(r)?;
        }
        self.check_tags()?;
        for f in &self.fields {
            if let Some(m) = &f.min_members {
                self.check_min_members(f, m)?;
            }
        }
        for d in &self.derived {
            self.check_derived(d)?;
        }
        Ok(())
    }

    fn check_table(&self, t: &TableDef) -> Result<()> {
        let bad = |m: &str| Err(Error::Spec(format!("table {}: {m}", t.key)));
        if self.record(&t.record).is_none() {
            return bad(&format!("unknown record {}", t.record));
        }
        let fields: Vec<_> = self.fields_of(&t.record).collect();
        match (t.identity, &t.id_field, &t.id_key) {
            (Identity::Id, Some(_), Some(_)) => {
                return bad("id_field and id_key are both declared: declare one")
            }
            (Identity::Id, None, None) => return bad("identity id needs id_field or id_key"),
            (Identity::Id, Some(k), None) => match self.field(k) {
                Some(f)
                    if f.record == t.record && is_integer_type(&f.ty) && f.doc_key.is_some() => {}
                _ => {
                    return bad(&format!(
                        "id_field {k} is not an integer field of the record"
                    ))
                }
            },
            (Identity::Id, None, Some(k)) => self.check_id_key(t, k, &fields)?,
            (_, Some(_), _) => return bad("id_field is only for identity id"),
            (_, None, Some(_)) => return bad("id_key is only for identity id"),
            _ => {}
        }
        match (t.identity, &t.live) {
            (Identity::Slot, None) => return bad("a slot table needs a live bitmap path"),
            (Identity::Slot, Some(_)) => {}
            (_, Some(_)) => return bad("live is only for identity slot"),
            _ => {}
        }
        if let Some(s) = &t.sort {
            if !fields
                .iter()
                .any(|f| f.doc_key.as_deref() == Some(s.key.as_str()))
                && t.id_key.as_ref().map(|k| k.key.as_str()) != Some(s.key.as_str())
            {
                return bad(&format!("sort key {} is not a field of the record", s.key));
            }
            if s.direction != "asc" && s.direction != "desc" {
                return bad("sort direction is asc or desc");
            }
        }
        if let Some(c) = &t.capacity {
            if t.id_key.is_some() {
                return bad(
                    "a table with id_key takes no capacity: the size of its range is the capacity",
                );
            }
            if t.identity == Identity::Slot {
                return bad("a slot table takes no capacity: its number of slots is the capacity");
            }
            if self.has_own_stored_count(t) {
                return bad("a list that is stored with a count takes no capacity");
            }
            if let Capacity::PerModel(list) = c {
                let mut seen = HashSet::new();
                for m in list.iter().flat_map(|e| &e.models) {
                    if !self.info.models.iter().any(|x| &x.code == m) {
                        return bad(&format!(
                            "capacity names model {m}, which version.json does not list"
                        ));
                    }
                    if !seen.insert(m) {
                        return bad(&format!("capacity names model {m} twice"));
                    }
                }
            }
        }
        if let Some(n) = &t.name {
            self.check_table_name(t, n)?;
        }
        Ok(())
    }

    /// The `id_key` of a table (ADR 0059). The errors name the table and the property, never a value of a document.
    fn check_id_key(&self, t: &TableDef, k: &IdKey, fields: &[&Field]) -> Result<()> {
        let bad = |m: &str| Err(Error::Spec(format!("table {}: id_key {m}", t.key)));
        if k.key.is_empty() {
            return bad("key is empty");
        }
        if k.key.contains('.') {
            return bad("key has a dot");
        }
        if k.key == "index" {
            return bad("key is index, which an entry already uses");
        }
        if fields
            .iter()
            .any(|f| f.doc_key.as_deref() == Some(k.key.as_str()))
        {
            return bad("key is the doc_key of a field of the record");
        }
        // an inline sub-record (no doc_key of its own) puts its fields on the level of the entry, at any depth
        for (rec, _) in self.inline_records(&t.record).into_iter().skip(1) {
            if let Some(f) = self
                .fields_of(rec)
                .find(|f| f.doc_key.as_deref() == Some(k.key.as_str()))
            {
                return bad(&format!(
                    "key {} is the doc_key of the field {} of the inline record {rec}",
                    k.key, f.key
                ));
            }
        }
        if k.min < 0 {
            return bad("min is negative");
        }
        if k.min > k.max {
            return bad("min is above max");
        }
        Ok(())
    }

    /// The `name` of a table (ADR 0048): `field` and `substitute` are fields of the table's record that a document
    /// holds as one plain value. The errors name the table and the key, never a value.
    fn check_table_name(&self, t: &TableDef, n: &TableName) -> Result<()> {
        if n.substitute.as_deref() == Some(n.field.as_str()) {
            return Err(Error::Spec(format!(
                "table {}: name field and substitute are the same key {}",
                t.key, n.field
            )));
        }
        let keys = std::iter::once(("field", &n.field))
            .chain(n.substitute.as_ref().map(|s| ("substitute", s)));
        for (what, key) in keys {
            let bad = |m: &str| {
                Err(Error::Spec(format!(
                    "table {}: name {what} {key}: {m}",
                    t.key
                )))
            };
            let Some(f) = self.field(key) else {
                return bad("unknown field");
            };
            if f.record != t.record {
                return bad("not a field of the record of the table");
            }
            if f.doc_key.is_none() {
                return bad("the field has no document key");
            }
            if f.secret {
                return bad("a secret field is no name");
            }
            if f.count.is_some() {
                return bad("a field with a count is no name");
            }
            let ok = if what == "field" {
                is_text_type(&f.ty)
            } else {
                is_text_type(&f.ty) || is_number_type(&f.ty)
            };
            if !ok {
                return bad(if what == "field" {
                    "the field is not text"
                } else {
                    "the field is neither text nor a number"
                });
            }
        }
        Ok(())
    }

    /// The conditions of `eligible`: each on a field that every entry of the target table has in a document, with a
    /// value the field can hold.
    fn check_eligible(&self, r: &RefDef) -> Result<()> {
        if r.eligible.is_empty() {
            return Ok(());
        }
        let Some(t) = self.table(&r.table) else {
            return Ok(());
        };
        for c in &r.eligible {
            let bad = |m: &str| {
                Err(Error::Spec(format!(
                    "reference {}: eligible field {}: {m}",
                    r.key, c.field
                )))
            };
            let Some(f) = self.field(&c.field) else {
                return bad("unknown field");
            };
            if f.record != t.record {
                return bad("not a field of the record of the target table");
            }
            if f.doc_key.is_none() {
                return bad("the field has no document key");
            }
            if f.secret {
                return bad("a secret field takes no condition");
            }
            // the document value of these is not one value of the field's type, so no condition could judge it
            if f.count.is_some() {
                return bad("a field with a count takes no condition");
            }
            if f.value_select.is_some() {
                return bad("a field with a value_select takes no condition");
            }
            if f.doc_part.is_some() {
                return bad("a part of a value takes no condition");
            }
            if let Err(m) = c.comparison.check_shape() {
                return bad(&m);
            }
            for v in c.comparison.named() {
                if let Err(m) = self.check_rule_value(f, v) {
                    return bad(&m);
                }
            }
        }
        Ok(())
    }

    fn check_min_members(&self, f: &Field, m: &MinMembers) -> Result<()> {
        let bad = |msg: &str| Err(Error::Spec(format!("field {}: min_members: {msg}", f.key)));
        if f.ty == "bitmap" {
            return bad("a bitmap has no minimum");
        }
        let lists: Vec<MemberList> = self
            .member_lists()
            .into_iter()
            .filter(|l| l.field.key == f.key)
            .collect();
        if lists.is_empty() {
            return bad("no reference names the field or its member records");
        }
        if f.count.is_none_or(|c| m.count > c) {
            return bad("the count is above the count of the field");
        }
        if lists
            .iter()
            .any(|l| l.target.map(|t| &t.key) != lists[0].target.map(|t| &t.key))
        {
            return bad("member records with more than one reference field are not supported");
        }
        if m.below != Below::Fallback {
            return Ok(());
        }
        let Some(fb) = &m.fallback else {
            return bad("fallback needs a fallback member");
        };
        let tagged = lists.iter().any(|l| l.reference.tag.is_some());
        match (tagged, fb.tag) {
            (true, None) => return bad("the fallback of a tagged list needs a tag"),
            (false, Some(_)) => return bad("the references of the list have no tag"),
            (true, Some(v))
                if !lists
                    .iter()
                    .any(|l| l.reference.tag.as_ref().is_some_and(|t| t.value == v)) =>
            {
                return bad("no reference of the list names the fallback tag")
            }
            _ => {}
        }
        // only the reference that the fallback tag names says what the fallback target may be
        for l in &lists {
            let r = l.reference;
            if r.tag.as_ref().map(|t| t.value) != fb.tag {
                continue;
            }
            let (lo, hi) = element_range(self, &r.field)?;
            if i128::from(fb.target) < lo || i128::from(fb.target) > hi {
                return bad("the fallback target does not fit the reference field");
            }
            if r.none.contains(&fb.target) || r.keep.contains(&fb.target) {
                return bad("the fallback target is a none or keep value of the reference");
            }
            let (Some(target), Some(member)) = (l.target, l.field.element.as_deref()) else {
                continue;
            };
            for other in self
                .inline_records(member)
                .into_iter()
                .flat_map(|(r, _)| self.fields_of(r))
            {
                if other.key == target.key
                    || r.tag.as_ref().is_some_and(|t| t.field == other.key)
                    || other.doc_key.is_none()
                    || other.derived
                    || other.default.is_some()
                    || self.derived.iter().any(|d| d.field == other.key)
                {
                    continue;
                }
                return bad(&format!(
                    "the member record field {} needs a default",
                    other.key
                ));
            }
        }
        Ok(())
    }

    /// The member lists of the dictionary: each counted field whose elements a reference names, once per reference.
    pub fn member_lists(&self) -> Vec<MemberList<'_>> {
        let mut out = Vec::new();
        for r in &self.references {
            let Some(f) = self.field(&r.field) else {
                continue;
            };
            if f.ty == "bitmap" {
                continue;
            }
            if f.count.is_some() {
                let container = r.path.rsplit_once('.').map_or("", |(c, _)| c);
                out.push(MemberList {
                    field: f,
                    reference: r,
                    target: None,
                    path: &r.path,
                    place: self.place(self.records_at(container).as_deref(), f),
                });
                continue;
            }
            // member records: the path is `<list>.*.<target>`
            let Some((list, _)) = r.path.rsplit_once(".*.") else {
                continue;
            };
            let container = list.rsplit_once('.').map_or("", |(c, _)| c);
            let at = self.records_at(container);
            for holder in &self.fields {
                // A prefix below no table names no record: then the holder is in none of the table records.
                let in_prefix = match &at {
                    Some(roots) => roots
                        .iter()
                        .any(|(_, records)| records.iter().any(|(r, _)| *r == holder.record)),
                    None => self.tables.iter().all(|t| {
                        self.inline_records(&t.record)
                            .iter()
                            .all(|(r, _)| *r != holder.record)
                    }),
                };
                if in_prefix
                    && holder.count.is_some()
                    && holder.element.as_deref().is_some_and(|e| {
                        self.inline_records(e)
                            .iter()
                            .any(|(r, _)| *r == f.record.as_str())
                    })
                    && self.field_ends_path(holder, list)
                {
                    out.push(MemberList {
                        field: holder,
                        reference: r,
                        target: Some(f),
                        path: list,
                        place: self.place(at.as_deref(), holder),
                    });
                }
            }
        }
        out
    }

    /// `record` and the records it holds through fields without a `doc_key` (their fields are keys of `record` in a
    /// document), each with its offset in `record`.
    pub fn inline_records<'a>(&'a self, record: &'a str) -> Vec<(&'a str, usize)> {
        let mut out = vec![(record, 0)];
        let mut next = 0;
        while let Some(&(rec, base)) = out.get(next) {
            next += 1;
            for f in self.fields_of(rec).filter(|f| f.doc_key.is_none()) {
                if let Some(el) = f.element.as_deref() {
                    if out.iter().all(|(r, _)| *r != el) {
                        out.push((el, base + f.offset));
                    }
                }
            }
        }
        out
    }

    /// The records at the document path `path`, when the path starts at the list of a table: from the table record,
    /// and from each record that holds the table record inline (its fields are keys of the same entry).
    fn records_at(&self, path: &str) -> Option<Vec<RecordsAt<'_>>> {
        let segments: Vec<&str> = path.split('.').collect();
        let (table, rest) = self
            .tables
            .iter()
            .filter_map(|t| {
                let head: Vec<&str> = t.path.split('.').collect();
                let rest = segments.strip_prefix(head.as_slice())?;
                Some((t, rest.strip_prefix(&["*"])?))
            })
            .min_by_key(|(_, rest)| rest.len())?;
        let table = table.record.as_str();
        let holders = self
            .records
            .iter()
            .map(|r| r.key.as_str())
            .filter(|r| *r != table && self.inline_records(r).iter().any(|(i, _)| *i == table));
        let roots: Vec<_> = std::iter::once(table)
            .chain(holders)
            .filter_map(|root| {
                let records = rest.iter().filter(|s| **s != "*").try_fold(
                    self.inline_records(root),
                    |records, s| {
                        let (f, base) = records.iter().find_map(|&(record, base)| {
                            self.fields_of(record)
                                .find(|f| f.doc_key.as_deref() == Some(*s) && f.element.is_some())
                                .map(|f| (f, base + f.offset))
                        })?;
                        let inner = self.inline_records(f.element.as_deref()?);
                        Some(inner.into_iter().map(|(r, o)| (r, base + o)).collect())
                    },
                )?;
                Some((root, records))
            })
            .collect();
        (!roots.is_empty()).then_some(roots)
    }

    /// Where a file holds `field`: the record and the offset in it. A field of a record inside a table record is at its
    /// offset in the table record, else at its offset in the record that holds the table record.
    fn place<'a>(&self, at: Option<&[RecordsAt<'a>]>, field: &'a Field) -> (&'a str, usize) {
        at.into_iter()
            .flatten()
            .find_map(|(root, records)| {
                let (_, base) = records.iter().find(|(r, _)| *r == field.record)?;
                Some((*root, base + field.offset))
            })
            .unwrap_or((field.record.as_str(), field.offset))
    }

    /// Whether the list of the table `t` is stored with a count that the table owns. A count is owned when a layout
    /// has it at the table's own place, or when no layout is open (below) and a record field or region has it. In a
    /// layout that stores the record at several places with different counts and where the path selects none, no place
    /// is the table's own: that layout is open, and the pack may declare a capacity (ADR 0057).
    fn has_own_stored_count(&self, t: &TableDef) -> bool {
        let layouts = || {
            self.formats
                .iter()
                .flat_map(|f| f.layouts.iter().map(move |l| (&f.key, &l.name)))
        };
        if layouts().any(|(f, l)| self.stored_count_of_table(f, l, t).is_some()) {
            return true;
        }
        // a record that another table names too has no own place, unless the path of the table selects one
        if self.shares_record(t)
            && !layouts().any(|(f, l)| self.select_places(self.places(f, l, &t.record), t).1)
        {
            return false;
        }
        let open = layouts().any(|(f, l)| {
            let places = self.places(f, l, &t.record);
            places.len() > 1 && places.iter().any(|p| p.count.is_some())
        });
        !open && self.has_stored_count(&t.record)
    }

    /// Whether any layout stores the list of `record` with a count, in a region or in a counted record field.
    fn has_stored_count(&self, record: &str) -> bool {
        self.regions
            .iter()
            .any(|r| r.record.as_deref() == Some(record) && r.count.is_some())
            || self
                .fields
                .iter()
                .any(|f| f.element.as_deref() == Some(record) && f.count.is_some())
    }

    /// The places of the list of `record` in one layout. A record that another record holds once has the count of
    /// that holder.
    fn places<'a>(&'a self, format: &str, layout: &str, record: &str) -> Vec<Place<'a>> {
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        let mut todo = Vec::new();
        for r in &self.regions {
            if r.format != format || !r.layouts.iter().any(|l| l == layout) {
                continue;
            }
            let Some(rec) = r.record.as_deref() else {
                continue;
            };
            if rec == record {
                out.push(Place {
                    count: r.count,
                    root: rec,
                    chain: Vec::new(),
                });
            }
            todo.push((rec, r.count, rec, Vec::new(), 0));
        }
        while let Some((rec, held, root, chain, depth)) = todo.pop() {
            // a record that holds itself would never end
            if depth > self.records.len() || !seen.insert((rec, held, root, chain.clone())) {
                continue;
            }
            for f in self.fields_of(rec) {
                if let Some(el) = f.element.as_deref() {
                    let count = f.count.or(held);
                    let mut chain: Vec<&str> = chain.clone();
                    chain.extend(f.doc_key.as_deref());
                    if el == record {
                        out.push(Place {
                            count,
                            root,
                            chain: chain.clone(),
                        });
                    }
                    todo.push((el, count, root, chain, depth + 1));
                }
            }
        }
        out
    }

    /// The places of `places` that are the list of the table `t`: the field whose document path is the table's path,
    /// else the regions of the record, else every place; and whether the table path selected them (`true`) or the
    /// fallback did.
    fn select_places<'a>(&self, places: Vec<Place<'a>>, t: &TableDef) -> (Vec<Place<'a>>, bool) {
        let path: Vec<&str> = t.path.split('.').filter(|s| *s != "*").collect();
        let at_path = |p: &Place| {
            if p.chain.is_empty() {
                return false;
            }
            // from a table record the whole document path is known; else the section of the record is not
            let mut roots = self.tables.iter().filter(|o| o.record == p.root).peekable();
            if roots.peek().is_none() {
                return path.len() > p.chain.len() && path.ends_with(&p.chain);
            }
            roots.any(|o| {
                let head = o.path.split('.').filter(|s| *s != "*");
                head.chain(p.chain.iter().copied()).eq(path.iter().copied())
            })
        };
        for (by_path, keep) in [
            (true, &at_path as &dyn Fn(&Place) -> bool),
            (false, &|p: &Place| p.chain.is_empty()),
        ] {
            if places.iter().any(keep) {
                return (places.into_iter().filter(|p| keep(p)).collect(), by_path);
            }
        }
        (places, false)
    }

    /// The count that `layout` of `format` stores the list of `record` with, from the dictionary's regions: the
    /// smallest count of all places.
    pub fn stored_count(&self, format: &str, layout: &str, record: &str) -> Option<usize> {
        self.places(format, layout, record)
            .into_iter()
            .filter_map(|p| p.count)
            .min()
    }

    /// The count that `layout` of `format` stores the list of the table `t` with: that of the table's own place, the
    /// place that its path selects. When the path selects no place and another table names the same record, no place
    /// is the own place of this table and the count is `None` (ADR 0059): equal counts of the places do not change
    /// this. When no other table names the record, the common count of its places is the count.
    pub fn stored_count_of_table(&self, format: &str, layout: &str, t: &TableDef) -> Option<usize> {
        let (places, by_path) = self.select_places(self.places(format, layout, &t.record), t);
        if by_path {
            return places.into_iter().filter_map(|p| p.count).min();
        }
        if self.shares_record(t) {
            return None;
        }
        common_count(places.into_iter())
    }

    /// Whether another table names the record of `t`. When the table path selects no place of that record, no place is
    /// the own place of either table (ADR 0059, which replaces the sentence of ADR 0057 that a place is the own place
    /// when all places have the same count).
    fn shares_record(&self, t: &TableDef) -> bool {
        self.tables
            .iter()
            .any(|o| o.key != t.key && o.record == t.record)
    }

    /// The places that are the own place of the table `t`: the places that its path selects, else every remaining place
    /// when no other table names the record, else none.
    fn own_places<'a>(&self, places: Vec<Place<'a>>, t: &TableDef) -> Vec<Place<'a>> {
        match self.select_places(places, t) {
            (places, true) => places,
            (places, false) if !self.shares_record(t) => places,
            _ => Vec::new(),
        }
    }

    /// The count of the list of `record` when every layout that places it stores it with the same count.
    pub fn common_stored_count(&self, record: &str) -> Option<usize> {
        common_count(self.formats.iter().flat_map(|f| {
            f.layouts
                .iter()
                .flat_map(|l| self.places(&f.key, &l.name, record))
        }))
    }

    /// [`Spec::common_stored_count`] of the table's own place in every layout.
    pub fn common_stored_count_of_table(&self, t: &TableDef) -> Option<usize> {
        common_count(self.formats.iter().flat_map(|f| {
            f.layouts
                .iter()
                .flat_map(|l| self.own_places(self.places(&f.key, &l.name, &t.record), t))
        }))
    }

    fn check_reference(&self, r: &RefDef) -> Result<()> {
        let bad = |m: &str| Err(Error::Spec(format!("reference {}: {m}", r.key)));
        let Some(f) = self.field(&r.field) else {
            return bad(&format!("unknown field {}", r.field));
        };
        let is_bitmap = f.ty == "bitmap";
        if !(is_bitmap || f.ty == "bits" || is_integer_type(&f.ty)) {
            return bad("the field is neither an integer nor a bitmap");
        }
        if !self.field_ends_path(f, &r.path) {
            return bad("the doc_key of the field is not the last segment of path");
        }
        let Some(t) = self.table(&r.table) else {
            return bad(&format!("unknown table {}", r.table));
        };
        if !(r.base == 0 || r.base == 1) {
            return bad("base is 0 or 1");
        }
        if is_bitmap {
            if !r.none.is_empty() || !r.keep.is_empty() {
                return bad("a bitmap has no none or keep values");
            }
            if t.identity == Identity::Id {
                return bad("a bitmap names entries by position or slot");
            }
        } else {
            let (lo, hi) = stored_range(self, &r.field)?;
            for v in r.none.iter().chain(&r.keep).chain(r.fallback.iter()) {
                if i128::from(*v) < lo || i128::from(*v) > hi {
                    return bad(&format!("the value {v} does not fit the field"));
                }
            }
        }
        let is_list = f.count.is_some() && !is_bitmap;
        if let Some(n) = &r.name_field {
            if is_list || is_bitmap {
                return bad("a name_field is only for a reference that holds one value");
            }
            match self.field(n) {
                Some(nf) if nf.record == t.record && nf.doc_key.is_some() => {
                    if !matches!(nf.ty.as_str(), "ascii" | "utf8") || nf.count.is_some() {
                        return bad(&format!("name_field {n} does not decode to a string"));
                    }
                }
                _ => {
                    return bad(&format!(
                        "name_field {n} is not a field of the target record"
                    ));
                }
            }
            if let Some(tn) = &t.name {
                if &tn.field != n {
                    return bad(&format!(
                        "name_field {n} differs from the name field {} of table {}",
                        tn.field, t.key
                    ));
                }
            }
        }
        if is_bitmap && !matches!(r.on_delete, OnDelete::Refuse | OnDelete::Drop) {
            return bad("a bitmap is refused or dropped on delete");
        }
        if let Some(tag) = &r.tag {
            match self.field(&tag.field) {
                None => return bad(&format!("unknown tag field {}", tag.field)),
                Some(t) if t.record != f.record => {
                    return bad("the tag field is not in the record of the reference's field")
                }
                Some(t) if !(t.ty == "bits" || t.ty == "flag" || is_integer_type(&t.ty)) => {
                    return bad("the tag field is not an integer, bits or flag field")
                }
                Some(t) if t.count.is_some() => return bad("the tag field takes no count"),
                Some(t) if t.value_select.is_some() => {
                    return bad("the tag field takes no value_select")
                }
                Some(t) if t.doc_key.is_none() => return bad("the tag field has no doc_key"),
                Some(t) if t.secret => return bad(&format!("the tag field {} is secret", t.key)),
                Some(t) if t.doc_part.is_some() => {
                    return bad(&format!("the tag field {} is a part of a value", t.key))
                }
                Some(t) => {
                    let (lo, hi) = if t.ty == "flag" {
                        (0, 1)
                    } else {
                        range_of(t, t.size)?
                    };
                    if i128::from(tag.value) < lo || i128::from(tag.value) > hi {
                        return bad(&format!(
                            "the tag value {} does not fit the tag field",
                            tag.value
                        ));
                    }
                }
            }
        }
        let drops_records = !is_bitmap && f.count.is_none() && self.drops_member_records(r);
        match r.on_delete {
            OnDelete::Drop
                if !(is_bitmap || (is_list && f.count_from.is_some()) || drops_records) =>
            {
                return bad("drop needs a counted list or a bitmap");
            }
            OnDelete::Gap if !(is_list && !r.none.is_empty()) => {
                return bad("gap needs a list and a none value");
            }
            OnDelete::Clear if r.none.is_empty() => return bad("clear needs a none value"),
            OnDelete::Fallback if r.fallback.is_none() => {
                return bad("fallback needs a fallback target")
            }
            _ => {}
        }
        if r.on_delete != OnDelete::Fallback && r.fallback.is_some() {
            return bad("fallback is only for on_delete fallback");
        }
        Ok(())
    }

    /// Whether the single value of `r` lies in a member record of counted lists only, so that `drop` removes the
    /// record. The entries of a table are no member records.
    fn drops_member_records(&self, r: &RefDef) -> bool {
        let lists: Vec<MemberList> = self
            .member_lists()
            .into_iter()
            .filter(|l| l.reference.key == r.key)
            .collect();
        !lists.is_empty()
            && lists.iter().all(|l| {
                l.field.count_from.is_some() && self.tables.iter().all(|t| t.path != l.path)
            })
    }

    /// The rules between the references of one path: all of them tagged or none, one tag field per field and path,
    /// one reference per tag value.
    fn check_tags(&self) -> Result<()> {
        for (i, r) in self.references.iter().enumerate() {
            let bad = |m: &str| Err(Error::Spec(format!("reference {}: {m}", r.key)));
            for o in self.references[..i].iter().filter(|o| o.path == r.path) {
                match (&o.tag, &r.tag) {
                    (None, None) => {}
                    (Some(a), Some(b)) => {
                        if o.field == r.field && a.field != b.field {
                            return bad(&format!(
                                "reference {} names another tag field for the same path",
                                o.key
                            ));
                        }
                        if a.value == b.value {
                            return bad(&format!(
                                "reference {} has the same tag value on the same path",
                                o.key
                            ));
                        }
                    }
                    _ => {
                        return bad(&format!(
                            "a tagged and an untagged reference on one path (with {})",
                            o.key
                        ))
                    }
                }
            }
        }
        Ok(())
    }

    fn check_derived(&self, d: &DerivedDef) -> Result<()> {
        let bad = |m: &str| Err(Error::Spec(format!("derived {}: {m}", d.key)));
        let Some(f) = self.field(&d.field) else {
            return bad(&format!("unknown field {}", d.field));
        };
        if self.references.iter().any(|r| r.field == d.field) {
            return bad("the target is also a reference field");
        }
        let need = |v: &Option<String>, what: &str| -> Result<()> {
            if v.is_none() {
                return bad(&format!("{what} is missing"));
            }
            Ok(())
        };
        if d.kind != DerivedKind::ClassBitmap {
            need(&d.target, "target")?;
            let ends = match (f.doc_key.as_deref(), d.target.as_deref()) {
                (Some(_), Some(t)) => self.field_ends_path(f, t),
                (k, t) => k == t,
            };
            if !ends {
                return bad("the doc_key of the field is not the last segment of target");
            }
        }
        match d.kind {
            DerivedKind::Count => {
                if d.of_table.is_none() == d.of.is_none() {
                    return bad("count needs exactly one of of_table and of");
                }
                if let Some(t) = &d.of_table {
                    if self.table(t).is_none() {
                        return bad(&format!("unknown table {t}"));
                    }
                }
            }
            DerivedKind::Copy => need(&d.from, "from")?,
            DerivedKind::MemberAt => {
                need(&d.list, "list")?;
                if d.at.is_none() || d.none.is_none() {
                    return bad("member_at needs at and none");
                }
            }
            DerivedKind::Compare => {
                need(&d.left, "left")?;
                if d.right.is_none() == d.constant.is_none() {
                    return bad("compare needs exactly one of right and constant");
                }
                if !matches!(d.op.as_deref(), Some("eq" | "ne")) {
                    return bad("op is eq or ne");
                }
            }
            DerivedKind::ClassBitmap => {
                need(&d.value, "value")?;
                if d.classes.is_empty() {
                    return bad("class_bitmap needs classes");
                }
                for c in &d.classes {
                    if self.field(&c.field).is_none() {
                        return bad(&format!("unknown field {}", c.field));
                    }
                    if c.min > c.max {
                        return bad(&format!("class {}: min is above max", c.field));
                    }
                }
                if let Some(a) = &d.any {
                    if self.field(&a.field).is_none() {
                        return bad(&format!("unknown field {}", a.field));
                    }
                }
            }
            DerivedKind::Referenced => match d.reference.as_deref() {
                None => return bad("referenced needs a reference"),
                Some(r) if self.reference(r).is_none() => {
                    return bad(&format!("unknown reference {r}"))
                }
                _ => {}
            },
        }
        Ok(())
    }

    pub fn table(&self, key: &str) -> Option<&TableDef> {
        self.tables.iter().find(|t| t.key == key)
    }

    pub fn reference(&self, key: &str) -> Option<&RefDef> {
        self.references.iter().find(|r| r.key == key)
    }
}
