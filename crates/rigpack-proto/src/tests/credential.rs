//! The credential frame class (schema 0.3.33, P58): the loader's refusals, the secret value, the fill of the declared
//! field and the one-exchange machine.

use serde_json::{json, Value};

use crate::action::{Action, Outcome, Reason};
use crate::credential::{CredentialMachine, SecretValue};
use crate::machine::Machine;
use crate::testkit::demo_protocol;
use crate::unlock::{load, CredentialFrame, UnlockPath};

fn base() -> Value {
    json!({
        "schema_version": "0.3.33",
        "steps": [{"key": "open_step"}, {"key": "close_step"}],
        "frame_layouts": [
            {"key": "cred", "kind": "binary",
             "fields": [
                 {"name": "sync", "offset": 0, "width": 1},
                 {"name": "pass", "offset": 1, "width": 8}],
             "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1}},
            {"key": "leave", "kind": "binary",
             "fields": [{"name": "sync", "offset": 0, "width": 1}]},
            {"key": "ord", "kind": "binary",
             "fields": [{"name": "sync", "offset": 0, "width": 1}]}
        ],
        "read_allowlist": [
            {"id": "rd_ord", "match": {"kind": "structured", "layout": "ord", "where": []}}],
        "write_set": [],
        "deny": [{"id": "dn_x", "match": {"kind": "literal", "bytes": "00"}}],
        "operator_values": [
            {"key": "pass_key", "models": ["M1"], "firmware": ["F1"],
             "step": "open_step", "layout": "cred", "field": "pass", "type": "secret",
             "min": 4, "max": 8, "required": true, "encoding": "ascii", "pad": 0}
        ],
        "unlock": [
            {"key": "u1", "models": ["M1"], "firmware": ["F1"], "paths": ["write"],
             "secret": "pass_key",
             "unlock": {"step": "open_step", "layout": "cred"},
             "relock": {"step": "close_step", "layout": "leave"}}
        ],
        "credential_allowlist": [
            {"id": "cr_unlock", "unlock": "u1", "frame": "unlock",
             "match": {"kind": "structured", "layout": "cred", "where": [{"field": "sync", "equals": 1}]}},
            {"id": "cr_relock", "unlock": "u1", "frame": "relock",
             "match": {"kind": "structured", "layout": "leave", "where": []}}
        ]
    })
}

fn refused(edit: impl FnOnce(&mut Value), id: &str, reason: &str) {
    let mut v = base();
    edit(&mut v);
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains(id), "{e} lacks {id}");
    assert!(e.contains(reason), "{e} lacks {reason}");
}

#[test]
fn a_valid_section_loads_with_the_paths_of_its_unlock_entry() {
    let set = load(&base()).unwrap();
    let c = set.credentials();
    assert_eq!(c.len(), 2);
    assert_eq!(c[0].frame, CredentialFrame::Unlock);
    assert_eq!(c[1].frame, CredentialFrame::Relock);
    assert_eq!(c[0].layout, "cred");
    assert_eq!(c[0].paths(), [UnlockPath::Write]);
    assert_eq!(c[0].match_spec()["layout"], "cred");
}

#[test]
fn every_refusal_names_the_entry_id_and_the_reason() {
    refused(
        |v| v["credential_allowlist"][0]["unlock"] = json!("nope"),
        "cr_unlock",
        "not a declared unlock entry",
    );
    refused(
        |v| {
            v["unlock"][0].as_object_mut().unwrap().remove("relock");
        },
        "cr_relock",
        "no re-lock",
    );
    refused(
        |v| v["credential_allowlist"][0]["match"]["layout"] = json!("ord"),
        "cr_unlock",
        "not the unlock layout",
    );
    refused(
        |v| v["credential_allowlist"][1]["match"]["layout"] = json!("cred"),
        "cr_relock",
        "not the relock layout",
    );
    refused(
        |v| v["credential_allowlist"][0]["match"]["kind"] = json!("regex"),
        "cr_unlock",
        "structured",
    );
    refused(
        |v| {
            v["credential_allowlist"][0]["match"]["where"] = json!([{"field": "pass", "equals": 1}])
        },
        "cr_unlock",
        "secret field",
    );
    refused(
        |v| {
            v["credential_allowlist"][0]["match"]["where"] =
                json!([{"payload": [{"field": "cred.pass", "one_of": [1, 2]}]}])
        },
        "cr_unlock",
        "secret field",
    );
    refused(
        |v| {
            v["credential_allowlist"][0]["match"]["where"] =
                json!([{"address_range": {"address": "pass", "length": "sync", "lo": 0, "hi": 9}}])
        },
        "cr_unlock",
        "secret field",
    );
    for (section, id) in [("read_allowlist", "rd_ord"), ("deny", "dn_x")] {
        let _ = section;
        refused(
            |v| v["credential_allowlist"][0]["id"] = json!(id),
            id,
            "already used",
        );
    }
    refused(
        |v| v["credential_allowlist"][1]["id"] = json!("cr_unlock"),
        "cr_unlock",
        "already used",
    );
}

#[test]
fn a_vendor_request_id_counts_as_used() {
    let mut v = base();
    v["vendor_control"] = json!({"requests": [{"id": "vc_a"}], "deny": [{"id": "vc_d"}]});
    v["credential_allowlist"][0]["id"] = json!("vc_a");
    assert!(load(&v).unwrap_err().to_string().contains("vc_a"));
    let mut v = base();
    v["vendor_control"] = json!({"requests": [{"id": "vc_a"}], "deny": [{"id": "vc_d"}]});
    v["credential_allowlist"][0]["id"] = json!("vc_d");
    assert!(load(&v).unwrap_err().to_string().contains("vc_d"));
}

