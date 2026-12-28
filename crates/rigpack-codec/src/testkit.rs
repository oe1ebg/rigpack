//! A small synthetic pack for tests: the made-up radio "Demo" with one format `demo_image` in two layouts. Its
//! facts (sizes, offsets, a "DEMO" magic) are invented for the tests of the kit and of packs; they describe no real
//! radio. The dictionaries are in `testdata/demo/`.
//!
//! The image (layout `image`, 80 bytes; layout `v2`, 88 bytes with 20-byte channel records):
//!
//! | region | offset | size | content |
//! | --- | --- | --- | --- |
//! | `header` | 0 | 8 | magic, version, model, flags (some bits unknown), count |
//! | `settings` | 8 | 20 | title, bank bitmap, secret PIN (BCD), level, limit, two limit pairs |
//! | `channels` | 28 | 2 x 16 (v2: 2 x 20) | name (UTF-16), frequency (BCD), mode, tone, flags, temperature |
//! | `slot` | 60 (v2: 68) | 8 | used flag, kind (union tag), body (text message or number) |
//! | `vault` | 68 (v2: 76) | 4 | unknown, secret region |
//! | `header_copy` | 72 (v2: 80) | 8 | a copy of `header` |

use std::sync::OnceLock;

use serde_json::{json, Map, Value};

use rigpack_spec::{embed_spec, Error, Field, Region, Result, Spec};

use crate::check::{codes, CheckInput, CheckRule, Ctx, Finding, Severity};
use crate::detect::Detected;
use crate::document::{Document, ImportOptions, Parsed};
use crate::field_type::{FieldType, FieldTypes};
use crate::format::walker::{
    apply_unknown_hex, doc_name, from_hex, segment, unknown_entry, At, Codec, EncodeOptions,
};
use crate::format::{apply_copies, copy_mismatches, decoded_parse, Format};
use crate::pack::Pack;
use crate::secrets::{self, Secrets};

/// The spec of the demo pack.
pub fn demo_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        embed_spec!(
            "../testdata/demo",
            [
                "fields.json",
                "enums.json",
                "undecoded.json",
                "check.json",
                "normalisation.json",
                "version.json"
            ]
        )
        .expect("the demo spec is valid")
    })
}

/// A spec of one record `m.rec` with a masked text `m.rec.name` (`xor_lcg32`, 8 bytes, seed `m.rec.seed`, 4 bytes) and a
/// masked secret `m.rec.pass` (`xor_repeat`, 3 bytes, 2-byte seed `m.rec.pseed`), for the tests of keyed masking.
pub fn masked_spec() -> &'static Spec {
    static SPEC: OnceLock<Spec> = OnceLock::new();
    SPEC.get_or_init(|| {
        let marks = |mut v: Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            v
        };
        let field = |key: &str, off: usize, size: usize, ty: &str, extra: Value| {
            let mut v = json!({"key": format!("m.rec.{key}"), "record": "m.rec", "offset": off, "size": size,
                "type": ty, "kind": "decoded", "doc_key": key});
            if let Value::Object(m) = extra {
                for (k, x) in m {
                    v[k] = x;
                }
            }
            marks(v)
        };
        let fields = json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "formats": [marks(json!({"key": "m_file", "name": "Masked", "radio": "M",
                "layouts": [{"name": "main", "size": 17, "models": ["M1"]}]}))],
            "regions": [marks(json!({"key": "m_file.body", "format": "m_file", "layouts": ["main"], "offset": 0,
                "size": 17, "kind": "decoded", "name": "Body", "record": "m.rec"}))],
            "records": [marks(json!({"key": "m.rec", "name": "Rec", "size": 17}))],
            "fields": [
                field("name", 0, 8, "ascii", json!({"chars": 8, "padding": "U+0020"})),
                field("seed", 8, 4, "bytes", json!({})),
                field("pass", 12, 3, "ascii", json!({"chars": 3, "secret": true})),
                field("pseed", 15, 2, "bytes", json!({})),
            ],
            "masks": [
                {"field": "m.rec.name", "seed": "m.rec.seed", "function": "xor_lcg32"},
                {"field": "m.rec.pass", "seed": "m.rec.pseed", "function": "xor_repeat"},
            ],
        });
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["M"]});
        let leak = |v: Value| -> &'static str { Box::leak(v.to_string().into_boxed_str()) };
        let files: &'static [(&'static str, &'static str)] = Box::leak(
            vec![("fields.json", leak(fields)), ("version.json", leak(version))].into_boxed_slice(),
        );
        Spec::new(files).expect("the masked spec is valid")
    })
}

