//! The two file formats of toyclone: `tc_image` (the raw image) and `tc_container` (`.tcx`: a header, a blob, the
//! image and a u16 sum). Detection is by content only: a magic, then the model code, which selects the layout.

use std::borrow::Cow;

use serde_json::{json, Value};

use rigpack_codec::dump::View;
use rigpack_codec::format::walker::{sha256_hex, Codec};
use rigpack_codec::format::{apply_copies, Format};
use rigpack_codec::secrets::{self, SecretsSource};
use rigpack_codec::{
    Decoded, Detected, Document, ExportMode, ExportOptions, ImportOptions, Parsed,
};
use rigpack_spec::{Error, Layout, Result, Spec};

use crate::image::{decode_part, encode_part, encode_unknown, Part};
use crate::{toyclone_codec, toyclone_spec, PACK_ID, RADIO};

/// Format key of the raw image.
pub const IMAGE: &str = "tc_image";
/// Format key of the container.
pub const CONTAINER: &str = "tc_container";
const IMAGE_MAGIC: &[u8] = b"TCIM";
const CONTAINER_MAGIC: &[u8] = b"TOYC";
/// Offset of the model code in the image and in the container.
pub const IMAGE_MODEL_AT: usize = 4;
pub const CONTAINER_MODEL_AT: usize = 6;

/// The printable-ASCII model code at `at`, if the bytes hold one.
fn model_at(bytes: &[u8], at: usize) -> Option<&str> {
    let s = bytes.get(at..at + 4)?;
    if s.iter().all(|b| (0x21..0x7F).contains(b)) {
        std::str::from_utf8(s).ok()
    } else {
        None
    }
}

/// The layout of `format` for a model code: the layout that lists the code, else (an unknown code) the one layout
/// that has `len` bytes.
pub fn resolve_layout<'a>(
    spec: &'a Spec,
    format: &str,
    model: &str,
    len: usize,
) -> Option<&'a Layout> {
    let def = spec.format(format)?;
    def.layouts
        .iter()
        .find(|l| l.models.iter().any(|m| m == model))
        .or_else(|| {
            let mut same = def.layouts.iter().filter(|l| l.size == len);
            let first = same.next();
            if same.next().is_none() {
                first
            } else {
                None
            }
        })
}

/// The layout a file of `format` is in, judged by its magic, model code and size, without requiring the size to
/// be right (used by `check`, where a truncated file still has a layout).
pub fn layout_of(spec: &Spec, format: &str, bytes: &[u8]) -> Option<String> {
    let (magic, at) = match format {
        IMAGE => (IMAGE_MAGIC, IMAGE_MODEL_AT),
        _ => (CONTAINER_MAGIC, CONTAINER_MODEL_AT),
    };
    if !bytes.starts_with(magic) {
        return None;
    }
    resolve_layout(spec, format, model_at(bytes, at)?, bytes.len()).map(|l| l.name.clone())
}

fn detect_in(format: &str, magic: &[u8], at: usize, bytes: &[u8]) -> Option<Detected> {
    let spec = toyclone_spec();
    if !bytes.starts_with(magic) {
        return None;
    }
    let model = model_at(bytes, at)?;
    let layout = resolve_layout(spec, format, model, bytes.len())?;
    if layout.size != bytes.len() {
        return None;
    }
    Some(Detected::new(format, &layout.name, RADIO, bytes.len()).with_model(spec, model, at))
}

fn source(format: &str, bytes: &[u8]) -> Value {
    json!({"format": format, "file": {"size": bytes.len(), "sha256": sha256_hex(bytes)}})
}

fn finish(d: Detected, bytes: &[u8], part: Part, header: Vec<(&str, Value)>) -> Parsed {
    let mut doc = serde_json::Map::new();
    doc.insert("radio".into(), RADIO.into());
    doc.insert("pack".into(), PACK_ID.into());
    doc.insert("layout".into(), d.layout.clone().into());
    doc.insert("source".into(), source(&d.format, bytes));
    doc.extend(part.doc);
    let mut extra = part.extra;
    if !part.unknown.is_empty() {
        extra.push(("unknown_hex".into(), Value::Array(part.unknown)));
    }
    let info = json!({
        "format": d.format, "layout": d.layout,
        "model_code": d.model, "model_status": d.model_status,
    });
    let mut d = d;
    d.pack = PACK_ID.into();
    let _ = header;
    Parsed::new(d, bytes.to_vec()).with_decoded(Decoded {
        plain: Value::Object(doc),
        lossless_extra: extra,
        info,
        context: Value::Null,
        secrets: part.secrets,
    })
}

/// The lossless document of a parsed file with the secrets put back, ready to encode.
fn complete_doc(parsed: &Parsed) -> Result<Value> {
    let d = parsed
        .decoded()
        .ok_or(Error::Unsupported("build without a decoded document"))?;
    let mut doc = parsed.export(ExportOptions {
        mode: ExportMode::Lossless,
        ..ExportOptions::default()
    })?;
    secrets::fill(&mut doc, &SecretsSource::Original(d.secrets.clone()))?;
    Ok(doc)
}

fn layout_name(doc: &Value) -> Result<&str> {
    doc.get("layout")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Document("the document has no layout".into()))
}

