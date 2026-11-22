//! The USB packet transport (SPEC R10, ADR 0013), behind the off-by-default `usb` feature.
//!
//! * [`UsbPacketTransport`] implements [`PacketTransport`](crate::PacketTransport): one gated frame is one bulk OUT
//!   transfer, one receive is one bulk IN transfer. It sends a zero-length packet only when the settings ask for
//!   one, and it tolerates zero-length packets on receive.
//! * [`UsbOpener`] implements [`PacketOpener`](crate::PacketOpener): it finds the device by the declared vendor and
//!   product id, refuses an ambiguous match, and finds a re-enumerated device again within the declared bounds,
//!   waiting on the injected [`Clock`](crate::Clock).
//! * [`UsbAdapter`] maps the typed [`Control`](crate::Control) values to the typed [`UsbOperation`]s a device
//!   understands. The kit holds one adapter ([`PlainUsb`]); a bridge chip's adapter is compiled into the product or
//!   the pack that needs it. The kit has no bridge-chip adapter.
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
//! There is no control-transfer method:
//!
//! ```compile_fail
//! use rigpack_io::usb::UsbPacketTransport;
//! fn raw(t: &mut UsbPacketTransport) {
//!     let _ = t.control_transfer(0x40, 1, 0, 0, &[]);
//! }
//! ```

use crate::error::{IoError, Result};
use crate::transport::Control;
use rigpack_proto::{Millis, UsbSettings};

mod opener;
mod transport;

#[cfg(any(test, feature = "integration"))]
pub mod fake;
#[cfg(feature = "usb")]
mod nusb_backend;

pub use opener::UsbOpener;
pub use transport::UsbPacketTransport;

/// A typed operation on a USB device. Nothing here carries raw bytes or the fields of a control transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UsbOperation {
    /// Select a configuration of the device.
    SetConfiguration(u8),
    /// Claim an interface.
    ClaimInterface(u8),
    /// Reset the device.
    Reset,
    /// The default receive timeout in milliseconds.
    RecvTimeout(Millis),
}

/// Maps typed controls and the open sequence to typed device operations. Products and packs supply their own
/// adapter at compile time; the kit's only one is [`PlainUsb`].
pub trait UsbAdapter {
    /// The operations that bring a freshly opened device into use, in order (configuration, claim).
    fn setup(&self, settings: &UsbSettings) -> Vec<UsbOperation>;
    /// The operation of a control, or why the adapter refuses it.
    fn operation(&self, control: &Control) -> Result<UsbOperation>;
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
    fn now(&self) -> Millis;
}

/// The bus calls of the opener.
pub(crate) trait UsbBackend {
    fn list(&mut self) -> Result<Vec<DeviceEntry>>;
    fn open(&mut self, address: u64) -> Result<Box<dyn UsbDevice>>;
}
