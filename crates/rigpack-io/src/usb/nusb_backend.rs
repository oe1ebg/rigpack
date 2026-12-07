//! The only file that forwards to the `nusb` crate: device listing, open, claim, bulk transfers, gated vendor control
//! transfers and reset. It holds
//! no logic beyond forwarding and the mapping of errors (excluded from the coverage floor, see
//! `tools/coverage_floors.json`; the fake backend serves every test).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use nusb::transfer::{
    Buffer, Bulk, ControlIn, ControlOut, ControlType, In, Out, Recipient, TransferError,
};
use nusb::{Device, DeviceInfo, Endpoint, Interface, MaybeFuture};
use rigpack_proto::{GatedVendorRequest, Millis, VendorData};

use nusb::descriptors::TransferType;

use super::{
    ControlLimits, DeviceControl, DeviceEntry, EndpointLayout, InterfaceLayout, TransferKind,
    UsbBackend, UsbDevice,
};
use crate::error::{IoError, Result};

/// The system's USB stack. A listed device is kept by the number of its listing, so that `open` opens the one that
/// was found.
#[derive(Default)]
pub(crate) struct NusbBackend {
    listed: Vec<DeviceInfo>,
}

fn map_error(operation: &str, e: nusb::Error) -> IoError {
    match e.kind() {
        nusb::ErrorKind::Disconnected => IoError::Disconnected,
        _ => IoError::Io {
            operation: operation.to_string(),
            source: e.into(),
        },
    }
}

/// The operating system refuses the user access to the device: a permission the product has to provide.
fn map_access(operation: &str, e: nusb::Error) -> IoError {
    match e.kind() {
        nusb::ErrorKind::PermissionDenied => IoError::UsbPermissionDenied {
            operation: operation.to_string(),
        },
        _ => map_error(operation, e),
    }
}

/// A claim fails as busy when another driver holds the interface, and as unsupported when the interface has no driver
/// the USB stack can use: both are refusals, never a reason to take or replace a driver.
fn map_claim(interface: u8, e: nusb::Error) -> IoError {
    match e.kind() {
        nusb::ErrorKind::Busy => IoError::InterfaceHeld { interface },
        nusb::ErrorKind::Unsupported => IoError::UsbDriverMissing { interface },
        _ => map_access("claim interface", e),
    }
}

/// A reset or a configuration that the USB stack does not support has an error of its own.
fn map_control(control: DeviceControl, e: nusb::Error) -> IoError {
    match e.kind() {
        nusb::ErrorKind::Unsupported => IoError::UsbControlUnsupported {
            control: control.name(),
            platform: if cfg!(target_os = "windows") {
                ControlLimits::WINDOWS.platform
            } else {
                std::env::consts::OS
            },
        },
        _ => map_error(control.name(), e),
    }
}

fn map_transfer(operation: &str, e: TransferError) -> IoError {
    match e {
        TransferError::Cancelled => IoError::Timeout,
        TransferError::Disconnected => IoError::Disconnected,
        other => IoError::Io {
            operation: operation.to_string(),
            source: std::io::Error::other(other.to_string()),
        },
    }
}

impl UsbBackend for NusbBackend {
    fn control_limits(&self) -> ControlLimits {
        // chosen by the build target only
        if cfg!(target_os = "windows") {
            ControlLimits::WINDOWS
        } else {
            ControlLimits::NONE
        }
    }

    fn list(&mut self) -> Result<Vec<DeviceEntry>> {
        self.listed = nusb::list_devices()
            .wait()
            .map_err(|e| map_error("list devices", e))?
            .collect();
        Ok(self
            .listed
            .iter()
            .enumerate()
            .map(|(i, d)| DeviceEntry {
                address: i as u64,
                vendor_id: d.vendor_id(),
                product_id: d.product_id(),
            })
            .collect())
    }

    fn open(&mut self, address: u64) -> Result<Box<dyn UsbDevice>> {
        let info = usize::try_from(address)
            .ok()
            .and_then(|i| self.listed.get(i))
            .ok_or(IoError::Disconnected)?;
        let device = info.open().wait().map_err(|e| map_access("open", e))?;
        Ok(Box::new(NusbDevice {
            device,
            interface: None,
            out: HashMap::new(),
            inn: HashMap::new(),
            start: Instant::now(),
        }))
    }
}

struct NusbDevice {
    device: Device,
    interface: Option<Interface>,
    out: HashMap<u8, Endpoint<Bulk, Out>>,
    inn: HashMap<u8, Endpoint<Bulk, In>>,
    start: Instant,
}

impl NusbDevice {
    fn interface(&self) -> Result<&Interface> {
        self.interface
            .as_ref()
            .ok_or_else(|| IoError::Unsupported("no interface is claimed".to_string()))
    }
}

