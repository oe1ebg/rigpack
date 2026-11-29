//! File-only attribute tables (schema 0.1.11, ADR 0033): a count, then per entry the slot, the byte length and the
//! text, at the end of a container format. One generic module driven by the spec's `attributes`: a pack holds no
//! offset, width or limit of its own. In the document a table is a section named by `doc_key`: a list of
//! `{slot, value}` in the order the file stores them. Errors name the attribute region and an offset on parse, the
//! attribute key and the slot (never the text) on import.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use rigpack_spec::container::int_type_width;
use rigpack_spec::{AttributeDef, Error, Result, Spec};

fn big_endian(ty: &str) -> bool {
    ty.ends_with("be")
}

fn read_uint(ty: &str, bytes: &[u8]) -> u64 {
    let n = bytes.len();
    let mut v = 0u64;
    for i in 0..n {
        let b = if big_endian(ty) {
            bytes[i]
        } else {
            bytes[n - 1 - i]
        };
        v = (v << 8) | u64::from(b);
    }
    v
}

fn write_uint(ty: &str, v: u64, out: &mut Vec<u8>) {
    let w = int_type_width(ty).map_or(1, |(w, _)| w);
    let le = v.to_le_bytes();
    let mut b: Vec<u8> = le[..w.min(8)].to_vec();
    if big_endian(ty) {
        b.reverse();
    }
    out.extend(b);
}

fn width(ty: &str) -> usize {
    int_type_width(ty).map_or(1, |(w, _)| w)
}

/// The number of slots of the table of `a`, when its region is counted.
pub fn slot_count(spec: &Spec, a: &AttributeDef) -> Option<usize> {
    let t = spec.table(&a.table)?;
    spec.regions
        .iter()
        .find(|r| r.record.as_deref() == Some(t.record.as_str()))
        .and_then(|r| r.count)
}

fn text_ok(a: &AttributeDef, bytes: &[u8]) -> Option<String> {
    let s = std::str::from_utf8(bytes).ok()?;
    (a.encoding != "ascii" || s.is_ascii()).then(|| s.to_owned())
}

/// Decode the table of `a` that starts at `start` of `bytes`. The result is the entries (`{slot, value}`, in file
/// order) and the offset of the first byte behind the table.
pub fn decode(
    spec: &Spec,
    a: &AttributeDef,
    bytes: &[u8],
    start: usize,
) -> Result<(Vec<Value>, usize)> {
    let fail = |at: usize, m: &str| Err(Error::parse(at, &a.region, format!("{}: {m}", a.key)));
    let (cw, sw, lw) = (
        width(&a.count_type),
        width(&a.slot_type),
        width(&a.length_type),
    );
    let Some(head) = bytes.get(start..start + cw) else {
        return fail(
            start.min(bytes.len()),
            "the file ends inside the entry count",
        );
    };
    let count = read_uint(&a.count_type, head) as usize;
    let slots = slot_count(spec, a);
    let mut at = start + cw;
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for _ in 0..count {
        let Some(h) = bytes.get(at..at + sw + lw) else {
            return fail(
                at.min(bytes.len()),
                "an entry runs past the end of the file",
            );
        };
        let slot = read_uint(&a.slot_type, &h[..sw]);
        let len = read_uint(&a.length_type, &h[sw..]) as usize;
        if slots.is_some_and(|n| slot as usize >= n) {
            return fail(at, "a slot is outside the table");
        }
        if !seen.insert(slot) {
            return fail(at, "a slot is listed twice");
        }
        if len > a.max_bytes {
            return fail(at + sw, "a value is longer than max_bytes");
        }
        let Some(text) = bytes.get(at + sw + lw..at + sw + lw + len) else {
            return fail(at, "an entry runs past the end of the file");
        };
        let Some(value) = text_ok(a, text) else {
            return fail(
                at + sw + lw,
                "a value is not valid in the declared encoding",
            );
        };
        out.push(json!({"slot": slot, "value": value}));
        at += sw + lw + len;
    }
    Ok((out, at))
}

