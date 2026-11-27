//! The container items of `fields.json` (schema 0.1.6): format checksums, `length_of` and `value_policy` of a
//! field. The semantic checks live here, once; the codec only applies the declarations.

use crate::error::{Error, Result};
use crate::spec::{Field, Spec};

/// The width in bytes of an integer type name (`u8`, `s8`, `u16le`, `s32be` ...), `None` for any other type.
pub fn int_type_width(ty: &str) -> Option<(usize, bool)> {
    let signed = match ty.as_bytes().first()? {
        b'u' => false,
        b's' => true,
        _ => return None,
    };
    let rest = &ty[1..];
    if rest == "8" {
        return Some((1, signed));
    }
    let bits = rest
        .strip_suffix("be")
        .or_else(|| rest.strip_suffix("le"))?;
    let bits: usize = bits.parse().ok()?;
    matches!(bits, 16 | 24 | 32 | 40 | 48 | 56 | 64).then_some((bits / 8, signed))
}

/// The largest stored value of an integer field.
fn max_stored(width: usize, signed: bool) -> u128 {
    let bits = (width * 8) as u32;
    if signed {
        (1u128 << (bits - 1)) - 1
    } else {
        (1u128 << bits) - 1
    }
}

impl Spec {
    /// The (format, layout) pairs in which a region places `record`.
    fn placements_of(&self, record: &str) -> Vec<(&str, &str)> {
        let mut v: Vec<(&str, &str)> = Vec::new();
        for r in self
            .regions
            .iter()
            .filter(|r| r.record.as_deref() == Some(record))
        {
            for l in &r.layouts {
                let p = (r.format.as_str(), l.as_str());
                if !v.contains(&p) {
                    v.push(p);
                }
            }
        }
        v
    }

    pub(crate) fn check_container_items(&self) -> Result<()> {
        for fmt in &self.formats {
            let mut seen: Vec<&str> = Vec::new();
            for c in &fmt.checksums {
                let bad = |m: String| {
                    Err(Error::Spec(format!(
                        "format {}: checksum {}: {m}",
                        fmt.key, c.key
                    )))
                };
                if seen.contains(&c.key.as_str()) {
                    return bad("is defined twice".into());
                }
                seen.push(&c.key);
                let Some(f) = self.field(&c.field) else {
                    return bad(format!("unknown field {}", c.field));
                };
                if f.mask.is_some() || int_type_width(&f.ty).map(|w| w.0) != Some(2) {
                    return bad(format!(
                        "field {} is not an integer of exactly 2 bytes (sum16)",
                        c.field
                    ));
                }
                let placed = self
                    .regions
                    .iter()
                    .any(|r| r.format == fmt.key && r.record.as_deref() == Some(f.record.as_str()));
                if !placed {
                    return bad(format!(
                        "field {} is not in a record that a region of {} places",
                        c.field, fmt.key
                    ));
                }
                let min = fmt.layouts.iter().map(|l| l.size).min().unwrap_or(0);
                let end = i64::try_from(min).unwrap_or(i64::MAX) + c.end;
                if c.start > min || i64::try_from(c.start).unwrap_or(i64::MAX) > end {
                    return bad(format!(
                        "start {} lies beyond the end of the range in the smallest layout ({min} bytes)",
                        c.start
                    ));
                }
                if let Some(h) = &c.suffix_hex {
                    if h.is_empty() || h.len() % 2 != 0 || !h.bytes().all(|b| b.is_ascii_hexdigit())
                    {
                        return bad("suffix_hex is not an even-length hex string".into());
                    }
                }
            }
        }
        for f in &self.fields {
            if f.length_of.is_empty() && f.value_policy.is_none() {
                continue;
            }
            self.check_container_field(f)?;
        }
        Ok(())
    }

    fn check_container_field(&self, f: &Field) -> Result<()> {
        let bad = |m: &str| Err(Error::Spec(format!("field {}: {m}", f.key)));
        if f.kind == "zero" || f.kind == "unused" || f.derived {
            return bad("length_of or value_policy on a field of kind zero or unused, or on a derived field");
        }
        if !f.length_of.is_empty() && f.value_policy.is_some() {
            return bad("value_policy together with length_of");
        }
        match f.value_policy.as_deref() {
            None | Some("accept") => {}
            Some("regenerate") => {
                if f.default.is_none() {
                    return bad("value_policy regenerate needs a default");
                }
            }
            Some(other) => return bad(&format!("unknown value_policy {other:?}")),
        }
        if f.length_of.is_empty() {
            return Ok(());
        }
        let Some((width, signed)) = int_type_width(&f.ty).filter(|_| f.mask.is_none()) else {
            return bad("length_of on a field that is not an integer type");
        };
        let places = self.placements_of(&f.record);
        if places.is_empty() {
            return bad("length_of on a field whose record no region places");
        }
        for key in &f.length_of {
            let Some(r) = self.region(key) else {
                return bad(&format!("length_of names the unknown region {key}"));
            };
            if !places.iter().any(|(fmt, _)| *fmt == r.format) {
                return bad(&format!(
                    "length_of region {key} belongs to format {}, which does not place the record {}",
                    r.format, f.record
                ));
            }
            if r.size as u128 > max_stored(width, signed) {
                return bad(&format!(
                    "length_of region {key} ({} bytes) does not fit the field",
                    r.size
                ));
            }
        }
        for (fmt, layout) in places {
            let n = f
                .length_of
                .iter()
                .filter_map(|k| self.region(k))
                .filter(|r| r.format == fmt && r.layouts.iter().any(|l| l == layout))
                .count();
            if n != 1 {
                return bad(&format!(
                    "length_of: {n} of the listed regions are placed in layout {layout} of {fmt}, exactly one is needed"
                ));
            }
        }
        Ok(())
    }

    /// The `length_of` region of `field` that layout `layout` of `format` places.
    pub fn length_of_region(
        &self,
        field: &Field,
        format: &str,
        layout: &str,
    ) -> Option<&crate::spec::Region> {
        field
            .length_of
            .iter()
            .filter_map(|k| self.region(k))
            .find(|r| r.format == format && r.layouts.iter().any(|l| l == layout))
    }
}
