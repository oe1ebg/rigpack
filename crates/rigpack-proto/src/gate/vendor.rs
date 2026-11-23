//! USB vendor control requests through the gate (ADR 0015, schema 0.3.3): the inert [`VendorRequest`] that bridge
//! code builds from a typed control, and the [`GatedVendorRequest`] that only the gate creates from the pack's
//! compiled-in `vendor_control` table. A transport performs only the second.

use std::fmt;

use super::GatePath;

/// The direction of a vendor control request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VendorDirection {
    /// Device to host: the request reads up to its length.
    In,
    /// Host to device: the request carries data.
    Out,
}

impl fmt::Display for VendorDirection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            VendorDirection::In => "in",
            VendorDirection::Out => "out",
        })
    }
}

/// What a vendor request moves: the OUT data, or the IN length (`wLength`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VendorData {
    /// Host to device: these bytes.
    Out(Vec<u8>),
    /// Device to host: at most this many bytes.
    In(u16),
}

/// A vendor control request as bridge code describes it: inert. Nothing performs it; the gate turns it into a
/// [`GatedVendorRequest`] or refuses it ([`super::Gate::check_vendor`]). The recipient is the device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VendorRequest {
    /// `bRequest`.
    pub request: u8,
    /// `wValue`.
    pub value: u16,
    /// `wIndex`.
    pub index: u16,
    /// The OUT data or the IN length.
    pub data: VendorData,
}

impl VendorRequest {
    /// A host-to-device request with `data`.
    pub fn out(request: u8, value: u16, index: u16, data: Vec<u8>) -> VendorRequest {
        VendorRequest {
            request,
            value,
            index,
            data: VendorData::Out(data),
        }
    }

    /// A device-to-host request that reads at most `length` bytes.
    pub fn read(request: u8, value: u16, index: u16, length: u16) -> VendorRequest {
        VendorRequest {
            request,
            value,
            index,
            data: VendorData::In(length),
        }
    }

    /// The direction.
    pub fn direction(&self) -> VendorDirection {
        match self.data {
            VendorData::Out(_) => VendorDirection::Out,
            VendorData::In(_) => VendorDirection::In,
        }
    }

    /// The OUT data length or the IN length: what the table's `length` bounds.
    pub fn length(&self) -> usize {
        match &self.data {
            VendorData::Out(d) => d.len(),
            VendorData::In(n) => usize::from(*n),
        }
    }
}

/// A vendor request the gate admitted on a path, with the id of the admitting entry. The vendor control-transfer
/// calls of the transports take only this type (ADR 0015).
///
/// Only the gate creates it: its fields are private and it has no public constructor.
///
/// ```compile_fail,E0451
/// use rigpack_proto::gate::{GatePath, GatedVendorRequest, VendorRequest};
/// let forged = GatedVendorRequest {
///     request: VendorRequest::out(1, 0, 0, vec![]),
///     path: GatePath::Read,
///     entry: "any".to_string(),
/// };
/// ```
///
/// It is neither `Clone` nor `Copy`, so one check admits one transfer:
///
/// ```compile_fail,E0599
/// fn twice(g: &rigpack_proto::gate::GatedVendorRequest) -> rigpack_proto::gate::GatedVendorRequest {
///     g.clone()
/// }
/// ```
///
/// An inert request is not a gated one:
///
/// ```compile_fail,E0308
/// use rigpack_proto::gate::{GatedVendorRequest, VendorRequest};
/// fn perform(_: GatedVendorRequest) {}
/// perform(VendorRequest::out(1, 0, 0, vec![]));
/// ```
#[derive(Debug, PartialEq, Eq)]
pub struct GatedVendorRequest {
    request: VendorRequest,
    path: GatePath,
    entry: String,
}

impl GatedVendorRequest {
    pub(super) fn new(request: VendorRequest, path: GatePath, entry: String) -> GatedVendorRequest {
        GatedVendorRequest {
            request,
            path,
            entry,
        }
    }

    /// The direction.
    pub fn direction(&self) -> VendorDirection {
        self.request.direction()
    }

    /// `bRequest`.
    pub fn request(&self) -> u8 {
        self.request.request
    }

    /// `wValue`.
    pub fn value(&self) -> u16 {
        self.request.value
    }

    /// `wIndex`.
    pub fn index(&self) -> u16 {
        self.request.index
    }

    /// The OUT data or the IN length (read only).
    pub fn data(&self) -> &VendorData {
        &self.request.data
    }

    /// The path the request was admitted on.
    pub fn path(&self) -> GatePath {
        self.path
    }

    /// The id of the admitting entry.
    pub fn entry(&self) -> &str {
        &self.entry
    }
}

/// A compiled `vendor_control` entry: a request (with its paths and opt-in) or a deny entry (no paths, no opt-in).
#[derive(Debug, Clone)]
pub(crate) struct VendorEntry {
    pub id: String,
    pub direction: VendorDirection,
    pub request: u8,
    pub value: (u16, u16),
    pub index: (u16, u16),
    pub length: (usize, usize),
    pub paths: Vec<GatePath>,
    pub opt_in: Option<String>,
}

impl VendorEntry {
    /// Every field of `r` is inside this entry's matcher.
    pub(crate) fn matches(&self, r: &VendorRequest) -> bool {
        let within = |(lo, hi): (u16, u16), v: u16| lo <= v && v <= hi;
        self.direction == r.direction()
            && self.request == r.request
            && within(self.value, r.value)
            && within(self.index, r.index)
            && (self.length.0..=self.length.1).contains(&r.length())
    }
}