/// A spec of one 8-byte record `toy.head` with a decoded `u16be` `magic` at offset 0 and an opaque record field
/// `toy.head.blob` (type `record` without `element`, bytes 2 to 7, kind `unknown`). With `listed`, `undecoded.json`
/// lists the field as an undecoded range of kind `unknown`.
pub fn opaque_spec(listed: bool) -> &'static Spec {
    let marks = |mut v: Value| {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    };
    let fields = json!({
        "schema_version": "1.0.0", "spec_version": "1.0.0",
        "formats": [marks(json!({"key": "opq_file", "name": "Opaque", "radio": "Toy",
            "layouts": [{"name": "l", "size": 8}]}))],
        "regions": [marks(json!({"key": "opq_file.head", "format": "opq_file", "layouts": ["l"], "offset": 0,
            "size": 8, "kind": "structure", "name": "Head", "record": "toy.head"}))],
        "records": [marks(json!({"key": "toy.head", "name": "Head", "size": 8}))],
        "fields": [
            marks(json!({"key": "toy.head.magic", "record": "toy.head", "offset": 0, "size": 2,
                "type": "u16be", "kind": "decoded", "doc_key": "magic"})),
            marks(json!({"key": "toy.head.blob", "record": "toy.head", "offset": 2, "size": 6,
                "type": "record", "kind": "unknown"})),
        ],
    });
    let undecoded = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "ranges": if listed {
        vec![marks(json!({"key": "opq_file.blob_seen", "format": "opq_file", "layouts": ["l"],
            "kind": "unknown", "seen": "x", "field": "toy.head.blob"}))]
    } else {
        Vec::new()
    }});
    let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["Toy"]});
    let leak = |v: Value| -> &'static str { Box::leak(v.to_string().into_boxed_str()) };
    let files: &'static [(&'static str, &'static str)] = Box::leak(
        vec![
            ("fields.json", leak(fields)),
            ("undecoded.json", leak(undecoded)),
            ("version.json", leak(version)),
        ]
        .into_boxed_slice(),
    );
    Box::leak(Box::new(
        Spec::new(files).expect("the opaque spec is valid"),
    ))
}

/// The demo codec: the spec and the demo field type.
pub fn demo_codec() -> Codec<'static> {
    DEMO.codec()
}

/// A field type of the demo pack: one byte `0..=99` shown as `T00`..`T99`.
pub struct DemoTone;

impl FieldType for DemoTone {
    fn name(&self) -> &'static str {
        "demo_tone"
    }

    fn decode(&self, _field: &Field, bytes: &[u8]) -> Result<Value> {
        match bytes {
            [b] if *b < 100 => Ok(Value::String(format!("T{b:02}"))),
            _ => Err(Error::field_type("tone code out of range")),
        }
    }

    fn encode(&self, _field: &Field, value: &Value, out: &mut [u8]) -> Result<()> {
        let n: u8 = value
            .as_str()
            .and_then(|s| s.strip_prefix('T'))
            .and_then(|d| d.parse().ok())
            .filter(|n| *n < 100)
            .ok_or_else(|| Error::field_type("not a tone code"))?;
        out[0] = n;
        Ok(())
    }
}

static TYPES: [&dyn FieldType; 1] = [&DemoTone];

/// The `image` and `v2` layouts of the demo format.
pub struct DemoFormat;

const FORMAT: &str = "demo_image";

