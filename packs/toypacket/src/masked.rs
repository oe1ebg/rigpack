//! The masked file `tp_masked` (`.tpk`, schema 0.1.13, ADR 0033 WP5): a header with its own magic and the model code,
//! then a settings record with a text setting and a secret that the file stores masked. Each masked field has a seed
//! field beside it (`xor_lcg32` with 4 bytes for the text, `xor_repeat` with 2 bytes for the secret). Everything is
//! made up. Every fact (offsets, sizes, masks) comes from the spec; this module only places the records.
//!
//! The plain document leaves the seeds out; the lossless document keeps them as hex (`settings.callsign_seed`,
//! `settings.passcode_seed`), so `parse -> build` and the lossless round trip give the file back. An import without a
//! stored seed draws a fresh one from the kit's seed source; without a source it is refused.

use serde_json::{Map, Value};

use rigpack_codec::doc_schema::SchemaCtx;
use rigpack_codec::format::walker::At;
use rigpack_codec::format::{decoded_parse, Format};
use rigpack_codec::mask::{self, SeedSource};
use rigpack_codec::secrets::{self, Secrets};
use rigpack_codec::{Detected, Document, EncodeOptions, ImportOptions, Parsed};
use rigpack_spec::{Error, Result};

use crate::image::LAYOUT;
use crate::{tp_codec, tp_spec, PACK_ID, RADIO};

/// Format key of the masked file.
pub const MASKED: &str = "tp_masked";
/// The magic of the masked file.
pub const MASKED_MAGIC: &[u8] = b"TPMK";
const MODEL_AT: usize = 4;
const HEADER: &str = "tp.masked_header";
const SETTINGS: &str = "tp.masked_settings";
const HEADER_REGION: &str = "tp_masked.header";
const SETTINGS_REGION: &str = "tp_masked.settings";

fn model_of(bytes: &[u8]) -> Option<&str> {
    let s = bytes.get(MODEL_AT..MODEL_AT + 4)?;
    s.iter()
        .all(|b| (0x21..0x7F).contains(b))
        .then(|| std::str::from_utf8(s).ok())
        .flatten()
}

/// The masked file `tp_masked`.
pub struct TpMasked;

impl Format for TpMasked {
    fn key(&self) -> &'static str {
        MASKED
    }

    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<serde_json::Value> {
        crate::image::document_schema(ctx, self.key(), layout)
    }

    fn detect(&self, bytes: &[u8]) -> Option<Detected> {
        let spec = tp_spec();
        if !bytes.starts_with(MASKED_MAGIC) {
            return None;
        }
        let model = model_of(bytes)?;
        let layout = spec.format(MASKED)?.layout(LAYOUT)?;
        (layout.size == bytes.len()).then(|| {
            Detected::new(MASKED, LAYOUT, RADIO, bytes.len()).with_model(spec, model, MODEL_AT)
        })
    }

    fn identify_loose(&self, bytes: &[u8]) -> bool {
        bytes.starts_with(MASKED_MAGIC)
    }

    fn parse(&self, d: Detected, bytes: &[u8]) -> Result<Parsed> {
        let codec = tp_codec();
        let spec = codec.spec;
        let mut sections = Map::new();
        let mut extra = Vec::new();
        let mut secrets = Secrets::new();
        for (rec, sec, key) in [
            (HEADER, "header", HEADER_REGION),
            (SETTINGS, "settings", SETTINGS_REGION),
        ] {
            let r = spec
                .region(key)
                .ok_or_else(|| Error::Spec(format!("unknown region {key}")))?;
            let chunk = bytes
                .get(r.offset..r.offset + r.size)
                .ok_or_else(|| Error::parse(r.offset, key, "the file ends inside the region"))?;
            let mut m = Map::new();
            let raw = codec.decode_record(rec, chunk, At::new(r.offset, key), &mut m)?;
            if let Some(f) = raw.first() {
                return Err(Error::parse(
                    f.offset,
                    key,
                    format!("{}: the bytes are not a value of the field's type", f.field),
                ));
            }
            let mut entry = Value::Object(m);
            // the plain document leaves the seeds out, the lossless document keeps them
            mask::take_seeds(spec, rec, &mut entry, sec, &mut extra);
            secrets::redact_record(spec, rec, &mut entry, sec, false, &mut secrets);
            sections.insert(sec.to_owned(), entry);
        }
        Ok(decoded_parse(d, bytes, PACK_ID, sections, extra, secrets))
    }

    fn import(&self, doc: &Document, options: &ImportOptions) -> Result<Vec<u8>> {
        self.import_with_seeds(doc, options, None)
    }

    fn import_with_seeds(
        &self,
        doc: &Document,
        _options: &ImportOptions,
        seeds: Option<&dyn SeedSource>,
    ) -> Result<Vec<u8>> {
        let codec = tp_codec();
        let spec = codec.spec;
        let layout = spec
            .format(MASKED)
            .and_then(|f| f.layout(LAYOUT))
            .ok_or_else(|| Error::Spec("no layout of tp_masked".into()))?;
        let mut buf = vec![0u8; layout.size];
        for (rec, sec, key) in [
            (HEADER, "header", HEADER_REGION),
            (SETTINGS, "settings", SETTINGS_REGION),
        ] {
            let r = spec
                .region(key)
                .ok_or_else(|| Error::Spec(format!("unknown region {key}")))?;
            let mut entry = doc
                .get(sec)
                .cloned()
                .ok_or_else(|| Error::Document(format!("the document has no section {sec}")))?;
            mask::prepare_record(spec, MASKED, rec, &mut entry, seeds)?;
            codec.encode_record(rec, &entry, &mut buf, r.offset, EncodeOptions::STRICT)?;
        }
        Ok(buf)
    }
}
