//! The read-back compare: the bytes read after the write against the approved image, leaving out every volatile
//! range of the layout's regions (capability F23).

use rigpack_codec::volatile_spans;
use rigpack_spec::Region;

use crate::error::DriverError;

/// The first byte of `read` that differs from `expected` outside the volatile ranges of `regions`, as an error that
/// names its offset, its region, the expected and the read byte.
pub(crate) fn compare(expected: &[u8], read: &[u8], regions: &[Region]) -> Result<(), DriverError> {
    let spans = volatile_spans(regions);
    let volatile = |i: usize| {
        spans
            .iter()
            .any(|s| (s.offset..s.offset + s.size).contains(&i))
    };
    expected
        .iter()
        .zip(read)
        .enumerate()
        .find(|&(i, (e, r))| e != r && !volatile(i))
        .map_or(Ok(()), |(offset, (&expected, &read))| {
            Err(DriverError::ReadbackMismatch {
                offset,
                region: regions
                    .iter()
                    .find(|r| (r.offset..r.offset + r.size).contains(&offset))
                    .map(|r| r.key.clone())
                    .unwrap_or_default(),
                expected,
                read,
            })
        })
}
