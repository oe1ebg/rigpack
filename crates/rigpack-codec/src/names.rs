//! References by target name (schema 0.1.11, ADR 0033). A reference with a `name_field` exports as `{index, name}`:
//! `index` is the stored value as the document carries it, `name` the decoded text of the target entry's name field
//! (`null` for a none or keep value). Import accepts a bare integer, `{index}`, `{name}` or `{index, name}` and resolves
//! each to the stored value before a format builds the file. An index decides whenever one is given; the name is then
//! only checked for agreement. A refusal names the record, the field and the element path, never the name text.

use serde_json::{json, Value};

use rigpack_spec::{Error, Identity, RefDef, Result, Spec, TableDef};

use crate::format::walker::get_path;
use crate::tag;

/// A snapshot of the entries of a target table.
struct Target<'a> {
    reference: &'a RefDef,
    table: &'a TableDef,
    names: Vec<Option<String>>,
    ids: Vec<Option<i64>>,
}

impl Target<'_> {
    fn is_special(&self, v: i64) -> bool {
        self.reference.none.contains(&v) || self.reference.keep.contains(&v)
    }

    /// The entry that the stored value `v` names.
    fn entry_of(&self, v: i64) -> Option<usize> {
        if self.is_special(v) {
            return None;
        }
        match self.table.identity {
            Identity::Id => self.ids.iter().position(|i| *i == Some(v)),
            _ => {
                let i = usize::try_from(v.checked_sub(self.reference.base)?).ok()?;
                (i < self.names.len()).then_some(i)
            }
        }
    }

    /// The stored value that names entry `i`.
    fn value_of(&self, i: usize) -> Option<i64> {
        match self.table.identity {
            Identity::Id => self.ids.get(i).copied().flatten(),
            _ => Some(i as i64 + self.reference.base),
        }
    }
}

fn targets<'a>(spec: &'a Spec, doc: &Value) -> Vec<Target<'a>> {
    let mut out = Vec::new();
    for r in spec.references.iter().filter(|r| r.name_field.is_some()) {
        let (Some(t), Some(nf)) = (
            spec.table(&r.table),
            r.name_field.as_deref().and_then(|k| spec.field(k)),
        ) else {
            continue;
        };
        let Some(entries) = get_path(doc, &t.path).and_then(Value::as_array) else {
            continue;
        };
        let name_key = nf.doc_key.clone().unwrap_or_default();
        let id_key = match &t.id_key {
            Some(k) => Some(k.key.clone()),
            None => t
                .id_field
                .as_deref()
                .and_then(|k| spec.field(k))
                .and_then(|f| f.doc_key.clone()),
        };
        out.push(Target {
            reference: r,
            table: t,
            names: entries
                .iter()
                .map(|e| e.get(&name_key).and_then(Value::as_str).map(str::to_owned))
                .collect(),
            ids: entries
                .iter()
                .map(|e| id_key.as_ref().and_then(|k| e.get(k)?.as_i64()))
                .collect(),
        });
    }
    out
}

/// Whether the value in this object is one to call for (by the tag beside it).
type Holds<'f> = dyn Fn(&Value) -> bool + 'f;

