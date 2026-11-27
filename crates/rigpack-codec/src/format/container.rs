//! The container items of the spec (fields schema 0.1.6), applied to a file buffer: declared checksums, the
//! `length_of` fields and the `regenerate` value policy. One generic module, driven by the spec only: a pack holds no
//! offset, sum or suffix of its own.
//!
//! * [`checksum_value`] computes a declared checksum over a buffer.
//! * [`apply_checksums`] writes every declared checksum of a format into its field.
//! * [`verify_checksums`] finds the first stored checksum that does not match.
//! * [`apply_container_fields`] writes the `length_of` and `regenerate` fields of a layout, then the checksums
//!   (the sum covers the fields that were just written).

use rigpack_spec::{ChecksumDef, Error, Field, Region, Result, Spec};

use super::walker::{from_hex, int_shape, put_stored_at, stored_int, Codec};

/// A stored checksum that differs from the computed one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecksumMismatch {
    /// Key of the checksum declaration.
    pub key: String,
    /// Absolute offset of the checksum field in the buffer.
    pub offset: usize,
    /// Key of the region that holds the field.
    pub region: String,
    pub stored: u16,
    pub computed: u16,
}

fn declared<'a>(spec: &'a Spec, format: &str) -> Result<&'a [ChecksumDef]> {
    spec.format(format)
        .map(|f| f.checksums.as_slice())
        .ok_or_else(|| Error::Spec(format!("unknown format {format}")))
}

/// The field of a checksum and the region of `layout` that places its record.
fn place<'a>(
    spec: &'a Spec,
    format: &'a str,
    layout: &'a str,
    c: &ChecksumDef,
) -> Result<(&'a Field, &'a Region)> {
    let f = spec
        .field(&c.field)
        .ok_or_else(|| Error::Spec(format!("checksum {}: unknown field {}", c.key, c.field)))?;
    let r = placed_region(spec, format, layout, &f.record).ok_or_else(|| {
        Error::Spec(format!(
            "checksum {}: layout {layout} of {format} does not place the record {}",
            c.key, f.record
        ))
    })?;
    Ok((f, r))
}

fn placed_region<'a>(
    spec: &'a Spec,
    format: &'a str,
    layout: &'a str,
    record: &str,
) -> Option<&'a Region> {
    spec.regions_of(format, layout)
        .find(|r| r.record.as_deref() == Some(record))
}

/// The u16 wrapping sum of the range of `c` in `buf`, then the bytes of `suffix_hex`. A buffer that is too short for
/// the range is an error with the offset and the region name.
pub fn checksum_value(c: &ChecksumDef, buf: &[u8], region: &Region) -> Result<u16> {
    let end = i64::try_from(buf.len())
        .ok()
        .and_then(|n| n.checked_add(c.end))
        .and_then(|e| usize::try_from(e).ok());
    let range = end.and_then(|e| buf.get(c.start..e));
    let Some(range) = range else {
        return Err(Error::parse(
            c.start,
            &region.key,
            format!(
                "checksum {}: the buffer of {} bytes is too short for the range",
                c.key,
                buf.len()
            ),
        ));
    };
    let suffix = match &c.suffix_hex {
        None => Vec::new(),
        Some(h) => from_hex(h)
            .ok_or_else(|| Error::Spec(format!("checksum {}: suffix_hex is not hex", c.key)))?,
    };
    Ok(range
        .iter()
        .chain(suffix.iter())
        .fold(0u16, |a, &b| a.wrapping_add(u16::from(b))))
}

fn field_offset(f: &Field, r: &Region, buf: &[u8]) -> Result<usize> {
    let off = r.offset + f.offset;
    if off + f.size > buf.len() {
        return Err(Error::parse(
            off,
            &r.key,
            format!("{}: the buffer ends before the field", f.key),
        ));
    }
    Ok(off)
}

/// Write every declared checksum of `format` (in `layout`) into its field, with the byte order of the field.
pub fn apply_checksums(spec: &Spec, format: &str, layout: &str, buf: &mut [u8]) -> Result<()> {
    for c in declared(spec, format)? {
        let (f, r) = place(spec, format, layout, c)?;
        let off = field_offset(f, r, buf)?;
        let sum = checksum_value(c, buf, r)?;
        put_stored_at(f, buf, off, i128::from(sum))?;
    }
    Ok(())
}

/// The first declared checksum whose stored value differs from the computed one (`None` when all match).
pub fn verify_checksums(
    spec: &Spec,
    format: &str,
    layout: &str,
    buf: &[u8],
) -> Result<Option<ChecksumMismatch>> {
    for c in declared(spec, format)? {
        let (f, r) = place(spec, format, layout, c)?;
        let off = field_offset(f, r, buf)?;
        let computed = checksum_value(c, buf, r)?;
        let stored = stored_int(f, &buf[off..])?
            .and_then(|v| u16::try_from(v).ok())
            .ok_or_else(|| Error::parse(off, &r.key, format!("{}: not a 2-byte value", f.key)))?;
        if stored != computed {
            return Ok(Some(ChecksumMismatch {
                key: c.key.clone(),
                offset: off,
                region: r.key.clone(),
                stored,
                computed,
            }));
        }
    }
    Ok(None)
}

/// Apply the container fields of `format` in `layout` to `buf`: a `length_of` field gets the size of the region the
/// layout places, a `regenerate` field its declared default. The checksums follow, so they cover these values.
pub fn apply_container_fields(
    codec: &Codec,
    format: &str,
    layout: &str,
    buf: &mut [u8],
) -> Result<()> {
    let spec = codec.spec;
    for f in &spec.fields {
        let regen = f.value_policy.as_deref() == Some("regenerate");
        if f.length_of.is_empty() && !regen {
            continue;
        }
        let Some(r) = placed_region(spec, format, layout, &f.record) else {
            continue;
        };
        let off = field_offset(f, r, buf)?;
        if let Some(target) = spec.length_of_region(f, format, layout) {
            let int = int_shape(&f.ty)
                .ok_or_else(|| Error::Spec(format!("{}: length_of needs an integer", f.key)))?;
            debug_assert!(int.width >= 1);
            put_stored_at(f, buf, off, target.size as i128)?;
        } else if regen {
            let default = f
                .default
                .as_ref()
                .ok_or_else(|| Error::Spec(format!("{}: regenerate needs a default", f.key)))?;
            codec.encode_field(f, default, buf, r.offset)?;
        }
    }
    apply_checksums(spec, format, layout, buf)
}

#[cfg(test)]
#[path = "container_tests.rs"]
mod tests;
