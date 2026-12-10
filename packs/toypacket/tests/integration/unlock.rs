//! The unlock declaration (schema 0.3.31, P57) and the credential frame class (schema 0.3.33, P58) on the toypacket
//! protocol, in the integration tier (SPEC R16): the pack's own protocol declares the made-up secret slot, unlock entry
//! and credential entries of the locked toy radio (the made-up firmware LK-1.0); the tests take it as a value and change
//! it to show each refusal of the loader.

use serde_json::{json, Value};

use rigpack_pack_toypacket::proto::{
    accepts_relock, accepts_unlock, answer, cmd, relock_request, setsecret_request, unlock_request,
    LOCKED_FIRMWARE, STATUS_NAK, STATUS_OK,
};
use rigpack_pack_toypacket::tp_spec;
use rigpack_proto::{
    CredentialFrame, Identity, ProtoError, Protocol, SecretEncoding, SecretValue, UnlockPath,
};

fn base() -> Value {
    tp_spec().dictionary("protocol.json").unwrap().clone()
}

fn identity(firmware: &str) -> Identity {
    Identity {
        model: "TP1A".to_string(),
        firmware: firmware.to_string(),
        size: 0,
    }
}

fn refused(v: &Value) -> (String, String) {
    match Protocol::from_value(v) {
        Err(ProtoError::Rules { id, message }) => (id, message),
        Err(ProtoError::Spec { step, message }) => (step, message),
        other => panic!("not refused: {other:?}"),
    }
}

fn credential(id: &str, unlock: &str, frame: &str, layout: &str, wh: Value) -> Value {
    json!({"id": id, "unlock": unlock, "frame": frame,
           "match": {"kind": "structured", "layout": layout, "where": wh},
           "evidence": "?", "source": ["capture"], "doc": "Made up."})
}

fn with_credential(entry: Value) -> Value {
    let mut v = base();
    v["credential_allowlist"]
        .as_array_mut()
        .unwrap()
        .push(entry);
    v
}

