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
use crate::document::{Decoded, Document, ImportOptions, Parsed};
use crate::field_type::{FieldType, FieldTypes};
use crate::format::walker::{
    apply_unknown_hex, doc_name, from_hex, segment, sha256_hex, unknown_entry, At, Codec,
    EncodeOptions,
};
use crate::format::{apply_copies, copy_mismatches, Format};
use crate::pack::Pack;
use crate::secrets::{self, Secrets, SecretsSource};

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
    fn decode(bytes: &[u8], layout: &str) -> Result<(Document, Secrets)> {
        let c = Self::codec();
        let spec = c.spec;
        let mut doc = Map::new();
        doc.insert("radio".into(), "Demo".into());
        doc.insert("pack".into(), "demo".into());
        doc.insert("layout".into(), layout.into());
        doc.insert(
            "source".into(),
            json!({"format": FORMAT, "file": {"size": bytes.len(), "sha256": sha256_hex(bytes)}}),
        );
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

    fn parse(&self, _spec: &Spec, bytes: &[u8]) -> Result<Parsed> {
        let mut d = self
            .detect(bytes)
            .ok_or_else(|| Error::UnknownFormat("not a demo image".into()))?;
        d.pack = "demo".into();
        let (plain, secrets) = Self::decode(bytes, &d.layout)?;
        let version = plain["version"].clone();
        Ok(Parsed::new(d, bytes.to_vec()).with_decoded(Decoded {
            plain,
            lossless_extra: Vec::new(),
            info: json!({"version": version}),
            context: Value::Null,
            secrets,
        }))
    }

    fn build(&self, _spec: &Spec, parsed: &Parsed) -> Result<Vec<u8>> {
        let d = parsed
            .decoded()
            .ok_or(Error::Unsupported("build without a decoded document"))?;
        let mut doc = d.plain.clone();
        secrets::fill(&mut doc, &SecretsSource::Original(d.secrets.clone()))?;
        Self::encode(&doc)
    }

    fn import(&self, _spec: &Spec, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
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
