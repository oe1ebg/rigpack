//! Tables, references and derived values of `fields.json` (schema 0.1.5, ADR 0016): the rules an edit of a table
//! (add, delete, move) follows. They are loaded into typed values by [`Spec::new`](crate::Spec::new), which makes
//! every semantic check of them here, once. Every error names the key of the entry.

use std::collections::HashSet;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::schema::check_property_version;
use crate::spec::{mask_of, Spec};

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
    /// Document path of the liveness bitmap (slot tables).
    #[serde(default)]
    pub live: Option<String>,
    #[serde(default)]
    pub sort: Option<SortDef>,
    #[serde(default)]
    pub min_live: Option<usize>,
}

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

/// The list rules of fields schema 1.2.0 (ADR 0046) that the kit does not build yet: the list of `fields.json` whose
/// entries have the property, and the property. A step that builds a rule removes its line.
const UNBUILT_LIST_RULES: [(&str, &str); 4] = [
    ("tables", "capacity"),
    ("fields", "min_members"),
    ("references", "tag"),
    ("references", "eligible"),
];

/// Refuse the list rules that are not built, so that no pack loads with a rule that has no effect. `fields` is the
/// `fields.json` that passed its schema and `declared` its `schema_version`.
pub(crate) fn refuse_unbuilt_list_rules(fields: &Value, declared: &str) -> Result<()> {
    for (list, property) in UNBUILT_LIST_RULES {
        let used_at = fields[list]
            .as_array()
            .into_iter()
            .flatten()
            .find(|x| x.get(property).is_some())
            .and_then(|x| x["key"].as_str());
        check_property_version("fields.json", declared, (1, 2, 0), property, used_at)?;
        if let Some(key) = used_at {
            return Err(Error::Spec(format!(
                "fields.json: {key} uses {property}, which this kit does not support yet"
            )));
        }
    }
    Ok(())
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

/// The stored range of an integer or bits field.
fn stored_range(spec: &Spec, key: &str) -> Result<(i128, i128)> {
    let f = spec
        .field(key)
        .ok_or_else(|| Error::Spec(format!("{key}: unknown field")))?;
    let bits = match mask_of(f)? {
        Some(m) => m.count_ones(),
        None => (f.size.min(8) * 8) as u32,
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

impl Spec {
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
        match (t.identity, &t.id_field) {
            (Identity::Id, None) => return bad("identity id needs id_field"),
            (Identity::Id, Some(k)) => match self.field(k) {
                Some(f)
                    if f.record == t.record && is_integer_type(&f.ty) && f.doc_key.is_some() => {}
                _ => {
                    return bad(&format!(
                        "id_field {k} is not an integer field of the record"
                    ))
                }
            },
            (_, Some(_)) => return bad("id_field is only for identity id"),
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
            {
                return bad(&format!("sort key {} is not a field of the record", s.key));
            }
            if s.direction != "asc" && s.direction != "desc" {
                return bad("sort direction is asc or desc");
            }
        }
        Ok(())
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
        if f.doc_key.as_deref() != Some(last_segment(&r.path)) {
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
        }
        if is_bitmap && !matches!(r.on_delete, OnDelete::Refuse | OnDelete::Drop) {
            return bad("a bitmap is refused or dropped on delete");
        }
        match r.on_delete {
            OnDelete::Drop if !(is_bitmap || (is_list && f.count_from.is_some())) => {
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
            if f.doc_key.as_deref() != d.target.as_deref().map(last_segment) {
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