#[test]
fn the_protocol_of_the_pack_declares_the_locked_radio_and_reads_back() {
    let p = Protocol::from_value(&base()).unwrap();
    assert_eq!(p.unlock().entries().len(), 1);
    for path in [UnlockPath::Read, UnlockPath::Write] {
        let e = p
            .unlock()
            .for_identity(&identity(LOCKED_FIRMWARE), path)
            .unwrap();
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
    for firmware in ["ID-1.0", "PD-1.0", "RQ-1.0", ""] {
        assert!(p
            .unlock()
            .for_identity(&identity(firmware), UnlockPath::Read)
            .is_none());
    }
    assert!(p
        .operator_values()
        .slots()
        .iter()
        .all(|s| s.key != "tp_phrase"));
}

#[test]
fn the_credential_entries_read_back_and_no_rule_names_the_set_secret_layout() {
    let p = Protocol::from_value(&base()).unwrap();
    let c = p.unlock().credentials();
    let ids: Vec<_> = c.iter().map(|e| (e.id.as_str(), e.frame)).collect();
    assert_eq!(
        ids,
        [
            ("cr_unlock", CredentialFrame::Unlock),
            ("cr_relock", CredentialFrame::Relock)
        ]
    );
    assert!(c
        .iter()
        .all(|e| e.paths() == [UnlockPath::Read, UnlockPath::Write]));
    let text = tp_spec().dictionary("protocol.json").unwrap().to_string();
    assert!(text.contains("tp_setsecret"));
    let v = base();
    for section in [
        "read_allowlist",
        "write_set",
        "deny",
        "credential_allowlist",
    ] {
        for r in v[section].as_array().unwrap() {
            assert_ne!(r["match"]["layout"], "tp_setsecret", "{r}");
        }
    }
}

#[test]
fn an_allowlist_entry_on_the_unlock_layout_is_refused_naming_the_rule_and_the_entry() {
    for section in ["read_allowlist", "write_set"] {
        let mut v = base();
        v[section].as_array_mut().unwrap().push(json!({
            "id": "rd_unlock", "match": {"kind": "structured", "layout": "tp_unlock", "where": []},
            "evidence": "?", "source": ["capture"], "doc": "Made up."}));
        let (id, message) = refused(&v);
        assert_eq!(id, "rd_unlock");
        assert!(message.contains("tp_unlock_rw"), "{message}");
    }
}

#[test]
fn a_credential_entry_with_a_where_on_another_field_loads() {
    let v = with_credential(credential(
        "cr_other",
        "tp_unlock_rw",
        "unlock",
        "tp_unlock",
        json!([{"field": "sync", "equals": 177}]),
    ));
    assert_eq!(
        Protocol::from_value(&v)
            .unwrap()
            .unlock()
            .credentials()
            .len(),
        3
    );
}

#[test]
fn every_credential_refusal_names_the_entry_id() {
    let cases: Vec<(&str, Value)> = vec![
        (
            "unknown unlock key",
            credential("cr_x", "nope", "unlock", "tp_unlock", json!([])),
        ),
        (
            "another layout",
            credential("cr_x", "tp_unlock_rw", "unlock", "tp_packet", json!([])),
        ),
        (
            "the re-lock layout for the unlock frame",
            credential("cr_x", "tp_unlock_rw", "unlock", "tp_relock", json!([])),
        ),
        (
            "a where on the secret field",
            credential(
                "cr_x",
                "tp_unlock_rw",
                "unlock",
                "tp_unlock",
                json!([{"field": "phrase", "equals": 1}]),
            ),
        ),
        (
            "a where on the secret field through a range",
            credential(
                "cr_x",
                "tp_unlock_rw",
                "unlock",
                "tp_unlock",
                json!([{"field": "phrase", "range": [1, 2]}]),
            ),
        ),
        (
            "an id used in the read allowlist",
            credential("rd_ident", "tp_unlock_rw", "unlock", "tp_unlock", json!([])),
        ),
        (
            "an id used in the write set",
            credential("wr_stamp", "tp_unlock_rw", "unlock", "tp_unlock", json!([])),
        ),
        (
            "an id used in the deny list",
            credential(
                "dn_leave_unsafe",
                "tp_unlock_rw",
                "unlock",
                "tp_unlock",
                json!([]),
            ),
        ),
        (
            "an id used twice",
            credential(
                "cr_unlock",
                "tp_unlock_rw",
                "unlock",
                "tp_unlock",
                json!([]),
            ),
        ),
    ];
    for (what, entry) in cases {
        let id = entry["id"].as_str().unwrap().to_string();
        let (named, message) = refused(&with_credential(entry));
        assert_eq!(named, id, "{what}: {message}");
        assert!(!message.is_empty(), "{what}");
    }
}

#[test]
fn a_match_that_is_not_structured_is_refused() {
    let mut e = credential("cr_x", "tp_unlock_rw", "unlock", "tp_unlock", json!([]));
    e["match"] = json!({"kind": "literal", "bytes": "b1"});
    let (id, _) = refused(&with_credential(e));
    assert_eq!(id, "cr_x");
}

#[test]
fn a_relock_entry_for_an_unlock_without_a_relock_is_refused() {
    let mut v = base();
    v["unlock"][0].as_object_mut().unwrap().remove("relock");
    let (id, message) = refused(&v);
    assert_eq!(id, "cr_relock");
    assert!(message.contains("re-lock"), "{message}");
}

#[test]
fn the_section_in_a_document_below_0_3_33_is_refused_naming_the_section_and_the_version() {
    for old in ["0.3.31", "0.3.32"] {
        let mut v = base();
        v["schema_version"] = json!(old);
        let (step, message) = refused(&v);
        assert_eq!(step, "credential_allowlist");
        assert!(message.contains("credential_allowlist"), "{message}");
        assert!(message.contains("0.3.33"), "{message}");
    }
}

#[test]
fn the_secret_fills_the_declared_field_padded_with_a_valid_checksum() {
    let p = Protocol::from_value(&base()).unwrap();
    let e = p.unlock().entry("tp_unlock_rw").unwrap();
    let frame = e
        .fill_secret(&unlock_request(), &SecretValue::new("ok"))
        .unwrap();
    assert_eq!(&frame[..6], &[0xB1, b'o', b'k', b' ', b' ', frame[5]]);
    assert_eq!(
        frame[5],
        frame[..5].iter().fold(0u8, |a, &b| a.wrapping_add(b))
    );
    // too short, too long and not ASCII do not fit the slot
    for bad in ["o", "ok123", "ök"] {
        assert!(e
            .fill_secret(&unlock_request(), &SecretValue::new(bad))
            .is_none());
    }
}

#[test]
fn the_secret_never_shows_in_its_debug_output() {
    let s = SecretValue::new("hunter2");
    let text = format!("{s:?}");
    assert!(!text.contains("hunter2") && !text.contains("104"), "{text}");
}

#[test]
fn the_answer_checks_of_the_pack_accept_only_a_good_answer_to_their_command() {
    assert!(accepts_unlock(&answer(cmd::UNLOCK, STATUS_OK, &[])));
    assert!(!accepts_unlock(&answer(cmd::UNLOCK, STATUS_NAK, &[])));
    assert!(!accepts_unlock(&answer(cmd::RELOCK, STATUS_OK, &[])));
    assert!(accepts_relock(&answer(cmd::RELOCK, STATUS_OK, &[])));
    assert!(!accepts_relock(&answer(cmd::RELOCK, STATUS_NAK, &[])));
    assert_eq!(relock_request().len(), 2);
    assert_eq!(setsecret_request("a", "b").len(), 12);
}

#[test]
fn an_entry_with_an_unknown_member_or_frame_fails_the_schema() {
    for (member, value) in [
        ("opt_in", json!("x")),
        ("targets", json!(["TP1A"])),
        ("request_framing", json!("x")),
        ("refinement", json!("x")),
        ("frame", json!("erase")),
    ] {
        let mut e = credential("cr_x", "tp_unlock_rw", "unlock", "tp_unlock", json!([]));
        e[member] = value;
        let (step, message) = refused(&with_credential(e));
        assert_eq!(step, "protocol.json", "{member}");
        assert!(
            message.contains("protocol.schema.json"),
            "{member}: {message}"
        );
    }
}

// ---------------------------------------------------------------------------------------------- the recorded scenarios

/// Replay one scenario of `conformance/toypacket/unlock/` (a plain read run with the made-up secret) through the kit's
/// driver over the packet fake: the result and the entries of the frames that reached the radio.
fn replay_unlock(name: &str) -> (Result<(), rigpack_io::DriverError>, Vec<String>, Value) {
    use rigpack_io::{Clock, Driver, DriverOptions, FakePacketOpener, Transcript};
    struct Quiet;
    impl Clock for Quiet {
        fn sleep(&mut self, _ms: rigpack_proto::Millis) {}
    }
    let dir = super::root().join("unlock").join(name);
    let doc: Value =
        serde_json::from_slice(&std::fs::read(dir.join("01-read.json")).unwrap()).unwrap();
    let image = std::fs::read(
        super::root().join(
            doc["driver"]["image"]
                .as_str()
                .unwrap()
                .strip_prefix("toypacket/")
                .unwrap(),
        ),
    )
    .unwrap();
    let mut opener = FakePacketOpener::new(vec![Transcript::from_json(&doc).unwrap()]);
    let backup = std::env::temp_dir().join(format!(
        "rigpack-tp-unlock-it-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&backup);
    std::fs::create_dir_all(&backup).unwrap();
    let result = Driver::<rigpack_pack_toypacket::TpGate>::new(DriverOptions {
        backup_dir: Some(backup.clone()),
        ..DriverOptions::default()
    })
    .with_secret(SecretValue::new(doc["driver"]["secret"].as_str().unwrap()))
    .read_packets(
        &rigpack_pack_toypacket::driver::identity(&image).unwrap(),
        &mut opener,
        &mut Quiet,
    )
    .map(|_| ());
    std::fs::remove_dir_all(&backup).unwrap();
    let entries = opener.links()[0]
        .borrow()
        .sent()
        .iter()
        .map(|f| f.entry.clone())
        .collect();
    (result, entries, doc["driver"].clone())
}

#[test]
fn the_unlock_scenarios_replay_through_the_driver_and_end_as_recorded() {
    for name in [
        "unlock_accepted",
        "unlock_refused",
        "unlock_silent",
        "relock_refused",
    ] {
        let (result, entries, driver) = replay_unlock(name);
        match driver["expect"].as_str().unwrap() {
            "ok" => result.unwrap(),
            code => assert_eq!(result.unwrap_err().code(), code, "{name}"),
        }
        assert_eq!(
            entries.iter().filter(|e| *e == "cr_unlock").count() as u64,
            driver["unlock"]["sent"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(
            entries.iter().filter(|e| *e == "cr_relock").count() as u64,
            driver["unlock"]["relock"].as_u64().unwrap(),
            "{name}"
        );
        assert_eq!(entries[0], "cr_unlock", "{name}");
    }
}

#[test]
fn the_gate_corpus_admits_credential_frames_only_in_the_marked_configurations_and_keeps_every_other_verdict(
) {
    let corpus: Value =
        serde_json::from_slice(&std::fs::read(super::root().join("gate/corpus.json")).unwrap())
            .unwrap();
    let marked: Vec<&str> = corpus["configs"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["secret_marker"] == true)
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(marked, ["read_secret", "write_secret"]);
    let mut admitted = std::collections::BTreeSet::new();
    for case in corpus["cases"].as_array().unwrap() {
        let entry = case["twin"]["entry"].as_str().unwrap_or("");
        if entry.starts_with("cr_") {
            assert!(marked.contains(&case["config"].as_str().unwrap()), "{case}");
            admitted.insert(entry.to_owned());
        }
        // the set-secret layout is never admitted, whatever the configuration
        if case["frame"].as_str().unwrap().starts_with("b3")
            && case["frame"].as_str().unwrap().len() == 24
        {
            assert_eq!(case["twin"]["decision"], "refuse", "{case}");
        }
    }
    assert_eq!(
        admitted.into_iter().collect::<Vec<_>>(),
        ["cr_relock", "cr_unlock"]
    );
    // the unmarked and the marked configurations of one path decide every other frame alike
    let credential: std::collections::BTreeSet<&str> = corpus["cases"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["twin"]["entry"].as_str().unwrap_or("").starts_with("cr_"))
        .map(|c| c["frame"].as_str().unwrap())
        .collect();
    assert_eq!(credential.len(), 4);
    let verdict = |config: &str, frame: &str| {
        corpus["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["config"] == config && c["frame"] == frame)
            .map(|c| c["twin"].clone())
    };
    for case in corpus["cases"].as_array().unwrap() {
        let frame = case["frame"].as_str().unwrap();
        for (plain, with_marker) in [("read", "read_secret"), ("write", "write_secret")] {
            if case["config"] == plain && !credential.contains(frame) {
                assert_eq!(
                    verdict(with_marker, frame),
                    Some(case["twin"].clone()),
                    "{frame}"
                );
            }
        }
    }
}
