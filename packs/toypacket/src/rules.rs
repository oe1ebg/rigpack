//! The check rules of toypacket: the generic accounting of the image (size, directory, zero ranges, versions, enum
//! and range values) done from the directory of the file, and the container checksum and body.

use serde_json::Value;

use rigpack_codec::check::accounting::{known_versions, spec_regions, Mount};
use rigpack_codec::check::{codes, CheckRule, Ctx, Finding, Severity};
use rigpack_codec::format::walker::stored_int;

use crate::image::{self, IMAGE, LAYOUT};
use crate::seal::{self, CONTAINER};

static BOTH: [&str; 2] = [IMAGE, CONTAINER];

/// Rule `tp_image`: the findings of the image (in a container: of the decompressed image, with offsets inside it).
pub struct TpImageRule;

impl CheckRule for TpImageRule {
    fn key(&self) -> &'static str {
        "size"
    }

    fn code(&self) -> &'static str {
        codes::STRUCTURE
    }

    fn formats(&self) -> &'static [&'static str] {
        &BOTH
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let Some(d) = ctx.detected else {
            return Vec::new();
        };
        if d.format == IMAGE {
            image_findings(ctx, ctx.bytes)
        } else {
            container_findings(ctx)
        }
    }
}

/// Rule `tp_checksum` (code `tp-checksum`): the u16 sum of the stored body of a container.
pub struct TpChecksum;

impl CheckRule for TpChecksum {
    fn key(&self) -> &'static str {
        "tp_checksum"
    }

    fn code(&self) -> &'static str {
        "tp-checksum"
    }

    fn formats(&self) -> &'static [&'static str] {
        &[CONTAINER]
    }

    fn run(&self, ctx: &Ctx) -> Vec<Finding> {
        let spec = ctx.spec;
        let head = seal::header_size(spec);
        let at = seal::checksum_at(spec);
        let Some(stored) = ctx.bytes.get(at..at + 2) else {
            return Vec::new();
        };
        let body = ctx.bytes.get(head..).unwrap_or_default();
        if u16::from_le_bytes([stored[0], stored[1]]) == seal::checksum(body) {
            return Vec::new();
        }
        ctx.finding(
            "tp_checksum",
            Some(at),
            "tp_container.header",
            "the stored sum does not match the body",
        )
        .into_iter()
        .collect()
    }
}

fn container_findings(ctx: &Ctx) -> Vec<Finding> {
    let spec = ctx.spec;
    let bytes = ctx.bytes;
    let head = seal::header_size(spec);
    let mut out = Vec::new();
    if !seal::sane(spec, bytes) {
        out.push(ctx.emit(
            "tp_container",
            (codes::STRUCTURE, Severity::Error),
            Some(bytes.len()),
            CONTAINER,
            "the header does not name the body that follows it",
        ));
        return out;
    }
    let m = Mount {
        format: CONTAINER,
        layout: LAYOUT,
        base: 0,
    };
    out.extend(known_versions(ctx, &m, &spec_regions(spec, &m)));
    let Ok(key) = seal::key(spec) else {
        return out;
    };
    let want = spec
        .field("tp.container_header.image_len")
        .and_then(|f| stored_int(f, &bytes[f.offset..]).ok().flatten())
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0);
    match seal::decompress(&seal::xor(&bytes[head..], &key), want) {
        Ok(image) => out.extend(image_findings(ctx, &image)),
        Err((at, msg)) => out.push(ctx.emit(
            "tp_container",
            (codes::STRUCTURE, Severity::Error),
            Some(head + at),
            "tp_container.body",
            msg,
        )),
    }
    out
}

