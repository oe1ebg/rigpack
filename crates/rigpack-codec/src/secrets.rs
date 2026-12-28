//! Secret fields (SPEC R20). A field or a region that the dictionary marks `secret` is redacted in every export: its
//! value is replaced by the marker `{"redacted": true}`. The values go to a separate [`Secrets`] map (path to
//! value), which a lossless export writes as a secrets document. An import fills the markers from that document,
//! or from the secrets of an original file, or it refuses ([`SecretsSource`]).
//!
//! Secret values never appear in an error, a finding or a log: the errors of this module name paths only, and
//! [`Secrets`] prints paths only.
//!
//! Paths: dotted keys, `[i]` for an element of a list, and `[name=N,offset=O]` for an entry of `unknown_hex`
//! (entries are matched by their name and offset, not by position).

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

use rigpack_spec::{Error, Region, Result, Spec};

use crate::format::walker::{doc_name, get_path_mut};

/// The marker that stands for a redacted value in an export.
pub fn marker() -> Value {
    serde_json::json!({ "redacted": true })
}

/// The path of a secret that lies at the document path `path`: a number is an element of a list.
pub(crate) fn path_of(path: &[String]) -> String {
    let mut out = String::new();
    for seg in path {
        if !seg.is_empty() && seg.bytes().all(|b| b.is_ascii_digit()) {
            out.push_str(&format!("[{seg}]"));
        } else {
            if !out.is_empty() {
                out.push('.');
            }
            out.push_str(seg);
        }
    }
    out
}

/// Is `v` the marker of a redacted value?
pub fn is_marker(v: &Value) -> bool {
    v.as_object()
        .is_some_and(|m| m.len() == 1 && m.get("redacted") == Some(&Value::Bool(true)))
}

/// The secret values of a file, by path. `Debug` shows the paths, never the values.
#[derive(Clone, Default, PartialEq)]
pub struct Secrets(BTreeMap<String, Value>);

impl fmt::Debug for Secrets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.keys()).finish()
    }
}

impl Secrets {
    pub fn new() -> Self {
        Secrets::default()
    }

    pub fn insert(&mut self, path: impl Into<String>, value: Value) {
        self.0.insert(path.into(), value);
    }

    pub fn get(&self, path: &str) -> Option<&Value> {
        self.0.get(path)
    }

    pub fn paths(&self) -> impl Iterator<Item = &str> {
        self.0.keys().map(String::as_str)
    }

    /// Every secret with its path.
    pub(crate) fn iter(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.0.iter()
    }

    /// Keep the secrets whose path satisfies `keep`.
    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&str) -> bool) {
        self.0.retain(|p, _| keep(p));
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The secrets after the entries of tables moved: the secrets of the entry that came from the entry `i` of the
    /// first document go to the place `j` that the entry has now. `origins` maps a table key to the entry of the first
    /// document that each entry now holds (`None`: an added entry, which has no secret). A secret of a table that is
    /// not in `origins` stays where it is. A secret of an entry that no longer exists is dropped.
    pub(crate) fn follow(
        &self,
        spec: &Spec,
        origins: &BTreeMap<String, Vec<Option<usize>>>,
    ) -> Secrets {
        let tables: Vec<(&str, &Vec<Option<usize>>)> = origins
            .iter()
            .filter_map(|(k, o)| spec.table(k).map(|t| (t.path.as_str(), o)))
            .collect();
        let mut out = BTreeMap::new();
        'next: for (path, value) in &self.0 {
            for (list, origin) in &tables {
                let Some(rest) = path.strip_prefix(&format!("{list}[")) else {
                    continue;
                };
                let Some((n, tail)) = rest.split_once(']') else {
                    continue;
                };
                let Ok(i) = n.parse::<usize>() else { continue };
                if let Some(j) = origin.iter().position(|o| *o == Some(i)) {
                    out.insert(format!("{list}[{j}]{tail}"), value.clone());
                }
                continue 'next;
            }
            out.insert(path.clone(), value.clone());
        }
        Secrets(out)
    }

    /// The secrets document of a lossless export: `radio`, `source` (as in the document) and `secrets`. It is
    /// sensitive: the caller decides where it is stored.
    pub fn to_document(&self, radio: &str, source: Option<&Value>) -> Value {
        let mut m = Map::new();
        m.insert("radio".into(), radio.into());
        if let Some(s) = source {
            m.insert("source".into(), s.clone());
        }
        m.insert(
            "secrets".into(),
            Value::Object(self.0.iter().map(|(k, v)| (k.clone(), v.clone())).collect()),
        );
        Value::Object(m)
    }

    /// The secrets of a secrets document.
    pub fn from_document(doc: &Value) -> Result<Secrets> {
        let m = doc
            .get("secrets")
            .and_then(Value::as_object)
            .ok_or_else(|| Error::Document("not a secrets document (no secrets object)".into()))?;
        Ok(Secrets(
            m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        ))
    }
}

