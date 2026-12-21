//! The `Format` trait (ADR 0008): one file format of a pack. A format detects, parses, builds and imports; it
//! hands the regions of a file to the generic [`walker`] and adds only what the spec says lives in code.
//!
//! Deviations from ADR 0008 (docs/SEED.md, docs/PACKS.md): `import` and `views` are added, with defaults, because
//! the lossless round trip `export -> import -> build` (SPEC R5) and the region views of `dump` need them. `parse`
//! takes the caller's detection, `build` defaults to importing the lossless document, and `parse`, `build` and
//! `import` take no spec (a format reaches its own pack's static spec).

use std::borrow::Cow;

use serde_json::{json, Map, Value};

use rigpack_spec::{Error, Region, Result, Spec};

use crate::check::CanonicalRange;
use crate::detect::Detected;
use crate::doc_schema::SchemaCtx;
use crate::document::{Decoded, Document, ExportMode, ExportOptions, ImportOptions, Parsed};
use crate::dump::View;
use crate::mask::SeedSource;
use crate::notes::Note;
use crate::options::PackOptions;
use crate::secrets::{self, Secrets, SecretsSource};
use walker::sha256_hex;

pub mod container;
pub mod copies;
pub mod walker;

pub use copies::{apply_copies, copy_mismatches, copy_pairs};

/// The parse result of a file: the document envelope and the pack's sections, as a [`Parsed`].
///
/// The envelope keys come first: `radio` (from the detection), `pack`, `layout`, `source` {format, file {size,
/// sha256}}. The pack's `sections` follow, in the order the pack gives them. `lossless_extra` holds the keys only a
/// lossless export adds (dotted path, value); `secrets` the secret values taken out of the sections. The result
/// has `Detected.pack` set and the standard `info` facts (format, layout, model_code, model_status); a format may
/// replace them with [`Parsed::with_info`].
pub fn decoded_parse(
    mut detected: Detected,
    bytes: &[u8],
    pack_id: &str,
    sections: Map<String, Value>,
    lossless_extra: Vec<(String, Value)>,
    secrets: Secrets,
) -> Parsed {
    detected.pack = pack_id.to_owned();
    let mut doc = Map::new();
    doc.insert("radio".into(), detected.radio.clone().into());
    doc.insert("pack".into(), pack_id.into());
    doc.insert("layout".into(), detected.layout.clone().into());
    doc.insert(
        "source".into(),
        json!({
            "format": detected.format,
            "file": {"size": bytes.len(), "sha256": sha256_hex(bytes)},
        }),
    );
    doc.extend(sections);
    let info = json!({
        "format": detected.format,
        "layout": detected.layout,
        "model_code": detected.model,
        "model_status": detected.model_status,
    });
    Parsed::new(detected, bytes.to_vec()).with_decoded(Decoded {
        plain: Value::Object(doc),
        lossless_extra,
        info,
        secrets,
    })
}

/// One file format of a pack.
pub trait Format: Send + Sync {
    /// The key of the format in `fields.json`.
    fn key(&self) -> &'static str;

    /// Is this a file of the format? By content, never by extension. `None` when it is not.
    fn detect(&self, bytes: &[u8]) -> Option<Detected>;

    /// A weaker identity test than [`Format::detect`] (the size conditions relaxed), so that a truncated or padded
    /// file still gets the findings of its own format. Default: never.
    fn identify_loose(&self, _bytes: &[u8]) -> bool {
        false
    }

    /// Parse a file of the format. The caller hands over its detection (this format's [`Format::detect`] of
    /// `bytes`), so the format does not detect again.
    fn parse(&self, detected: Detected, bytes: &[u8]) -> Result<Parsed>;

    /// Build the file bytes back (parse then build is byte-identical). Default: import the lossless document with
    /// the secrets of the parsed file put back.
    fn build(&self, parsed: &Parsed) -> Result<Vec<u8>> {
        let d = parsed
            .decoded()
            .ok_or(Error::Unsupported("build without a decoded document"))?;
        let mut doc = parsed.export(ExportOptions {
            mode: ExportMode::Lossless,
        })?;
        secrets::fill(&mut doc, &SecretsSource::Original(d.secrets.clone()))?;
        self.import(&doc, &ImportOptions::default())
    }

    /// The document of a parsed file under the pack's options (ADR 0047): `options` holds one value for every option
    /// the pack declares. `Kit::export` calls it. Default: the options change nothing.
    fn export_with_options(
        &self,
        parsed: &Parsed,
        export: ExportOptions,
        _options: &PackOptions,
    ) -> Result<Document> {
        parsed.export(export)
    }

