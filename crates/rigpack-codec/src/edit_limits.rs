//! The capacity and member minimum rules of table edits (ADR 0046): how many entries a list of a file may hold, and
//! what an edit does to a member list that is over its field count or below its minimum. The rules are the
//! dictionary's; this module knows no radio.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};

use rigpack_spec::{Below, Identity, MemberList, Result, Spec, TableDef};

use crate::check::codes;
use crate::document::Parsed;
use crate::edit::{expand, get, get_mut, split, Engine, Path};
use crate::pack::Kit;

/// The limits of a list or a member list (`list_limits` of `cli_results`). A limit that is not known is absent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct ListLimits {
    /// The most entries or members.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capacity: Option<usize>,
    /// The fewest entries or members.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub minimum: Option<usize>,
}

impl ListLimits {
    /// `None` when neither limit is known.
    pub(crate) fn new(capacity: Option<usize>, minimum: Option<usize>) -> Option<ListLimits> {
        (capacity.is_some() || minimum.is_some()).then_some(ListLimits { capacity, minimum })
    }
}

/// The capacity of a position or id list in a parsed file: the declared one for the file's model, else the count that
/// the file's layout stores the list with.
pub(crate) fn file_capacity(
    kit: &Kit,
    parsed: &Parsed,
    spec: &Spec,
    t: &TableDef,
) -> Result<Option<usize>> {
    if t.identity == Identity::Slot {
        return Ok(None);
    }
    if let Some(c) = &t.capacity {
        return Ok(c.for_model(parsed.detected().model.as_deref()));
    }
    Ok(kit
        .views(parsed)?
        .iter()
        .filter_map(|v| spec.stored_count(&v.format, &v.layout, &t.record))
        .min())
}

/// The elements of a member list that are members: not a `none` value of the reference.
fn members(l: &MemberList, elements: &[Value]) -> usize {
    elements.iter().filter(|e| is_member(l, e)).count()
}

fn is_member(l: &MemberList, element: &Value) -> bool {
    let value = match l.target.and_then(|t| t.doc_key.as_deref()) {
        Some(k) => element.get(k),
        None => Some(element),
    };
    value
        .and_then(Value::as_i64)
        .is_none_or(|n| !l.reference.none.contains(&n))
}

/// Make the stale tail of a counted list (`<doc_key>_tail_hex`) fit a list of `len` elements: freed elements are zero
/// bytes in front of it, new elements overwrite its front.
fn fit_tail(parent: &mut Map<String, Value>, doc_key: &str, free_bytes: usize) {
    let name = format!("{doc_key}_tail_hex");
    let Some(Value::String(h)) = parent.get(&name) else {
        return;
    };
    let want = free_bytes * 2;
    let new = match h.len().checked_sub(want) {
        Some(drop) => h.get(drop..).unwrap_or_default().to_owned(),
        None => "0".repeat(want - h.len()) + h,
    };
    if new.is_empty() {
        parent.remove(&name);
    } else {
        parent.insert(name, new.into());
    }
}

/// What an edit did, for the member list rules.
pub(crate) enum Change<'c> {
    /// The entry at this path is new: its lists have no earlier state.
    New(Path),
    /// Lists changed in place; `before` is the document before the change. A delete names its table and the key of the
    /// deleted entry.
    Since {
        before: &'c Value,
        deleted: Option<(&'c TableDef, i64)>,
    },
}

impl<'a> Engine<'a> {
    /// Apply the rules of the member lists to the document: a list over the count of its field is refused with
    /// `table-full`, a list below its minimum with `min-members`, or the fallback member is set.
    pub(crate) fn member_rules(&mut self, change: &Change) {
        let spec: &'a Spec = self.spec;
        for l in spec.member_lists() {
            for path in expand(&self.doc, l.path) {
                if self.in_dead_slot(&path) {
                    continue;
                }
                self.member_list_rules(&l, &path, change);
            }
        }
    }

    /// Whether the path lies in an entry of a slot table that is not live.
    fn in_dead_slot(&self, path: &[String]) -> bool {
        self.spec
            .tables
            .iter()
            .filter(|t| t.identity == Identity::Slot)
            .any(|t| {
                let head = split(&t.path);
                path.starts_with(&head)
                    && path
                        .get(head.len())
                        .and_then(|i| i.parse::<i64>().ok())
                        .is_some_and(|i| !self.live(t).contains(&i))
            })
    }

