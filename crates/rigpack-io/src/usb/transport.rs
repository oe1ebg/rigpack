//! [`UsbPacketTransport`]: the packet transport over a USB device's bulk endpoints.

use std::cell::RefCell;
use std::rc::Rc;

use rigpack_proto::{
    GatedFrame, GatedVendorRequest, Millis, UsbSettings, VendorData, VendorRequest,
};

use super::{ControlLimits, DeviceControl, Observation, UsbAdapter, UsbDevice, UsbOperation};
use crate::error::{IoError, Result};
use crate::transport::{Control, PacketTransport};

/// One gated frame is one bulk OUT transfer; one receive is one bulk IN transfer.
pub struct UsbPacketTransport {
    device: Box<dyn UsbDevice>,
    settings: UsbSettings,
    adapter: Rc<dyn UsbAdapter>,
    recv_timeout: Millis,
    out_packet_size: Option<usize>,
    started: bool,
    dead: bool,
    log: Rc<RefCell<Vec<Observation>>>,
    /// The packets collected since the capture of this transport asked ([`PacketTransport::observed`]).
    pending: Vec<(u8, Millis, Vec<u8>)>,
    /// False once a read of the observed endpoint failed: observation stops for this transport.
    observing: bool,
    /// The number of interfaces of the device's active configuration (0 until the opener sets it).
    interfaces: usize,
    /// The device controls the backend cannot carry out (none until the opener sets them).
    limits: ControlLimits,
}

/// The most packets one collection takes from the observed endpoint.
const OBSERVE_BURST: usize = 64;

impl UsbPacketTransport {
    /// A transport over an opened device whose interface is claimed.
    pub(crate) fn new(
        device: Box<dyn UsbDevice>,
        settings: UsbSettings,
        adapter: Rc<dyn UsbAdapter>,
        log: Rc<RefCell<Vec<Observation>>>,
    ) -> UsbPacketTransport {
        UsbPacketTransport {
            device,
            recv_timeout: settings.recv_timeout_ms,
            adapter,
            out_packet_size: None,
            started: false,
            dead: false,
            observing: settings.observed_endpoint_in.is_some(),
            log,
            pending: Vec::new(),
            settings,
            interfaces: 0,
            limits: ControlLimits::NONE,
        }
    }

    /// Record how many interfaces the device has: a reset of a composite device is refused.
    pub(crate) fn set_interfaces(&mut self, n: usize) {
        self.interfaces = n;
    }

    /// Record the backend's limits: such a control is refused without a device call.
    pub(crate) fn set_control_limits(&mut self, limits: ControlLimits) {
        self.limits = limits;
    }

    /// A device reset resets every interface, so it is refused on a composite device.
    fn reset_device(&mut self) -> Result<()> {
        self.limits.check(DeviceControl::Reset)?;
        if self.interfaces > 1 {
            return Err(IoError::Unsupported(format!(
                "reset of a composite USB device ({} interfaces): a device reset resets every interface",
                self.interfaces
            )));
        }
        self.device.reset()
    }

    /// Collect the packets that have arrived on the observed endpoint, without waiting. An error ends the
    /// observation of this transport and is never returned.
    fn observe(&mut self) {
        let Some(endpoint) = self.settings.observed_endpoint_in else {
            return;
        };
        for _ in 0..OBSERVE_BURST {
            if !self.observing || self.dead {
                return;
            }
            match self
                .device
                .bulk_in_poll(endpoint, self.settings.in_buffer_size)
            {
                Ok(Some(bytes)) => {
                    if !bytes.is_empty() {
                        let time = self.device.now();
                        self.pending.push((endpoint, time, bytes.clone()));
                        self.log.borrow_mut().push(Observation {
                            endpoint,
                            time,
                            bytes,
                        });
                    }
                }
                Ok(None) => return,
                Err(_) => self.observing = false,
            }
        }
    }

    /// Run a device call; a disconnect ends the transport for good (nothing is sent on a dead link).
    fn guarded<T>(&mut self, call: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        if self.dead {
            return Err(IoError::Disconnected);
        }
        let r = call(self);
        if matches!(r, Err(IoError::Disconnected)) {
            self.dead = true;
        }
        r
    }

    /// Carry out one operation: the IN data of a vendor IN transfer (at most its gated length), else nothing.
    pub(crate) fn run(&mut self, op: UsbOperation) -> Result<Vec<u8>> {
        match op {
            UsbOperation::SetConfiguration(c) => {
                self.limits.check(DeviceControl::SetConfiguration)?;
                self.device.set_configuration(c).map(|()| Vec::new())
            }
            UsbOperation::ClaimInterface(i) => self.device.claim(i).map(|()| Vec::new()),
            UsbOperation::Reset => self.reset_device().map(|()| Vec::new()),
            UsbOperation::RecvTimeout(ms) => {
                self.recv_timeout = ms;
                Ok(Vec::new())
            }
            UsbOperation::Vendor(request) => {
                let limit = match request.data() {
                    VendorData::In(n) => usize::from(*n),
                    VendorData::Out(_) => 0,
                };
                let mut data = self
                    .device
                    .vendor_control(request, self.settings.send_timeout_ms)?;
                data.truncate(limit);
                Ok(data)
            }
        }
    }
}

impl PacketTransport for UsbPacketTransport {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        let r = self.send_frame(frame);
        self.observe();
        r
    }

    fn recv(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        let r = self.recv_packet(timeout, max_len);
        self.observe();
        r
    }

    fn now(&self) -> Millis {
        self.device.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        let op = self.adapter.operation(&control)?;
        self.guarded(|t| t.run(op)).map(drop)
    }

    fn reset(&mut self) -> Result<()> {
        self.guarded(|t| t.reset_device())
    }

    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        self.adapter.vendor_requests(control)
    }

    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        self.guarded(|t| t.run(UsbOperation::Vendor(request)))
    }

    fn observed(&mut self) -> Vec<(u8, Millis, Vec<u8>)> {
        std::mem::take(&mut self.pending)
    }
}

impl UsbPacketTransport {
    fn send_frame(&mut self, frame: GatedFrame) -> Result<()> {
        self.guarded(|t| {
            if !t.started {
                if t.settings.reset_on_start {
                    t.reset_device()?;
                }
                t.started = true;
            }
            let bytes = frame.bytes();
            let (ep, timeout) = (t.settings.endpoint_out, t.settings.send_timeout_ms);
            t.device.bulk_out(ep, bytes, timeout)?;
            if t.settings.zero_length_packets && !bytes.is_empty() {
                let size = match t.out_packet_size {
                    Some(size) => size,
                    None => {
                        let size = t.device.max_packet_size(ep)?;
                        t.out_packet_size = Some(size);
                        size
                    }
                };
                if bytes.len().is_multiple_of(size) {
                    t.device.bulk_out(ep, &[], timeout)?;
                }
            }
            Ok(())
        })
    }

    fn recv_packet(&mut self, timeout: Millis, max_len: usize) -> Result<Vec<u8>> {
        self.guarded(|t| {
            let timeout = if timeout == 0 {
                t.recv_timeout
            } else {
                timeout
            };
            let mut packet =
                t.device
                    .bulk_in(t.settings.endpoint_in, t.settings.in_buffer_size, timeout)?;
            packet.truncate(max_len);
            Ok(packet)
        })
    }
}
