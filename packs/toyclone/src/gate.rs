//! The gate pack type of the TC-1 ([`TcGate`]): its rules and image policy are the `read_allowlist`, `write_set`,
//! `deny`, `opt_ins` and `image_policy` of `spec/protocol.json` (compiled in), plus one refinement and one
//! resolver in code. Every value is invented.

use std::ops::Range;

use rigpack_proto::{FrameView, GatePack, Refinement, Resolver};

use crate::{layout_of, toyclone_spec, IMAGE, PACK_ID};

/// The pack type of the TC-1 gate and image policy.
pub struct TcGate;

impl GatePack for TcGate {
    const ID: &'static str = PACK_ID;
    const PROTOCOL: &'static str = include_str!("../spec/protocol.json");
    const REFINEMENTS: &'static [Refinement] = &[Refinement {
        name: "tc_backlight_code",
        accepts: backlight_code,
    }];
    const RESOLVERS: &'static [Resolver] = &[Resolver {
        name: "tc_vendor_area",
        resolve: vendor_area,
    }];
}

/// Refinement `tc_backlight_code`: the value of a backlight set is a code of the `tc.backlight` enum.
pub fn backlight_code(frame: &FrameView<'_>) -> bool {
    frame
        .int("value")
        .and_then(|n| i64::try_from(n).ok())
        .is_some_and(|n| toyclone_spec().enum_name("tc.backlight", n).is_some())
}

/// Resolver `tc_vendor_area`: the vendor bytes of the backup's layout (from the model code of its header), or the
/// whole backup when its layout cannot be told.
pub fn vendor_area(backup: &[u8]) -> Vec<Range<usize>> {
    let spec = toyclone_spec();
    let region = layout_of(spec, IMAGE, backup).and_then(|layout| {
        let key = match layout.as_str() {
            "a" => "tc_image.vendor".to_string(),
            other => format!("tc_image.vendor_{other}"),
        };
        spec.region(&key).map(|r| r.offset..r.offset + r.size)
    });
    vec![region.unwrap_or(0..backup.len())]
}
