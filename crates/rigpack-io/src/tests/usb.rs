//! Unit tests of the USB packet transport and its opener, over the fake backend. Every id, endpoint and size is
//! made up.

use std::cell::RefCell;
use std::rc::Rc;

use rigpack_proto::{Millis, Reenumeration, UsbMatch, UsbSettings};

use super::{block0, ident};
use crate::usb::fake::{FakeUsb, InStep};
use crate::usb::{PlainUsb, UsbAdapter, UsbOperation};
use crate::{Clock, Control, IoError, PacketOpener, PacketTransport};

const VID: u16 = 0x1234;
const PID: u16 = 0x5678;

fn settings() -> UsbSettings {
    UsbSettings {
        device: UsbMatch {
            vendor_id: VID,
            product_id: PID,
        },
        interface: 1,
        endpoint_out: 0x02,
        endpoint_in: 0x81,
        in_buffer_size: 8,
        observed_endpoint_in: None,
        in_header_bytes: 0,
        send_timeout_ms: 500,
        recv_timeout_ms: 300,
        zero_length_packets: false,
        reset_on_start: false,
        reenumeration: None,
        layouts: Vec::new(),
    }
}

#[derive(Clone, Default)]
pub(super) struct VirtualClock(Rc<RefCell<Vec<Millis>>>);

impl Clock for VirtualClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.borrow_mut().push(ms);
    }
}

fn open_with(
    fake: &FakeUsb,
    s: UsbSettings,
) -> (Box<dyn PacketTransport>, Rc<RefCell<Vec<Millis>>>) {
    let clock = VirtualClock::default();
    let sleeps = Rc::clone(&clock.0);
    let t = fake.opener(s, Box::new(clock)).open().unwrap();
    (t, sleeps)
}

fn open(fake: &FakeUsb, s: UsbSettings) -> Box<dyn PacketTransport> {
    open_with(fake, s).0
}

fn bus(max_packet: usize) -> FakeUsb {
    let fake = FakeUsb::new();
    fake.plug(VID, PID, max_packet);
    fake
}

#[test]
fn a_gated_frame_is_one_out_transfer_on_the_declared_endpoint() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    t.send(ident()).unwrap();
    assert_eq!(
        fake.outs(),
        vec![(0x02, vec![0x54, 0x43, 0x3f, 0x0d, 0x0a])]
    );
    assert_eq!(fake.claimed(), vec![(1, 1)]);
}

#[test]
fn a_longer_packet_is_cut_and_an_empty_one_is_a_packet() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    fake.push_in(InStep::Packet(vec![1, 2, 3, 4, 5]));
    assert_eq!(t.recv(100, 3).unwrap(), vec![1, 2, 3]);
    fake.push_in(InStep::Packet(vec![]));
    assert_eq!(t.recv(100, 3).unwrap(), Vec::<u8>::new());
    // the buffer of the transfer is the declared size
    fake.push_in(InStep::Packet((0..20).collect()));
    assert_eq!(t.recv(100, 100).unwrap().len(), 8);
}

#[test]
fn a_silent_device_times_out_after_the_timeout() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    let before = t.now();
    assert!(matches!(t.recv(40, 8), Err(IoError::Timeout)));
    assert_eq!(t.now() - before, 40);
    // a timeout of 0 means the declared default; Control::Timeout changes it
    assert!(matches!(t.recv(0, 8), Err(IoError::Timeout)));
    assert_eq!(t.now() - before, 340);
    t.apply(Control::Timeout(7)).unwrap();
    assert!(matches!(t.recv(0, 8), Err(IoError::Timeout)));
    assert_eq!(t.now() - before, 347);
}

#[test]
fn a_disconnect_during_send_sends_nothing_more() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    fake.unplug_all();
    assert!(matches!(t.send(ident()), Err(IoError::Disconnected)));
    assert!(matches!(t.send(ident()), Err(IoError::Disconnected)));
    assert!(matches!(t.recv(10, 8), Err(IoError::Disconnected)));
    assert!(matches!(t.reset(), Err(IoError::Disconnected)));
    assert!(matches!(
        t.apply(Control::Reset),
        Err(IoError::Disconnected)
    ));
    assert!(fake.outs().is_empty());
}

#[test]
fn a_disconnect_during_recv_sends_nothing_more() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    t.send(ident()).unwrap();
    fake.push_in(InStep::Disconnect);
    assert!(matches!(t.recv(10, 8), Err(IoError::Disconnected)));
    assert!(matches!(t.send(block0()), Err(IoError::Disconnected)));
    assert_eq!(fake.outs().len(), 1);
}

#[test]
fn a_zero_length_packet_follows_only_a_multiple_of_the_packet_size_and_only_when_asked() {
    // flag false: never, not even for a multiple
    let fake = bus(5);
    let mut t = open(&fake, settings());
    t.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 1);

    // flag true: exactly one after a multiple, none after other frames
    let fake = bus(5);
    let mut t = open(
        &fake,
        UsbSettings {
            zero_length_packets: true,
            ..settings()
        },
    );
    t.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 2);
    assert_eq!(fake.outs()[1], (0x02, vec![]));
    t.send(block0()).unwrap();
    assert_eq!(fake.outs().len(), 3);
    t.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 5);
}