/// Where an import takes the secrets from.
#[derive(Clone, Default)]
pub enum SecretsSource {
    /// Nowhere: an import of a document with redacted values is refused.
    #[default]
    Refuse,
    /// A secrets document (the lossless export's second file).
    Document(Value),
    /// The secrets of an original file the user names (`Parsed::secrets`).
    Original(Secrets),
}

impl fmt::Debug for SecretsSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SecretsSource::Refuse => f.write_str("Refuse"),
            SecretsSource::Document(_) => f.write_str("Document(..)"),
            SecretsSource::Original(s) => write!(f, "Original({s:?})"),
        }
    }
}

fn join(prefix: &str, key: &str) -> String {
    if prefix.is_empty() {
        key.to_owned()
    } else {
        format!("{prefix}.{key}")
    }
}

/// Redact the secret fields of one record entry of a document. `entry` is the object the record decoded into (or
/// the document itself for a top-level record), `prefix` its path. With `all`, every field of the record is
/// secret (the record belongs to a secret region). Sub-records are followed by their `doc_key`.
pub fn redact_record(
    spec: &Spec,
    record: &str,
    entry: &mut Value,
    prefix: &str,
    all: bool,
    secrets: &mut Secrets,
) {
    for f in spec.record_fields(record) {
        let secret = all || f.secret;
        if f.ty == "record" {
            let Some(el) = f.element.as_deref() else {
                continue;
            };
            match (&f.doc_key, f.count) {
                (Some(k), Some(_)) => {
                    if let Some(Value::Array(items)) = get_path_mut(entry, k) {
                        for (i, item) in items.iter_mut().enumerate() {
                            let p = format!("{}[{i}]", join(prefix, k));
                            redact_record(spec, el, item, &p, secret, secrets);
                        }
                    }
                }
                (Some(k), None) => {
                    if let Some(v) = get_path_mut(entry, k) {
                        redact_record(spec, el, v, &join(prefix, k), secret, secrets);
                    }
                }
                (None, None) => redact_record(spec, el, entry, prefix, secret, secrets),
                (None, Some(_)) => {}
            }
        } else if secret {
            if let Some(k) = &f.doc_key {
                if let Some(slot) = get_path_mut(entry, k) {
                    if !is_marker(slot) {
                        let value = std::mem::replace(slot, marker());
                        secrets.insert(join(prefix, k), value);
                    }
                }
            }
        }
    }
}

/// Redact the bytes that a document lists in `unknown_hex` for the secret regions `regions` of `layout`: the
/// `unknown_hex` (or `zero`) content of an entry named like a secret region is replaced by the marker.
pub fn redact_unknown_hex(
    layout: &str,
    regions: &[&Region],
    doc: &mut Value,
    secrets: &mut Secrets,
) {
    let names: Vec<String> = regions
        .iter()
        .filter(|r| r.secret)
        .map(|r| doc_name(r, layout))
        .collect();
    let Some(Value::Array(list)) = doc.get_mut("unknown_hex") else {
        return;
    };
    for e in list {
        let Some(o) = e.as_object_mut() else { continue };
        let name = o.get("name").and_then(Value::as_str).unwrap_or_default();
        if !names.iter().any(|n| n == name) {
            continue;
        }
        let path = unknown_path(o);
        for key in ["unknown_hex", "b64z", "sha256"] {
            if let Some(v) = o.get_mut(key) {
                if !is_marker(v) {
                    let value = std::mem::replace(v, marker());
                    secrets.insert(format!("{path}.{key}"), value);
                }
            }
        }
    }
}

