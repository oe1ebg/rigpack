//! Unit tier of the credential frame class (schema 0.3.33, P60): the marked gate, the paths of the unlock entry, the
//! framing and checksum, deny with except, the loader's compile of the credential matches and the unchanged decisions
//! of the ordinary entries.

use serde_json::{json, Value};

use crate::credential::SecretValue;
use crate::error::ProtoError;
use crate::gate::rules::Rules;
use crate::gate::{Explanation, Gate, GatePack, GatePath, Refusal, Session};
use crate::testkit::{demo_json, DemoPack};

use GatePath::{Read, Write};

fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |a, &x| a.wrapping_add(x))
}

fn sealed(mut f: Vec<u8>) -> Vec<u8> {
    f.push(sum(&f));
    f
}

/// A made-up unlock frame: sync 0xb1, a four-byte phrase field, sum8.
fn unlock_frame() -> Vec<u8> {
    sealed(vec![0xb1, b'a', b'b', b' ', b' '])
}

/// A made-up re-lock frame: sync 0xb2, sum8.
fn relock_frame() -> Vec<u8> {
    sealed(vec![0xb2])
}

/// A made-up set-secret frame: two length-prefixed text fields, sum8.
fn setsecret_frame() -> Vec<u8> {
    sealed(vec![
        0xb3, 2, b'a', b'b', b' ', b' ', 2, b'c', b'd', b' ', b' ',
    ])
}

fn src() -> Value {
    json!({"evidence": "?", "source": ["capture"]})
}

fn with_src(mut v: Value) -> Value {
    v.as_object_mut()
        .unwrap()
        .extend(src().as_object().unwrap().clone());
    v
}

/// The demo dictionary at 0.3.33 with a secret slot, an unlock entry for `paths` with a re-lock, its two credential
/// entries and the made-up set-secret layout that no rule names.
fn locked(paths: &[&str]) -> Value {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.33");
    let steps = v["steps"].as_array_mut().unwrap();
    for key in ["unlock_step", "relock_step"] {
        steps.push(with_src(
            json!({"key": key, "framing": "ack", "timeout_ms": 100}),
        ));
    }
    let layouts = v["frame_layouts"].as_array_mut().unwrap();
    let chk = json!({"kind": "sum8", "start": 0, "end": -1, "at": -1});
    layouts.push(with_src(json!({"key": "ulk", "kind": "binary",
        "fields": [{"name": "sync", "offset": 0, "width": 1}, {"name": "pass", "offset": 1, "width": 4}],
        "checksum": chk})));
    layouts.push(with_src(json!({"key": "rlk", "kind": "binary",
        "fields": [{"name": "sync", "offset": 0, "width": 1}],
        "checksum": chk})));
    layouts.push(with_src(json!({"key": "setsec", "kind": "binary",
        "fields": [
            {"name": "sync", "offset": 0, "width": 1},
            {"name": "old_length", "offset": 1, "width": 1},
            {"name": "old_text", "offset": 2, "width": 4},
            {"name": "new_length", "offset": 6, "width": 1},
            {"name": "new_text", "offset": 7, "width": 4}],
        "checksum": chk})));
    v["operator_values"] = json!([with_src(json!({
        "key": "phrase", "models": ["DEMO1"], "firmware": ["LK"], "step": "unlock_step", "layout": "ulk",
        "field": "pass", "type": "secret", "min": 2, "max": 4, "required": true, "encoding": "ascii", "pad": 32,
        "doc": "Made up."}))]);
    v["unlock"] = json!([with_src(json!({
        "key": "u1", "models": ["DEMO1"], "firmware": ["LK"], "paths": paths, "secret": "phrase",
        "unlock": {"step": "unlock_step", "layout": "ulk"},
        "relock": {"step": "relock_step", "layout": "rlk"},
        "doc": "Made up."}))]);
    v["credential_allowlist"] = json!([
        with_src(json!({"id": "c_unlock", "unlock": "u1", "frame": "unlock",
            "match": {"kind": "structured", "layout": "ulk",
                "where": [{"field": "sync", "equals": 0xb1}, {"frame_length": [6, 6]}]}})),
        with_src(json!({"id": "c_relock", "unlock": "u1", "frame": "relock",
            "match": {"kind": "structured", "layout": "rlk", "where": [{"field": "sync", "equals": 0xb2}]}}))
    ]);
    v
}

