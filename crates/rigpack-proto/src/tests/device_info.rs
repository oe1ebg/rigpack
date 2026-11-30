//! The device-info list (schema 0.3.21, capability P47): the loader checks and the decoding.

use serde_json::{json, Value};

use super::diagnostic_read::{base, refusal};
use crate::device_info::{
    decode_entry, DeviceEntry, EntryType, InfoValue, TextEncoding, UintOrder,
};
use crate::{ProtoError, Protocol};

fn entry(name: &str, kind: Value, id: u32, sub: u32, offset: u32, length: u32) -> Value {
    let mut e = json!({
        "name": name, "id": id, "sub": sub, "offset": offset, "length": length,
        "evidence": "?", "doc": "Made up."
    });
    for (k, v) in kind.as_object().unwrap() {
        e[k] = v.clone();
    }
    e
}

fn info(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    base(|v| {
        v["schema_version"] = Value::from("0.3.21");
        v["device_info"] = json!({
            "answer_offset": 3,
            "entries": [
                entry("dev.name", json!({"type": "text", "encoding": "ascii"}), 1, 0, 0, 6),
                entry("dev.owner", json!({"type": "text", "encoding": "utf16le", "private": true}), 1, 1, 0, 6),
                entry("dev.count", json!({"type": "uint", "size": 2, "order": "big"}), 2, 5, 0, 2),
                entry("dev.raw", json!({"type": "bytes"}), 2, 5, 2, 2)
            ],
            "evidence": "?", "source": ["capture"]
        });
        edit(&mut v["device_info"]);
    })
}

fn refused(edit: impl FnOnce(&mut Value)) -> String {
    let m = refusal(info(edit));
    assert!(m.starts_with("device_info:"), "{m}");
    m
}

#[test]
fn a_valid_declaration_loads_and_is_exposed() {
    let p = info(|_| {}).unwrap();
    let d = p.device_info().unwrap();
    assert_eq!(d.answer_offset, 3);
    assert_eq!(d.entries.len(), 4);
    assert_eq!(d.records(), vec![(1, 0), (1, 1), (2, 5)]);
    assert!(d.holds_private(1, 1) && !d.holds_private(1, 0));
    assert_eq!(d.private_spans(1, 1), vec![("dev.owner".to_string(), 3, 6)]);
    assert!(base(|_| {}).unwrap().device_info().is_none());
}

#[test]
fn the_loader_refuses_a_wrong_declaration_naming_the_entry() {
    let m = refused(|d| d["entries"] = json!([]));
    assert!(m.contains("empty"), "{m}");
    let m = refused(|d| d["entries"][1]["name"] = Value::from("dev.name"));
    assert!(m.contains("dev.name") && m.contains("twice"), "{m}");
    let m = refused(|d| d["entries"][0]["sub"] = Value::from(9));
    assert!(m.contains("dev.name") && m.contains("not declared"), "{m}");
    let m = refused(|d| d["entries"][0]["id"] = Value::from(7));
    assert!(m.contains("not declared"), "{m}");
    let m = refused(|d| d["entries"][0]["length"] = Value::from(9));
    assert!(m.contains("dev.name") && m.contains("max_length"), "{m}");
    let m = refused(|d| d["entries"][2]["length"] = Value::from(3));
    assert!(m.contains("dev.count") && m.contains("not its size"), "{m}");
    let m = refused(|d| d["entries"][1]["length"] = Value::from(5));
    assert!(m.contains("dev.owner") && m.contains("even"), "{m}");
    let m = refused(|d| {
        d["entries"][0].as_object_mut().unwrap().remove("encoding");
    });
    assert!(m.contains("dev.name") && m.contains("encoding"), "{m}");
}

