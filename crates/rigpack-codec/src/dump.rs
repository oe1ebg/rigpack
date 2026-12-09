//! `dump` (SPEC R5): one region of a file, by its key or name in the pack's `fields.json`, as a hex dump with offsets or
//! as the decoded fields of its record. Also the region views `diff` uses to tell which differing bytes a named
//! difference explains.
//!
//! A file is seen through one or more *views*: the file itself (regions of its own format), the radio image embedded in
//! a container (regions of the embedded format, offsets within the image) and a derived body (a decoded or
//! de-obfuscated byte string; regions of its own format, offsets within the body). A pack supplies the views
//! (`Format::views`). Region addressing, sizes and records all come from the spec;
//! the only rules in code are those named below.

use serde_json::{json, Map, Value};

use std::borrow::Cow;

use rigpack_spec::{Error, Region, Result, Spec};

use crate::check::accounting::record_stride;
use crate::format::walker::{self, At, Codec};
use crate::secrets::{self, Secrets};

/// One way of looking at the bytes of a file: the regions of `format` in `layout` over `bytes`.
#[derive(Debug, Clone)]
pub struct View<'a> {
    /// Format key whose regions apply (`demo_image`, ...).
    pub format: String,
    /// Layout name within that format.
    pub layout: String,
    /// The bytes the region offsets refer to.
    pub bytes: Cow<'a, [u8]>,
    /// Offset of `bytes[0]` in the file (0 for the file view and for the de-obfuscated body, whose bytes are not file bytes).
    pub base: usize,
    /// Keys of the regions of the parent view that this view replaces (a container region is not dumped as bytes
    /// twice).
    pub replaces: Option<String>,
    /// What the offsets are relative to, for the reader.
    pub note: Option<String>,
    /// True when the bytes are not bytes of the file (a decoded or de-obfuscated body): the offsets of the view then
    /// belong to a space of their own, named by the view's format.
    pub derived: bool,
    /// Regions the pack found at run time (`Format::regions`); `None`: the regions of the spec for the layout.
    pub regions: Option<Vec<Region>>,
}

/// A region of a view, with the range of its bytes resolved against the actual file.
#[derive(Debug, Clone)]
pub struct Resolved {
    pub region: Region,
    /// Index into the view list.
    pub view: usize,
    /// Range within the view's bytes (clamped to them).
    pub start: usize,
    pub end: usize,
    /// True when the region has sub-regions that tile it.
    pub has_children: bool,
}

/// What `dump` shows of a region.
#[derive(Debug, Clone)]
pub struct RegionDump {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub format: String,
    /// Offset of the first byte in the file (or in the body of a derived view, see `note`).
    pub offset: usize,
    pub size: usize,
    pub record: Option<String>,
    pub count: Option<usize>,
    pub note: Option<String>,
    pub bytes: Vec<u8>,
}

fn regions_of(spec: &Spec, view: &View) -> Vec<Region> {
    let mut v: Vec<Region> = match &view.regions {
        Some(r) => r.clone(),
        None => spec
            .regions
            .iter()
            .filter(|r| r.format == view.format && r.layouts.contains(&view.layout))
            .cloned()
            .collect(),
    };
    v.sort_by_key(|r| (r.offset, r.key.len()));
    v
}

/// Every region of every view with its bytes resolved. Rule (code): a region of size 0 with a `size_rule` runs to
/// the end of the bytes (variable trailers); every other region ends at `offset + size`.
pub fn resolve_all(spec: &Spec, views: &[View]) -> Vec<Resolved> {
    let mut out = Vec::new();
    for (vi, v) in views.iter().enumerate() {
        let all = regions_of(spec, v);
        for r in &all {
            let end = if r.size == 0 && r.size_rule.is_some() {
                v.bytes.len()
            } else {
                r.offset + r.size
            };
            let start = r.offset.min(v.bytes.len());
            out.push(Resolved {
                region: r.clone(),
                view: vi,
                start,
                end: end.min(v.bytes.len()),
                has_children: all
                    .iter()
                    .any(|c| c.parent.as_deref() == Some(r.key.as_str())),
            });
        }
    }
    out
}

/// The keys of all regions of a file (every view), in file order per view.
pub fn region_keys(spec: &Spec, views: &[View]) -> Vec<String> {
    resolve_all(spec, views)
        .iter()
        .map(|r| r.region.key.clone())
        .collect()
}

fn is_derived(v: &View) -> bool {
    v.derived
}

