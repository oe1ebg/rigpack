//! The gate's only way out: a [`GatedFrame`].

use super::GatePath;

/// Frame bytes the gate admitted on a path, with the id of the admitting entry. Transport send operations take only
/// this type (ADR 0013).
///
/// Only the gate creates it: its fields are private and it has no public constructor.
///
/// ```compile_fail,E0451
/// use rigpack_proto::gate::{GatePath, GatedFrame};
/// let forged = GatedFrame { bytes: vec![1], path: GatePath::Write, entry: "any".to_string() };
/// ```
///
/// It is neither `Clone` nor `Copy`, so one check admits one send:
///
/// ```compile_fail,E0599
/// fn twice(g: &rigpack_proto::gate::GatedFrame) -> rigpack_proto::gate::GatedFrame {
///     g.clone()
/// }
/// ```
///
/// Taking its bytes consumes it; a retry needs a new check:
///
/// ```compile_fail,E0382
/// fn send(g: rigpack_proto::gate::GatedFrame) {
///     let bytes = g.into_send();
///     let again = g.bytes();
/// }
/// ```
///
/// ```
/// fn send(g: rigpack_proto::gate::GatedFrame) -> Vec<u8> {
///     assert!(!g.entry().is_empty());
///     g.into_send()
/// }
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct GatedFrame {
    bytes: Vec<u8>,
    path: GatePath,
    entry: String,
}

impl GatedFrame {
    pub(super) fn new(bytes: Vec<u8>, path: GatePath, entry: String) -> GatedFrame {
        GatedFrame { bytes, path, entry }
    }

    /// The frame bytes (read only).
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The path the frame was admitted on.
    pub fn path(&self) -> GatePath {
        self.path
    }

    /// The id of the admitting entry.
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// Hand the bytes to the transport. Consumes the value.
    pub fn into_send(self) -> Vec<u8> {
        self.bytes
    }
}
