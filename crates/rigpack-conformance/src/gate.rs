//! Differential replay of a gate corpus (ADR 0012, SPEC R9). A corpus (`conformance/<pack>/gate/corpus.json`, made by
//! `tools/make_fixtures.py`) holds frames of five classes under several gate configurations, with the decision of the
//! reference twin `tools/protocol_gate.py` (which implements no refinement). The Rust gate of the pack must:
//!
//! * admit only what the twin admits, with the same entry (Rust admits are a subset of twin admits);
//! * decide exactly as the twin (admit or refuse, the refusal kind, the named entry, deny id, opt-in or bound) for
//!   every case whose twin decision does not rest on a refinement.
//!
//! The corpus must cover the five classes, every configuration and the four refusal kinds.
//!
//! A vendor corpus (`conformance/<pack>/gate/vendor_corpus.json`, ADR 0015) holds USB vendor control requests under
//! several path and opt-in configurations, with the twin's decision. [`replay_vendor`] requires the Rust decision
//! (admit or refuse, the refusal kind, the named entry, deny id or opt-in) to be exactly the twin's for every case.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{json, Value};

use rigpack_proto::{
    Explanation, Gate, GatePack, GatePath, GatedFrame, GatedVendorRequest, Refusal, SecretValue,
    Session, VendorRequest,
};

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
    let session = Session {
        opt_ins: &opt_ins,
        target: config["target"].as_str(),
        bounds: &bounds,
    };
    // `secret_marker`: the per-run marker of a corpus configuration (no secret is in a corpus; the gate never reads one)
    let built = if config["secret_marker"] == true {
        Gate::new_with_secret(path, &session, &SecretValue::new("ab"))
    } else {
        Gate::new(path, &session)
    };
    built.unwrap_or_else(|e| panic!("{}: {e}", config["name"]))
}

/// A Rust decision in the corpus's form.
pub fn decision(r: Result<GatedFrame, Refusal>) -> Value {
    match r {
        Ok(g) => json!({"decision": "admit", "entry": g.entry(), "path": g.path().to_string()}),
        Err(refusal) => refused(refusal),
    }
}

/// A Rust vendor decision in the vendor corpus's form.
pub fn vendor_decision(r: Result<GatedVendorRequest, Refusal>) -> Value {
    match r {
        Ok(g) => json!({"decision": "admit", "entry": g.entry(), "path": g.path().to_string()}),
        Err(refusal) => refused(refusal),
    }
}

