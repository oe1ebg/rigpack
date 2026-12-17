//! Generic byte accounting of `check` (SPEC R6, capability F17), driven by a pack's `fields.json` and
//! `undecoded.json`. It is radio-neutral: it knows regions, kinds, records, enums and ranges, nothing about any
//! format. A pack lists the rule [`ByteAccounting`] in its `check_rules()` (or calls [`account`] for a format that
//! is embedded in another one, with the offset of the embedded part as `base`).
//!
//! What it reports, with the generic code of each finding:
//!
//! * `structure`: the file has fewer or more bytes than its layout (missing or trailing bytes), or the regions do
//!   not tile the layout (a gap or an overlap: a pack that supplies run-time regions can get this wrong);
//! * `unknown-bytes`: a non-zero byte in a region of kind `zero`, or in a range of `undecoded.json` of kind `zero`;
//! * `known-undecoded` (warning): content in a listed `unknown` range that is neither zero nor one of its
//!   `values_seen`. Exception for both kinds: a range of `undecoded.json` that only a `field` places (no `regions`,
//!   `offset` and `size`) is skipped when that field has `derived: true`, because another field covers its bytes;
//! * `value`: an enum code that the enum lists neither as a value nor as a raw value (rule `field_enum`), a number
//!   outside the `range` of its field (rule `field_range`). A `check.json` entry of `field_value` serves as the
//!   entry of either when the pack has none for it, and the finding keeps that name. A finding has the document
//!   path of the field when the spec gives one (a table record, or a setting; the mount at offset 0 only);
//! * `unknown-version`: a version string that the `known_version` rule of `check.json` does not list (see
//!   [`known_versions`]).
//!
//! A rule that has an entry in the pack's `check.json` takes code and severity from it; one without an entry uses
//! the defaults of this module. Offsets are file offsets. Values of secret fields never appear in a message.
//!
//! A region that declares `in_use` (schema 0.1.15) gets the field-based undecoded ranges and the enum and range
//! checks only in its records that are in use; no other rule changes.
//!
//! The regions are the run-time regions of the format (`Format::regions`) when the rule runs from a detected file,
//! else those of the spec. A record is walked by its stride ([`record_stride`]): the record size of the spec for a
//! region that equals its spec region, else the size of the region divided by its count. A field of a record that
//! does not lie wholly inside the stride is not checked (the rule of `Codec::decode_record_sized`); sub-records
//! and counted arrays inside a record keep the sizes of the spec.

use serde_json::Value;

use rigpack_spec::{Field, Region, Spec, UndecodedRange, ValueSelect};

use super::{codes, CheckRule, Ctx, Finding, Severity};
use crate::format::walker::{hex, logical_index, stored_int};

/// File size against the layout (missing or trailing bytes).
pub const RULE_SIZE: &str = "size";
/// The regions tile the layout.
pub const RULE_TILING: &str = "tiling";
/// Non-zero byte in a zero range or region.
pub const RULE_ZERO: &str = "zero_range_nonzero";
/// Unexpected content in a listed unknown range.
pub const RULE_UNKNOWN: &str = "unknown_range_nonzero";
/// Enum code that the enum does not list. The rule key `field_value` is its compatibility alias.
pub const RULE_ENUM: &str = "field_enum";
/// Number outside the range of its field (below min, above max, off the step grid). `field_value` is its alias.
pub const RULE_RANGE: &str = "field_range";
/// Compatibility alias of [`RULE_ENUM`] and [`RULE_RANGE`]: an entry of this key applies to either when the pack has
/// no entry for the specific key, and the finding keeps this name.
pub const RULE_VALUE: &str = "field_value";
/// Version string that the pack does not list.
pub const RULE_VERSION: &str = "known_version";

/// Where the bytes of a format are inside the checked file.
#[derive(Debug, Clone, Copy)]
pub struct Mount<'a> {
    pub format: &'a str,
    pub layout: &'a str,
    /// Offset in the file of offset 0 of the format (an embedded image inside a container).
    pub base: usize,
}

