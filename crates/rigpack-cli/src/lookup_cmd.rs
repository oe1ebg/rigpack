//! `lookup`, `search`, `describe`, `version` and `link`: the lookup functions of the binding API (ADR 0031) as
//! subcommands. Each one calls the sans-IO core function of `rigpack-codec` (or `link_settings`); the CLI holds no lookup
//! data. With `--json` the output is the dictionary's result value. The MCP lookup tools call the same functions through
//! [`value_of`], so there is one implementation.

use serde_json::Value;

use rigpack_codec::{lookup, Error, Kit};

use crate::util::{error_exit, line};
use crate::{link_api, Call, Product, OK};

/// The words of a call as the arguments of a lookup function.
pub(crate) enum Lookup<'a> {
    Key {
        key: &'a str,
        limit: Option<i64>,
        pack: Option<&'a str>,
    },
    Search {
        query: &'a str,
        limit: Option<i64>,
        pack: Option<&'a str>,
    },
    Describe {
        pack: &'a str,
        frame: &'a str,
    },
    Version,
    Link {
        pack: &'a str,
    },
}

/// The result value of a lookup function, as the dictionary shapes it. `product` supplies the radios whose gates explain
/// a frame (read only, empty session).
pub(crate) fn value_of(
    kit: &Kit,
    product_radios: &[crate::RadioEntry],
    what: &Lookup,
) -> Result<Value, Error> {
    match what {
        Lookup::Key { key, limit, pack } => lookup::dict_lookup(kit, key, *limit, *pack),
        Lookup::Search { query, limit, pack } => lookup::dict_search(kit, query, *limit, *pack),
        Lookup::Describe { pack, frame } => {
            let explain = |id: &str, bytes: &[u8]| {
                product_radios
                    .iter()
                    .find(|r| r.id() == id)
                    .map(|r| r.describe(bytes))
            };
            lookup::command_describe(kit, pack, frame, &explain)
        }
        Lookup::Version => lookup::spec_version(kit),
        Lookup::Link { pack } => link_api::link_settings(kit, pack),
    }
}

fn limit(call: &Call) -> Option<i64> {
    call.values.one("limit").and_then(|s| s.parse().ok())
}

fn show(call: &mut Call, v: &Value, text: impl FnOnce(&Value) -> Vec<String>) {
    if call.json {
        line(call.out, &serde_json::to_string(v).unwrap_or_default());
    } else {
        for l in text(v) {
            line(call.out, &l);
        }
    }
}

fn pretty(v: &Value) -> Vec<String> {
    serde_json::to_string_pretty(v)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

fn run(call: &mut Call, product: &Product, what: Lookup, text: fn(&Value) -> Vec<String>) -> u8 {
    match value_of(call.kit, product.radios, &what) {
        Ok(v) => {
            show(call, &v, text);
            OK
        }
        Err(e) => error_exit(call, &e),
    }
}

fn s<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn key_text(v: &Value) -> Vec<String> {
    let mut out = vec![format!("{} entries", v["count"])];
    for e in v["entries"].as_array().into_iter().flatten() {
        out.push(format!(
            "{} [{}] {}",
            s(e, "dictionary"),
            s(e, "section"),
            e["entry"]
        ));
    }
    out
}

fn search_text(v: &Value) -> Vec<String> {
    let mut out = vec![format!("{} hits, {} shown", v["total"], v["shown"])];
    for h in v["hits"].as_array().into_iter().flatten() {
        out.push(format!(
            "{} [{}] {}: {}",
            s(h, "dictionary"),
            s(h, "section"),
            s(h, "key"),
            s(h, "doc")
        ));
    }
    out
}

fn version_text(v: &Value) -> Vec<String> {
    let mut out = vec![
        format!("kit {}", s(v, "kit_version")),
        format!("binding api {}", s(v, "binding_api_version")),
    ];
    for p in v["packs"].as_array().into_iter().flatten() {
        out.push(format!("pack {}", p));
    }
    out
}

/// `lookup KEY [--limit N] [--pack ID]`.
pub(crate) fn lookup_key(call: &mut Call, product: &Product) -> u8 {
    let key = call.values.one("key").unwrap_or_default().to_owned();
    let pack = call.values.one("pack").map(str::to_owned);
    let what = Lookup::Key {
        key: &key,
        limit: limit(call),
        pack: pack.as_deref(),
    };
    run(call, product, what, key_text)
}

/// `search QUERY... [--limit N] [--pack ID]`.
pub(crate) fn search(call: &mut Call, product: &Product) -> u8 {
    let query = call.values.many("query").join(" ");
    let pack = call.values.one("pack").map(str::to_owned);
    let what = Lookup::Search {
        query: &query,
        limit: limit(call),
        pack: pack.as_deref(),
    };
    run(call, product, what, search_text)
}

/// `describe PACK FRAME`.
pub(crate) fn describe(call: &mut Call, product: &Product) -> u8 {
    let pack = call.values.one("pack").unwrap_or_default().to_owned();
    let frame = call.values.one("frame").unwrap_or_default().to_owned();
    run(
        call,
        product,
        Lookup::Describe {
            pack: &pack,
            frame: &frame,
        },
        pretty,
    )
}

/// `version`.
pub(crate) fn version(call: &mut Call, product: &Product) -> u8 {
    run(call, product, Lookup::Version, version_text)
}

/// `link PACK`.
pub(crate) fn link(call: &mut Call, product: &Product) -> u8 {
    let pack = call.values.one("pack").unwrap_or_default().to_owned();
    run(call, product, Lookup::Link { pack: &pack }, pretty)
}
