//! The gate's only way out: a [`GatedFrame`].

use std::fmt;
use std::ops::Range;

use super::GatePath;

/// Frame bytes the gate admitted on a path, with the id of the admitting entry. Transport send operations take only
/// this type (ADR 0013).
///
/// Only the gate creates it: its fields are private and it has no public constructor.
///
/// ```compile_fail,E0451
/// use rigpack_proto::gate::{GatePath, GatedFrame};
/// let forged = GatedFrame {
///     bytes: vec![1],
///     path: GatePath::Write,
///     entry: "any".to_string(),
///     secret: None,
/// };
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
///
/// An unlock frame that a credential entry admitted in a marked gate carries the byte ranges of its secret (ADR 0040
/// WP-A3): `GatedFrame::secret_ranges`. Its bytes are unchanged; its Debug text shows `<secret>` over those ranges.
#[derive(PartialEq, Eq)]
pub struct GatedFrame {
    bytes: Vec<u8>,
    path: GatePath,
    entry: String,
    /// The secret slot key and the sorted byte ranges that hold the secret; `None` for every other frame.
    secret: Secret,
}

/// The secret slot key and the sorted byte ranges that hold the secret of an admitted unlock frame.
pub(super) type Secret = Option<(String, Vec<Range<usize>>)>;

impl GatedFrame {
    pub(super) fn new(bytes: Vec<u8>, path: GatePath, entry: String) -> GatedFrame {
        GatedFrame {
            bytes,
            path,
            entry,
            secret: None,
        }
    }

    /// The same frame with the secret of an admitted unlock frame (ADR 0040 WP-A3); the bytes stay unchanged.
    pub(super) fn with_secret(self, secret: Secret) -> GatedFrame {
        GatedFrame { secret, ..self }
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

    /// The secret slot key and ranges, for the public accessors of the credential class (`credential.rs`).
    pub(super) fn secret(&self) -> Option<&(String, Vec<Range<usize>>)> {
        self.secret.as_ref()
    }

    /// Hand the bytes to the transport. Consumes the value.
    pub fn into_send(self) -> Vec<u8> {
        self.bytes
    }
}

/// One byte of the Debug text, or the placeholder over a secret range.
enum Shown {
    Byte(u8),
    Secret,
}

impl fmt::Debug for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Shown::Byte(b) => fmt::Debug::fmt(b, f),
            Shown::Secret => f.write_str("<secret>"),
        }
    }
}

impl fmt::Debug for GatedFrame {
    /// The bytes with one `<secret>` in place of each secret range: neither the secret's bytes nor their hex appear.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let ranges = self.secret_ranges();
        let mut shown = Vec::with_capacity(self.bytes.len());
        let mut i = 0;
        while i < self.bytes.len() {
            match ranges
                .iter()
                .filter(|r| r.contains(&i))
                .map(|r| r.end)
                .max()
            {
                Some(end) => {
                    shown.push(Shown::Secret);
                    i = end;
                }
                None => {
                    shown.push(Shown::Byte(self.bytes[i]));
                    i += 1;
                }
            }
        }
        f.debug_struct("GatedFrame")
            .field("bytes", &shown)
            .field("path", &self.path)
            .field("entry", &self.entry)
            .field("secret", &self.secret_key())
            .finish()
    }
}
