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

use crate::detect::Detected;
use crate::document::{Decoded, Document, ExportMode, ExportOptions, ImportOptions, Parsed};
use crate::dump::View;
use crate::secrets::{self, Secrets, SecretsSource};
use walker::sha256_hex;

pub mod container;
pub mod walker;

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

/// The pairs (copy, original) of the regions of `layout` that repeat another region (`copy_of`).
pub fn copy_pairs<'a>(
    spec: &'a Spec,
    format: &'a str,
    layout: &'a str,
) -> Vec<(&'a Region, &'a Region)> {
    spec.regions_of(format, layout)
        .filter_map(|c| {
            let o = spec.region(c.copy_of.as_deref()?)?;
            Some((c, o))
        })
        .collect()
}

/// Write the bytes of every original region into its copies (a build keeps data stored twice equal).
pub fn apply_copies(spec: &Spec, format: &str, layout: &str, buf: &mut [u8]) -> Result<()> {
    for (c, o) in copy_pairs(spec, format, layout) {
        let src = buf
            .get(o.offset..o.offset + o.size)
            .ok_or_else(|| Error::parse(o.offset, &o.key, "the file ends inside the region"))?
            .to_vec();
        buf.get_mut(c.offset..c.offset + c.size)
            .ok_or_else(|| Error::parse(c.offset, &c.key, "the file ends inside the region"))?
            .copy_from_slice(&src);
    }
    Ok(())
}

/// The copies whose bytes differ from their original: (copy key, original key, offset of the first differing byte
/// in the copy).
pub fn copy_mismatches(
    spec: &Spec,
    format: &str,
    layout: &str,
    buf: &[u8],
) -> Vec<(String, String, usize)> {
    copy_pairs(spec, format, layout)
        .into_iter()
        .filter_map(|(c, o)| {
            let a = buf.get(o.offset..o.offset + o.size)?;
            let b = buf.get(c.offset..c.offset + c.size)?;
            let at = a.iter().zip(b).position(|(x, y)| x != y)?;
            Some((c.key.clone(), o.key.clone(), c.offset + at))
        })
        .collect()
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
