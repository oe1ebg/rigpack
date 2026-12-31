//! The dual file `tp_dual` (`.tpd`): a header, a settings record whose fields have a prefixed or grouped doc_key, four
//! rows of one record and, in a second region, that record once more (a home row). The settings record is decoded into
//! the document root: the doc_key of each field begins with `settings` (`settings.squelch`, `settings.audio.level`), so
//! the settings edit functions name the settings `squelch` and `audio.level`. The list of rows has no capacity of its
//! own, because a second region stores its record with another count (ADR 0057). Every fact (offsets, sizes, counts)
//! comes from the spec; this module only places the records.
//!
//! A row whose last byte is 0xFF is an empty place and no entry of the document. A build writes an empty place as three
//! zero bytes and 0xFF, and refuses more rows than the region holds.

use serde_json::{Map, Value};

use rigpack_codec::doc_schema::{self, Obj, SchemaCtx};
use rigpack_codec::format::walker::At;
use rigpack_codec::format::{decoded_parse, Format};
use rigpack_codec::secrets::Secrets;
use rigpack_codec::{Detected, Document, EncodeOptions, ImportOptions, Parsed};
use rigpack_spec::{Error, Region, Result, Spec};

use crate::image::LAYOUT;
use crate::{tp_codec, tp_spec, PACK_ID, RADIO};

/// Format key of the dual file.
pub const DUAL: &str = "tp_dual";
/// The magic of the dual file.
pub const DUAL_MAGIC: &[u8] = b"TPDL";
const MODEL_AT: usize = 4;
const HEADER: &str = "tp.dual_header";
const SETTINGS: &str = "tp.dual_settings";
const ROW: &str = "tp.dual_row";
/// The byte of a row that marks an empty place.
const EMPTY: u8 = 0xFF;

fn region<'a>(spec: &'a Spec, key: &str) -> Result<&'a Region> {
    spec.region(key)
        .ok_or_else(|| Error::Spec(format!("unknown region {key}")))
}

fn model_of(bytes: &[u8]) -> Option<&str> {
    let s = bytes.get(MODEL_AT..MODEL_AT + 4)?;
    s.iter()
        .all(|b| (0x21..0x7F).contains(b))
        .then(|| std::str::from_utf8(s).ok())
        .flatten()
}

/// The dual file `tp_dual`.
pub struct TpDual;

impl TpDual {
    /// The entries of a region of rows: the places that are not empty.
    fn entries(bytes: &[u8], r: &Region, size: usize) -> Result<Vec<Value>> {
        let codec = tp_codec();
        let mut out = Vec::new();
        for i in 0..r.count.unwrap_or(1) {
            let at = r.offset + i * size;
            let chunk = bytes
                .get(at..at + size)
                .ok_or_else(|| Error::parse(at, &r.key, "the file ends inside the region"))?;
            if chunk.last() == Some(&EMPTY) {
                continue;
            }
            let mut m = Map::new();
            let raw = codec.decode_record(ROW, chunk, At::new(at, &r.key), &mut m)?;
            if let Some(f) = raw.first() {
                return Err(Error::parse(
                    f.offset,
                    &r.key,
                    format!("{}: the bytes are not a value of the field's type", f.field),
                ));
            }
            m.insert("index".into(), out.len().into());
            out.push(Value::Object(m));
        }
        Ok(out)
    }

    /// Write the entries of a region of rows; the places after the last entry are empty.
    fn put(doc: &Document, section: &str, r: &Region, size: usize, buf: &mut [u8]) -> Result<()> {
        let codec = tp_codec();
        let max = r.count.unwrap_or(1);
        let rows = doc
            .get(section)
            .and_then(Value::as_array)
            .filter(|a| a.len() <= max)
            .ok_or_else(|| {
                Error::Document(format!(
                    "{section}: expected a list of at most {max} entries"
                ))
            })?;
        for (i, row) in rows.iter().enumerate() {
            let at = r.offset + i * size;
            codec.encode_entry(ROW, section, i, row, buf, at, EncodeOptions::STRICT)?;
        }
        for i in rows.len()..max {
            buf[r.offset + i * size + size - 1] = EMPTY;
        }
        Ok(())
    }
}

