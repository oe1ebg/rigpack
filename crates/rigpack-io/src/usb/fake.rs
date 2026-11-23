//! A fake USB backend: it scripts bulk transfers, timeouts, zero-length packets, disconnects and re-enumeration
//! under a new bus address, and records every vendor control transfer it receives (with scripted IN answers). For the
//! tests of this crate and the integration tier. Every id and address is made up.
//!
//! An optional responder answers each OUT transfer (a sans-IO fake radio, say): what it returns is queued as the next
//! IN steps, after the steps already queued.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use rigpack_proto::{GatedVendorRequest, Millis, UsbSettings, VendorData, VendorRequest};

use super::{DeviceEntry, UsbBackend, UsbDevice, UsbOpener};
use crate::driver::Clock;
use crate::error::{IoError, Result};

/// What the next IN transfer of the fake does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InStep {
    /// A packet (possibly empty: a zero-length packet), cut to the buffer of the transfer.
    Packet(Vec<u8>),
    /// The device is unplugged.
    Disconnect,
}

#[derive(Debug, Clone)]
struct Dev {
    address: u64,
    vendor_id: u16,
    product_id: u16,
    max_packet: usize,
}

/// Answers one OUT transfer: the IN steps it causes, in order (none for no answer).
pub type Responder = Box<dyn FnMut(&[u8]) -> Vec<InStep>>;

#[derive(Default)]
struct State {
    devices: Vec<Dev>,
    /// (search number, device): the device is plugged in when that many searches were made.
    arrivals: Vec<(usize, Dev)>,
    next_address: u64,
    searches: usize,
    opened: Vec<u64>,
    claimed: Vec<(u64, u8)>,
    configured: Vec<(u64, u8)>,
    resets: usize,
    outs: Vec<(u8, Vec<u8>)>,
    ins: VecDeque<InStep>,
    now: Millis,
    responder: Option<Responder>,
    controls: Vec<(VendorRequest, String)>,
    control_answers: VecDeque<Vec<u8>>,
}

/// The scripting and inspection handle of the fake backend. Clones share the state.
#[derive(Clone, Default)]
pub struct FakeUsb {
    state: Rc<RefCell<State>>,
}

impl FakeUsb {
    /// An empty bus.
    pub fn new() -> FakeUsb {
        let f = FakeUsb::default();
        f.state.borrow_mut().next_address = 1;
        f
    }

    /// Plug in a device; returns its bus address.
    pub fn plug(&self, vendor_id: u16, product_id: u16, max_packet: usize) -> u64 {
        let mut s = self.state.borrow_mut();
        let address = s.next_address;
        s.next_address += 1;
        s.devices.push(Dev {
            address,
            vendor_id,
            product_id,
            max_packet,
        });
        address
    }

    /// A device that appears under a new address when `search` searches were made (1 for the first).
    pub fn plug_at_search(
        &self,
        search: usize,
        vendor_id: u16,
        product_id: u16,
        max_packet: usize,
    ) {
        let mut s = self.state.borrow_mut();
        let address = s.next_address;
        s.next_address += 1;
        s.arrivals.push((
            search,
            Dev {
                address,
                vendor_id,
                product_id,
                max_packet,
            },
        ));
    }

    /// Queue an IN step.
    pub fn push_in(&self, step: InStep) {
        self.state.borrow_mut().ins.push_back(step);
    }

    /// Answer every later OUT transfer with `responder`: one IN step or none.
    pub fn respond_with(&self, mut responder: impl FnMut(&[u8]) -> Option<InStep> + 'static) {
        self.respond_with_steps(move |out| responder(out).into_iter().collect());
    }

    /// Answer every later OUT transfer with `responder`: any number of IN steps, in order (an answer longer than
    /// the IN buffer arrives as several packets, say).
    pub fn respond_with_steps(&self, responder: impl FnMut(&[u8]) -> Vec<InStep> + 'static) {
        self.state.borrow_mut().responder = Some(Box::new(responder));
    }

    /// Unplug every device now: transfers on an open device fail with `Disconnected`, searches find nothing.
    pub fn unplug_all(&self) {
        let mut s = self.state.borrow_mut();
        s.devices.clear();
    }

    /// Answer the next vendor IN control transfer with `data` (cut to the transfer's length). Without one, an IN
    /// transfer answers nothing.
    pub fn push_control_answer(&self, data: Vec<u8>) {
        self.state.borrow_mut().control_answers.push_back(data);
    }

    /// The vendor control transfers so far, in order: the fields the device received.
    pub fn controls(&self) -> Vec<VendorRequest> {
        self.state
            .borrow()
            .controls
            .iter()
            .map(|(r, _)| r.clone())
            .collect()
    }

    /// The ids of the gate entries that admitted each vendor control transfer, in order.
    pub fn control_entries(&self) -> Vec<String> {
        self.state
            .borrow()
            .controls
            .iter()
            .map(|(_, e)| e.clone())
            .collect()
    }

