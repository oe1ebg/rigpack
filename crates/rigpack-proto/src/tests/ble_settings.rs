//! The `ble` object (schema 0.3.28, ADR 0037).

use serde_json::{json, Value};

use crate::testkit::demo_json;
use crate::{BleReplyKind, BleWriteKind, Protocol};

const SERVICE: &str = "0000aa00-0000-1000-8000-00805f9b34fb";

fn ble() -> Value {
    json!({
        "service": SERVICE,
        "write_characteristic": "0000aa01-0000-1000-8000-00805f9b34fb",
        "reply_characteristic": "0000aa02-0000-1000-8000-00805f9b34fb",
        "write_kind": "without_response",
        "reply_kind": "notify",
        "min_mtu": 23
    })
}

fn load(edit: impl FnOnce(&mut Value)) -> Result<Protocol, String> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["ble"] = ble();
    edit(&mut v);
    Protocol::from_value(&v).map_err(|e| e.to_string())
}

#[test]
fn the_ble_settings_read_back_with_the_declared_values() {
    let p = load(|_| {}).unwrap();
    let b = p.ble().unwrap();
    assert_eq!(b.service, SERVICE);
    assert!(b
        .write_characteristic
        .ends_with("aa01-0000-1000-8000-00805f9b34fb"));
    assert!(b
        .reply_characteristic
        .ends_with("aa02-0000-1000-8000-00805f9b34fb"));
    assert_eq!(b.write_kind, BleWriteKind::WithoutResponse);
    assert_eq!(b.reply_kind, BleReplyKind::Notify);
    assert_eq!(b.min_mtu, 23);
    let p = load(|v| {
        v["ble"]["write_kind"] = json!("with_response");
        v["ble"]["reply_kind"] = json!("indicate");
        v["ble"]["min_mtu"] = json!(517);
    })
    .unwrap();
    let b = p.ble().unwrap();
    assert_eq!(
        (b.write_kind, b.reply_kind, b.min_mtu),
        (BleWriteKind::WithResponse, BleReplyKind::Indicate, 517)
    );
}

#[test]
fn a_protocol_with_only_ble_loads() {
    let p = load(|v| {
        let o = v.as_object_mut().unwrap();
        o.remove("transport");
        o.remove("usb");
    });
    assert!(p.is_ok(), "{p:?}");
}

#[test]
fn a_bad_ble_object_is_refused() {
    for edit in [
        (|v: &mut Value| v["ble"]["min_mtu"] = json!(22)) as fn(&mut Value),
        |v| v["ble"]["min_mtu"] = json!(518),
        |v| v["ble"]["write_kind"] = json!("maybe"),
        |v| v["ble"]["reply_kind"] = json!("shout"),
        |v| v["ble"]["service"] = json!("not-a-uuid"),
        |v| {
            v["ble"].as_object_mut().unwrap().remove("service");
        },
    ] {
        assert!(load(edit).is_err());
    }
    let e = load(|v| {
        v["ble"]["reply_characteristic"] = json!("0000AA01-0000-1000-8000-00805F9B34FB");
    })
    .unwrap_err();
    assert!(e.contains("differ"), "{e}");
}

#[test]
fn ble_needs_schema_0_3_28() {
    for old in ["0.3.0", "0.3.27"] {
        let e = load(|v| v["schema_version"] = json!(old)).unwrap_err();
        assert!(
            e.contains("the section ble needs a schema_version of 0.3.28 or above"),
            "{e}"
        );
    }
    assert!(load(|v| v["schema_version"] = json!("0.3.28")).is_ok());
}

#[test]
fn a_section_that_needs_0_3_n_accepts_0_3_28() {
    // padding needs 0.3.6, read_growth too; a 0.3.28 dictionary keeps both.
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.28");
    v["framings"][1]["padding"] = json!({"idle_ms": 10, "max_padding": 3});
    v["block_plan"]["read_growth"] = json!({"size_offset": 1, "size_width": 1, "byte_order": "be",
        "min_size": 4, "max_size": 10, "block_size": 4});
    assert!(Protocol::from_value(&v).is_ok());
    v["schema_version"] = json!("0.3.5");
    let e = Protocol::from_value(&v).unwrap_err().to_string();
    assert!(e.contains("0.3.6"), "{e}");
}
