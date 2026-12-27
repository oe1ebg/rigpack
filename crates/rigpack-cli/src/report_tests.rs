//! Unit tests of the pure parts of `report`: the capture lines, the exchange log, the unexplained frames, the failure
//! and the unseen values. No radio and no fixture file is used.

use rigpack_codec::{Detected, Finding, Pack, Severity};
use rigpack_io::DriverError;
use rigpack_pack_toyclone::TOYCLONE;
use serde_json::{json, Map, Value};

use crate::report::*;

const CAPTURE: &str = "\
0 control {\"kind\":\"line\"}
0 send 54433f0d0a path=read entry=rd_ident
5 recv 54434f4b20544331410d0a
5 send 520000010053 path=read entry=rd_block
9 recv 0102
12 timeout
13 observe 0x83 ee01
20 disconnect
";

fn steps() -> Vec<String> {
    vec!["ident".into(), "read_block".into()]
}

#[test]
fn the_capture_lines_keep_the_lengths_and_never_the_bytes() {
    let events = parse_capture_lines(CAPTURE);
    assert_eq!(
        events,
        vec![
            Event::Control(0),
            Event::Send {
                at: 0,
                len: 5,
                path: "read".into(),
                entry: "rd_ident".into()
            },
            Event::Recv { at: 5, len: 11 },
            Event::Send {
                at: 5,
                len: 6,
                path: "read".into(),
                entry: "rd_block".into()
            },
            Event::Recv { at: 9, len: 2 },
            Event::Timeout(12),
            Event::Observe { at: 13, len: 2 },
            Event::Disconnect(20),
        ]
    );
    // a line that is no event is skipped
    assert!(parse_capture_lines("# note\nx recv 00\n5\n").is_empty());
}

#[test]
fn the_exchange_log_has_one_entry_per_event_and_a_receive_names_the_step_of_its_send() {
    let log = exchange(&parse_capture_lines(CAPTURE), &steps());
    assert_eq!(log.len(), 8);
    assert_eq!(
        log[0],
        json!({"at_ms": 0, "direction": "control", "length": 0})
    );
    assert_eq!(
        log[1],
        json!({"at_ms": 0, "direction": "send", "length": 5,
               "gate": {"path": "read", "entry": "rd_ident"}})
    );
    assert_eq!(
        log[2],
        json!({"at_ms": 5, "direction": "recv", "length": 11, "step": "ident"})
    );
    assert_eq!(log[4]["step"], "read_block");
    assert_eq!(log[5]["direction"], "timeout");
    assert_eq!(
        log[6],
        json!({"at_ms": 13, "direction": "observe", "length": 2})
    );
    assert_eq!(log[7]["direction"], "disconnect");
    // an entry that no step is named like gives no step
    let log = exchange(&parse_capture_lines(CAPTURE), &[]);
    assert_eq!(log[2]["step"], Value::Null);
    // no entry holds a member for bytes
    for e in &log {
        assert!(e.get("bytes").is_none() && e.get("hex").is_none());
    }
}

#[test]
fn an_observed_packet_is_listed_and_a_packet_link_lists_a_second_answer() {
    let events = parse_capture_lines(CAPTURE);
    let list = unexplained(&events, false);
    assert_eq!(
        list,
        vec![json!({"side": "radio", "reason": "observed_endpoint", "at_ms": 13, "length": 2})]
    );
    let text = "\
0 send 01 path=read entry=rd_ident
4 recv 0a0b
6 recv 0c
9 timeout
11 recv 0d
";
    let events = parse_capture_lines(text);
    // a stream delivers one answer in several chunks: nothing is extra
    assert!(unexplained(&events, false).is_empty());
    // a packet is a whole answer: the second one after one send is extra, the count starts again after a timeout
    assert_eq!(
        unexplained(&events, true),
        vec![json!({"side": "radio", "reason": "extra_answer_bytes", "at_ms": 6, "length": 1})]
    );
}

#[test]
fn a_receive_before_any_send_is_not_planned() {
    let events = parse_capture_lines("1 recv 0a0b0c\n2 send 01 path=read entry=rd_ident\n");
    assert_eq!(
        unexplained(&events, true),
        vec![json!({"side": "radio", "reason": "not_planned", "at_ms": 1, "length": 3})]
    );
}

fn map(nulls: &[&str]) -> Map<String, Value> {
    let mut m = Map::new();
    for k in [
        "identity",
        "model_status",
        "device_info",
        "findings",
        "unseen_values",
    ] {
        m.insert(
            k.into(),
            if nulls.contains(&k) {
                Value::Null
            } else {
                json!([])
            },
        );
    }
    m
}

