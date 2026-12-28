//! The part of the codec glue that both formats share: a part of a file (the image, or the container header) is
//! decoded region by region into a radio document, and encoded back from one. Every fact (offsets, sizes, fields)
//! comes from the spec; this code only says which document section a record goes to.

use serde_json::{Map, Value};

use rigpack_codec::doc_schema::{self, SchemaCtx};
use rigpack_codec::format::copies::{authoritative_bytes, derived_fields, only_derived};
use rigpack_codec::format::walker::{
    apply_unknown_hex, segment, stored_index, unknown_entry_for, At, Codec, EncodeOptions,
};
use rigpack_codec::secrets::{self, Secrets};
use rigpack_spec::{Error, Region, Result, Spec};

/// The document section a record belongs to.
fn section(record: &str) -> &'static str {
    match record {
        "tc.header" => "header",
        "tc.bitmaps" => "slots",
        "tc.settings" => "settings",
        "tc.container_header" | "tc.container_info" => "container",
        "tc.lk_header" => "header",
        "tc.notes_header" => "notes_header",
        "tc.lk_words" => "words",
        "tc.lk_block" => "block",
        "tc.lk_slot" => "slots",
        "tc.lk_tag" => "tags",
        "tc.lk_trailer" => "trailer",
        "tc.zn_header" => "header",
        "tc.zn_zone" => "zones",
        _ => "channels",
    }
}

/// The document section a record belongs to in the schema: the same as [`section`], and the records of the banner.
fn schema_section(record: &str) -> String {
    match record {
        "tc.banner" | "tc.banner_values" => "banner".to_owned(),
        _ => section(record).to_owned(),
    }
}

/// The document schema of `format` in `layout`: the sections of its regions (and of the format it embeds), named by
/// this pack's sections, and the attribute tables of the format. Every fact comes from the dictionaries.
pub fn document_schema(ctx: &SchemaCtx, format: &str, layout: &str) -> Result<serde_json::Value> {
    let mut sections = doc_schema::region_sections(ctx, format, layout, &schema_section)?;
    doc_schema::attribute_sections(ctx, format, &mut sections);
    let mut schema = doc_schema::document(ctx, format, layout, sections, Vec::new())?;
    crate::region::extend_schema(&mut schema);
    Ok(schema)
}

/// What decoding a part of a file produced.
#[derive(Default)]
pub struct Part {
    pub doc: Map<String, Value>,
    pub secrets: Secrets,
    /// Entries of `unknown_hex`, in file order.
    pub unknown: Vec<Value>,
    /// Keys only a lossless export holds (dotted path, value).
    pub extra: Vec<(String, Value)>,
}

fn regions<'a>(spec: &'a Spec, format: &'a str, layout: &'a str) -> Vec<&'a Region> {
    let mut v: Vec<&Region> = spec.regions_of(format, layout).collect();
    v.sort_by_key(|r| r.offset);
    v
}

/// Decode the regions of `format` in `layout` that lie at `base` of `bytes`, for a file of `model` (the model decides
/// which links are derived and so left out of the document).
pub fn decode_part(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    bytes: &[u8],
    base: usize,
    out: &mut Part,
) -> Result<()> {
    // the stored integers of the selectors that lie in another record than the fields they select for (schema 0.1.16)
    let selectors = codec.read_selectors(format, layout, bytes, base)?;
    let codec = &(*codec).with_selectors(&selectors);
    for r in regions(codec.spec, format, layout) {
        if r.copy_of.is_some() || only_derived(codec.spec, r, model) {
            continue;
        }
        let start = base + r.offset;
        // the authoritative side, with its transform undone (the region itself unless a copy is authoritative)
        let slice = authoritative_bytes(codec.spec, format, layout, r, bytes, base)?;
        let Some(rec) = r.record.as_deref() else {
            if matches!(r.kind.as_str(), "zero" | "unknown" | "unused") {
                unknown_entries(r, layout, bytes, start, out);
            }
            continue;
        };
        let size = codec.spec.record(rec).map_or(0, |x| x.size);
        let sec = section(rec);
        let mut items = Vec::new();
        // entry i of the document is the stored record stored_index(r, i) (the region's record order, if any)
        for i in 0..r.count.unwrap_or(1) {
            let stored = stored_index(r, i);
            let chunk = &slice[stored * size..(stored + 1) * size];
            let at = At::new(start + stored * size, &r.key);
            let mut m = Map::new();
            let raw = codec.decode_record(rec, chunk, at, &mut m)?;
            if let Some(f) = raw.first() {
                return Err(Error::parse(
                    f.offset,
                    &r.key,
                    format!("{}: the bytes are not a value of the field's type", f.field),
                ));
            }
            let path = if r.count.is_some() {
                format!("{sec}.{i}")
            } else {
                sec.to_owned()
            };
            if let Some(h) = codec.residual_hex(rec, chunk)? {
                out.extra.push((format!("{path}.unknown_hex"), h.into()));
            }
            if r.count.is_some() {
                m.insert("index".into(), i.into());
            }
            // derived values (a regenerated ring, first characters) are not part of a plain document
            for f in derived_fields(codec.spec, r, model) {
                if let Some(k) = &f.doc_key {
                    m.remove(k);
                }
            }
            let mut entry = Value::Object(m);
            if matches!(rec, "tc.settings" | "tc.lk_trailer" | "tc.zn_header") {
                secrets::redact_record(codec.spec, rec, &mut entry, sec, false, &mut out.secrets);
            }
            items.push(entry);
        }
        let value = if r.count.is_some() {
            Value::Array(items)
        } else {
            items.pop().unwrap_or(Value::Null)
        };
        // two records of the container (the header and the info) share one document section
        match (out.doc.get_mut(sec), value) {
            (Some(Value::Object(have)), Value::Object(more)) => have.extend(more),
            (_, value) => {
                out.doc.insert(sec.to_owned(), value);
            }
        }
    }
    Ok(())
}