/// The entries of the section `a.doc_key` of a document as (slot, value); a missing section is an empty table.
pub fn doc_entries<'a>(a: &AttributeDef, doc: &'a Value) -> Result<Vec<(i64, &'a str)>> {
    let bad = |m: &str| Err(Error::Document(format!("attribute {}: {m}", a.key)));
    let Some(list) = doc.get(&a.doc_key) else {
        return Ok(Vec::new());
    };
    let Some(list) = list.as_array() else {
        return bad("the section is not a list");
    };
    let mut out = Vec::new();
    for e in list {
        match (
            e.get("slot").and_then(Value::as_i64),
            e.get("value").and_then(Value::as_str),
        ) {
            (Some(s), Some(v)) => out.push((s, v)),
            _ => return bad("an entry is not {slot, value}"),
        }
    }
    Ok(out)
}

/// Encode the table of `a` from the document: the count, then the entries in document order. Refuses, naming the
/// attribute and the slot but never the text, a duplicate slot, a slot outside the table, a value longer than
/// `max_bytes` and a value that the encoding cannot hold.
pub fn encode(spec: &Spec, a: &AttributeDef, doc: &Value) -> Result<Vec<u8>> {
    let entries = doc_entries(a, doc)?;
    let slots = slot_count(spec, a);
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let bad = |slot: i64, m: &str| {
        Err(Error::Document(format!(
            "attribute {}: slot {slot}: {m}",
            a.key
        )))
    };
    let count_max = if width(&a.count_type) >= 8 {
        u64::MAX
    } else {
        (1u64 << (8 * width(&a.count_type))) - 1
    };
    if entries.len() as u64 > count_max {
        return Err(Error::Document(format!(
            "attribute {}: too many entries",
            a.key
        )));
    }
    write_uint(&a.count_type, entries.len() as u64, &mut out);
    for (slot, value) in entries {
        if slot < 0 || slots.is_some_and(|n| slot as usize >= n) {
            return bad(slot, "the slot is outside the table");
        }
        if !seen.insert(slot) {
            return bad(slot, "the slot is listed twice");
        }
        if value.len() > a.max_bytes {
            return bad(slot, "the value is longer than max_bytes");
        }
        if a.encoding == "ascii" && !value.is_ascii() {
            return bad(slot, "the value cannot be held in ascii");
        }
        write_uint(&a.slot_type, slot as u64, &mut out);
        write_uint(&a.length_type, value.len() as u64, &mut out);
        out.extend_from_slice(value.as_bytes());
    }
    Ok(out)
}

/// Set (`Some`), change or clear (`None`) the value of `slot` in the section of `a`. A new entry goes before the first
/// entry with a higher slot, else at the end.
pub fn set_value(a: &AttributeDef, doc: &mut Value, slot: i64, value: Option<&str>) {
    let Some(map) = doc.as_object_mut() else {
        return;
    };
    let list = map
        .entry(a.doc_key.clone())
        .or_insert_with(|| Value::Array(Vec::new()));
    let Some(list) = list.as_array_mut() else {
        return;
    };
    let at = list.iter().position(|e| e["slot"].as_i64() == Some(slot));
    match (at, value) {
        (Some(i), Some(v)) => list[i]["value"] = json!(v),
        (Some(i), None) => {
            list.remove(i);
        }
        (None, Some(v)) => {
            let pos = list
                .iter()
                .position(|e| e["slot"].as_i64().is_some_and(|s| s > slot))
                .unwrap_or(list.len());
            list.insert(pos, json!({"slot": slot, "value": v}));
        }
        (None, None) => {}
    }
}

