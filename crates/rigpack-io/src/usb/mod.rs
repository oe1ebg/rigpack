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
}

/// The bus calls of the opener.
pub(crate) trait UsbBackend {
    fn list(&mut self) -> Result<Vec<DeviceEntry>>;
    fn open(&mut self, address: u64) -> Result<Box<dyn UsbDevice>>;
}
