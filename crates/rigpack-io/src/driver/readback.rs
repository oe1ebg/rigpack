//! The read-back compare (driver rule 10): the bytes read after the write against the approved image. It leaves out
//! every volatile range of the layout's regions (capability F23) first; a differing byte is then tolerated only by a
//! commit-rewritten range or a per-bit mask that the compiled-in pack declares for the model (P32,
//! [`rigpack_proto::readback`]), and counted for that entry.
//!
//! The secret guard of step 5 (P48) is next to it ([`secret_diffs`]): the image to be written against the privileged
//! backup in every range of the identity's secret view.

use rigpack_codec::volatile_spans;
use rigpack_proto::{Readback, Tolerance};
use rigpack_spec::Region;

use super::SecretDiff;
use crate::error::DriverError;

/// The tolerance list of a read-back that only differs where the declarations allow it: every declared mask and
/// rewritten range of `decls` with its count. The first other differing byte outside the volatile ranges of
/// `regions` is an error that names its offset, its region, the expected and the read byte.
pub(crate) fn compare(
    expected: &[u8],
    read: &[u8],
    regions: &[Region],
    decls: &Readback,
) -> Result<Vec<Tolerance>, DriverError> {
    let spans = volatile_spans(regions);
    let volatile = |i: usize| {
        spans
            .iter()
            .any(|s| (s.offset..s.offset + s.size).contains(&i))
    };
    rigpack_proto::readback::compare(expected, read, volatile, decls).map_err(|d| {
        DriverError::ReadbackMismatch {
            offset: d.offset,
            region: regions
                .iter()
                .find(|r| (r.offset..r.offset + r.size).contains(&d.offset))
                .map(|r| r.key.clone())
                .unwrap_or_default(),
            expected: d.expected,
            read: d.read,
        }
    })
}

/// The secret views of `decls` whose bytes in `image` (the image to be written) differ from `backup` (the privileged
/// backup), in declaration order: one entry per view, with its first differing range and the key of the layout region
/// of `regions` at that offset (`image` when none holds it). A range that does not lie inside both images counts as
/// differing. Pure: it compares bytes and reports no byte value.
pub(crate) fn secret_diffs(
    image: &[u8],
    backup: &[u8],
    regions: &[Region],
    decls: &Readback,
) -> Vec<SecretDiff> {
    let bytes = |b: &[u8], s: &rigpack_proto::Span| {
        s.offset
            .checked_add(s.size)
            .and_then(|end| b.get(s.offset..end))
            .map(<[u8]>::to_vec)
    };
    decls
        .secret_view()
        .into_iter()
        .filter_map(|view| {
            let first = view.ranges.iter().find(|s| {
                let (a, b) = (bytes(image, s), bytes(backup, s));
                a.is_none() || a != b
            })?;
            Some(SecretDiff {
                key: view.key.clone(),
                offset: first.offset,
                size: first.size,
                region: regions
                    .iter()
                    .find(|r| (r.offset..r.offset + r.size).contains(&first.offset))
                    .map_or_else(|| "image".to_string(), |r| r.key.clone()),
            })
        })
        .collect()
}
