//! Unit tests of the Bluetooth-only variant: what is derived from toypacket and what differs.

use rigpack_codec::{Kit, Pack};
use rigpack_proto::{GatePack, Protocol};
use serde_json::Value;

use super::{TpBleGate, TOYPACKET_BLE};
use crate::{TpGate, TOYPACKET};

fn json(text: &str) -> Value {
    serde_json::from_str(text).expect("a protocol")
}

#[test]
fn the_protocol_is_toypackets_without_usb() {
    let mut expected = json(TpGate::PROTOCOL);
    assert!(expected.as_object_mut().unwrap().remove("usb").is_some());
    let variant = json(TpBleGate::PROTOCOL);
    assert!(variant.get("usb").is_none());
    assert_eq!(variant, expected);
    let p = Protocol::from_value(&variant).unwrap();
    assert!(p.usb().is_none() && p.transport.is_none());
    let original = Protocol::from_value(&json(TpGate::PROTOCOL)).unwrap();
    assert_eq!(p.ble(), original.ble());
    assert!(original.usb().is_some());
}

#[test]
fn the_pack_id_is_the_gates_and_the_format_names_are_its_own() {
    assert_eq!(TpBleGate::ID, "toypacketble");
    assert_eq!(TOYPACKET_BLE.id(), TpBleGate::ID);
    assert!(TOYPACKET_BLE.display_name().contains("synthetic"));
    let original: Vec<&str> = TOYPACKET.formats().iter().map(|f| f.key()).collect();
    let variant: Vec<&str> = TOYPACKET_BLE.formats().iter().map(|f| f.key()).collect();
    assert_eq!(variant.len(), original.len());
    for key in &variant {
        assert!(!original.contains(key), "{key}");
        assert!(TOYPACKET.spec().format(key).is_none(), "{key}");
        assert!(TOYPACKET_BLE.spec().format(key).is_some(), "{key}");
    }
}

#[test]
fn a_kit_with_both_validates_and_the_variant_matches_no_file() {
    static KIT: Kit = Kit::new(&[&TOYPACKET, &TOYPACKET_BLE]);
    KIT.validate().unwrap();
    for f in TOYPACKET_BLE.formats() {
        assert!(f.detect(crate::IMAGE_MAGIC).is_none(), "{}", f.key());
    }
}

#[test]
fn the_models_are_toypackets_and_the_pack_spec_has_no_port_rules() {
    let codes = |p: &dyn Pack| -> Vec<String> {
        let models = &p.spec().info.models;
        models.iter().map(|m| m.code.clone()).collect()
    };
    assert_eq!(codes(&TOYPACKET_BLE), codes(&TOYPACKET));
    let ports = serde_json::json!([{"name": "toy-modem1", "description": "A Toy Modem"}]);
    let packs = [
        rigpack_proto::LinkPack {
            id: TOYPACKET.id(),
            spec: TOYPACKET.spec(),
        },
        rigpack_proto::LinkPack {
            id: TOYPACKET_BLE.id(),
            spec: TOYPACKET_BLE.spec(),
        },
    ];
    let out = rigpack_proto::classify_ports(&packs, &ports).unwrap();
    assert_eq!(out[0]["packs"], serde_json::json!(["toypacket"]));
}

#[test]
fn the_spec_has_six_dictionaries_from_one_folder_related_to_toypackets_files() {
    let spec = TOYPACKET_BLE.spec();
    let mut names: Vec<&str> = spec.dictionary_names().collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "check.json",
            "enums.json",
            "fields.json",
            "protocol.json",
            "undecoded.json",
            "version.json"
        ]
    );
    let own = |name: &str| -> Value {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("spec")
            .join(name);
        json(&std::fs::read_to_string(path).unwrap())
    };
    for name in ["enums.json", "version.json"] {
        assert_eq!(spec.dictionary(name).unwrap(), &own(name), "{name}");
    }
    let mut expected = own("protocol.json");
    let map = expected.as_object_mut().unwrap();
    map.remove("usb");
    map.remove("ports");
    assert_eq!(spec.dictionary("protocol.json").unwrap(), &expected);
}