fn layout_size(spec: &Spec, format: &str, layout: &str) -> Result<usize> {
    spec.format(format)
        .and_then(|f| f.layout(layout))
        .map(|l| l.size)
        .ok_or_else(|| Error::Document(format!("unknown layout {layout:?} of {format}")))
}

// ---------------------------------------------------------------------------------------------- the image

/// The raw image `tc_image`.
pub struct TcImage;

impl TcImage {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let layout = layout_name(doc)?;
        let mut buf = vec![0u8; layout_size(codec.spec, IMAGE, layout)?];
        encode_part(&codec, IMAGE, layout, doc, &mut buf, 0)?;
        encode_unknown(doc, &mut buf)?;
        apply_copies(codec.spec, IMAGE, layout, &mut buf)?;
        Ok(buf)
    }
}

impl Format for TcImage {
    fn key(&self) -> &'static str {
        IMAGE
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(IMAGE, IMAGE_MAGIC, IMAGE_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(IMAGE_MAGIC)
    }

    fn parse(&self, _spec: &Spec, bytes: &[u8]) -> Result<Parsed> {
        let d = self
            .detect(bytes)
            .ok_or_else(|| Error::UnknownFormat("not a tc_image file".into()))?;
        let codec = toyclone_codec();
        let mut part = Part::default();
        decode_part(&codec, IMAGE, &d.layout, bytes, 0, &mut part)?;
        Ok(finish(d, bytes, part, Vec::new()))
    }

    fn build(&self, _spec: &Spec, parsed: &Parsed) -> Result<Vec<u8>> {
        Self::encode(&complete_doc(parsed)?)
    }

    fn import(&self, _spec: &Spec, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Self::encode(doc)
    }
}

// ---------------------------------------------------------------------------------------------- the container

/// The container `tc_container`.
pub struct TcContainer;

/// The u16 sum of all bytes before the last two.
pub fn container_sum(bytes: &[u8]) -> u16 {
    let n = bytes.len().saturating_sub(2);
    bytes[..n]
        .iter()
        .fold(0u16, |a, &b| a.wrapping_add(u16::from(b)))
}

/// Offset of the embedded image in the container (the offset of the region `tc_container.image`).
pub fn image_base(codec: &Codec) -> usize {
    codec
        .spec
        .region("tc_container.image")
        .map_or(0, |r| r.offset)
}

impl TcContainer {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let layout = layout_name(doc)?;
        let mut buf = vec![0u8; layout_size(codec.spec, CONTAINER, layout)?];
        encode_part(&codec, CONTAINER, layout, doc, &mut buf, 0)?;
        let base = image_base(&codec);
        encode_part(&codec, IMAGE, layout, doc, &mut buf, base)?;
        encode_unknown(doc, &mut buf)?;
        apply_copies(codec.spec, IMAGE, layout, &mut buf[base..])?;
        let n = buf.len() - 2;
        let sum = container_sum(&buf);
        buf[n..].copy_from_slice(&sum.to_le_bytes());
        Ok(buf)
    }
}

impl Format for TcContainer {
    fn key(&self) -> &'static str {
        CONTAINER
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(CONTAINER, CONTAINER_MAGIC, CONTAINER_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(CONTAINER_MAGIC)
    }

    fn parse(&self, _spec: &Spec, bytes: &[u8]) -> Result<Parsed> {
        let d = self
            .detect(bytes)
            .ok_or_else(|| Error::UnknownFormat("not a tc_container file".into()))?;
        let codec = toyclone_codec();
        let mut part = Part::default();
        decode_part(&codec, CONTAINER, &d.layout, bytes, 0, &mut part)?;
        decode_part(
            &codec,
            IMAGE,
            &d.layout,
            bytes,
            image_base(&codec),
            &mut part,
        )?;
        part.unknown.sort_by_key(|e| e["offset"].as_u64());
        Ok(finish(d, bytes, part, Vec::new()))
    }

    fn build(&self, _spec: &Spec, parsed: &Parsed) -> Result<Vec<u8>> {
        Self::encode(&complete_doc(parsed)?)
    }

    fn import(&self, _spec: &Spec, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Self::encode(doc)
    }

    /// The container itself, and the image it embeds (regions of `tc_image`, offsets inside the image).
    fn views<'a>(&self, parsed: &'a Parsed) -> Result<Vec<View<'a>>> {
        let d = parsed.detected();
        let codec = toyclone_codec();
        let base = image_base(&codec);
        let size = layout_size(codec.spec, IMAGE, &d.layout)?;
        let bytes = parsed.bytes();
        let image = bytes.get(base..base + size).ok_or_else(|| {
            Error::parse(base, "tc_container.image", "the file ends inside the image")
        })?;
        Ok(vec![
            View {
                format: d.format.clone(),
                layout: d.layout.clone(),
                bytes: Cow::Borrowed(bytes),
                base: 0,
                replaces: None,
                note: None,
                derived: false,
                regions: None,
            },
            View {
                format: IMAGE.into(),
                layout: d.layout.clone(),
                bytes: Cow::Borrowed(image),
                base,
                replaces: spec_image_key(&codec, &d.layout),
                note: Some("offsets are relative to the embedded image".into()),
                derived: false,
                regions: None,
            },
        ])
    }
}

fn spec_image_key(codec: &Codec, layout: &str) -> Option<String> {
    codec
        .spec
        .regions_of(CONTAINER, layout)
        .find(|r| r.key.starts_with("tc_container.image"))
        .map(|r| r.key.clone())
}
