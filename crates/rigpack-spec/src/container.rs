//! The container items of `fields.json` (schema 0.1.6): format checksums, `length_of` and `value_policy` of a
//! field. The semantic checks live here, once; the codec only applies the declarations.

use crate::error::{Error, Result};
use crate::spec::{mask_of, Field, Scale, Spec};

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
                let Some(width) = c.value_width() else {
                    return bad(format!("unknown kind {:?}", c.kind));
                };
                let hex = match c.stored_as.as_deref() {
                    None | Some("integer") => false,
                    Some("hex_upper" | "hex_lower") => true,
                    Some(other) => return bad(format!("unknown stored_as {other:?}")),
                };
                if hex {
                    if f.ty != "ascii"
                        || f.mask.is_some()
                        || f.count.is_some()
                        || f.size != 2 * width
                    {
                        return bad(format!(
                            "field {} is not an ascii field of exactly {} bytes ({} with hex storage)",
                            c.field,
                            2 * width,
                            c.kind
                        ));
                    }
                } else if f.mask.is_some() || int_type_width(&f.ty).map(|w| w.0) != Some(width) {
                    return bad(format!(
                        "field {} is not an integer of exactly {width} bytes ({})",
                        c.field, c.kind
                    ));
                }
                if c.length.is_some() && c.end != 0 {
                    return bad("length together with end".into());
                }
                if c.length == Some(0) {
                    return bad("length is 0".into());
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
                if let Some(len) = c.length {
                    if c.start.checked_add(len).is_none_or(|e| e > min) {
                        return bad(format!(
                            "start {} and length {len} reach beyond the smallest layout ({min} bytes)",
                            c.start
                        ));
                    }
                } else {
                    let end = i64::try_from(min).unwrap_or(i64::MAX) + c.end;
                    if c.start > min || i64::try_from(c.start).unwrap_or(i64::MAX) > end {
                        return bad(format!(
                            "start {} lies beyond the end of the range in the smallest layout ({min} bytes)",
                            c.start
                        ));
                    }
                }
                if c.kind != "sum16" || hex {
                    // the stored field must not lie inside the range it covers
                    for r in self.regions.iter().filter(|r| {
                        r.format == fmt.key && r.record.as_deref() == Some(f.record.as_str())
                    }) {
                        let at = r.offset + f.offset;
                        for l in fmt.layouts.iter().filter(|l| r.layouts.contains(&l.name)) {
                            let rend = match c.length {
                                Some(len) => c.start.saturating_add(len),
                                None => usize::try_from(
                                    i64::try_from(l.size).unwrap_or(i64::MAX) + c.end,
                                )
                                .unwrap_or(0),
                            };
                            if at < rend && at + f.size > c.start {
                                return bad(format!(
                                    "the stored field {} lies inside the range of the checksum",
                                    c.field
                                ));
                            }
                        }
                    }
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
            self.check_scale(f)?;
            if f.length_of.is_empty() && f.value_policy.is_none() {
                continue;
            }
            self.check_container_field(f)?;
        }
        Ok(())
    }

    /// The `scale` and `zero_value` forms (schema 0.1.9).
    fn check_scale(&self, f: &Field) -> Result<()> {
        let bad = |m: &str| Err(Error::Spec(format!("field {}: {m}", f.key)));
        let int = int_type_width(&f.ty).filter(|_| f.mask.is_none());
        match f.scale {
            Some(Scale::Int(0)) => return bad("scale 0"),
            Some(Scale::Half) => {
                if !matches!(int, Some((w, true)) if w <= 4) {
                    return bad("scale 0.5 needs a signed integer type of at most 4 bytes");
                }
                if f.bias.is_some() || f.enum_key.is_some() || f.zero_value.is_some() {
                    return bad("scale 0.5 together with bias, enum or zero_value");
                }
            }
            _ => {}
        }
        if f.zero_value.is_some() {
            if int.is_none() {
                return bad("zero_value needs an integer type");
            }
            if f.bias.is_some() || f.enum_key.is_some() {
                return bad("zero_value together with bias or enum");
            }
        }
        self.check_unset(f)
    }

    /// The `unset_value` form (schema 1.4.0, ADR 0052): one integer document value outside the range.
    fn check_unset(&self, f: &Field) -> Result<()> {
        let Some(u) = f.unset_value else {
            return Ok(());
        };
        let bad = |m: &str| Err(Error::Spec(format!("field {}: unset_value {m}", f.key)));
        if f.range.is_none() {
            return bad("needs a range");
        }
        if f.inside_range(u as f64) {
            return bad("lies inside the range of the field");
        }
        let Some((width, signed)) = int_type_width(&f.ty) else {
            return bad("needs an integer type");
        };
        if f.enum_key.is_some() || f.zero_value.is_some() || f.value_select.is_some() {
            return bad("together with enum, zero_value or value_select");
        }
        // the stored value that stands for the document value
        let shifted = i128::from(u) - i128::from(f.bias.unwrap_or(0));
        let raw = match f.scale {
            Some(Scale::Int(n)) if n != 0 => {
                let n = i128::from(n);
                (shifted % n == 0).then(|| shifted / n)
            }
            Some(Scale::Int(_)) => None,
            Some(Scale::Half) => Some(shifted * 2),
            None => Some(shifted),
        };
        let mask = mask_of(f)?;
        let fits = raw.is_some_and(|r| match mask {
            // a masked value is stored unsigned, shifted into the mask
            Some(m) => r >= 0 && ((r as u128) << m.trailing_zeros()) & !u128::from(m) == 0,
            None => {
                let max = max_stored(width, signed) as i128;
                let min = if signed { -max - 1 } else { 0 };
                (min..=max).contains(&r)
            }
        });
        if !fits {
            return bad("does not fit the type and size of the field");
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
