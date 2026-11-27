//! Dictionary lookup, search, versions and command description (SPEC R12, ADR 0031): the four functions
//! `dict_lookup`, `dict_search`, `spec_version` and `command_describe` of the binding API, over the compiled
//! dictionaries of a [`Kit`]'s packs. Sans-IO. The module holds no dictionary content: every string it returns comes
//! from a pack's spec files, from the kit's schema versions or from the caller.
//!
//! The files of a pack are read through [`rigpack_spec::Spec::dictionary`] in the order of [`FILES`]; a file the pack
//! lacks is skipped. A *section* is a top-level array of objects of a file. Sections are visited in alphabetical order
//! of their names, entries in array order, packs in the order of the kit.
//!
//! The verdicts of a whole frame come from the caller, as a callback ([`Explainer`]): this crate does not depend on
//! the protocol crate and builds no gate.

use serde_json::{json, Map, Value};

use rigpack_spec::{Error, Result};

use crate::pack::{Kit, Pack};

/// The dictionary files of a pack in the order they are visited.
pub const FILES: [&str; 8] = [
    "fields.json",
    "enums.json",
    "check.json",
    "protocol.json",
    "conversion.json",
    "normalisation.json",
    "undecoded.json",
    "version.json",
];

/// The identifier field of a section besides `key`: `(file, section, field)`. The unit tests check every row against
/// the kit schemas.
pub const IDENTIFIERS: [(&str, &str, &str); 6] = [
    ("check.json", "rules", "code"),
    ("protocol.json", "opt_ins", "id"),
    ("protocol.json", "read_allowlist", "id"),
    ("protocol.json", "write_set", "id"),
    ("protocol.json", "deny", "id"),
    ("version.json", "models", "code"),
];

/// The default and the bounds of `limit`.
pub const DEFAULT_LIMIT: usize = 50;
const MAX_LIMIT: i64 = 200;

const VERSIONS: &str = include_str!("../../../spec/schema/versions.json");
const BINDING_API: &str = include_str!("../../../spec/dictionary/binding_api.json");

/// The verdicts of the read and the write gate of a pack for a frame, as the `GateVerdict` shape; `None` when the
/// product has no radio entry for the pack, and an error text when the gate cannot be loaded (a `spec` error). The
/// arguments are the pack id and the frame bytes.
pub type Explainer<'a> =
    &'a dyn Fn(&str, &[u8]) -> Option<std::result::Result<(Value, Value), String>>;

/// The note of a hex frame whose pack has no radio entry in the product.
pub const NO_RADIO_ENTRY: &str =
    "this product has no radio entry for the pack, so no gate verdicts";

fn limit_of(limit: Option<i64>) -> usize {
    match limit {
        None => DEFAULT_LIMIT,
        Some(n) => n.clamp(1, MAX_LIMIT) as usize,
    }
}

fn packs_of(kit: &Kit, pack: Option<&str>) -> Result<Vec<&'static dyn Pack>> {
    match pack {
        None => Ok(kit.packs().to_vec()),
        Some(id) => kit
            .pack(id)
            .map(|p| vec![p])
            .ok_or_else(|| Error::Request(format!("unknown pack {id:?}"))),
    }
}

/// One entry with its place.
struct Item<'a> {
    pack: &'static str,
    file: &'static str,
    section: &'a str,
    entry: &'a Map<String, Value>,
}

impl Item<'_> {
    fn dictionary(&self) -> String {
        format!(
            "{}/{}",
            self.pack,
            self.file.strip_suffix(".json").unwrap_or(self.file)
        )
    }

    fn identifier(&self) -> Option<&str> {
        let field = IDENTIFIERS
            .iter()
            .find(|(f, s, _)| *f == self.file && *s == self.section)
            .map(|(_, _, field)| *field)?;
        self.entry.get(field).and_then(Value::as_str)
    }

    fn key(&self) -> Option<&str> {
        self.entry.get("key").and_then(Value::as_str)
    }
}

