//! The read-back compare (driver rule 10): the bytes read after the write against the approved image. It leaves out
//! every volatile range of the layout's regions (capability F23) first; a differing byte is then tolerated only by a
//! commit-rewritten range or a per-bit mask that the compiled-in pack declares for the model (P32,
//! [`rigpack_proto::readback`]), and counted for that entry.

use rigpack_codec::volatile_spans;
use rigpack_proto::{Readback, Tolerance};
use rigpack_spec::Region;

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
