//! The serial transport over a test double of `serialport::SerialPort`. No device is opened.

use std::collections::VecDeque;
use std::io::{self, ErrorKind, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serialport::{ClearBuffer, DataBits, FlowControl, Parity, SerialPort, StopBits};

use super::{ident, settings};
use crate::serial::{SerialTransport, DEFAULT_READ_TIMEOUT_MS};
use crate::{Control, IoError, StreamTransport};

#[derive(Default)]
struct State {
    reads: VecDeque<io::Result<Vec<u8>>>,
    writes: Vec<Vec<u8>>,
    log: Vec<String>,
    write_error: Option<ErrorKind>,
    setter_error: Option<serialport::ErrorKind>,
    timeout: Duration,
}

#[derive(Clone, Default)]
struct Double(Arc<Mutex<State>>);

impl Double {
    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    fn log(&self, s: String) -> serialport::Result<()> {
        let mut st = self.state();
        st.log.push(s);
        match st.setter_error {
            Some(k) => Err(serialport::Error::new(k, "double")),
            None => Ok(()),
        }
    }

    fn transport(&self) -> SerialTransport {
        SerialTransport::from_port(Box::new(self.clone()))
    }
}

impl Read for Double {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.state().reads.pop_front() {
            Some(Ok(b)) => {
                buf[..b.len()].copy_from_slice(&b);
                Ok(b.len())
            }
            Some(Err(e)) => Err(e),
            None => Err(io::Error::new(ErrorKind::TimedOut, "quiet")),
        }
    }
}