fn unknown_path(o: &Map<String, Value>) -> String {
    format!(
        "unknown_hex[name={},offset={}]",
        o.get("name").and_then(Value::as_str).unwrap_or_default(),
        o.get("offset").and_then(Value::as_u64).unwrap_or_default()
    )
}

/// The paths of the redacted markers in a document.
pub fn markers(doc: &Value) -> Vec<String> {
    let mut out = Vec::new();
    walk(doc, "", &mut |p, _| out.push(p.to_owned()));
    out
}

/// Visit every marker with its path.
fn walk(v: &Value, path: &str, f: &mut dyn FnMut(&str, &Value)) {
    if is_marker(v) {
        f(path, v);
        return;
    }
    match v {
        Value::Object(m) => {
            for (k, x) in m {
                walk(x, &join(path, k), f);
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                walk(x, &child_path(path, i, x), f);
            }
        }
        _ => {}
    }
}

/// Replace every marker of `doc` with its secret from `source`. A document without markers is left alone. A marker
/// without a secret (or any marker with [`SecretsSource::Refuse`]) is an error that names paths only.
pub fn fill(doc: &mut Value, source: &SecretsSource) -> Result<()> {
    let paths = markers(doc);
    if paths.is_empty() {
        return Ok(());
    }
    let secrets = match source {
        SecretsSource::Refuse => {
            return Err(Error::Document(format!(
                "the document has {} redacted secret value(s) ({}); give a secrets document or an original file",
                paths.len(),
                preview(&paths)
            )))
        }
        SecretsSource::Document(d) => Secrets::from_document(d)?,
        SecretsSource::Original(s) => s.clone(),
    };
    let missing: Vec<&String> = paths.iter().filter(|p| secrets.get(p).is_none()).collect();
    if !missing.is_empty() {
        let m: Vec<String> = missing.iter().map(|p| (*p).clone()).collect();
        return Err(Error::Document(format!(
            "no secret value for {} redacted path(s) ({})",
            m.len(),
            preview(&m)
        )));
    }
    fill_in(doc, "", &secrets);
    Ok(())
}

fn preview(paths: &[String]) -> String {
    let mut s = paths.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if paths.len() > 3 {
        s.push_str(", ...");
    }
    s
}

fn child_path(path: &str, i: usize, x: &Value) -> String {
    match (path == "unknown_hex", x.as_object()) {
        (true, Some(o)) => unknown_path(o),
        _ => format!("{path}[{i}]"),
    }
}

