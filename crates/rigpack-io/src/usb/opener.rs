//! [`UsbOpener`]: finds the device by its declared match and opens it, again after it re-enumerated.

use std::cell::RefCell;
use std::rc::Rc;

use rigpack_proto::{Millis, UsbSettings};

use super::{PlainUsb, UsbAdapter, UsbBackend, UsbPacketTransport};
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

    /// One search: the address of the single matching device, `None` when there is none.
    fn search(&mut self) -> Result<Option<u64>> {
        let want = self.settings.device;
        let found: Vec<u64> = self
            .backend
            .list()?
            .into_iter()
            .filter(|d| d.vendor_id == want.vendor_id && d.product_id == want.product_id)
            .map(|d| d.address)
            .collect();
        match found.as_slice() {
            [] => Ok(None),
            [one] => Ok(Some(*one)),
            many => Err(IoError::AmbiguousDevice {
                vendor_id: want.vendor_id,
                product_id: want.product_id,
                count: many.len(),
            }),
        }
    }

    fn find(&mut self) -> Result<u64> {
        let (attempts, interval) = match (self.opened_before, self.settings.reenumeration) {
            (true, Some(r)) => (r.attempts, Some(r.interval_ms)),
            _ => (1, None),
        };
        for _ in 0..attempts {
            if let Some(ms) = interval {
                self.clock.sleep(ms);
            }
            if let Some(address) = self.search()? {
                return Ok(address);
            }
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
        let address = self.find()?;
        let device = self.backend.open(address)?;
        let mut transport = UsbPacketTransport::new(
            device,
            self.settings.clone(),
            Rc::clone(&self.adapter),
            Rc::clone(&self.observed),
        );
        for op in self.adapter.setup(&self.settings) {
            transport.run(op)?;
        }
        self.opened_before = true;
        Ok(Box::new(transport))
    }
}