/// The regions of the spec for the mount, in file order.
pub fn spec_regions(spec: &Spec, m: &Mount) -> Vec<Region> {
    let mut v: Vec<Region> = spec.regions_of(m.format, m.layout).cloned().collect();
    v.sort_by_key(|r| (r.offset, r.key.len()));
    v
}

/// The stride of the records of `region` (a region that has a record): the record size of the spec when the region
/// equals the spec's region of the same key or does not divide into its count, else the size divided by the count
/// (no count is one). `None` when the region has no record or the spec does not know it.
pub fn record_stride(spec: &Spec, region: &Region) -> Option<usize> {
    let rec = spec.record(region.record.as_deref()?)?;
    if spec.region(&region.key) == Some(region) {
        return Some(rec.size);
    }
    let n = region.count.unwrap_or(1).max(1);
    if region.size.is_multiple_of(n) && region.size / n > 0 {
        Some(region.size / n)
    } else {
        Some(rec.size)
    }
}

/// The generic rule: byte accounting and version strings of the detected format, at offset 0.
pub struct ByteAccounting;

impl CheckRule for ByteAccounting {
    fn key(&self) -> &'static str {
        RULE_SIZE
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        let m = Mount {
            format: &d.format,
            layout: &d.layout,
            base: 0,
        };
        let regions = match ctx.format {
            Some(f) => match f.regions(ctx.spec, ctx.bytes) {
                Ok(r) => r,
                // the structure is broken: the format's own rule reports it
                Err(_) => return Vec::new(),
            },
            None => spec_regions(ctx.spec, &m),
        };
        let mut out = account(ctx, &m, &regions);
        out.extend(known_versions(ctx, &m, &regions));
        out
    }
}

fn first_nonzero(bytes: &[u8]) -> Option<usize> {
    bytes.iter().position(|&b| b != 0)
}

/// Apply the generic rules to the part of the file that `m` names, with `regions` (normally [`spec_regions`]).
pub fn account(ctx: &Ctx, m: &Mount, regions: &[Region]) -> Vec<Finding> {
    let spec = ctx.spec;
    let Some(layout) = spec.format(m.format).and_then(|f| f.layout(m.layout)) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let avail = ctx.bytes.len().saturating_sub(m.base);
    if avail < layout.size || (avail > layout.size && !layout.variable) {
        let (at, what) = if avail < layout.size {
            (ctx.bytes.len(), "missing")
        } else {
            (m.base + layout.size, "trailing")
        };
        out.push(ctx.emit(
            RULE_SIZE,
            (codes::STRUCTURE, Severity::Error),
            Some(at),
            m.format,
            format!(
                "{what} bytes: the file has {avail} bytes, layout {} has {}",
                layout.name, layout.size
            ),
        ));
        return out;
    }
    tiling(
        ctx,
        m,
        (layout.size, avail),
        layout.variable,
        regions,
        &mut out,
    );
    for r in regions {
        let Some(bytes) = ctx.bytes.get(m.base + r.offset..m.base + r.offset + r.size) else {
            continue;
        };
        let listed = spec
            .undecoded
            .iter()
            .any(|u| u.format == m.format && u.regions.contains(&r.key) && u.offset.is_some());
        if r.kind == "zero" && !listed {
            span(ctx, &mut out, "zero", &r.key, m.base + r.offset, bytes, &[]);
        }
        if let Some(rec) = r.record.as_deref() {
            if matches!(r.kind.as_str(), "decoded" | "structure") {
                values(ctx, m, regions, r, rec, &mut out);
            }
        }
    }
    ranges(ctx, m, regions, &mut out);
    out
}

fn tiling(
    ctx: &Ctx,
    m: &Mount,
    (size, avail): (usize, usize),
    variable: bool,
    regions: &[Region],
    out: &mut Vec<Finding>,
) {
    let mut top: Vec<&Region> = regions.iter().filter(|r| r.parent.is_none()).collect();
    top.sort_by_key(|r| r.offset);
    let mut at = 0;
    for r in top {
        if r.offset != at {
            out.push(ctx.emit(
                RULE_TILING,
                (codes::STRUCTURE, Severity::Error),
                Some(m.base + at.min(r.offset)),
                &r.key,
                format!("the regions have a gap or overlap: expected offset {at}"),
            ));
        }
        at = r.offset + r.size;
    }
    let end = if variable { size.max(avail) } else { size };
    if at != end && !(variable && at < end) {
        out.push(ctx.emit(
            RULE_TILING,
            (codes::STRUCTURE, Severity::Error),
            Some(m.base + at.min(end)),
            m.format,
            format!("the regions end at {at}, the layout has {end} bytes"),
        ));
    }
}

