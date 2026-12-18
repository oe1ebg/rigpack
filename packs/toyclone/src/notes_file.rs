//! The notes file `tc_notes` (`.tcn`): a header with its own magic and the model code, the image verbatim, then a
//! file-only table of notes keyed by slot (schema 0.1.11). The table is declared by the attribute `tc.note` in
//! `fields.json`; the codec module `rigpack_codec::attributes` reads and writes it, so the file grows and shrinks with
//! the notes while the embedded image never changes.

use std::borrow::Cow;

use serde_json::Value;

use rigpack_codec::attributes;
use rigpack_codec::doc_schema::SchemaCtx;
use rigpack_codec::dump::View;
use rigpack_codec::format::{apply_copies, Format};
use rigpack_codec::{Detected, Document, ExportOptions, ImportOptions, PackOptions, Parsed};
use rigpack_spec::{AttributeDef, Error, Result, Spec};

use crate::formats::{
    layout_name, layout_size, model_at, parsed_part, resolve_layout, IMAGE, IMAGE_MAGIC,
};
use crate::image::{decode_part, encode_part, encode_unknown, Part};
use crate::{toyclone_codec, toyclone_spec, RADIO};

/// Format key of the notes file.
pub const NOTES: &str = "tc_notes";
const NOTES_MAGIC: &[u8] = b"TCNT";
/// Offset of the model code in the notes file.
pub const NOTES_MODEL_AT: usize = 4;
/// Key of the attribute that declares the notes table.
pub const NOTES_ATTRIBUTE: &str = "tc.note";

fn attribute(spec: &Spec) -> Result<&AttributeDef> {
    spec.attribute(NOTES_ATTRIBUTE)
        .ok_or_else(|| Error::Spec(format!("unknown attribute {NOTES_ATTRIBUTE}")))
}

/// Offset of the embedded image in the notes file (the offset of the region `tc_notes.image`).
pub fn notes_image_base(spec: &Spec) -> usize {
    spec.region("tc_notes.image").map_or(0, |r| r.offset)
}

/// The notes file `tc_notes` (`.tcn`).
pub struct TcNotes;

impl TcNotes {
    fn encode(doc: &Value) -> Result<Vec<u8>> {
        let codec = toyclone_codec();
        let spec = codec.spec;
        let layout = layout_name(doc)?;
        let mut buf = vec![0u8; layout_size(spec, NOTES, layout)?];
        encode_part(&codec, NOTES, layout, "", doc, &mut buf, 0)?;
        let base = notes_image_base(spec);
        encode_part(&codec, IMAGE, layout, "", doc, &mut buf, base)?;
        encode_unknown(doc, &mut buf)?;
        apply_copies(spec, IMAGE, layout, &mut buf[base..])?;
        buf.extend(attributes::encode(spec, attribute(spec)?, doc)?);
        Ok(buf)
    }
}

impl Format for TcNotes {
    fn key(&self) -> &'static str {
        NOTES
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
        let spec = toyclone_spec();
        if !bytes.starts_with(NOTES_MAGIC) {
            return None;
        }
        let model = model_at(bytes, NOTES_MODEL_AT)?;
        let layout = resolve_layout(spec, NOTES, model, bytes.len())?;
        let base = notes_image_base(spec);
        if bytes.len() < layout.size || !bytes.get(base..)?.starts_with(IMAGE_MAGIC) {
            return None;
        }
        // the notes table must end exactly where the file ends
        let (_, end) = attributes::decode(spec, attribute(spec).ok()?, bytes, layout.size).ok()?;
        (end == bytes.len()).then(|| {
            Detected::new(NOTES, &layout.name, RADIO, bytes.len()).with_model(
                spec,
                model,
                NOTES_MODEL_AT,
            )
        })
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(NOTES_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = toyclone_codec();
        let spec = codec.spec;
        let mut part = Part::default();
        decode_part(&codec, NOTES, &d.layout, "", bytes, 0, &mut part)?;
        decode_part(
            &codec,
            IMAGE,
            &d.layout,
            "",
            bytes,
            notes_image_base(spec),
            &mut part,
        )?;
        part.unknown.sort_by_key(|e| e["offset"].as_u64());
        let a = attribute(spec)?;
        let start = layout_size(spec, NOTES, &d.layout)?;
        let (entries, _) = attributes::decode(spec, a, bytes, start)?;
        part.doc.insert(a.doc_key.clone(), Value::Array(entries));
        Ok(parsed_part(d, bytes, part))
    }

    fn import(&self, doc: &Document, options: &ImportOptions) -> Result<Vec<u8>> {
        crate::region::check(doc, &options.options)?;
        Self::encode(doc)
    }

    /// The notes file itself, and the image it embeds (regions of `tc_image`, offsets inside the image).
    fn views<'a>(&self, parsed: &'a Parsed) -> Result<Vec<View<'a>>> {
        let d = parsed.detected();
        let spec = toyclone_spec();
        let base = notes_image_base(spec);
        let size = layout_size(spec, IMAGE, &d.layout)?;
        let bytes = parsed.bytes();
        let image = bytes.get(base..base + size).ok_or_else(|| {
            Error::parse(base, "tc_notes.image", "the file ends inside the image")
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
                replaces: Some("tc_notes.image".into()),
                note: Some("offsets are relative to the embedded image".into()),
                derived: false,
                regions: None,
            },
        ])
    }
}