#[test]
fn reset_on_start_resets_once_before_the_first_send() {
    let fake = bus(64);
    let mut t = open(
        &fake,
        UsbSettings {
            reset_on_start: true,
            ..settings()
        },
    );
    assert_eq!(fake.resets(), 0);
    t.send(ident()).unwrap();
    t.send(block0()).unwrap();
    assert_eq!(fake.resets(), 1);

    let fake = bus(64);
    let mut t = open(&fake, settings());
    t.send(ident()).unwrap();
    assert_eq!(fake.resets(), 0);
    t.apply(Control::Reset).unwrap();
    assert_eq!(fake.resets(), 1);
    t.reset().unwrap();
    assert_eq!(fake.resets(), 2);
}

#[test]
fn a_serial_control_is_refused_naming_it_and_nothing_reaches_the_backend() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    let line = crate::tests::settings();
    match t.apply(Control::Line(line)) {
        Err(IoError::Unsupported(m)) => assert!(m.contains("line"), "{m}"),
        other => panic!("{other:?}"),
    }
    match t.apply(Control::ModemLines {
        dtr: true,
        rts: false,
    }) {
        Err(IoError::Unsupported(m)) => assert!(m.contains("modem"), "{m}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(fake.resets(), 0);
    assert!(fake.outs().is_empty());
}

struct Configuring;

impl UsbAdapter for Configuring {
    fn setup(&self, s: &UsbSettings) -> Vec<UsbOperation> {
        vec![
            UsbOperation::SetConfiguration(1),
            UsbOperation::ClaimInterface(s.interface),
            UsbOperation::Reset,
        ]
    }
    fn operation(&self, control: &Control) -> crate::Result<UsbOperation> {
        PlainUsb.operation(control)
    }
}

#[test]
fn an_adapter_of_the_product_configures_and_claims() {
    let fake = bus(64);
    let mut o = fake
        .opener(settings(), Box::new(VirtualClock::default()))
        .with_adapter(Configuring);
    let mut t = o.open().unwrap();
    assert_eq!(fake.configured(), vec![(1, 1)]);
    assert_eq!(fake.claimed(), vec![(1, 1)]);
    assert_eq!(fake.resets(), 1);
    t.apply(Control::Reset).unwrap();
    assert_eq!(fake.resets(), 2);
    // the kit's adapter claims the declared interface and nothing else
    assert_eq!(
        PlainUsb.setup(&settings()),
        vec![UsbOperation::ClaimInterface(1)]
    );
}

#[test]
fn the_opener_opens_the_matching_device_among_others() {
    let fake = FakeUsb::new();
    fake.plug(0x1111, PID, 64);
    fake.plug(VID, 0x2222, 64);
    let wanted = fake.plug(VID, PID, 64);
    open(&fake, settings());
    assert_eq!(fake.opened(), vec![wanted]);
    assert_eq!(fake.claimed(), vec![(wanted, 1)]);
}

#[test]
fn two_matching_devices_are_refused_and_nothing_is_opened() {
    let fake = FakeUsb::new();
    fake.plug(VID, PID, 64);
    fake.plug(VID, PID, 64);
    let r = fake
        .opener(settings(), Box::new(VirtualClock::default()))
        .open();
    match r {
        Err(e @ IoError::AmbiguousDevice { count: 2, .. }) => {
            assert!(e.to_string().contains("1234:5678"));
        }
        other => panic!("{:?}", other.err()),
    }
    assert!(fake.opened().is_empty() && fake.claimed().is_empty());
}

#[test]
fn no_matching_device_is_not_found_naming_the_ids() {
    let fake = FakeUsb::new();
    fake.plug(0x1111, 0x2222, 64);
    let e = fake
        .opener(settings(), Box::new(VirtualClock::default()))
        .open()
        .err()
        .unwrap();
    assert!(matches!(e, IoError::DeviceNotFound { attempts: 1, .. }));
    assert!(e.to_string().contains("1234:5678"), "{e}");
    assert!(fake.opened().is_empty());
}

fn with_reenumeration(attempts: u32) -> UsbSettings {
    UsbSettings {
        reenumeration: Some(Reenumeration {
            attempts,
            interval_ms: 250,
        }),
        ..settings()
    }
}

#[test]
fn a_re_enumerated_device_is_found_again_under_its_new_address() {
    let fake = bus(64);
    let clock = VirtualClock::default();
    let sleeps = Rc::clone(&clock.0);
    let mut o = fake.opener(with_reenumeration(4), Box::new(clock));
    let mut t = o.open().unwrap();
    // the first open searched once, without waiting
    assert!(sleeps.borrow().is_empty());
    fake.push_in(InStep::Disconnect);
    assert!(matches!(t.recv(10, 8), Err(IoError::Disconnected)));
    // it comes back under a new address on the third search after the unplug (searches 2 and 3 find nothing)
    fake.plug_at_search(4, VID, PID, 64);
    let mut t2 = o.open().unwrap();
    assert_eq!(*sleeps.borrow(), vec![250, 250, 250]);
    assert_eq!(fake.opened(), vec![1, 2]);
    t2.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 1);
}

