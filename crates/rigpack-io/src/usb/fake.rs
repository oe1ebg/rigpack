//! A fake USB backend: it scripts bulk transfers, timeouts, zero-length packets, disconnects and re-enumeration
//! under a new bus address, and records every vendor control transfer it receives (with scripted IN answers). For the
//! tests of this crate and the integration tier. Every id and address is made up.
//!
//! An optional responder answers each OUT transfer (a sans-IO fake radio, say): what it returns is queued as the next
//! IN steps, after the steps already queued.

use std::cell::RefCell;
use std::collections::{BTreeMap, VecDeque};
use std::rc::Rc;

use rigpack_proto::{GatedVendorRequest, Millis, UsbSettings, VendorData, VendorRequest};

use super::{
    ControlLimits, DeviceEntry, EndpointLayout, InterfaceLayout, TransferKind, UsbBackend,
    UsbDevice, UsbOpener,
};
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
    /// The scripted layout; `None` describes one interface that matches the row of the product id.
    layout: Option<Vec<InterfaceLayout>>,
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
    /// The IN queues of the other endpoints (observed ones), by endpoint address.
    endpoint_ins: BTreeMap<u8, VecDeque<InStep>>,
    /// Endpoints whose reads fail with an I/O error.
    failing: Vec<u8>,
    /// Every IN transfer, polls included: the endpoint address.
    in_transfers: Vec<u8>,
    /// Interfaces that an OS driver holds: a claim fails as held.
    held: Vec<u8>,
    /// Interfaces without a driver the USB stack can use: a claim fails as such.
    driverless: Vec<u8>,
    /// The operating system denies access when a device is opened.
    deny_open: bool,
    /// The operating system denies access when an interface is claimed.
    deny_claim: bool,
    /// The backend reports the limits of the native Windows backend.
    native_windows: bool,
    now: Millis,
    responder: Option<Responder>,
    /// Answers each OUT transfer with IN steps on another endpoint.
    side_responder: Option<(u8, Responder)>,
    controls: Vec<(VendorRequest, String)>,
    control_answers: VecDeque<Vec<u8>>,
    /// The settings of the opener made by [`FakeUsb::opener`]: the layout of a plain device comes from them.
    settings: Option<UsbSettings>,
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
            layout: None,
        });
        address
    }

    /// Plug in a device with a scripted layout (a composite device, or one that matches no row); returns its bus
    /// address. `interfaces` is what its descriptor lists.
    pub fn plug_with_layout(
        &self,
        vendor_id: u16,
        product_id: u16,
        max_packet: usize,
        interfaces: Vec<InterfaceLayout>,
    ) -> u64 {
        let address = self.plug(vendor_id, product_id, max_packet);
        let mut s = self.state.borrow_mut();
        if let Some(d) = s.devices.iter_mut().find(|d| d.address == address) {
            d.layout = Some(interfaces);
        }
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
                layout: None,
            },
        ));
    }

    /// Queue an IN step.
    pub fn push_in(&self, step: InStep) {
        self.state.borrow_mut().ins.push_back(step);
    }

    /// Queue an IN step on another endpoint than the declared one (it is collected only by a poll without waiting).
    pub fn push_in_on(&self, endpoint: u8, step: InStep) {
        self.state
            .borrow_mut()
            .endpoint_ins
            .entry(endpoint)
            .or_default()
            .push_back(step);
    }

    /// After every later OUT transfer, queue the steps `responder` returns on `endpoint` (an observed endpoint).
    pub fn respond_on(&self, endpoint: u8, responder: impl FnMut(&[u8]) -> Vec<InStep> + 'static) {
        self.state.borrow_mut().side_responder = Some((endpoint, Box::new(responder)));
    }

    /// Make every later read of `endpoint` fail with an I/O error.
    pub fn fail_endpoint(&self, endpoint: u8) {
        self.state.borrow_mut().failing.push(endpoint);
    }

    /// Mark `interface` as held by an OS driver: a claim of it fails as held.
    pub fn hold_interface(&self, interface: u8) {
        let mut s = self.state.borrow_mut();
        if !s.held.contains(&interface) {
            s.held.push(interface);
        }
    }

    /// The OS driver lets go of `interface`.
    pub fn release_interface(&self, interface: u8) {
        self.state.borrow_mut().held.retain(|i| *i != interface);
    }

    /// Whether an OS driver still holds `interface`.
    pub fn is_held(&self, interface: u8) -> bool {
        self.state.borrow().held.contains(&interface)
    }

    /// Mark `interface` as having no usable driver (or clear the mark): a claim of it fails as such.
    pub fn set_driver_missing(&self, interface: u8, missing: bool) {
        let mut s = self.state.borrow_mut();
        s.driverless.retain(|i| *i != interface);
        if missing {
            s.driverless.push(interface);
        }
    }

    /// Deny (or allow again) access to every device when it is opened.
    pub fn deny_open(&self, deny: bool) {
        self.state.borrow_mut().deny_open = deny;
    }

    /// Deny (or allow again) access when an interface is claimed.
    pub fn deny_claim(&self, deny: bool) {
        self.state.borrow_mut().deny_claim = deny;
    }

    /// Act as the native Windows backend: it reports that it cannot reset a device or set a configuration. The fake
    /// device still counts such a call, so a test sees one that should not have been made.
    pub fn act_as_native_windows(&self) {
        self.state.borrow_mut().native_windows = true;
    }

    /// The endpoint address of every IN transfer so far (polls included), in order.
    pub fn in_transfers(&self) -> Vec<u8> {
        self.state.borrow().in_transfers.clone()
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
        self.state.borrow_mut().settings = Some(settings.clone());
        UsbOpener::new(settings, Box::new(self.clone()), clock)
    }
}

