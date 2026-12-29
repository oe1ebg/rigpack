//! The two file formats of toyclone: `tc_image` (the raw image) and `tc_container` (`.tcx`: a header, a blob, the
//! image and a u16 sum). Detection is by content only: a magic, then the model code, which selects the layout.

use std::borrow::Cow;

use serde_json::{Map, Value};

use rigpack_codec::check::{codes, CanonicalRange, CheckRule, Ctx, Finding, Severity};
use rigpack_codec::doc_schema::SchemaCtx;
use rigpack_codec::dump::View;
use rigpack_codec::format::container::{apply_container_fields, verify_checksums};
use rigpack_codec::format::copies::{
    apply_kept, copy_differences, derive, kept_to_value, kept_values, link_differences,
};
use rigpack_codec::format::walker::{At, Codec, EncodeOptions};
use rigpack_codec::format::{apply_copies, decoded_parse, Format};
use rigpack_codec::notes::{code, Note};
use rigpack_codec::{
    Detected, Document, ExportOptions, ImportOptions, PackOptions, Parsed, SeedSource,
};
use rigpack_spec::{Error, Layout, Result, Spec};

use crate::image::{decode_part, encode_part, encode_unknown, Part};
use crate::{toyclone_codec, toyclone_spec, PACK_ID, RADIO};

/// Format key of the raw image.
pub const IMAGE: &str = "tc_image";
/// Format key of the container.
pub const CONTAINER: &str = "tc_container";
/// Format key of the banner file (`.tcb`).
pub const BANNER: &str = "tc_banner";
/// Format key of the linked file (`.tcl`).
pub const LINKED: &str = "tc_linked";
/// Format key of the zones file (`.tcz`): a region code that chooses the coding of the values behind it.
pub const ZONES: &str = "tc_zones";
const ZONES_MAGIC: &[u8] = b"TCZN";
/// Offset of the model code in the zones file.
pub const ZONES_MODEL_AT: usize = 4;
const LINKED_MAGIC: &[u8] = b"TCLK";
/// Offset of the model code in the linked file.
pub const LINKED_MODEL_AT: usize = 4;
pub(crate) const IMAGE_MAGIC: &[u8] = b"TCIM";
const BANNER_MAGIC: &[u8] = b"TCBN";
/// Offset of the model code in the banner file (inside the embedded image).
pub const BANNER_MODEL_AT: usize = 18;
const CONTAINER_MAGIC: &[u8] = b"TOYC";
/// Offset of the model code in the image and in the container.
pub const IMAGE_MODEL_AT: usize = 4;
pub const CONTAINER_MODEL_AT: usize = 6;

/// Offset of the state marker byte in the container (the field `tc.container_info.state`, the enum `tc_container_state`).
pub const CONTAINER_STATE_AT: usize = 24;

/// The stored value of the state `radio_read` of the enum `tc_container_state`.
pub const STATE_RADIO_READ: u8 = 1;

/// The printable-ASCII model code at `at`, if the bytes hold one.
pub(crate) fn model_at(bytes: &[u8], at: usize) -> Option<&str> {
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
        BANNER => (BANNER_MAGIC, BANNER_MODEL_AT),
        LINKED => (LINKED_MAGIC, LINKED_MODEL_AT),
        ZONES => (ZONES_MAGIC, ZONES_MODEL_AT),
        crate::notes_file::NOTES => (b"TCNT".as_slice(), crate::notes_file::NOTES_MODEL_AT),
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

/// The parse result of a part: the envelope and the sections of the part.
pub(crate) fn parsed_part(d: Detected, bytes: &[u8], part: Part) -> Parsed {
    let mut extra = part.extra;
    if !part.unknown.is_empty() {
        extra.push(("unknown_hex".into(), Value::Array(part.unknown)));
    }
    decoded_parse(d, bytes, PACK_ID, part.doc, extra, part.secrets)
}

pub(crate) fn layout_name(doc: &Value) -> Result<&str> {
    doc.get("layout")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Document("the document has no layout".into()))
}

pub(crate) fn layout_size(spec: &Spec, format: &str, layout: &str) -> Result<usize> {
    spec.format(format)
        .and_then(|f| f.layout(layout))
        .map(|l| l.size)
        .ok_or_else(|| {
            Error::Document(format!(
                "layout: the layout is not one of the layouts of {format}"
            ))
        })
}

// ---------------------------------------------------------------------------------------------- the image

/// The raw image `tc_image`.
pub struct TcImage;

impl TcImage {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let layout = layout_name(doc)?;
        let mut buf = vec![0u8; layout_size(codec.spec, IMAGE, layout)?];
        encode_part(&codec, IMAGE, layout, "", doc, &mut buf, 0)?;
        encode_unknown(doc, &mut buf)?;
        apply_copies(codec.spec, IMAGE, layout, &mut buf)?;
        Ok(buf)
    }
}

