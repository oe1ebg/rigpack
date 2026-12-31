//! The numbered file `tp_numbered` (`.tpq`): a header, one setting that holds the number of a place, and six places
//! numbered 1 to 6. The file stores no number: the place gives it. The document lists only the used places (a place of
//! zero bytes is empty), and the format gives each entry its number under the key `slot` (the `id_key` of the table,
//! ADR 0059). The label of a place is derived from its number: a parse reads it from the file, an import writes the
//! label of the number and takes no other. Every fact (offsets, sizes, counts, the range) comes from the spec; this
//! module only places the records.

use serde_json::{json, Map, Value};

use rigpack_codec::doc_schema::{self, Obj, SchemaCtx};
use rigpack_codec::format::walker::At;
use rigpack_codec::format::{decoded_parse, Format};
use rigpack_codec::secrets::Secrets;
use rigpack_codec::{Detected, Document, EncodeOptions, ImportOptions, Parsed};
use rigpack_spec::{Error, IdKey, Region, Result, Spec};

use crate::image::LAYOUT;
use crate::{tp_codec, tp_spec, PACK_ID, RADIO};

/// Format key of the numbered file.
pub const NUMBERED: &str = "tp_numbered";
/// The magic of the numbered file.
pub const NUMBERED_MAGIC: &[u8] = b"TPNQ";
const MODEL_AT: usize = 4;
const HEADER: &str = "tp.num_header";
const SETTINGS: &str = "tp.num_settings";
const PLACE: &str = "tp.num_place";
const TABLE: &str = "tp.numbered";
/// The document section of the list.
const SECTION: &str = "entries";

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

/// The `id_key` of the list.
fn id_key(spec: &Spec) -> Result<&IdKey> {
    spec.table(TABLE)
        .and_then(|t| t.id_key.as_ref())
        .ok_or_else(|| Error::Spec(format!("table {TABLE} has no id_key")))
}

/// The label of a place: derived from its number.
fn label_of(number: i64) -> String {
    format!("P{number:03}")
}

/// The numbered file `tp_numbered`.
pub struct TpNumbered;

impl Format for TpNumbered {
    fn key(&self) -> &'static str {
        NUMBERED
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<Value> {
        let k = id_key(ctx.spec)?;
        let mut sections = Obj::new();
        sections.insert_obj("header", doc_schema::record_obj(ctx, HEADER)?);
        // the settings are decoded into the document root: their doc_keys carry the section
        sections.merge(doc_schema::record_obj(ctx, SETTINGS)?);
        let mut entry = doc_schema::record_obj(ctx, PLACE)?;
        entry.insert(
            &k.key,
            json!({"type": "integer", "minimum": k.min, "maximum": k.max}),
            true,
        );
        sections.insert(
            SECTION,
            doc_schema::array_of(entry.schema(), k.size()),
            true,
        );
        doc_schema::document(ctx, self.key(), layout, sections, Vec::new())
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        let spec = tp_spec();
        if !bytes.starts_with(NUMBERED_MAGIC) {
            return None;
        }
        let model = model_of(bytes)?;
        let layout = spec.format(NUMBERED)?.layout(LAYOUT)?;
        (layout.size == bytes.len()).then(|| {
            Detected::new(NUMBERED, LAYOUT, RADIO, bytes.len()).with_model(spec, model, MODEL_AT)
        })
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(NUMBERED_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = tp_codec();
        let spec = codec.spec;
        let k = id_key(spec)?;
        let mut doc = Map::new();
        for (rec, key, root) in [
            (HEADER, "tp_numbered.header", false),
            (SETTINGS, "tp_numbered.settings", true),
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
        let r = region(spec, "tp_numbered.places")?;
        let size = spec.record(PLACE).map_or(0, |x| x.size);
        let mut entries = Vec::new();
        for (i, number) in k.numbers().enumerate().take(r.count.unwrap_or(1)) {
            let at = r.offset + i * size;
            let chunk = bytes
                .get(at..at + size)
                .ok_or_else(|| Error::parse(at, &r.key, "the file ends inside the region"))?;
            if chunk.iter().all(|b| *b == 0) {
                continue;
            }
            let mut m = Map::new();
            let raw = codec.decode_record(PLACE, chunk, At::new(at, &r.key), &mut m)?;
            if let Some(f) = raw.first() {
                return Err(Error::parse(
                    f.offset,
                    &r.key,
                    format!("{}: the bytes are not a value of the field's type", f.field),
                ));
            }
            m.insert(k.key.clone(), number.into());
            entries.push(Value::Object(m));
        }
        doc.insert(SECTION.into(), Value::Array(entries));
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
        let k = id_key(spec)?;
        let layout = spec
            .format(NUMBERED)
            .and_then(|f| f.layout(LAYOUT))
            .ok_or_else(|| Error::Spec("no layout of tp_numbered".into()))?;
        let mut buf = vec![0u8; layout.size];
        let header = doc
            .get("header")
            .ok_or_else(|| Error::Document("the document has no section header".into()))?;
        let r = region(spec, "tp_numbered.header")?;
        codec.encode_record(HEADER, header, &mut buf, r.offset, EncodeOptions::STRICT)?;
        let r = region(spec, "tp_numbered.settings")?;
        codec.encode_record(SETTINGS, doc, &mut buf, r.offset, EncodeOptions::STRICT)?;
        let r = region(spec, "tp_numbered.places")?;
        let size = spec.record(PLACE).map_or(0, |x| x.size);
        let entries = doc
            .get(SECTION)
            .and_then(Value::as_array)
            .ok_or_else(|| Error::Document(format!("{SECTION}: expected a list")))?;
        let mut seen = Vec::new();
        for (i, entry) in entries.iter().enumerate() {
            let number = entry.get(&k.key).and_then(Value::as_i64).ok_or_else(|| {
                Error::Document(format!("{SECTION}.{i}: the entry has no number"))
            })?;
            if !(k.min..=k.max).contains(&number) {
                return Err(Error::Document(format!(
                    "{SECTION}.{i}: the number is outside the range {} to {}",
                    k.min, k.max
                )));
            }
            if seen.contains(&number) {
                return Err(Error::Document(format!(
                    "{SECTION}.{i}: the number is used twice"
                )));
            }
            seen.push(number);
            // the label is derived from the number: a label in the document is not taken
            let mut e = entry.clone();
            e[&"label"] = Value::String(label_of(number));
            let at = r.offset + (number - k.min) as usize * size;
            codec.encode_entry(PLACE, SECTION, i, &e, &mut buf, at, EncodeOptions::STRICT)?;
        }
        Ok(buf)
    }
}