impl UsbBackend for FakeUsb {
    fn control_limits(&self) -> ControlLimits {
        if self.state.borrow().native_windows {
            ControlLimits::WINDOWS
        } else {
            ControlLimits::NONE
        }
    }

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
        if s.deny_open {
            return Err(IoError::UsbPermissionDenied {
                operation: "open".to_string(),
            });
        }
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
        if self.state.borrow().held.contains(&interface) {
            return Err(IoError::InterfaceHeld { interface });
        }
        if self.state.borrow().driverless.contains(&interface) {
            return Err(IoError::UsbDriverMissing { interface });
        }
        if self.state.borrow().deny_claim {
            return Err(IoError::UsbPermissionDenied {
                operation: "claim interface".to_string(),
            });
        }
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
        if let Some((endpoint, r)) = s.side_responder.as_mut() {
            let (endpoint, steps) = (*endpoint, r(data));
            s.endpoint_ins.entry(endpoint).or_default().extend(steps);
        }
        Ok(())
    }

    fn bulk_in(&mut self, endpoint: u8, buffer_size: usize, timeout: Millis) -> Result<Vec<u8>> {
        self.alive()?;
        let mut s = self.state.borrow_mut();
        s.in_transfers.push(endpoint);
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

    fn bulk_in_poll(&mut self, endpoint: u8, buffer_size: usize) -> Result<Option<Vec<u8>>> {
        self.alive()?;
        let mut s = self.state.borrow_mut();
        s.in_transfers.push(endpoint);
        if s.failing.contains(&endpoint) {
            return Err(IoError::Io {
                operation: "read".to_string(),
                source: std::io::Error::other("injected"),
            });
        }
        match s
            .endpoint_ins
            .get_mut(&endpoint)
            .and_then(VecDeque::pop_front)
        {
            Some(InStep::Packet(mut p)) => {
                p.truncate(buffer_size);
                Ok(Some(p))
            }
            Some(InStep::Disconnect) => {
                let address = self.dev.address;
                s.devices.retain(|d| d.address != address);
                Err(IoError::Disconnected)
            }
            None => Ok(None),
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

    fn layout(&mut self) -> Result<Vec<InterfaceLayout>> {
        self.alive()?;
        if let Some(l) = &self.dev.layout {
            return Ok(l.clone());
        }
        let s = self.state.borrow();
        let row = s
            .settings
            .as_ref()
            .and_then(|u| u.layout(self.dev.product_id));
        let bulk = |address| EndpointLayout {
            address,
            kind: TransferKind::Bulk,
        };
        Ok(row
            .map(|r| {
                let mut endpoints = vec![bulk(r.endpoint_out), bulk(r.endpoint_in)];
                endpoints.extend(r.observed_endpoint_in.map(bulk));
                vec![InterfaceLayout {
                    number: r.interface,
                    endpoints,
                }]
            })
            .unwrap_or_default())
    }
}
