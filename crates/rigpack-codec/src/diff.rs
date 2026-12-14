//! `diff` (SPEC R5, capability F20): the differences between two files of the same radio, by meaning. Named
//! differences come first (the radio documents of both files compared key by key: `path: old -> new`); the byte
//! ranges that remain are the differing bytes no decoded field explains (see [`crate::dump::unexplained_ranges`]).
//!
//! List elements are matched by an identity (a slot number, an id, a name), never by position, so that a record
//! that moved is not reported as many changes. The identity keys and the order of the sections are options.

use serde::Serialize;
use serde_json::Value;

use rigpack_spec::{Error, Result};

use crate::document::{ExportMode, ExportOptions, Parsed};
use crate::dump::{self, View};
use crate::format::walker::Codec;
use crate::secrets::{marker, Secrets};

/// One named difference: a path in the document and the two values (`None` = absent on that side).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Difference {
    pub path: String,
    pub old: Option<Value>,
    pub new: Option<Value>,
}

/// A range of differing bytes that no named difference explains.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ByteRange {
    pub offset: usize,
    pub length: usize,
    pub region: String,
}

/// The result of comparing two files.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiffReport {
    pub radio: String,
    pub named: Vec<Difference>,
    pub ranges: Vec<ByteRange>,
    /// Why the byte comparison was not made (different formats or layouts), if so.
    pub bytes_skipped: Option<String>,
}

impl DiffReport {
    /// True when the files differ in any way found.
    pub fn differs(&self) -> bool {
        !self.named.is_empty() || !self.ranges.is_empty()
    }

    /// The report as JSON (`diff.schema.json`): the serialised report plus `differs`.
    pub fn to_json(&self) -> Value {
        let mut v = serde_json::to_value(self).expect("a diff report is plain data");
        v["differs"] = Value::Bool(self.differs());
        v
    }
}

/// How two documents are compared.
#[derive(Debug, Clone)]
pub struct DiffOptions {
    /// Keys that identify a list element, in order of preference. Each entry is a list of keys that are used
    /// together (`["band", "index"]`). The first entry whose keys the element has gives its identity; an element
    /// without any is identified by its position.
    pub identity: Vec<Vec<String>>,
    /// Top-level keys in the order the named differences are listed; other keys follow in document order, then
    /// `vendor` and `unknown_hex`.
    pub section_order: Vec<String>,
    /// Top-level keys that describe where a document came from, not what it holds; never compared.
    pub ignored: Vec<String>,
}

impl Default for DiffOptions {
    fn default() -> Self {
        let keys = |k: &[&str]| k.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        DiffOptions {
            identity: vec![
                keys(&["slot"]),
                keys(&["id"]),
                keys(&["index"]),
                keys(&["name"]),
            ],
            section_order: Vec::new(),
            ignored: keys(&["source"]),
        }
    }
}

impl DiffOptions {
    fn identity_of(&self, item: &Value, pos: usize) -> String {
        let Some(o) = item.as_object() else {
            return format!("{pos}");
        };
        let get = |k: &String| o.get(k).map(|v| v.to_string().trim_matches('"').to_owned());
        for combo in &self.identity {
            let vals: Option<Vec<String>> = combo.iter().map(get).collect();
            if let Some(vals) = vals {
                let parts: Vec<String> = combo
                    .iter()
                    .zip(vals)
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                return parts.join(",");
            }
        }
        format!("{pos}")
    }

    fn rank(&self, path: &str) -> usize {
        let top = path.split(['.', '[']).next().unwrap_or("");
        if let Some(i) = self.section_order.iter().position(|s| s == top) {
            return i;
        }
        let n = self.section_order.len();
        match top {
            "vendor" => n + 2,
            "unknown_hex" => n + 3,
            _ => n + 1,
        }
    }
}