/// One finding at the first non-zero byte of a zero range, or of an unknown range whose content is not known.
fn span(
    ctx: &Ctx,
    out: &mut Vec<Finding>,
    kind: &str,
    region: &str,
    file_off: usize,
    bytes: &[u8],
    values_seen: &[String],
) {
    let Some(i) = first_nonzero(bytes) else {
        return;
    };
    match kind {
        "zero" => out.push(ctx.emit(
            RULE_ZERO,
            (codes::UNKNOWN_BYTES, Severity::Error),
            Some(file_off + i),
            region,
            "non-zero byte in a range that is zero in every file seen",
        )),
        // an absent `values_seen` list counts as empty
        "unknown" if !values_seen.iter().any(|v| *v == hex(bytes)) => out.push(ctx.emit(
            RULE_UNKNOWN,
            (codes::KNOWN_UNDECODED, Severity::Warning),
            Some(file_off + i),
            region,
            "content of an undecoded range that has not been seen before",
        )),
        _ => {}
    }
}

fn ranges(ctx: &Ctx, m: &Mount, regions: &[Region], out: &mut Vec<Finding>) {
    let spec = ctx.spec;
    let own: Vec<&UndecodedRange> = spec
        .undecoded
        .iter()
        .filter(|u| u.format == m.format && u.layouts.iter().any(|l| l == m.layout))
        .collect();
    for u in &own {
        if let (Some(off), Some(size)) = (u.offset, u.size) {
            let Some(region) = u
                .regions
                .iter()
                .find(|k| regions.iter().any(|r| r.key == **k))
            else {
                continue;
            };
            if let Some(bytes) = ctx.bytes.get(m.base + off..m.base + off + size) {
                span(
                    ctx,
                    out,
                    &u.kind,
                    region,
                    m.base + off,
                    bytes,
                    &u.values_seen,
                );
            }
        } else if let Some(fkey) = u.field.as_deref() {
            let Some(f) = spec.field(fkey) else { continue };
            // a derived field is a view of bytes that another field covers: nothing in it is undecoded
            if f.derived {
                continue;
            }
            for r in regions
                .iter()
                .filter(|r| r.record.as_deref() == Some(&f.record))
            {
                let rsize = record_stride(spec, r).unwrap_or(0);
                if f.offset + f.size > rsize {
                    continue;
                }
                for i in 0..r.count.unwrap_or(1) {
                    if unused(ctx, m, regions, (r, rsize), i) {
                        continue;
                    }
                    let at = m.base + r.offset + i * rsize + f.offset;
                    let Some(mut bytes) = ctx.bytes.get(at..at + f.size).map(<[u8]>::to_vec) else {
                        continue;
                    };
                    if let Some(mask) = rigpack_spec::mask_of(f).ok().flatten() {
                        if let Some(b) = bytes.first_mut() {
                            *b &= (mask & 0xFF) as u8;
                        }
                    }
                    span(ctx, out, &u.kind, &r.key, at, &bytes, &u.values_seen);
                }
            }
        }
    }
}