#[test]
fn a_device_that_never_returns_fails_after_the_declared_attempts() {
    let fake = bus(64);
    let clock = VirtualClock::default();
    let sleeps = Rc::clone(&clock.0);
    let mut o = fake.opener(with_reenumeration(2), Box::new(clock));
    drop(o.open().unwrap());
    fake.unplug_all();
    let searches = fake.searches();
    let e = o.open().err().unwrap();
    assert!(matches!(e, IoError::DeviceNotFound { attempts: 2, .. }));
    assert!(e.to_string().contains("2 search"), "{e}");
    assert_eq!(fake.searches() - searches, 2);
    assert_eq!(*sleeps.borrow(), vec![250, 250]);
}

#[test]
fn without_a_reenumeration_object_every_open_is_one_search() {
    let fake = bus(64);
    let (_, sleeps) = open_with(&fake, settings());
    let clock = VirtualClock::default();
    let slept = Rc::clone(&clock.0);
    let mut o = fake.opener(settings(), Box::new(clock));
    o.open().unwrap();
    fake.unplug_all();
    let before = fake.searches();
    assert!(o.open().is_err());
    assert_eq!(fake.searches() - before, 1);
    assert!(sleeps.borrow().is_empty() && slept.borrow().is_empty());
}

#[test]
fn a_responder_answers_each_out_transfer_after_the_queued_steps() {
    let fake = bus(64);
    fake.push_in(InStep::Packet(vec![9]));
    let seen = Rc::new(RefCell::new(Vec::new()));
    let log = Rc::clone(&seen);
    fake.respond_with(move |out: &[u8]| {
        log.borrow_mut().push(out.to_vec());
        match out.len() {
            5 => Some(InStep::Packet(vec![0xAA; 12])),
            _ => None,
        }
    });
    let mut t = open(&fake, settings());
    t.send(ident()).unwrap();
    t.send(block0()).unwrap();
    // the queued step first, then the answer of the first OUT (cut to the buffer); the second OUT has none
    assert_eq!(t.recv(100, 64).unwrap(), vec![9]);
    assert_eq!(t.recv(100, 64).unwrap(), vec![0xAA; 8]);
    assert!(matches!(t.recv(100, 64), Err(IoError::Timeout)));
    assert_eq!(seen.borrow().len(), 2);
    // a responder can unplug the device: the IN transfer after that OUT reports the disconnect
    fake.respond_with(|_: &[u8]| Some(InStep::Disconnect));
    t.send(ident()).unwrap();
    assert!(matches!(t.recv(100, 64), Err(IoError::Disconnected)));
}

/// The driver over a UsbOpener of the fake backend, with the toypacket fake radio answering every OUT transfer.
mod through_the_driver {
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::rc::Rc;

    use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
    use rigpack_pack_toypacket::{image, tp_codec, TpGate};
    use rigpack_proto::{DriverPack, GatePack, Millis, Protocol, Reenumeration, UsbSettings};
    use serde_json::json;

    use super::VirtualClock;
    use crate::usb::fake::{FakeUsb, InStep};
    use crate::{Clock, Driver, DriverOptions, Report};

    const DELAY: Millis = 333;

    fn build(channel: &str) -> Vec<u8> {
        let doc = json!({
            "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": "1.01"},
            "directory": [
                {"table": "channels", "flags": 0, "record_size": 16},
                {"table": "zones", "flags": 0, "record_size": 20},
                {"table": "settings", "flags": 0, "record_size": 12}],
            "channels": [{"freq_khz": 446006, "name": channel, "mode": "NFM", "power": 2, "dwell_ms": 300}],
            "zones": [{"name": "Local", "members": 1, "first_channel": 0, "locked": false, "depth": 2}],
            "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
        });
        let mut b = image::encode(&tp_codec(), &doc).unwrap();
        b.resize(172, 0);
        b
    }

    /// The pack's usb settings, with a re-enumeration of three searches.
    fn settings() -> UsbSettings {
        let v: serde_json::Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
        let mut s = Protocol::from_value(&v).unwrap().usb().unwrap().clone();
        s.reenumeration = Some(Reenumeration {
            attempts: 3,
            interval_ms: 10,
        });
        s
    }

    /// The driver's clock: the reconnect pause is when the device re-enumerates under a new address.
    struct Replug {
        fake: FakeUsb,
        settings: UsbSettings,
        now: Rc<Cell<Millis>>,
    }

    impl Clock for Replug {
        fn sleep(&mut self, ms: Millis) {
            self.now.set(self.now.get() + ms);
            if ms == DELAY {
                let m = self.settings.device;
                self.fake.unplug_all();
                self.fake
                    .plug_at_search(self.fake.searches() + 2, m.vendor_id, m.product_id, 64);
            }
        }
    }

    #[test]
    fn a_device_that_re_enumerates_after_the_write_is_found_again_for_the_read_back() {
        let (held, edited) = (build("Dor1"), build("Dor2"));
        assert!(TpGate::identity(&held).is_some(), "a valid image");
        let fake = FakeUsb::new();
        let m = settings().device;
        let first = fake.plug(m.vendor_id, m.product_id, 64);
        let radio = Rc::new(RefCell::new(FakeRadio::new(held, Who::Normal)));
        let r = Rc::clone(&radio);
        fake.respond_with(move |out: &[u8]| match r.borrow_mut().handle(out) {
            Reply::Packet(p) => Some(InStep::Packet(p)),
            Reply::Silence => None,
            Reply::Gone => Some(InStep::Disconnect),
        });
        let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
        let dir = std::env::temp_dir().join(format!("rigpack-usb-driver-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let options = DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            reconnect_attempts: 2,
            reconnect_delay_ms: DELAY,
            ..DriverOptions::default()
        };
        let mut clock = Replug {
            fake: fake.clone(),
            settings: settings(),
            now: Rc::default(),
        };
        let report =
            Driver::<TpGate>::new(options).write_packets(edited.clone(), &mut opener, &mut clock);
        fs::remove_dir_all(&dir).unwrap();
        let Ok(Report::Written(w)) = report else {
            panic!("{report:?}")
        };
        assert_eq!(w.reconnect_attempts, 1);
        let opened = fake.opened();
        assert_eq!(opened.len(), 3);
        assert_eq!(opened[..2], [first, first]);
        assert_ne!(opened[2], first, "the read-back runs on the new address");
        assert_eq!(radio.borrow().image(), edited.as_slice());
        assert_eq!(radio.borrow().packets(), fake.outs().len());
    }
}

