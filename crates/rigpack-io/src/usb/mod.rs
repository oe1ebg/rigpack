//! The USB packet transport (SPEC R10, ADR 0013), behind the off-by-default `usb` feature.
//!
//! * [`UsbPacketTransport`] implements [`PacketTransport`](crate::PacketTransport): one gated frame is one bulk OUT
//!   transfer, one receive is one bulk IN transfer. It sends a zero-length packet only when the settings ask for
//!   one, and it tolerates zero-length packets on receive.
//! * [`UsbOpener`] implements [`PacketOpener`](crate::PacketOpener): it finds the device by the declared vendor and
//!   product id, refuses an ambiguous match, and finds a re-enumerated device again within the declared bounds,
//!   waiting on the injected [`Clock`](crate::Clock).
//! * [`UsbAdapter`] maps the typed [`Control`](crate::Control) values to the typed [`UsbOperation`]s a device
//!   understands, or (a bridge) to inert [`VendorRequest`](rigpack_proto::VendorRequest)s
//!   ([`UsbAdapter::vendor_requests`]). The kit holds one adapter ([`PlainUsb`]); a bridge chip's adapter is compiled
//!   into the product or the pack that needs it. The kit has no bridge-chip adapter.
//! * A vendor control transfer ([`UsbOperation::Vendor`]) carries only a
//!   [`GatedVendorRequest`]: the one session loop gates the adapter's requests with the session's gate (ADR 0015).
//!   The backend issues it as a vendor-type, device-recipient control transfer; an IN transfer returns at most the
//!   gated length.
//!
//! * An operating-system driver that holds the declared interface refuses the session
//!   ([`IoError::InterfaceHeld`](crate::IoError::InterfaceHeld)) before any frame. Nothing is ever detached: the device
//!   trait and [`UsbOperation`] have no such operation.
//! * The other platform limits (`docs/USB.md`) have errors of their own: a denied access
//!   ([`IoError::UsbPermissionDenied`](crate::IoError::UsbPermissionDenied)) and an interface without a usable driver
//!   ([`IoError::UsbDriverMissing`](crate::IoError::UsbDriverMissing)).
//! * A device control that the native backend cannot carry out on the platform (a reset or a configuration on
//!   Windows) is refused ([`IoError::UsbControlUnsupported`](crate::IoError::UsbControlUnsupported)): by the opener
//!   before its first search when the settings or the adapter's setup need it, and by an open transport without a
//!   device call.
//! * The interface and endpoint table (`usb.layouts`, P51): the opener finds a device by the vendor id and any product
//!   id of the table, refuses a device of the vendor id whose product id has no row
//!   ([`IoError::UsbLayoutMismatch`](crate::IoError::UsbLayoutMismatch)), and checks the opened device's descriptor
//!   against the row before any configuration, claim, reset or transfer. On a composite device only the row's
//!   interface is claimed, and a reset (which resets every interface) is refused.
//! * A declared `observed_endpoint_in` is read without waiting after every send and receive. Its packets go to the
//!   opener's observation log ([`UsbOpener::observations`]) and never reach the protocol.
//!
//! Every device call goes through a small internal backend trait. Only `nusb_backend.rs` forwards to the `nusb`
//! crate; the tests use the fake backend of `fake.rs`. No public item sends raw bytes or takes the request, value,
//! index or data of a control transfer.
//!
//! ```compile_fail
//! use rigpack_io::usb::UsbPacketTransport;
//! use rigpack_io::PacketTransport;
//! fn raw(t: &mut UsbPacketTransport) {
//!     let _ = t.send(vec![0x01u8]);
//! }
//! ```
//!
//! ```compile_fail
//! use rigpack_io::usb::UsbPacketTransport;
//! use rigpack_io::PacketTransport;
//! fn raw(t: &mut UsbPacketTransport) {
//!     let _ = t.send(&[0x01u8][..]);
//! }
//! ```
//!
//! The typed operations have no detach operation:
//!
//! ```compile_fail
//! use rigpack_io::usb::UsbOperation;
//! let _ = UsbOperation::Detach(0);
//! ```
//!
//! There is no control-transfer method that takes raw fields:
//!
//! ```compile_fail
//! use rigpack_io::usb::UsbPacketTransport;
//! fn raw(t: &mut UsbPacketTransport) {
//!     let _ = t.control_transfer(0x40, 1, 0, 0, &[]);
//! }
//! ```
//!
//! ```compile_fail,E0061
//! use rigpack_io::usb::UsbPacketTransport;
//! use rigpack_io::PacketTransport;
//! fn raw(t: &mut UsbPacketTransport) {
//!     let _ = t.vendor(0x40, 1, 0, 0, &[]);
//! }
//! ```
//!
//! The vendor operation takes only a gated request, never an inert one:
//!
//! ```compile_fail,E0308
//! use rigpack_io::usb::UsbOperation;
//! use rigpack_proto::VendorRequest;
//! let _ = UsbOperation::Vendor(VendorRequest::out(1, 0, 0, vec![]));
//! ```
//!
//! ```compile_fail,E0308
//! use rigpack_io::usb::UsbPacketTransport;
//! use rigpack_io::PacketTransport;
//! use rigpack_proto::VendorRequest;
//! fn raw(t: &mut UsbPacketTransport) {
//!     let _ = t.vendor(VendorRequest::read(2, 0, 0, 4));
//! }
//! ```