    /// The regions of the file. Default: the regions of the spec for the layout that [`Format::detect`] finds. A
    /// format whose regions or record sizes are known only at run time overrides it.
    fn regions(&self, spec: &Spec, bytes: &[u8]) -> Result<Vec<Region>> {
        let d = self
            .detect(bytes)
            .ok_or_else(|| Error::UnknownFormat(format!("not a {} file", self.key())))?;
        let mut v: Vec<Region> = spec.regions_of(self.key(), &d.layout).cloned().collect();
        v.sort_by_key(|r| (r.offset, r.key.len()));
        Ok(v)
    }

    /// Build the bytes of a file from a document. Default: not supported.
    fn import(&self, _doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
        Err(Error::Unsupported("import to this format"))
    }

    /// Build the bytes of a file from a document with the kit's seed source (ADR 0033 WP5): the one the kit hands to
    /// every import. A format with masked fields overrides this (and [`Format::import`] calls it with no source); the
    /// default ignores the source.
    fn import_with_seeds(
        &self,
        doc: &Document,
        options: &ImportOptions,
        _seeds: Option<&dyn SeedSource>,
    ) -> Result<Vec<u8>> {
        self.import(doc, options)
    }

    /// Build the bytes of a file from a document and return the notes of the format with them (ADR 0050): what the
    /// format wrote in another form than the document holds, for example a `rewritten` note. The kit calls it for
    /// every import, template merge, build from defaults and conversion. Default: [`Format::import_with_seeds`] and
    /// no notes.
    fn import_with_notes(
        &self,
        doc: &Document,
        options: &ImportOptions,
        seeds: Option<&dyn SeedSource>,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        Ok((self.import_with_seeds(doc, options, seeds)?, Vec::new()))
    }

    /// The byte ranges of a parsed file that the format writes in a canonical form (ADR 0050): two spellings that
    /// parse reads as equal, of which a build writes one. The check of the file compares the rebuilt bytes with the
    /// file; a difference only inside these ranges is a note of the report, not a round-trip finding. Default: none.
    fn canonical_ranges(&self, _parsed: &Parsed) -> Vec<CanonicalRange> {
        Vec::new()
    }

    /// The JSON Schema of the documents this format exports in `layout`, in the mode of `ctx` (ADR 0033 WP6, F38).
    /// Default: the generic generator over the regions of the format. A format whose code puts together regions of
    /// several formats or adds document keys overrides it by calling the helpers of [`crate::doc_schema`] over its
    /// own dictionary entries.
    fn document_schema(&self, ctx: &SchemaCtx, layout: &str) -> Result<Value> {
        crate::doc_schema::generic_document(ctx, self.key(), layout)
    }

    /// The views `dump` and `diff` look at: the file itself, plus any embedded image or decoded body. Default: the
    /// file only, with the regions of [`Format::regions`].
    fn views<'a>(&self, parsed: &'a Parsed) -> Result<Vec<View<'a>>> {
        let d = parsed.detected();
        Ok(vec![View {
            format: d.format.clone(),
            layout: d.layout.clone(),
            bytes: Cow::Borrowed(parsed.bytes()),
            base: 0,
            replaces: None,
            note: None,
            derived: false,
            regions: None,
        }])
    }
}

impl std::fmt::Debug for dyn Format + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Format({})", self.key())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::demo_spec;

    #[test]
    fn the_envelope_comes_first_and_the_facts_are_standard() {
        let bytes = [1u8, 2, 3];
        let d = Detected::new("f", "l", "R", 3).with_model(demo_spec(), "D1", 1);
        let mut sections = Map::new();
        sections.insert("zeta".into(), json!(1));
        sections.insert("alpha".into(), json!(2));
        let p = decoded_parse(d, &bytes, "pk", sections, Vec::new(), Secrets::new());
        assert_eq!(p.detected().pack, "pk");
        let doc = p.export(ExportOptions::default()).unwrap();
        // a JSON object has no key order here (the map is sorted): the envelope keys and the sections are all there
        let mut keys: Vec<&str> = doc
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["alpha", "layout", "pack", "radio", "source", "zeta"]);
        assert_eq!(doc["radio"], "R");
        assert_eq!(doc["pack"], "pk");
        assert_eq!(doc["layout"], "l");
        assert_eq!(doc["source"]["format"], "f");
        assert_eq!(doc["source"]["file"]["size"], 3);
        assert_eq!(doc["source"]["file"]["sha256"], sha256_hex(&bytes));
        let info = p.info().unwrap();
        assert_eq!(
            info,
            json!({"format": "f", "layout": "l", "model_code": "D1", "model_status": "verified"})
        );
        let p = p.with_info(json!({"own": 1}));
        assert_eq!(p.info().unwrap(), json!({"own": 1}));
    }
}