#[test]
fn the_missing_parts_are_the_null_parts_that_the_failure_took() {
    // a failure before anything was known
    let all = map(&[
        "identity",
        "model_status",
        "device_info",
        "findings",
        "unseen_values",
    ]);
    assert_eq!(
        missing_parts(&all, true),
        [
            "identity",
            "model_status",
            "device_info",
            "findings",
            "unseen_values"
        ]
    );
    // a pack without a device-info list: its null is no loss
    assert_eq!(
        missing_parts(&all, false),
        ["identity", "model_status", "findings", "unseen_values"]
    );
    // the image was read; the device-info read failed
    assert_eq!(missing_parts(&map(&["device_info"]), true), ["device_info"]);
    // the identity reports no model: the null model status is not a loss
    assert!(missing_parts(&map(&["model_status"]), true).is_empty());
    assert!(missing_parts(&map(&[]), true).is_empty());
}

#[test]
fn a_failure_holds_codes_and_never_the_message() {
    let f = Failed::driver(DriverError::MachineFailed {
        session: "backup",
        failure: rigpack_proto::Failure {
            reason: rigpack_proto::Reason::Timeout,
            step: "read_block".into(),
            address: Some(0x40),
            key: None,
        },
    });
    let v = failure_json(&f, &["findings"]);
    assert_eq!(
        v,
        json!({"code": "machine-failed", "reason": "timeout", "step": "read_block",
               "missing": ["findings"]})
    );
    let f = Failed::driver(DriverError::ImageUnknown);
    let v = failure_json(&f, &[]);
    assert_eq!(v["code"], "image-unknown");
    assert_eq!(v["reason"], Value::Null);
    assert_eq!(v["step"], Value::Null);
    assert_eq!(v["missing"], json!([]));
    // a step that is no key is not written
    assert_eq!(key_or_null("Bad Step"), Value::Null);
    assert_eq!(key_or_null("read_block"), json!("read_block"));
}

fn finding(code: &str, offset: usize, region: &str) -> Finding {
    Finding::new(
        code,
        Severity::Warning,
        rigpack_codec::check::accounting::RULE_UNKNOWN,
        Some(offset),
        region,
        "a message that the report never holds",
    )
}

fn toyclone_image(vendor: &[u8; 12]) -> (Vec<u8>, Detected) {
    let mut bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toyclone/files/image_a_basic.tcimg"),
    )
    .unwrap();
    bytes[1722..1734].copy_from_slice(vendor);
    static KIT: rigpack_codec::Kit = rigpack_codec::Kit::new(&[&TOYCLONE]);
    let (_, _, d) = KIT.detect(&bytes).unwrap();
    (bytes, d)
}

#[test]
fn an_unseen_range_is_listed_with_its_content_and_a_secret_one_is_withheld() {
    let vendor = [9u8; 12];
    let (bytes, d) = toyclone_image(&vendor);
    let findings = [finding("known-undecoded", 1722, "tc_image.vendor")];
    let list = unseen_values(TOYCLONE.spec(), &d, &bytes, &findings);
    assert_eq!(
        list,
        vec![
            json!({"key": "tc_image.vendor", "region": "tc_image.vendor",
                    "offset": 1722, "size": 12, "content": "090909090909090909090909"})
        ]
    );
    // the same finding twice names the range once; a finding of another rule or place names none
    let twice = [findings[0].clone(), findings[0].clone()];
    assert_eq!(unseen_values(TOYCLONE.spec(), &d, &bytes, &twice).len(), 1);
    let mut other = findings[0].clone();
    other.rule = "size".into();
    assert!(unseen_values(TOYCLONE.spec(), &d, &bytes, &[other]).is_empty());
    let away = [finding("known-undecoded", 10, "tc_image.vendor")];
    assert!(unseen_values(TOYCLONE.spec(), &d, &bytes, &away).is_empty());
    // a range that overlaps a secret byte span has no content
    let held = [(1700usize, 1723usize)];
    let list = unseen_with(TOYCLONE.spec(), &d, &bytes, &findings, &held);
    assert_eq!(list[0]["withheld"], json!(true));
    assert!(list[0].get("content").is_none());
    let apart = [(0usize, 100usize)];
    assert!(
        unseen_with(TOYCLONE.spec(), &d, &bytes, &findings, &apart)[0]
            .get("content")
            .is_some()
    );
}

#[test]
fn a_finding_has_no_message() {
    let f = finding("known-undecoded", 4, "r");
    let v = finding_json(&f);
    assert_eq!(
        v,
        json!({"code": "known-undecoded", "severity": "warning", "region": "r", "offset": 4})
    );
}
