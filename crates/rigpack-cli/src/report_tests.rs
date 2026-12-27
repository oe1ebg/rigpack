//! Unit tests of the pure parts of `report`: the capture lines, the exchange log, the unexplained frames, the failure
//! and the unseen values. No radio and no fixture file is used.

use rigpack_codec::dump::View;
use rigpack_codec::{Codec, Detected, FieldTypes, Finding, Severity};
use rigpack_io::DriverError;
use rigpack_spec::Spec;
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

#[test]
fn a_finding_has_no_message() {
    let f = finding("known-undecoded", 4, "r");
    let v = finding_json(&f);
    assert_eq!(
        v,
        json!({"code": "known-undecoded", "severity": "warning", "region": "r", "offset": 4})
    );
}

// --- a secret under an unknown range, in every place the dictionary can put one -----------------------------------

macro_rules! demo {
    ($file:literal) => {
        include_str!(concat!("../../rigpack-codec/testdata/demo/", $file))
    };
}

/// The demo dictionary with `change` made to its fields file and one more unknown range of `size` bytes at `offset` in
/// `region`.
fn demo_with(change: impl FnOnce(&mut Value), region: &str, offset: usize, size: usize) -> Spec {
    let mut fields: Value = serde_json::from_str(demo!("fields.json")).unwrap();
    change(&mut fields);
    let mut undecoded: Value = serde_json::from_str(demo!("undecoded.json")).unwrap();
    let mut range = undecoded["ranges"][0].clone();
    range["key"] = json!("demo_image.probe");
    range["regions"] = json!([region]);
    range["offset"] = json!(offset);
    range["size"] = json!(size);
    undecoded["ranges"].as_array_mut().unwrap().push(range);
    let leak = |v: Value| -> &'static str { Box::leak(v.to_string().into_boxed_str()) };
    let files = Box::leak(Box::new([
        ("fields.json", leak(fields)),
        ("undecoded.json", leak(undecoded)),
        ("enums.json", demo!("enums.json")),
        ("check.json", demo!("check.json")),
        ("normalisation.json", demo!("normalisation.json")),
        ("version.json", demo!("version.json")),
    ]));
    Spec::new(files).unwrap()
}

/// Set `member` of the entry `key` of `list` of the fields file.
fn set(fields: &mut Value, list: &str, key: &str, member: &str, value: Value) {
    let all = fields[list].as_array_mut().unwrap();
    all.iter_mut().find(|e| e["key"] == key).unwrap()[member] = value;
}

fn secret_field(fields: &mut Value, key: &str) {
    set(fields, "fields", key, "secret", json!(true));
}

const PROBE: &str = "demo_image.probe";

fn image() -> Vec<u8> {
    (1..=80).collect()
}

fn view(format: &str, bytes: Vec<u8>, base: usize) -> View<'static> {
    View {
        format: format.into(),
        layout: "image".into(),
        bytes: bytes.into(),
        base,
        replaces: None,
        note: None,
        derived: false,
        regions: None,
    }
}

fn unseen(spec: &Spec, views: Option<Vec<View>>) -> Vec<Value> {
    let d = Detected::new("demo_image", "image", "Demo", 80);
    unseen_values(Codec::new(spec, FieldTypes::NONE), &d, &image(), views)
}

/// The entry of the probe range in the report of the demo image.
fn probe(spec: &Spec) -> Value {
    let u = spec.undecoded.iter().find(|u| u.key == PROBE).unwrap();
    let list = unseen(spec, Some(vec![view("demo_image", image(), 0)]));
    let mut found = list.into_iter().filter(|e| e["key"] == PROBE);
    let e = found.next().unwrap();
    assert_eq!(
        (&e["offset"], &e["region"]),
        (&json!(u.offset), &json!(u.regions[0]))
    );
    e
}

