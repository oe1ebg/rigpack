//! Differential replay of a gate corpus (ADR 0012, SPEC R9). A corpus (`conformance/<pack>/gate/corpus.json`, made by
//! `tools/make_fixtures.py`) holds frames of five classes under several gate configurations, with the decision of the
//! reference twin `tools/protocol_gate.py` (which implements no refinement). The Rust gate of the pack must:
//!
//! * admit only what the twin admits, with the same entry (Rust admits are a subset of twin admits);
//! * decide exactly as the twin (admit or refuse, the refusal kind, the named entry, deny id, opt-in or bound) for
//!   every case whose twin decision does not rest on a refinement.
//!
//! The corpus must cover the five classes, every configuration and the four refusal kinds.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Value};

use rigpack_proto::{Gate, GatePack, GatePath, GatedFrame, Refusal, Session};

use crate::files::json_file;

/// What a replay saw, for the pack to assert on.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ReplayCounts {
    /// Every case of the corpus.
    pub cases: usize,
    /// Cases whose twin decision does not rest on a refinement (the Rust decision is the same).
    pub exact: usize,
    /// Cases whose twin decision rests on a refinement.
    pub refined: usize,
    /// Refined cases the Rust gate does not admit (the refinement narrows a twin admit).
    pub narrowed: usize,
    /// Refined cases on a twin admit.
    pub refined_admits: usize,
    /// The entries of every twin admit.
    pub admitting_entries: BTreeSet<String>,
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

/// The gate of a corpus configuration: path, opt-ins, target and bounds.
fn gate<G: GatePack>(config: &Value) -> Gate<G> {
    let path = match config["path"].as_str().unwrap() {
        "read" => GatePath::Read,
        _ => GatePath::Write,
    };
    let opt_ins = strings(&config["opt_ins"]);
    let bounds: Vec<(&str, u64)> = config["bounds"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_u64().unwrap()))
        .collect();
    Gate::new(
        path,
        &Session {
            opt_ins: &opt_ins,
            target: config["target"].as_str(),
            bounds: &bounds,
        },
    )
    .unwrap_or_else(|e| panic!("{}: {e}", config["name"]))
}

/// A Rust decision in the corpus's form.
pub fn decision(r: Result<GatedFrame, Refusal>) -> Value {
    match r {
        Ok(g) => json!({"decision": "admit", "entry": g.entry(), "path": g.path().to_string()}),
        Err(Refusal::Denied { deny }) => {
            json!({"decision": "refuse", "refusal": "denied", "deny": deny})
        }
        Err(Refusal::NotAdmitted { path }) => {
            json!({"decision": "refuse", "refusal": "not_admitted", "path": path.to_string()})
        }
        Err(Refusal::OptInDisabled { entry, opt_in }) => {
            json!({"decision": "refuse", "refusal": "opt_in_disabled", "entry": entry, "opt_in": opt_in})
        }
        Err(Refusal::BoundExceeded { entry, bound }) => {
            json!({"decision": "refuse", "refusal": "bound_exceeded", "entry": entry, "bound": bound})
        }
    }
}

/// Replay the corpus at `corpus` against `Gate::<G>`. Panics at the first case that breaks a rule of the module
/// documentation, or when the corpus misses a class, a configuration or a refusal kind.
pub fn replay<G: GatePack>(corpus: &Path) -> ReplayCounts {
    let c = json_file(corpus);
    let configs: Vec<(&str, Gate<G>)> = c["configs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cfg| (cfg["name"].as_str().unwrap(), gate::<G>(cfg)))
        .collect();
    let cases = c["cases"].as_array().unwrap();
    let mut n = ReplayCounts {
        cases: cases.len(),
        ..ReplayCounts::default()
    };
    for case in cases {
        let name = case["config"].as_str().unwrap();
        let g = &configs
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no configuration {name}"))
            .1;
        let frame = unhex(case["frame"].as_str().unwrap());
        let twin = &case["twin"];
        let got = decision(g.check(&frame));
        let what = format!("{} {} {}", case["class"], case["config"], case["frame"]);
        if twin["decision"] == "admit" {
            n.admitting_entries
                .insert(twin["entry"].as_str().unwrap().to_owned());
        }
        if got["decision"] == "admit" {
            assert_eq!(
                twin["decision"], "admit",
                "{what}: Rust admits, the twin does not"
            );
            assert_eq!(got["entry"], twin["entry"], "{what}: the admitting entry");
        }
        if twin["refinement"] == true {
            n.refined += 1;
            if twin["decision"] == "admit" {
                n.refined_admits += 1;
            }
            if got["decision"] != "admit" {
                n.narrowed += 1;
            }
            continue;
        }
        let mut want = twin.clone();
        want.as_object_mut().unwrap().remove("refinement");
        assert_eq!(got, want, "{what}");
        n.exact += 1;
    }
    coverage(&c);
    n
}

/// The corpus covers the five classes, every configuration and the four refusal kinds.
fn coverage(c: &Value) {
    let cases = c["cases"].as_array().unwrap();
    let classes: BTreeSet<&str> = cases.iter().map(|x| x["class"].as_str().unwrap()).collect();
    let want: BTreeSet<&str> = [
        "boundary",
        "broken_framing",
        "mutated",
        "random",
        "wrong_mode",
    ]
    .into_iter()
    .collect();
    assert_eq!(classes, want, "the classes of the corpus");
    let configs: BTreeSet<&str> = cases
        .iter()
        .map(|x| x["config"].as_str().unwrap())
        .collect();
    assert_eq!(
        configs.len(),
        c["configs"].as_array().unwrap().len(),
        "every configuration has cases"
    );
    let kinds: BTreeSet<&str> = cases
        .iter()
        .filter_map(|x| x["twin"]["refusal"].as_str())
        .collect();
    let want: BTreeSet<&str> = [
        "bound_exceeded",
        "denied",
        "not_admitted",
        "opt_in_disabled",
    ]
    .into_iter()
    .collect();
    assert_eq!(kinds, want, "the refusal kinds of the corpus");
}