fn fill_in(v: &mut Value, path: &str, secrets: &Secrets) {
    if is_marker(v) {
        if let Some(s) = secrets.get(path) {
            *v = s.clone();
        }
        return;
    }
    match v {
        Value::Object(m) => {
            for (k, x) in m.iter_mut() {
                fill_in(x, &join(path, k), secrets);
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter_mut().enumerate() {
                let p = child_path(path, i, x);
                fill_in(x, &p, secrets);
            }
        }
        _ => {}
    }
}

/// Does the dictionary mark anything secret?
pub fn has_secrets(spec: &Spec) -> bool {
    spec.fields.iter().any(|f| f.secret) || spec.regions.iter().any(|r| r.secret)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::demo_spec;
    use serde_json::json;

    #[test]
    fn markers_are_recognised_exactly() {
        assert!(is_marker(&marker()));
        assert!(!is_marker(&json!({"redacted": false})));
        assert!(!is_marker(&json!({"redacted": true, "x": 1})));
        assert!(!is_marker(&json!("redacted")));
    }

    #[test]
    fn redact_record_follows_sub_records_and_whole_secret_records() {
        let s = demo_spec();
        let mut e =
            json!({"title": "T", "pin": 1234, "limits": [{"a": 1, "b": 2}, {"a": 3, "b": 4}]});
        let mut found = Secrets::new();
        redact_record(s, "demo.settings", &mut e, "settings", false, &mut found);
        assert_eq!(found.paths().collect::<Vec<_>>(), ["settings.pin"]);
        assert_eq!(e["pin"], marker());
        assert_eq!(e["title"], "T");
        // a second pass finds the marker and takes nothing
        let mut again = Secrets::new();
        redact_record(s, "demo.settings", &mut e, "settings", false, &mut again);
        assert!(again.is_empty());
        // `all`: every field of the record, nested records included, is secret
        let mut e2 = json!({"title": "T", "bank": [1], "pin": 5, "level": 1, "limit": 2, "limits": [{"a": 1, "b": 2}, {"a": 3, "b": 4}]});
        let mut all = Secrets::new();
        redact_record(s, "demo.settings", &mut e2, "", true, &mut all);
        assert!(all.paths().any(|p| p == "limits[1].b") && all.paths().any(|p| p == "title"));
        assert_eq!(all.len(), 9);
        assert_eq!(all.get("limits[0].a"), Some(&json!(1)));
        // a key the entry lacks is skipped
        let mut sparse = json!({"title": "T"});
        let mut none = Secrets::new();
        redact_record(s, "demo.settings", &mut sparse, "x", false, &mut none);
        assert!(none.is_empty());
    }

    #[test]
    fn fill_restores_values_by_path_and_checks_everything_first() {
        let mut doc = json!({"a": {"b": marker()}, "list": [1, marker()], "unknown_hex": [{"name": "v", "offset": 4, "unknown_hex": marker()}]});
        assert_eq!(
            markers(&doc),
            ["a.b", "list[1]", "unknown_hex[name=v,offset=4].unknown_hex"]
        );
        let mut s = Secrets::new();
        s.insert("a.b", json!("x"));
        s.insert("list[1]", json!(2));
        // one path missing: nothing is filled
        let before = doc.clone();
        let e = fill(&mut doc, &SecretsSource::Original(s.clone()))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("unknown_hex[name=v,offset=4].unknown_hex"),
            "{e}"
        );
        assert_eq!(doc, before);
        s.insert("unknown_hex[name=v,offset=4].unknown_hex", json!("aa"));
        fill(&mut doc, &SecretsSource::Original(s)).unwrap();
        assert_eq!(
            doc,
            json!({"a": {"b": "x"}, "list": [1, 2], "unknown_hex": [{"name": "v", "offset": 4, "unknown_hex": "aa"}]})
        );
        // no markers: every source is fine, even Refuse
        fill(&mut doc, &SecretsSource::Refuse).unwrap();
    }

    #[test]
    fn long_path_lists_are_cut_in_messages() {
        let mut doc = json!({"a": marker(), "b": marker(), "c": marker(), "d": marker()});
        let e = fill(&mut doc, &SecretsSource::Refuse)
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("4 redacted secret value(s) (a, b, c, ...)"),
            "{e}"
        );
    }

    #[test]
    fn secrets_documents_round_trip() {
        let mut s = Secrets::new();
        s.insert("x", json!(1));
        let d = s.to_document("R", Some(&json!({"format": "f"})));
        assert_eq!(Secrets::from_document(&d).unwrap(), s);
        assert_eq!(d["radio"], "R");
        let bare = s.to_document("R", None);
        assert!(bare.get("source").is_none());
        assert!(Secrets::from_document(&json!({})).is_err());
        assert!(Secrets::new().is_empty() && !s.is_empty());
    }

    #[test]
    fn redact_unknown_hex_takes_secret_regions_only() {
        let s = demo_spec();
        let regions: Vec<&Region> = s.regions_of("demo_image", "image").collect();
        let mut doc = json!({"unknown_hex": [
            {"name": "vault", "offset": 68, "length": 4, "unknown_hex": "09080706"},
            {"name": "other", "offset": 0, "length": 1, "unknown_hex": "01"},
            {"name": "vault", "offset": 90, "length": 1, "zero": true, "sha256": "ab"},
            "not an entry"]});
        let mut found = Secrets::new();
        redact_unknown_hex("image", &regions, &mut doc, &mut found);
        assert_eq!(doc["unknown_hex"][0]["unknown_hex"], marker());
        assert_eq!(doc["unknown_hex"][1]["unknown_hex"], "01");
        assert_eq!(doc["unknown_hex"][2]["sha256"], marker());
        assert_eq!(found.len(), 2);
        // a document without the list, or a region list without secrets, is left alone
        let mut none = json!({"a": 1});
        redact_unknown_hex("image", &regions, &mut none, &mut found);
        assert_eq!(none, json!({"a": 1}));
        assert!(has_secrets(s));
    }
}