impl Format for TcImage {
    fn key(&self) -> &'static str {
        IMAGE
    }

    fn export_with_options(
        &self,
        parsed: &Parsed,
        export: ExportOptions,
        options: &PackOptions,
    ) -> Result<Document> {
        crate::region::export(parsed, export, options)
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(IMAGE, IMAGE_MAGIC, IMAGE_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(IMAGE_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = toyclone_codec();
        let mut part = Part::default();
        decode_part(&codec, IMAGE, &d.layout, "", bytes, 0, &mut part)?;
        Ok(parsed_part(d, bytes, part))
    }

    fn import(&self, doc: &Document, options: &ImportOptions) -> Result<Vec<u8>> {
        crate::region::check(doc, &options.options)?;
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
        encode_part(&codec, CONTAINER, layout, "", doc, &mut buf, 0)?;
        let base = image_base(&codec);
        encode_part(&codec, IMAGE, layout, "", doc, &mut buf, base)?;
        encode_unknown(doc, &mut buf)?;
        apply_copies(codec.spec, IMAGE, layout, &mut buf[base..])?;
        // the mirror of the image settings (a copy across the embedded format), after the image is complete
        apply_copies(codec.spec, CONTAINER, layout, &mut buf)?;
        // the load length is a fact of the layout: written from the spec, whatever the document holds
        apply_container_fields(&codec, CONTAINER, layout, &mut buf)?;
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

    fn export_with_options(
        &self,
        parsed: &Parsed,
        export: ExportOptions,
        options: &PackOptions,
    ) -> Result<Document> {
        crate::region::export(parsed, export, options)
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(CONTAINER, CONTAINER_MAGIC, CONTAINER_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(CONTAINER_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = toyclone_codec();
        let mut part = Part::default();
        decode_part(&codec, CONTAINER, &d.layout, "", bytes, 0, &mut part)?;
        decode_part(
            &codec,
            IMAGE,
            &d.layout,
            "",
            bytes,
            image_base(&codec),
            &mut part,
        )?;
        part.unknown.sort_by_key(|e| e["offset"].as_u64());
        Ok(parsed_part(d, bytes, part))
    }

    fn import(&self, doc: &Document, options: &ImportOptions) -> Result<Vec<u8>> {
        crate::region::check(doc, &options.options)?;
        Self::encode(doc)
    }

    /// The import, and a `rewritten` note when the load length of the document is not the one the build writes (the
    /// size of the embedded image, ADR 0050).
    fn import_with_notes(
        &self,
        doc: &Document,
        options: &ImportOptions,
        _seeds: Option<&dyn SeedSource>,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        let bytes = self.import(doc, options)?;
        let mut notes = Vec::new();
        let stored = doc.pointer("/container/load_len").filter(|v| v.is_number());
        if let (Some(stored), Some(d)) = (stored, self.detect(&bytes)) {
            let built = self.parse(d, &bytes)?.export(ExportOptions::default())?;
            if let Some(written) = built.pointer("/container/load_len") {
                if written != stored {
                    notes.push(Note::new(
                        code::REWRITTEN,
                        "container.load_len",
                        stored.clone(),
                        written.clone(),
                        format!(
                            "container.load_len: the document holds {stored}, the build writes {written}"
                        ),
                    ));
                }
            }
        }
        Ok((bytes, notes))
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

// ---------------------------------------------------------------------------------------------- the banner file

/// The two records of the banner part of a `tc_banner` file and the regions that place them.
const BANNER_PARTS: [(&str, &str); 2] = [
    ("tc.banner", "tc_banner.banner"),
    ("tc.banner_values", "tc_banner.values"),
];

/// Offset of the embedded image in the banner file (the offset of the region `tc_banner.image`).
pub fn banner_image_base(codec: &Codec) -> usize {
    codec.spec.region("tc_banner.image").map_or(0, |r| r.offset)
}

/// The banner file `tc_banner` (`.tcb`): a text banner with a CRC-32 in hex, a record with a half-step value and a
/// zero-special value, then the image verbatim.
pub struct TcBanner;

impl TcBanner {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let layout = layout_name(doc)?;
        let mut buf = vec![0u8; layout_size(codec.spec, BANNER, layout)?];
        let base = banner_image_base(&codec);
        encode_part(&codec, IMAGE, layout, "", doc, &mut buf, base)?;
        let banner = doc
            .get("banner")
            .ok_or_else(|| Error::Document("the document has no section banner".into()))?;
        for (record, region) in BANNER_PARTS {
            let r = codec
                .spec
                .region(region)
                .ok_or_else(|| Error::Spec(format!("unknown region {region}")))?;
            codec.encode_record(record, banner, &mut buf, r.offset, EncodeOptions::STRICT)?;
        }
        encode_unknown(doc, &mut buf)?;
        apply_copies(codec.spec, IMAGE, layout, &mut buf[base..])?;
        // the CRC-32 text is a fact of the spec: the codec writes it
        apply_container_fields(&codec, BANNER, layout, &mut buf)?;
        Ok(buf)
    }
}

impl Format for TcBanner {
    fn key(&self) -> &'static str {
        BANNER
    }

    fn export_with_options(
        &self,
        parsed: &Parsed,
        export: ExportOptions,
        options: &PackOptions,
    ) -> Result<Document> {
        crate::region::export(parsed, export, options)
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(BANNER, BANNER_MAGIC, BANNER_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(BANNER_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = toyclone_codec();
        let spec = codec.spec;
        if let Some(m) = verify_checksums(spec, BANNER, &d.layout, bytes)? {
            return Err(Error::parse(
                m.offset,
                &m.region,
                "the banner text does not match the file",
            ));
        }
        let mut part = Part::default();
        decode_part(
            &codec,
            IMAGE,
            &d.layout,
            "",
            bytes,
            banner_image_base(&codec),
            &mut part,
        )?;
        let mut banner = Map::new();
        for (record, region) in BANNER_PARTS {
            let r = spec
                .region(region)
                .ok_or_else(|| Error::Spec(format!("unknown region {region}")))?;
            let chunk = bytes
                .get(r.offset..r.offset + r.size)
                .ok_or_else(|| Error::parse(r.offset, region, "the file ends inside the region"))?;
            let raw = codec.decode_record(record, chunk, At::new(r.offset, region), &mut banner)?;
            if let Some(f) = raw.first() {
                return Err(Error::parse(
                    f.offset,
                    region,
                    format!("{}: the bytes are not a value of the field's type", f.field),
                ));
            }
        }
        part.doc.insert("banner".into(), Value::Object(banner));
        part.unknown.sort_by_key(|e| e["offset"].as_u64());
        Ok(parsed_part(d, bytes, part))
    }

    fn import(&self, doc: &Document, options: &ImportOptions) -> Result<Vec<u8>> {
        crate::region::check(doc, &options.options)?;
        Self::encode(doc)
    }

    /// The banner file itself, and the image it embeds (regions of `tc_image`, offsets inside the image).
    fn views<'a>(&self, parsed: &'a Parsed) -> Result<Vec<View<'a>>> {
        let d = parsed.detected();
        let codec = toyclone_codec();
        let base = banner_image_base(&codec);
        let size = layout_size(codec.spec, IMAGE, &d.layout)?;
        let bytes = parsed.bytes();
        let image = bytes.get(base..base + size).ok_or_else(|| {
            Error::parse(base, "tc_banner.image", "the file ends inside the image")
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
                replaces: codec
                    .spec
                    .regions_of(BANNER, &d.layout)
                    .find(|r| r.key.starts_with("tc_banner.image"))
                    .map(|r| r.key.clone()),
                note: Some("offsets are relative to the embedded image".into()),
                derived: false,
                regions: None,
            },
        ])
    }
}

/// Rule `tc_banner`: the banner text of a banner file against the CRC-32 that the spec declares (a structure
/// finding at the banner text).
pub struct TcBannerRule;

impl CheckRule for TcBannerRule {
    fn key(&self) -> &'static str {
        "tc_banner"
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &[BANNER]
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        match verify_checksums(ctx.spec, BANNER, &d.layout, ctx.bytes) {
            Ok(Some(m)) => vec![ctx.emit(
                "tc_banner",
                (codes::STRUCTURE, Severity::Error),
                Some(m.offset),
                &m.region,
                "the banner text does not match the file",
            )],
            _ => Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------------------------- the linked file

/// The linked file `tc_linked` (`.tcl`): a word pair stored twice (the copy is authoritative, byte order reversed), a
/// block with a prefix copy, slots with a ring and a self index, and the first characters of each slot label. The
/// model TC1A regenerates the links of the slots; TC1B keeps them as stored.
pub struct TcLinked;

fn model_of(doc: &Value) -> Result<&str> {
    doc.get("header")
        .and_then(|h| h.get("model"))
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Document("the document has no header.model".into()))
}

/// The padding of the note of a linked file (the text after the first four bytes of the block, which the block head
/// stores again): the run of spaces and zero bytes at the end of the block, as the byte range `start..end`. `None`
/// when the block has no such run. The text may end in spaces or in zero bytes; a build writes spaces (ADR 0050).
fn note_padding(codec: &Codec, bytes: &[u8]) -> Option<(usize, usize)> {
    let r = codec.spec.region("tc_linked.block")?;
    let (from, to) = (r.offset + 4, r.offset + r.size);
    let tail = bytes.get(from..to)?;
    let text = tail
        .iter()
        .rposition(|&c| c != 0 && c != b' ')
        .map_or(0, |p| p + 1);
    (text < tail.len()).then_some((from + text, to))
}

impl TcLinked {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let layout = layout_name(doc)?;
        let model = model_of(doc)?;
        let mut buf = vec![0u8; layout_size(codec.spec, LINKED, layout)?];
        encode_part(&codec, LINKED, layout, model, doc, &mut buf, 0)?;
        encode_unknown(doc, &mut buf)?;
        // every derived value is written from the document, then what a lossless document kept is put back
        derive(&codec, LINKED, layout, model, &mut buf, 0, false)?;
        apply_kept(codec.spec, &mut buf, 0, doc.get("stored_derived"))?;
        Ok(buf)
    }
}

impl Format for TcLinked {
    fn key(&self) -> &'static str {
        LINKED
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(LINKED, LINKED_MAGIC, LINKED_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(LINKED_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = toyclone_codec();
        let model = d.model.clone().unwrap_or_default();
        // the padding of the note may be zero bytes: both spellings parse as the same text
        let mut spaced = bytes.to_vec();
        if let Some((a, b)) = note_padding(&codec, bytes) {
            spaced[a..b].fill(b' ');
        }
        let mut part = Part::default();
        decode_part(&codec, LINKED, &d.layout, &model, &spaced, 0, &mut part)?;
        let kept = kept_values(&codec, LINKED, &d.layout, &model, &spaced, 0)?;
        if !kept.is_empty() {
            part.extra
                .push(("stored_derived".into(), kept_to_value(&kept)));
        }
        Ok(parsed_part(d, bytes, part))
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Self::encode(doc)
    }

    fn canonical_ranges(&self, parsed: &Parsed) -> Vec<CanonicalRange> {
        note_padding(&toyclone_codec(), parsed.bytes())
            .map(|(a, b)| {
                CanonicalRange::new(
                    a,
                    b,
                    "tc_linked.block: the padding of the note is written as spaces",
                )
            })
            .into_iter()
            .collect()
    }
}

/// Rule `tc_linked_copy`: a copy (or first-characters field) of a linked file that differs from its authoritative side.
pub struct TcLinkedCopy;

impl CheckRule for TcLinkedCopy {
    fn key(&self) -> &'static str {
        "tc_linked_copy"
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &[LINKED]
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        let model = d.model.as_deref().unwrap_or_default();
        copy_differences(&ctx.codec, LINKED, &d.layout, model, ctx.bytes, 0)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(region, at)| {
                ctx.finding(
                    "tc_linked_copy",
                    Some(at),
                    &region,
                    "differs from its authoritative side",
                )
            })
            .collect()
    }
}

/// Rule `tc_links`: a stored ring or self-index value that differs from the regenerated one (a model that
/// regenerates only).
pub struct TcLinks;

impl CheckRule for TcLinks {
    fn key(&self) -> &'static str {
        "tc_links"
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &[LINKED]
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        let model = d.model.as_deref().unwrap_or_default();
        link_differences(&ctx.codec, LINKED, &d.layout, model, ctx.bytes, 0)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(region, at)| {
                ctx.finding(
                    "tc_links",
                    Some(at),
                    &region,
                    "differs from the regenerated value",
                )
            })
            .collect()
    }
}

// ---------------------------------------------------------------------------------------------- the zones file

/// The zones file `tc_zones` (`.tcz`): a header with a region code, then three zones whose band and levels are coded
/// by the region code (`value_select`: names, a plain offset, or names behind an offset).
pub struct TcZones;

impl TcZones {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let layout = layout_name(doc)?;
        let mut buf = vec![0u8; layout_size(codec.spec, ZONES, layout)?];
        encode_part(&codec, ZONES, layout, "", doc, &mut buf, 0)?;
        encode_unknown(doc, &mut buf)?;
        Ok(buf)
    }
}

impl Format for TcZones {
    fn key(&self) -> &'static str {
        ZONES
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        detect_in(ZONES, ZONES_MAGIC, ZONES_MODEL_AT, bytes)
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(ZONES_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = toyclone_codec();
        let mut part = Part::default();
        decode_part(&codec, ZONES, &d.layout, "", bytes, 0, &mut part)?;
        Ok(parsed_part(d, bytes, part))
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Self::encode(doc)
    }
}
