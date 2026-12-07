//! Unit tier of the GATT transport (ADR 0037) over the fake GATT peer: the open checks, the slicing of a frame at the
//! negotiated MTU minus 3, the receive, purge and control rules, and the fake's own checks.

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{protocol, IMAGE_LENGTH};
use rigpack_proto::{BleReplyKind, BleSettings, BleWriteKind, Gate, GatePath, GatedFrame, Session};

use super::{block0, ident};
use crate::ble::{GattBackend, GattPacketOpener, GattProperty, GattService, GattValue};
use crate::{
    declared_layout, Control, Event, GattFake, GattOpener, GattPeerOpener, GattTransport, IoError,
    Kind, PacketOpener, PacketTransport, Transcript, GATT_MAX_RECEIVE,
};

const SERVICE: &str = "0000aa00-0000-1000-8000-00805f9b34fb";

fn ble(min_mtu: u16) -> BleSettings {
    BleSettings {
        service: SERVICE.to_string(),
        write_characteristic: "0000aa01-0000-1000-8000-00805f9b34fb".to_string(),
        reply_characteristic: "0000aa02-0000-1000-8000-00805f9b34fb".to_string(),
        write_kind: BleWriteKind::WithoutResponse,
        reply_kind: BleReplyKind::Notify,
        min_mtu,
    }
}

/// A frame of 50 bytes the toyclone write gate admits: kind, address, length, 44 data bytes, checksum.
fn long_frame() -> GatedFrame {
    let mut f = vec![0x57, 0x00, 0x00, 0x00, 44];
    f.extend((0..44).map(|i| i as u8));
    f.push(f.iter().fold(0u8, |a, &b| a.wrapping_add(b)));
    assert_eq!(f.len(), 50);
    let size = protocol().block_plan().unwrap().image_size as u64;
    let bounds = [(IMAGE_LENGTH, size)];
    Gate::<TcGate>::new(
        GatePath::Write,
        &Session {
            target: Some("TC1A"),
            bounds: &bounds,
            ..Session::default()
        },
    )
    .unwrap()
    .check(&f)
    .unwrap()
}

fn packets(events: Vec<Event>) -> Transcript {
    Transcript::new(Kind::Packet, events)
}

fn recv(at: u64, bytes: &[u8]) -> Event {
    Event::Recv {
        at,
        bytes: bytes.to_vec(),
    }
}

fn open(t: &Transcript, mtu: u16) -> GattTransport<GattFake> {
    let b = ble(23);
    GattTransport::open(GattFake::for_settings(t, &b, mtu).unwrap(), &b).unwrap()
}

#[test]
fn a_frame_goes_out_in_slices_of_the_mtu_minus_3_and_joined_they_are_the_frame() {
    let frame = long_frame();
    let bytes = frame.bytes().to_vec();
    let script = packets(vec![
        Event::Send(bytes[..20].to_vec()),
        Event::Send(bytes[20..40].to_vec()),
        Event::Send(bytes[40..].to_vec()),
    ]);
    let mut t = open(&script, 23);
    assert_eq!(t.slice_len(), 20);
    t.send(frame).unwrap();
    let fake = t.into_inner();
    let lens: Vec<usize> = fake.written().iter().map(|w| w.bytes.len()).collect();
    assert_eq!(lens, [20, 20, 10]);
    let joined: Vec<u8> = fake
        .written()
        .iter()
        .flat_map(|w| w.bytes.clone())
        .collect();
    assert_eq!(joined, bytes);
    assert!(fake
        .written()
        .iter()
        .all(|w| w.path == GatePath::Write && !w.entry.is_empty()));
    assert_eq!(fake.unconsumed_sends(), 0);
}

#[test]
fn a_frame_no_longer_than_the_mtu_minus_3_is_one_value() {
    let script = packets(vec![Event::Send(ident().bytes().to_vec())]);
    let mut t = open(&script, 23);
    t.send(ident()).unwrap();
    assert_eq!(t.backend().written().len(), 1);
    // a frame of exactly the slice size is one value too
    let f = long_frame();
    let script = packets(vec![Event::Send(f.bytes().to_vec())]);
    let mut t = open(&script, 53);
    assert_eq!(t.slice_len(), 50);
    t.send(f).unwrap();
    assert_eq!(t.backend().written().len(), 1);
}

#[test]
fn a_value_that_differs_from_the_script_fails_and_names_the_event_index() {
    let script = packets(vec![
        Event::Send(ident().bytes().to_vec()),
        recv(5, &[1]),
        Event::Send(vec![9, 9]),
    ]);
    let mut t = open(&script, 23);
    t.send(ident()).unwrap();
    t.recv(10, 20).unwrap();
    let e = t.send(block0()).unwrap_err();
    assert!(
        matches!(e, IoError::UnexpectedFrame { index: 2, .. }),
        "{e}"
    );
    assert!(e.to_string().contains('2'));
    // an unscripted write is refused the same way
    let mut t = open(&packets(vec![]), 23);
    assert!(matches!(
        t.send(ident()),
        Err(IoError::UnexpectedFrame { .. })
    ));
}