/// The value of `slot` in the section of `a`.
pub fn get_value<'a>(a: &AttributeDef, doc: &'a Value, slot: i64) -> Option<&'a str> {
    doc.get(&a.doc_key)?
        .as_array()?
        .iter()
        .find(|e| e["slot"].as_i64() == Some(slot))
        .and_then(|e| e["value"].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rigpack_spec::Spec;
    use serde_json::json;

    fn a(encoding: &str, max: usize) -> AttributeDef {
        serde_json::from_value(json!({
            "key": "k.note", "format": "f", "region": "f.tail", "table": "t", "doc_key": "notes",
            "column": "note", "count_type": "u8", "slot_type": "u8", "length_type": "u8",
            "encoding": encoding, "max_bytes": max
        }))
        .unwrap()
    }

    fn no_spec() -> &'static Spec {
        crate::testkit::demo_spec()
    }

    fn doc(entries: Value) -> Value {
        json!({"notes": entries})
    }

    #[test]
    fn encode_then_decode_gives_the_entries_back_in_order() {
        let at = a("utf8", 40);
        let d = doc(json!([{"slot": 7, "value": "ab"}, {"slot": 2, "value": "é"}]));
        let bytes = encode(no_spec(), &at, &d).unwrap();
        assert_eq!(bytes, [2, 7, 2, b'a', b'b', 2, 2, 0xC3, 0xA9]);
        let (got, end) = decode(no_spec(), &at, &bytes, 0).unwrap();
        assert_eq!(Value::Array(got), d["notes"]);
        assert_eq!(end, bytes.len());
        // an empty table is one count byte
        assert_eq!(encode(no_spec(), &at, &doc(json!([]))).unwrap(), [0]);
    }

    #[test]
    fn the_size_follows_the_notes() {
        let at = a("ascii", 40);
        let base = encode(no_spec(), &at, &doc(json!([]))).unwrap().len();
        let one = encode(no_spec(), &at, &doc(json!([{"slot": 1, "value": "abcd"}]))).unwrap();
        assert_eq!(one.len(), base + 4 + 2);
        assert_eq!(one[0], 1);
        let longer = encode(
            no_spec(),
            &at,
            &doc(json!([{"slot": 1, "value": "abcdefg"}])),
        )
        .unwrap();
        assert_eq!(longer.len(), one.len() + 3);
    }

    #[test]
    fn import_refusals_name_the_attribute_and_slot_not_the_text() {
        let at = a("ascii", 4);
        for (entries, what) in [
            (
                json!([{"slot": 1, "value": "secret"}]),
                "longer than max_bytes",
            ),
            (
                json!([{"slot": 1, "value": "a"}, {"slot": 1, "value": "b"}]),
                "listed twice",
            ),
            (json!([{"slot": -1, "value": "a"}]), "outside the table"),
            (json!([{"slot": 3, "value": "é"}]), "cannot be held"),
        ] {
            let m = encode(no_spec(), &at, &doc(entries))
                .unwrap_err()
                .to_string();
            assert!(m.contains("k.note") && m.contains(what), "{m}");
            assert!(!m.contains("secret") && !m.contains('é'), "{m}");
        }
        assert!(m_slot(
            &encode(
                no_spec(),
                &at,
                &doc(json!([{"slot": 1, "value": "toolong"}]))
            )
            .unwrap_err()
        ));
    }

    fn m_slot(e: &Error) -> bool {
        e.to_string().contains("slot 1")
    }

    #[test]
    fn parse_refusals_name_the_region_and_an_offset() {
        let at = a("ascii", 40);
        let cases: [(&[u8], &str); 5] = [
            (&[1, 3, 9, b'a'], "runs past the end"),
            (&[1], "runs past the end"),
            (&[2, 3, 1, b'a', 3, 1, b'b'], "listed twice"),
            (&[1, 3, 1, 0xFF], "not valid"),
            (&[], "ends inside the entry count"),
        ];
        for (bytes, what) in cases {
            let e = decode(no_spec(), &at, bytes, 0).unwrap_err().to_string();
            assert!(e.contains("f.tail") && e.contains(what), "{e}");
        }
    }

    #[test]
    fn set_value_keeps_slots_ascending_and_clears() {
        let at = a("utf8", 9);
        let mut d = doc(json!([{"slot": 1, "value": "a"}, {"slot": 5, "value": "e"}]));
        set_value(&at, &mut d, 3, Some("c"));
        assert_eq!(d["notes"][1]["slot"], 3);
        set_value(&at, &mut d, 9, Some("z"));
        assert_eq!(d["notes"][3]["slot"], 9);
        set_value(&at, &mut d, 3, Some("C"));
        assert_eq!(get_value(&at, &d, 3), Some("C"));
        set_value(&at, &mut d, 3, None);
        assert_eq!(get_value(&at, &d, 3), None);
        assert_eq!(d["notes"].as_array().unwrap().len(), 3);
    }
}