    fn member_list_rules(&mut self, l: &MemberList, path: &[String], change: &Change) {
        let Some(elements) = get(&self.doc, path).and_then(Value::as_array) else {
            return;
        };
        let (len, now) = (elements.len(), members(l, elements));
        let earlier = match change {
            Change::New(prefix) => {
                if !path.starts_with(prefix) {
                    return;
                }
                None
            }
            Change::Since { before, .. } => get(before, path)
                .and_then(Value::as_array)
                .map(|a| (a.len(), members(l, a))),
        };
        let field = l.field;
        let cap = field.count.unwrap_or(0);
        if len > cap {
            self.member_finding(
                codes::TABLE_FULL,
                l,
                path,
                format!("{} holds at most {cap} elements", path.join(".")),
            );
            return;
        }
        if earlier.is_some_and(|(before_len, _)| before_len != len) {
            self.fit_list_tail(l, path, len);
        }
        let Some(min) = &field.min_members else {
            return;
        };
        let lowered = earlier.is_none_or(|(_, before)| now < before);
        if now >= min.count || !lowered {
            return;
        }
        if min.below == Below::Fallback && self.set_fallback(l, path, change) {
            return;
        }
        self.member_finding(
            codes::MIN_MEMBERS,
            l,
            path,
            format!("{} must keep {} member(s)", path.join("."), min.count),
        );
    }

    /// Set the fallback member of a list without a member; `false` when that is not possible.
    fn set_fallback(&mut self, l: &MemberList, path: &[String], change: &Change) -> bool {
        let spec: &'a Spec = self.spec;
        let r = l.reference;
        let Some(fb) = l
            .field
            .min_members
            .as_ref()
            .and_then(|m| m.fallback.as_ref())
        else {
            return false;
        };
        let Some(t) = spec.table(&r.table) else {
            return false;
        };
        let base = Self::base(t, r);
        let mut target = fb.target;
        if let Change::Since {
            deleted: Some((from, key)),
            ..
        } = change
        {
            if from.key == t.key {
                if target - base == *key {
                    return false;
                }
                if t.identity == Identity::Position && target - base > *key {
                    target -= 1;
                }
            }
        }
        if !self.names_live_entry(t, target - base) {
            return false;
        }
        let member = match l.target {
            None => Value::from(target),
            Some(f) => {
                let mut m = Map::new();
                let record = l.field.element.as_deref().unwrap_or(&f.record);
                for other in spec
                    .inline_records(record)
                    .into_iter()
                    .flat_map(|(r, _)| spec.fields_of(r))
                {
                    if let (Some(k), Some(d)) = (&other.doc_key, &other.default) {
                        m.insert(k.clone(), d.clone());
                    }
                }
                m.insert(f.doc_key.clone().unwrap_or_default(), target.into());
                Value::Object(m)
            }
        };
        let cap = l.field.count.unwrap_or(0);
        let Some(Value::Array(a)) = get_mut(&mut self.doc, path) else {
            return false;
        };
        // a counted list takes it at the end, a fixed array at the first element that is not a member
        let free = match l.field.count_from {
            Some(_) => None,
            None => a.iter().position(|e| !is_member(l, e)),
        };
        match free {
            Some(i) => a[i] = member,
            None if a.len() < cap => a.push(member),
            None => return false,
        }
        let len = a.len();
        self.fit_list_tail(l, path, len);
        true
    }

    fn names_live_entry(&self, t: &TableDef, key: i64) -> bool {
        match t.identity {
            Identity::Slot => self.live(t).contains(&key),
            Identity::Position => {
                usize::try_from(key).is_ok_and(|k| self.entries(t).is_ok_and(|e| k < e.len()))
            }
            Identity::Id => self.id_key(t).is_some_and(|idk| {
                self.entries(t).is_ok_and(|e| {
                    e.iter()
                        .any(|e| e.get(&idk).and_then(Value::as_i64) == Some(key))
                })
            }),
        }
    }

    fn fit_list_tail(&mut self, l: &MemberList, path: &[String], len: usize) {
        let f = l.field;
        let (Some(cap), Some(_), Some((_, parent))) = (f.count, &f.count_from, path.split_last())
        else {
            return;
        };
        let each = f.size / cap.max(1);
        if let Some(Value::Object(m)) = get_mut(&mut self.doc, parent) {
            fit_tail(
                m,
                f.doc_key.as_deref().unwrap_or_default(),
                cap.saturating_sub(len) * each,
            );
        }
    }

    /// A finding about a member list: the field as rule, the list as path, the field's offset and region.
    fn member_finding(&mut self, code: &str, l: &MemberList, path: &[String], message: String) {
        let f = l.field;
        let element = path
            .iter()
            .find_map(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let at = self
            .loc
            .field(l.place.0, element, l.place.1)
            .unwrap_or((0, String::new()));
        let mut finding = self.finding(code, &f.key, at, message);
        finding.path = Some(path.join("."));
        self.findings.push(finding);
    }
}

/// The capacity of every position and id list of a parsed file that has one, by table key.
pub(crate) fn file_capacities(
    kit: &Kit,
    parsed: &Parsed,
    spec: &Spec,
) -> Result<BTreeMap<String, usize>> {
    let mut out = BTreeMap::new();
    for t in &spec.tables {
        if let Some(c) = file_capacity(kit, parsed, spec, t)? {
            out.insert(t.key.clone(), c);
        }
    }
    Ok(out)
}

#[cfg(test)]
#[path = "edit_limits_tests.rs"]
mod tests;