impl DemoFormat {
    fn layout(len: usize) -> Option<&'static str> {
        match len {
            80 => Some("image"),
            88 => Some("v2"),
            _ => None,
        }
    }

    fn codec() -> Codec<'static> {
        Codec::new(demo_spec(), FieldTypes::new(&TYPES))
    }

    fn regions_of(layout: &str) -> Vec<Region> {
        let mut v: Vec<Region> = demo_spec().regions_of(FORMAT, layout).cloned().collect();
        v.sort_by_key(|r| r.offset);
        v
    }

    /// Decode a file of either layout into a redacted document and its secrets.
    fn decode(bytes: &[u8], layout: &str) -> Result<(Map<String, Value>, Secrets)> {
        let c = Self::codec();
        let spec = c.spec;
        let mut doc = Map::new();
        let mut secrets = Secrets::new();
        let mut unknown = Vec::new();
        let regions = Self::regions_of(layout);
        for r in &regions {
            let at = At::new(r.offset, &r.key);
            let slice = bytes
                .get(r.offset..r.offset + r.size)
                .ok_or_else(|| Error::parse(r.offset, &r.key, "the file ends inside the region"))?;
            let Some(rec) = r.record.as_deref() else {
                if r.kind == "unknown" || r.kind == "zero" {
                    for (off, len, zero) in segment(bytes, r.offset, r.offset + r.size, 4) {
                        unknown.push(unknown_entry(
                            &doc_name(r, layout),
                            off,
                            &bytes[off..off + len],
                            zero,
                        ));
                    }
                }
                continue;
            };
            let size = spec.record(rec).map_or(0, |x| x.size);
            let count = r.count.unwrap_or(1);
            let mut items = Vec::new();
            for i in 0..count {
                let chunk = &slice[i * size..(i + 1) * size];
                let mut m = Map::new();
                c.decode_record(rec, chunk, At::new(r.offset + i * size, &r.key), &mut m)?;
                if let Some(h) = c.residual_hex(rec, chunk)? {
                    m.insert("unknown_hex".into(), h.into());
                }
                items.push(Value::Object(m));
            }
            let _ = at;
            match rec {
                "demo.header" => {
                    if let Some(Value::Object(m)) = items.pop() {
                        for (k, v) in m {
                            let key = if k == "unknown_hex" {
                                "header_unknown_hex".to_owned()
                            } else {
                                k
                            };
                            doc.insert(key, v);
                        }
                    }
                }
                "demo.settings" => {
                    let mut e = items.pop().unwrap_or(Value::Null);
                    secrets::redact_record(spec, rec, &mut e, "settings", false, &mut secrets);
                    doc.insert("settings".into(), e);
                }
                "demo.slot" => {
                    doc.insert("slot".into(), items.pop().unwrap_or(Value::Null));
                }
                _ => {
                    for (i, it) in items.iter_mut().enumerate() {
                        if let Value::Object(m) = it {
                            m.insert("index".into(), i.into());
                        }
                    }
                    doc.insert("channels".into(), Value::Array(items));
                }
            }
        }
        let mut doc = Value::Object(doc);
        if !unknown.is_empty() {
            doc["unknown_hex"] = Value::Array(unknown);
        }
        let refs: Vec<&Region> = regions.iter().collect();
        secrets::redact_unknown_hex(layout, &refs, &mut doc, &mut secrets);
        let Value::Object(doc) = doc else {
            unreachable!("a document is an object")
        };
        Ok((doc, secrets))
    }

    /// Encode a complete document (secrets filled) into the bytes of its layout.
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let c = Self::codec();
        let spec = c.spec;
        let layout = doc
            .get("layout")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::Document("the document has no layout".into()))?;
        let size = spec
            .format(FORMAT)
            .and_then(|f| f.layout(layout))
            .ok_or_else(|| Error::Document(format!("unknown layout {layout:?}")))?
            .size;
        let mut buf = vec![0u8; size];
        for r in Self::regions_of(layout) {
            let Some(rec) = r.record.as_deref() else {
                continue;
            };
            let rsize = spec.record(rec).map_or(0, |x| x.size);
            let entries: Vec<(&Value, usize)> = match rec {
                "demo.header" => vec![(doc, r.offset)],
                "demo.settings" => vec![(&doc["settings"], r.offset)],
                "demo.slot" => vec![(&doc["slot"], r.offset)],
                _ => {
                    let list = doc["channels"]
                        .as_array()
                        .filter(|a| a.len() == r.count.unwrap_or(1))
                        .ok_or_else(|| {
                            Error::Document("channels: the list has the wrong length".into())
                        })?;
                    list.iter()
                        .enumerate()
                        .map(|(i, e)| (e, r.offset + i * rsize))
                        .collect()
                }
            };
            for (entry, at) in entries {
                c.encode_record(rec, entry, &mut buf, at, EncodeOptions::STRICT)?;
                let key = if rec == "demo.header" {
                    "header_unknown_hex"
                } else {
                    "unknown_hex"
                };
                c.apply_residual(
                    rec,
                    &mut buf[at..at + rsize],
                    entry.get(key).and_then(Value::as_str),
                )?;
            }
        }
        apply_unknown_hex(&mut buf, doc.get("unknown_hex"), 0)?;
        apply_copies(spec, FORMAT, layout, &mut buf)?;
        Ok(buf)
    }
}

impl Format for DemoFormat {
    fn key(&self) -> &'static str {
        FORMAT
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        let layout = Self::layout(bytes.len())?;
        bytes
            .starts_with(b"DEMO")
            .then(|| Detected::new(FORMAT, layout, "Demo", bytes.len()))
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(b"DEMO")
    }

    fn parse(&self, detected: Detected, bytes: &[u8]) -> Result<Parsed> {
        let (sections, secrets) = Self::decode(bytes, &detected.layout)?;
        let version = sections["version"].clone();
        Ok(
            decoded_parse(detected, bytes, "demo", sections, Vec::new(), secrets)
                .with_info(json!({"version": version})),
        )
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Self::encode(doc)
    }
}

static FORMATS: [&dyn Format; 1] = [&DemoFormat];

/// Rule `demo_size`: the file is one of the layout sizes (fatal).
pub struct SizeRule;
/// Rule `demo_version`: the version byte is one the spec knows.
pub struct VersionRule;
/// Rule `demo_mode_value`: every channel mode is in the mode table.
pub struct ModeRule;
/// Rule `demo_copy`: the copy of the header equals the header.
pub struct CopyRule;
/// Rule `demo_doc_radio`: a document names the radio `Demo`.
pub struct DocRule;

impl CheckRule for SizeRule {
    fn key(&self) -> &'static str {
        "demo_size"
    }
    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }
    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        if DemoFormat::layout(ctx.bytes.len()).is_some() {
            return Vec::new();
        }
        ctx.finding(
            "demo_size",
            Some(ctx.bytes.len()),
            FORMAT,
            "the size is not a size of any layout",
        )
        .into_iter()
        .collect()
    }
}

