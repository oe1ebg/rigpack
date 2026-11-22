//! What a pack supplies to the driver of `rigpack-io` (SPEC R10, ADR 0014): [`DriverPack`], an extension of the
//! compiled-in gate pack type [`GatePack`].
//!
//! The driver is radio-neutral. It learns the identity of an image (model, firmware, size) from the pack, gets its
//! read and write machines from the pack's factories, gates every frame with the pack's [`Session`] and leaves the
//! volatile ranges of the pack's regions out of the read-back compare. A write machine is built only from an
//! [`ApprovedImage`]: no item of this trait takes raw image bytes for writing.
//!
//! A pack whose write session announces a length (a transfer length, say) can tell the driver through
//! [`DriverPack::announced`]. The driver then narrows that session bound for the rest of the write session (ADR 0012,
//! ADR 0014): a bound only narrows, never widens, and a bound the static session lacks is never added.

use rigpack_spec::Region;

use crate::error::Result;
use crate::gate::{GatePack, Session};
use crate::machine::Machine;
use crate::write_policy::ApprovedImage;

/// The identity of an image or of a radio's backup, as the pack reads it from the bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    /// The model (a code of the pack's spec).
    pub model: String,
    /// The firmware, as the image holds it.
    pub firmware: String,
    /// The size of the pack's read plan for the model, in bytes.
    pub size: usize,
}

/// A compiled-in pack type the driver can run. Used as a generic parameter only; it has no run-time value.
pub trait DriverPack: GatePack {
    /// The identity of `image`, or `None` when the pack cannot tell its model.
    fn identity(image: &[u8]) -> Option<Identity>;

    /// A machine that reads the whole image of a radio of this identity (a backup or a read-back).
    fn read_machine(identity: &Identity) -> Result<Box<dyn Machine>>;

    /// A machine that writes `image` to a radio of this identity. The image is approved by the pack's image policy;
    /// this is the only way to a write machine.
    fn write_machine(identity: &Identity, image: ApprovedImage) -> Result<Box<dyn Machine>>;

    /// The gate session (opt-ins, target, bounds) of a run for this identity. It only narrows the gate.
    fn session(identity: &Identity) -> Session<'_>;

    /// The regions of the identity's layout (their volatile ranges are left out of the read-back compare).
    fn regions(identity: &Identity) -> &'static [Region];

    /// The session bound a gated write-path frame announces, and its value: `Some((bound, value))` for a frame that
    /// carries a length the rest of the write session must keep to. The driver calls it only on the write path, for
    /// the bytes of each frame the gate admitted, in order. The default announces nothing.
    fn announced(_frame: &[u8]) -> Option<(&'static str, u64)> {
        None
    }
}