    /// The OUT transfers so far: endpoint and data.
    pub fn outs(&self) -> Vec<(u8, Vec<u8>)> {
        self.state.borrow().outs.clone()
    }

    /// The number of resets.
    pub fn resets(&self) -> usize {
        self.state.borrow().resets
    }

    /// The number of searches (list calls).
    pub fn searches(&self) -> usize {
        self.state.borrow().searches
    }

    /// The addresses that were opened.
    pub fn opened(&self) -> Vec<u64> {
        self.state.borrow().opened.clone()
    }

    /// The claimed interfaces: address and interface number.
    pub fn claimed(&self) -> Vec<(u64, u8)> {
        self.state.borrow().claimed.clone()
    }

    /// The configurations that were selected: address and configuration.
    pub fn configured(&self) -> Vec<(u64, u8)> {
        self.state.borrow().configured.clone()
    }

    /// An opener over this fake with the settings and the clock.
    pub fn opener(&self, settings: UsbSettings, clock: Box<dyn Clock>) -> UsbOpener {
        UsbOpener::new(settings, Box::new(self.clone()), clock)
    }
}

impl UsbBackend for FakeUsb {
    fn list(&mut self) -> Result<Vec<DeviceEntry>> {
        let mut s = self.state.borrow_mut();
        s.searches += 1;
        let n = s.searches;
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut s.arrivals)
            .into_iter()
            .partition(|(at, _)| *at <= n);
        s.arrivals = later;
        for (_, d) in now {
            s.devices.push(d);
        }
        Ok(s.devices
            .iter()
            .map(|d| DeviceEntry {
                address: d.address,
                vendor_id: d.vendor_id,
                product_id: d.product_id,
            })
            .collect())
    }

    fn open(&mut self, address: u64) -> Result<Box<dyn UsbDevice>> {
        let mut s = self.state.borrow_mut();
        let dev = s
            .devices
            .iter()
            .find(|d| d.address == address)
            .cloned()
            .ok_or(IoError::Disconnected)?;
        s.opened.push(address);
        Ok(Box::new(FakeDevice {
            state: Rc::clone(&self.state),
            dev,
        }))
    }
}

struct FakeDevice {
    state: Rc<RefCell<State>>,
    dev: Dev,
}

impl FakeDevice {
    /// Fails when the device was unplugged after this handle was opened.
    fn alive(&self) -> Result<()> {
        let s = self.state.borrow();
        if s.devices.iter().any(|d| d.address == self.dev.address) {
            Ok(())
        } else {
            Err(IoError::Disconnected)
        }
    }
}

impl UsbDevice for FakeDevice {
    fn set_configuration(&mut self, configuration: u8) -> Result<()> {
        self.alive()?;
        self.state
            .borrow_mut()
            .configured
            .push((self.dev.address, configuration));
        Ok(())
    }

    fn claim(&mut self, interface: u8) -> Result<()> {
        self.alive()?;
        self.state
            .borrow_mut()
            .claimed
            .push((self.dev.address, interface));
        Ok(())
    }

    fn reset(&mut self) -> Result<()> {
        self.alive()?;
        self.state.borrow_mut().resets += 1;
        Ok(())
    }

    fn max_packet_size(&mut self, _endpoint: u8) -> Result<usize> {
        self.alive()?;
        Ok(self.dev.max_packet)
    }

    fn bulk_out(&mut self, endpoint: u8, data: &[u8], _timeout: Millis) -> Result<()> {
        self.alive()?;
        let mut s = self.state.borrow_mut();
        s.outs.push((endpoint, data.to_vec()));
        let steps = s.responder.as_mut().map(|r| r(data)).unwrap_or_default();
        s.ins.extend(steps);
        Ok(())
    }

    fn bulk_in(&mut self, _endpoint: u8, buffer_size: usize, timeout: Millis) -> Result<Vec<u8>> {
        self.alive()?;
        let mut s = self.state.borrow_mut();
        match s.ins.pop_front() {
            Some(InStep::Packet(mut p)) => {
                p.truncate(buffer_size);
                Ok(p)
            }
            Some(InStep::Disconnect) => {
                let address = self.dev.address;
                s.devices.retain(|d| d.address != address);
                Err(IoError::Disconnected)
            }
            None => {
                s.now += timeout;
                Err(IoError::Timeout)
            }
        }
    }

    fn vendor_control(&mut self, request: GatedVendorRequest, _timeout: Millis) -> Result<Vec<u8>> {
        self.alive()?;
        let mut s = self.state.borrow_mut();
        let fields = VendorRequest {
            request: request.request(),
            value: request.value(),
            index: request.index(),
            data: request.data().clone(),
        };
        s.controls.push((fields, request.entry().to_string()));
        match request.data() {
            VendorData::In(n) => {
                let mut answer = s.control_answers.pop_front().unwrap_or_default();
                answer.truncate(usize::from(*n));
                Ok(answer)
            }
            VendorData::Out(_) => Ok(Vec::new()),
        }
    }

    fn now(&self) -> Millis {
        self.state.borrow().now
    }
}
