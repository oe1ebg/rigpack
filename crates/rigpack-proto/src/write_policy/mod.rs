//! The image-level write policy (SPEC R9, R10, ADR 0012): it compares the new image with the backup read from the
//! radio before any write machine exists.
//!
//! A byte may differ from the backup only inside a writable range and outside every preserved part. A preserved part
//! is a static range of the dictionary, or ranges a compiled-in pack resolver finds in the backup. A resolver result
//! can only add preserved bytes: the effective writable set is the declared writable set minus everything preserved,
//! so nothing a resolver returns widens it. A resolver range that leaves the image refuses the image.
//!
//! The result is an [`ApprovedImage`], the only input of [`crate::BlockClone::write`], or a [`PolicyRefusal`] that
//! names the offset and the region of the first offending byte.
//!
//! The model-access decision of P43 ([`access::decide`]) is the second rule of this module: a model's verification
//! status, its declared allowances and the explicit per-run flag, decided before any write session exists.
//!
//! The model-compatibility decision of P45 ([`compat::decide`]) is the third: the image's model against the radio's,
//! by the pack's compiled-in compatibility and variant sets, before the backup is saved.
//!
//! The radio-owned merge of P44 ([`preserve::build`]) is the fourth: it lays the parts the pack declares as the radio's
//! own into the image, from the backup, before the image is approved. It only moves bytes toward the backup, so it
//! never widens what this policy lets a write change.

pub mod access;
pub mod compat;
pub mod preserve;

pub use access::{decide as decide_model_access, status_word, AccessPath, AccessRefusal};
pub use compat::{decide as decide_compat, CompatDecision, CompatRefusal, ModelTexts};
pub use preserve::{build as build_preserved, PreserveRefusal};

use std::marker::PhantomData;
use std::ops::Range;

use thiserror::Error;

use crate::error::{ProtoError, Result};
use crate::gate::rules::{PartDef, PolicyDef, Rules};
use crate::gate::{load_rules, GatePack};

/// The region name of a byte outside every writable range and every preserved part.
pub const OUTSIDE: &str = "outside writable ranges";

/// A named pack function that finds preserved ranges in the backup image (for example table entries chosen from the
/// backup's layout). It can only add preserved bytes.
pub struct Resolver {
    /// The name preserved parts use in `resolver`.
    pub name: &'static str,
    /// The preserved ranges of `backup`.
    pub resolve: fn(backup: &[u8]) -> Vec<Range<usize>>,
}

/// Why the policy refused an image.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum PolicyRefusal {
    /// The new image and the backup differ in length.
    #[error("the image has {image} bytes, the backup {backup}")]
    Size {
        /// Length of the backup.
        backup: usize,
        /// Length of the new image.
        image: usize,
    },
    /// The first byte that differs from the backup where it may not.
    #[error("byte {offset:#06x} changed in {region}")]
    Changed {
        /// Offset in the image.
        offset: usize,
        /// The preserved part id, or [`OUTSIDE`].
        region: String,
    },
    /// A resolver returned a range that leaves the image.
    #[error("the resolver of {part} returned {start}..{end}, outside the {size}-byte image")]
    Resolver {
        /// The preserved part.
        part: String,
        /// Start of the range.
        start: usize,
        /// End of the range.
        end: usize,
        /// Size of the image.
        size: usize,
    },
}

/// An image the policy approved against a backup. Only the policy creates it.
///
/// ```compile_fail,E0451
/// let forged = rigpack_proto::write_policy::ApprovedImage { image: vec![0; 4], backup: vec![0; 4] };
/// ```
///
/// ```compile_fail,E0599
/// fn twice(a: &rigpack_proto::write_policy::ApprovedImage) -> rigpack_proto::write_policy::ApprovedImage {
///     a.clone()
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct ApprovedImage {
    image: Vec<u8>,
    backup: Vec<u8>,
    all_blocks: bool,
}

impl ApprovedImage {
    /// The approved bytes.
    pub fn image(&self) -> &[u8] {
        &self.image
    }