/// The `unknown_hex` entries of a region without a record: a region with `doc_form: b64z` is one entry, any other
/// region is split into zero runs and the rest.
fn unknown_entries(r: &Region, layout: &str, bytes: &[u8], start: usize, out: &mut Part) {
    let end = start + r.size;
    if r.doc_form.as_deref() == Some("b64z") {
        let chunk = &bytes[start..end];
        let zero = chunk.iter().all(|&b| b == 0);
        out.unknown
            .push(unknown_entry_for(r, layout, start, chunk, zero));
        return;
    }
    for (off, len, zero) in segment(bytes, start, end, 4) {
        out.unknown.push(unknown_entry_for(
            r,
            layout,
            off,
            &bytes[off..off + len],
            zero,
        ));
    }
}

/// Encode the records of the part at `base` of `buf` from a complete document (secrets filled).
pub fn encode_part(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    doc: &Value,
    buf: &mut [u8],
    base: usize,
) -> Result<()> {
    // the selectors as this build writes them from the document (not stale bytes of the buffer)
    let selectors = codec.doc_selectors(format, layout, &|r: &Region| {
        doc.get(section(r.record.as_deref()?))
    })?;
    let codec = &(*codec).with_selectors(&selectors);
    for r in regions(codec.spec, format, layout) {
        let (Some(rec), None) = (r.record.as_deref(), r.copy_of.as_deref()) else {
            continue;
        };
        if only_derived(codec.spec, r, model) {
            continue;
        }
        // a record with derived fields may lack their keys: the build writes them
        let opts = if derived_fields(codec.spec, r, model).is_empty() {
            EncodeOptions::STRICT
        } else {
            EncodeOptions::KEEP
        };
        let size = codec.spec.record(rec).map_or(0, |x| x.size);
        let sec = section(rec);
        let node = doc
            .get(sec)
            .ok_or_else(|| Error::Document(format!("the document has no section {sec}")))?;
        let entries: Vec<&Value> = match r.count {
            None => vec![node],
            Some(n) => node
                .as_array()
                .filter(|a| a.len() == n)
                .ok_or_else(|| Error::Document(format!("{sec}: expected a list of {n} entries")))?
                .iter()
                .collect(),
        };
        for (i, entry) in entries.into_iter().enumerate() {
            let at = base + r.offset + stored_index(r, i) * size;
            if r.count.is_some() {
                codec.encode_entry(rec, sec, i, entry, buf, at, opts)?;
            } else {
                codec.encode_record(rec, entry, buf, at, opts)?;
            }
            // records that share a section (the container) must not both take the section's `unknown_hex`
            let has_residual = codec
                .spec
                .residual_mask(rec)
                .is_some_and(|m| m.iter().any(|&b| b != 0));
            let unknown = entry
                .get("unknown_hex")
                .and_then(Value::as_str)
                .filter(|_| has_residual || sec != "container");
            codec.apply_residual(rec, &mut buf[at..at + size], unknown)?;
        }
    }
    Ok(())
}

/// Write the `unknown_hex` entries of the document into `buf`.
pub fn encode_unknown(doc: &Value, buf: &mut [u8]) -> Result<()> {
    apply_unknown_hex(buf, doc.get("unknown_hex"), 0)
}
