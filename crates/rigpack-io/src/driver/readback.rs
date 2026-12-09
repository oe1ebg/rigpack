//! The read-back compare (driver rule 10): the bytes read after the write against the approved image. It leaves out
//! every volatile range of the layout's regions (capability F23) first; a differing byte is then tolerated only by a
//! commit-rewritten range or a per-bit mask that the compiled-in pack declares for the model (P32,
//! [`rigpack_proto::readback`]), and counted for that entry.
//!
//! The secret guard of step 5 (P48) is next to it ([`secret_diffs`]): the image to be written against the privileged
//! backup in every range of the identity's secret view.

use rigpack_codec::volatile_spans;
use rigpack_proto::{Outcome, ProtoError, Readback, Tolerance};
use rigpack_spec::Region;

use super::SecretDiff;
use crate::error::DriverError;

/// The tolerance list of a read-back that only differs where the declarations allow it: every declared mask and
/// rewritten range of `decls` with its count. The first other differing byte outside the volatile ranges of
/// `regions` is an error that names its offset, its region, the expected and the read byte.
///
/// `verification` holds the bytes of the model's verification read (schema 0.3.29, ADR 0039), `None` without one.
/// Inside its replaced ranges a byte is compared exactly ([`rigpack_proto::readback::compare_verified`]); a model that
/// declares a verification read and gets no bytes fails at its first replaced byte.
pub(crate) fn compare(
    expected: &[u8],
    read: &[u8],
    verification: Option<&[u8]>,
    regions: &[Region],
    decls: &Readback,
) -> Result<Vec<Tolerance>, DriverError> {
    let spans = volatile_spans(regions);
    let volatile = |i: usize| {
        spans
            .iter()
            .any(|s| (s.offset..s.offset + s.size).contains(&i))
    };
    rigpack_proto::readback::compare_verified(expected, read, verification, volatile, decls)
        .map_err(|d| DriverError::ReadbackMismatch {
            offset: d.offset,
            region: regions
                .iter()
                .find(|r| (r.offset..r.offset + r.size).contains(&d.offset))
                .map(|r| r.key.clone())
                .unwrap_or_default(),
            expected: d.expected,
            read: d.read,
        })
}

/// The name of the verification-read session (schema 0.3.29, ADR 0039).
pub(crate) const VERIFICATION: &str = "verification";

/// The bytes of a verification read's outcome: an image of exactly `size` bytes (the declared ranges, in range
/// order). Any other outcome, a short or a long image included, is a failed read-back (a `pack` error naming the
/// session), never a success.
pub(crate) fn verification_of(size: usize, outcome: Outcome) -> Result<Vec<u8>, DriverError> {
    match outcome {
        Outcome::Image(bytes) if bytes.len() == size => Ok(bytes),
        _ => Err(DriverError::Pack(ProtoError::Spec {
            step: VERIFICATION.to_string(),
            message: format!(
                "a verification read ends with an image of {size} bytes (its declared ranges)"
            ),
        })),
    }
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
