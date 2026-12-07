//! The USB packet transport over the fake backend (SPEC R10, R16): a made-up packet exchange with frames of the
//! toyclone gate, settings loaded from a made-up protocol dictionary, a zero-length packet and a timeout; and the
//! find, disconnect, re-find under a new address and exhausted-attempts cycle of the opener.
//! Run with `cargo test -p rigpack-io --features integration,usb`.

#![cfg(feature = "usb")]

use std::cell::RefCell;
use std::fs;
use std::path::Path;
use std::rc::Rc;

use rigpack_io::usb::fake::{FakeUsb, InStep};
use rigpack_io::{Clock, IoError, PacketOpener};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{Gate, GatePath, GatedFrame, Millis, Protocol, Session, UsbSettings};
use serde_json::{json, Value};

#[derive(Clone, Default)]
struct VirtualClock(Rc<RefCell<Vec<Millis>>>);

impl Clock for VirtualClock {
    fn sleep(&mut self, ms: Millis) {
        self.0.borrow_mut().push(ms);
    }
}

/// toyclone's dictionary plus a made-up usb object [?]: the loader of rigpack-proto reads it.
fn settings(zlp: bool) -> UsbSettings {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packs/toyclone/spec/protocol.json");
    let mut v: Value = serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap();
    v["usb"] = json!({"match": {"vendor_id": 4660, "product_id": 22136}, "interface": 0, "endpoint_out": 2,
        "endpoint_in": 129, "in_buffer_size": 16, "send_timeout_ms": 400, "recv_timeout_ms": 250,
        "zero_length_packets": zlp, "reenumeration": {"attempts": 3, "interval_ms": 100},
        "evidence": "?", "source": ["capture"]});
    Protocol::from_value(&v).unwrap().usb().unwrap().clone()
}

fn frame(bytes: &[u8]) -> GatedFrame {
    // the toyclone read gate of a session with no target and no bound
    Gate::<TcGate>::new(GatePath::Read, &Session::default())
        .unwrap()
        .check(bytes)
        .unwrap()
}

#[test]
fn a_made_up_exchange_with_a_reply_a_zero_length_packet_and_a_timeout() {
    let fake = FakeUsb::new();
    fake.plug(4660, 22136, 5);
    let mut t = fake
        .opener(settings(true), Box::new(VirtualClock::default()))
        .open()
        .unwrap();
    // the ident request has 5 bytes: a multiple of the packet size, so a zero-length packet follows
    t.send(frame(b"TC?\r\n")).unwrap();
    assert_eq!(fake.outs().len(), 2);
    assert!(fake.outs()[1].1.is_empty());
    fake.push_in(InStep::Packet(vec![1, 2, 3]));
    assert_eq!(t.recv(100, 16).unwrap(), vec![1, 2, 3]);
    fake.push_in(InStep::Packet(vec![]));
    assert!(t.recv(100, 16).unwrap().is_empty());
    let before = t.now();
    assert!(matches!(t.recv(100, 16), Err(IoError::Timeout)));
    assert_eq!(t.now() - before, 100);
}

#[test]
fn find_disconnect_refind_under_a_new_address_and_exhaustion() {
    let fake = FakeUsb::new();
    fake.plug(4660, 22136, 64);
    let clock = VirtualClock::default();
    let sleeps = Rc::clone(&clock.0);
    let mut opener = fake.opener(settings(false), Box::new(clock));
    let mut t = opener.open().unwrap();
    t.send(frame(b"TC?\r\n")).unwrap();

    fake.push_in(InStep::Disconnect);
    assert!(matches!(t.recv(50, 16), Err(IoError::Disconnected)));
    assert!(matches!(
        t.send(frame(b"TC?\r\n")),
        Err(IoError::Disconnected)
    ));

    // the device comes back under a new address on the second search of the re-find
    fake.plug_at_search(3, 4660, 22136, 64);
    let mut t2 = opener.open().unwrap();
    assert_eq!(*sleeps.borrow(), vec![100, 100]);
    assert_eq!(fake.opened(), vec![1, 2]);
    t2.send(frame(b"TC?\r\n")).unwrap();

    // and it goes away for good: three searches, then the error names them
    fake.unplug_all();
    sleeps.borrow_mut().clear();
    let e = opener.open().err().unwrap();
    assert!(matches!(e, IoError::DeviceNotFound { attempts: 3, .. }));
    assert_eq!(*sleeps.borrow(), vec![100, 100, 100]);
}

/// The packet driver over a UsbOpener of the fake backend, with the toypacket fake radio answering every OUT
/// transfer: the device re-enumerates under a new address after the write session and is found again by its
/// declared match before the read-back.
mod through_the_driver {
    use std::cell::{Cell, RefCell};
    use std::fs;
    use std::rc::Rc;

    use rigpack_io::usb::fake::{FakeUsb, InStep};
    use rigpack_io::{Clock, Driver, DriverOptions, Report};
    use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
    use rigpack_pack_toypacket::TpGate;
    use rigpack_proto::{GatePack, Millis, Protocol, Reenumeration, UsbSettings};

    use super::VirtualClock;
    use crate::root;

    const DELAY: Millis = 333;

    fn settings() -> UsbSettings {
        let v: serde_json::Value = serde_json::from_str(TpGate::PROTOCOL).unwrap();
        let mut s = Protocol::from_value(&v).unwrap().usb().unwrap().clone();
        s.reenumeration = Some(Reenumeration {
            attempts: 3,
            interval_ms: 10,
        });
        s
    }

    struct Replug {
        fake: FakeUsb,
        now: Rc<Cell<Millis>>,
    }