/// Vendor control transfers (ADR 0015): only gated requests reach the device, with exactly the gated fields; an IN
/// transfer returns at most the gated length; the toy bridge carries toyclone's stream protocol through the one
/// session loop, and a request the table does not list never reaches the device.
mod vendor {
    use std::cell::RefCell;
    use std::rc::Rc;

    use rigpack_pack_toyclone::fake_radio::FakeRadio;
    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_proto::{
        DriverPack, Gate, GatePack, GatePath, GatedVendorRequest, Millis, Outcome, Protocol,
        Refusal, Session, UsbSettings, VendorRequest,
    };

    use super::{bus, open, settings, VirtualClock, PID, VID};
    use crate::tests::bench::held;
    use crate::tests::doubles::{
        tc_bridge_line, tc_bridge_modem, TC_BRIDGE_HEADER, TC_BRIDGE_UNLISTED,
    };
    use crate::usb::fake::{FakeUsb, InStep};
    use crate::usb::{PlainUsb, UsbAdapter, UsbOperation};
    use crate::{
        run_session, Clock, Control, DriverError, IoError, PacketOpener, PacketStream, SessionPath,
        StreamLink,
    };

    fn gated(r: &VendorRequest, path: GatePath, opt_ins: &[&str]) -> GatedVendorRequest {
        let session = Session {
            opt_ins,
            ..Session::default()
        };
        Gate::<TcGate>::new(path, &session)
            .unwrap()
            .check_vendor(r)
            .unwrap()
    }

    #[test]
    fn an_admitted_request_reaches_the_device_with_exactly_the_gated_fields() {
        let fake = bus(64);
        let mut t = open(&fake, settings());
        let modem = tc_bridge_modem(true, true);
        assert!(t
            .vendor(gated(&modem, GatePath::Read, &[]))
            .unwrap()
            .is_empty());
        // an IN request returns at most its gated length, whatever the device answers
        fake.push_control_answer(vec![7, 8, 9]);
        let status = VendorRequest::read(52, 0, 1, 2);
        let answer = t
            .vendor(gated(&status, GatePath::Read, &["tc_bridge_diag"]))
            .unwrap();
        assert_eq!(answer, [7, 8]);
        // an IN request the device does not answer returns nothing
        assert!(t
            .vendor(gated(&status, GatePath::Read, &["tc_bridge_diag"]))
            .unwrap()
            .is_empty());
        assert_eq!(fake.controls(), [modem, status.clone(), status]);
        assert_eq!(
            fake.control_entries(),
            ["tc_bridge_modem", "tc_bridge_status", "tc_bridge_status"]
        );
        assert!(fake.outs().is_empty(), "no bulk transfer");
    }

    #[test]
    fn a_vendor_operation_carries_a_gated_request() {
        let r = tc_bridge_modem(false, true);
        let op = UsbOperation::Vendor(gated(&r, GatePath::Write, &[]));
        assert!(matches!(&op, UsbOperation::Vendor(g) if g.entry() == "tc_bridge_modem"));
        assert_ne!(op, UsbOperation::Reset);
    }

    #[test]
    fn the_kit_adapter_maps_no_control_to_vendor_requests() {
        let modem = Control::ModemLines {
            dtr: true,
            rts: false,
        };
        assert!(PlainUsb.vendor_requests(&modem).unwrap().is_empty());
        let t = open(&bus(64), settings());
        assert!(t.vendor_requests(&modem).unwrap().is_empty());
    }

    #[test]
    fn a_vendor_request_on_a_gone_device_is_a_disconnect_and_the_transport_stays_dead() {
        let fake = bus(64);
        let mut t = open(&fake, settings());
        fake.unplug_all();
        let r = tc_bridge_modem(true, false);
        assert!(matches!(
            t.vendor(gated(&r, GatePath::Read, &[])),
            Err(IoError::Disconnected)
        ));
        assert!(matches!(
            t.vendor(gated(&r, GatePath::Read, &[])),
            Err(IoError::Disconnected)
        ));
        assert!(fake.controls().is_empty());
    }