impl Write for Double {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Some(k) = self.state().write_error {
            return Err(io::Error::new(k, "double"));
        }
        self.state().writes.push(buf.to_vec());
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl SerialPort for Double {
    fn name(&self) -> Option<String> {
        None
    }
    fn baud_rate(&self) -> serialport::Result<u32> {
        Ok(0)
    }
    fn data_bits(&self) -> serialport::Result<DataBits> {
        Ok(DataBits::Eight)
    }
    fn flow_control(&self) -> serialport::Result<FlowControl> {
        Ok(FlowControl::None)
    }
    fn parity(&self) -> serialport::Result<Parity> {
        Ok(Parity::None)
    }
    fn stop_bits(&self) -> serialport::Result<StopBits> {
        Ok(StopBits::One)
    }
    fn timeout(&self) -> Duration {
        self.state().timeout
    }
    fn set_baud_rate(&mut self, baud_rate: u32) -> serialport::Result<()> {
        self.log(format!("baud {baud_rate}"))
    }
    fn set_data_bits(&mut self, data_bits: DataBits) -> serialport::Result<()> {
        self.log(format!("data {data_bits}"))
    }
    fn set_flow_control(&mut self, flow: FlowControl) -> serialport::Result<()> {
        self.log(format!("flow {flow:?}"))
    }
    fn set_parity(&mut self, parity: Parity) -> serialport::Result<()> {
        self.log(format!("parity {parity:?}"))
    }
    fn set_stop_bits(&mut self, stop_bits: StopBits) -> serialport::Result<()> {
        self.log(format!("stop {stop_bits}"))
    }
    fn set_timeout(&mut self, timeout: Duration) -> serialport::Result<()> {
        self.state().timeout = timeout;
        self.log(format!("timeout {}", timeout.as_millis()))
    }
    fn write_request_to_send(&mut self, level: bool) -> serialport::Result<()> {
        self.log(format!("rts {level}"))
    }
    fn write_data_terminal_ready(&mut self, level: bool) -> serialport::Result<()> {
        self.log(format!("dtr {level}"))
    }
    fn read_clear_to_send(&mut self) -> serialport::Result<bool> {
        Ok(false)
    }
    fn read_data_set_ready(&mut self) -> serialport::Result<bool> {
        Ok(false)
    }
    fn read_ring_indicator(&mut self) -> serialport::Result<bool> {
        Ok(false)
    }
    fn read_carrier_detect(&mut self) -> serialport::Result<bool> {
        Ok(false)
    }
    fn bytes_to_read(&self) -> serialport::Result<u32> {
        Ok(0)
    }
    fn bytes_to_write(&self) -> serialport::Result<u32> {
        Ok(0)
    }
    fn clear(&self, which: ClearBuffer) -> serialport::Result<()> {
        self.log(format!("clear {which:?}"))
    }
    fn try_clone(&self) -> serialport::Result<Box<dyn SerialPort>> {
        Ok(Box::new(self.clone()))
    }
    fn set_break(&self) -> serialport::Result<()> {
        Ok(())
    }
    fn clear_break(&self) -> serialport::Result<()> {
        Ok(())
    }
}

#[test]
fn the_line_settings_map_to_the_typed_setters() {
    let d = Double::default();
    let mut t = d.transport();
    t.apply(Control::Line(settings())).unwrap();
    assert_eq!(
        d.state().log,
        ["baud 9600", "data Eight", "parity Even", "stop Two"]
    );
    for (bits, name) in [(5, "data Five"), (6, "data Six"), (7, "data Seven")] {
        let mut s = settings();
        s.data_bits = bits;
        d.state().log.clear();
        t.apply(Control::Line(s)).unwrap();
        assert_eq!(d.state().log[1], name);
    }
    for (p, name) in [
        (rigpack_proto::Parity::None, "parity None"),
        (rigpack_proto::Parity::Odd, "parity Odd"),
    ] {
        let mut s = settings();
        s.parity = p;
        s.stop_bits = 1;
        d.state().log.clear();
        t.apply(Control::Line(s)).unwrap();
        assert_eq!(d.state().log[2], name);
        assert_eq!(d.state().log[3], "stop One");
    }
}

#[test]
fn an_unsupported_line_value_is_refused_naming_the_setting() {
    let d = Double::default();
    let mut t = d.transport();
    let mut s = settings();
    s.data_bits = 9;
    let e = t.apply(Control::Line(s)).unwrap_err();
    assert!(matches!(&e, IoError::Unsupported(m) if m.contains("data_bits")));
    let mut s = settings();
    s.stop_bits = 3;
    let e = t.apply(Control::Line(s)).unwrap_err();
    assert!(matches!(&e, IoError::Unsupported(m) if m.contains("stop_bits")));
    assert!(d.state().log.is_empty());
}

#[test]
fn modem_lines_timeout_and_reset() {
    let d = Double::default();
    let mut t = d.transport();
    t.apply(Control::ModemLines {
        dtr: true,
        rts: false,
    })
    .unwrap();
    assert_eq!(d.state().log, ["dtr true", "rts false"]);
    t.apply(Control::Timeout(120)).unwrap();
    assert_eq!(d.state().timeout, Duration::from_millis(120));
    assert!(matches!(
        t.apply(Control::Reset),
        Err(IoError::Unsupported(_))
    ));
}

#[test]
fn a_setter_that_fails_is_an_error_and_a_missing_device_is_disconnected() {
    let d = Double::default();
    let mut t = d.transport();
    d.state().setter_error = Some(serialport::ErrorKind::NoDevice);
    assert!(matches!(
        t.apply(Control::Timeout(1)),
        Err(IoError::Disconnected)
    ));
    d.state().setter_error = Some(serialport::ErrorKind::InvalidInput);
    let e = t
        .apply(Control::ModemLines {
            dtr: false,
            rts: false,
        })
        .unwrap_err();
    assert!(matches!(e, IoError::Io { .. }));
    assert!(t.apply(Control::Line(settings())).is_err());
}

#[test]
fn opening_applies_the_flow_control_once_after_the_line_settings() {
    use rigpack_proto::FlowControl as Flow;
    for (flow, name) in [
        (Flow::None, "flow None"),
        (Flow::Software, "flow Software"),
        (Flow::Hardware, "flow Hardware"),
    ] {
        let d = Double::default();
        SerialTransport::configured(Box::new(d.clone()), &settings(), flow).unwrap();
        let log = d.state().log.clone();
        assert_eq!(log.len(), 5, "{log:?}");
        assert_eq!(log[3], "stop Two");
        assert_eq!(log[4], name);
    }
}

#[test]
fn a_flow_control_failure_is_an_io_error_naming_the_operation() {
    let d = Double::default();
    // the line settings succeed; the flow-control setter is the one that fails
    struct Failing(Double);
    impl Read for Failing {
        fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
            self.0.read(b)
        }
    }
    impl Write for Failing {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0.write(b)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    impl SerialPort for Failing {
        fn name(&self) -> Option<String> {
            None
        }
        fn baud_rate(&self) -> serialport::Result<u32> {
            Ok(0)
        }
        fn data_bits(&self) -> serialport::Result<DataBits> {
            Ok(DataBits::Eight)
        }
        fn flow_control(&self) -> serialport::Result<FlowControl> {
            Ok(FlowControl::None)
        }
        fn parity(&self) -> serialport::Result<Parity> {
            Ok(Parity::None)
        }
        fn stop_bits(&self) -> serialport::Result<StopBits> {
            Ok(StopBits::One)
        }
        fn timeout(&self) -> Duration {
            Duration::ZERO
        }
        fn set_baud_rate(&mut self, b: u32) -> serialport::Result<()> {
            self.0.set_baud_rate(b)
        }
        fn set_data_bits(&mut self, b: DataBits) -> serialport::Result<()> {
            self.0.set_data_bits(b)
        }
        fn set_flow_control(&mut self, _: FlowControl) -> serialport::Result<()> {
            Err(serialport::Error::new(
                serialport::ErrorKind::InvalidInput,
                "flow",
            ))
        }
        fn set_parity(&mut self, p: Parity) -> serialport::Result<()> {
            self.0.set_parity(p)
        }
        fn set_stop_bits(&mut self, s: StopBits) -> serialport::Result<()> {
            self.0.set_stop_bits(s)
        }
        fn set_timeout(&mut self, t: Duration) -> serialport::Result<()> {
            self.0.set_timeout(t)
        }
        fn write_request_to_send(&mut self, _: bool) -> serialport::Result<()> {
            Ok(())
        }
        fn write_data_terminal_ready(&mut self, _: bool) -> serialport::Result<()> {
            Ok(())
        }
        fn read_clear_to_send(&mut self) -> serialport::Result<bool> {
            Ok(false)
        }
        fn read_data_set_ready(&mut self) -> serialport::Result<bool> {
            Ok(false)
        }
        fn read_ring_indicator(&mut self) -> serialport::Result<bool> {
            Ok(false)
        }
        fn read_carrier_detect(&mut self) -> serialport::Result<bool> {
            Ok(false)
        }
        fn bytes_to_read(&self) -> serialport::Result<u32> {
            Ok(0)
        }
        fn bytes_to_write(&self) -> serialport::Result<u32> {
            Ok(0)
        }
        fn clear(&self, _: ClearBuffer) -> serialport::Result<()> {
            Ok(())
        }
        fn try_clone(&self) -> serialport::Result<Box<dyn SerialPort>> {
            Err(serialport::Error::new(
                serialport::ErrorKind::Unknown,
                "clone",
            ))
        }
        fn set_break(&self) -> serialport::Result<()> {
            Ok(())
        }
        fn clear_break(&self) -> serialport::Result<()> {
            Ok(())
        }
    }
    let e = SerialTransport::configured(
        Box::new(Failing(d)),
        &settings(),
        rigpack_proto::FlowControl::Hardware,
    )
    .err()
    .expect("the open fails");
    assert!(matches!(&e, IoError::Io { operation, .. } if operation == "set flow control"));
}

#[test]
fn a_purge_clears_the_input_buffer_and_writes_nothing() {
    let d = Double::default();
    let mut t = d.transport();
    t.apply(Control::Purge).unwrap();
    assert_eq!(d.state().log, ["clear Input"]);
    assert!(d.state().writes.is_empty());
    d.state().setter_error = Some(serialport::ErrorKind::NoDevice);
    assert!(matches!(
        t.apply(Control::Purge),
        Err(IoError::Disconnected)
    ));
}

#[test]
fn a_send_writes_exactly_the_frame_once() {
    let d = Double::default();
    let mut t = d.transport();
    t.send(ident()).unwrap();
    assert_eq!(d.state().writes, [vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]]);
}