#[test]
fn an_unknown_range_over_a_secret_is_withheld_wherever_the_dictionary_puts_the_secret() {
    let settings = "demo_image.settings";
    let copy = "demo_image.header_copy";
    let spec = |key: &str, region: &str, at: usize, size: usize| {
        demo_with(|f| secret_field(f, key), region, at, size)
    };
    let cases = [
        (
            "a secret region",
            demo_with(|_| (), "demo_image.vault", 70, 2),
        ),
        ("a field", spec("demo.settings.pin", settings, 17, 1)),
        // `limits` is a list of two pairs at 20: the second pair has its `b` at 26
        ("a list element", spec("demo.pair.b", settings, 26, 1)),
        (
            "a field with elements",
            spec("demo.settings.limits", settings, 27, 1),
        ),
        (
            "a record of a table",
            spec("demo.channel.tone", "demo_image.channels", 57, 1),
        ),
        (
            "a union case",
            spec("demo.msg_num.value", "demo_image.slot", 63, 1),
        ),
        ("a copy of a region", spec("demo.header.count", copy, 79, 1)),
        ("the original of a secret copy", {
            let mark = |f: &mut Value| set(f, "regions", copy, "secret", json!(true));
            demo_with(mark, "demo_image.header", 1, 1)
        }),
        ("a copy in another byte order", {
            let swap = |f: &mut Value| {
                secret_field(f, "demo.header.count");
                let t = json!({"kind": "byte_order", "width": 4});
                set(f, "regions", copy, "copy_transform", t);
            };
            demo_with(swap, copy, 76, 1)
        }),
        ("a record of a variable size", {
            let vary = |f: &mut Value| {
                secret_field(f, "demo.msg_text.len");
                set(f, "records", "demo.msg_text", "variable", json!(true));
            };
            demo_with(vary, "demo_image.slot", 67, 1)
        }),
    ];
    for (what, spec) in &cases {
        let e = probe(spec);
        assert_eq!(e["withheld"], json!(true), "{what}: {e}");
        assert!(e.get("content").is_none(), "{what}: {e}");
    }
    // beside the secret the content stays
    for (key, region, at) in [
        ("demo.pair.b", settings, 24),
        ("demo.header.count", copy, 78),
        ("demo.settings.pin", settings, 18),
    ] {
        let e = probe(&spec(key, region, at, 1));
        assert_eq!(e["content"], json!(format!("{:02x}", at + 1)), "{key}: {e}");
    }
}

#[test]
fn a_range_that_is_seen_or_zero_is_not_listed_and_a_file_that_does_not_parse_withholds_all() {
    let spec = demo_with(|_| (), "demo_image.settings", 18, 1);
    let keys = |list: Vec<Value>| -> Vec<Value> { list.iter().map(|e| e["key"].clone()).collect() };
    let mut zero = image();
    zero[18] = 0;
    let list = unseen(&spec, Some(vec![view("demo_image", zero, 0)]));
    assert_eq!(keys(list), ["demo_image.vault_seen"]);
    let list = unseen(&spec, None);
    assert_eq!(list.len(), 2);
    assert!(list
        .iter()
        .all(|e| e["withheld"] == json!(true) && e.get("content").is_none()));
}

/// A container `demo_box`: 4 bytes of its own, then an image (`demo_box.body`, 80 bytes), and 4 unknown bytes that lie
/// at `at`.
fn boxed(at: usize) -> Spec {
    let add = |f: &mut Value| {
        let mut format = f["formats"][0].clone();
        format["key"] = json!("demo_box");
        format["layouts"] = json!([{"name": "image", "size": 84, "models": ["D1"]}]);
        f["formats"].as_array_mut().unwrap().push(format);
        for (key, offset, size) in [("demo_box.head", 0, 4), ("demo_box.body", 4, 80)] {
            let r = json!({"key": key, "format": "demo_box", "layouts": ["image"], "offset": offset,
                "size": size, "kind": "unknown", "name": key, "evidence": "E", "source": ["capture"]});
            f["regions"].as_array_mut().unwrap().push(r);
        }
    };
    let spec = demo_with(add, "demo_box.body", at, 4);
    let mut spec = spec;
    let u = spec.undecoded.iter_mut().find(|u| u.key == PROBE).unwrap();
    u.format = "demo_box".into();
    spec
}

#[test]
fn a_secret_of_an_image_inside_a_container_is_withheld_in_both() {
    let file: Vec<u8> = (1..=84).collect();
    let views = |derived: bool| {
        let mut inner = view("demo_image", image(), if derived { 0 } else { 4 });
        inner.replaces = Some("demo_box.body".into());
        inner.derived = derived;
        Some(vec![view("demo_box", file.clone(), 0), inner])
    };
    let row = |e: &Value| {
        (
            e["key"].clone(),
            e["offset"].clone(),
            e["withheld"] == json!(true),
        )
    };
    let rows =
        |spec: &Spec, derived| -> Vec<_> { unseen(spec, views(derived)).iter().map(row).collect() };
    let vault = |at: usize| (json!("demo_image.vault_seen"), json!(at), true);
    // the vault of the image is at 68, so at 72 of the file; the pin is at 16 of the image, so at 20
    for (at, held) in [(72, true), (20, true), (4, false)] {
        assert_eq!(
            rows(&boxed(at), false),
            [(json!(PROBE), json!(at), held), vault(72)]
        );
    }
    // the bytes of a compressed body do not tell where the secret is: all of it is withheld
    assert_eq!(
        rows(&boxed(4), true),
        [(json!(PROBE), json!(4), true), vault(68)]
    );
    assert_eq!(rows(&boxed(0), true)[1], vault(68));
}