/// The regions of a file with their place (`regions` of the binding API): for every region of every view `key`, `name`,
/// `kind`, `format`, `offset`, `size`, `parent`, `space` and `note`. `parent` is the region that contains it: the
/// `parent` of the spec, else (for the regions of a radio image embedded in a container) the container region the view
/// replaces; it is never taken from offsets. `space` is `file` when the offsets are offsets of the bytes of the file,
/// else the format key of the derived byte string they belong to (the bytes are not in the file).
pub fn regions_json(spec: &Spec, vs: &[View]) -> Result<Value> {
    let rows = resolve_all(spec, vs)
        .iter()
        .map(|r| {
            let v = &vs[r.view];
            let derived = is_derived(v);
            let parent = r.region.parent.clone().or_else(|| {
                v.replaces
                    .clone()
                    .filter(|container| !derived && *container != r.region.key)
            });
            json!({
                "key": r.region.key,
                "name": r.region.name,
                "kind": r.region.kind,
                "format": r.region.format,
                "offset": v.base + r.start,
                "size": r.end.saturating_sub(r.start),
                "parent": parent,
                "space": if derived { v.format.as_str() } else { "file" },
                "note": v.note,
            })
        })
        .collect();
    Ok(Value::Array(rows))
}

/// Find a region by its `fields.json` key, by the key without the format prefix, or by its name (any case). The
/// primary view wins when a name occurs in several views.
pub fn find_region(spec: &Spec, vs: &[View], name: &str) -> Result<RegionDump> {
    let all = resolve_all(spec, vs);
    let short = |r: &Resolved| {
        r.region
            .key
            .strip_prefix(&format!("{}.", r.region.format))
            .map(str::to_owned)
    };
    let found = all
        .iter()
        .find(|r| r.region.key == name)
        .or_else(|| all.iter().find(|r| short(r).as_deref() == Some(name)))
        .or_else(|| {
            all.iter()
                .find(|r| r.region.name.eq_ignore_ascii_case(name))
        })
        .ok_or_else(|| {
            let keys: Vec<&str> = all.iter().map(|r| r.region.key.as_str()).collect();
            Error::Request(format!(
                "unknown region {name:?}; the regions of this file are: {}",
                keys.join(", ")
            ))
        })?;
    Ok(dump_of(vs, found))
}

fn dump_of(vs: &[View], r: &Resolved) -> RegionDump {
    let v = &vs[r.view];
    RegionDump {
        key: r.region.key.clone(),
        name: r.region.name.clone(),
        kind: r.region.kind.clone(),
        format: r.region.format.clone(),
        offset: v.base + r.start,
        size: r.end.saturating_sub(r.start),
        record: r.region.record.clone(),
        count: r.region.count,
        note: if r.region.secret {
            Some("secret region: the bytes are not shown".into())
        } else {
            v.note.clone()
        },
        // the bytes of a secret region are never shown (SPEC R20)
        bytes: if r.region.secret {
            Vec::new()
        } else {
            v.bytes[r.start..r.end.max(r.start)].to_vec()
        },
    }
}

/// Hex dump with offsets: 16 bytes per line, `offset  hex hex ...  |text|`; `offset` is the offset of `bytes[0]`.
pub fn hex_dump(bytes: &[u8], offset: usize) -> String {
    let mut s = String::new();
    for (i, row) in bytes.chunks(16).enumerate() {
        let hex: Vec<String> = row.iter().map(|b| format!("{b:02x}")).collect();
        let text: String = row
            .iter()
            .map(|&b| {
                if (0x20..0x7f).contains(&b) {
                    b as char
                } else {
                    '.'
                }
            })
            .collect();
        s.push_str(&format!(
            "{:08x}  {:<47}  |{text}|\n",
            offset + i * 16,
            hex.join(" ")
        ));
    }
    s
}

/// Decode `bytes` as `count` (or one) records of `record`, at region `key` and file offset `base`. Fields that stay
/// raw are listed under `_raw`.
fn decode_records(
    codec: &Codec,
    region: &Region,
    record: &str,
    bytes: &[u8],
    base: usize,
) -> Result<Value> {
    let (key, count) = (region.key.as_str(), region.count);
    let spec_size = codec
        .spec
        .record(record)
        .ok_or_else(|| Error::Spec(format!("unknown record {record}")))?
        .size;
    let size = record_stride(codec.spec, region).unwrap_or(spec_size);
    let one = |i: usize| -> Result<Value> {
        let at = At::new(base + i * size, key);
        let chunk = bytes
            .get(i * size..(i + 1) * size)
            .ok_or_else(|| Error::parse(at.offset, key, "region ends before the record"))?;
        let mut m = Map::new();
        let raw = if size == spec_size {
            codec.decode_record(record, chunk, at, &mut m)?
        } else {
            codec
                .decode_record_sized(record, chunk, size, at, &mut m)?
                .raw
        };
        // secret fields are redacted in a dump, too (SPEC R20)
        let mut entry = Value::Object(m);
        let mut throwaway = Secrets::new();
        secrets::redact_record(codec.spec, record, &mut entry, "", false, &mut throwaway);
        let Value::Object(mut m) = entry else {
            unreachable!()
        };
        if !raw.is_empty() {
            m.insert(
                "_raw".into(),
                Value::Array(
                    raw.iter()
                        .map(|r| json!({"field": r.field, "offset": r.offset, "hex": r.hex}))
                        .collect(),
                ),
            );
        }
        Ok(Value::Object(m))
    };
    match count {
        Some(n) => Ok(Value::Array((0..n).map(one).collect::<Result<Vec<_>>>()?)),
        None => one(0),
    }
}

