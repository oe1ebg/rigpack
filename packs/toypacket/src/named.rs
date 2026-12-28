//! The named file `tp_named` (`.tpn`): a header with its own magic and the model code, a fixed table of groups and
//! fixed members. A member names its group by position; the reference is declared with a `name_field` in
//! `fields.json` (schema 0.1.11), so an export shows each member's group as `{index, name}` and an import accepts the
//! index, the name or both (`rigpack_codec::names`). Every fact (offsets, record sizes, counts) comes from the spec.

use serde_json::{Map, Value};

use rigpack_codec::doc_schema::SchemaCtx;
use rigpack_codec::format::walker::At;
use rigpack_codec::format::{decoded_parse, Format};
use rigpack_codec::names;
use rigpack_codec::secrets::{self, Secrets};
use rigpack_codec::{Detected, Document, ImportOptions, Parsed};
use rigpack_spec::{Error, Region, Result, Spec};

use crate::image::LAYOUT;
use crate::{tp_codec, tp_spec, PACK_ID, RADIO};

/// Format key of the named file.
pub const NAMED: &str = "tp_named";
/// The magic of the named file.
pub const NAMED_MAGIC: &[u8] = b"TPNM";
const MODEL_AT: usize = 4;

/// The three parts of a named file: the record, the document section and the region that places it.
const PARTS: [(&str, &str, &str); 3] = [
    ("tp.named_header", "header", "tp_named.header"),
    ("tp.group", "groups", "tp_named.groups"),
    ("tp.member", "members", "tp_named.members"),
];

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

/// The named file `tp_named`.
pub struct TpNamed;

impl Format for TpNamed {
    fn key(&self) -> &'static str {
        NAMED
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        let spec = tp_spec();
        if !bytes.starts_with(NAMED_MAGIC) {
            return None;
        }
        let model = model_of(bytes)?;
        let layout = spec.format(NAMED)?.layout(LAYOUT)?;
        (layout.size == bytes.len()).then(|| {
            Detected::new(NAMED, LAYOUT, RADIO, bytes.len()).with_model(spec, model, MODEL_AT)
        })
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(NAMED_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = tp_codec();
        let spec = codec.spec;
        let mut sections = Map::new();
        for (rec, sec, key) in PARTS {
            let r = region(spec, key)?;
            let size = spec.record(rec).map_or(0, |x| x.size);
            let mut items = Vec::new();
            for i in 0..r.count.unwrap_or(1) {
                let start = r.offset + i * size;
                let chunk = bytes
                    .get(start..start + size)
                    .ok_or_else(|| Error::parse(start, key, "the file ends inside the region"))?;
                let mut m = Map::new();
                let raw = codec.decode_record(rec, chunk, At::new(start, key), &mut m)?;
                if let Some(f) = raw.first() {
                    return Err(Error::parse(
                        f.offset,
                        key,
                        format!("{}: the bytes are not a value of the field's type", f.field),
                    ));
                }
                if r.count.is_some() {
                    m.insert("index".into(), i.into());
                }
                items.push(Value::Object(m));
            }
            let value = if r.count.is_some() {
                Value::Array(items)
            } else {
                items.pop().unwrap_or(Value::Null)
            };
            sections.insert(sec.to_owned(), value);
        }
        // the pin is a secret: the document holds a redaction marker
        let mut secrets = Secrets::new();
        if let Some(h) = sections.get_mut("header") {
            secrets::redact_record(spec, "tp.named_header", h, "header", false, &mut secrets);
        }
        // a reference with a name_field exports as {index, name}
        let mut doc = Value::Object(sections);
        names::annotate(spec, &mut doc)?;
        let Value::Object(sections) = doc else {
            unreachable!("a map stays a map")
        };
        Ok(decoded_parse(
            d,
            bytes,
            PACK_ID,
            sections,
            Vec::new(),
            secrets,
        ))
    }

    fn import(&self, doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        let codec = tp_codec();
        let spec = codec.spec;
        // the references are resolved here too: `build` imports the exported document without the kit
        let mut doc = doc.clone();
        names::resolve(spec, &mut doc)?;
        let layout = spec
            .format(NAMED)
            .and_then(|f| f.layout(LAYOUT))
            .ok_or_else(|| Error::Spec("no layout of tp_named".into()))?;
        let mut buf = vec![0u8; layout.size];
        for (rec, sec, key) in PARTS {
            let r = region(spec, key)?;
            let size = spec.record(rec).map_or(0, |x| x.size);
            let node = doc
                .get(sec)
                .ok_or_else(|| Error::Document(format!("the document has no section {sec}")))?;
            let entries: Vec<&Value> = match r.count {
                None => vec![node],
                Some(n) => node
                    .as_array()
                    .filter(|a| a.len() == n)
                    .ok_or_else(|| {
                        Error::Document(format!("{sec}: expected a list of {n} entries"))
                    })?
                    .iter()
                    .collect(),
            };
            for (i, entry) in entries.into_iter().enumerate() {
                let at = r.offset + i * size;
                let opts = rigpack_codec::EncodeOptions::STRICT;
                if r.count.is_some() {
                    codec.encode_entry(rec, sec, i, entry, &mut buf, at, opts)?;
                } else {
                    codec.encode_record(rec, entry, &mut buf, at, opts)?;
                }
            }
        }
        Ok(buf)
    }
}
