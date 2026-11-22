//! The `Format` trait (ADR 0008): one file format of a pack. A format detects, parses, builds and imports; it
//! hands the regions of a file to the generic [`walker`] and adds only what the spec says lives in code.
//!
//! Deviation from ADR 0008 (reported in docs/SEED.md): `import` and `views` are added, with defaults, because the
//! lossless round trip `export -> import -> build` (SPEC R5) and the region views of `dump` need them.

use std::borrow::Cow;

use rigpack_spec::{Error, Region, Result, Spec};

use crate::detect::Detected;
use crate::document::{Document, ImportOptions, Parsed};
use crate::dump::View;

pub mod walker;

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

    /// Parse a file of the format. The detection is made again by the caller, so `bytes` is a file of this format.
    fn parse(&self, spec: &Spec, bytes: &[u8]) -> Result<Parsed>;

    /// Build the file bytes back (parse then build is byte-identical).
    fn build(&self, spec: &Spec, parsed: &Parsed) -> Result<Vec<u8>>;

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
    fn import(&self, _spec: &Spec, _doc: &Document, _options: &ImportOptions) -> Result<Vec<u8>> {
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
