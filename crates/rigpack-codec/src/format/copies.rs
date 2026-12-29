//! Copies with declared authority and transform, first-character copies, link rings and self-index fields (fields
//! schema 0.1.10). One generic module driven by the spec: a pack holds no offset, width or slot rule of its own.
//!
//! * [`apply_copies`] writes every copy of a part from its original (a build).
//! * [`authoritative_bytes`] gives the bytes a parse decodes: the authoritative side with its transform undone.
//! * [`derive`] writes everything that is derived (copies, first characters, links) and reports the spans.
//! * [`kept_values`] finds the stored spans that differ from what [`derive`] gives; a lossless document keeps them
//!   ([`kept_to_value`], [`apply_kept`]).
//! * [`copy_differences`] and [`link_differences`] feed the check rules.

use std::borrow::Cow;

use serde_json::{json, Value};

use rigpack_spec::{CopyTransform, Error, Field, Region, Result, Spec};

use super::walker::{from_hex, hex, put_stored_at, stored_int, At, Codec, FieldValue};

/// The pairs (copy, original, offset of the original's part) of the regions of `layout` that repeat another region
/// (`copy_of`). The offset is zero for a copy of a region of the same format; for a copy of a region of the embedded
/// format (schema 0.1.14) it is the offset of the embedded part in `layout`, found by the one rule of the spec
/// ([`Spec::embedded_offset`]). A copy that needs an embedded part that is not there is left out.
pub fn copy_pairs<'a>(
    spec: &'a Spec,
    format: &'a str,
    layout: &'a str,
) -> Vec<(&'a Region, &'a Region, usize)> {
    spec.regions_of(format, layout)
        .filter_map(|c| {
            let o = spec.region(c.copy_of.as_deref()?)?;
            let at = if o.format == c.format {
                0
            } else {
                spec.embedded_offset(format, layout)?
            };
            Some((c, o, at))
        })
        .collect()
}

/// The copy of `orig` under `t` (no transform: the bytes themselves).
fn transform(t: Option<&CopyTransform>, orig: &[u8]) -> Vec<u8> {
    match t {
        None => orig.to_vec(),
        Some(t) if t.kind == "prefix" => orig[..t.length.unwrap_or(0).min(orig.len())].to_vec(),
        Some(t) => {
            let w = t.width.unwrap_or(1).max(1);
            orig.chunks(w)
                .flat_map(|c| c.iter().rev().copied())
                .collect()
        }
    }
}

/// The original of `copy` under `t`: only byte order and no transform can be undone (a prefix copy is never
/// authoritative, the loader refuses it).
fn untransform(t: Option<&CopyTransform>, copy: &[u8]) -> Vec<u8> {
    match t {
        Some(t) if t.kind == "prefix" => copy.to_vec(),
        t => transform(t, copy),
    }
}

fn slice<'a>(buf: &'a [u8], base: usize, r: &Region) -> Result<&'a [u8]> {
    buf.get(base + r.offset..base + r.offset + r.size)
        .ok_or_else(|| Error::parse(base + r.offset, &r.key, "the file ends inside the region"))
}

fn put(buf: &mut [u8], base: usize, r: &Region, data: &[u8]) -> Result<()> {
    buf.get_mut(base + r.offset..base + r.offset + data.len())
        .ok_or_else(|| Error::parse(base + r.offset, &r.key, "the file ends inside the region"))?
        .copy_from_slice(data);
    Ok(())
}

/// Write the bytes of every original region into its copies, through the declared transform (a build keeps data
/// stored twice equal). `buf` starts at the part.
pub fn apply_copies(spec: &Spec, format: &str, layout: &str, buf: &mut [u8]) -> Result<()> {
    for (c, o, at) in copy_pairs(spec, format, layout) {
        let data = transform(c.copy_transform.as_ref(), slice(buf, at, o)?);
        put(buf, 0, c, &data)?;
    }
    Ok(())
}

/// The bytes that a parse decodes for region `r` of the part at `base` of `bytes`: the region itself, or, when a copy
/// of it is authoritative, that copy with its transform undone.
pub fn authoritative_bytes<'a>(
    spec: &Spec,
    format: &str,
    layout: &str,
    r: &Region,
    bytes: &'a [u8],
    base: usize,
) -> Result<Cow<'a, [u8]>> {
    let auth = copy_pairs(spec, format, layout)
        .into_iter()
        .find(|(c, o, _)| o.key == r.key && c.authority_is_copy());
    match auth {
        None => Ok(Cow::Borrowed(slice(bytes, base, r)?)),
        Some((c, _, _)) => Ok(Cow::Owned(untransform(
            c.copy_transform.as_ref(),
            slice(bytes, base, c)?,
        ))),
    }
}