fn walk(
    o: &DiffOptions,
    path: &str,
    a: Option<&Value>,
    b: Option<&Value>,
    out: &mut Vec<Difference>,
) {
    match (a, b) {
        (Some(Value::Object(x)), Some(Value::Object(y))) => {
            let mut keys: Vec<&String> = x.keys().collect();
            keys.extend(y.keys().filter(|k| !x.contains_key(*k)));
            for k in keys {
                let p = if path.is_empty() {
                    k.clone()
                } else {
                    format!("{path}.{k}")
                };
                walk(o, &p, x.get(k), y.get(k), out);
            }
        }
        // an array of plain values (bit lists, byte lists) is one value: positions carry no identity
        (Some(Value::Array(x)), Some(Value::Array(y)))
            if x.iter().chain(y).all(|e| !e.is_object() && !e.is_array()) =>
        {
            if x != y {
                out.push(Difference {
                    path: path.to_owned(),
                    old: Some(Value::Array(x.clone())),
                    new: Some(Value::Array(y.clone())),
                });
            }
        }
        (Some(Value::Array(x)), Some(Value::Array(y))) => {
            let ids = |v: &[Value]| -> Vec<String> {
                v.iter()
                    .enumerate()
                    .map(|(i, e)| o.identity_of(e, i))
                    .collect()
            };
            let (xi, yi) = (ids(x), ids(y));
            // positional ids ("3") are only comparable by position; duplicates fall back to position as well
            let unique = |ids: &[String]| {
                let mut s: Vec<&String> = ids.iter().collect();
                s.sort();
                s.dedup();
                s.len() == ids.len()
            };
            let by_id = unique(&xi) && unique(&yi);
            let ids_x = if by_id {
                xi
            } else {
                (0..x.len()).map(|i| i.to_string()).collect()
            };
            let ids_y = if by_id {
                yi
            } else {
                (0..y.len()).map(|i| i.to_string()).collect()
            };
            let mut order: Vec<&String> = ids_x.iter().collect();
            order.extend(ids_y.iter().filter(|i| !ids_x.contains(i)));
            for id in order {
                let ex = ids_x.iter().position(|i| i == id).map(|i| &x[i]);
                let ey = ids_y.iter().position(|i| i == id).map(|i| &y[i]);
                walk(o, &format!("{path}[{id}]"), ex, ey, out);
            }
        }
        (a, b) => {
            if a != b {
                out.push(Difference {
                    path: path.to_owned(),
                    old: a.cloned(),
                    new: b.cloned(),
                });
            }
        }
    }
}

/// The named differences between two radio documents (the `ignored` top-level keys are skipped), in section order.
pub fn diff_documents(old: &Value, new: &Value, options: &DiffOptions) -> Vec<Difference> {
    let strip = |v: &Value| -> Value {
        let mut v = v.clone();
        if let Value::Object(m) = &mut v {
            for k in &options.ignored {
                m.remove(k);
            }
        }
        v
    };
    let mut out = Vec::new();
    walk(options, "", Some(&strip(old)), Some(&strip(new)), &mut out);
    out.sort_by_key(|d| options.rank(&d.path)); // stable: document order within a section
    out
}