/// Does region `r` declare (`in_use`) that its stored record `i` is not in use? The bitmap is read in the region
/// that holds its record, at the base of the mount; a field is read in the record itself. When the bytes cannot be
/// read, or the field does not lie inside the stride, the record counts as in use, as does every record of a region
/// without a declaration.
fn unused(
    ctx: &Ctx,
    m: &Mount,
    regions: &[Region],
    (r, rsize): (&Region, usize),
    i: usize,
) -> bool {
    let Some(u) = &r.in_use else { return false };
    let spec = ctx.spec;
    if let Some(f) = u.bitmap.as_deref().and_then(|k| spec.field(k)) {
        let n = logical_index(r, i);
        let Some(holder) = regions
            .iter()
            .find(|b| b.record.as_deref() == Some(&f.record) && b.count.is_none_or(|c| c == 1))
        else {
            return false;
        };
        let at = m.base + holder.offset + f.offset;
        let Some(byte) = ctx.bytes.get(at..at + f.size).and_then(|b| b.get(n / 8)) else {
            return false;
        };
        let bit = if f.bit_order.as_deref() == Some("msb0") {
            7 - n % 8
        } else {
            n % 8
        };
        return byte & (1 << bit) == 0;
    }
    if let Some(f) = u.field.as_deref().and_then(|k| spec.field(k)) {
        if f.offset + f.size > rsize {
            return false;
        }
        let at = m.base + r.offset + i * rsize + f.offset;
        let Some(bytes) = ctx.bytes.get(at..at + f.size) else {
            return false;
        };
        return matches!(stored_int(f, bytes), Ok(Some(0)));
    }
    false
}

/// Where the record being walked sits in the document, for the path of a finding.
#[derive(Clone)]
struct DocLoc {
    /// Dotted path of the record (a table entry or a parent field of a sub-record); `None` when it has none.
    prefix: Option<String>,
    /// A top-level record that is not a table record: its fields may be settings.
    settings: bool,
}

impl DocLoc {
    fn none() -> Self {
        DocLoc {
            prefix: None,
            settings: false,
        }
    }

    /// The document path of field `f` of the record.
    fn field(&self, spec: &Spec, f: &Field) -> Option<String> {
        let k = f.doc_key.as_deref()?;
        if let Some(p) = &self.prefix {
            return Some(format!("{p}.{k}"));
        }
        // the rule of the settings edit functions
        (self.settings
            && f.record.rsplit('.').next() == Some("settings")
            && crate::edit_api::setting_field(spec, k).is_some_and(|s| s.key == f.key))
        .then(|| format!("settings.{k}"))
    }

    /// The location of element `i` of the sub-record field `f`.
    fn child(&self, f: &Field, i: usize) -> DocLoc {
        let prefix = self.prefix.as_ref().and_then(|p| {
            let k = f.doc_key.as_deref()?;
            Some(if f.count.is_some() {
                format!("{p}.{k}.{i}")
            } else {
                format!("{p}.{k}")
            })
        });
        DocLoc {
            prefix,
            settings: false,
        }
    }
}