/// Every entry of the packs in the stated order.
fn walk(packs: &[&'static dyn Pack], mut visit: impl FnMut(&Item)) {
    for p in packs {
        for file in FILES {
            let Ok(Value::Object(top)) = p.spec().dictionary(file) else {
                continue;
            };
            let mut names: Vec<&String> = top
                .iter()
                .filter(|(_, v)| v.as_array().is_some_and(|a| a.iter().all(Value::is_object)))
                .map(|(k, _)| k)
                .collect();
            names.sort();
            for section in names {
                for entry in top[section].as_array().into_iter().flatten() {
                    if let Value::Object(entry) = entry {
                        visit(&Item {
                            pack: p.id(),
                            file,
                            section,
                            entry,
                        });
                    }
                }
            }
        }
    }
}

/// `dict_lookup`: the entries whose `key`, or whose identifier field, equals `key` (case-insensitive).
///
/// Returns `{count, entries}`: `count` is the number of all matches, `entries` the first `limit` of them. An
/// unknown key gives no entries; an empty key and an unknown `pack` are `request` errors.
pub fn dict_lookup(kit: &Kit, key: &str, limit: Option<i64>, pack: Option<&str>) -> Result<Value> {
    let key = key.trim();
    if key.is_empty() {
        return Err(Error::Request("the key is empty".to_string()));
    }
    let want = key.to_lowercase();
    let limit = limit_of(limit);
    let packs = packs_of(kit, pack)?;
    let (mut count, mut entries) = (0usize, Vec::new());
    walk(&packs, |it| {
        let hit = [it.key(), it.identifier()]
            .into_iter()
            .flatten()
            .any(|k| k.to_lowercase() == want);
        if hit {
            count += 1;
            if entries.len() < limit {
                entries.push(json!({
                    "dictionary": it.dictionary(),
                    "section": it.section,
                    "entry": it.entry,
                }));
            }
        }
    });
    Ok(json!({"count": count, "entries": entries}))
}

/// `dict_search`: the entries that contain every word of `query` (case-insensitive) in their key or identifier,
/// their `name` or their `doc`.
///
/// Returns `{total, shown, hits}` with the hits `{dictionary, section, key, doc}`. A query without words and an
/// unknown `pack` are `request` errors.
pub fn dict_search(
    kit: &Kit,
    query: &str,
    limit: Option<i64>,
    pack: Option<&str>,
) -> Result<Value> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Err(Error::Request("the query has no words".to_string()));
    }
    let limit = limit_of(limit);
    let packs = packs_of(kit, pack)?;
    let (mut total, mut hits) = (0usize, Vec::new());
    walk(&packs, |it| {
        let text = |f: &str| it.entry.get(f).and_then(Value::as_str);
        let hay = [it.key(), it.identifier(), text("name"), text("doc")]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        if words.iter().all(|w| hay.contains(w.as_str())) {
            total += 1;
            if hits.len() < limit {
                hits.push(json!({
                    "dictionary": it.dictionary(),
                    "section": it.section,
                    "key": it.key().or(it.identifier()).unwrap_or_default(),
                    "doc": text("doc").unwrap_or_default(),
                }));
            }
        }
    });
    Ok(json!({"total": total, "shown": hits.len(), "hits": hits}))
}

fn embedded(text: &str, what: &str) -> Result<Value> {
    serde_json::from_str(text).map_err(|e| Error::Spec(format!("{what}: {e}")))
}

/// `spec_version`: the versions of the kit, of the binding API and of the kit schemas, and the descriptor versions
/// of the packs.
pub fn spec_version(kit: &Kit) -> Result<Value> {
    let versions = embedded(VERSIONS, "versions.json")?;
    let schemas: Map<String, Value> = versions["schemas"]
        .as_object()
        .ok_or_else(|| Error::Spec("versions.json: no schemas".to_string()))?
        .iter()
        .map(|(name, row)| (name.clone(), row["version"].clone()))
        .collect();
    let api = embedded(BINDING_API, "binding_api.json")?;
    let packs: Vec<Value> = kit
        .packs()
        .iter()
        .map(|p| {
            let d = p.descriptor();
            json!({
                "id": d["id"],
                "display_name": d["display_name"],
                "schema_version": d["schema_version"],
                "spec_version": d["spec_version"],
            })
        })
        .collect();
    Ok(json!({
        "kit_version": env!("CARGO_PKG_VERSION"),
        "binding_api_version": api["schema_version"],
        "schemas": schemas,
        "packs": packs,
    }))
}

fn is_hex_frame(s: &str) -> bool {
    !s.is_empty()
        && s.len().is_multiple_of(2)
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn hex_bytes(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap_or(0))
        .collect()
}

/// `command_describe`: what `frame` means in `pack`.
///
/// `pack` must be the exact id of a pack of the kit. A `frame` that equals the key of a protocol step, item or
/// framing gives `{pack, code, command}` with that entry unchanged. Otherwise a non-empty, even-length, lower-case
/// hex frame also gives `read_path` and `write_path`, the verdicts of `explain` (see [`Explainer`]); when it has
/// none, the result carries `command: null` and a `note`. Any other input is a `request` error.
pub fn command_describe(
    kit: &Kit,
    pack: &str,
    frame: &str,
    explain: Explainer<'_>,
) -> Result<Value> {
    let p = kit
        .pack(pack)
        .ok_or_else(|| Error::Request(format!("unknown pack {pack:?}")))?;
    if let Ok(Value::Object(top)) = p.spec().dictionary("protocol.json") {
        for section in ["steps", "items", "framings"] {
            let found = top
                .get(section)
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .find(|e| e.get("key").and_then(Value::as_str) == Some(frame));
            if let Some(entry) = found {
                return Ok(json!({"pack": p.id(), "code": frame, "command": entry}));
            }
        }
    }
    if !is_hex_frame(frame) {
        return Err(Error::Request(format!(
            "{frame:?} is neither a command key of the pack nor a lower-case hex frame"
        )));
    }
    let mut out = json!({"pack": p.id(), "code": frame, "command": null});
    match explain(p.id(), &hex_bytes(frame)) {
        Some(Err(e)) => return Err(Error::Spec(e)),
        Some(Ok((read, write))) => {
            out["read_path"] = read;
            out["write_path"] = write;
        }
        None => out["note"] = json!(NO_RADIO_ENTRY),
    }
    Ok(out)
}