    /// The toy bridge (test-only bridge code): line settings and modem lines become toyclone's made-up vendor
    /// requests; `unlisted` adds a request the table does not list after the line requests.
    struct ToyBridge {
        unlisted: bool,
    }

    impl UsbAdapter for ToyBridge {
        fn setup(&self, settings: &UsbSettings) -> Vec<UsbOperation> {
            vec![UsbOperation::ClaimInterface(settings.interface)]
        }
        fn operation(&self, control: &Control) -> crate::Result<UsbOperation> {
            PlainUsb.operation(control)
        }
        fn vendor_requests(&self, control: &Control) -> crate::Result<Vec<VendorRequest>> {
            let mut out = match control {
                Control::Line(line) => tc_bridge_line(line),
                Control::ModemLines { dtr, rts } => vec![tc_bridge_modem(*dtr, *rts)],
                _ => Vec::new(),
            };
            if self.unlisted {
                out.push(VendorRequest::out(TC_BRIDGE_UNLISTED, 1, 0, Vec::new()));
            }
            Ok(out)
        }
    }

    /// toyclone's own usb settings (made up).
    fn toyclone_usb() -> UsbSettings {
        let v: serde_json::Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
        Protocol::from_value(&v).unwrap().usb().unwrap().clone()
    }

    /// A fake bus with the toy bridge in front of toyclone's fake radio: each answer comes back in packets of at
    /// most the IN buffer, each with the bridge header.
    fn bridged_radio() -> (FakeUsb, Rc<RefCell<FakeRadio>>) {
        let s = toyclone_usb();
        let fake = FakeUsb::new();
        fake.plug(s.device.vendor_id, s.device.product_id, 64);
        let radio = Rc::new(RefCell::new(FakeRadio::new(held())));
        let r = Rc::clone(&radio);
        let room = s.in_buffer_size - s.in_header_bytes;
        fake.respond_with_steps(move |out| {
            let answer = r.borrow_mut().answer(out).unwrap_or_default();
            answer
                .chunks(room)
                .map(|c| InStep::Packet([&TC_BRIDGE_HEADER[..], c].concat()))
                .collect()
        });
        (fake, radio)
    }

    struct NoSleep;

    impl Clock for NoSleep {
        fn sleep(&mut self, _ms: Millis) {}
    }

    fn read_over_bridge(fake: &FakeUsb, unlisted: bool) -> Result<crate::SessionEnd, DriverError> {
        let s = toyclone_usb();
        let mut t = fake
            .opener(s.clone(), Box::new(VirtualClock::default()))
            .with_adapter(ToyBridge { unlisted })
            .open()
            .unwrap();
        let mut stream = PacketStream::new(&mut *t, &s);
        let id = TcGate::identity(&held()).unwrap();
        let mut m = TcGate::read_machine(&id).unwrap();
        let mut link = StreamLink::new(&mut stream);
        run_session::<TcGate>(
            "read",
            SessionPath::Read,
            &id,
            &mut *m,
            &mut link,
            &mut NoSleep,
        )
    }

    #[test]
    fn toyclone_reads_over_the_bridge_with_gated_line_settings() {
        let (fake, _radio) = bridged_radio();
        let end = read_over_bridge(&fake, false).unwrap();
        assert_eq!(end.outcome, Ok(Outcome::Image(held())));
        let line = rigpack_pack_toyclone::proto::protocol()
            .transport
            .clone()
            .unwrap();
        assert_eq!(fake.controls(), tc_bridge_line(&line));
        assert_eq!(fake.control_entries(), ["tc_bridge_rate", "tc_bridge_line"]);
        assert_eq!(fake.outs().len(), end.frames);
    }

    #[test]
    fn an_unlisted_bridge_request_is_refused_before_it_reaches_the_device() {
        let (fake, _radio) = bridged_radio();
        let e = read_over_bridge(&fake, true).unwrap_err();
        assert!(
            matches!(
                &e,
                DriverError::GateRefused {
                    path: GatePath::Read,
                    refusal: Refusal::NotAdmitted { .. }
                }
            ),
            "{e}"
        );
        assert!(fake.controls().is_empty(), "nothing of the control");
        assert!(fake.outs().is_empty(), "no frame of the session");
        let _ = (VID, PID);
    }
}

// ------------------------------------------------------------------------------------ held interface (P35)

#[test]
fn a_held_interface_refuses_the_open_before_any_transfer() {
    let fake = bus(64);
    fake.hold_interface(1);
    let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
    let e = opener.open().err().unwrap();
    assert!(
        matches!(e, IoError::InterfaceHeld { interface: 1 }),
        "{e:?}"
    );
    let text = e.to_string();
    assert!(
        text.contains("interface-held") && text.contains("interface 1"),
        "{text}"
    );
    assert!(text.contains("never detaches"), "{text}");
    assert!(fake.outs().is_empty() && fake.in_transfers().is_empty());
    assert_eq!(fake.resets(), 0);
    assert!(fake.controls().is_empty());
    assert!(fake.claimed().is_empty());
    assert!(fake.is_held(1), "nothing was detached");
}