/// Compare two parsed files: both are exported (plain) and compared as documents, then the bytes are compared. Files
/// of different radios are refused. `old_views` and `new_views` come from `Format::views`. Secret values are
/// redacted in the exports and never shown; a secret that differs is listed once at its path, with the marker.
pub fn diff(
    codec: &Codec,
    old: (&Parsed, &[View]),
    new: (&Parsed, &[View]),
    options: &DiffOptions,
) -> Result<DiffReport> {
    let (ro, rn) = (&old.0.detected().radio, &new.0.detected().radio);
    if ro != rn {
        return Err(Error::Request(format!(
            "cannot compare files of different radios ({ro} and {rn})"
        )));
    }
    let opts = ExportOptions {
        mode: ExportMode::Plain,
    };
    let (da, db) = (old.0.export(opts.clone())?, new.0.export(opts)?);
    let mut named = diff_documents(&da, &db, options);
    let unknown = named_unknown(&named);
    let extra: Vec<Difference> = secret_differences(&old.0.secrets(), &new.0.secrets(), &marker())
        .into_iter()
        .filter(|s| !named.iter().any(|d| d.path == s.path))
        .collect();
    named.extend(extra);
    named.sort_by_key(|d| options.rank(&d.path)); // stable: secrets follow the values of their section
    let (ranges, skipped) = match dump::unexplained_ranges(codec, old.1, new.1)? {
        Some(r) => (
            r.into_iter()
                .filter(|u| !explained_as_unknown(codec, old.1, &u.region, &unknown))
                .map(|u| ByteRange {
                    offset: u.offset,
                    length: u.length,
                    region: u.region,
                })
                .collect(),
            None,
        ),
        None => (
            Vec::new(),
            Some(
                "the files differ in format or layout; bytes are not comparable region by region"
                    .to_owned(),
            ),
        ),
    };
    Ok(DiffReport {
        radio: ro.clone(),
        named,
        ranges,
        bytes_skipped: skipped,
    })
}

/// The secrets that differ between two files, each once at its document path, with the redaction marker on each
/// side where the secret is present. No secret value is copied. A secret of an undecoded region (`unknown_hex[...]`)
/// is left to the byte ranges, which report it by offset and region.
fn secret_differences(old: &Secrets, new: &Secrets, mark: &Value) -> Vec<Difference> {
    let mut paths: Vec<&str> = old.paths().collect();
    paths.extend(new.paths().filter(|p| old.get(p).is_none()));
    paths.sort_unstable();
    paths
        .into_iter()
        .filter(|p| !p.starts_with("unknown_hex[") && old.get(p) != new.get(p))
        .map(|p| Difference {
            path: p.to_owned(),
            old: old.get(p).map(|_| mark.clone()),
            new: new.get(p).map(|_| mark.clone()),
        })
        .collect()
}

/// The `unknown_hex` entries of a document list the undecoded bytes of a region under its document name
/// (`walker::doc_name`, optionally prefixed `<container>:`). A named difference at `unknown_hex[name=N,...]`
/// therefore explains the differing bytes of the region with that document name.
fn named_unknown(named: &[Difference]) -> Vec<String> {
    named
        .iter()
        .filter_map(|d| {
            let rest = d.path.strip_prefix("unknown_hex[name=")?;
            let end = rest.find([',', ']'])?;
            Some(rest[..end].to_owned())
        })
        .collect()
}

fn explained_as_unknown(codec: &Codec, views: &[View], region_key: &str, names: &[String]) -> bool {
    let all = dump::resolve_all(codec.spec, views);
    let Some(r) = all.iter().map(|x| &x.region).find(|r| r.key == region_key) else {
        return false;
    };
    if !matches!(r.kind.as_str(), "unknown" | "zero" | "unused") {
        return false;
    }
    r.layouts.iter().any(|l| {
        let dn = crate::format::walker::doc_name(r, l);
        names
            .iter()
            .any(|n| *n == dn || n.ends_with(&format!(":{dn}")))
    })
}

