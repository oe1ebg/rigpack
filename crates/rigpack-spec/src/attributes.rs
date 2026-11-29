//! File-only attributes of a slot table (schema 0.1.11, ADR 0033): a variable-length value per slot, kept in a table at
//! the end of a container format. Every semantic check is made here, once, and every error names the attribute key.

use serde::Deserialize;

use crate::container::int_type_width;
use crate::error::{Error, Result};
use crate::spec::Spec;
use crate::tables::Identity;

/// A file-only value per slot of a slot table: `count`, then per entry the slot, the byte length and the text.
#[derive(Debug, Clone, Deserialize)]
pub struct AttributeDef {
    pub key: String,
    pub format: String,
    /// The variable-size region at the end of the file that holds the table.
    pub region: String,
    /// The slot table the values belong to.
    pub table: String,
    /// The document section: a list of `{slot, value}` in the order the file stores them.
    pub doc_key: String,
    /// The entry key in the edit API.
    pub column: String,
    pub count_type: String,
    pub slot_type: String,
    pub length_type: String,
    /// `ascii` or `utf8`.
    pub encoding: String,
    pub max_bytes: usize,
}

/// The largest value of an integer type of `width` bytes.
fn max_of(width: usize, signed: bool) -> u128 {
    let bits = (width * 8) as u32;
    if signed {
        (1u128 << (bits - 1)) - 1
    } else {
        (1u128 << bits) - 1
    }
}

impl Spec {
    /// The attribute `key`.
    pub fn attribute(&self, key: &str) -> Option<&AttributeDef> {
        self.attributes.iter().find(|a| a.key == key)
    }

    /// The attributes of `format` that belong to the table `table`.
    pub fn attributes_of<'a>(
        &'a self,
        format: &'a str,
        table: &'a str,
    ) -> impl Iterator<Item = &'a AttributeDef> + 'a {
        self.attributes
            .iter()
            .filter(move |a| a.format == format && a.table == table)
    }

    /// The semantic checks of `attributes` (run after the tables are checked).
    pub(crate) fn check_attributes(&self) -> Result<()> {
        for (i, a) in self.attributes.iter().enumerate() {
            let bad = |m: String| Err(Error::Spec(format!("attribute {}: {m}", a.key)));
            if self.attributes[..i].iter().any(|b| b.key == a.key) {
                return bad("defined twice".into());
            }
            if self.format(&a.format).is_none() {
                return bad(format!("unknown format {}", a.format));
            }
            let Some(r) = self.region(&a.region) else {
                return bad(format!("unknown region {}", a.region));
            };
            if r.format != a.format {
                return bad(format!(
                    "region {} is not a region of the format {}",
                    a.region, a.format
                ));
            }
            for l in &r.layouts {
                let after = self
                    .regions_of(&a.format, l)
                    .any(|o| o.parent.is_none() && o.key != r.key && o.offset >= r.offset);
                if after {
                    return bad(format!(
                        "region {} is not the last region of layout {l}",
                        a.region
                    ));
                }
            }
            let Some(t) = self.table(&a.table) else {
                return bad(format!("unknown table {}", a.table));
            };
            if t.identity != Identity::Slot {
                return bad(format!("table {} is not a slot table", a.table));
            }
            let width = |ty: &str, what: &str| match int_type_width(ty) {
                Some(w) => Ok(w),
                None => Err(Error::Spec(format!(
                    "attribute {}: {what} {ty:?} is not an integer type",
                    a.key
                ))),
            };
            width(&a.count_type, "count_type")?;
            let (sw, ss) = width(&a.slot_type, "slot_type")?;
            let (lw, ls) = width(&a.length_type, "length_type")?;
            let slots = self
                .regions
                .iter()
                .find(|g| g.record.as_deref() == Some(t.record.as_str()))
                .and_then(|g| g.count);
            if let Some(n) = slots {
                if (n.saturating_sub(1) as u128) > max_of(sw, ss) {
                    return bad(format!(
                        "slot_type {} is too narrow for {n} slots",
                        a.slot_type
                    ));
                }
            }
            if a.max_bytes < 1 {
                return bad("max_bytes is below 1".into());
            }
            if (a.max_bytes as u128) > max_of(lw, ls) {
                return bad(format!(
                    "max_bytes {} does not fit length_type {}",
                    a.max_bytes, a.length_type
                ));
            }
            if !matches!(a.encoding.as_str(), "ascii" | "utf8") {
                return bad(format!("unknown encoding {}", a.encoding));
            }
            if self
                .fields_of(&t.record)
                .any(|f| f.doc_key.as_deref() == Some(a.column.as_str()))
            {
                return bad(format!(
                    "column {} is the doc key of a field of the record {}",
                    a.column, t.record
                ));
            }
            for b in &self.attributes[..i] {
                if b.format == a.format && b.doc_key == a.doc_key {
                    return bad(format!(
                        "doc_key {} is used twice in {}",
                        a.doc_key, a.format
                    ));
                }
                if b.format == a.format && b.column == a.column {
                    return bad(format!("column {} is used twice in {}", a.column, a.format));
                }
            }
        }
        Ok(())
    }
}