use crate::error::{IoError, Result};
use crate::transport::Control;
use rigpack_proto::{GatedVendorRequest, Millis, UsbSettings, VendorRequest};

mod opener;
mod transport;

#[cfg(any(test, feature = "integration"))]
pub mod fake;
#[cfg(feature = "usb")]
mod nusb_backend;

pub use opener::{Observation, UsbOpener};
pub use transport::UsbPacketTransport;

/// A typed operation on a USB device. Nothing here carries raw bytes or the raw fields of a control transfer: a vendor
/// control transfer carries a [`GatedVendorRequest`], which only the gate creates.
#[derive(Debug, PartialEq, Eq)]
pub enum UsbOperation {
    /// Select a configuration of the device.
    SetConfiguration(u8),
    /// Claim an interface.
    ClaimInterface(u8),
    /// Reset the device.
    Reset,
    /// The default receive timeout in milliseconds.
    RecvTimeout(Millis),
    /// A vendor-type, device-recipient control transfer that the gate admitted.
    Vendor(GatedVendorRequest),
}

/// Maps typed controls and the open sequence to typed device operations. Products and packs supply their own
/// adapter at compile time; the kit's only one is [`PlainUsb`].
pub trait UsbAdapter {
    /// The operations that bring a freshly opened device into use, in order (configuration, claim).
    fn setup(&self, settings: &UsbSettings) -> Vec<UsbOperation>;
    /// The operation of a control, or why the adapter refuses it.
    fn operation(&self, control: &Control) -> Result<UsbOperation>;
    /// The inert vendor requests that carry out `control` on a bridge, in order; empty (the default) when
    /// [`UsbAdapter::operation`] handles it. The session loop gates them; the transport performs only gated ones.
    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        let _ = control;
        Ok(Vec::new())
    }
}

/// The kit's adapter: it claims the declared interface and handles `Timeout` and `Reset`. It refuses `Line` and
/// `ModemLines` (serial controls) with an error that names the control.
#[derive(Debug, Clone, Copy, Default)]
pub struct PlainUsb;

impl UsbAdapter for PlainUsb {
    fn setup(&self, settings: &UsbSettings) -> Vec<UsbOperation> {
        vec![UsbOperation::ClaimInterface(settings.interface)]
    }

    fn operation(&self, control: &Control) -> Result<UsbOperation> {
        match control {
            Control::Timeout(ms) => Ok(UsbOperation::RecvTimeout(*ms)),
            Control::Reset => Ok(UsbOperation::Reset),
            other => Err(IoError::Unsupported(format!(
                "{} control on a USB packet transport",
                other.name()
            ))),
        }
    }
}

/// A device as the bus lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DeviceEntry {
    /// The bus address (it changes when a device re-enumerates).
    pub address: u64,
    pub vendor_id: u16,
    pub product_id: u16,
}

/// The transfer type of an endpoint as a device descriptor declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferKind {
    /// A control endpoint.
    Control,
    /// An isochronous endpoint.
    Isochronous,
    /// A bulk endpoint.
    Bulk,
    /// An interrupt endpoint.
    Interrupt,
}

impl TransferKind {
    fn name(self) -> &'static str {
        match self {
            TransferKind::Control => "control",
            TransferKind::Isochronous => "isochronous",
            TransferKind::Bulk => "bulk",
            TransferKind::Interrupt => "interrupt",
        }
    }
}

/// One endpoint of an interface descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndpointLayout {
    /// The endpoint address (the direction is bit 7).
    pub address: u8,
    /// The transfer type.
    pub kind: TransferKind,
}

/// One interface of the active configuration, with its endpoints.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InterfaceLayout {
    /// The interface number.
    pub number: u8,
    /// The endpoints of the interface.
    pub endpoints: Vec<EndpointLayout>,
}