#[test]
fn a_broken_pipe_or_not_connected_on_write_is_disconnected() {
    for k in [ErrorKind::BrokenPipe, ErrorKind::NotConnected] {
        let d = Double::default();
        d.state().write_error = Some(k);
        assert!(matches!(
            d.transport().send(ident()),
            Err(IoError::Disconnected)
        ));
    }
    let d = Double::default();
    d.state().write_error = Some(ErrorKind::PermissionDenied);
    let e = d.transport().send(ident()).unwrap_err();
    assert!(matches!(&e, IoError::Io { operation, .. } if operation == "write"));
}

#[test]
fn a_receive_gathers_partial_reads_until_the_line_is_quiet() {
    let d = Double::default();
    d.state().reads.extend([
        Ok(vec![1, 2]),
        Ok(vec![3]),
        Err(io::Error::new(ErrorKind::WouldBlock, "again")),
        Ok(vec![9]),
    ]);
    let mut t = d.transport();
    let deadline = t.now() + 1000;
    assert_eq!(t.recv(deadline).unwrap(), vec![1, 2, 3]);
    assert_eq!(t.recv(deadline).unwrap(), vec![9]);
    assert!(t.now() < deadline);
}

#[test]
fn a_receive_reads_until_the_deadline_when_the_line_never_goes_quiet() {
    let d = Double::default();
    d.state()
        .reads
        .extend((0..).take(50).map(|i| Ok(vec![i as u8])));
    let mut t = d.transport();
    t.apply(Control::Timeout(5)).unwrap();
    let got = t.recv(t.now() + 5).unwrap();
    assert!(!got.is_empty());
    // the wait was capped by the deadline, not the read timeout of 5 ms
    assert!(d.state().timeout <= Duration::from_millis(5));
}