#[test]
fn the_open_checks_refuse_before_any_write() {
    let script = packets(vec![Event::Send(ident().bytes().to_vec())]);
    let b = ble(23);
    let mut cases: Vec<(Vec<GattService>, u16, &str)> = Vec::new();
    cases.push((Vec::new(), 23, "service"));
    let mut no_reply = declared_layout(&b);
    no_reply[0].characteristics.pop();
    cases.push((no_reply, 23, "0000aa02"));
    let mut no_write = declared_layout(&b);
    no_write[0].characteristics.remove(0);
    cases.push((no_write, 23, "0000aa01"));
    let mut other_kind = declared_layout(&b);
    other_kind[0].characteristics[1].properties = vec![GattProperty::Indicate];
    cases.push((other_kind, 23, "Notify"));
    let mut other_write = declared_layout(&b);
    other_write[0].characteristics[0].properties = vec![GattProperty::WriteWithResponse];
    cases.push((other_write, 23, "WriteWithoutResponse"));
    for (layout, mtu, word) in cases {
        let fake = GattFake::new(&script, layout, mtu).unwrap();
        let e = GattTransport::open(fake, &b).err().unwrap();
        assert!(
            matches!(&e, IoError::Unsupported(m) if m.contains(word)),
            "{e}"
        );
    }
    let fake = GattFake::new(&script, declared_layout(&b), 22).unwrap();
    let e = GattTransport::open(fake, &b).err().unwrap().to_string();
    assert!(e.contains("22") && e.contains("23"), "{e}");
    // a layout in other letter case is the same layout
    let mut upper = declared_layout(&b);
    upper[0].uuid = SERVICE.to_uppercase();
    assert!(GattTransport::open(GattFake::new(&script, upper, 23).unwrap(), &b).is_ok());
}

#[test]
fn a_refused_open_wrote_nothing() {
    let script = packets(vec![Event::Send(ident().bytes().to_vec())]);
    let b = ble(100);
    let fake = GattFake::new(&script, declared_layout(&b), 50).unwrap();
    let mut keep = None;
    if let Err(e) = GattTransport::open(fake, &b) {
        keep = Some(e);
    }
    assert!(keep.is_some());
    let fake = GattFake::new(&script, declared_layout(&b), 100).unwrap();
    let t = GattTransport::open(fake, &b).unwrap();
    assert!(t.backend().written().is_empty() && t.backend().unconsumed_sends() == 1);
}

#[test]
fn receives_return_one_notification_per_call_then_time_out_or_disconnect() {
    let script = packets(vec![
        recv(5, &[1, 2, 3]),
        recv(9, &[4, 5]),
        Event::Disconnect,
    ]);
    let mut t = open(&script, 23);
    assert_eq!(t.recv(10, 20).unwrap(), vec![1, 2, 3]);
    assert_eq!(t.now(), 5);
    assert_eq!(
        t.recv(10, 1).unwrap(),
        vec![4],
        "a value is cut to the buffer"
    );
    assert!(matches!(t.recv(10, 20), Err(IoError::Disconnected)));
    assert!(t.backend().is_disconnected());
    assert!(matches!(t.recv(10, 20), Err(IoError::Disconnected)));
    assert!(matches!(t.send(ident()), Err(IoError::Disconnected)));
    assert!(matches!(
        t.apply(Control::Purge),
        Err(IoError::Disconnected)
    ));

    let mut t = open(&packets(vec![recv(50, &[1]), Event::Tick(70)]), 23);
    assert!(matches!(t.recv(10, 20), Err(IoError::Timeout)));
    assert_eq!(t.now(), 10);
    assert_eq!(t.recv(100, 20).unwrap(), vec![1]);
    assert!(matches!(t.recv(100, 20), Err(IoError::Timeout)));
    assert!(matches!(
        open(&packets(vec![]), 23).recv(5, 20),
        Err(IoError::Timeout)
    ));
}

#[test]
fn a_purge_discards_the_values_that_arrived_and_keeps_later_ones() {
    // two values arrive together at 5; a third comes at 500
    let script = packets(vec![recv(5, &[1]), recv(5, &[2]), recv(500, &[3])]);
    let mut t = open(&script, 23);
    assert_eq!(t.recv(10, 20).unwrap(), vec![1]);
    t.apply(Control::Purge).unwrap();
    assert_eq!(t.recv(1000, 20).unwrap(), vec![3], "the queued [2] is gone");
}