/// The rule that reports a violation: the entry of `specific` in `check.json`, else the entry of the alias
/// `field_value`, else `specific` with the kit defaults.
fn value_rule(ctx: &Ctx, specific: &'static str) -> &'static str {
    if ctx.spec.check_rule(specific).is_none() && ctx.spec.check_rule(RULE_VALUE).is_some() {
        RULE_VALUE
    } else {
        specific
    }
}

fn values(
    ctx: &Ctx,
    m: &Mount,
    regions: &[Region],
    r: &Region,
    record: &str,
    out: &mut Vec<Finding>,
) {
    let spec = ctx.spec;
    let rsize = record_stride(spec, r).unwrap_or(0);
    // paths only for the mount of the detected format at offset 0, and only for a record that one region holds
    let mounted = m.base == 0
        && ctx
            .detected
            .is_some_and(|d| d.format == m.format && d.layout == m.layout)
        && regions
            .iter()
            .filter(|x| x.record.as_deref() == Some(record))
            .count()
            == 1;
    let table = spec.tables.iter().find(|t| t.record == record);
    for i in 0..r.count.unwrap_or(1) {
        if unused(ctx, m, regions, (r, rsize), i) {
            continue;
        }
        let rec = m.base + r.offset + i * rsize;
        let loc = if !mounted {
            DocLoc::none()
        } else if let Some(t) = table {
            DocLoc {
                prefix: Some(format!("{}.{}", t.path, logical_index(r, i))),
                settings: false,
            }
        } else {
            DocLoc {
                prefix: None,
                settings: true,
            }
        };
        values_in(ctx, m, record, (rec, rsize), &r.key, (&loc, 0), out);
    }
}

/// The enum and range checks of the fields of `record` at `rec` (sub-records are followed).
fn values_in(
    ctx: &Ctx,
    m: &Mount,
    record: &str,
    (rec, limit): (usize, usize),
    region: &str,
    (loc, depth): (&DocLoc, usize),
    out: &mut Vec<Finding>,
) {
    let spec = ctx.spec;
    for f in spec.record_fields(record) {
        if f.offset + f.size > limit {
            continue;
        }
        if f.ty == "record" && depth < 4 {
            let Some(el) = f.element.as_deref() else {
                continue;
            };
            let size = spec.record(el).map_or(0, |x| x.size);
            for i in 0..f.count.unwrap_or(1) {
                let child = loc.child(f, i);
                values_in(
                    ctx,
                    m,
                    el,
                    (rec + f.offset + i * size, usize::MAX),
                    region,
                    (&child, depth + 1),
                    out,
                );
            }
            continue;
        }
        if f.count_from.is_some() || f.ty == "record" || f.ty == "union" {
            continue;
        }
        let path = loc.field(spec, f);
        if let Some(key) = &f.enum_key {
            enum_member(ctx, f, (key, 0), rec, region, path.as_deref(), out);
        }
        if let Some(vs) = &f.value_select {
            select_member(ctx, m, f, vs, (rec, region, path.as_deref()), out);
        }
        if let Some(range) = &f.range {
            if let Ok(v) = ctx.codec.field_doc(f, ctx.bytes, rec) {
                range_check(ctx, f, range, &v, (rec, path.as_deref()), region, out);
            }
        }
    }
}

/// The stored integer of the selector of `f` in the file: the same record at `rec`, else the one region of the mount
/// that places the selector's record.
fn selector_stored(ctx: &Ctx, m: &Mount, f: &Field, vs: &ValueSelect, rec: usize) -> Option<i128> {
    let sel = ctx.spec.field(&vs.selector)?;
    let at = if sel.record == f.record {
        rec + sel.offset
    } else {
        let r = ctx
            .spec
            .regions_of(m.format, m.layout)
            .find(|r| r.record.as_deref() == Some(sel.record.as_str()) && r.count.is_none())?;
        m.base + r.offset + sel.offset
    };
    stored_int(sel, ctx.bytes.get(at..)?).ok().flatten()
}

/// The value check of a field with a `value_select`: the stored value plus the offset of the case that its selector
/// picks is checked against the enum of the case; a case without enum has no check; a selector value without a case
/// is a finding.
fn select_member(
    ctx: &Ctx,
    m: &Mount,
    f: &Field,
    vs: &ValueSelect,
    (rec, region, path): (usize, &str, Option<&str>),
    out: &mut Vec<Finding>,
) {
    let Some(value) = selector_stored(ctx, m, f, vs, rec) else {
        return;
    };
    match vs.case(value) {
        Some(case) => {
            if let Some(key) = &case.enum_key {
                let offset = i128::from(case.offset.unwrap_or(0));
                enum_member(ctx, f, (key, offset), rec, region, path, out);
            }
        }
        None => {
            let mut fi = ctx.emit(
                value_rule(ctx, RULE_ENUM),
                (codes::VALUE, Severity::Error),
                Some(rec + f.offset),
                region,
                format!(
                    "{}: the selector {} holds {value}, which no case of its value_select names",
                    f.key, vs.selector
                ),
            );
            fi.path = path.map(str::to_owned);
            out.push(fi);
        }
    }
}

/// The enum check of a field: the stored value plus `offset` must be a value (or a declared raw value) of `key`.
fn enum_member(
    ctx: &Ctx,
    f: &Field,
    (key, offset): (&str, i128),
    rec: usize,
    region: &str,
    path: Option<&str>,
    out: &mut Vec<Finding>,
) {
    let Some(en) = ctx.spec.enumeration(key) else {
        return;
    };
    let n = f
        .count
        .filter(|_| f.ty != "bitmap" && f.ty != "bytes")
        .unwrap_or(1);
    let each = f.size / n;
    for k in 0..n {
        let at = rec + f.offset + k * each;
        let Some(slice) = ctx.bytes.get(at..at + each) else {
            continue;
        };
        let Ok(Some(raw)) = stored_int(f, slice) else {
            continue;
        };
        let known = i64::try_from(raw + offset)
            .map(|c| en.values.iter().any(|v| v.value == c) || en.raw_values.contains(&c))
            .unwrap_or(false);
        if !known {
            let shown = if f.secret {
                "(secret)".to_owned()
            } else {
                raw.to_string()
            };
            let mut fi = ctx.emit(
                value_rule(ctx, RULE_ENUM),
                (codes::VALUE, Severity::Error),
                Some(at),
                region,
                if offset == 0 {
                    format!("code {shown} is not in enum {key}")
                } else {
                    format!("code {shown} with the offset {offset} is not in enum {key}")
                },
            );
            fi.path = path.map(|p| {
                if f.count.is_some() && f.ty != "bitmap" && f.ty != "bytes" {
                    format!("{p}.{k}")
                } else {
                    p.to_owned()
                }
            });
            out.push(fi);
        }
    }
}

fn range_check(
    ctx: &Ctx,
    f: &Field,
    range: &Value,
    v: &Value,
    (at, path): (usize, Option<&str>),
    region: &str,
    out: &mut Vec<Finding>,
) {
    match v {
        Value::Array(items) => {
            let each = f.count.map_or(f.size, |n| f.size / n.max(1));
            for (k, item) in items.iter().enumerate() {
                let p = path.map(|p| format!("{p}.{k}"));
                range_check(
                    ctx,
                    f,
                    range,
                    item,
                    (at + k * each, p.as_deref()),
                    region,
                    out,
                );
            }
        }
        Value::Number(n) => {
            let Some(x) = n.as_f64() else { return };
            let get = |k: &str| range.get(k).and_then(Value::as_f64);
            let below = get("min").is_some_and(|m| x < m);
            let above = get("max").is_some_and(|m| x > m);
            let off_grid = get("step").is_some_and(|s| {
                s > 0.0 && ((x - get("min").unwrap_or(0.0)) / s).fract().abs() > 1e-9
            });
            if below || above || off_grid {
                let shown = if f.secret {
                    "(secret)".to_owned()
                } else {
                    x.to_string()
                };
                let mut fi = ctx.emit(
                    value_rule(ctx, RULE_RANGE),
                    (codes::VALUE, Severity::Error),
                    Some(at + f.offset),
                    region,
                    format!("{}: {shown} is outside its range", f.key),
                );
                fi.path = path.map(str::to_owned);
                out.push(fi);
            }
        }
        _ => {}
    }
}

/// Rule `known_version` of the pack's `check.json`: `params.checks` is a list of `{"field": <field key>, "known":
/// [<text>...]}`; the field (a text or number field of a record that a region of the mount holds) must have one of
/// the known values. A finding has the code `unknown-version` and the offset of the field.
pub fn known_versions(ctx: &Ctx, m: &Mount, regions: &[Region]) -> Vec<Finding> {
    let Some(checks) = ctx
        .spec
        .check_rule(RULE_VERSION)
        .and_then(|r| r.params.get("checks"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for c in checks {
        let (Some(fkey), Some(known)) = (
            c.get("field").and_then(Value::as_str),
            c.get("known").and_then(Value::as_array),
        ) else {
            continue;
        };
        let Some(f) = ctx.spec.field(fkey) else {
            continue;
        };
        for r in regions
            .iter()
            .filter(|r| r.record.as_deref() == Some(&f.record))
        {
            let rec = m.base + r.offset;
            let Ok(v) = ctx.codec.field_doc(f, ctx.bytes, rec) else {
                continue;
            };
            let text = match &v {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            let ok = known.iter().any(|k| match k {
                Value::String(s) => *s == text,
                other => format!("{other}") == text,
            });
            if !ok {
                out.push(ctx.emit(
                    RULE_VERSION,
                    (codes::UNKNOWN_VERSION, Severity::Error),
                    Some(rec + f.offset),
                    &r.key,
                    format!("{}: version {text:?} is not known", f.key),
                ));
            }
        }
    }
    out
}
