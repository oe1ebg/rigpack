//! The device-info read (schema 0.3.21, capability P47), outside the driver.
//!
//! * [`read_device_info`] and [`read_device_info_packets`] read each distinct record that the pack's declared entries
//!   need through the public record read of the [`Driver`], once each and in declaration order, decode the entries and
//!   leave the private ones out unless the caller asks for them.
//! * [`PrivateMask`] is the other half: the bytes of a private entry are replaced with the placeholder in every
//!   recording (a transcript recorder, a debug capture, a wire log), whether or not the caller asked for them. The
//!   trigger is position based: once the request of a record that holds private entries has been sent, the received
//!   bytes are counted from the first byte that arrives after it.
//!
//! Nothing here sends a frame by itself: every request is the record read's, admitted by the read allowlist.

use rigpack_proto::{Action, DeviceInfoDecl, DriverPack, Identity, InfoValue};
use serde_json::{json, Value};

use crate::driver::{Clock, Driver, DriverOptions};
use crate::error::DriverError;
use crate::transcript::PLACEHOLDER;
use crate::transport::{Opener, PacketOpener};

/// A private span in an answer frame: the entry name, the offset in the answer frame and the length.
pub type PrivateSpan = (String, usize, usize);

/// What `device-info` can fail with.
#[derive(Debug, thiserror::Error)]
pub enum DeviceInfoError {
    /// The pack declares no device-info list; nothing was opened.
    #[error("{pack}: the pack declares no device-info read")]
    NotDeclared {
        /// The pack's id.
        pack: String,
    },
    /// A record read failed.
    #[error("{0}")]
    Read(#[from] DriverError),
    /// An entry could not be decoded from its record.
    #[error("{0}")]
    Decode(#[from] rigpack_proto::ProtoError),
}

/// One decoded entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfoEntry {
    /// The entry name.
    pub name: String,
    /// `text`, `uint` or `bytes`.
    pub kind: &'static str,
    /// The value.
    pub value: InfoValue,
    /// Whether the entry is private.
    pub private: bool,
}

/// The result of a device-info read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    /// The pack's id.
    pub pack: String,
    /// The model of the radio.
    pub model: String,
    /// The entries, in declaration order.
    pub entries: Vec<DeviceInfoEntry>,
    /// The names of the private entries that were left out.
    pub left_out: Vec<String>,
}

impl DeviceInfo {
    /// The result as JSON: the pack, the model, the entries and the names that were left out.
    pub fn to_json(&self) -> Value {
        let entries: Vec<Value> = self
            .entries
            .iter()
            .map(|e| {
                json!({
                    "name": e.name,
                    "type": e.kind,
                    "value": e.value.to_json(),
                    "private": e.private,
                })
            })
            .collect();
        json!({
            "pack": self.pack,
            "model": self.model,
            "entries": entries,
            "left_out": self.left_out,
        })
    }
}

/// Read and decode with `read_record`, which returns the bytes of the record `(id, sub)`.
pub fn read_device_info_with(
    pack: &str,
    model: &str,
    decl: &DeviceInfoDecl,
    include_private: bool,
    mut read_record: impl FnMut(u32, u32) -> Result<Vec<u8>, DriverError>,
) -> Result<DeviceInfo, DeviceInfoError> {
    let mut records = Vec::new();
    for (id, sub) in decl.records() {
        records.push(((id, sub), read_record(id, sub)?));
    }
    let mut entries = Vec::new();
    let mut left_out = Vec::new();
    for e in &decl.entries {
        if e.private && !include_private {
            left_out.push(e.name.clone());
            continue;
        }
        let data = records
            .iter()
            .find(|(k, _)| *k == (e.id, e.sub))
            .map(|(_, d)| d.as_slice())
            .unwrap_or_default();
        entries.push(DeviceInfoEntry {
            name: e.name.clone(),
            kind: e.kind.name(),
            value: rigpack_proto::decode_entry(e, data)?,
            private: e.private,
        });
    }
    Ok(DeviceInfo {
        pack: pack.to_string(),
        model: model.to_string(),
        entries,
        left_out,
    })
}

fn declared<P: DriverPack>() -> Result<DeviceInfoDecl, DeviceInfoError> {
    P::device_info_decl().ok_or_else(|| DeviceInfoError::NotDeclared {
        pack: P::ID.to_string(),
    })
}

