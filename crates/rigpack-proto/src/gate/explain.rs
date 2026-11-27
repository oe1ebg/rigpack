//! The gate's read-only verdict: [`Gate::explain`] and its [`Explanation`].
//!
//! `explain` runs the same single evaluation as [`Gate::check`] and reports its outcome. It holds no frame bytes,
//! creates no transport value, changes no state of the gate and has no way to become a [`super::GatedFrame`]. It
//! serves describe-style tools that show what the gate would decide.

use super::{Gate, GatePack, Refusal};

/// What the gate decides for a frame, without admitting it: the id of the admitting entry, or the [`Refusal`].
///
/// It carries no frame bytes and nothing converts it into a value that a transport or the driver accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Explanation {
    /// The frame would be admitted; the admitting entry, as [`Gate::check`] would name it.
    Admitted {
        /// The id of the admitting entry.
        entry: String,
    },
    /// The frame would be refused, with the same refusal as [`Gate::check`].
    Refused(Refusal),
}

impl<P: GatePack> Gate<P> {
    /// What [`Gate::check`] decides for `frame`, as an [`Explanation`]: the same evaluation, read only.
    pub fn explain(&self, frame: &[u8]) -> Explanation {
        match self.core.evaluate(frame) {
            Ok(entry) => Explanation::Admitted { entry },
            Err(refusal) => Explanation::Refused(refusal),
        }
    }
}