impl CheckRule for VersionRule {
    fn key(&self) -> &'static str {
        "demo_version"
    }
    fn code(&self) -> &'static str {
        codes::UNKNOWN_VERSION
    }
    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let known: Vec<u64> = ctx
            .param("demo_version", "known")
            .ok()
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_u64).collect())
            .unwrap_or_default();
        match ctx.bytes.get(4) {
            Some(v) if !known.contains(&u64::from(*v)) => ctx
                .finding(
                    "demo_version",
                    Some(4),
                    "demo_image.header",
                    format!("version {v} is not known"),
                )
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl CheckRule for ModeRule {
    fn key(&self) -> &'static str {
        "demo_mode_value"
    }
    fn code(&self) -> &'static str {
        codes::VALUE
    }
    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        let Some(en) = ctx.spec.enumeration("demo.mode") else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for r in ctx
            .spec
            .regions_of(FORMAT, &d.layout)
            .filter(|r| r.key.contains("channels"))
        {
            let size = r
                .record
                .as_deref()
                .and_then(|k| ctx.spec.record(k))
                .map_or(0, |x| x.size);
            for i in 0..r.count.unwrap_or(1) {
                let at = r.offset + i * size + 12;
                if let Some(&b) = ctx.bytes.get(at) {
                    let code = i64::from(b);
                    if !en.values.iter().any(|v| v.value == code) && !en.raw_values.contains(&code)
                    {
                        out.extend(ctx.finding(
                            "demo_mode_value",
                            Some(at),
                            &r.key,
                            format!("mode code {code}"),
                        ));
                    }
                }
            }
        }
        out
    }
}

impl CheckRule for CopyRule {
    fn key(&self) -> &'static str {
        "demo_copy"
    }
    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }
    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        copy_mismatches(ctx.spec, FORMAT, &d.layout, ctx.bytes)
            .into_iter()
            .filter_map(|(copy, orig, at)| {
                ctx.finding("demo_copy", Some(at), &copy, format!("differs from {orig}"))
            })
            .collect()
    }
}

impl CheckRule for DocRule {
    fn key(&self) -> &'static str {
        "demo_doc_radio"
    }
    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }
    fn input(&self) -> CheckInput {
        CheckInput::Document
    }
    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let radio = ctx
            .document
            .and_then(|d| d.get("radio"))
            .and_then(Value::as_str);
        if radio == Some("Demo") {
            return Vec::new();
        }
        ctx.finding("demo_doc_radio", None, FORMAT, "the radio is not Demo")
            .map(|f| f.with_path("$.radio"))
            .into_iter()
            .collect()
    }
}

static RULES: [&dyn CheckRule; 5] = [&SizeRule, &VersionRule, &ModeRule, &CopyRule, &DocRule];

/// The demo pack.
pub struct DemoPack;

/// The demo pack as a static value.
pub static DEMO: DemoPack = DemoPack;

impl Pack for DemoPack {
    fn id(&self) -> &'static str {
        "demo"
    }
    fn display_name(&self) -> &'static str {
        "Demo radio"
    }
    fn spec(&self) -> &'static Spec {
        demo_spec()
    }
    fn formats(&self) -> &'static [&'static dyn Format] {
        &FORMATS
    }
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        &TYPES
    }
    fn check_rules(&self) -> &'static [&'static dyn CheckRule] {
        &RULES
    }
}

/// A valid image of layout `image` with made-up content.
pub fn demo_image() -> Vec<u8> {
    let mut b = vec![0u8; 80];
    b[..4].copy_from_slice(b"DEMO");
    b[4] = 1; // version
    b[5] = 1; // model D1
    b[6] = 0b1010_0101; // flag a, level 2, spare bits 0101
    b[7] = 2;
    // settings
    b[8..14].copy_from_slice(b"AB\xDFCD ");
    b[14] = 0b0000_0101; // bank 0 and 2
    b[16] = 0x12;
    b[17] = 0x34; // pin 1234 (secret)
    b[18] = 20; // level
    b[19] = 50; // limit
    b[20..24].copy_from_slice(&[0, 1, 0, 2]);
    b[24..28].copy_from_slice(&[0, 3, 0, 4]);
    // channels
    for i in 0..2usize {
        let at = 28 + i * 16;
        for (k, c) in format!("CH{i}").chars().enumerate() {
            b[at + 2 * k] = c as u8;
        }
        b[at + 6] = 0x20; // the fourth character is the padding
        b[at + 8..at + 12].copy_from_slice(&[0x00, 0x50, 0x57, 0x14]); // 14575000 x 10 Hz
        b[at + 12] = i as u8;
        b[at + 13] = 200;
        b[at + 14] = 0b0000_0011; // skip, power 1
        b[at + 15] = 65;
    }
    // slot: used, kind 1 = text
    b[60] = 0x80;
    b[61] = 1;
    b[62] = 3;
    b[63..66].copy_from_slice(b"hey");
    // vault
    b[68..72].copy_from_slice(&[9, 8, 7, 6]);
    // copy of the header
    let h: Vec<u8> = b[..8].to_vec();
    b[72..80].copy_from_slice(&h);
    b
}

/// A valid image of layout `v2`.
pub fn demo_image_v2() -> Vec<u8> {
    let v1 = demo_image();
    let mut b = vec![0u8; 88];
    b[..60].copy_from_slice(&v1[..60]);
    // channels, 20 bytes each
    for i in 0..2usize {
        let (from, to) = (28 + i * 16, 28 + i * 20);
        b[to..to + 16].copy_from_slice(&v1[from..from + 16]);
        b[to + 16] = 5; // squelch
        b[to + 17] = 7; // tone code T07
        b[to + 18] = 0xAA; // unknown pad
    }
    b[68..76].copy_from_slice(&v1[60..68]);
    b[76..80].copy_from_slice(&v1[68..72]);
    let h = b[..8].to_vec();
    b[80..88].copy_from_slice(&h);
    b
}

