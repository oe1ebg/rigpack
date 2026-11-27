//! The byte-stream transport over a serial port (the `serialport` crate, no system library).
//!
//! The clock is a monotonic [`Instant`] taken when the port is opened. A receive reads until the deadline, or
//! until the line has been quiet for the read timeout once bytes have arrived (a machine buffers a partial frame
//! and calls again). Nothing arriving by the deadline is `Timeout`; a broken or removed port is `Disconnected`.

use std::io::{ErrorKind, Read, Write};
use std::time::{Duration, Instant};

use rigpack_proto::{FlowControl, GatedFrame, Millis, Parity, TransportSettings};
use serialport::{DataBits, SerialPort, StopBits};

use crate::error::{IoError, Result};
use crate::transport::{Control, Opener, StreamTransport};

/// The read timeout until a `Control::Timeout` sets another, in milliseconds.
pub const DEFAULT_READ_TIMEOUT_MS: Millis = 50;

/// A serial line.
pub struct SerialTransport {
    port: Box<dyn SerialPort>,
    start: Instant,
    read_timeout: Millis,
}

fn os_error(operation: &str, e: serialport::Error) -> IoError {
    match e.kind() {
        serialport::ErrorKind::NoDevice => IoError::Disconnected,
        _ => IoError::from_os(operation, e.into()),
    }
}

impl SerialTransport {
    /// Open `path` with the line settings.
    pub fn open(path: &str, settings: &TransportSettings) -> Result<SerialTransport> {
        SerialTransport::open_with_flow(path, settings, FlowControl::None)
    }

    /// Open `path` with the line settings and the flow control, which is set after the line settings.
    pub fn open_with_flow(
        path: &str,
        settings: &TransportSettings,
        flow: FlowControl,
    ) -> Result<SerialTransport> {
        let port = serialport::new(path, settings.rate)
            .timeout(Duration::from_millis(DEFAULT_READ_TIMEOUT_MS))
            .open()
            .map_err(|e| IoError::Io {
                operation: format!("open {path}"),
                source: e.into(),
            })?;
        SerialTransport::configured(port, settings, flow)
    }

    /// Wrap an open port: apply the line settings, then the flow control.
    pub(crate) fn configured(
        port: Box<dyn SerialPort>,
        settings: &TransportSettings,
        flow: FlowControl,
    ) -> Result<SerialTransport> {
        let mut t = SerialTransport::from_port(port);
        t.apply(Control::Line(settings.clone()))?;
        let flow = match flow {
            FlowControl::None => serialport::FlowControl::None,
            FlowControl::Software => serialport::FlowControl::Software,
            FlowControl::Hardware => serialport::FlowControl::Hardware,
        };
        t.port
            .set_flow_control(flow)
            .map_err(|e| os_error("set flow control", e))?;
        Ok(t)
    }

    pub(crate) fn from_port(port: Box<dyn SerialPort>) -> SerialTransport {
        SerialTransport {
            port,
            start: Instant::now(),
            read_timeout: DEFAULT_READ_TIMEOUT_MS,
        }
    }

    fn line(&mut self, s: &TransportSettings) -> Result<()> {
        let data_bits = match s.data_bits {
            5 => DataBits::Five,
            6 => DataBits::Six,
            7 => DataBits::Seven,
            8 => DataBits::Eight,
            n => return Err(IoError::Unsupported(format!("data_bits {n}"))),
        };
        let stop_bits = match s.stop_bits {
            1 => StopBits::One,
            2 => StopBits::Two,
            n => return Err(IoError::Unsupported(format!("stop_bits {n}"))),
        };
        let parity = match s.parity {
            Parity::None => serialport::Parity::None,
            Parity::Even => serialport::Parity::Even,
            Parity::Odd => serialport::Parity::Odd,
        };
        let port = &mut self.port;
        port.set_baud_rate(s.rate)
            .and_then(|()| port.set_data_bits(data_bits))
            .and_then(|()| port.set_parity(parity))
            .and_then(|()| port.set_stop_bits(stop_bits))
            .map_err(|e| os_error("configure line", e))
    }
}

impl StreamTransport for SerialTransport {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        let bytes = frame.into_send();
        self.port
            .write_all(&bytes)
            .and_then(|()| self.port.flush())
            .map_err(|e| IoError::from_os("write", e))
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        let mut got = Vec::new();
        let mut buf = [0u8; 256];
        loop {
            let remaining = deadline.saturating_sub(self.now());
            if remaining == 0 {
                break;
            }
            let wait = remaining.min(self.read_timeout.max(1));
            self.port
                .set_timeout(Duration::from_millis(wait))
                .map_err(|e| os_error("set timeout", e))?;
            match self.port.read(&mut buf) {
                Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                // quiet: what has arrived is the answer so far
                Ok(_) => {
                    if !got.is_empty() {
                        break;
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::WouldBlock) => {
                    if !got.is_empty() {
                        break;
                    }
                }
                Err(e) => return Err(IoError::from_os("read", e)),
            }
        }
        if got.is_empty() {
            Err(IoError::Timeout)
        } else {
            Ok(got)
        }
    }

