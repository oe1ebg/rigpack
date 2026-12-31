//! The capacity and member minimum rules of table edits (ADR 0046): how many entries a list of a file may hold, and
//! what an edit does to a member list that is over its field count or below its minimum. The rules are the
//! dictionary's; this module knows no radio.

use std::collections::BTreeMap;

use serde::Serialize;
use serde_json::{Map, Value};

use rigpack_spec::{Below, Identity, MemberList, Result, Spec, TableDef};

use crate::check::codes;
use crate::document::Parsed;
use crate::edit::{expand, get, get_mut, split, Engine, Locator, Path};
use crate::eligible;
use crate::format::walker::set_path;
use crate::pack::Kit;
use crate::tag;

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
    if let Some(k) = &t.id_key {
        return Ok(Some(k.size()));
    }
    if let Some(c) = &t.capacity {
        return Ok(c.for_model(parsed.detected().model.as_deref()));
    }
    Ok(kit
        .views(parsed)?
        .iter()
        .filter_map(|v| spec.stored_count_of_table(&v.format, &v.layout, t))
        .min())
}

/// One member list with all its references: more than one when a tag chooses the table (ADR 0046).
struct Group<'a> {
    lists: Vec<MemberList<'a>>,
}

impl<'a> Group<'a> {
    fn list(&self) -> &MemberList<'a> {
        &self.lists[0]
    }

    /// The member lists of the dictionary, each once.
    fn all(spec: &'a Spec, loc: &Locator) -> Vec<Group<'a>> {
        let mut out: Vec<Group> = Vec::new();
        for l in member_lists_in_file(spec, loc) {
            let same = |g: &&mut Group| {
                let o = g.list();
                o.field.key == l.field.key
                    && o.path == l.path
                    && o.target.map(|t| &t.key) == l.target.map(|t| &t.key)
            };
            match out.iter_mut().find(same) {
                Some(g) => g.lists.push(l),
                None => out.push(Group { lists: vec![l] }),
            }
        }
        out
    }
}

/// The member lists as the file holds them. A list that layouts declare with different holder records keeps the
/// holders of the file's layout; a list with no holder in the file keeps them all.
pub(crate) fn member_lists_in_file<'a>(spec: &'a Spec, loc: &Locator) -> Vec<MemberList<'a>> {
    let all = spec.member_lists();
    let held: Vec<bool> = all.iter().map(|l| loc.holds(spec, l.place.0)).collect();
    let target = |l: &MemberList<'a>| l.target.map(|t| &t.key);
    let keep: Vec<bool> = all
        .iter()
        .zip(&held)
        .map(|(l, &h)| {
            h || !all
                .iter()
                .zip(&held)
                .any(|(o, &oh)| oh && o.path == l.path && target(o) == target(l))
        })
        .collect();
    all.into_iter()
        .zip(keep)
        .filter_map(|(l, k)| k.then_some(l))
        .collect()
}

/// The elements of the list at `path` that are members.
fn members(spec: &Spec, g: &Group, doc: &Value, path: &[String]) -> usize {
    let holder = path.split_last().and_then(|(_, parent)| get(doc, parent));
    get(doc, path).and_then(Value::as_array).map_or(0, |a| {
        a.iter().filter(|e| is_member(spec, g, holder, e)).count()
    })
}

/// A member is an element that a reference applies to and that is no `none` value of that reference. The tag is in the
/// member record, or beside a list of plain values (`holder`).
fn is_member(spec: &Spec, g: &Group, holder: Option<&Value>, element: &Value) -> bool {
    let target = g.list().target.and_then(|t| t.doc_key.as_deref());
    let (value, tags) = match target {
        Some(k) => (element.get(k), Some(element)),
        None => (Some(element), holder),
    };
    g.lists
        .iter()
        .find(|l| tag::applies(spec, l.reference, tags))
        .is_some_and(|l| {
            value
                .and_then(Value::as_i64)
                .is_none_or(|n| !l.reference.none.contains(&n))
        })
}

/// Make the stale tail of a counted list (`<name>_tail_hex`, `name` is the last segment of the list path) fit a list of `len` elements: freed elements are zero
/// bytes in front of it, new elements overwrite its front.
fn fit_tail(parent: &mut Map<String, Value>, list_name: &str, free_bytes: usize) {
    let name = format!("{list_name}_tail_hex");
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
        for g in Group::all(spec, self.loc) {
            for path in expand(&self.doc, g.list().path) {
                if self.in_dead_slot(&path) {
                    continue;
                }
                self.member_list_rules(&g, &path, change);
            }
        }
    }

    /// Whether the path lies in an entry of a slot table that is not live.
    pub(crate) fn in_dead_slot(&self, path: &[String]) -> bool {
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

    fn member_list_rules(&mut self, g: &Group, path: &[String], change: &Change) {
        let l = g.list();
        let spec: &'a Spec = self.spec;
        let Some(elements) = get(&self.doc, path).and_then(Value::as_array) else {
            return;
        };
        let (len, now) = (elements.len(), members(spec, g, &self.doc, path));
        let earlier = match change {
            Change::New(prefix) => {
                if !path.starts_with(prefix) {
                    return;
                }
                None
            }
            Change::Since { before, .. } => get(before, path)
                .and_then(Value::as_array)
                .map(|a| (a.len(), members(spec, g, before, path))),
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
        if min.below == Below::Fallback && self.set_fallback(g, path, change) {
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
    fn set_fallback(&mut self, g: &Group, path: &[String], change: &Change) -> bool {
        let spec: &'a Spec = self.spec;
        let l = g.list();
        let Some(fb) = l
            .field
            .min_members
            .as_ref()
            .and_then(|m| m.fallback.as_ref())
        else {
            return false;
        };
        let Some(r) = g
            .lists
            .iter()
            .map(|l| l.reference)
            .find(|r| r.tag.as_ref().map(|t| t.value) == fb.tag)
        else {
            return false;
        };
        // one tag for the whole list: it stays, so the fallback member needs the list to hold its tag already
        let holder = path
            .split_last()
            .and_then(|(_, parent)| get(&self.doc, parent));
        if l.target.is_none() && !tag::applies(spec, r, holder) {
            return false;
        }
        let holder = holder.cloned();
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
        if !r.eligible.is_empty()
            && self
                .recomputed()
                .is_ok_and(|doc| eligible::judge(spec, &doc, r, target) == Some(false))
        {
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
                        set_path(&mut m, k, d.clone());
                    }
                }
                m.insert(f.doc_key.clone().unwrap_or_default(), target.into());
                if let Some(tag) = &r.tag {
                    let key = spec.field(&tag.field).and_then(|f| f.doc_key.clone());
                    let value = tag::document_value(spec, &tag.field, tag.value);
                    let (Some(key), Some(value)) = (key, value) else {
                        return false;
                    };
                    set_path(&mut m, &key, value);
                }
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
            None => a
                .iter()
                .position(|e| !is_member(spec, g, holder.as_ref(), e)),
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
        let (Some(cap), Some(_), Some((last, parent))) =
            (f.count, &f.count_from, path.split_last())
        else {
            return;
        };
        let each = f.size / cap.max(1);
        if let Some(Value::Object(m)) = get_mut(&mut self.doc, parent) {
            fit_tail(m, last, cap.saturating_sub(len) * each);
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