#[test]
fn an_os_timeout_becomes_timeout() {
    let d = Double::default();
    let mut t = d.transport();
    let deadline = t.now() + 20;
    assert!(matches!(t.recv(deadline), Err(IoError::Timeout)));
    assert!(t.now() >= deadline);
    d.state().reads.push_back(Ok(vec![]));
    let deadline = t.now() + 10;
    assert!(matches!(t.recv(deadline), Err(IoError::Timeout)));
    // a deadline that has passed
    assert!(matches!(t.recv(0), Err(IoError::Timeout)));
}

#[test]
fn a_broken_pipe_or_not_connected_on_read_is_disconnected() {
    for k in [ErrorKind::BrokenPipe, ErrorKind::NotConnected] {
        let d = Double::default();
        d.state().reads.push_back(Err(io::Error::new(k, "gone")));
        let mut t = d.transport();
        assert!(matches!(t.recv(t.now() + 100), Err(IoError::Disconnected)));
    }
    let d = Double::default();
    d.state()
        .reads
        .push_back(Err(io::Error::new(ErrorKind::PermissionDenied, "no")));
    let mut t = d.transport();
    let e = t.recv(t.now() + 100).unwrap_err();
    assert!(matches!(&e, IoError::Io { operation, .. } if operation == "read"));
    // a setter failure while waiting
    let d = Double::default();
    d.state().setter_error = Some(serialport::ErrorKind::NoDevice);
    let mut t = d.transport();
    assert!(matches!(t.recv(t.now() + 100), Err(IoError::Disconnected)));
}

#[test]
fn the_default_read_timeout_is_applied() {
    let d = Double::default();
    let mut t = d.transport();
    let _ = t.recv(t.now() + 60);
    // the first wait is the read timeout (shorter than the deadline)
    assert!(d
        .state()
        .log
        .first()
        .is_some_and(|l| l == &format!("timeout {DEFAULT_READ_TIMEOUT_MS}")));
}

#[test]
fn opening_a_path_that_does_not_exist_is_an_io_error() {
    let path = if cfg!(windows) {
        "COM987"
    } else {
        "/nonexistent/rigpack-no-such-port"
    };
    match SerialTransport::open(path, &settings()) {
        Err(IoError::Io { operation, .. }) => assert!(operation.starts_with("open")),
        Err(other) => panic!("{other}"),
        Ok(_) => panic!("opened"),
    }
}

#[test]
fn the_serial_opener_reports_a_missing_path_as_an_io_error() {
    use crate::{Opener, SerialOpener};
    let missing = std::env::temp_dir().join(format!("rigpack-no-port-open-{}", std::process::id()));
    let mut opener = SerialOpener::new(&missing.to_string_lossy(), settings());
    match opener.open() {
        Err(IoError::Io { operation, .. }) => assert!(operation.starts_with("open ")),
        Err(e) => panic!("{e:?}"),
        Ok(_) => panic!("a missing path opened"),
    }
}

mod listing {
    use crate::serial::{describe_ports, list_ports, port_descriptions, port_names};
    use serde_json::json;

    fn usb(name: &str, m: Option<&str>, p: Option<&str>) -> serialport::SerialPortInfo {
        serialport::SerialPortInfo {
            port_name: name.to_string(),
            port_type: serialport::SerialPortType::UsbPort(serialport::UsbPortInfo {
                vid: 0x0abc,
                pid: 0xf00d,
                serial_number: Some("S1".into()),
                manufacturer: m.map(Into::into),
                product: p.map(Into::into),
            }),
        }
    }