    fn now(&self) -> Millis {
        Millis::try_from(self.start.elapsed().as_millis()).unwrap_or(Millis::MAX)
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        match control {
            Control::Line(s) => self.line(&s),
            Control::ModemLines { dtr, rts } => self
                .port
                .write_data_terminal_ready(dtr)
                .and_then(|()| self.port.write_request_to_send(rts))
                .map_err(|e| os_error("modem lines", e)),
            Control::Timeout(ms) => {
                self.read_timeout = ms;
                self.port
                    .set_timeout(Duration::from_millis(ms))
                    .map_err(|e| os_error("set timeout", e))
            }
            Control::Reset => Err(IoError::Unsupported("reset on a stream transport".into())),
            Control::Purge => self
                .port
                .clear(serialport::ClearBuffer::Input)
                .map_err(|e| os_error("purge input", e)),
        }
    }
}

/// The [`Opener`] of a serial line: it opens its port path with the line settings, the first time and again after
/// the radio went away.
pub struct SerialOpener {
    path: String,
    settings: TransportSettings,
    flow: FlowControl,
}

impl SerialOpener {
    /// An opener of `path` with the line settings and no flow control.
    pub fn new(path: &str, settings: TransportSettings) -> SerialOpener {
        SerialOpener::with_flow(path, settings, FlowControl::None)
    }

    /// An opener of `path` with the line settings and the flow control the pack declares.
    pub fn with_flow(path: &str, settings: TransportSettings, flow: FlowControl) -> SerialOpener {
        SerialOpener {
            path: path.to_string(),
            settings,
            flow,
        }
    }
}

impl Opener for SerialOpener {
    fn open(&mut self) -> Result<Box<dyn StreamTransport>> {
        let t = SerialTransport::open_with_flow(&self.path, &self.settings, self.flow)?;
        Ok(Box::new(t))
    }
}

/// The names of the serial ports of the system, sorted. Nothing is opened. The names are all this lists: no vendor
/// or product id, no description.
pub fn list_ports() -> Result<Vec<String>> {
    port_names(serialport::available_ports())
}

/// The sorted names of an enumeration result.
pub(crate) fn port_names(
    found: serialport::Result<Vec<serialport::SerialPortInfo>>,
) -> Result<Vec<String>> {
    let mut names: Vec<String> = found
        .map_err(|e| os_error("list ports", e))?
        .into_iter()
        .map(|p| p.port_name)
        .collect();
    names.sort();
    Ok(names)
}

/// The serial ports of the system as port descriptions (`name`, `kind`, and for a USB port `usb_vendor`,
/// `usb_product` and `description`), sorted by name. Nothing is opened.
pub fn describe_ports() -> Result<Vec<serde_json::Value>> {
    port_descriptions(serialport::available_ports())
}

/// The sorted port descriptions of an enumeration result: `kind` is `usb`, `pci`, `bluetooth` or `unknown`; a USB
/// port has its vendor and product id as 4 lower-case hex digits and a description made of the manufacturer and
/// the product strings joined by a space (a missing part is left out, and no description is given when both are).
pub(crate) fn port_descriptions(
    found: serialport::Result<Vec<serialport::SerialPortInfo>>,
) -> Result<Vec<serde_json::Value>> {
    use serde_json::{json, Map, Value};
    let mut ports: Vec<(String, Value)> = Vec::new();
    for p in found.map_err(|e| os_error("list ports", e))? {
        let mut o = Map::new();
        o.insert("name".into(), json!(p.port_name));
        match p.port_type {
            serialport::SerialPortType::UsbPort(u) => {
                o.insert("kind".into(), json!("usb"));
                o.insert("usb_vendor".into(), json!(format!("{:04x}", u.vid)));
                o.insert("usb_product".into(), json!(format!("{:04x}", u.pid)));
                let parts: Vec<String> = [u.manufacturer, u.product]
                    .into_iter()
                    .flatten()
                    .filter(|t| !t.is_empty())
                    .collect();
                if !parts.is_empty() {
                    o.insert("description".into(), json!(parts.join(" ")));
                }
            }
            serialport::SerialPortType::PciPort => {
                o.insert("kind".into(), json!("pci"));
            }
            serialport::SerialPortType::BluetoothPort => {
                o.insert("kind".into(), json!("bluetooth"));
            }
            serialport::SerialPortType::Unknown => {
                o.insert("kind".into(), json!("unknown"));
            }
        }
        ports.push((p.port_name, Value::Object(o)));
    }
    ports.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(ports.into_iter().map(|(_, v)| v).collect())
}