impl Format for TpDual {
    fn key(&self) -> &'static str {
        DUAL
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<Value> {
        let mut sections = Obj::new();
        sections.insert_obj("header", doc_schema::record_obj(ctx, HEADER)?);
        // the settings are decoded into the document root: their doc_keys carry the section
        sections.merge(doc_schema::record_obj(ctx, SETTINGS)?);
        for (section, key) in [("rows", "tp_dual.rows"), ("home", "tp_dual.home")] {
            let n = region(ctx.spec, key)?.count.unwrap_or(1);
            let mut row = doc_schema::record_obj(ctx, ROW)?;
            row.insert("index", doc_schema::count_schema(), true);
            sections.insert(section, doc_schema::array_of(row.schema(), n), true);
        }
        doc_schema::document(ctx, self.key(), layout, sections, Vec::new())
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        let spec = tp_spec();
        if !bytes.starts_with(DUAL_MAGIC) {
            return None;
        }
        let model = model_of(bytes)?;
        let layout = spec.format(DUAL)?.layout(LAYOUT)?;
        (layout.size == bytes.len()).then(|| {
            Detected::new(DUAL, LAYOUT, RADIO, bytes.len()).with_model(spec, model, MODEL_AT)
        })
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(DUAL_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = tp_codec();
        let spec = codec.spec;
        let size = spec.record(ROW).map_or(0, |x| x.size);
        let mut doc = Map::new();
        for (rec, key, root) in [
            (HEADER, "tp_dual.header", false),
            (SETTINGS, "tp_dual.settings", true),
        ] {
            let r = region(spec, key)?;
            let chunk = bytes
                .get(r.offset..r.offset + r.size)
                .ok_or_else(|| Error::parse(r.offset, key, "the file ends inside the region"))?;
            let mut m = Map::new();
            let target = if root { &mut doc } else { &mut m };
            let raw = codec.decode_record(rec, chunk, At::new(r.offset, key), target)?;
            if let Some(f) = raw.first() {
                return Err(Error::parse(
                    f.offset,
                    key,
                    format!("{}: the bytes are not a value of the field's type", f.field),
                ));
            }
            if !root {
                doc.insert("header".into(), Value::Object(m));
            }
        }
        for (section, key) in [("rows", "tp_dual.rows"), ("home", "tp_dual.home")] {
            let items = Self::entries(bytes, region(spec, key)?, size)?;
            doc.insert(section.into(), Value::Array(items));
        }
        Ok(decoded_parse(
            d,
            bytes,
            PACK_ID,
            doc,
            Vec::new(),
            Secrets::new(),
        ))
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        let codec = tp_codec();
        let spec = codec.spec;
        let layout = spec
            .format(DUAL)
            .and_then(|f| f.layout(LAYOUT))
            .ok_or_else(|| Error::Spec("no layout of tp_dual".into()))?;
        let mut buf = vec![0u8; layout.size];
        let size = spec.record(ROW).map_or(0, |x| x.size);
        let header = doc
            .get("header")
            .ok_or_else(|| Error::Document("the document has no section header".into()))?;
        let r = region(spec, "tp_dual.header")?;
        codec.encode_record(HEADER, header, &mut buf, r.offset, EncodeOptions::STRICT)?;
        let r = region(spec, "tp_dual.settings")?;
        codec.encode_record(SETTINGS, doc, &mut buf, r.offset, EncodeOptions::STRICT)?;
        for (section, key) in [("rows", "tp_dual.rows"), ("home", "tp_dual.home")] {
            Self::put(doc, section, region(spec, key)?, size, &mut buf)?;
        }
        Ok(buf)
    }
}