#[test]
fn a_refusal_leaves_nothing_behind_for_a_later_open() {
    let fake = bus(64);
    fake.hold_interface(1);
    let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
    assert!(opener.open().is_err());
    fake.release_interface(1);
    assert!(!fake.is_held(1));
    let mut t = opener.open().unwrap();
    assert_eq!(fake.claimed(), vec![(1, 1)]);
    t.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 1);
}

#[test]
fn a_claim_failure_that_is_not_held_keeps_its_own_error() {
    let fake = bus(64);
    let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
    fake.unplug_all();
    let e = opener.open().err().unwrap();
    assert!(!matches!(e, IoError::InterfaceHeld { .. }), "{e:?}");
    // a disconnect between the search and the claim
    let fake = bus(64);
    let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
    fake.hold_interface(2); // another interface: not ours
    assert!(opener.open().is_ok());
}

// ------------------------------------------------------------------------------------------- platform limits

/// No claim, configuration, reset, control transfer or bulk transfer reached the device.
fn untouched(fake: &FakeUsb) {
    assert!(fake.claimed().is_empty() && fake.configured().is_empty());
    assert!(fake.outs().is_empty() && fake.in_transfers().is_empty());
    assert!(fake.controls().is_empty());
    assert_eq!(fake.resets(), 0);
}

#[test]
fn a_denied_access_at_open_or_claim_has_its_own_error() {
    for (operation, at_open) in [("open", true), ("claim interface", false)] {
        let fake = bus(64);
        if at_open {
            fake.deny_open(true);
        } else {
            fake.deny_claim(true);
        }
        let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
        let e = opener.open().err().unwrap();
        assert!(
            matches!(&e, IoError::UsbPermissionDenied { operation: o } if o == operation),
            "{e:?}"
        );
        let text = e.to_string();
        assert!(
            text.starts_with(&format!("usb-permission-denied: {operation}:")),
            "{text}"
        );
        assert!(text.contains("device permission rule"), "{text}");
        untouched(&fake);
        fake.deny_open(false);
        fake.deny_claim(false);
        assert!(opener.open().is_ok());
    }
}

#[test]
fn an_interface_without_a_usable_driver_has_its_own_error() {
    let fake = bus(64);
    fake.set_driver_missing(1, true);
    let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
    let e = opener.open().err().unwrap();
    assert!(
        matches!(e, IoError::UsbDriverMissing { interface: 1 }),
        "{e:?}"
    );
    let text = e.to_string();
    assert!(
        text.starts_with("usb-driver-missing:") && text.contains("interface 1"),
        "{text}"
    );
    assert!(text.contains("WinUSB"), "{text}");
    untouched(&fake);
    fake.set_driver_missing(1, false);
    let mut t = opener.open().unwrap();
    t.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 1);
}

// ------------------------------------------------------------------------------- observed endpoint (P36)

fn observing() -> UsbSettings {
    UsbSettings {
        observed_endpoint_in: Some(0x83),
        ..settings()
    }
}

#[test]
fn packets_on_the_observed_endpoint_go_to_the_log_in_arrival_order() {
    let fake = bus(64);
    let mut opener = fake.opener(observing(), Box::new(VirtualClock::default()));
    let mut t = opener.open().unwrap();
    fake.push_in_on(0x83, InStep::Packet(vec![1, 2]));
    fake.push_in_on(0x83, InStep::Packet(vec![]));
    fake.push_in_on(0x83, InStep::Packet(vec![3]));
    t.send(ident()).unwrap();
    let log = opener.observations();
    assert_eq!(
        log.iter()
            .map(|o| (o.endpoint, o.bytes.clone()))
            .collect::<Vec<_>>(),
        vec![(0x83, vec![1, 2]), (0x83, vec![3])]
    );
    // a second opened transport shares the log
    let mut t2 = opener.open().unwrap();
    fake.push_in_on(0x83, InStep::Packet(vec![9]));
    fake.push_in(InStep::Packet(vec![7]));
    assert_eq!(t2.recv(0, 8).unwrap(), vec![7]);
    assert_eq!(opener.observations().len(), 3);
    assert_eq!(opener.observations()[2].bytes, vec![9]);
}

#[test]
fn the_observed_endpoint_never_reaches_a_receive_and_never_moves_the_clock() {
    let fake = bus(64);
    let mut t = open(&fake, observing());
    let before = t.now();
    t.send(ident()).unwrap();
    assert_eq!(t.now(), before, "nothing queued: no time passes");
    fake.push_in_on(0x83, InStep::Packet(vec![0xAA]));
    fake.push_in(InStep::Packet(vec![0x01]));
    assert_eq!(t.recv(0, 8).unwrap(), vec![0x01]);
    assert!(matches!(t.recv(50, 8), Err(IoError::Timeout)));
}

#[test]
fn an_error_on_the_observed_endpoint_never_fails_the_session() {
    let fake = bus(64);
    let mut opener = fake.opener(observing(), Box::new(VirtualClock::default()));
    let mut t = opener.open().unwrap();
    fake.fail_endpoint(0x83);
    t.send(ident()).unwrap();
    fake.push_in(InStep::Packet(vec![5]));
    assert_eq!(t.recv(0, 8).unwrap(), vec![5]);
    // observation stopped: the endpoint is read once more at most
    let polls = fake.in_transfers().iter().filter(|e| **e == 0x83).count();
    t.send(ident()).unwrap();
    assert_eq!(
        fake.in_transfers().iter().filter(|e| **e == 0x83).count(),
        polls
    );
    assert!(opener.observations().is_empty());
}