/// Check a device's interface and endpoint layout against the row of its product id. `Err` names what did not match.
pub(crate) fn check_layout(
    product_id: u16,
    row: &rigpack_proto::UsbLayout,
    found: &[InterfaceLayout],
) -> Result<()> {
    let mismatch = |detail: String| IoError::UsbLayoutMismatch { product_id, detail };
    let Some(iface) = found.iter().find(|i| i.number == row.interface) else {
        return Err(mismatch(format!(
            "interface {} is missing on the device",
            row.interface
        )));
    };
    let mut wanted = vec![
        ("endpoint_out", row.endpoint_out, false),
        ("endpoint_in", row.endpoint_in, true),
    ];
    if let Some(o) = row.observed_endpoint_in {
        wanted.push(("observed_endpoint_in", o, true));
    }
    for (name, address, input) in wanted {
        let direction = |a: u8| if a & 0x80 != 0 { "IN" } else { "OUT" };
        match iface.endpoints.iter().find(|e| e.address == address) {
            Some(e) if e.kind == TransferKind::Bulk => {}
            Some(e) => {
                return Err(mismatch(format!(
                    "{name} {address:#04x} on interface {} is a {} endpoint, expected bulk",
                    row.interface,
                    e.kind.name()
                )))
            }
            None => {
                let other = iface.endpoints.iter().find(|e| {
                    e.address & 0x0f == address & 0x0f && (e.address & 0x80 != 0) != input
                });
                return Err(mismatch(match other {
                    Some(e) => format!(
                        "{name} {address:#04x} on interface {} has the wrong direction: found {}, expected {}",
                        row.interface,
                        direction(e.address),
                        direction(address)
                    ),
                    None => format!(
                        "{name} {address:#04x} is missing on interface {}",
                        row.interface
                    ),
                }));
            }
        }
    }
    Ok(())
}

/// The device calls of the transport. One implementation forwards to nusb; the fake serves the tests.
pub(crate) trait UsbDevice {
    fn set_configuration(&mut self, configuration: u8) -> Result<()>;
    fn claim(&mut self, interface: u8) -> Result<()>;
    fn reset(&mut self) -> Result<()>;
    fn max_packet_size(&mut self, endpoint: u8) -> Result<usize>;
    fn bulk_out(&mut self, endpoint: u8, data: &[u8], timeout: Millis) -> Result<()>;
    /// One IN transfer into a buffer of `buffer_size`: the packet, possibly empty. `Timeout` when none arrives.
    fn bulk_in(&mut self, endpoint: u8, buffer_size: usize, timeout: Millis) -> Result<Vec<u8>>;
    /// A vendor-type, device-recipient control transfer with the gated fields: the IN data, empty for OUT.
    fn vendor_control(&mut self, request: GatedVendorRequest, timeout: Millis) -> Result<Vec<u8>>;
    /// Collect one packet that has already arrived on `endpoint`, without waiting: `None` when nothing is there.
    fn bulk_in_poll(&mut self, endpoint: u8, buffer_size: usize) -> Result<Option<Vec<u8>>>;
    fn now(&self) -> Millis;
    /// The interfaces of the active configuration with their endpoints (the device descriptor), read without any
    /// configuration, claim or transfer.
    fn layout(&mut self) -> Result<Vec<InterfaceLayout>>;
}

/// A device control that the USB stack of a platform may lack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DeviceControl {
    Reset,
    SetConfiguration,
}

impl DeviceControl {
    /// The name in the error text.
    pub(crate) fn name(self) -> &'static str {
        match self {
            DeviceControl::Reset => "reset",
            DeviceControl::SetConfiguration => "set configuration",
        }
    }
}

/// The device controls a backend cannot carry out, and the platform that lacks them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ControlLimits {
    pub platform: &'static str,
    pub unsupported: &'static [DeviceControl],
}

impl ControlLimits {
    /// Every control can be carried out.
    pub(crate) const NONE: ControlLimits = ControlLimits {
        platform: "",
        unsupported: &[],
    };

    /// The limits of the native Windows backend (the WinUSB API has neither control).
    #[cfg(any(test, feature = "integration", feature = "usb"))]
    pub(crate) const WINDOWS: ControlLimits = ControlLimits {
        platform: "Windows",
        unsupported: &[DeviceControl::Reset, DeviceControl::SetConfiguration],
    };

    /// Refuse `control` when it is one of the unsupported ones.
    pub(crate) fn check(&self, control: DeviceControl) -> Result<()> {
        if self.unsupported.contains(&control) {
            return Err(IoError::UsbControlUnsupported {
                control: control.name(),
                platform: self.platform,
            });
        }
        Ok(())
    }
}

/// The bus calls of the opener.
pub(crate) trait UsbBackend {
    /// The device controls this backend cannot carry out; no device call.
    fn control_limits(&self) -> ControlLimits;
    fn list(&mut self) -> Result<Vec<DeviceEntry>>;
    fn open(&mut self, address: u64) -> Result<Box<dyn UsbDevice>>;
}