    fn typed(name: &str, t: serialport::SerialPortType) -> serialport::SerialPortInfo {
        serialport::SerialPortInfo {
            port_name: name.to_string(),
            port_type: t,
        }
    }

    #[test]
    fn descriptions_map_every_port_type_sorted_by_name() {
        let found = vec![
            usb("/dev/e", Some("Toy"), Some("Cable")),
            usb("/dev/d", None, Some("Cable")),
            usb("/dev/c", Some("Toy"), None),
            usb("/dev/b", None, None),
            typed("/dev/a", serialport::SerialPortType::PciPort),
            typed("/dev/9", serialport::SerialPortType::BluetoothPort),
            info("/dev/8"),
        ];
        let got = port_descriptions(Ok(found)).unwrap();
        let want = vec![
            json!({"name": "/dev/8", "kind": "unknown"}),
            json!({"name": "/dev/9", "kind": "bluetooth"}),
            json!({"name": "/dev/a", "kind": "pci"}),
            json!({"name": "/dev/b", "kind": "usb", "usb_vendor": "0abc", "usb_product": "f00d"}),
            json!({"name": "/dev/c", "kind": "usb", "usb_vendor": "0abc", "usb_product": "f00d", "description": "Toy"}),
            json!({"name": "/dev/d", "kind": "usb", "usb_vendor": "0abc", "usb_product": "f00d", "description": "Cable"}),
            json!({"name": "/dev/e", "kind": "usb", "usb_vendor": "0abc", "usb_product": "f00d", "description": "Toy Cable"}),
        ];
        assert_eq!(got, want);
    }

    #[test]
    fn a_description_enumeration_error_is_the_listing_error() {
        let e = port_descriptions(Err(serialport::Error::new(
            serialport::ErrorKind::Unknown,
            "no list",
        )))
        .unwrap_err();
        assert!(e.to_string().contains("list ports"), "{e}");
        let _ = describe_ports();
    }

    fn info(name: &str) -> serialport::SerialPortInfo {
        serialport::SerialPortInfo {
            port_name: name.to_string(),
            port_type: serialport::SerialPortType::Unknown,
        }
    }

    #[test]
    fn the_names_are_listed_sorted_and_nothing_else() {
        let names = port_names(Ok(vec![info("/dev/b"), info("/dev/a")])).unwrap();
        assert_eq!(names, ["/dev/a", "/dev/b"]);
        assert_eq!(port_names(Ok(vec![])).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn an_enumeration_error_is_an_io_error() {
        let e = port_names(Err(serialport::Error::new(
            serialport::ErrorKind::Unknown,
            "no list",
        )))
        .unwrap_err();
        assert!(e.to_string().contains("list ports"), "{e}");
        let gone = port_names(Err(serialport::Error::new(
            serialport::ErrorKind::NoDevice,
            "gone",
        )))
        .unwrap_err();
        assert!(matches!(gone, crate::IoError::Disconnected));
    }

    #[test]
    fn the_system_listing_returns_names_or_an_error_without_opening_anything() {
        let _ = list_ports();
    }
}

mod dyn_wrappers {
    use crate::{
        Control, DynPacket, DynStream, Event, PacketTransport, StreamTransport, Transcript,
    };

    #[test]
    fn a_dyn_stream_forwards_every_operation() {
        let t = Transcript::new(
            crate::Kind::Stream,
            vec![Event::Recv {
                at: 5,
                bytes: vec![1, 2],
            }],
        );
        let mut s = DynStream(Box::new(t.stream_fake()));
        assert_eq!(s.recv(10).unwrap(), [1, 2]);
        assert_eq!(s.now(), 5);
        s.apply(Control::Timeout(20)).unwrap();
        assert!(s.vendor_requests(&Control::Timeout(1)).unwrap().is_empty());
    }

    #[test]
    fn a_dyn_packet_forwards_every_operation() {
        let t = Transcript::new(
            crate::Kind::Packet,
            vec![Event::Recv {
                at: 5,
                bytes: vec![3],
            }],
        );
        let mut p = DynPacket(Box::new(t.packet_fake()));
        assert_eq!(p.recv(10, 8).unwrap(), [3]);
        assert_eq!(p.now(), 5);
        p.apply(Control::Timeout(20)).unwrap();
        p.reset().unwrap();
        assert!(p.vendor_requests(&Control::Reset).unwrap().is_empty());
    }
}