/// Short text of a value for a `path: old -> new` line.
pub fn show(v: &Option<Value>) -> String {
    match v {
        None => "(absent)".to_owned(),
        Some(x) => {
            let t = x.to_string();
            match t.char_indices().nth(80) {
                Some((i, _)) => format!("{}...", &t[..i]),
                None => t,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_json_form_of_a_report_follows_the_diff_schema() {
        use rigpack_spec::schema::validate;
        let report = DiffReport {
            radio: "Demo".into(),
            named: vec![
                Difference {
                    path: "settings.apo".into(),
                    old: Some(json!(1)),
                    new: None,
                },
                Difference {
                    path: "channels[1]".into(),
                    old: None,
                    new: Some(json!({"name": "A"})),
                },
            ],
            ranges: vec![ByteRange {
                offset: 4,
                length: 2,
                region: "demo.vault".into(),
            }],
            bytes_skipped: Some("different layouts".into()),
        };
        let j = report.to_json();
        validate("diff.schema.json", &j, "diff").unwrap();
        assert_eq!(j["differs"], json!(report.differs()));
        assert_eq!(j["named"][0]["new"], Value::Null);
        let same = DiffReport {
            radio: "Demo".into(),
            named: vec![],
            ranges: vec![],
            bytes_skipped: None,
        };
        let j = same.to_json();
        validate("diff.schema.json", &j, "diff").unwrap();
        assert_eq!(j["differs"], json!(false));
        // an extra key and a range of length 0 are refused
        let mut extra = report.to_json();
        extra["more"] = json!(1);
        assert!(validate("diff.schema.json", &extra, "x").is_err());
        let mut zero = report.to_json();
        zero["ranges"][0]["length"] = json!(0);
        assert!(validate("diff.schema.json", &zero, "x").is_err());
    }

    fn d(a: &Value, b: &Value) -> Vec<Difference> {
        diff_documents(a, b, &DiffOptions::default())
    }

    #[test]
    fn identical_documents_have_no_differences() {
        let x = json!({"channels": [{"slot": 1, "name": "A"}], "settings": {"apo": 1}});
        assert!(d(&x, &x).is_empty());
    }

    #[test]
    fn scalar_and_nested_changes_are_named_by_path() {
        let a = json!({"settings": {"apo": 1, "dimmer": {"level": 2}}, "model_code": "X"});
        let b = json!({"settings": {"apo": 3, "dimmer": {"level": 2}}, "model_code": "Y"});
        let o = DiffOptions {
            section_order: vec!["settings".into()],
            ..DiffOptions::default()
        };
        let r = diff_documents(&a, &b, &o);
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].path, "settings.apo");
        assert_eq!(
            (r[0].old.clone(), r[0].new.clone()),
            (Some(json!(1)), Some(json!(3)))
        );
        assert_eq!(r[1].path, "model_code");
    }

    #[test]
    fn list_elements_are_matched_by_slot_not_position() {
        let a = json!({"channels": [{"slot": 1, "name": "A"}, {"slot": 2, "name": "B"}]});
        let b = json!({"channels": [{"slot": 2, "name": "B2"}]});
        let r = d(&a, &b);
        let paths: Vec<&str> = r.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(paths, ["channels[slot=1]", "channels[slot=2].name"]);
        assert_eq!(r[0].new, None);
        assert_eq!(r[1].old, Some(json!("B")));
    }

    #[test]
    fn records_are_matched_by_name_when_they_moved() {
        // F20: no slot, no id, no index: the name is the identity, so a reordered list is no difference
        let a = json!({"memories": [{"name": "ALPHA", "f": 1}, {"name": "BRAVO", "f": 2}]});
        let b = json!({"memories": [{"name": "BRAVO", "f": 2}, {"name": "ALPHA", "f": 1}]});
        assert!(d(&a, &b).is_empty());
        let c = json!({"memories": [{"name": "BRAVO", "f": 5}, {"name": "ALPHA", "f": 1}]});
        let r = d(&a, &c);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].path, "memories[name=BRAVO].f");
    }

    #[test]
    fn identity_keys_can_be_combined_and_changed() {
        let o = DiffOptions {
            identity: vec![vec!["band".into(), "n".into()]],
            ..DiffOptions::default()
        };
        let a = json!({"x": [{"band": "a", "n": 1, "v": 1}, {"band": "b", "n": 1, "v": 1}]});
        let b = json!({"x": [{"band": "b", "n": 1, "v": 2}, {"band": "a", "n": 1, "v": 1}]});
        let r = diff_documents(&a, &b, &o);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].path, "x[band=b,n=1].v");
    }

    #[test]
    fn added_keys_and_elements_are_absent_on_one_side() {
        let r = d(&json!({"x": {}}), &json!({"x": {"y": 1}, "z": [1]}));
        assert_eq!(r.len(), 2);
        assert!(r.iter().all(|x| x.old.is_none()));
    }

    #[test]
    fn duplicate_ids_fall_back_to_position_and_source_is_ignored() {
        let a = json!({"source": {"file": "a"}, "unknown_hex": [{"v": 1}, {"v": 2}]});
        let b = json!({"source": {"file": "b"}, "unknown_hex": [{"v": 1}, {"v": 3}]});
        let r = d(&a, &b);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].path, "unknown_hex[1].v");
    }

    #[test]
    fn sections_are_ordered_by_the_option_then_the_rest_then_vendor_and_unknown() {
        let a = json!({"unknown_hex": [{"name": "u", "v": 1}], "vendor": {"v": 1}, "other": 1, "settings": {"s": 1}, "channels": [{"slot": 0, "n": 1}]});
        let b = json!({"unknown_hex": [{"name": "u", "v": 2}], "vendor": {"v": 2}, "other": 2, "settings": {"s": 2}, "channels": [{"slot": 0, "n": 2}]});
        let o = DiffOptions {
            section_order: vec!["channels".into(), "settings".into()],
            ..DiffOptions::default()
        };
        let paths: Vec<String> = diff_documents(&a, &b, &o)
            .into_iter()
            .map(|x| x.path)
            .collect();
        assert_eq!(
            paths,
            [
                "channels[slot=0].n",
                "settings.s",
                "other",
                "vendor.v",
                "unknown_hex[name=u].v"
            ]
        );
    }

    #[test]
    fn arrays_of_plain_values_are_one_value() {
        let r = d(&json!({"bits": [1, 2, 3]}), &json!({"bits": [1, 9]}));
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].path, "bits");
        assert_eq!(r[0].new, Some(json!([1, 9])));
    }

    #[test]
    fn unknown_hex_names_are_extracted_from_paths() {
        let mk = |path: &str| Difference {
            path: path.into(),
            old: None,
            new: None,
        };
        let named = vec![
            mk("unknown_hex[name=image:header-reserved,offset=7].unknown_hex"),
            mk("unknown_hex[name=mgmt,offset=0]"),
            mk("channels[slot=1].name"),
        ];
        assert_eq!(named_unknown(&named), ["image:header-reserved", "mgmt"]);
    }

    #[test]
    fn differing_secrets_are_listed_once_with_markers_and_no_value() {
        let mut a = Secrets::new();
        a.insert("settings.pin", json!(1111));
        a.insert("settings.same", json!(5));
        a.insert("unknown_hex[name=v,offset=1].unknown_hex", json!("aa"));
        let mut b = Secrets::new();
        b.insert("settings.pin", json!(2222));
        b.insert("settings.same", json!(5));
        b.insert("settings.added", json!(7));
        b.insert("unknown_hex[name=v,offset=1].unknown_hex", json!("bb"));
        let m = marker();
        let r = secret_differences(&a, &b, &m);
        let paths: Vec<&str> = r.iter().map(|x| x.path.as_str()).collect();
        assert_eq!(paths, ["settings.added", "settings.pin"]);
        assert_eq!(r[0].old, None);
        assert_eq!(r[0].new, Some(m.clone()));
        assert_eq!(
            (r[1].old.clone(), r[1].new.clone()),
            (Some(m.clone()), Some(m))
        );
        let text = serde_json::to_string(&r).unwrap();
        assert!(!text.contains("1111") && !text.contains("2222") && !text.contains('7'));
        assert!(secret_differences(&a, &a, &marker()).is_empty());
    }

    #[test]
    fn show_truncates_long_values() {
        assert_eq!(show(&None), "(absent)");
        assert_eq!(show(&Some(json!("a"))), "\"a\"");
        assert!(show(&Some(json!("x".repeat(200)))).ends_with("..."));
        assert_eq!(show(&Some(json!(5))), "5");
    }
}