    impl Clock for Replug {
        fn sleep(&mut self, ms: Millis) {
            self.now.set(self.now.get() + ms);
            if ms == DELAY {
                let m = settings().device;
                self.fake.unplug_all();
                self.fake
                    .plug_at_search(self.fake.searches() + 2, m.vendor_id, m.product_id, 64);
            }
        }
    }

    #[test]
    fn a_device_re_enumerated_after_the_write_is_found_by_its_match_before_the_read_back() {
        let held = fs::read(root().join("toypacket/proto/radio_normal.tpimg")).unwrap();
        let edited = fs::read(root().join("toypacket/proto/radio_edit.tpimg")).unwrap();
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
        let sleeps = VirtualClock::default();
        let mut opener = fake.opener(settings(), Box::new(sleeps.clone()));
        let dir =
            std::env::temp_dir().join(format!("rigpack-usb-driver-it-{}", std::process::id()));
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
        // every reopen searches after the interval: the write session finds the device at once, the read-back after
        // it went away on the second search
        assert_eq!(*sleeps.0.borrow(), [10, 10, 10]);
        assert_eq!(radio.borrow().image(), edited.as_slice());
    }

    /// No claim, reset, control transfer or bulk transfer reached the device.
    fn untouched(fake: &FakeUsb) {
        assert!(fake.claimed().is_empty() && fake.configured().is_empty());
        assert!(fake.outs().is_empty() && fake.in_transfers().is_empty());
        assert!(fake.controls().is_empty());
        assert_eq!(fake.resets(), 0);
    }

    #[test]
    fn a_refused_platform_limit_ends_the_session_with_io_and_the_usb_code() {
        type Refusal = (&'static str, fn(&FakeUsb));
        let refusals: [Refusal; 3] = [
            ("usb-permission-denied: open:", |f| f.deny_open(true)),
            ("usb-permission-denied: claim interface:", |f| {
                f.deny_claim(true)
            }),
            ("usb-driver-missing:", |f| {
                f.set_driver_missing(settings().interface, true)
            }),
        ];
        for (code, refuse) in refusals {
            let fake = FakeUsb::new();
            let m = settings().device;
            fake.plug(m.vendor_id, m.product_id, 64);
            refuse(&fake);
            let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
            let e = Driver::<TpGate>::new(DriverOptions::default())
                .identify_packets(&mut opener, &mut VirtualClock::default())
                .unwrap_err();
            assert_eq!(e.code(), "io");
            assert!(e.to_string().starts_with(&format!("io: {code}")), "{e}");
            untouched(&fake);
        }
    }

    #[test]
    fn reset_on_start_on_the_native_windows_backend_is_refused_before_any_byte() {
        let fake = FakeUsb::new();
        let mut s = settings();
        s.reset_on_start = true;
        let m = s.device;
        fake.plug(m.vendor_id, m.product_id, 64);
        fake.act_as_native_windows();
        let mut opener = fake.opener(s, Box::new(VirtualClock::default()));
        let e = Driver::<TpGate>::new(DriverOptions::default())
            .identify_packets(&mut opener, &mut VirtualClock::default())
            .unwrap_err();
        assert_eq!(e.code(), "io");
        let text = e.to_string();
        assert!(text.starts_with("io: usb-control-unsupported:"), "{text}");
        assert!(text.contains("reset") && text.contains("Windows"), "{text}");
        assert_eq!(fake.searches(), 0);
        assert!(fake.opened().is_empty());
        untouched(&fake);
    }

    /// From the first reconnect sleep on, the device node is not accessible.
    struct Deny {
        fake: FakeUsb,
        sleeps: Vec<Millis>,
    }

    impl Clock for Deny {
        fn sleep(&mut self, ms: Millis) {
            self.sleeps.push(ms);
            if ms == DELAY {
                self.fake.deny_open(true);
            }
        }
    }

    #[test]
    fn an_exhausted_reconnect_names_the_last_open_failure() {
        let held = fs::read(root().join("toypacket/proto/radio_normal.tpimg")).unwrap();
        let edited = fs::read(root().join("toypacket/proto/radio_edit.tpimg")).unwrap();
        let fake = FakeUsb::new();
        let m = settings().device;
        fake.plug(m.vendor_id, m.product_id, 64);
        let radio = Rc::new(RefCell::new(FakeRadio::new(held, Who::Normal)));
        let r = Rc::clone(&radio);
        fake.respond_with(move |out: &[u8]| match r.borrow_mut().handle(out) {
            Reply::Packet(p) => Some(InStep::Packet(p)),
            Reply::Silence => None,
            Reply::Gone => Some(InStep::Disconnect),
        });
        let mut opener = fake.opener(settings(), Box::new(VirtualClock::default()));
        let dir =
            std::env::temp_dir().join(format!("rigpack-usb-denied-it-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let options = DriverOptions {
            live: true,
            backup_dir: Some(dir.clone()),
            reconnect_attempts: 2,
            reconnect_delay_ms: DELAY,
            ..DriverOptions::default()
        };
        let mut clock = Deny {
            fake: fake.clone(),
            sleeps: Vec::new(),
        };
        let e = Driver::<TpGate>::new(options)
            .write_packets(edited, &mut opener, &mut clock)
            .unwrap_err();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(e.code(), "reconnect-exhausted");
        let text = e.to_string();
        assert!(text.contains("after 2 attempts"), "{text}");
        assert!(
            text.contains("last failure: usb-permission-denied: open:"),
            "{text}"
        );
        assert_eq!(clock.sleeps.iter().filter(|ms| **ms == DELAY).count(), 2);
    }
}