    /// The backup the image was approved against. The write run compares its own backup read with it.
    pub fn backup(&self) -> &[u8] {
        &self.backup
    }

    /// Mark the image to be written whole: every write block of the plan is sent, even with `partial_write` on.
    /// The marker changes neither the approved bytes nor the backup.
    pub fn all_blocks(mut self) -> ApprovedImage {
        self.all_blocks = true;
        self
    }

    /// Whether the image is marked to be written whole. A freshly approved image is not.
    pub fn is_all_blocks(&self) -> bool {
        self.all_blocks
    }
}

/// The image policy of the pack type `P`.
pub struct ImagePolicy<P: GatePack> {
    def: PolicyDef,
    resolvers: &'static [Resolver],
    pack: PhantomData<fn() -> P>,
}

/// The policy part of loaded and bound rules.
pub(crate) fn policy_of(rules: Rules) -> Result<PolicyDef> {
    rules.policy.ok_or_else(|| ProtoError::Rules {
        id: "image_policy".to_string(),
        message: "the pack declares no image policy, so nothing can be written".to_string(),
    })
}

impl<P: GatePack> ImagePolicy<P> {
    /// The policy of the pack type. Fails when the dictionary is invalid, the pack type's names do not fit it, or the
    /// dictionary declares no image policy.
    pub fn load() -> Result<ImagePolicy<P>> {
        load_rules(P::PROTOCOL, P::REFINEMENTS, P::RESOLVERS)
            .and_then(policy_of)
            .map(|def| ImagePolicy {
                def,
                resolvers: P::RESOLVERS,
                pack: PhantomData,
            })
    }

    /// Approve `image` against `backup`, or name the first offending byte.
    pub fn approve(
        &self,
        backup: &[u8],
        image: Vec<u8>,
    ) -> std::result::Result<ApprovedImage, PolicyRefusal> {
        approve(&self.def, self.resolvers, backup, image)
    }
}

pub(crate) fn approve(
    def: &PolicyDef,
    resolvers: &[Resolver],
    backup: &[u8],
    image: Vec<u8>,
) -> std::result::Result<ApprovedImage, PolicyRefusal> {
    let size = backup.len();
    if image.len() != size {
        return Err(PolicyRefusal::Size {
            backup: size,
            image: image.len(),
        });
    }
    let mut preserved: Vec<(&str, Range<usize>)> = Vec::new();
    for (id, part) in &def.preserved {
        // static ranges are checked against the plan's image size by the loader; a resolver range is checked here
        let (ranges, resolved): (Vec<Range<usize>>, bool) = match part {
            PartDef::Static(s, e) => (std::iter::once(*s..*e).collect(), false),
            PartDef::Resolver(name) => (
                resolvers
                    .iter()
                    .filter(|r| r.name == name)
                    .flat_map(|r| (r.resolve)(backup))
                    .collect(),
                true,
            ),
        };
        for r in ranges {
            if resolved && (r.start > r.end || r.end > size) {
                return Err(PolicyRefusal::Resolver {
                    part: id.clone(),
                    start: r.start,
                    end: r.end,
                    size,
                });
            }
            preserved.push((id, r));
        }
    }
    let offending = (0..size)
        .filter(|&i| backup[i] != image[i])
        .map(|offset| {
            let region = preserved
                .iter()
                .find(|(_, r)| r.contains(&offset))
                .map(|(id, _)| id.to_string());
            let writable = def
                .writable
                .iter()
                .any(|(_, s, e)| (*s..*e).contains(&offset));
            (offset, region, writable)
        })
        .find(|(_, region, writable)| region.is_some() || !writable);
    match offending {
        Some((offset, region, _)) => Err(PolicyRefusal::Changed {
            offset,
            region: region.unwrap_or_else(|| OUTSIDE.to_string()),
        }),
        None => Ok(ApprovedImage {
            image,
            backup: backup.to_vec(),
            all_blocks: false,
        }),
    }
}
