//! The gate pack type of the TP-1 ([`TpGate`]): its rules and image policy are the `read_allowlist`, `write_set`,
//! `deny`, `opt_ins` and `image_policy` of `spec/protocol.json` (compiled in), plus one resolver in code. The pack
//! registers no refinement: every rule is a structured matcher of the spec. Every value is invented.

use std::ops::Range;

use rigpack_proto::{GatePack, Refinement, Resolver};

use crate::image::read_layout;
use crate::{tp_spec, PACK_ID};

/// The pack type of the TP-1 gate and image policy.
pub struct TpGate;

impl GatePack for TpGate {
    const ID: &'static str = PACK_ID;
    const PROTOCOL: &'static str = include_str!("../spec/protocol.json");
    const REFINEMENTS: &'static [Refinement] = &[];
    const RESOLVERS: &'static [Resolver] = &[Resolver {
        name: "tp_locked_zones",
        resolve: locked_zones,
    }];
}

/// The whole backup as one preserved range.
fn whole(backup: &[u8]) -> Vec<Range<usize>> {
    std::iter::once(0..backup.len()).collect()
}

/// Resolver `tp_locked_zones`: the zone records of the backup whose locked bit is set (radio-owned records). A backup
/// whose directory cannot be read, or whose tables leave the backup, has its whole image preserved.
pub fn locked_zones(backup: &[u8]) -> Vec<Range<usize>> {
    let spec = tp_spec();
    let Ok(layout) = read_layout(spec, backup) else {
        return whole(backup);
    };
    if layout
        .entries
        .iter()
        .any(|e| e.offset + e.len() > backup.len())
    {
        return whole(backup);
    }
    let locked = spec
        .field("tp.zone.locked")
        .expect("the spec has the zone field `locked`");
    let mask = locked
        .mask
        .as_deref()
        .and_then(|m| u8::from_str_radix(m.trim_start_matches("0x"), 16).ok())
        .unwrap_or(1);
    layout
        .entries
        .iter()
        .filter(|e| e.table.as_deref() == Some("zones") && e.record_size > locked.offset)
        .flat_map(|e| {
            (0..e.count).map(move |i| {
                let start = e.offset + i * e.record_size;
                start..start + e.record_size
            })
        })
        .filter(|r| backup[r.start + locked.offset] & mask != 0)
        .collect()
}
