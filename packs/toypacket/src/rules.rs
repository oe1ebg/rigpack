//! The check rules of toypacket: the image size against its header, the directory, the container header and body and
//! the container checksum. Zero ranges, versions, enum and range values come from the generic `ByteAccounting`,
//! which walks the run-time regions of the image; for the image inside a container this rule calls the same
//! accounting on the decompressed bytes.

use rigpack_codec::check::accounting::{account, known_versions, spec_regions, Mount};
use rigpack_codec::check::{codes, CheckRule, Ctx, Finding, Severity};
use rigpack_codec::format::walker::stored_int;

use crate::image::{self, IMAGE, LAYOUT};
use crate::seal::{self, CONTAINER};

static BOTH: [&str; 2] = [IMAGE, CONTAINER];

/// Rule `tp_image`: the findings of the image (in a container: of the decompressed image, with offsets inside it).
pub struct TpImageRule;

impl CheckRule for TpImageRule {
    fn key(&self) -> &'static str {
        "tp_image"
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
            image_findings(ctx, ctx.bytes, false)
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
        Ok(image) => out.extend(image_findings(ctx, &image, true)),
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

/// The image checks of this pack; `embedded` (an image in a container) adds the generic accounting of the image,
/// which `ByteAccounting` does itself for a plain image.
fn image_findings(ctx: &Ctx, bytes: &[u8], embedded: bool) -> Vec<Finding> {
    let spec = ctx.spec;
    let sub = Ctx {
        spec,
        codec: ctx.codec,
        bytes,
        detected: ctx.detected,
        document: None,
        format: None,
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
    if embedded {
        if let Ok(regions) = image::regions(spec, bytes) {
            let m = Mount {
                format: IMAGE,
                layout: LAYOUT,
                base: 0,
            };
            out.extend(account(&sub, &m, &regions));
            out.extend(known_versions(&sub, &m, &regions));
        }
    }
    out
}
