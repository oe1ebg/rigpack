//! The generated values (schema 0.3.14, capability P33): the loader refusals, the encodings, the overlay and the counts.

use serde_json::{json, Value};

use crate::generated::{fixed_host_bytes, Encoding, Generated, GeneratedKind, GeneratedValues};
use crate::readback::Span;
use crate::testkit::demo_json;
use crate::{ProtoError, Protocol, Snapshot};

fn mark(mut v: Value) -> Value {
    v["evidence"] = json!("?");
    v["source"] = json!(["capture"]);
    v["doc"] = json!("Made up.");
    v
}

fn value(key: &str, offset: usize, size: usize, kind: &str, encoding: &str) -> Value {
    mark(json!({
        "key": key, "models": ["M1"], "offset": offset, "size": size, "kind": kind,
        "encoding": encoding, "entries": ["w_block"], "pad": 32
    }))
}

fn base() -> Value {
    json!([
        value("rnd", 40, 4, "random", "raw"),
        value("clk", 44, 4, "clock", "u32_le"),
        value("host", 50, 10, "host_name", "text"),
        value("mac", 60, 6, "adapter_address", "raw"),
        value("when", 70, 6, "local_time", "bcd_datetime"),
    ])
}

fn with(edit: impl FnOnce(&mut Value)) -> Result<Protocol, ProtoError> {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.14");
    v["generated"] = base();
    edit(&mut v["generated"]);
    Protocol::from_value(&v)
}

fn refused(edit: impl FnOnce(&mut Value), words: &[&str]) {
    let e = with(edit).unwrap_err().to_string();
    for w in words {
        assert!(e.contains(w), "{e} lacks {w}");
    }
}

#[test]
fn a_protocol_without_the_section_declares_nothing() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.14");
    let p = Protocol::from_value(&v).unwrap();
    assert!(p.generated().is_empty());
    assert!(p.generated().for_model("M1").is_empty());
}

#[test]
fn the_loader_yields_the_declarations_of_a_model_in_order() {
    let p = with(|_| {}).unwrap();
    let one = p.generated().for_model("M1");
    let keys: Vec<&str> = one.items().iter().map(|g| g.key.as_str()).collect();
    assert_eq!(keys, ["rnd", "clk", "host", "mac", "when"]);
    assert!(one.needs_host_values());
    assert!(p.generated().for_model("other").is_empty());
    assert_eq!(p.generated().models(), ["M1"]);
}

#[test]
fn the_loader_refuses_each_malformed_declaration_naming_the_key() {
    refused(|g| g[1]["key"] = json!("rnd"), &["rnd", "listed twice"]);
    refused(|g| g[0]["models"] = json!([]), &["no model"]);
    refused(|g| g[0]["size"] = json!(0), &["size 0"]);
    refused(
        |g| g[0]["encoding"] = json!("text"),
        &["rnd", "not allowed for the kind"],
    );
    refused(|g| g[1]["size"] = json!(8), &["clk", "needs size 4"]);
    refused(|g| g[4]["size"] = json!(7), &["when", "needs size 6"]);
    refused(
        |g| g[0]["entries"] = json!(["nope"]),
        &["rnd", "not a write_set entry"],
    );
    refused(
        |g| g[0]["entries"] = json!(["r_ident"]),
        &["rnd", "only a read_allowlist entry"],
    );
    refused(|g| g[0]["entries"] = json!([]), &["rnd", "no entry"]);
    refused(
        |g| g[1]["offset"] = json!(42),
        &["overlaps generated value"],
    );
}

