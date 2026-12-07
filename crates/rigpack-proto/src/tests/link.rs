//! The port rules, the flow control and the two link functions (schema 0.3.5, ADR 0031 step 2).

use rigpack_spec::Error;
use serde_json::{json, Value};

use crate::link::{classify_loaded, parse_ports, settings_of};
use crate::testkit::demo_json;
use crate::{FlowControl, PortClass, ProtoError, Protocol};

fn rule(m: Value, class: &str) -> Value {
    json!({"match": m, "class": class, "reason": format!("{class} rule"),
           "evidence": "?", "source": ["capture"]})
}

fn with(rules: Vec<Value>, edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.5");
    if !rules.is_empty() {
        v["ports"] = Value::Array(rules);
    }
    edit(&mut v);
    Protocol::from_value(&v)
}

fn spec_names(e: ProtoError, who: &str) {
    assert!(
        matches!(&e, ProtoError::Spec { step, .. } if step == who),
        "{who}: {e}"
    );
}

#[test]
fn each_fault_of_a_port_rule_is_a_spec_error_naming_the_rule() {
    let ok = rule(json!({"usb_vendor": "f00d"}), "programming");
    let cases = [
        rule(json!({"usb_product": "beef"}), "candidate"),
        rule(json!({"name_pattern": "^tty"}), "candidate"),
        rule(json!({"description_contains": "   "}), "excluded"),
        rule(json!({"usb_vendor": "F00D"}), "excluded"),
    ];
    for bad in cases {
        let e = with(vec![ok.clone(), bad], |_| ()).unwrap_err();
        spec_names(e, "ports[1]");
    }
    assert!(with(vec![ok], |_| ()).is_ok());
}

#[test]
fn ports_and_flow_control_need_schema_0_3_5() {
    let r = rule(json!({"usb_vendor": "f00d"}), "programming");
    let old = |v: &mut Value| v["schema_version"] = json!("0.3.4");
    spec_names(with(vec![r.clone()], old).unwrap_err(), "ports");
    let flow = |v: &mut Value| v["transport"]["flow_control"] = json!("hardware");
    let e = with(vec![], |v| {
        flow(v);
        old(v)
    })
    .unwrap_err();
    spec_names(e, "transport");
    let p = with(vec![r], flow).unwrap();
    assert_eq!(p.flow_control, FlowControl::Hardware);
    assert_eq!(p.ports.len(), 1);
    assert_eq!(p.ports[0].class, PortClass::Programming);
    // a dictionary without the blocks loads under every schema version
    assert!(with(vec![], old).is_ok());
}

fn proto(rules: Vec<Value>) -> Protocol {
    with(rules, |_| ()).unwrap()
}

fn classify(kit: &[(&str, &Protocol)], ports: Value) -> Result<Value, Error> {
    let ports = parse_ports(&ports)?;
    let kit: Vec<(&str, Protocol)> = kit.iter().map(|(i, p)| (*i, (*p).clone())).collect();
    Ok(classify_loaded(&kit, &ports))
}

fn one(kit: &[(&str, &Protocol)], port: Value) -> Value {
    classify(kit, json!([port])).unwrap()[0].clone()
}

#[test]
fn every_match_key_works_alone_and_the_keys_combine_with_and() {
    let p = proto(vec![
        rule(
            json!({"usb_vendor": "f00d", "usb_product": "beef"}),
            "programming",
        ),
        rule(json!({"usb_vendor": "f00d"}), "candidate"),
        rule(json!({"name_pattern": "tty[0-9]+"}), "candidate"),
        rule(json!({"description_contains": "Toy Cable"}), "excluded"),
    ]);
    let k = [("a", &p)];
    let class = |port: Value| one(&k, port)["class"].as_str().unwrap().to_string();
    assert_eq!(
        class(json!({"name": "x", "usb_vendor": "F00D", "usb_product": "BEEF"})),
        "programming"
    );
    // first rule wins within a pack; the second rule matches the vendor alone
    assert_eq!(
        class(json!({"name": "x", "usb_vendor": "f00d", "usb_product": "0001"})),
        "candidate"
    );
    assert_eq!(
        class(json!({"name": "x", "usb_product": "beef"})),
        "unclassified"
    );
    assert_eq!(class(json!({"name": "tty12"})), "candidate");
    assert_eq!(class(json!({"name": "tty12x"})), "unclassified");
    assert_eq!(
        class(json!({"name": "q", "description": "my TOY cable here"})),
        "excluded"
    );
    assert_eq!(class(json!({"name": "q"})), "unclassified");
    let r = one(
        &k,
        json!({"name": "q", "usb_vendor": "f00d", "description": "toy cable"}),
    );
    assert_eq!(r["class"], "candidate");
}

#[test]
fn the_first_pack_decides_and_every_matching_pack_is_listed() {
    let a = proto(vec![rule(json!({"usb_vendor": "f00d"}), "programming")]);
    let b = proto(vec![rule(json!({"usb_vendor": "f00d"}), "excluded")]);
    let c = proto(vec![rule(json!({"usb_vendor": "0001"}), "candidate")]);
    let k = [("a", &a), ("b", &b), ("c", &c)];
    let r = one(&k, json!({"name": "p", "usb_vendor": "f00d"}));
    assert_eq!(r["class"], "programming");
    assert_eq!(r["reason"], "programming rule");
    assert_eq!(r["packs"], json!(["a", "b"]));
    let r = one(
        &[("b", &b), ("a", &a)],
        json!({"name": "p", "usb_vendor": "f00d"}),
    );
    assert_eq!(
        (r["class"].as_str(), r["offered"].as_bool()),
        (Some("excluded"), Some(false))
    );
    assert_eq!(r["packs"], json!(["b", "a"]));
}