#[test]
fn a_where_on_another_field_loads_and_an_ordinary_rule_on_a_credential_layout_is_refused() {
    let mut v = base();
    v["credential_allowlist"][0]["match"]["where"] =
        json!([{"field": "sync", "range": [0, 3]}, {"frame_length": [10, 10]}]);
    assert!(load(&v).is_ok());
    for section in ["read_allowlist", "write_set"] {
        for layout in ["cred", "leave"] {
            let mut v = base();
            v[section].as_array_mut().unwrap().push(json!(
                {"id": "ord2", "match": {"kind": "structured", "layout": layout, "where": []}}));
            let e = load(&v).unwrap_err().to_string();
            assert!(e.contains("ord2") && e.contains("u1"), "{e}");
        }
    }
}

#[test]
fn the_section_needs_0_3_33_and_names_both() {
    for old in ["0.3.31", "0.3.32"] {
        let mut v = base();
        v["schema_version"] = json!(old);
        let e = load(&v).unwrap_err().to_string();
        assert!(
            e.contains("credential_allowlist") && e.contains("0.3.33"),
            "{e}"
        );
    }
}

#[test]
fn a_section_without_an_unlock_entry_is_refused() {
    let mut v = base();
    v.as_object_mut().unwrap().remove("unlock");
    v.as_object_mut().unwrap().remove("operator_values");
    let e = load(&v).unwrap_err().to_string();
    assert!(e.contains("cr_unlock"), "{e}");
}

#[test]
fn the_fill_pads_to_the_field_width_and_recomputes_the_checksum() {
    let set = load(&base()).unwrap();
    let e = set.entry("u1").unwrap();
    let frame = vec![1u8; 10];
    let filled = e.fill_secret(&frame, &SecretValue::new("abcd")).unwrap();
    assert_eq!(&filled[..9], &[1, b'a', b'b', b'c', b'd', 0, 0, 0, 0]);
    assert_eq!(
        filled[9],
        filled[..9].iter().fold(0u8, |a, &b| a.wrapping_add(b))
    );
    assert!(e.fill_secret(&frame, &SecretValue::new("abc")).is_none());
    assert!(e
        .fill_secret(&frame, &SecretValue::new("abcdefghi"))
        .is_none());
    assert!(e.fill_secret(&frame, &SecretValue::new("abcdé")).is_none());
    assert!(e
        .fill_secret(&[1u8; 8], &SecretValue::new("abcd"))
        .is_none());
}

#[test]
fn the_secret_has_a_fixed_debug_output() {
    let s = SecretValue::new("sesame");
    assert_eq!(format!("{s:?}"), "SecretValue(<secret>)");
    for text in ["", "a", "a longer made-up phrase"] {
        assert_eq!(
            format!("{:?}", SecretValue::new(text)),
            "SecretValue(<secret>)"
        );
    }
    assert_eq!(s.len(), 6);
    assert!(!s.is_empty() && s.is_ascii() && s.is_utf8());
    assert!(SecretValue::new("").is_empty());
}

fn accepts(answer: &[u8]) -> bool {
    answer == b"OK\n"
}

fn machine(configure: bool) -> CredentialMachine {
    CredentialMachine::new(
        demo_protocol(),
        "end",
        b"SECRET\n".to_vec(),
        accepts,
        configure,
    )
    .unwrap()
}

fn sends(actions: &[Action]) -> usize {
    actions
        .iter()
        .filter(|a| matches!(a, Action::Send(_)))
        .count()
}

#[test]
fn an_accepted_answer_ends_the_exchange_with_one_frame() {
    let mut m = machine(false);
    let first = m.start(0);
    assert_eq!(sends(&first), 1);
    assert!(m.start(1).is_empty(), "a second start sends nothing");
    // an event-free answer in two chunks
    assert!(m.feed(b"O", 5).is_empty() || sends(&m.feed(b"", 5)) == 0);
    let done = m.feed(b"K\n", 6);
    assert!(
        matches!(done.last(), Some(Action::Done(Outcome::Completed))),
        "{done:?}"
    );
    assert!(m.tick(10_000).is_empty());
}

#[test]
fn a_refused_answer_fails_and_nothing_is_sent_again() {
    let mut m = machine(false);
    assert_eq!(sends(&m.start(0)), 1);
    let out = m.feed(b"NO\n", 5);
    assert_eq!(sends(&out), 0);
    assert!(
        matches!(out.last(), Some(Action::Failed(f)) if f.step == "end" && f.reason == Reason::Nak)
    );
}

#[test]
fn a_silent_radio_times_out_without_a_second_frame() {
    let mut m = machine(false);
    assert_eq!(sends(&m.start(0)), 1);
    let out = m.tick(1000);
    assert_eq!(sends(&out), 0);
    assert!(matches!(out.last(), Some(Action::Failed(f)) if f.reason == Reason::Timeout));
}

#[test]
fn a_dropped_link_fails_with_disconnected() {
    let mut m = machine(false);
    m.start(0);
    let out = m.disconnected();
    assert!(matches!(out.last(), Some(Action::Failed(f)) if f.reason == Reason::Disconnected));
    assert!(m.disconnected().is_empty());
}

#[test]
fn an_unknown_step_is_a_pack_error() {
    assert!(CredentialMachine::new(demo_protocol(), "nope", vec![1], accepts, false).is_err());
}
