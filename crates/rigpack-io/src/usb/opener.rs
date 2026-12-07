//! [`UsbOpener`]: finds the device by its declared match and opens it, again after it re-enumerated.

use std::cell::RefCell;
use std::rc::Rc;

use rigpack_proto::{Millis, UsbSettings};

use super::{
    check_layout, DeviceControl, PlainUsb, UsbAdapter, UsbBackend, UsbOperation, UsbPacketTransport,
};
use crate::driver::Clock;
use crate::error::{IoError, Result};
use crate::transport::{PacketOpener, PacketTransport};

/// One packet seen on the observed IN endpoint (`usb.observed_endpoint_in`). The log of these is apart from the
/// protocol: no receive, transcript, capture or result ever holds them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Observation {
    /// The endpoint address the packet arrived on.
    pub endpoint: u8,
    /// The clock time when it was collected.
    pub time: Millis,
    /// The bytes of the packet.
    pub bytes: Vec<u8>,
}

/// Opens a USB packet transport (P13: discovery by vendor and product id).
///
/// The first `open` makes one search. After a device was opened once, the next `open` re-finds it: up to
/// `reenumeration.attempts` searches, each after a `Clock::sleep(interval_ms)`. A device that came back under a new
/// bus address is found by its match, never by its old address. Without a `reenumeration` object every `open` makes
/// one search and does not sleep.
pub struct UsbOpener {
    settings: UsbSettings,
    backend: Box<dyn UsbBackend>,
    clock: Box<dyn Clock>,
    adapter: Rc<dyn UsbAdapter>,
    opened_before: bool,
    observed: Rc<RefCell<Vec<Observation>>>,
}

impl UsbOpener {
    pub(crate) fn new(
        settings: UsbSettings,
        backend: Box<dyn UsbBackend>,
        clock: Box<dyn Clock>,
    ) -> UsbOpener {
        UsbOpener {
            settings,
            backend,
            clock,
            adapter: Rc::new(PlainUsb),
            opened_before: false,
            observed: Rc::new(RefCell::new(Vec::new())),
        }
    }

    /// The observation log: every packet collected on the observed IN endpoint by the transports this opener
    /// opened, in arrival order. Empty without a declared observed endpoint.
    pub fn observations(&self) -> Vec<Observation> {
        self.observed.borrow().clone()
    }

    /// A handle on the log that stays valid after the opener moved into a driver.
    pub fn observation_log(&self) -> Rc<RefCell<Vec<Observation>>> {
        Rc::clone(&self.observed)
    }

    /// An opener over the system's USB stack (the nusb backend).
    #[cfg(feature = "usb")]
    pub fn system(settings: UsbSettings, clock: Box<dyn Clock>) -> UsbOpener {
        UsbOpener::new(
            settings,
            Box::new(super::nusb_backend::NusbBackend::default()),
            clock,
        )
    }

    /// Use another adapter than the kit's [`PlainUsb`] (compiled into the product or the pack).
    pub fn with_adapter(mut self, adapter: impl UsbAdapter + 'static) -> UsbOpener {
        self.adapter = Rc::new(adapter);
        self
    }

    /// Refuse the open when the settings or the adapter's setup of any product id of the table need a device control
    /// that the backend cannot carry out. No device call is made.
    fn check_controls(&self) -> Result<()> {
        let limits = self.backend.control_limits();
        for product_id in self.settings.product_ids() {
            let settings = self
                .settings
                .for_product(product_id)
                .expect("every listed product id has a row");
            if settings.reset_on_start {
                limits.check(DeviceControl::Reset)?;
            }
            for op in self.adapter.setup(&settings) {
                match op {
                    UsbOperation::Reset => limits.check(DeviceControl::Reset)?,
                    UsbOperation::SetConfiguration(_) => {
                        limits.check(DeviceControl::SetConfiguration)?
                    }
                    UsbOperation::ClaimInterface(_)
                    | UsbOperation::RecvTimeout(_)
                    | UsbOperation::Vendor(_) => {}
                }
            }
        }
        Ok(())
    }

    /// One search: the address and product id of the single device of the vendor id with a row in the table, `None`
    /// when there is none. A device of the vendor id without a row is noted in `unknown`.
    fn search(&mut self, unknown: &mut Option<u16>) -> Result<Option<(u64, u16)>> {
        let want = self.settings.device;
        let rows = self.settings.product_ids();
        let listed = self.backend.list()?;
        let found: Vec<(u64, u16)> = listed
            .iter()
            .filter(|d| d.vendor_id == want.vendor_id && rows.contains(&d.product_id))
            .map(|d| (d.address, d.product_id))
            .collect();
        if found.is_empty() {
            if let Some(d) = listed
                .iter()
                .find(|d| d.vendor_id == want.vendor_id && !rows.contains(&d.product_id))
            {
                *unknown = Some(d.product_id);
            }
        }
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            many => Err(IoError::AmbiguousDevice {
                vendor_id: want.vendor_id,
                product_id: many[0].1,
                count: many.len(),
            }),
        }
    }

    fn find(&mut self) -> Result<(u64, u16)> {
        let (attempts, interval) = match (self.opened_before, self.settings.reenumeration) {
            (true, Some(r)) => (r.attempts, Some(r.interval_ms)),
            _ => (1, None),
        };
        let mut unknown = None;
        for _ in 0..attempts {
            if let Some(ms) = interval {
                self.clock.sleep(ms);
            }
            if let Some(found) = self.search(&mut unknown)? {
                return Ok(found);
            }
        }
        if let Some(product_id) = unknown {
            return Err(IoError::UsbLayoutMismatch {
                product_id,
                detail: format!(
                    "a device {:04x}:{product_id:04x} was found, but the product id has no row in the pack's usb table; it was not opened",
                    self.settings.device.vendor_id
                ),
            });
        }
        Err(IoError::DeviceNotFound {
            vendor_id: self.settings.device.vendor_id,
            product_id: self.settings.device.product_id,
            attempts,
        })
    }
}

impl PacketOpener for UsbOpener {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>> {
        // before the first search: nothing is listed or opened for a control the platform lacks
        self.check_controls()?;
        let (address, product_id) = self.find()?;
        let settings = self
            .settings
            .for_product(product_id)
            .expect("the search only finds product ids with a row");
        let row = self
            .settings
            .layout(product_id)
            .expect("the search only finds product ids with a row");
        let mut device = self.backend.open(address)?;
        // the descriptor check comes before any configuration, claim, reset or transfer
        let layout = device.layout()?;
        check_layout(product_id, &row, &layout)?;
        let mut transport = UsbPacketTransport::new(
            device,
            settings.clone(),
            Rc::clone(&self.adapter),
            Rc::clone(&self.observed),
        );
        transport.set_interfaces(layout.len());
        transport.set_control_limits(self.backend.control_limits());
        for op in self.adapter.setup(&settings) {
            transport.run(op)?;
        }
        self.opened_before = true;
        Ok(Box::new(transport))
    }
}