/// Does `model` regenerate the links of `r`?
pub fn regenerates(r: &Region, model: &str) -> bool {
    r.links
        .as_ref()
        .is_some_and(|l| l.regenerate.iter().any(|m| m == model))
}

/// The keys of the fields of `r`'s record that are derived for `model`: the ring and self-index fields (only when the
/// model regenerates) and every first-characters field. The `doc_key`s of these fields are left out of a plain
/// document.
pub fn derived_fields<'a>(spec: &'a Spec, r: &Region, model: &str) -> Vec<&'a Field> {
    let Some(rec) = r.record.as_deref() else {
        return Vec::new();
    };
    let mut keys: Vec<&str> = Vec::new();
    if regenerates(r, model) {
        if let Some(l) = &r.links {
            if let Some(g) = &l.ring {
                keys.push(&g.next);
                keys.push(&g.previous);
            }
            if let Some(k) = &l.self_index {
                keys.push(k);
            }
        }
    }
    spec.record_fields(rec)
        .into_iter()
        .filter(|f| f.text_copy.is_some() || keys.contains(&f.key.as_str()))
        .collect()
}

/// Is every field of the record of `r` that has a `doc_key` derived for `model`? Such a region adds nothing to a
/// plain document.
pub fn only_derived(spec: &Spec, r: &Region, model: &str) -> bool {
    let Some(rec) = r.record.as_deref() else {
        return false;
    };
    let derived = derived_fields(spec, r, model);
    let keyed: Vec<&Field> = spec
        .record_fields(rec)
        .into_iter()
        .filter(|f| f.doc_key.is_some())
        .collect();
    !derived.is_empty() && keyed.iter().all(|f| derived.iter().any(|d| d.key == f.key))
}

/// What a derived span is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpanKind {
    /// The non-authoritative region of a copy pair.
    Copy,
    /// A first-characters field.
    Text,
    /// A ring or self-index field.
    Link,
}

/// A byte range that [`derive`] wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub kind: SpanKind,
    /// Key of the region that holds the range.
    pub region: String,
    /// Absolute offset of the range in the buffer.
    pub at: usize,
    pub len: usize,
    /// Offset of the range from the start of its region.
    pub in_region: usize,
}

/// Write everything that is derived into the part at `base` of `buf`, for a file of `model`: the non-authoritative side
/// of every copy pair, the first-characters fields and, for a model that regenerates, the rings and self-index
/// fields. With `from_stored` the authoritative side of a pair is the side the spec names (the stored file is the
/// source); without it (a build) the document was encoded into the originals, so every copy is written from its
/// original.
pub fn derive(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    buf: &mut [u8],
    base: usize,
    from_stored: bool,
) -> Result<Vec<Span>> {
    let spec = codec.spec;
    let mut spans = Vec::new();
    for (c, o, at) in copy_pairs(spec, format, layout) {
        let t = c.copy_transform.as_ref();
        // the original lies in the part at `base + at`, the copy in the part at `base`
        let (dst, dst_base, data) = if from_stored && c.authority_is_copy() {
            (o, base + at, untransform(t, slice(buf, base, c)?))
        } else {
            (c, base, transform(t, slice(buf, base + at, o)?))
        };
        put(buf, dst_base, dst, &data)?;
        spans.push(Span {
            kind: SpanKind::Copy,
            region: dst.key.clone(),
            at: dst_base + dst.offset,
            len: data.len(),
            in_region: 0,
        });
    }
    text_copies(codec, format, layout, buf, base, &mut spans)?;
    links(codec, format, layout, model, buf, base, &mut spans)?;
    Ok(spans)
}

