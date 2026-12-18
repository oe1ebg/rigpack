//! Eligible targets of a reference (ADR 0046 D5): which entries an edit may name, and which values of an edited
//! document break that rule. A stored value that an edit leaves as it is stays, whatever its target is. The rules are
//! the dictionary's; this module knows no radio and puts no value of a document in a message.

use std::collections::BTreeMap;

use serde_json::Value;

use rigpack_spec::{Identity, RefDef, Spec, TableDef};

use crate::edit::{expand, get, split, Path};
use crate::edit_api::{held, live_entries};
use crate::field_type::FieldTypes;
use crate::format::walker::Codec;
use crate::tag;

/// Whether the entry that the stored value `n` of `r` names meets every condition of `r`. `None`: the value names no
/// live entry (a `none` or `keep` value, or a dangling one), so there is nothing to judge.
pub(crate) fn judge(spec: &Spec, doc: &Value, r: &RefDef, n: i64) -> Option<bool> {
    if r.none.contains(&n) || r.keep.contains(&n) {
        return None;
    }
    let t = spec.table(&r.table)?;
    let key = n - crate::edit::Engine::base(t, r);
    let (index, _) = live_entries(spec, t, doc)
        .ok()?
        .into_iter()
        .find(|(_, k)| *k == key)?;
    let entry = get(doc, &split(&t.path))?.get(index)?.as_object()?;
    // both sides count as they are after the build: an edit holds a text as the caller gave it, and the dictionary may
    // name a text with padding that the field does not keep
    let codec = Codec::new(spec, FieldTypes::NONE);
    Some(r.eligible.iter().all(|c| {
        spec.field(&c.field).is_some_and(|f| {
            f.doc_key
                .as_deref()
                .and_then(|k| held(entry, k))
                .is_some_and(|v| {
                    let mut comparison = c.comparison.clone();
                    if matches!(f.ty.as_str(), "ascii" | "utf8" | "utf16be" | "utf16le") {
                        let named = comparison.value.iter_mut();
                        for x in named.chain(comparison.values.iter_mut().flatten()) {
                            *x = codec.as_built(f, x);
                        }
                    }
                    comparison.holds(&codec.as_built(f, v))
                })
        })
    }))
}

/// Whether the concrete path lies in an entry of a slot table that is not live: the user sees no such value.
fn in_dead_slot(spec: &Spec, doc: &Value, path: &[String]) -> bool {
    spec.tables
        .iter()
        .filter(|t| t.identity == Identity::Slot)
        .any(|t| {
            let head = split(&t.path);
            path.starts_with(&head)
                && path
                    .get(head.len())
                    .and_then(|i| i.parse::<usize>().ok())
                    .is_some_and(|i| {
                        live_entries(spec, t, doc)
                            .is_ok_and(|l| l.iter().all(|(index, _)| *index != i))
                    })
        })
}

/// Whether the list at the document path pattern `path` is the list of a table.
fn is_table(spec: &Spec, path: &str) -> bool {
    spec.tables.iter().any(|t: &TableDef| t.path == path)
}

/// One stored value of a reference with conditions.
struct Named<'a> {
    r: &'a RefDef,
    /// Where the value is.
    path: Path,
    /// The field that holds it: the member list for a member record, else `path`.
    field: Path,
    value: i64,
}

fn named<'a>(spec: &'a Spec, doc: &Value) -> Vec<Named<'a>> {
    let mut out = Vec::new();
    for r in spec.references.iter().filter(|r| !r.eligible.is_empty()) {
        let member = r
            .path
            .rsplit_once(".*.")
            .is_some_and(|(list, _)| !is_table(spec, list));
        for path in expand(doc, &r.path) {
            let Some(v) = get(doc, &path) else {
                continue;
            };
            if !tag::applies_at(spec, r, doc, &path) || in_dead_slot(spec, doc, &path) {
                continue;
            }
            let field = if member {
                path[..path.len().saturating_sub(2)].to_vec()
            } else {
                path.clone()
            };
            let values: Vec<i64> = match v {
                Value::Array(a) => a.iter().filter_map(Value::as_i64).collect(),
                other => other.as_i64().into_iter().collect(),
            };
            for value in values {
                out.push(Named {
                    r,
                    path: path.clone(),
                    field: field.clone(),
                    value,
                });
            }
        }
    }
    out
}

/// How often each field names each target under each reference.
fn counts<'a>(all: &[Named<'a>]) -> BTreeMap<(&'a str, Path, i64), usize> {
    let mut out = BTreeMap::new();
    for n in all {
        *out.entry((n.r.key.as_str(), n.field.clone(), n.value))
            .or_insert(0) += 1;
    }
    out
}

/// A value that an edit must not leave behind.
#[derive(Debug)]
pub(crate) struct Broken<'a> {
    pub(crate) r: &'a RefDef,
    /// Where the value is (for the offset and the region).
    pub(crate) at: Path,
    /// The path the finding names: the field for a value the edit newly names, else the value.
    pub(crate) path: Path,
}

/// The values inside the entry at `entry` that name an ineligible target.
pub(crate) fn in_entry<'a>(spec: &'a Spec, doc: &Value, entry: &[String]) -> Vec<Broken<'a>> {
    named(spec, doc)
        .into_iter()
        .filter(|n| n.path.starts_with(entry) && judge(spec, doc, n.r, n.value) == Some(false))
        .map(|n| Broken {
            r: n.r,
            at: n.path,
            path: n.field,
        })
        .collect()
}

/// The values of `after` that name an ineligible target and either do so more often than in `before`, or whose target
/// was eligible in `before`. Both documents hold stored values and address their entries in the same way.
pub(crate) fn broken<'a>(spec: &'a Spec, before: &Value, after: &Value) -> Vec<Broken<'a>> {
    let now = named(spec, after);
    if now.is_empty() {
        return Vec::new();
    }
    let (earlier, later) = (counts(&named(spec, before)), counts(&now));
    let mut out: Vec<Broken> = Vec::new();
    for n in now {
        if judge(spec, after, n.r, n.value) != Some(false) {
            continue;
        }
        let key = (n.r.key.as_str(), n.field.clone(), n.value);
        let newly = later.get(&key) > earlier.get(&key);
        if !newly && judge(spec, before, n.r, n.value) != Some(true) {
            continue;
        }
        let path = if newly { n.field } else { n.path.clone() };
        let found = Broken {
            r: n.r,
            at: n.path,
            path,
        };
        if !out
            .iter()
            .any(|b| b.r.key == found.r.key && b.path == found.path)
        {
            out.push(found);
        }
    }
    out
}

#[cfg(test)]
#[path = "eligible_tests.rs"]
mod tests;