const BOUNDS: [(&str, u64); 1] = [("image_length", 10)];

fn session() -> Session<'static> {
    Session {
        bounds: &BOUNDS,
        ..Session::default()
    }
}

fn gate(v: &Value, path: GatePath, marked: bool) -> Gate<DemoPack> {
    let rules = Rules::load(v).unwrap();
    let refinements = <DemoPack as GatePack>::REFINEMENTS;
    match marked {
        true => Gate::with_rules_marked(rules, refinements, path, &session()).unwrap(),
        false => Gate::with_rules(rules, refinements, path, &session()).unwrap(),
    }
}

fn verdict(g: &Gate<DemoPack>, frame: &[u8]) -> Result<String, Refusal> {
    g.check(frame).map(|f| {
        assert_eq!(f.bytes(), frame);
        f.entry().to_string()
    })
}

fn not_admitted(path: GatePath) -> Result<String, Refusal> {
    Err(Refusal::NotAdmitted { path })
}

#[test]
fn a_marked_gate_admits_the_credential_frames_on_a_path_of_the_unlock_entry() {
    let v = locked(&["read", "write"]);
    for path in [Read, Write] {
        let g = gate(&v, path, true);
        assert_eq!(verdict(&g, &unlock_frame()), Ok("c_unlock".to_string()));
        assert_eq!(verdict(&g, &relock_frame()), Ok("c_relock".to_string()));
    }
}

#[test]
fn without_the_marker_a_credential_frame_gets_the_default_refusal_on_both_paths() {
    let v = locked(&["read", "write"]);
    for path in [Read, Write] {
        let g = gate(&v, path, false);
        assert_eq!(verdict(&g, &unlock_frame()), not_admitted(path));
        assert_eq!(verdict(&g, &relock_frame()), not_admitted(path));
        // explain runs the same evaluation and reports the frame as not admitted
        assert_eq!(
            g.explain(&unlock_frame()),
            Explanation::Refused(Refusal::NotAdmitted { path })
        );
    }
}

#[test]
fn a_marked_gate_refuses_a_credential_frame_on_a_path_the_unlock_entry_does_not_list() {
    let v = locked(&["write"]);
    assert_eq!(
        verdict(&gate(&v, Read, true), &unlock_frame()),
        not_admitted(Read)
    );
    assert_eq!(
        verdict(&gate(&v, Write, true), &unlock_frame()),
        Ok("c_unlock".to_string())
    );
}

#[test]
fn a_wrong_checksum_another_layout_or_another_sync_is_not_admitted() {
    let v = locked(&["read", "write"]);
    for path in [Read, Write] {
        let g = gate(&v, path, true);
        let mut bad = unlock_frame();
        *bad.last_mut().unwrap() ^= 0x01;
        assert_eq!(verdict(&g, &bad), not_admitted(path));
        // a re-lock layout frame with the unlock sync, an unlock frame of the wrong length
        assert_eq!(verdict(&g, &sealed(vec![0xb1])), not_admitted(path));
        assert_eq!(
            verdict(&g, &sealed(vec![0xb1, b'a', b'b', b'c'])),
            not_admitted(path)
        );
        assert_eq!(
            verdict(&g, &sealed(vec![0xb4, b'a', b'b', b' ', b' '])),
            not_admitted(path)
        );
    }
}

#[test]
fn the_set_secret_frame_matches_no_rule_with_or_without_the_marker() {
    let v = locked(&["read", "write"]);
    for path in [Read, Write] {
        for marked in [false, true] {
            assert_eq!(
                verdict(&gate(&v, path, marked), &setsecret_frame()),
                not_admitted(path)
            );
        }
    }
}

