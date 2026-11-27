//! The ports runner (SPEC R16, R12; ADR 0031 step 2): replays every case of `conformance/<pack>/ports/` through
//! `classify_ports` and `link_settings` of rigpack-proto and requires the expected result or error kind of the case.
//! A case names the packs of its kit in order; the runner takes them, by id and in that order, from the packs the
//! caller offers.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use rigpack_proto::{classify_ports, link_settings, LinkPack};
use rigpack_spec::Error;

use crate::files::json_file;

/// What a replay saw.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct PortsSummary {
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
pub fn kind(e: &Error) -> &'static str {
    match e {
        Error::Request(_) => "request",
        Error::Unsupported(_) => "unsupported",
        Error::Spec(_) => "spec",
        _ => "other",
    }
}

/// Run one call of a case over the packs of its kit, taken from `available` by id.
pub fn call(available: &[LinkPack<'_>], case: &Value) -> Result<Value, Error> {
    let kit: Vec<LinkPack<'_>> = case["kit"]
        .as_array()
        .unwrap()
        .iter()
        .map(|id| {
            *available
                .iter()
                .find(|p| id == p.id)
                .unwrap_or_else(|| panic!("the kit of the case names {id}, which is not offered"))
        })
        .collect();
    let arg = &case["call"]["args"][0];
    match case["call"]["fn"].as_str().unwrap() {
        "classify_ports" => classify_ports(&kit, arg),
        "link_settings" => link_settings(&kit, arg.as_str().unwrap()),
        other => panic!("unknown function {other}"),
    }
}

/// Replay every case of `root/ports/` (`root` is `conformance/<pack>/`). Panics at the first case whose outcome
/// differs from the expected one.
pub fn run(available: &[LinkPack<'_>], root: &Path) -> PortsSummary {
    let dir = root.join("ports");
    let mut cases: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    cases.sort();
    let mut s = PortsSummary::default();
    for path in cases {
        let case = json_file(&path);
        let name = case["name"].as_str().unwrap_or("?").to_owned();
        rigpack_spec::schema::validate("port_case.schema.json", &case, &name)
            .unwrap_or_else(|e| panic!("port case {name}: {e}"));
        let got = call(available, &case);
        let want = &case["expect"];
        match (want["kind"].as_str().unwrap(), &got) {
            ("result", Ok(v)) => assert_eq!(v, &want["result"], "port case {name}"),
            ("error", Err(e)) => {
                assert_eq!(kind(e), want["error"], "port case {name}: {e}");
                s.errors += 1;
            }
            (_, other) => panic!("port case {name}: expected {want}, got {other:?}"),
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