#[test]
fn without_an_observed_endpoint_only_the_declared_endpoints_are_touched() {
    let fake = bus(64);
    let mut t = open(&fake, settings());
    fake.push_in_on(0x83, InStep::Packet(vec![1]));
    t.send(ident()).unwrap();
    fake.push_in(InStep::Packet(vec![2]));
    t.recv(0, 8).unwrap();
    assert!(fake.in_transfers().iter().all(|e| *e == 0x81));
    assert!(fake.outs().iter().all(|(e, _)| *e == 0x02));
}

// Device controls that the native Windows backend does not support (docs/USB.md).

fn windows_bus() -> FakeUsb {
    let fake = bus(64);
    fake.act_as_native_windows();
    fake
}

/// No search, no open and no device call at all.
fn assert_untouched(fake: &FakeUsb) {
    assert_eq!(fake.searches(), 0);
    assert!(fake.opened().is_empty());
    assert!(fake.claimed().is_empty() && fake.configured().is_empty());
    assert_eq!(fake.resets(), 0);
    assert!(fake.outs().is_empty() && fake.in_transfers().is_empty());
    assert!(fake.controls().is_empty());
}

fn assert_refused(e: IoError, control: &str) {
    assert!(
        matches!(
            e,
            IoError::UsbControlUnsupported { control: c, platform: "Windows" } if c == control
        ),
        "{e:?}"
    );
    let text = e.to_string();
    assert!(text.starts_with("usb-control-unsupported:"), "{text}");
    assert!(
        text.contains(control) && text.contains("Windows") && text.contains("docs/USB.md"),
        "{text}"
    );
}

#[test]
fn windows_refuses_reset_on_start_before_any_search_on_every_open() {
    let fake = windows_bus();
    let s = UsbSettings {
        reset_on_start: true,
        ..settings()
    };
    let mut opener = fake.opener(s, Box::new(VirtualClock::default()));
    for _ in 0..2 {
        assert_refused(opener.open().err().unwrap(), "reset");
        assert_untouched(&fake);
    }
}

/// An adapter whose setup holds one operation, and whose reset control selects a configuration.
struct Needs(fn() -> UsbOperation);

impl UsbAdapter for Needs {
    fn setup(&self, s: &UsbSettings) -> Vec<UsbOperation> {
        vec![UsbOperation::ClaimInterface(s.interface), (self.0)()]
    }
    fn operation(&self, _: &Control) -> crate::Result<UsbOperation> {
        Ok(UsbOperation::SetConfiguration(1))
    }
}

/// A setup operation and the control name its refusal gives.
type Case = (fn() -> UsbOperation, &'static str);

#[test]
fn windows_refuses_a_setup_that_needs_a_missing_control_before_any_search() {
    let cases: [Case; 2] = [
        (|| UsbOperation::SetConfiguration(1), "set configuration"),
        (|| UsbOperation::Reset, "reset"),
    ];
    for (op, control) in cases {
        let fake = windows_bus();
        let mut opener = fake
            .opener(settings(), Box::new(VirtualClock::default()))
            .with_adapter(Needs(op));
        assert_refused(opener.open().err().unwrap(), control);
        assert_untouched(&fake);
    }
}

#[test]
fn windows_refuses_a_later_reset_without_a_device_call_and_stays_usable() {
    let fake = windows_bus();
    let mut t = open(&fake, settings());
    assert_eq!(fake.claimed(), vec![(1, 1)]);
    assert_refused(t.apply(Control::Reset).unwrap_err(), "reset");
    assert_refused(t.reset().unwrap_err(), "reset");
    assert_eq!(fake.resets(), 0);
    t.send(ident()).unwrap();
    fake.push_in(InStep::Packet(vec![1]));
    assert_eq!(t.recv(10, 8).unwrap(), vec![1]);
    assert_eq!(fake.outs().len(), 1);
}

#[test]
fn windows_refuses_a_later_set_configuration_without_a_device_call() {
    /// The kit's setup, with a control that selects a configuration.
    struct Later;
    impl UsbAdapter for Later {
        fn setup(&self, s: &UsbSettings) -> Vec<UsbOperation> {
            PlainUsb.setup(s)
        }
        fn operation(&self, _: &Control) -> crate::Result<UsbOperation> {
            Ok(UsbOperation::SetConfiguration(1))
        }
    }
    let fake = windows_bus();
    let mut t = fake
        .opener(settings(), Box::new(VirtualClock::default()))
        .with_adapter(Later)
        .open()
        .unwrap();
    assert_refused(
        t.apply(Control::Timeout(1)).unwrap_err(),
        "set configuration",
    );
    assert!(fake.configured().is_empty());
    t.send(ident()).unwrap();
    assert_eq!(fake.outs().len(), 1);
}

#[test]
fn a_session_ending_with_an_unsupported_control_has_the_code_io() {
    let e = crate::DriverError::Io(IoError::UsbControlUnsupported {
        control: "reset",
        platform: "Windows",
    });
    assert_eq!(e.code(), "io");
    assert!(
        e.to_string().starts_with("io: usb-control-unsupported:"),
        "{e}"
    );
}

#[test]
fn a_capture_over_an_observed_endpoint_holds_observe_lines_that_a_replay_skips() {
    use crate::{parse_capture, Capture, Kind};
    let fake = bus(64);
    let t = crate::DynPacket(open(&fake, observing()));
    let mut c = Capture::capture(t, Vec::new());
    fake.push_in_on(0x83, InStep::Packet(vec![0xAA, 0x01]));
    c.send(ident()).unwrap();
    fake.push_in(InStep::Packet(vec![7]));
    fake.push_in_on(0x83, InStep::Packet(vec![0xBB]));
    assert_eq!(c.recv(0, 8).unwrap(), vec![7]);
    let text = String::from_utf8(c.into_writer()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].contains(" send "), "{text}");
    assert!(lines[1].ends_with(" observe 0x83 aa01"), "{text}");
    assert!(lines[2].ends_with(" recv 07"), "{text}");
    assert!(lines[3].ends_with(" observe 0x83 bb"), "{text}");
    // the replay of the capture sees the protocol events only
    let t = parse_capture(&text, Kind::Packet).unwrap();
    assert_eq!(t.events.len(), 2);
    // without an observed endpoint the capture has no such line
    let fake = bus(64);
    let mut c = Capture::capture(crate::DynPacket(open(&fake, settings())), Vec::new());
    c.send(ident()).unwrap();
    assert!(!String::from_utf8(c.into_writer())
        .unwrap()
        .contains("observe"));
}