#[test]
fn a_deny_entry_wins_over_a_credential_entry_unless_it_lists_it_in_except() {
    let mut v = locked(&["read", "write"]);
    v["deny"].as_array_mut().unwrap().push(with_src(json!({
        "id": "d_unlock",
        "match": {"kind": "structured", "layout": "ulk", "where": [{"field": "sync", "equals": 0xb1}]}})));
    let denied = Err(Refusal::Denied {
        deny: "d_unlock".to_string(),
    });
    assert_eq!(
        verdict(&gate(&v, Write, true), &unlock_frame()),
        denied.clone()
    );
    assert_eq!(
        verdict(&gate(&v, Write, false), &unlock_frame()),
        denied.clone()
    );
    v["deny"][3]["except"] = json!(["c_unlock"]);
    assert_eq!(
        verdict(&gate(&v, Write, true), &unlock_frame()),
        Ok("c_unlock".to_string())
    );
    // without the marker nothing admits the frame, so the except list lifts nothing
    assert_eq!(verdict(&gate(&v, Write, false), &unlock_frame()), denied);
}

#[test]
fn the_marker_changes_no_decision_of_the_ordinary_entries() {
    let v = locked(&["read", "write"]);
    let frames: Vec<Vec<u8>> = vec![
        b"ID\n".to_vec(),
        sealed(vec![0x52, 0, 4]),
        sealed(vec![0x52, 8, 4]),
        b"G?\n".to_vec(),
        b"M?\n".to_vec(),
        b"DIAG\n".to_vec(),
        b"G 3\n".to_vec(),
        b"M 3\n".to_vec(),
        b"END\n".to_vec(),
        b"ERASE\n".to_vec(),
        sealed(vec![0x57, 0, 1, 9]),
    ];
    for path in [Read, Write] {
        let (plain, marked) = (gate(&v, path, false), gate(&v, path, true));
        for f in &frames {
            assert_eq!(verdict(&plain, f), verdict(&marked, f), "{f:02x?}");
        }
    }
}

#[test]
fn an_admitted_unlock_frame_carries_the_field_and_the_checksum_ranges_whatever_the_secret() {
    let v = locked(&["read", "write"]);
    for path in [Read, Write] {
        let g = gate(&v, path, true);
        for frame in [
            unlock_frame(),
            sealed(vec![0xb1, b'q', b'z', b'7', b' ']),
            sealed(vec![0xb1, b'w', b'x', b'y', b'z']),
        ] {
            let f = g.check(&frame).unwrap();
            assert_eq!(f.bytes(), frame, "the bytes are unchanged");
            assert_eq!(f.entry(), "c_unlock");
            assert_eq!(f.secret_ranges(), [1..5, 5..6]);
            assert_eq!(f.secret_key(), Some("phrase"));
        }
    }
}

#[test]
fn a_relock_frame_and_every_ordinary_frame_carry_no_secret_range() {
    let v = locked(&["read", "write"]);
    let frames: Vec<Vec<u8>> = vec![
        relock_frame(),
        b"ID\n".to_vec(),
        sealed(vec![0x52, 0, 4]),
        b"G 3\n".to_vec(),
        sealed(vec![0x57, 0, 1, 9]),
    ];
    for path in [Read, Write] {
        for marked in [false, true] {
            let g = gate(&v, path, marked);
            for frame in &frames {
                if let Ok(f) = g.check(frame) {
                    assert!(f.secret_ranges().is_empty(), "{frame:02x?}");
                    assert_eq!(f.secret_key(), None);
                }
            }
        }
    }
}

#[test]
fn an_unlock_frame_admitted_through_a_deny_except_still_carries_its_ranges() {
    let mut v = locked(&["read", "write"]);
    v["deny"].as_array_mut().unwrap().push(with_src(json!({
        "id": "d_unlock", "except": ["c_unlock"],
        "match": {"kind": "structured", "layout": "ulk", "where": [{"field": "sync", "equals": 0xb1}]}})));
    let f = gate(&v, Write, true).check(&unlock_frame()).unwrap();
    assert_eq!(f.secret_ranges(), [1..5, 5..6]);
}

#[test]
fn the_debug_text_of_an_unlock_frame_shows_the_placeholder_and_no_secret_byte() {
    let v = locked(&["read"]);
    let frame = sealed(vec![0xb1, b'q', b'z', b'7', b'k']);
    let f = gate(&v, Read, true).check(&frame).unwrap();
    let debug = format!("{f:?}");
    assert!(debug.contains("<secret>"), "{debug}");
    assert!(
        debug.contains("c_unlock") && debug.contains("177"),
        "{debug}"
    );
    for b in &frame[1..] {
        assert!(!debug.contains(&b.to_string()), "{debug}");
        assert!(!debug.contains(&format!("{b:02x}")), "{debug}");
    }
    assert!(!debug.contains("qz7k"), "{debug}");
    // an ordinary frame still shows every byte
    let plain = format!("{:?}", gate(&v, Read, true).check(b"ID\n").unwrap());
    assert!(
        plain.contains("73, 68, 10") && !plain.contains("<secret>"),
        "{plain}"
    );
}