fn text_copies(
    codec: &Codec,
    format: &str,
    layout: &str,
    buf: &mut [u8],
    base: usize,
    spans: &mut Vec<Span>,
) -> Result<()> {
    let spec = codec.spec;
    for f in spec.fields.iter().filter(|f| f.text_copy.is_some()) {
        let t = f.text_copy.as_ref().expect("filtered");
        let Some(src) = spec.field(&t.of) else {
            continue;
        };
        let size_of = |rec: &str| spec.record(rec).map_or(0, |r| r.size);
        for r in spec
            .regions_of(format, layout)
            .filter(|r| r.record.as_deref() == Some(&f.record))
        {
            let Some(sr) = spec
                .regions_of(format, layout)
                .find(|s| s.record.as_deref() == Some(&src.record))
            else {
                continue;
            };
            let (dsize, ssize) = (size_of(&f.record), size_of(&src.record));
            for i in 0..r.count.unwrap_or(1) {
                let rec_at = base + r.offset + i * dsize;
                let src_at = base + sr.offset + i * ssize;
                let chunk = buf.get(src_at..src_at + ssize).ok_or_else(|| {
                    Error::parse(src_at, &sr.key, "the file ends inside the region")
                })?;
                let text = match codec.decode_field(src, chunk, At::new(src_at, &sr.key))? {
                    FieldValue::Value(Value::String(s)) => s.chars().take(t.chars).collect(),
                    _ => String::new(),
                };
                codec.encode_field(f, &Value::String(text), buf, rec_at)?;
                spans.push(Span {
                    kind: SpanKind::Text,
                    region: r.key.clone(),
                    at: rec_at + f.offset,
                    len: f.size,
                    in_region: i * dsize + f.offset,
                });
            }
        }
    }
    Ok(())
}

fn links(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    buf: &mut [u8],
    base: usize,
    spans: &mut Vec<Span>,
) -> Result<()> {
    let spec = codec.spec;
    for r in spec
        .regions_of(format, layout)
        .filter(|r| regenerates(r, model))
    {
        let (Some(l), Some(rec), Some(n)) = (&r.links, r.record.as_deref(), r.count) else {
            continue;
        };
        let size = spec.record(rec).map_or(0, |x| x.size);
        let field = |k: &str| {
            spec.field(k)
                .ok_or_else(|| Error::Spec(format!("region {}: unknown field {k}", r.key)))
        };
        let at = |i: usize, f: &Field| base + r.offset + i * size + f.offset;
        let mut live = Vec::new();
        for i in 0..n {
            let on = match l.ring.as_ref().and_then(|g| g.in_use.as_deref()) {
                None => true,
                Some(k) => {
                    let f = field(k)?;
                    let a = at(i, f);
                    let b = buf.get(a..a + f.size).ok_or_else(|| {
                        Error::parse(a, &r.key, "the file ends inside the region")
                    })?;
                    stored_int(f, b)?.is_some_and(|v| v != 0)
                }
            };
            if on {
                live.push(i);
            }
        }
        let mut write = |i: usize, f: &Field, v: i128, buf: &mut [u8]| -> Result<()> {
            put_stored_at(f, buf, at(i, f), v)?;
            spans.push(Span {
                kind: SpanKind::Link,
                region: r.key.clone(),
                at: at(i, f),
                len: f.size,
                in_region: i * size + f.offset,
            });
            Ok(())
        };
        for i in 0..n {
            if let Some(k) = &l.self_index {
                write(i, field(k)?, i as i128 + i128::from(l.base), buf)?;
            }
            if let Some(g) = &l.ring {
                let (nf, pf) = (field(&g.next)?, field(&g.previous)?);
                let (next, prev) = match live.iter().position(|&s| s == i) {
                    None => (i128::from(g.non_live), i128::from(g.non_live)),
                    Some(k) => (
                        live[(k + 1) % live.len()] as i128 + i128::from(l.base),
                        live[(k + live.len() - 1) % live.len()] as i128 + i128::from(l.base),
                    ),
                };
                write(i, nf, next, buf)?;
                write(i, pf, prev, buf)?;
            }
        }
    }
    Ok(())
}

/// A stored span that differs from what [`derive`] gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Kept {
    pub kind: SpanKind,
    pub region: String,
    /// Absolute offset of the span in the buffer.
    pub at: usize,
    /// Offset of the span from the start of its region.
    pub in_region: usize,
    /// The stored bytes.
    pub bytes: Vec<u8>,
    /// Offset of the first differing byte (absolute).
    pub first_diff: usize,
}