/// The decoded fields of a region (`dump --decoded`): the record(s) the region holds through the walker; a region
/// that only groups sub-regions gives an object of its sub-regions (those without a record are listed as
/// `{"kind": ..., "size": ...}`); a region without any decoded structure is an error.
pub fn decoded(codec: &Codec, vs: &[View], name: &str) -> Result<Value> {
    let all = resolve_all(codec.spec, vs);
    let d = find_region(codec.spec, vs, name)?;
    let r = all
        .iter()
        .find(|r| r.region.key == d.key)
        .ok_or_else(|| Error::Spec("region vanished".into()))?;
    decoded_resolved(codec, vs, &all, r)
}

/// The selectors that lie in another record than the field they select for, read from the bytes of `view` (offsets of
/// the view's regions are relative to its bytes). A view whose bytes end before a selector gives what it can: the
/// field that needs the missing one then reports that its selectors are not known.
fn view_selectors(codec: &Codec, view: &View) -> walker::Selectors {
    codec
        .read_selectors(&view.format, &view.layout, &view.bytes, 0)
        .unwrap_or_default()
}

fn decoded_resolved(codec: &Codec, vs: &[View], all: &[Resolved], r: &Resolved) -> Result<Value> {
    let v = &vs[r.view];
    let selectors = view_selectors(codec, v);
    let codec = &(*codec).with_selectors(&selectors);
    if r.region.secret {
        return Ok(
            json!({"kind": r.region.kind, "secret": true, "size": r.end.saturating_sub(r.start)}),
        );
    }
    if let Some(rec) = &r.region.record {
        return decode_records(
            codec,
            &r.region,
            rec,
            &v.bytes[r.start..r.end.max(r.start)],
            v.base + r.start,
        );
    }
    let children: Vec<&Resolved> = all
        .iter()
        .filter(|c| c.view == r.view && c.region.parent.as_deref() == Some(r.region.key.as_str()))
        .collect();
    if children.is_empty() {
        return Err(Error::Request(format!(
            "region {} ({}) has no decoded fields; use --hex",
            r.region.key, r.region.kind
        )));
    }
    let mut m = Map::new();
    for c in children {
        let val = match decoded_resolved(codec, vs, all, c) {
            Ok(x) => x,
            Err(_) => json!({"kind": c.region.kind, "size": c.end.saturating_sub(c.start)}),
        };
        m.insert(c.region.key.clone(), val);
    }
    Ok(Value::Object(m))
}

/// JSON form of a dump (`--json`): the region facts plus `hex` (the bytes as one hex string).
pub fn dump_json(d: &RegionDump) -> Value {
    json!({
        "region": d.key,
        "name": d.name,
        "kind": d.kind,
        "format": d.format,
        "offset": d.offset,
        "size": d.size,
        "note": d.note,
        "hex": walker::hex(&d.bytes),
    })
}

/// Header line of the text hex dump.
pub fn dump_header(d: &RegionDump) -> String {
    let mut s = format!(
        "{} ({}), {}, offset {} (0x{:x}), {} bytes",
        d.key, d.name, d.kind, d.offset, d.offset, d.size
    );
    if let Some(n) = &d.note {
        s.push_str(&format!(" [{n}]"));
    }
    s
}

/// Differing byte ranges of two region contents, as `(offset within the slices, length)`: runs of positions where
/// the bytes differ or only one side has a byte.
pub fn byte_ranges(a: &[u8], b: &[u8]) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    for i in 0..a.len().max(b.len()) {
        if a.get(i) != b.get(i) {
            match out.last_mut() {
                Some((o, l)) if *o + *l == i => *l += 1,
                _ => out.push((i, 1)),
            }
        }
    }
    out
}

/// The decoded value of the records of a leaf region slice, per record element; `None` when the region has no record
/// or the bytes do not decode.
fn element_values(
    codec: &Codec,
    region: &Region,
    record: &str,
    bytes: &[u8],
) -> Option<Vec<Option<Value>>> {
    let (key, n) = (region.key.as_str(), region.count.unwrap_or(1));
    let spec_size = codec.spec.record(record)?.size;
    let size = record_stride(codec.spec, region).unwrap_or(spec_size);
    Some(
        (0..n)
            .map(|i| {
                let chunk = bytes.get(i * size..(i + 1) * size)?;
                let mut m = Map::new();
                let at = At::new(i * size, key);
                if size == spec_size {
                    codec.decode_record(record, chunk, at, &mut m).ok()?;
                } else {
                    codec
                        .decode_record_sized(record, chunk, size, at, &mut m)
                        .ok()?;
                }
                Some(Value::Object(m))
            })
            .collect(),
    )
}