/// The device-info read of the pack `P` over stream transports. A pack without a declared list is refused before
/// anything is opened.
pub fn read_device_info<P: DriverPack + 'static>(
    identity: &Identity,
    include_private: bool,
    opener: &mut dyn Opener,
    clock: &mut dyn Clock,
) -> Result<DeviceInfo, DeviceInfoError> {
    let decl = declared::<P>()?;
    let driver = Driver::<P>::new(DriverOptions::default());
    read_device_info_with(P::ID, &identity.model, &decl, include_private, |id, sub| {
        driver
            .read_record(identity, id, sub, opener, clock)
            .map(|r| r.data)
    })
}

/// The device-info read of the pack `P` over packet transports.
pub fn read_device_info_packets<P: DriverPack + 'static>(
    identity: &Identity,
    include_private: bool,
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
) -> Result<DeviceInfo, DeviceInfoError> {
    let decl = declared::<P>()?;
    let driver = Driver::<P>::new(DriverOptions::default());
    read_device_info_with(P::ID, &identity.model, &decl, include_private, |id, sub| {
        driver
            .read_record_packets(identity, id, sub, opener, clock)
            .map(|r| r.data)
    })
}

/// Whether the record `(id, sub)` of the pack `P` holds a private device-info entry.
pub fn holds_private<P: DriverPack>(id: u32, sub: u32) -> bool {
    P::device_info_decl().is_some_and(|d| d.holds_private(id, sub))
}

/// The private spans of a pack's records, keyed by the request frame of the record read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PrivateMask {
    requests: Vec<(Vec<u8>, Vec<PrivateSpan>)>,
}

impl PrivateMask {
    /// A mask from request frames and the private spans of the answers to them.
    pub fn new(requests: Vec<(Vec<u8>, Vec<PrivateSpan>)>) -> PrivateMask {
        PrivateMask { requests }
    }

    /// The mask of the pack `P`: `None` when its list has no private entry. The request frame of a record is the first
    /// frame that the pack's own record machine sends.
    pub fn of_pack<P: DriverPack>() -> Option<PrivateMask> {
        let decl = P::device_info_decl()?;
        let requests: Vec<_> = decl
            .records()
            .into_iter()
            .filter(|(id, sub)| decl.holds_private(*id, *sub))
            .filter_map(|(id, sub)| {
                let frame = P::record_machine(id, sub)
                    .ok()?
                    .start(0)
                    .into_iter()
                    .find_map(|a| match a {
                        Action::Send(f) => Some(f),
                        _ => None,
                    })?;
                Some((frame, decl.private_spans(id, sub)))
            })
            .collect();
        (!requests.is_empty()).then_some(PrivateMask { requests })
    }

    /// The state of one transport that this mask watches.
    pub fn state(&self) -> MaskState {
        MaskState {
            mask: self.clone(),
            armed: None,
            position: 0,
        }
    }
}

/// The position of one transport in the answer to a masked request.
#[derive(Debug, Clone)]
pub struct MaskState {
    mask: PrivateMask,
    armed: Option<usize>,
    position: usize,
}

impl MaskState {
    /// A frame was sent: a request of a record with private entries arms the mask and restarts the count, any other
    /// frame disarms it.
    pub fn sent(&mut self, frame: &[u8]) {
        self.armed = self.mask.requests.iter().position(|(r, _)| r == frame);
        self.position = 0;
    }

    /// Bytes arrived. Returns them with the private bytes replaced by the placeholder, and the replaced spans as
    /// `(entry name, offset in these bytes, size)`.
    pub fn received(&mut self, bytes: &[u8]) -> (Vec<u8>, Vec<PrivateSpan>) {
        let Some(at) = self.armed else {
            return (bytes.to_vec(), Vec::new());
        };
        let spans = &self.mask.requests[at].1;
        let (from, to) = (self.position, self.position + bytes.len());
        let mut out = bytes.to_vec();
        let mut found = Vec::new();
        for (name, offset, length) in spans {
            let (s, e) = ((*offset).max(from), (offset + length).min(to));
            if s < e {
                out[s - from..e - from].fill(PLACEHOLDER);
                found.push((name.clone(), s - from, e - s));
            }
        }
        self.position = to;
        if spans.iter().all(|(_, o, l)| o + l <= to) {
            self.armed = None;
        }
        (out, found)
    }
}