impl UsbDevice for NusbDevice {
    fn set_configuration(&mut self, configuration: u8) -> Result<()> {
        self.device
            .set_configuration(configuration)
            .wait()
            .map_err(|e| map_control(DeviceControl::SetConfiguration, e))
    }

    fn claim(&mut self, interface: u8) -> Result<()> {
        let i = self
            .device
            .claim_interface(interface)
            .wait()
            .map_err(|e| map_claim(interface, e))?;
        self.interface = Some(i);
        Ok(())
    }

    fn reset(&mut self) -> Result<()> {
        self.device
            .reset()
            .wait()
            .map_err(|e| map_control(DeviceControl::Reset, e))
    }

    fn max_packet_size(&mut self, endpoint: u8) -> Result<usize> {
        if !self.out.contains_key(&endpoint) {
            let ep = self
                .interface()?
                .endpoint::<Bulk, Out>(endpoint)
                .map_err(|e| map_error("open endpoint", e))?;
            self.out.insert(endpoint, ep);
        }
        Ok(self.out[&endpoint].max_packet_size())
    }

    fn bulk_out(&mut self, endpoint: u8, data: &[u8], timeout: Millis) -> Result<()> {
        self.max_packet_size(endpoint)?;
        let ep = self.out.get_mut(&endpoint).expect("opened above");
        let c = ep.transfer_blocking(Buffer::from(data), Duration::from_millis(timeout));
        c.status.map_err(|e| map_transfer("write", e))
    }

    fn bulk_in(&mut self, endpoint: u8, buffer_size: usize, timeout: Millis) -> Result<Vec<u8>> {
        if !self.inn.contains_key(&endpoint) {
            let ep = self
                .interface()?
                .endpoint::<Bulk, In>(endpoint)
                .map_err(|e| map_error("open endpoint", e))?;
            self.inn.insert(endpoint, ep);
        }
        let ep = self.inn.get_mut(&endpoint).expect("opened above");
        // an IN buffer is a multiple of the max packet size
        let mps = ep.max_packet_size().max(1);
        let len = buffer_size.div_ceil(mps) * mps;
        let c = ep.transfer_blocking(Buffer::new(len), Duration::from_millis(timeout));
        c.status.map_err(|e| map_transfer("read", e))?;
        Ok(c.buffer[..c.actual_len].to_vec())
    }

    fn bulk_in_poll(&mut self, endpoint: u8, buffer_size: usize) -> Result<Option<Vec<u8>>> {
        match self.bulk_in(endpoint, buffer_size, 1) {
            Ok(p) => Ok(Some(p)),
            Err(IoError::Timeout) => Ok(None),
            Err(e) => Err(e),
        }
    }

    fn vendor_control(&mut self, request: GatedVendorRequest, timeout: Millis) -> Result<Vec<u8>> {
        let timeout = Duration::from_millis(timeout);
        let interface = self.interface()?;
        match request.data() {
            VendorData::Out(data) => interface
                .control_out(
                    ControlOut {
                        control_type: ControlType::Vendor,
                        recipient: Recipient::Device,
                        request: request.request(),
                        value: request.value(),
                        index: request.index(),
                        data,
                    },
                    timeout,
                )
                .wait()
                .map(|()| Vec::new())
                .map_err(|e| map_transfer("vendor control out", e)),
            VendorData::In(length) => {
                let mut data = interface
                    .control_in(
                        ControlIn {
                            control_type: ControlType::Vendor,
                            recipient: Recipient::Device,
                            request: request.request(),
                            value: request.value(),
                            index: request.index(),
                            length: *length,
                        },
                        timeout,
                    )
                    .wait()
                    .map_err(|e| map_transfer("vendor control in", e))?;
                data.truncate(usize::from(*length));
                Ok(data)
            }
        }
    }

    fn layout(&mut self) -> Result<Vec<InterfaceLayout>> {
        let configuration = self
            .device
            .active_configuration()
            .map_err(|e| IoError::Io {
                operation: "read the configuration descriptor".to_string(),
                source: std::io::Error::other(e.to_string()),
            })?;
        Ok(configuration
            .interfaces()
            .filter_map(|group| {
                let number = group.interface_number();
                group
                    .alt_settings()
                    .find(|alt| alt.alternate_setting() == 0)
                    .map(|alt| InterfaceLayout {
                        number,
                        endpoints: alt
                            .endpoints()
                            .map(|e| EndpointLayout {
                                address: e.address(),
                                kind: match e.transfer_type() {
                                    TransferType::Control => TransferKind::Control,
                                    TransferType::Isochronous => TransferKind::Isochronous,
                                    TransferType::Bulk => TransferKind::Bulk,
                                    TransferType::Interrupt => TransferKind::Interrupt,
                                },
                            })
                            .collect(),
                    })
            })
            .collect())
    }

    fn now(&self) -> Millis {
        Millis::try_from(self.start.elapsed().as_millis()).unwrap_or(Millis::MAX)
    }
}
