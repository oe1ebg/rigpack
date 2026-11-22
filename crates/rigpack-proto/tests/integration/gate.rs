//! Differential replay of the gate corpus (ADR 0012, SPEC R9): `conformance/toyclone/gate/corpus.json` holds frames of
//! five classes under several gate configurations, with the decision of the reference twin `tools/protocol_gate.py`
//! (which implements no refinement). The Rust toyclone gate must:
//!
//! * decide exactly as the twin (admit or refuse, the refusal kind, the named entry, deny id, opt-in or bound) for
//!   every case whose twin decision does not rest on a refinement;
//! * admit only what the twin admits, with the same entry (Rust admits are a subset of twin admits).

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::{json, Value};

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{Gate, GatePath, Refusal, Session};

fn corpus() -> Value {
    let p =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/toyclone/gate/corpus.json");
    serde_json::from_slice(&fs::read(&p).unwrap_or_else(|e| panic!("{}: {e}", p.display())))
        .unwrap()
}

fn unhex(s: &str) -> Vec<u8> {
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn strings(v: &Value) -> Vec<&str> {
    v.as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_str().unwrap())
        .collect()
}

fn gate(config: &Value) -> Gate<TcGate> {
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
    .unwrap()
}

/// The Rust decision in the corpus's form.
fn decision(r: Result<rigpack_proto::GatedFrame, Refusal>) -> Value {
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

#[test]
fn the_rust_gate_decides_the_corpus_as_the_twin_and_admits_only_a_subset() {
    let c = corpus();
    let configs: Vec<(&str, Gate<TcGate>)> = c["configs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|cfg| (cfg["name"].as_str().unwrap(), gate(cfg)))
        .collect();
    let cases = c["cases"].as_array().unwrap();
    assert!(cases.len() > 500, "the corpus has {} cases", cases.len());
    let (mut exact, mut refined, mut narrowed) = (0, 0, 0);
    for case in cases {
        let g = &configs
            .iter()
            .find(|(n, _)| *n == case["config"].as_str().unwrap())
            .unwrap()
            .1;
        let frame = unhex(case["frame"].as_str().unwrap());
        let twin = &case["twin"];
        let got = decision(g.check(&frame));
        let what = format!("{} {} {}", case["class"], case["config"], case["frame"]);
        if got["decision"] == "admit" {
            assert_eq!(
                twin["decision"], "admit",
                "{what}: Rust admits, the twin does not"
            );
            assert_eq!(got["entry"], twin["entry"], "{what}: the admitting entry");
        }
        if twin["refinement"] == true {
            refined += 1;
            if got["decision"] != "admit" {
                narrowed += 1;
            }
            continue;
        }
        let mut want = twin.clone();
        want.as_object_mut().unwrap().remove("refinement");
        assert_eq!(got, want, "{what}");
        exact += 1;
    }
    assert!(exact > 0 && refined > 0, "both properties are exercised");
    assert!(narrowed > 0, "the refinement narrows some twin admits");
}

#[test]
fn the_corpus_covers_every_class_configuration_and_refusal_kind() {
    let c = corpus();
    let cases = c["cases"].as_array().unwrap();
    let classes: BTreeSet<&str> = cases.iter().map(|x| x["class"].as_str().unwrap()).collect();
    assert_eq!(
        classes,
        [
            "boundary",
            "broken_framing",
            "mutated",
            "random",
            "wrong_mode"
        ]
        .into_iter()
        .collect()
    );
    let configs: BTreeSet<&str> = cases
        .iter()
        .map(|x| x["config"].as_str().unwrap())
        .collect();
    assert_eq!(configs.len(), c["configs"].as_array().unwrap().len());
    let kinds: BTreeSet<&str> = cases
        .iter()
        .filter_map(|x| x["twin"]["refusal"].as_str())
        .collect();
    assert_eq!(
        kinds,
        [
            "bound_exceeded",
            "denied",
            "not_admitted",
            "opt_in_disabled"
        ]
        .into_iter()
        .collect()
    );
}