fn refused(refusal: Refusal) -> Value {
    match refusal {
        Refusal::Denied { deny } => {
            json!({"decision": "refuse", "refusal": "denied", "deny": deny})
        }
        Refusal::NotAdmitted { path } => {
            json!({"decision": "refuse", "refusal": "not_admitted", "path": path.to_string()})
        }
        Refusal::OptInDisabled { entry, opt_in } => {
            json!({"decision": "refuse", "refusal": "opt_in_disabled", "entry": entry, "opt_in": opt_in})
        }
        Refusal::BoundExceeded { entry, bound } => {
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

/// What [`replay_explain`] compared.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExplainCounts {
    /// Cases replayed under their own configuration (every case of the corpus).
    pub configured: usize,
    /// Frames replayed under the empty session on the read path.
    pub read_empty: usize,
    /// Frames replayed under the empty session on the write path.
    pub write_empty: usize,
    /// Comparisons whose verdicts differed (always zero: a difference panics).
    pub mismatches: usize,
}

/// `Gate::explain` against the admitting path (SPEC R9, G3): for one frame on one gate, the explanation must be the
/// admission with the entry of the gated frame, or the same refusal.
fn same_verdict<G: GatePack>(gate: &Gate<G>, frame: &[u8], what: &str) {
    match (gate.check(frame), gate.explain(frame)) {
        (Ok(f), Explanation::Admitted { entry }) => {
            assert_eq!(f.entry(), entry, "{what}: the admitting entry")
        }
        (Err(r), Explanation::Refused(e)) => assert_eq!(r, e, "{what}: the refusal"),
        (a, b) => panic!("{what}: check admits {} but explain says {b:?}", a.is_ok()),
    }
}

/// Replay the gate corpus at `corpus` through `Gate::check` and `Gate::explain` and require the same verdict for every
/// case under its own configuration, and for every corpus frame under the empty session on the read path and on the
/// write path. Panics at the first difference.
pub fn replay_explain<G: GatePack>(corpus: &Path) -> ExplainCounts {
    let c = json_file(corpus);
    let configs: Vec<(&str, Gate<G>)> = c["configs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cfg| (cfg["name"].as_str().unwrap(), gate::<G>(cfg)))
        .collect();
    let session = Session::default();
    let read = Gate::<G>::new(GatePath::Read, &session).unwrap();
    let write = Gate::<G>::new(GatePath::Write, &session).unwrap();
    let mut n = ExplainCounts::default();
    for case in c["cases"].as_array().unwrap() {
        let name = case["config"].as_str().unwrap();
        let g = &configs
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no configuration {name}"))
            .1;
        let frame = unhex(case["frame"].as_str().unwrap());
        let what = format!("{} {} {}", case["class"], name, case["frame"]);
        same_verdict(g, &frame, &what);
        same_verdict(&read, &frame, &format!("empty read {what}"));
        same_verdict(&write, &frame, &format!("empty write {what}"));
        n.configured += 1;
        n.read_empty += 1;
        n.write_empty += 1;
    }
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

/// What a vendor replay saw, for the pack to assert on.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct VendorCounts {
    /// Every case of the corpus (each one decided exactly as the twin).
    pub cases: usize,
    /// The cases the gate admitted.
    pub admits: usize,
    /// The entries of every admit.
    pub admitting_entries: BTreeSet<String>,
}

/// The inert request of a vendor corpus case.
fn vendor_request(r: &Value) -> VendorRequest {
    let field = |k: &str| r[k].as_u64().unwrap();
    let (request, value, index) = (
        field("request") as u8,
        field("value") as u16,
        field("index") as u16,
    );
    match r["direction"].as_str().unwrap() {
        "out" => VendorRequest::out(request, value, index, unhex(r["data"].as_str().unwrap())),
        _ => VendorRequest::read(request, value, index, field("length") as u16),
    }
}

/// Replay the vendor corpus at `corpus` against `Gate::<G>::check_vendor`. Panics at the first case whose Rust
/// decision is not exactly the twin's, or when the corpus misses a class, a configuration or one of the refusal kinds
/// `denied`, `not_admitted` and `opt_in_disabled`.
pub fn replay_vendor<G: GatePack>(corpus: &Path) -> VendorCounts {
    let c = json_file(corpus);
    let configs: Vec<(&str, Gate<G>)> = c["configs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cfg| {
            // a vendor configuration has a path and opt-ins: no target, no bounds
            let mut full = cfg.clone();
            full["target"] = Value::Null;
            full["bounds"] = json!({});
            (cfg["name"].as_str().unwrap(), gate::<G>(&full))
        })
        .collect();
    let cases = c["cases"].as_array().unwrap();
    let mut n = VendorCounts {
        cases: cases.len(),
        ..VendorCounts::default()
    };
    for case in cases {
        let name = case["config"].as_str().unwrap();
        let g = &configs
            .iter()
            .find(|(n, _)| *n == name)
            .unwrap_or_else(|| panic!("no configuration {name}"))
            .1;
        let got = vendor_decision(g.check_vendor(&vendor_request(&case["request"])));
        assert_eq!(
            got, case["twin"],
            "{} {} {}",
            case["class"], case["config"], case["request"]
        );
        if got["decision"] == "admit" {
            n.admits += 1;
            n.admitting_entries
                .insert(got["entry"].as_str().unwrap().to_owned());
        }
    }
    vendor_coverage(&c);
    n
}

/// The vendor corpus covers its classes, every configuration and the three vendor refusal kinds.
fn vendor_coverage(c: &Value) {
    let cases = c["cases"].as_array().unwrap();
    let classes: BTreeSet<&str> = cases.iter().map(|x| x["class"].as_str().unwrap()).collect();
    let want: BTreeSet<&str> = c["classes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect();
    assert_eq!(classes, want, "the classes of the vendor corpus");
    for class in [
        "listed",
        "unlisted",
        "edge_of_range",
        "out_of_range",
        "wrong_direction",
        "length_bound",
        "denied",
        "opt_in",
    ] {
        assert!(
            classes.contains(class),
            "the vendor corpus has no {class} case"
        );
    }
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
    let want: BTreeSet<&str> = ["denied", "not_admitted", "opt_in_disabled"]
        .into_iter()
        .collect();
    assert_eq!(kinds, want, "the refusal kinds of the vendor corpus");
}
