//! The check rules of toyclone. The generic byte accounting does most of the work (`rigpack_codec::check::accounting`);
//! the rules here add what only this pack knows: the container checksum, the copy of the settings and the slot
//! bitmaps against the slot content.

use std::collections::HashSet;

use serde_json::Value;

use rigpack_codec::check::accounting::{account, known_versions, spec_regions, Mount, RULE_SIZE};
use rigpack_codec::check::{codes, CheckRule, Ctx, Finding, Severity};
use rigpack_codec::format::copy_mismatches;
use rigpack_codec::format::walker::stored_index;
use rigpack_spec::Region;

use crate::formats::{container_sum, image_base, layout_of, CONTAINER, IMAGE, ZONES};

static BOTH: [&str; 2] = [IMAGE, CONTAINER];
static ACCOUNTED: [&str; 3] = [IMAGE, CONTAINER, ZONES];

/// The layout and the offset of the image part of the checked file.
fn image_part(ctx: &Ctx) -> Option<(String, usize)> {
    let d = ctx.detected?;
    let layout = layout_of(ctx.spec, &d.format, ctx.bytes)?;
    let base = if d.format == CONTAINER {
        image_base(&ctx.codec)
    } else {
        0
    };
    Some((layout, base))
}

/// Rule `byte_accounting`: sizes, tiling, zero and unknown ranges, enum and range values and version strings of the
/// file, and of the image inside a container. It works from the content, so it also reports a truncated file.
pub struct TcAccounting;

impl CheckRule for TcAccounting {
    fn key(&self) -> &'static str {
        RULE_SIZE
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &ACCOUNTED
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        let Some(layout) = layout_of(ctx.spec, &d.format, ctx.bytes) else {
            return vec![ctx.emit(
                RULE_SIZE,
                (codes::STRUCTURE, Severity::Error),
                Some(ctx.bytes.len()),
                &d.format,
                "the model code and the size name no layout",
            )];
        };
        let m = Mount {
            format: &d.format,
            layout: &layout,
            base: 0,
        };
        let regions = spec_regions(ctx.spec, &m);
        let mut out = account(ctx, &m, &regions);
        out.extend(known_versions(ctx, &m, &regions));
        if d.format == CONTAINER && !out.iter().any(|f| f.rule == RULE_SIZE) {
            // the embedded image is accounted for at its own offset, with only its own bytes in view
            let base = image_base(&ctx.codec);
            let size = ctx
                .spec
                .format(IMAGE)
                .and_then(|f| f.layout(&layout))
                .map_or(0, |l| l.size);
            let sub = Ctx {
                spec: ctx.spec,
                codec: ctx.codec,
                bytes: &ctx.bytes[..(base + size).min(ctx.bytes.len())],
                detected: ctx.detected,
                document: None,
                format: None,
            };
            let im = Mount {
                format: IMAGE,
                layout: &layout,
                base,
            };
            let regions = spec_regions(ctx.spec, &im);
            out.extend(account(&sub, &im, &regions));
            out.extend(known_versions(&sub, &im, &regions));
        }
        out
    }
}

/// Rule `tc_copy`: the copy of the settings equals the settings (data stored twice).
pub struct TcCopy;

impl CheckRule for TcCopy {
    fn key(&self) -> &'static str {
        "tc_copy"
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &BOTH
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some((layout, base)) = image_part(ctx) else {
            return Vec::new();
        };
        let mut found = copy_mismatches(
            ctx.spec,
            IMAGE,
            &layout,
            ctx.bytes.get(base..).unwrap_or_default(),
        );
        for f in &mut found {
            f.2 += base;
        }
        // a container also repeats the settings of its embedded image (a copy across the embedded format)
        if ctx.detected.is_some_and(|d| d.format == CONTAINER) {
            found.extend(copy_mismatches(ctx.spec, CONTAINER, &layout, ctx.bytes));
        }
        found
            .into_iter()
            .filter_map(|(copy, orig, at)| {
                ctx.finding("tc_copy", Some(at), &copy, format!("differs from {orig}"))
            })
            .collect()
    }
}

/// Rule `tc_checksum` (code `bad-checksum`): the u16 sum at the end of a container.
pub struct TcChecksum;

impl CheckRule for TcChecksum {
    fn key(&self) -> &'static str {
        "tc_checksum"
    }

    fn code(&self) -> &'static str {
        "bad-checksum"
    }

    fn formats(&self) -> &'static [&'static str] {
        &[CONTAINER]
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let b = ctx.bytes;
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        if b.len() < 2 {
            return Vec::new();
        }
        let at = b.len() - 2;
        let stored = u16::from_le_bytes([b[at], b[at + 1]]);
        if stored == container_sum(b) {
            return Vec::new();
        }
        let region = ctx
            .spec
            .regions_of(CONTAINER, &d.layout)
            .find(|r| r.key.starts_with("tc_container.checksum"))
            .map_or(CONTAINER, |r| r.key.as_str());
        ctx.finding(
            "tc_checksum",
            Some(at),
            region,
            "the stored sum does not match the bytes before it",
        )
        .into_iter()
        .collect()
    }
}

