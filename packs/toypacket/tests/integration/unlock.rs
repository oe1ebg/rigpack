//! The unlock declaration (schema 0.3.31, P57) on the toypacket protocol, in the integration tier (SPEC R16): the
//! protocol of the pack is taken as a value, raised to 0.3.31 in the test and extended with made-up secret slot,
//! unlock and relock steps and layouts. Nothing is added to the pack's own protocol, its fixtures or the conformance
//! tree.

use serde_json::{json, Value};

use rigpack_pack_toypacket::tp_spec;
use rigpack_proto::{Identity, ProtoError, Protocol, SecretEncoding, UnlockPath};

fn extended() -> Value {
    let mut v = tp_spec().dictionary("protocol.json").unwrap().clone();
    v["schema_version"] = json!("0.3.31");
    v["frame_layouts"].as_array_mut().unwrap().extend([
        json!({"key": "tp_unlock", "kind": "binary",
               "fields": [{"name": "sync", "offset": 0, "width": 1},
                          {"name": "phrase", "offset": 1, "width": 4}],
               "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1},
               "doc": "Made up. A frame that carries the secret phrase.",
               "evidence": "?", "source": ["capture"]}),
        json!({"key": "tp_relock", "kind": "binary",
               "fields": [{"name": "sync", "offset": 0, "width": 1}],
               "doc": "Made up. A frame that locks the toy radio again.",
               "evidence": "?", "source": ["capture"]}),
    ]);
    v["steps"].as_array_mut().unwrap().extend([
        json!({"key": "tp_unlock_step", "framing": "packet_answer", "timeout_ms": 500,
               "evidence": "?", "source": ["capture"]}),
        json!({"key": "tp_relock_step", "framing": "packet_answer", "timeout_ms": 500,
               "evidence": "?", "source": ["capture"]}),
    ]);
    v["operator_values"].as_array_mut().unwrap().push(json!({
        "key": "tp_phrase", "models": ["TP1A"], "firmware": ["ID-1.0"],
        "step": "tp_unlock_step", "layout": "tp_unlock", "field": "phrase", "type": "secret",
        "min": 2, "max": 4, "required": true, "encoding": "ascii", "pad": 32,
        "doc": "Made up. The phrase that unlocks the toy radio.",
        "evidence": "?", "source": ["capture"]}));
    v["unlock"] = json!([{
        "key": "tp_unlock_rw", "models": ["TP1A"], "firmware": ["ID-1.0"],
        "paths": ["read", "write"], "secret": "tp_phrase",
        "unlock": {"step": "tp_unlock_step", "layout": "tp_unlock"},
        "relock": {"step": "tp_relock_step", "layout": "tp_relock"},
        "doc": "Made up.", "evidence": "?", "source": ["capture"]}]);
    v
}

fn identity(firmware: &str) -> Identity {
    Identity {
        model: "TP1A".to_string(),
        firmware: firmware.to_string(),
        size: 0,
    }
}

#[test]
fn the_extended_toypacket_protocol_loads_and_the_declaration_reads_back() {
    let p = Protocol::from_value(&extended()).unwrap();
    assert_eq!(p.unlock().entries().len(), 1);
    for path in [UnlockPath::Read, UnlockPath::Write] {
        let e = p.unlock().for_identity(&identity("ID-1.0"), path).unwrap();
        assert_eq!(e.unlock.step, "tp_unlock_step");
        assert_eq!(e.unlock.layout, "tp_unlock");
        let r = e.relock.as_ref().unwrap();
        assert_eq!(
            (r.step.as_str(), r.layout.as_str()),
            ("tp_relock_step", "tp_relock")
        );
        assert_eq!((e.secret.min, e.secret.max), (2, 4));
        assert_eq!(e.secret.encoding, SecretEncoding::Ascii);
        assert_eq!(e.secret.pad, Some(32));
    }
    assert!(p
        .unlock()
        .for_identity(&identity("ID-9.9"), UnlockPath::Read)
        .is_none());
    // the secret slot is not a uint slot
    assert!(p
        .operator_values()
        .slots()
        .iter()
        .all(|s| s.key != "tp_phrase"));
}

#[test]
fn an_allowlist_entry_on_the_unlock_layout_is_refused_naming_the_rule_and_the_entry() {
    let mut v = extended();
    v["read_allowlist"].as_array_mut().unwrap().push(json!({
        "id": "rd_unlock", "match": {"kind": "structured", "layout": "tp_unlock", "where": []},
        "evidence": "?", "source": ["capture"], "doc": "Made up."}));
    match Protocol::from_value(&v) {
        Err(ProtoError::Rules { id, message }) => {
            assert_eq!(id, "rd_unlock");
            assert!(message.contains("tp_unlock_rw"), "{message}");
        }
        other => panic!("not refused: {other:?}"),
    }
}