#[test]
fn the_loader_refuses_an_old_schema_version_and_a_missing_record_read() {
    let m = refusal(base(|v| {
        v["device_info"] = json!({
            "answer_offset": 0, "evidence": "?", "source": ["capture"],
            "entries": [entry("a.b", json!({"type": "bytes"}), 1, 0, 0, 1)]
        });
    }));
    assert!(m.starts_with("device_info:") && m.contains("0.3.21"), "{m}");
    let m = refusal(base(|v| {
        v["schema_version"] = Value::from("0.3.21");
        v.as_object_mut().unwrap().remove("record_read");
        v["device_info"] = json!({
            "answer_offset": 0, "evidence": "?", "source": ["capture"],
            "entries": [entry("a.b", json!({"type": "bytes"}), 1, 0, 0, 1)]
        });
    }));
    assert!(
        m.starts_with("device_info:") && m.contains("record_read"),
        "{m}"
    );
}

fn e(kind: EntryType, offset: usize, length: usize) -> DeviceEntry {
    DeviceEntry {
        name: "x.y".into(),
        kind,
        id: 1,
        sub: 0,
        offset,
        length,
        private: false,
    }
}

#[test]
fn text_ends_at_the_first_zero_and_an_all_zero_field_is_empty() {
    let a = e(EntryType::Text(TextEncoding::Ascii), 1, 6);
    assert_eq!(
        decode_entry(&a, b"\xffab\0cd\0\0").unwrap(),
        InfoValue::Text("ab".into())
    );
    assert_eq!(
        decode_entry(&a, b"\xffabcdef").unwrap(),
        InfoValue::Text("abcdef".into())
    );
    assert_eq!(
        decode_entry(&a, b"\xff\0\0\0\0\0\0").unwrap(),
        InfoValue::Text(String::new())
    );
    let u = e(EntryType::Text(TextEncoding::Utf16le), 0, 8);
    assert_eq!(
        decode_entry(&u, &[b'h', 0, 0xe9, 0, 0, 0, b'z', 0]).unwrap(),
        InfoValue::Text("h\u{e9}".into())
    );
    assert_eq!(
        decode_entry(&u, &[0; 8]).unwrap(),
        InfoValue::Text(String::new())
    );
}

#[test]
fn text_that_is_not_valid_is_refused_naming_the_entry() {
    let a = e(EntryType::Text(TextEncoding::Ascii), 0, 2);
    let m = decode_entry(&a, &[b'a', 0xc3]).unwrap_err().to_string();
    assert!(m.contains("x.y") && m.contains("ASCII"), "{m}");
    let u = e(EntryType::Text(TextEncoding::Utf16le), 0, 2);
    let m = decode_entry(&u, &[0x00, 0xd8]).unwrap_err().to_string();
    assert!(m.contains("x.y") && m.contains("UTF-16"), "{m}");
}

#[test]
fn uints_of_every_size_and_order_and_bytes_decode() {
    let rec = [0x01, 0x02, 0x03, 0x04];
    for (size, big, little) in [
        (1, 0x01, 0x01),
        (2, 0x0102, 0x0201),
        (3, 0x010203, 0x030201),
        (4, 0x01020304, 0x04030201),
    ] {
        let k = |order| EntryType::Uint { size, order };
        assert_eq!(
            decode_entry(&e(k(UintOrder::Big), 0, size), &rec).unwrap(),
            InfoValue::Uint(big)
        );
        assert_eq!(
            decode_entry(&e(k(UintOrder::Little), 0, size), &rec).unwrap(),
            InfoValue::Uint(little)
        );
    }
    assert_eq!(
        decode_entry(&e(EntryType::Bytes, 1, 3), &[0, 0xab, 0x00, 0x0f]).unwrap(),
        InfoValue::Bytes("ab000f".into())
    );
}

#[test]
fn a_short_record_is_refused_naming_the_entry() {
    let m = decode_entry(&e(EntryType::Bytes, 2, 4), &[0; 5])
        .unwrap_err()
        .to_string();
    assert!(m.contains("x.y") && m.contains("needs 6"), "{m}");
}