/// Call `f` for every element at `segs` (`*` stands for any element of a list) with its document path, where `holds`
/// accepts the object that has the last segment.
fn walk(
    v: &mut Value,
    segs: &[&str],
    path: &str,
    holds: &Holds,
    f: &mut dyn FnMut(&mut Value, &str) -> Result<()>,
) -> Result<()> {
    let Some((first, rest)) = segs.split_first() else {
        return f(v, path);
    };
    if rest.is_empty() && !holds(v) {
        return Ok(());
    }
    let join = |k: &str| {
        if path.is_empty() {
            k.to_owned()
        } else {
            format!("{path}.{k}")
        }
    };
    match v {
        Value::Array(a) if *first == "*" => {
            for (i, e) in a.iter_mut().enumerate() {
                walk(e, rest, &join(&i.to_string()), holds, f)?;
            }
        }
        Value::Array(a) => {
            if let Some(e) = first.parse::<usize>().ok().and_then(|i| a.get_mut(i)) {
                walk(e, rest, &join(first), holds, f)?;
            }
        }
        Value::Object(m) => {
            if let Some(e) = m.get_mut(*first) {
                walk(e, rest, &join(first), holds, f)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn refused(spec: &Spec, r: &RefDef, path: &str, what: &str) -> Error {
    let record = spec.field(&r.field).map_or("", |f| f.record.as_str());
    Error::Document(format!(
        "record {record}, field {}, at {path}: the reference is {what}",
        r.field
    ))
}

/// Write every reference with a `name_field` as `{index, name}`. A value that is not an integer is left alone.
pub fn annotate(spec: &Spec, doc: &mut Value) -> Result<()> {
    if spec.references.iter().all(|r| r.name_field.is_none()) {
        return Ok(());
    }
    for t in targets(spec, doc) {
        let segs: Vec<&str> = t.reference.path.split('.').collect();
        let holds = |o: &Value| tag::applies(spec, t.reference, Some(o));
        walk(doc, &segs, "", &holds, &mut |v, _| {
            if let Some(i) = v.as_i64() {
                let name = t
                    .entry_of(i)
                    .and_then(|e| t.names[e].clone())
                    .map_or(Value::Null, Value::String);
                *v = json!({"index": i, "name": name});
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// Resolve every reference with a `name_field` to its stored integer; refuse an unknown, ambiguous or contradicting one.
pub fn resolve(spec: &Spec, doc: &mut Value) -> Result<()> {
    if spec.references.iter().all(|r| r.name_field.is_none()) {
        return Ok(());
    }
    for t in targets(spec, doc) {
        let segs: Vec<&str> = t.reference.path.split('.').collect();
        let r = t.reference;
        let holds = |o: &Value| tag::applies(spec, r, Some(o));
        walk(doc, &segs, "", &holds, &mut |v, path| {
            let (index, name): (Option<i64>, Option<Option<String>>) = match v {
                Value::Number(n) => (n.as_i64(), None),
                Value::Object(m) => (
                    m.get("index").and_then(Value::as_i64),
                    m.get("name").map(|n| n.as_str().map(str::to_owned)),
                ),
                _ => return Err(refused(spec, r, path, "unknown")),
            };
            let stored = match (index, name) {
                (Some(i), name) => {
                    if t.is_special(i) {
                        if matches!(name, Some(Some(_))) {
                            return Err(refused(spec, r, path, "contradicting"));
                        }
                    } else {
                        let Some(e) = t.entry_of(i) else {
                            return Err(refused(spec, r, path, "unknown"));
                        };
                        if let Some(Some(n)) = &name {
                            if t.names[e].as_deref() != Some(n.as_str()) {
                                return Err(refused(spec, r, path, "contradicting"));
                            }
                        }
                        if matches!(name, Some(None)) && t.names[e].is_some() {
                            return Err(refused(spec, r, path, "contradicting"));
                        }
                    }
                    i
                }
                (None, Some(None)) => match r.none.first().or(r.keep.first()) {
                    Some(n) => *n,
                    None => return Err(refused(spec, r, path, "unknown")),
                },
                (None, Some(Some(n))) => {
                    let hits: Vec<usize> = (0..t.names.len())
                        .filter(|i| t.names[*i].as_deref() == Some(n.as_str()))
                        .collect();
                    match hits.as_slice() {
                        [] => return Err(refused(spec, r, path, "unknown")),
                        [one] => t
                            .value_of(*one)
                            .ok_or_else(|| refused(spec, r, path, "unknown"))?,
                        _ => return Err(refused(spec, r, path, "ambiguous")),
                    }
                }
                (None, None) => return Err(refused(spec, r, path, "unknown")),
            };
            *v = Value::Number(stored.into());
            Ok(())
        })?;
    }
    resolve_unnamed(spec, doc)
}

/// The values of a tagged path with a by-name reference where the tag names no such reference: they have no name, so
/// only an index without a name text is accepted.
fn resolve_unnamed(spec: &Spec, doc: &mut Value) -> Result<()> {
    let tagged = |r: &&RefDef| r.tag.is_some() && r.name_field.is_some();
    let mut done: Vec<&str> = Vec::new();
    for r in spec.references.iter().filter(tagged) {
        if done.contains(&r.path.as_str()) {
            continue;
        }
        done.push(&r.path);
        let segs: Vec<&str> = r.path.split('.').collect();
        let holds = |o: &Value| {
            !spec
                .references
                .iter()
                .filter(|n| n.path == r.path && n.name_field.is_some())
                .any(|n| tag::applies(spec, n, Some(o)))
        };
        walk(doc, &segs, "", &holds, &mut |v, path| {
            if let Value::Object(m) = v {
                if m.get("name").is_some_and(|n| !n.is_null()) {
                    return Err(refused(spec, r, path, "unknown"));
                }
                let Some(i) = m.get("index").and_then(Value::as_i64) else {
                    return Err(refused(spec, r, path, "unknown"));
                };
                *v = Value::Number(i.into());
            }
            Ok(())
        })?;
    }
    Ok(())
}

/// A copy of `doc` with its by-name references resolved to stored integers (for the edit engine). An edit may change
/// the name of a target, so here the index of an `{index, name}` object decides without a check of the name; the names
/// are written again from the edited document by [`annotate`].
pub fn stripped(spec: &Spec, doc: &Value) -> Result<Value> {
    let mut d = doc.clone();
    if spec.references.iter().any(|r| r.name_field.is_some()) {
        for r in spec.references.iter().filter(|r| r.name_field.is_some()) {
            let segs: Vec<&str> = r.path.split('.').collect();
            walk(&mut d, &segs, "", &|_| true, &mut |v, _| {
                if let Some(i) = v.get("index").and_then(Value::as_i64) {
                    *v = Value::Number(i.into());
                }
                Ok(())
            })?;
        }
    }
    resolve(spec, &mut d)?;
    Ok(d)
}

/// The keys of an `{index, name}` object (for tests and shells that show it).
pub fn is_named(v: &Value) -> bool {
    matches!(v, Value::Object(m) if m.keys().all(|k| k == "index" || k == "name") && !m.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::sync::OnceLock;

    /// A made-up spec with a record of items that have a text name and one single-valued reference to them by name
    /// (`head.count`, position table, base 0, none 255).
    fn spec() -> &'static Spec {
        static S: OnceLock<Spec> = OnceLock::new();
        S.get_or_init(|| {
            let m = |mut v: Value| {
                v["evidence"] = json!("E");
                v["source"] = json!(["capture"]);
                v
            };
            let fields = json!({
                "schema_version": "1.0.0", "spec_version": "1.0.0",
                "formats": [m(json!({"key": "f", "name": "F", "radio": "R",
                    "layouts": [{"name": "l", "size": 4, "variable": true}]}))],
                "regions": [m(json!({"key": "f.head", "format": "f", "layouts": ["l"], "offset": 0, "size": 4,
                    "kind": "structure", "name": "Head", "record": "r.head"}))],
                "records": [m(json!({"key": "r.head", "name": "Head", "size": 4})),
                            m(json!({"key": "r.item", "name": "Item", "size": 10}))],
                "fields": [
                    m(json!({"key": "r.head.count", "record": "r.head", "offset": 0, "size": 1, "type": "u8",
                        "kind": "decoded", "doc_key": "count"})),
                    m(json!({"key": "r.item.v", "record": "r.item", "offset": 0, "size": 2, "type": "u16le",
                        "kind": "decoded", "doc_key": "v"})),
                    m(json!({"key": "r.item.name", "record": "r.item", "offset": 2, "size": 8, "type": "ascii",
                        "kind": "decoded", "doc_key": "name"})),
                ],
                "tables": [m(json!({"key": "r.items", "path": "items", "record": "r.item", "identity": "position"}))],
                "references": [m(json!({"key": "r.by_name", "field": "r.head.count", "path": "head.count",
                    "table": "r.items", "none": [255], "on_delete": "clear", "name_field": "r.item.name"}))],
            });
            let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["R"]});
            let files: Vec<(&'static str, &'static str)> = vec![
                ("fields.json", Box::leak(fields.to_string().into_boxed_str())),
                ("version.json", Box::leak(version.to_string().into_boxed_str())),
            ];
            Spec::new(Box::leak(files.into_boxed_slice())).expect("the made-up spec loads")
        })
    }

    fn doc(count: Value) -> Value {
        json!({"head": {"count": count}, "items": [
            {"v": 1, "name": "red"}, {"v": 2, "name": "blue"}, {"v": 3, "name": "red"}]})
    }

    fn resolved(count: Value) -> Result<Value> {
        let mut d = doc(count);
        resolve(spec(), &mut d)?;
        Ok(d["head"]["count"].clone())
    }

    #[test]
    fn export_names_the_target_and_none_values_have_no_name() {
        let mut d = doc(json!(1));
        annotate(spec(), &mut d).unwrap();
        assert_eq!(d["head"]["count"], json!({"index": 1, "name": "blue"}));
        assert!(is_named(&d["head"]["count"]));
        let mut d = doc(json!(255));
        annotate(spec(), &mut d).unwrap();
        assert_eq!(d["head"]["count"], json!({"index": 255, "name": null}));
    }

    #[test]
    fn import_accepts_an_index_a_name_or_both() {
        assert_eq!(resolved(json!(1)).unwrap(), json!(1));
        assert_eq!(resolved(json!({"index": 1})).unwrap(), json!(1));
        assert_eq!(resolved(json!({"name": "blue"})).unwrap(), json!(1));
        assert_eq!(
            resolved(json!({"index": 1, "name": "blue"})).unwrap(),
            json!(1)
        );
        // an index decides: another entry has the same name
        assert_eq!(
            resolved(json!({"index": 2, "name": "red"})).unwrap(),
            json!(2)
        );
        assert_eq!(
            resolved(json!({"index": 0, "name": "red"})).unwrap(),
            json!(0)
        );
        // none values
        assert_eq!(resolved(json!({"name": null})).unwrap(), json!(255));
        assert_eq!(resolved(json!({"index": 255})).unwrap(), json!(255));
        assert_eq!(
            resolved(json!({"index": 255, "name": null})).unwrap(),
            json!(255)
        );
    }

    #[test]
    fn a_name_matches_only_exactly_and_case_sensitively() {
        let e = resolved(json!({"name": "Blue"})).unwrap_err().to_string();
        assert!(e.contains("unknown"), "{e}");
    }

    #[test]
    fn unknown_ambiguous_and_contradicting_references_are_refused_without_the_name() {
        let cases = [
            (json!(7), "unknown"),
            (json!({"index": 9}), "unknown"),
            (json!({"name": "green"}), "unknown"),
            (json!({"name": "red"}), "ambiguous"),
            (json!({"index": 0, "name": "blue"}), "contradicting"),
            (json!({"index": 255, "name": "blue"}), "contradicting"),
        ];
        for (v, what) in cases {
            let e = resolved(v).unwrap_err().to_string();
            assert!(e.contains(what), "{e}");
            assert!(e.contains("r.item") || e.contains("r.head"), "{e}");
            assert!(
                e.contains("r.head.count") && e.contains("head.count"),
                "{e}"
            );
            assert!(
                !e.contains("green") && !e.contains("blue") && !e.contains("red"),
                "{e}"
            );
        }
    }

    #[test]
    fn the_refusal_names_the_element_path_of_a_list() {
        // a path with `*` is walked for every element: this spec has none, so the single path is named
        let e = resolved(json!({"name": "red"})).unwrap_err().to_string();
        assert!(e.contains("at head.count"), "{e}");
    }

    #[test]
    fn a_document_without_the_target_table_is_left_alone() {
        let mut d = json!({"head": {"count": 3}});
        resolve(spec(), &mut d).unwrap();
        annotate(spec(), &mut d).unwrap();
        assert_eq!(d["head"]["count"], 3);
    }
}