#[test]
fn a_position_may_not_overlap_a_mask_or_a_rewritten_range() {
    let mut v = demo_json();
    v["schema_version"] = json!("0.3.14");
    v["generated"] = base();
    v["readback"] =
        json!({"masks": [mark(json!({"key": "m1", "models": ["M1"], "offset": 43, "mask": [1]}))]});
    let e = Protocol::from_value(&v).unwrap_err().to_string();
    assert!(e.contains("rnd") && e.contains("mask"), "{e}");
    v["readback"] = json!({"rewritten": [mark(json!({"key": "r9", "models": ["M1"], "offset": 62, "size": 4}))]});
    let e = Protocol::from_value(&v).unwrap_err().to_string();
    assert!(e.contains("mac") && e.contains("rewritten range"), "{e}");
    // another model's mask does not matter
    v["readback"] =
        json!({"masks": [mark(json!({"key": "m1", "models": ["M2"], "offset": 43, "mask": [1]}))]});
    assert!(Protocol::from_value(&v).is_ok());
}

fn decls() -> GeneratedValues {
    with(|_| {}).unwrap().generated().for_model("M1")
}

#[test]
fn every_kind_encodes_from_the_snapshot() {
    let snap = Snapshot::fixed();
    let d = decls();
    let bytes: Vec<Vec<u8>> = d.items().iter().map(|g| g.encode(&snap).unwrap()).collect();
    assert_eq!(bytes[0].len(), 4);
    assert_eq!(bytes[1], 1_700_000_000u32.to_le_bytes());
    assert_eq!(bytes[2], b"fixed-host".to_vec());
    assert_eq!(bytes[3], [0x02, 0x00, 0x5e, 0x00, 0x00, 0x01]);
    assert_eq!(bytes[4], [0x23, 0x11, 0x14, 0x22, 0x13, 0x20]);
}

#[test]
fn a_host_name_is_padded_and_never_truncated() {
    let d = decls();
    let host = &d.items()[2];
    let short = Snapshot::fixed().with_host(Some(b"ab".to_vec()), Some(vec![0; 6]));
    assert_eq!(host.encode(&short).unwrap(), b"ab        ");
    let long = Snapshot::fixed().with_host(Some(b"12345678901".to_vec()), Some(vec![0; 6]));
    let e = host.encode(&long).unwrap_err();
    assert_eq!(e.key, "host");
    assert!(e.message.contains("11 bytes, the size is 10"), "{e}");
    let odd = Snapshot::fixed().with_host(Some(vec![b'a', 0x07]), Some(vec![0; 6]));
    assert!(host.encode(&odd).unwrap_err().message.contains("outside"));
    let padded = Snapshot::fixed().with_host(Some(b"a b".to_vec()), Some(vec![0; 6]));
    assert!(
        host.encode(&padded).is_err(),
        "the pad byte cannot be part of a name"
    );
}

#[test]
fn a_missing_or_unfit_host_value_is_a_source_error_and_the_message_has_no_value() {
    let d = decls();
    let none = Snapshot::fixed().with_host(None, None);
    assert_eq!(d.check(&none).unwrap_err().key, "host");
    let no_mac = Snapshot::fixed().with_host(Some(b"abc".to_vec()), None);
    assert_eq!(d.check(&no_mac).unwrap_err().key, "mac");
    let short_mac = Snapshot::fixed().with_host(Some(b"abc".to_vec()), Some(vec![1, 2, 3]));
    let e = d.check(&short_mac).unwrap_err();
    assert_eq!(e.key, "mac");
    assert!(e.message.contains("3 bytes, the size is 6"));
    assert!(d.check(&Snapshot::fixed()).is_ok());
    assert!(d.overlay(&[0; 100], &none).is_err());
}

#[test]
fn the_same_sources_give_the_same_image_and_a_new_random_changes_only_its_position() {
    let d = decls();
    let image = vec![0xAAu8; 100];
    let a = d.overlay(&image, &Snapshot::fixed()).unwrap();
    let b = d.overlay(&image, &Snapshot::fixed()).unwrap();
    assert_eq!(a, b);
    let mut other = Snapshot::fixed();
    other.random ^= 1;
    let c = d.overlay(&image, &other).unwrap();
    let differing: Vec<usize> = (0..100).filter(|&i| a[i] != c[i]).collect();
    assert!(!differing.is_empty() && differing.iter().all(|i| (40..44).contains(i)));
    // outside every position the image is untouched
    assert!(a[..40].iter().chain(&a[76..]).all(|b| *b == 0xAA));
}

