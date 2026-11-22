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
        send_timeout_ms: 500,
        recv_timeout_ms: 300,
        zero_length_packets: false,
        reset_on_start: false,
        reenumeration: None,
    }
}

#[derive(Clone, Default)]
struct VirtualClock(Rc<RefCell<Vec<Millis>>>);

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