/// The text of `from_hex` for the tests that build hex by hand.
pub fn hx(s: &str) -> Vec<u8> {
    from_hex(s).expect("hex")
}

/// A finding of severity error for the tests of the engine.
pub fn error_finding(rule: &str, offset: usize) -> Finding {
    Finding::new("structure", Severity::Error, rule, Some(offset), "r", "m")
}

// ------------------------------------------------------------------------------------------------ the mini pack

/// A tiny pack for the tests of templates, defaults and conversion (ADR 0018). Its spec is built from JSON that a
/// test may change before the pack is made (the spec and the pack are leaked: tests only).
///
/// The image `mini_image` is 30 bytes: a 10-byte header (magic, model code, level, mode, name, secret pin), four
/// 4-byte rows (frequency, mode, tag) and a 4-byte unused tail that is filled with 0x5A. The document has the
/// sections `header` and `rows`, and a lossless `unknown_hex` for the tail.
pub mod mini {
    use super::*;
    use crate::format::walker::{apply_unknown_hex, unknown_entry};
    use crate::notes::Note;
    use crate::secrets::Secrets;
    use rigpack_spec::Spec;

    fn m(mut v: Value) -> Value {
        v["evidence"] = json!("E");
        v["source"] = json!(["capture"]);
        v
    }

    fn field(
        key: &str,
        rec: &str,
        off: usize,
        size: usize,
        ty: &str,
        doc_key: &str,
        extra: Value,
    ) -> Value {
        let mut v = json!({"key": key, "record": rec, "offset": off, "size": size, "type": ty, "kind": "decoded", "doc_key": doc_key});
        for (k, x) in extra.as_object().unwrap() {
            v[k] = x.clone();
        }
        m(v)
    }