#[test]
fn an_image_that_does_not_hold_a_position_is_refused() {
    let e = decls().overlay(&[0; 50], &Snapshot::fixed()).unwrap_err();
    assert!(e.message.contains("outside the image"), "{e}");
}

#[test]
fn the_counts_are_the_bytes_that_differ_from_the_image_before_the_overlay() {
    let d = decls();
    let before = vec![0u8; 100];
    let after = d.overlay(&before, &Snapshot::fixed()).unwrap();
    let list = d.entries(&before, &after);
    assert_eq!(list.len(), 5);
    assert_eq!(list[1].key, "clk");
    assert_eq!(list[1].kind, GeneratedKind::Clock);
    assert_eq!((list[1].offset, list[1].size), (44, 4));
    // the fixed clock 0x6553f100 holds a zero byte: three bytes differ from an image of zeros
    assert_eq!(list[1].count, 3);
    // an image that already holds the generated bytes counts 0 for each entry, and the entry is still listed
    let again = d.entries(&after, &after);
    assert!(again.iter().all(|e| e.count == 0) && again.len() == 5);
}

#[test]
fn host_values_are_the_host_kinds_only() {
    let d = decls();
    let hosts = d.host_values(&Snapshot::fixed()).unwrap();
    let kinds: Vec<GeneratedKind> = hosts.iter().map(|h| h.kind).collect();
    assert_eq!(
        kinds,
        [
            GeneratedKind::HostName,
            GeneratedKind::AdapterAddress,
            GeneratedKind::LocalTime
        ]
    );
    assert!(GeneratedKind::HostName.is_host() && !GeneratedKind::Clock.is_host());
    assert!(!GeneratedKind::Random.is_host());
}

#[test]
fn the_volatile_predicate_finds_an_overlapping_position() {
    let d = decls();
    assert_eq!(
        d.overlapping(|i| i == 62).map(|g| g.key.as_str()),
        Some("mac")
    );
    assert!(d.overlapping(|i| i == 5).is_none());
}

#[test]
fn the_fixed_host_bytes_follow_the_fixed_sources() {
    assert_eq!(
        fixed_host_bytes(GeneratedKind::HostName, 12).unwrap(),
        b"fixed-host  "
    );
    assert_eq!(
        fixed_host_bytes(GeneratedKind::AdapterAddress, 6)
            .unwrap()
            .len(),
        6
    );
    assert!(fixed_host_bytes(GeneratedKind::AdapterAddress, 5).is_none());
    assert_eq!(
        fixed_host_bytes(GeneratedKind::LocalTime, 6).unwrap()[0],
        0x23
    );
    assert!(fixed_host_bytes(GeneratedKind::Random, 4).is_none());
    assert_eq!(GeneratedKind::LocalTime.name(), "local_time");
    assert_eq!(Encoding::U64Be.name(), "u64_be");
}

#[test]
fn eight_byte_clocks_and_a_clock_beyond_four_bytes() {
    let g = |encoding| Generated {
        key: "c".into(),
        kind: GeneratedKind::Clock,
        encoding,
        pad: 0,
        span: Span { offset: 0, size: 8 },
        entries: vec![],
    };
    let snap = Snapshot::fixed();
    assert_eq!(
        g(Encoding::U64Le).encode(&snap).unwrap(),
        1_700_000_000u64.to_le_bytes()
    );
    assert_eq!(
        g(Encoding::U64Be).encode(&snap).unwrap(),
        1_700_000_000u64.to_be_bytes()
    );
    let mut far = snap;
    far.clock_secs = u64::from(u32::MAX) + 1;
    let four = Generated {
        encoding: Encoding::U32Be,
        ..g(Encoding::U32Be)
    };
    assert!(four.encode(&far).is_err());
    assert_eq!(
        four.encode(&Snapshot::fixed()).unwrap(),
        1_700_000_000u32.to_be_bytes()
    );
}