/// One range of bytes that differs between two files and that no decoded field of its region explains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnexplainedRange {
    /// Offset in the file (in the body for a derived view, see the region's view note).
    pub offset: usize,
    pub length: usize,
    /// The leaf region the range lies in.
    pub region: String,
}

/// The differing bytes of two parsed files that the decoded fields do not explain. Rule (code): the files are compared
/// leaf region by leaf region (a region that tiles into sub-regions, or that a view replaces, is not compared as a
/// whole); within a region that holds records, a record whose decoded fields differ is *explained* (the named
/// differences list it), every other differing byte is reported; a variable-length region whose length changed is one
/// range; regions without records (unknown, zero, unused,
/// structure) report every differing byte. Both files must have the same format and layout, else `None`.
pub fn unexplained_ranges(
    codec: &Codec,
    ov: &[View],
    nv: &[View],
) -> Result<Option<Vec<UnexplainedRange>>> {
    if ov.is_empty()
        || nv.is_empty()
        || ov[0].format != nv[0].format
        || ov[0].layout != nv[0].layout
    {
        return Ok(None);
    }
    if ov.len() != nv.len() || ov.iter().zip(nv).any(|(a, b)| a.layout != b.layout) {
        return Ok(None);
    }
    let (oa, na) = (resolve_all(codec.spec, ov), resolve_all(codec.spec, nv));
    let replaced: Vec<&str> = ov.iter().filter_map(|v| v.replaces.as_deref()).collect();
    let mut out = Vec::new();
    for o in &oa {
        if o.has_children || replaced.contains(&o.region.key.as_str()) {
            continue;
        }
        let Some(n) = na
            .iter()
            .find(|n| n.view == o.view && n.region.key == o.region.key)
        else {
            continue;
        };
        let (ob, nb) = (
            &ov[o.view].bytes[o.start..o.end.max(o.start)],
            &nv[n.view].bytes[n.start..n.end.max(n.start)],
        );
        if ob == nb {
            continue;
        }
        let base = ov[o.view].base;
        // a variable-length region (it has a `size_rule`) whose length changed shifts its content: a byte-wise
        // comparison would list noise, so the whole region is reported as one range
        if o.region.size_rule.is_some() && ob.len() != nb.len() {
            out.push(UnexplainedRange {
                offset: base + o.start,
                length: ob.len().max(nb.len()),
                region: o.region.key.clone(),
            });
            continue;
        }
        let elems = o.region.record.as_deref().and_then(|rec| {
            let size = record_stride(codec.spec, &o.region)?;
            let (so, sn) = (
                view_selectors(codec, &ov[o.view]),
                view_selectors(codec, &nv[n.view]),
            );
            let ev_o = element_values(&(*codec).with_selectors(&so), &o.region, rec, ob)?;
            let ev_n = element_values(&(*codec).with_selectors(&sn), &n.region, rec, nb)?;
            (size > 0).then_some((size, ev_o, ev_n))
        });
        match elems {
            Some((size, ev_o, ev_n)) if ob.len() == nb.len() => {
                // per record: decoded values differ -> explained; else the differing bytes are unexplained
                for (i, (a, b)) in ev_o.iter().zip(&ev_n).enumerate() {
                    let (lo, hi) = (i * size, ((i + 1) * size).min(ob.len()));
                    if lo >= hi || ob[lo..hi] == nb[lo..hi] {
                        continue;
                    }
                    if a.is_some() && b.is_some() && a != b {
                        continue;
                    }
                    for (off, len) in byte_ranges(&ob[lo..hi], &nb[lo..hi]) {
                        out.push(UnexplainedRange {
                            offset: base + o.start + lo + off,
                            length: len,
                            region: o.region.key.clone(),
                        });
                    }
                }
                // bytes behind the last whole record (a region larger than its records) are compared plainly
                let covered = size * ev_o.len();
                if covered < ob.len() {
                    for (off, len) in byte_ranges(&ob[covered..], &nb[covered..]) {
                        out.push(UnexplainedRange {
                            offset: base + o.start + covered + off,
                            length: len,
                            region: o.region.key.clone(),
                        });
                    }
                }
            }
            _ => {
                for (off, len) in byte_ranges(ob, nb) {
                    out.push(UnexplainedRange {
                        offset: base + o.start + off,
                        length: len,
                        region: o.region.key.clone(),
                    });
                }
            }
        }
    }
    Ok(Some(out))
}

#[cfg(test)]
#[path = "dump_tests.rs"]
mod tests;