#[test]
fn controls_a_timeout_is_applied_and_the_others_are_refused_by_name() {
    let mut t = open(&packets(vec![]), 23);
    t.apply(Control::Timeout(250)).unwrap();
    assert_eq!(t.read_timeout(), Some(250));
    t.apply(Control::Purge).unwrap();
    for (c, name) in [
        (
            Control::ModemLines {
                dtr: true,
                rts: false,
            },
            "modem",
        ),
        (Control::Line(super::settings()), "line"),
        (Control::Reset, "reset"),
    ] {
        let e = t.apply(c).unwrap_err();
        assert!(
            matches!(&e, IoError::Unsupported(m) if m.contains(name)),
            "{e}"
        );
    }
    let e = t.reset().unwrap_err();
    assert!(
        matches!(&e, IoError::Unsupported(m) if m.contains("reset")),
        "{e}"
    );
    assert!(t.vendor_requests(&Control::Purge).unwrap().is_empty());
}

#[test]
fn the_fake_wants_a_packet_transcript_and_reports_its_values() {
    let b = ble(23);
    let stream = Transcript::new(Kind::Stream, vec![]);
    let e = GattFake::for_settings(&stream, &b, 23).err().unwrap();
    assert!(matches!(e, IoError::Transcript { event: 0, .. }), "{e}");
    let mut fake = GattFake::for_settings(&packets(vec![Event::Tick(3)]), &b, 185).unwrap();
    assert_eq!(fake.mtu(), 185);
    assert_eq!(fake.services().len(), 1);
    assert_eq!(fake.now(), 0);
    assert!(matches!(fake.recv(5), Err(IoError::Timeout)));
    fake.purge().unwrap();
}

#[test]
fn a_value_exposes_its_parts_to_a_backend() {
    struct Spy(Vec<GattValue>);
    impl GattBackend for Spy {
        fn services(&self) -> Vec<GattService> {
            declared_layout(&ble(23))
        }
        fn mtu(&self) -> u16 {
            23
        }
        fn write(&mut self, value: GattValue) -> crate::Result<()> {
            self.0.push(value);
            Ok(())
        }
        fn recv(&mut self, _timeout: u64) -> crate::Result<Vec<u8>> {
            Err(IoError::Timeout)
        }
        fn now(&self) -> u64 {
            0
        }
        fn purge(&mut self) -> crate::Result<()> {
            Ok(())
        }
    }
    let mut t = GattTransport::open(Spy(Vec::new()), &ble(23)).unwrap();
    t.send(long_frame()).unwrap();
    let spy = t.into_inner();
    assert_eq!(spy.0.len(), 3);
    let v = &spy.0[0];
    assert_eq!(v.bytes().len(), 20);
    assert!(v
        .characteristic()
        .ends_with("aa01-0000-1000-8000-00805f9b34fb"));
    assert_eq!(v.kind(), BleWriteKind::WithoutResponse);
    assert_eq!(v.path(), GatePath::Write);
    assert!(!v.entry().is_empty());
}

#[test]
fn a_notification_of_the_receive_size_arrives_whole_over_the_opener() {
    let value = vec![7u8; GATT_MAX_RECEIVE];
    let mut peers = GattPeerOpener::new(
        vec![packets(vec![recv(1, &value)])],
        declared_layout(&ble(23)),
        517,
    );
    let mut link = GattPacketOpener::new(&mut peers, ble(23)).open().unwrap();
    assert_eq!(GATT_MAX_RECEIVE, 514);
    assert_eq!(link.recv(10, GATT_MAX_RECEIVE).unwrap(), value);
}

#[test]
fn the_opener_wraps_each_backend_for_the_given_settings_and_keeps_its_peers() {
    let mut peers = GattPeerOpener::new(
        vec![
            packets(vec![Event::Send(long_frame().bytes().to_vec())]),
            packets(vec![Event::Disconnect]),
            packets(Vec::new()),
        ],
        declared_layout(&ble(23)),
        53,
    );
    let mut link = GattPacketOpener::new(&mut peers, ble(23)).open().unwrap();
    link.send(long_frame()).unwrap();
    assert!(link.apply(Control::Purge).is_ok());
    assert_eq!(link.now(), 0);
    assert_eq!(peers.links()[0].borrow().written().len(), 1);
    assert!(matches!(peers.open(), Err(IoError::Disconnected)));
    assert!(peers.open().is_ok());
    assert!(matches!(peers.open(), Err(IoError::Disconnected)));
    assert_eq!((peers.attempts(), peers.links().len()), (4, 2));
}

#[test]
fn the_opener_refuses_a_peer_below_the_minimum_mtu_before_any_write() {
    let mut peers = GattPeerOpener::new(vec![packets(Vec::new())], declared_layout(&ble(23)), 23);
    let e = GattPacketOpener::new(&mut peers, ble(24))
        .open()
        .err()
        .unwrap()
        .to_string();
    assert!(e.contains("23") && e.contains("24"), "{e}");
    assert!(peers.links()[0].borrow().written().is_empty());
}