/// The capture of one send and one receive over a bus with an observed endpoint: the device echoes `echo` on both
/// endpoints, the observed one in two packets.
fn observed_capture(echo: &[u8], hosts: Vec<rigpack_proto::HostValue>) -> String {
    let fake = bus(64);
    let t = crate::DynPacket(open(&fake, observing()));
    let mut c = crate::Capture::capture(t, Vec::new()).redacting(hosts);
    c.send(ident()).unwrap();
    let (a, b) = echo.split_at(echo.len() / 2);
    fake.push_in(InStep::Packet(echo.to_vec()));
    fake.push_in_on(0x83, InStep::Packet(a.to_vec()));
    fake.push_in_on(0x83, InStep::Packet(b.to_vec()));
    assert_eq!(
        c.recv(0, 64).unwrap(),
        echo,
        "the caller gets the real bytes"
    );
    String::from_utf8(c.into_writer()).unwrap()
}

/// The event names and the bytes of the capture lines.
fn events_of(capture: &str) -> Vec<(String, String)> {
    let word = |l: &str, n: usize| l.split(' ').nth(n).unwrap().to_owned();
    capture
        .lines()
        .map(|l| match word(l, 1) {
            w if w == "observe" => (w, word(l, 3)),
            w => (w, word(l, 2)),
        })
        .collect()
}

#[test]
fn the_secret_of_the_run_is_masked_on_the_observed_endpoint_as_on_the_declared_one() {
    let _watch = crate::capture::Watch::new("k", Some(b"Zq7m\0\0".to_vec()), b"Zq7m");
    // each endpoint is one run of bytes: a secret split over two observed packets is found, and a receive between
    // them does not hide it
    let text = observed_capture(b"a Zq7m b", Vec::new());
    let events = events_of(&text);
    let names: Vec<&str> = events.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["send", "recv", "observe", "observe"], "{text}");
    let masked = crate::hex::encode(b"a **** b");
    assert_eq!(events[1].1, masked);
    assert_eq!(format!("{}{}", events[2].1, events[3].1), masked);
}

#[test]
fn a_host_value_is_masked_on_the_observed_endpoint() {
    let hosts = vec![rigpack_proto::HostValue {
        key: "host".into(),
        kind: rigpack_proto::GeneratedKind::HostName,
        bytes: b"pc".to_vec(),
    }];
    let events = events_of(&observed_capture(b"pc--pc", hosts));
    let shown: String = events[2..].iter().map(|(_, b)| b.as_str()).collect();
    assert!(!shown.contains(&crate::hex::encode(b"pc")), "{shown}");
    assert!(shown.contains(&crate::hex::encode(b"-")), "{shown}");
}

#[test]
fn a_failed_send_keeps_its_error_when_the_capture_fails_too() {
    struct Full;
    impl std::io::Write for Full {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("full"))
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    /// A link that is gone, with an observed packet that came before.
    struct Gone;
    impl PacketTransport for Gone {
        fn send(&mut self, _: rigpack_proto::GatedFrame) -> crate::Result<()> {
            Err(IoError::Disconnected)
        }
        fn recv(&mut self, _: Millis, _: usize) -> crate::Result<Vec<u8>> {
            Err(IoError::Disconnected)
        }
        fn now(&self) -> Millis {
            0
        }
        fn apply(&mut self, _: Control) -> crate::Result<()> {
            Ok(())
        }
        fn reset(&mut self) -> crate::Result<()> {
            Ok(())
        }
        fn observed(&mut self) -> Vec<(u8, Millis, Vec<u8>)> {
            vec![(0x83, 0, vec![1])]
        }
    }
    let mut c = crate::Capture::capture(Gone, Full);
    assert!(matches!(c.send(ident()), Err(IoError::Disconnected)));
}