#[test]
fn unclassified_and_offered_and_the_exact_keys_of_an_entry() {
    let p = proto(vec![
        rule(json!({"usb_vendor": "0001"}), "programming"),
        rule(json!({"usb_vendor": "0002"}), "candidate"),
        rule(json!({"usb_vendor": "0003"}), "excluded"),
    ]);
    let k = [("a", &p)];
    let ports = json!([
        {"name": "p1", "usb_vendor": "0001", "kind": "usb", "extra": 1},
        {"name": "p2", "usb_vendor": "0002"},
        {"name": "p3", "usb_vendor": "0003"},
        {"name": "p4"}
    ]);
    let out = classify(&k, ports).unwrap();
    let got: Vec<(&str, bool)> = out
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["class"].as_str().unwrap(),
                e["offered"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("programming", true),
            ("candidate", true),
            ("excluded", false),
            ("unclassified", false)
        ]
    );
    for (i, e) in out.as_array().unwrap().iter().enumerate() {
        let mut keys: Vec<&String> = e.as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["class", "name", "offered", "packs", "reason"]);
        assert_eq!(e["name"], format!("p{}", i + 1));
    }
    assert_eq!(out[3]["packs"], json!([]));
    assert_eq!(out[3]["reason"], crate::link::UNCLASSIFIED_REASON);
}

#[test]
fn malformed_input_is_a_request_error() {
    let p = proto(vec![]);
    let k = [("a", &p)];
    let bad = [
        json!({"name": "x"}),
        json!(["x"]),
        json!([{}]),
        json!([{"name": ""}]),
        json!([{"name": 5}]),
        json!([{"name": "x", "usb_vendor": "12"}]),
        json!([{"name": "x", "usb_vendor": "zzzz"}]),
        json!([{"name": "x", "usb_vendor": 4660}]),
        json!([{"name": "x", "usb_product": "12345"}]),
        json!([{"name": "x", "description": 3}]),
    ];
    for b in bad {
        assert!(
            matches!(classify(&k, b.clone()), Err(Error::Request(_))),
            "{b}"
        );
    }
    assert_eq!(classify(&k, json!([])).unwrap(), json!([]));
}

#[test]
fn link_settings_follow_the_dictionary() {
    let p = proto(vec![]);
    let s = settings_of("demo", &p).unwrap();
    let t = p.transport.as_ref().unwrap();
    assert_eq!(s["pack"], "demo");
    assert_eq!(s["default_baud"], t.rate);
    assert_eq!(s["allowed_bauds"], json!([t.rate]));
    assert_eq!(s["flow_control"], "none");
    assert_eq!(s["details"], json!({"inter_frame_ms": t.inter_frame_ms}));
    let mut keys: Vec<&String> = s.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        [
            "allowed_bauds",
            "data_bits",
            "default_baud",
            "details",
            "flow_control",
            "pack",
            "parity",
            "stop_bits"
        ]
    );
}

#[test]
fn a_pack_without_a_serial_transport_is_unsupported() {
    let mut p = proto(vec![]);
    p.transport = None;
    assert!(matches!(
        settings_of("x", &p),
        Err(Error::Unsupported("the pack has no serial transport"))
    ));
}

#[test]
fn the_unsupported_message_of_a_ble_pack_names_the_bluetooth_link() {
    let v: Value = serde_json::from_str(include_str!(
        "../../../../packs/toypacket/spec/protocol.json"
    ))
    .unwrap();
    let p = Protocol::from_value(&v).unwrap();
    assert!(p.transport.is_none() && p.ble().is_some());
    let message = settings_of("toypacket", &p).unwrap_err().to_string();
    assert!(message.contains("no serial transport"), "{message}");
    assert!(message.contains("Bluetooth link"), "{message}");
}

#[test]
fn the_toyclone_pack_through_the_public_functions() {
    use crate::{classify_ports, link_settings, LinkPack};
    let kit = [LinkPack {
        id: "toyclone",
        spec: rigpack_pack_toyclone::toyclone_spec(),
    }];
    let s = link_settings(&kit, "toyclone").unwrap();
    assert_eq!(s["default_baud"], 19200);
    assert_eq!(s["allowed_bauds"], json!([19200, 25000, 12500]));
    assert_eq!(s["parity"], "even");
    assert_eq!(s["flow_control"], "none");
    assert!(matches!(
        link_settings(&kit, "nope"),
        Err(Error::Request(_))
    ));
    let out = classify_ports(
        &kit,
        &json!([{"name": "a", "usb_vendor": "F00D", "usb_product": "beef"}]),
    )
    .unwrap();
    assert_eq!(out[0]["class"], "programming");
    assert_eq!(out[0]["packs"], json!(["toyclone"]));
    assert!(classify_ports(&kit, &json!("x")).is_err());
}