    /// The dictionaries of the mini pack as JSON values.
    pub fn files() -> Vec<(&'static str, Value)> {
        let fields = json!({
            "schema_version": "1.0.0", "spec_version": "1.0.0",
            "formats": [m(json!({"key": "mini_image", "name": "Mini image", "radio": "MN-1", "build_from_defaults": true,
                "layouts": [{"name": "main", "size": 30, "models": ["M1", "M2"]}],
                "detect": m(json!({"rules": [
                    m(json!({"key": "magic", "kind": "bytes_at", "offset": 0, "hex": "4d4e"})),
                    m(json!({"key": "model", "kind": "model_code", "offset": 2, "size": 2})),
                    m(json!({"key": "size", "kind": "layout_size"}))]}))}))],
            "regions": [
                m(json!({"key": "mini_image.header", "format": "mini_image", "layouts": ["main"], "offset": 0, "size": 10,
                    "kind": "structure", "name": "Header", "record": "mini.header"})),
                m(json!({"key": "mini_image.rows", "format": "mini_image", "layouts": ["main"], "offset": 10, "size": 16,
                    "kind": "decoded", "name": "Rows", "record": "mini.row", "count": 4})),
                m(json!({"key": "mini_image.tail", "format": "mini_image", "layouts": ["main"], "offset": 26, "size": 4,
                    "kind": "unused", "name": "Tail", "fill": "0x5A"})),
            ],
            "records": [m(json!({"key": "mini.header", "name": "Header", "size": 10})),
                        m(json!({"key": "mini.row", "name": "Row", "size": 4}))],
            "fields": [
                field("mini.header.magic", "mini.header", 0, 2, "ascii", "magic", json!({"default": "MN"})),
                field("mini.header.model", "mini.header", 2, 2, "ascii", "model_code", json!({"default_param": "model"})),
                field("mini.header.level", "mini.header", 4, 1, "u8", "level", json!({"default": 5, "range": {"min": 0, "max": 9}})),
                field("mini.header.mode", "mini.header", 5, 1, "u8", "mode", json!({"default": "a", "enum": "mini.mode"})),
                field("mini.header.name", "mini.header", 6, 2, "ascii", "name", json!({"default": "xy", "padding": "0x20"})),
                field("mini.header.pin", "mini.header", 8, 1, "u8", "pin", json!({"default": 7, "secret": true, "range": {"min": 0, "max": 9}})),
                field("mini.row.freq", "mini.row", 0, 2, "u16be", "freq", json!({"default": 1000, "range": {"min": 0, "max": 60000}})),
                field("mini.row.mode", "mini.row", 2, 1, "u8", "mode", json!({"default": "a", "enum": "mini.mode"})),
                field("mini.row.tag", "mini.row", 3, 1, "ascii", "tag", json!({"default": "."})),
            ],
        });
        let enums = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "enums": [m(json!({
            "key": "mini.mode", "name": "Mode", "values": [{"value": 0, "name": "a"}, {"value": 1, "name": "b"}, {"value": 2, "name": "c"}]}))]});
        let version = json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "date": "2026-01-01", "radios": ["MN-1"],
            "models": [{"code": "M1", "verified": true}, {"code": "M2", "verified": true}]});
        let map =
            |from: &str, to: &str, path: &str| json!({"from": from, "to": to, "to_path": path});
        let mut fields_rule = vec![
            map("header.level", "mini.header.level", "header.level"),
            json!({"from": "header.mode", "to": "mini.header.mode", "to_path": "header.mode", "enum_map": {"c": "b"}}),
            json!({"from": "header.name", "to": "mini.header.name", "to_path": "header.name", "replacement": "?"}),
            map("header.pin", "mini.header.pin", "header.pin"),
            map("rows[].freq", "mini.row.freq", "rows[].freq"),
            map("rows[].tag", "mini.row.tag", "rows[].tag"),
        ];
        let rule = |key: &str, pack: &str| {
            json!({"key": key, "source": {"pack": pack, "format": "mini_image"}, "target": "mini_image",
                "fields": fields_rule.clone(), "filters": [{"path": "rows[].mode", "equals": "c"}],
                "ignore": ["header.magic", "header.model_code", "rows[].mode"]})
        };
        let rules = vec![rule("copy", "mini"), rule("from_mini2", "mini2")];
        fields_rule.clear();
        let conversion =
            json!({"schema_version": "1.0.0", "spec_version": "1.0.0", "rules": rules});
        vec![
            ("fields.json", fields),
            ("enums.json", enums),
            ("version.json", version),
            ("conversion.json", conversion),
        ]
    }

    /// A spec built from files (leaked).
    pub fn spec(files: Vec<(&'static str, Value)>) -> Result<&'static Spec> {
        let v: Vec<(&'static str, &'static str)> = files
            .into_iter()
            .map(|(n, v)| (n, &*Box::leak(v.to_string().into_boxed_str())))
            .collect();
        Spec::new(Box::leak(v.into_boxed_slice())).map(|s| &*Box::leak(Box::new(s)))
    }

    /// The format of the mini pack.
    pub struct MiniFormat {
        spec: &'static Spec,
        pack: &'static str,
        /// How the rows are encoded.
        rows: EncodeOptions,
        /// A note that every import of the format returns, and the flag that records whether the import got a seed
        /// source (a test format of ADR 0050).
        notes: Option<(Note, &'static std::sync::atomic::AtomicBool)>,
        /// Whether a parse redacts the secret fields of the header and of the rows (the secrets pack).
        redact: bool,
    }

    impl MiniFormat {
        /// The record and the document key of the first region: a settings section when the spec names it so.
        fn head(&self) -> (&'static str, &'static str) {
            match self.spec.record("mini.settings") {
                Some(_) => ("mini.settings", "settings"),
                None => ("mini.header", "header"),
            }
        }

        fn codec(&self) -> Codec<'static> {
            Codec::new(self.spec, FieldTypes::new(&[]))
        }

        /// The document key of the liveness list, when the spec has a slot table with one: the rows then keep their
        /// places, and a place whose last byte is 0xFF is free.
        fn live_key(&self) -> Option<&'static str> {
            self.spec
                .tables
                .iter()
                .find(|t| t.identity == rigpack_spec::Identity::Slot)
                .and_then(|t| t.live.as_deref())
        }
    }

    impl Format for MiniFormat {
        fn key(&self) -> &'static str {
            "mini_image"
        }

        fn detect(&self, bytes: &[u8]) -> Option<Detected> {
            if bytes.len() != 30 || !bytes.starts_with(b"MN") {
                return None;
            }
            let model = std::str::from_utf8(&bytes[2..4]).ok()?;
            Some(Detected::new("mini_image", "main", "MN-1", 30).with_model(self.spec, model, 2))
        }

        fn parse(&self, detected: Detected, bytes: &[u8]) -> Result<Parsed> {
            let c = self.codec();
            let mut doc = Map::new();
            let mut header = Map::new();
            let (record, section) = self.head();
            c.decode_record(
                record,
                &bytes[0..10],
                At::new(0, "mini_image.header"),
                &mut header,
            )?;
            let mut secrets = Secrets::new();
            let mut header = Value::Object(header);
            if self.redact {
                secrets::redact_record(
                    self.spec,
                    record,
                    &mut header,
                    section,
                    false,
                    &mut secrets,
                );
            }
            doc.insert(section.into(), header);
            let mut rows = Vec::new();
            let mut live = Vec::new();
            let live_key = self.live_key();
            for i in 0..4 {
                let mut row = Map::new();
                let at = 10 + 4 * i;
                c.decode_record(
                    "mini.row",
                    &bytes[at..at + 4],
                    At::new(at, "mini_image.rows"),
                    &mut row,
                )?;
                // a row whose last byte is 0xFF is an empty place: it is not an entry
                let free = bytes[at + 3] == 0xFF;
                if live_key.is_some() {
                    if !free {
                        live.push(Value::from(i));
                    }
                } else if free {
                    continue;
                }
                row.insert("index".into(), rows.len().into());
                let mut row = Value::Object(row);
                if self.redact {
                    let at = format!("rows[{}]", rows.len());
                    secrets::redact_record(
                        self.spec,
                        "mini.row",
                        &mut row,
                        &at,
                        false,
                        &mut secrets,
                    );
                }
                rows.push(row);
            }
            doc.insert("rows".into(), Value::Array(rows));
            if let Some(k) = live_key {
                doc.insert(k.into(), Value::Array(live));
            }
            let tail = &bytes[26..30];
            let entry = unknown_entry("tail", 26, tail, tail.iter().all(|&b| b == 0));
            Ok(decoded_parse(
                detected,
                bytes,
                self.pack,
                doc,
                vec![("unknown_hex".into(), json!([entry]))],
                secrets,
            ))
        }

        fn import_with_notes(
            &self,
            doc: &Document,
            options: &ImportOptions,
            seeds: Option<&dyn crate::mask::SeedSource>,
        ) -> Result<(Vec<u8>, Vec<Note>)> {
            let bytes = self.import_with_seeds(doc, options, seeds)?;
            match &self.notes {
                Some((note, probe)) => {
                    probe.store(seeds.is_some(), std::sync::atomic::Ordering::SeqCst);
                    Ok((bytes, vec![note.clone()]))
                }
                None => Ok((bytes, Vec::new())),
            }
        }

        fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
            let c = self.codec();
            let mut buf = vec![0u8; 30];
            let (record, section) = self.head();
            let header = doc
                .get(section)
                .ok_or_else(|| Error::Document("the document has no header".into()))?;
            c.encode_record(record, header, &mut buf, 0, EncodeOptions::STRICT)?;
            let rows = doc
                .get("rows")
                .and_then(Value::as_array)
                .filter(|a| a.len() <= 4)
                .ok_or_else(|| {
                    Error::Document("rows: expected a list of at most 4 entries".into())
                })?;
            for (i, r) in rows.iter().enumerate() {
                c.encode_record("mini.row", r, &mut buf, 10 + 4 * i, self.rows)?;
            }
            match self.live_key() {
                // a slot table keeps its places: the places that the liveness list leaves out are free
                Some(k) => {
                    let live: Vec<i64> = doc
                        .get(k)
                        .and_then(Value::as_array)
                        .map(|a| a.iter().filter_map(Value::as_i64).collect())
                        .unwrap_or_default();
                    for i in (0..4).filter(|i| !live.contains(&(*i as i64))) {
                        buf[10 + 4 * i + 3] = 0xFF;
                    }
                }
                // the places after the last entry are empty
                None => {
                    for i in rows.len()..4 {
                        buf[10 + 4 * i + 3] = 0xFF;
                    }
                }
            }
            apply_unknown_hex(&mut buf, doc.get("unknown_hex"), 0)?;
            Ok(buf)
        }
    }

    /// The mini pack.
    pub struct MiniPack {
        id: &'static str,
        spec: &'static Spec,
        formats: &'static [&'static dyn Format],
    }

    impl Pack for MiniPack {
        fn id(&self) -> &'static str {
            self.id
        }
        fn display_name(&self) -> &'static str {
            "Mini (test)"
        }
        fn spec(&self) -> &'static Spec {
            self.spec
        }
        fn formats(&self) -> &'static [&'static dyn Format] {
            self.formats
        }
    }

    /// A mini pack of id `id` over the spec of `files`.
    pub fn pack(id: &'static str, files: Vec<(&'static str, Value)>) -> &'static MiniPack {
        pack_encoding(id, files, EncodeOptions::STRICT)
    }

    /// [`pack`] whose rows are encoded with `rows`: with [`EncodeOptions::KEEP`] a key that a row lacks is not an error.
    pub fn pack_encoding(
        id: &'static str,
        files: Vec<(&'static str, Value)>,
        rows: EncodeOptions,
    ) -> &'static MiniPack {
        let spec = spec(files).expect("the mini spec is valid");
        pack_built(id, spec, rows, None)
    }

    /// [`pack`] whose format returns `note` with every import and records in `probe` whether it got a seed source.
    pub fn pack_with_note(
        id: &'static str,
        files: Vec<(&'static str, Value)>,
        note: Note,
        probe: &'static std::sync::atomic::AtomicBool,
    ) -> &'static MiniPack {
        let spec = spec(files).expect("the mini spec is valid");
        pack_built(id, spec, EncodeOptions::STRICT, Some((note, probe)))
    }

    fn pack_built(
        id: &'static str,
        spec: &'static Spec,
        rows: EncodeOptions,
        notes: Option<(Note, &'static std::sync::atomic::AtomicBool)>,
    ) -> &'static MiniPack {
        pack_redacting(id, spec, rows, notes, false)
    }

    fn pack_redacting(
        id: &'static str,
        spec: &'static Spec,
        rows: EncodeOptions,
        notes: Option<(Note, &'static std::sync::atomic::AtomicBool)>,
        redact: bool,
    ) -> &'static MiniPack {
        let format: &'static MiniFormat = Box::leak(Box::new(MiniFormat {
            spec,
            pack: id,
            rows,
            notes,
            redact,
        }));
        let formats: &'static [&'static dyn Format] = Box::leak(Box::new([format as &dyn Format]));
        Box::leak(Box::new(MiniPack { id, spec, formats }))
    }

    /// The files of the secrets pack: the mini pack with a secret column `tag` in its rows, a table `rows` by position,
    /// and a list `keys` of two member records with a secret `k` where the header held its pin.
    pub fn secret_files() -> Vec<(&'static str, Value)> {
        secret_files_by("position")
    }

    /// [`secret_files`] with the table `rows` of the identity `identity`: `id` names its entries by their frequency.
    pub fn secret_files_by(identity: &str) -> Vec<(&'static str, Value)> {
        let files = edit(files(), "conversion.json", |c| {
            for rule in c["rules"].as_array_mut().unwrap() {
                rule["fields"]
                    .as_array_mut()
                    .unwrap()
                    .retain(|m| m["to"] != "mini.header.pin");
            }
        });
        edit(files, "fields.json", |f| {
            let fields = f["fields"].as_array_mut().unwrap();
            fields.retain(|x| x["key"] != "mini.header.pin");
            for x in fields.iter_mut() {
                if x["key"] == "mini.row.tag" {
                    x["secret"] = json!(true);
                }
            }
            fields.push(field(
                "mini.header.keys",
                "mini.header",
                8,
                2,
                "record",
                "keys",
                json!({"element": "mini.key", "count": 2}),
            ));
            fields.push(field(
                "mini.key.k",
                "mini.key",
                0,
                1,
                "u8",
                "k",
                json!({"secret": true}),
            ));
            f["records"]
                .as_array_mut()
                .unwrap()
                .push(m(json!({"key": "mini.key", "name": "Key", "size": 1})));
            let mut table = json!({"key": "mini.rows", "path": "rows", "record": "mini.row", "identity": identity, "min_live": 1});
            if identity == "id" {
                table["id_field"] = json!("mini.row.freq");
            }
            f["tables"] = json!([m(table)]);
        })
    }

    /// The secrets pack of id `id`: a parse redacts its secrets.
    pub fn secret_pack(id: &'static str) -> &'static MiniPack {
        secret_pack_by(id, "position")
    }

    /// [`secret_pack`] with the table `rows` of the identity `identity`.
    pub fn secret_pack_by(id: &'static str, identity: &str) -> &'static MiniPack {
        let spec = spec(secret_files_by(identity)).expect("the secrets spec is valid");
        pack_redacting(id, spec, EncodeOptions::STRICT, None, true)
    }

    /// [`secret_pack_by`] with a rule: the `mode` of a row is editable only while its `freq` is 1000.
    pub fn locked_pack_by(id: &'static str, identity: &str) -> &'static MiniPack {
        let files = edit(secret_files_by(identity), "fields.json", |f| {
            // a slot table keeps its places; the document lists the used ones in `live`
            if identity == "slot" {
                f["schema_version"] = json!("1.2.0");
                f["tables"][0]["live"] = json!("live");
            }
            f["dependencies"] = json!([{
                "key": "mini.mode_needs_freq", "record": "mini.row", "field": "mini.row.mode",
                "condition": {"field": "mini.row.freq", "op": "eq", "value": 1000},
                "evidence": "E", "source": ["capture"]}]);
        });
        let spec = spec(files).expect("the locked mini spec is valid");
        pack_redacting(id, spec, EncodeOptions::STRICT, None, true)
    }

    /// The bytes of a secrets image: four rows `(freq, mode, tag)`; the keys are 11 and 22.
    pub fn secret_image(model: &str, rows: [(u16, u8, u8); 4]) -> Vec<u8> {
        let mut b = image(model, rows, [0x5A; 4]);
        b[8] = 11;
        b[9] = 22;
        b
    }

    /// The bytes of a mini image of `model`: header (level 5, mode a, name "xy", pin 7), rows (freq, mode, tag) and a
    /// tail.
    pub fn image(model: &str, rows: [(u16, u8, u8); 4], tail: [u8; 4]) -> Vec<u8> {
        let mut b = b"MN".to_vec();
        b.extend_from_slice(model.as_bytes());
        b.extend_from_slice(&[5, 0]);
        b.extend_from_slice(b"xy");
        b.extend_from_slice(&[7, 0]);
        for (f, m, t) in rows {
            b.extend_from_slice(&f.to_be_bytes());
            b.extend_from_slice(&[m, t]);
        }
        b.extend_from_slice(&tail);
        b
    }

    /// A kit of mini packs (leaked).
    pub fn kit(packs: Vec<&'static MiniPack>) -> crate::pack::Kit {
        let list: Vec<&'static dyn Pack> = packs.into_iter().map(|p| p as &dyn Pack).collect();
        crate::pack::Kit::new(Box::leak(list.into_boxed_slice()))
    }

    /// The mini pack with its own files, in a kit of one.
    pub fn default_kit() -> (crate::pack::Kit, &'static MiniPack) {
        let p = pack("mini", files());
        (kit(vec![p]), p)
    }

    /// Change one dictionary of the mini files.
    pub fn edit(
        mut files: Vec<(&'static str, Value)>,
        name: &str,
        f: impl FnOnce(&mut Value),
    ) -> Vec<(&'static str, Value)> {
        f(&mut files.iter_mut().find(|(n, _)| *n == name).unwrap().1);
        files
    }
}