/// The spans of the part at `base` of `bytes` whose stored bytes differ from what [`derive`] gives from the stored
/// authoritative side.
pub fn kept_values(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    bytes: &[u8],
    base: usize,
) -> Result<Vec<Kept>> {
    let mut t = bytes.to_vec();
    let spans = derive(codec, format, layout, model, &mut t, base, true)?;
    let mut out = Vec::new();
    for s in spans {
        let (a, b) = (&bytes[s.at..s.at + s.len], &t[s.at..s.at + s.len]);
        if let Some(d) = a.iter().zip(b).position(|(x, y)| x != y) {
            out.push(Kept {
                kind: s.kind,
                region: s.region,
                at: s.at,
                in_region: s.in_region,
                bytes: a.to_vec(),
                first_diff: s.at + d,
            });
        }
    }
    out.sort_by_key(|k| k.at);
    Ok(out)
}

/// A copy (or first-characters field) that differs from its authoritative side: the key of the non-authoritative
/// region and the absolute offset of its first differing byte.
pub fn copy_differences(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    bytes: &[u8],
    base: usize,
) -> Result<Vec<(String, usize)>> {
    Ok(kept_values(codec, format, layout, model, bytes, base)?
        .into_iter()
        .filter(|k| k.kind != SpanKind::Link)
        .map(|k| (k.region, k.first_diff))
        .collect())
}

/// A ring or self-index field that differs from the regenerated value: the key of the region and the absolute offset
/// of the field. Only a model that regenerates has any.
pub fn link_differences(
    codec: &Codec,
    format: &str,
    layout: &str,
    model: &str,
    bytes: &[u8],
    base: usize,
) -> Result<Vec<(String, usize)>> {
    Ok(kept_values(codec, format, layout, model, bytes, base)?
        .into_iter()
        .filter(|k| k.kind == SpanKind::Link)
        .map(|k| (k.region, k.at))
        .collect())
}

/// The lossless-only list of kept spans: `{region, offset, hex}` (offset from the start of the region).
pub fn kept_to_value(kept: &[Kept]) -> Value {
    Value::Array(
        kept.iter()
            .map(|k| json!({"region": k.region, "offset": k.in_region, "hex": hex(&k.bytes)}))
            .collect(),
    )
}

/// Write the kept spans of a lossless document into the part at `base` of `buf` (after [`derive`]).
pub fn apply_kept(spec: &Spec, buf: &mut [u8], base: usize, list: Option<&Value>) -> Result<()> {
    let Some(list) = list else { return Ok(()) };
    let bad = |i: Option<usize>, m: &str| {
        Error::Document(match i {
            Some(i) => format!("stored_derived[{i}]: {m}"),
            None => format!("stored_derived: {m}"),
        })
    };
    for (i, e) in list
        .as_array()
        .ok_or_else(|| bad(None, "not a list"))?
        .iter()
        .enumerate()
    {
        let key = e.get("region").and_then(Value::as_str);
        let off = e.get("offset").and_then(Value::as_u64);
        let data = e.get("hex").and_then(Value::as_str).and_then(from_hex);
        let (Some(key), Some(off), Some(data)) = (key, off, data) else {
            return Err(bad(Some(i), "an entry needs region, offset and hex"));
        };
        let r = spec
            .region(key)
            .ok_or_else(|| bad(Some(i), "the entry names an unknown region"))?;
        let at = base + r.offset + off as usize;
        buf.get_mut(at..at + data.len())
            .ok_or_else(|| bad(Some(i), "the span lies outside the file"))?
            .copy_from_slice(&data);
    }
    Ok(())
}

/// The old name of [`copy_differences`] for the byte copies of a part: (copy key, original key, offset of the first
/// differing byte in the non-authoritative region), judged by the declared authority and transform.
pub fn copy_mismatches(
    spec: &Spec,
    format: &str,
    layout: &str,
    buf: &[u8],
) -> Vec<(String, String, usize)> {
    copy_pairs(spec, format, layout)
        .into_iter()
        .filter_map(|(c, o, at)| {
            let t = c.copy_transform.as_ref();
            let (auth, other) = if c.authority_is_copy() {
                (c, o)
            } else {
                (o, c)
            };
            // the original lies in the part at `at`, the copy in the part at 0
            let part = |r: &Region| if std::ptr::eq(r, o) { at } else { 0 };
            let a = slice(buf, part(auth), auth).ok()?;
            let b = slice(buf, part(other), other).ok()?;
            let want = if c.authority_is_copy() {
                untransform(t, a)
            } else {
                transform(t, a)
            };
            let at = want.iter().zip(b).position(|(x, y)| x != y)?;
            Some((other.key.clone(), auth.key.clone(), other.offset + at))
        })
        .collect()
}

#[cfg(test)]
#[path = "copies_tests.rs"]
mod tests;