fn image_findings(ctx: &Ctx, bytes: &[u8]) -> Vec<Finding> {
    let spec = ctx.spec;
    let sub = Ctx {
        spec,
        codec: ctx.codec,
        bytes,
        detected: ctx.detected,
        document: None,
    };
    let structure = (codes::STRUCTURE, Severity::Error);
    let layout = match image::read_layout(spec, bytes) {
        Ok(l) => l,
        Err(e) => {
            return vec![ctx.emit("size", structure, Some(bytes.len()), IMAGE, e.to_string())];
        }
    };
    if bytes.len() != layout.total {
        let (at, what) = if bytes.len() < layout.total {
            (bytes.len(), "missing")
        } else {
            (layout.total, "trailing")
        };
        return vec![ctx.emit(
            "size",
            structure,
            Some(at),
            IMAGE,
            format!(
                "{what} bytes: the file has {} bytes, its header names {}",
                bytes.len(),
                layout.total
            ),
        )];
    }
    let problems = image::problems(spec, &layout);
    if !problems.is_empty() {
        return problems
            .into_iter()
            .map(|(at, msg)| {
                ctx.emit(
                    "tp_directory",
                    ("tp-directory", Severity::Error),
                    Some(at),
                    "tp_image.directory",
                    msg,
                )
            })
            .collect();
    }
    let mut out = Vec::new();
    for u in spec
        .undecoded
        .iter()
        .filter(|u| u.format == IMAGE && u.kind == "zero")
    {
        let (Some(off), Some(size), Some(region)) = (u.offset, u.size, u.regions.first()) else {
            continue;
        };
        if let Some(i) = bytes
            .get(off..off + size)
            .and_then(|b| b.iter().position(|&x| x != 0))
        {
            out.push(ctx.emit(
                "zero_range_nonzero",
                (codes::UNKNOWN_BYTES, Severity::Error),
                Some(off + i),
                region,
                "non-zero byte in a range that is zero in every file seen",
            ));
        }
    }
    if let Ok(regions) = image::regions(spec, bytes) {
        let m = Mount {
            format: IMAGE,
            layout: LAYOUT,
            base: 0,
        };
        out.extend(known_versions(&sub, &m, &regions));
    }
    for e in &layout.entries {
        let table = e.table.as_deref().unwrap_or_default();
        let Some((rec, _)) = image::table_def(spec, table) else {
            continue;
        };
        for i in 0..e.count {
            let at = e.offset + i * e.record_size;
            values(
                &sub,
                &rec,
                at,
                e.record_size,
                &format!("tp_image.{table}"),
                &mut out,
            );
        }
    }
    out
}

/// Enum and range checks of the fields of the record at `at` that lie inside its run-time size.
fn values(ctx: &Ctx, record: &str, at: usize, size: usize, region: &str, out: &mut Vec<Finding>) {
    for f in ctx
        .spec
        .record_fields(record)
        .into_iter()
        .filter(|f| f.offset + f.size <= size)
    {
        let shown = |v: String| if f.secret { "(secret)".to_owned() } else { v };
        if let Some(en) = f.enum_key.as_deref().and_then(|k| ctx.spec.enumeration(k)) {
            let slice = ctx.bytes.get(at + f.offset..at + f.offset + f.size);
            if let Some(raw) = slice.and_then(|s| stored_int(f, s).ok().flatten()) {
                let known = en.values.iter().any(|v| i128::from(v.value) == raw)
                    || en.raw_values.iter().any(|&r| i128::from(r) == raw);
                if !known {
                    out.push(ctx.emit(
                        "field_value",
                        (codes::VALUE, Severity::Error),
                        Some(at + f.offset),
                        region,
                        format!("code {} is not in the enum", shown(raw.to_string())),
                    ));
                }
            }
        }
        let (Some(range), Ok(Value::Number(n))) = (&f.range, ctx.codec.field_doc(f, ctx.bytes, at))
        else {
            continue;
        };
        let x = n.as_f64().unwrap_or(0.0);
        let get = |k: &str| range.get(k).and_then(Value::as_f64);
        if get("min").is_some_and(|m| x < m) || get("max").is_some_and(|m| x > m) {
            out.push(ctx.emit(
                "field_value",
                (codes::VALUE, Severity::Error),
                Some(at + f.offset),
                region,
                format!("{}: {} is outside its range", f.key, shown(x.to_string())),
            ));
        }
    }
}
