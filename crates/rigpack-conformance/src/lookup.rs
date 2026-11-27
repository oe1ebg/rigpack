//! The lookup runner (SPEC R16, R12; ADR 0031): replays every case of `conformance/<pack>/lookup/` through the lookup
//! module of rigpack-codec (`dict_lookup`, `dict_search`, `spec_version`, `command_describe`) and requires the
//! expected result or error kind of the case. The gate verdicts of a described frame come through the caller's
//! `explain` callback, which a pack's integration test builds from the verdict glue of rigpack-io.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::lookup::{self, Explainer};
use rigpack_codec::Kit;
use rigpack_spec::Error;

use crate::files::json_file;

/// What a replay saw.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct LookupSummary {
    /// Every case replayed.
    pub cases: usize,
    /// Cases whose expected outcome is an error kind.
    pub errors: usize,
    /// Cases per function.
    pub functions: BTreeMap<String, usize>,
    /// How many cases name each `covers` tag.
    pub covers: BTreeMap<String, usize>,
    /// Cases that failed (always zero: a failure panics).
    pub failures: usize,
}

/// The error kind of the dictionary for an error of the core.
fn kind(e: &Error) -> &'static str {
    match e {
        Error::Request(_) => "request",
        Error::Spec(_) => "spec",
        _ => "other",
    }
}

/// Run one call of a case against `kit`.
pub fn call(kit: &Kit, case: &Value, explain: Explainer<'_>) -> Result<Value, Error> {
    let c = &case["call"];
    let args: Vec<&str> = c["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let limit = c["options"]["limit"].as_i64();
    let pack = c["options"]["pack"].as_str();
    match c["fn"].as_str().unwrap() {
        "dict_lookup" => lookup::dict_lookup(kit, args[0], limit, pack),
        "dict_search" => lookup::dict_search(kit, args[0], limit, pack),
        "spec_version" => lookup::spec_version(kit).map(|mut v| {
            // the list of packs is reduced to the pack of the case: the result is the same over any larger kit
            let id = case["pack"].as_str().unwrap();
            v["packs"].as_array_mut().unwrap().retain(|p| p["id"] == id);
            v
        }),
        "command_describe" => lookup::command_describe(kit, args[0], args[1], explain),
        other => panic!("unknown function {other}"),
    }
}

/// Replay every case of `root/lookup/` (`root` is `conformance/<pack>/`) through `kit`. Panics at the first case whose
/// outcome differs from the expected one.
pub fn run(kit: &Kit, root: &Path, explain: Explainer<'_>) -> LookupSummary {
    let dir = root.join("lookup");
    let mut cases: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    cases.sort();
    let mut s = LookupSummary::default();
    for path in cases {
        let case = json_file(&path);
        let name = case["name"].as_str().unwrap_or("?").to_owned();
        rigpack_spec::schema::validate("lookup_case.schema.json", &case, &name)
            .unwrap_or_else(|e| panic!("lookup case {name}: {e}"));
        let got = call(kit, &case, explain);
        let want = &case["expect"];
        match (want["kind"].as_str().unwrap(), &got) {
            ("result", Ok(v)) => assert_eq!(v, &want["result"], "lookup case {name}"),
            ("error", Err(e)) => {
                assert_eq!(kind(e), want["error"], "lookup case {name}: {e}");
                s.errors += 1;
            }
            (_, other) => panic!("lookup case {name}: expected {want}, got {other:?}"),
        }
        s.cases += 1;
        *s.functions
            .entry(case["call"]["fn"].as_str().unwrap().to_owned())
            .or_default() += 1;
        for c in case["covers"].as_array().unwrap() {
            *s.covers.entry(c.as_str().unwrap().to_owned()).or_default() += 1;
        }
    }
    s
}
