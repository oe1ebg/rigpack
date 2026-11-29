//! Keyed masking (schema 0.1.13, ADR 0033 WP5): a field whose stored bytes are XORed with a key stream that a seed
//! field of the same record keys. Every semantic check is made here, once. An error names the field keys of the
//! declaration and never contains a value of a document.

use serde::Deserialize;

use crate::error::{Error, Result};
use crate::spec::{Field, Spec};

/// The two (made-up) masking functions. The codec implements them (`rigpack_codec::mask`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaskFunction {
    /// `key[i] = seed[i mod width]`; a seed of 1 to 8 bytes.
    XorRepeat,
    /// A 32-bit linear congruential stream from a 4-byte little-endian seed.
    XorLcg32,
}

impl MaskFunction {
    /// The name of the function in `fields.json`.
    pub fn name(self) -> &'static str {
        match self {
            MaskFunction::XorRepeat => "xor_repeat",
            MaskFunction::XorLcg32 => "xor_lcg32",
        }
    }

    /// Whether the function takes a seed of `width` bytes.
    pub fn accepts_width(self, width: usize) -> bool {
        match self {
            MaskFunction::XorRepeat => (1..=8).contains(&width),
            MaskFunction::XorLcg32 => width == 4,
        }
    }
}

/// One mask declaration: `field` is stored masked, keyed by the bytes of the field `seed` of the same record.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MaskDef {
    /// The key of the masked field.
    pub field: String,
    /// The key of the seed field; its size is the seed width.
    pub seed: String,
    pub function: MaskFunction,
}

/// Whether a field covers whole bytes only.
fn whole_bytes(f: &Field) -> bool {
    f.mask.is_none() && f.size > 0 && !matches!(f.ty.as_str(), "bits" | "flag")
}

impl Spec {
    /// The mask that masks the field `field`.
    pub fn mask_of_field(&self, field: &str) -> Option<&MaskDef> {
        self.masks.iter().find(|m| m.field == field)
    }

    /// The masks of the fields of `record`.
    pub fn masks_of_record<'a>(
        &'a self,
        record: &'a str,
    ) -> impl Iterator<Item = &'a MaskDef> + 'a {
        self.masks
            .iter()
            .filter(move |m| self.field(&m.field).is_some_and(|f| f.record == record))
    }

    /// The semantic checks of `masks` (run after the dependencies are checked).
    pub(crate) fn check_masks(&self) -> Result<()> {
        for (i, m) in self.masks.iter().enumerate() {
            let bad = |why: String| {
                Err(Error::Spec(format!(
                    "mask of field {} (seed field {}): {why}",
                    m.field, m.seed
                )))
            };
            let Some(f) = self.field(&m.field) else {
                return bad(format!("unknown masked field {}", m.field));
            };
            let Some(s) = self.field(&m.seed) else {
                return bad(format!("unknown seed field {}", m.seed));
            };
            if f.record != s.record {
                return bad(format!(
                    "the seed field {} is outside the record of the masked field {}",
                    m.seed, m.field
                ));
            }
            if matches!(f.ty.as_str(), "record" | "union") || !whole_bytes(f) {
                return bad(format!(
                    "the masked field {} is not a field of whole bytes",
                    m.field
                ));
            }
            if !whole_bytes(s) {
                return bad(format!(
                    "the seed field {} is not a field of whole bytes",
                    m.seed
                ));
            }
            if f.offset < s.offset + s.size && s.offset < f.offset + f.size {
                return bad(format!(
                    "the seed field {} overlaps the masked field {}",
                    m.seed, m.field
                ));
            }
            if !m.function.accepts_width(s.size) {
                return bad(format!(
                    "{} takes no seed of {} bytes (seed field {})",
                    m.function.name(),
                    s.size,
                    m.seed
                ));
            }
            if s.doc_key.is_none() {
                return bad(format!(
                    "the seed field {} has no doc_key (the lossless document keeps the seed there)",
                    m.seed
                ));
            }
            if s.ty != "bytes" {
                return bad(format!("the seed field {} must be of type bytes", m.seed));
            }
            if self.masks[..i].iter().any(|o| o.field == m.field) {
                return bad(format!("the field {} is masked twice", m.field));
            }
            if self.masks[..i].iter().any(|o| o.seed == m.seed) {
                return bad(format!("the seed field {} is used by two masks", m.seed));
            }
            if self
                .masks
                .iter()
                .any(|o| o.field == m.seed || o.seed == m.field)
            {
                return bad(format!(
                    "the seed field {} or the masked field {} is itself masked or a seed of another mask",
                    m.seed, m.field
                ));
            }
        }
        Ok(())
    }
}
