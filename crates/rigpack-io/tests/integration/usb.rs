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
use rigpack_pack_toyclone::proto::gate;
use rigpack_proto::{GatePath, GatedFrame, Millis, Protocol, UsbSettings};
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
    gate(GatePath::Read, &[], None)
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