#[test]
fn new_with_secret_builds_the_pack_gate_with_the_same_session_and_never_reads_the_secret() {
    let secret = SecretValue::new("ab");
    let marked = Gate::<DemoPack>::new_with_secret(Read, &session(), &secret).unwrap();
    let plain = Gate::<DemoPack>::new(Read, &session()).unwrap();
    assert_eq!(marked.path(), Read);
    for f in [b"ID\n".to_vec(), b"M?\n".to_vec(), unlock_frame()] {
        assert_eq!(verdict(&marked, &f), verdict(&plain, &f));
    }
    // an undeclared opt-in is refused as by Gate::new
    let bad = Session {
        opt_ins: &["nope"],
        ..session()
    };
    assert!(Gate::<DemoPack>::new_with_secret(Read, &bad, &secret).is_err());
}

fn refused(v: &Value) -> (String, String) {
    match Rules::load(v) {
        Err(ProtoError::Rules { id, message }) => (id, message),
        other => panic!("not refused by the rules check: {other:?}"),
    }
}

#[test]
fn the_rules_loader_refuses_a_bad_credential_match_and_names_the_entry() {
    let mut v = locked(&["write"]);
    v["credential_allowlist"][0]["match"]["where"] = json!([{"field": "nope", "equals": 1}]);
    let (id, message) = refused(&v);
    assert_eq!(id, "c_unlock");
    assert!(message.contains("no field nope"), "{message}");
}

#[test]
fn the_rules_loader_refuses_a_credential_id_that_an_opt_in_uses() {
    let mut v = locked(&["write"]);
    v["credential_allowlist"][1]["id"] = json!("diag");
    let (id, message) = refused(&v);
    assert_eq!(id, "diag");
    assert!(message.contains("used twice"), "{message}");
}

#[test]
fn the_rules_loader_refuses_the_unlock_loader_cases_with_the_entry_id() {
    for (edit, id) in [
        (json!({"unlock": "nope"}), "c_unlock"),
        (
            json!({"match": {"kind": "literal", "bytes": "b1"}}),
            "c_unlock",
        ),
        (
            json!({"match": {"kind": "structured", "layout": "blk_req", "where": []}}),
            "c_unlock",
        ),
        (
            json!({"match": {"kind": "structured", "layout": "ulk",
                "where": [{"field": "pass", "equals": 1}]}}),
            "c_unlock",
        ),
        (json!({"id": "r_ident"}), "r_ident"),
    ] {
        let mut v = locked(&["write"]);
        let entry = v["credential_allowlist"][0].as_object_mut().unwrap();
        entry.extend(edit.as_object().unwrap().clone());
        let e = Rules::load(&v).unwrap_err();
        assert!(
            matches!(&e, ProtoError::Rules { id: got, .. } if got == id),
            "{e}"
        );
    }
    // a re-lock entry for an unlock entry without a re-lock
    let mut v = locked(&["write"]);
    v["unlock"][0].as_object_mut().unwrap().remove("relock");
    assert_eq!(refused(&v).0, "c_relock");
    // an ordinary rule on a credential layout stays refused
    let mut v = locked(&["write"]);
    v["read_allowlist"]
        .as_array_mut()
        .unwrap()
        .push(with_src(json!({
        "id": "r_unlock", "match": {"kind": "structured", "layout": "ulk", "where": []}})));
    assert_eq!(refused(&v).0, "r_unlock");
}

#[test]
fn an_older_document_with_the_section_is_refused_naming_it_and_the_version() {
    let mut v = locked(&["write"]);
    v["schema_version"] = json!("0.3.32");
    let e = Rules::load(&v).unwrap_err().to_string();
    assert!(
        e.contains("credential_allowlist") && e.contains("0.3.33"),
        "{e}"
    );
}