/// Rule `tc_load_length` (code `bad-load-length`): a stored `length_of` field of the container (the load length)
/// that differs from the size of the region the layout places. A build writes the right value.
pub struct TcLoadLength;

impl CheckRule for TcLoadLength {
    fn key(&self) -> &'static str {
        "tc_load_length"
    }

    fn code(&self) -> &'static str {
        "bad-load-length"
    }

    fn formats(&self) -> &'static [&'static str] {
        &[CONTAINER]
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        let spec = ctx.spec;
        let mut out = Vec::new();
        for f in spec.fields.iter().filter(|f| !f.length_of.is_empty()) {
            let (Some(holder), Some(target)) = (
                spec.regions_of(CONTAINER, &d.layout)
                    .find(|r| r.record.as_deref() == Some(f.record.as_str())),
                spec.length_of_region(f, CONTAINER, &d.layout),
            ) else {
                continue;
            };
            let at = holder.offset + f.offset;
            let Some(stored) = ctx.bytes.get(at..).and_then(|b| {
                rigpack_codec::format::walker::stored_int(f, b)
                    .ok()
                    .flatten()
            }) else {
                continue;
            };
            if stored != target.size as i128 {
                out.extend(ctx.finding(
                    "tc_load_length",
                    Some(at),
                    &holder.key,
                    format!(
                        "the load length is {stored}, the embedded image has {} bytes",
                        target.size
                    ),
                ));
            }
        }
        out
    }
}

/// Rule `tc_bitmap` (code `bitmap-inconsistent`): a skipped slot must be used, and a used slot must not have the
/// placeholder name of an empty slot. A deleted (stale) slot, with its used bit off, is fine.
pub struct TcBitmap;

fn bits(ctx: &Ctx, field: &str, rec_at: usize) -> Option<(HashSet<usize>, usize)> {
    let f = ctx.spec.field(field)?;
    let v = ctx.codec.field_doc(f, ctx.bytes, rec_at).ok()?;
    let set = v
        .as_array()?
        .iter()
        .filter_map(Value::as_u64)
        .map(|n| n as usize)
        .collect();
    Some((set, rec_at + f.offset))
}

impl CheckRule for TcBitmap {
    fn key(&self) -> &'static str {
        "tc_bitmap"
    }

    fn code(&self) -> &'static str {
        "bitmap-inconsistent"
    }

    fn formats(&self) -> &'static [&'static str] {
        &BOTH
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some((layout, base)) = image_part(ctx) else {
            return Vec::new();
        };
        let regions: Vec<&Region> = ctx.spec.regions_of(IMAGE, &layout).collect();
        let find = |rec: &str| regions.iter().find(|r| r.record.as_deref() == Some(rec));
        let (Some(bm), Some(ch)) = (
            find("tc.bitmaps"),
            regions
                .iter()
                .find(|r| r.key.starts_with("tc_image.channels")),
        ) else {
            return Vec::new();
        };
        let (Some((used, used_at)), Some((skip, skip_at))) = (
            bits(ctx, "tc.bitmaps.used", base + bm.offset),
            bits(ctx, "tc.bitmaps.skip", base + bm.offset),
        ) else {
            return Vec::new();
        };
        let (Some(name), Some(rec)) = (
            ctx.spec.field("tc.channel_a.name"),
            ch.record.as_deref().and_then(|k| ctx.spec.record(k)),
        ) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        let slots = ch.count.unwrap_or(0);
        let mut skipped: Vec<_> = skip.into_iter().filter(|n| *n < slots).collect();
        skipped.sort_unstable();
        for n in skipped.into_iter().filter(|n| !used.contains(n)) {
            out.extend(ctx.finding(
                "tc_bitmap",
                Some(skip_at + n / 8),
                &bm.key,
                format!("slot {n} is skipped but not used"),
            ));
        }
        let mut in_use: Vec<_> = used.iter().copied().filter(|n| *n < slots).collect();
        in_use.sort_unstable();
        for n in in_use {
            let at = base + ch.offset + stored_index(ch, n) * rec.size;
            let empty = ctx
                .codec
                .field_doc(name, ctx.bytes, at)
                .is_ok_and(|v| v.is_null());
            if empty {
                out.extend(ctx.finding(
                    "tc_bitmap",
                    Some(used_at + n / 8),
                    &bm.key,
                    format!("slot {n} is used but has the placeholder name of an empty slot"),
                ));
            }
        }
        out
    }
}
