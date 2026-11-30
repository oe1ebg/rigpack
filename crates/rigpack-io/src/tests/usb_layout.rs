//! Unit tests of the USB interface and endpoint table and the descriptor check (P51), over the fake backend. Every id,
//! interface and endpoint is made up.

use rigpack_proto::{Millis, UsbLayout, UsbMatch, UsbSettings};

use super::ident;
use crate::usb::fake::FakeUsb;
use crate::usb::{EndpointLayout, InterfaceLayout, TransferKind};
use crate::{Clock, Control, IoError, PacketOpener};

const VID: u16 = 0x1234;
const PID: u16 = 0x5678;
const PID2: u16 = 0x5679;

struct Idle;

impl Clock for Idle {
    fn sleep(&mut self, _ms: Millis) {}
}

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
        layouts: vec![UsbLayout {
            product_id: PID2,
            interface: 2,
            endpoint_out: 0x04,
            endpoint_in: 0x85,
            observed_endpoint_in: Some(0x86),
        }],
    }
}

fn ep(address: u8, kind: TransferKind) -> EndpointLayout {
    EndpointLayout { address, kind }
}

fn iface(number: u8, endpoints: Vec<EndpointLayout>) -> InterfaceLayout {
    InterfaceLayout { number, endpoints }
}

/// The interface of the second row, as a device lists it.
fn row2() -> InterfaceLayout {
    iface(
        2,
        vec![
            ep(0x04, TransferKind::Bulk),
            ep(0x85, TransferKind::Bulk),
            ep(0x86, TransferKind::Bulk),
        ],
    )
}

/// A composite device with three interfaces, the second row's among them.
fn composite() -> Vec<InterfaceLayout> {
    vec![
        iface(0, vec![ep(0x01, TransferKind::Interrupt)]),
        iface(
            1,
            vec![ep(0x02, TransferKind::Bulk), ep(0x81, TransferKind::Bulk)],
        ),
        row2(),
    ]
}

fn nothing_happened(fake: &FakeUsb) {
    assert!(fake.claimed().is_empty());
    assert!(fake.configured().is_empty());
    assert!(fake.outs().is_empty());
    assert!(fake.in_transfers().is_empty());
    assert!(fake.controls().is_empty());
    assert_eq!(fake.resets(), 0);
}

fn refused_text(fake: &FakeUsb, s: UsbSettings) -> String {
    let e = fake.opener(s, Box::new(Idle)).open().err().unwrap();
    assert!(matches!(e, IoError::UsbLayoutMismatch { .. }), "{e:?}");
    nothing_happened(fake);
    e.to_string()
}

#[test]
fn the_table_lookup_finds_each_row_and_nothing_else() {
    let s = settings();
    assert_eq!(s.layout(PID).unwrap().interface, 1);
    assert_eq!(s.layout(PID2).unwrap().endpoint_out, 0x04);
    assert!(s.layout(0x9999).is_none());
}

#[test]
fn a_layouts_product_id_is_opened_and_only_its_interface_is_claimed() {
    let fake = FakeUsb::new();
    fake.plug_with_layout(VID, PID2, 64, composite());
    let mut t = fake.opener(settings(), Box::new(Idle)).open().unwrap();
    t.send(ident()).unwrap();
    assert_eq!(fake.claimed(), vec![(1, 2)]);
    assert_eq!(fake.outs()[0].0, 0x04);
    assert!(fake.configured().is_empty());
    assert_eq!(fake.resets(), 0);
}

#[test]
fn another_held_interface_neither_blocks_nor_is_released() {
    let fake = FakeUsb::new();
    fake.plug_with_layout(VID, PID2, 64, composite());
    fake.hold_interface(0);
    let mut t = fake.opener(settings(), Box::new(Idle)).open().unwrap();
    t.send(ident()).unwrap();
    assert_eq!(fake.claimed(), vec![(1, 2)]);
    assert!(fake.is_held(0));
}

#[test]
fn the_rows_own_held_interface_is_refused_before_any_frame() {
    let fake = FakeUsb::new();
    fake.plug_with_layout(VID, PID2, 64, composite());
    fake.hold_interface(2);
    let e = fake
        .opener(settings(), Box::new(Idle))
        .open()
        .err()
        .unwrap();
    assert!(
        matches!(e, IoError::InterfaceHeld { interface: 2 }),
        "{e:?}"
    );
    assert!(fake.outs().is_empty());
}

#[test]
fn a_plain_device_matches_the_row_of_its_product_id() {
    let fake = FakeUsb::new();
    fake.plug(VID, PID2, 64);
    let mut t = fake.opener(settings(), Box::new(Idle)).open().unwrap();
    t.send(ident()).unwrap();
    assert_eq!(fake.claimed(), vec![(1, 2)]);
}

#[test]
fn an_unknown_product_id_of_the_vendor_is_refused_and_never_opened() {
    let fake = FakeUsb::new();
    fake.plug(VID, 0x7777, 64);
    let text = refused_text(&fake, settings());
    assert!(
        text.starts_with("usb-layout-mismatch") && text.contains("7777") && text.contains("1234"),
        "{text}"
    );
    assert!(text.contains("no row"), "{text}");
    assert!(fake.opened().is_empty());
}

#[test]
fn an_empty_bus_and_another_vendor_stay_device_not_found() {
    let fake = FakeUsb::new();
    let e = fake
        .opener(settings(), Box::new(Idle))
        .open()
        .err()
        .unwrap();
    assert!(matches!(e, IoError::DeviceNotFound { .. }), "{e:?}");
    fake.plug(0x4321, 0x7777, 64);
    let e = fake
        .opener(settings(), Box::new(Idle))
        .open()
        .err()
        .unwrap();
    assert!(matches!(e, IoError::DeviceNotFound { .. }), "{e:?}");
}

#[test]
fn two_devices_with_rows_are_ambiguous() {
    let fake = FakeUsb::new();
    fake.plug(VID, PID, 64);
    fake.plug(VID, PID2, 64);
    let e = fake
        .opener(settings(), Box::new(Idle))
        .open()
        .err()
        .unwrap();
    assert!(
        matches!(e, IoError::AmbiguousDevice { count: 2, .. }),
        "{e:?}"
    );
    assert!(fake.opened().is_empty());
}

#[test]
fn a_device_without_the_rows_interface_is_refused_naming_it() {
    let fake = FakeUsb::new();
    fake.plug_with_layout(VID, PID2, 64, vec![iface(0, vec![])]);
    let text = refused_text(&fake, settings());
    assert!(
        text.contains("interface 2") && text.contains("22137"),
        "{text}"
    );
}

#[test]
fn a_missing_endpoint_is_refused_naming_the_address() {
    let fake = FakeUsb::new();
    let l = iface(
        2,
        vec![ep(0x04, TransferKind::Bulk), ep(0x86, TransferKind::Bulk)],
    );
    fake.plug_with_layout(VID, PID2, 64, vec![l]);
    let text = refused_text(&fake, settings());
    assert!(text.contains("0x85") && text.contains("missing"), "{text}");
}

#[test]
fn an_interrupt_endpoint_is_refused_with_the_found_type() {
    let fake = FakeUsb::new();
    let l = iface(
        2,
        vec![
            ep(0x04, TransferKind::Bulk),
            ep(0x85, TransferKind::Interrupt),
            ep(0x86, TransferKind::Bulk),
        ],
    );
    fake.plug_with_layout(VID, PID2, 64, vec![l]);
    let text = refused_text(&fake, settings());
    assert!(
        text.contains("0x85") && text.contains("interrupt") && text.contains("bulk"),
        "{text}"
    );
}

#[test]
fn an_endpoint_of_the_wrong_direction_is_refused() {
    let fake = FakeUsb::new();
    let l = iface(
        2,
        vec![
            ep(0x04, TransferKind::Bulk),
            ep(0x05, TransferKind::Bulk),
            ep(0x86, TransferKind::Bulk),
        ],
    );
    fake.plug_with_layout(VID, PID2, 64, vec![l]);
    let text = refused_text(&fake, settings());
    assert!(
        text.contains("0x85") && text.contains("direction"),
        "{text}"
    );
}

#[test]
fn a_missing_observed_endpoint_is_refused() {
    let fake = FakeUsb::new();
    let l = iface(
        2,
        vec![ep(0x04, TransferKind::Bulk), ep(0x85, TransferKind::Bulk)],
    );
    fake.plug_with_layout(VID, PID2, 64, vec![l]);
    let text = refused_text(&fake, settings());
    assert!(text.contains("0x86") && text.contains("missing"), "{text}");
}

#[test]
fn the_check_runs_again_after_a_re_enumeration() {
    let fake = FakeUsb::new();
    fake.plug_with_layout(VID, PID2, 64, composite());
    let mut o = fake.opener(settings(), Box::new(Idle));
    assert!(o.open().is_ok());
    fake.unplug_all();
    fake.plug_with_layout(VID, PID2, 64, vec![iface(2, vec![])]);
    let e = o.open().err().unwrap();
    assert!(matches!(e, IoError::UsbLayoutMismatch { .. }), "{e:?}");
}

#[test]
fn reset_is_refused_on_a_composite_device_and_works_on_a_single_one() {
    let mut s = settings();
    s.reset_on_start = true;
    let fake = FakeUsb::new();
    fake.plug_with_layout(VID, PID2, 64, composite());
    let mut t = fake.opener(s.clone(), Box::new(Idle)).open().unwrap();
    let e = t.send(ident()).unwrap_err();
    assert!(
        e.to_string().contains("composite") && e.to_string().contains("reset"),
        "{e}"
    );
    assert!(fake.outs().is_empty());
    assert_eq!(fake.resets(), 0);
    let e = t.apply(Control::Reset).unwrap_err();
    assert!(e.to_string().contains("composite"), "{e}");
    assert!(t.reset().is_err());
    assert_eq!(fake.resets(), 0);

    let single = FakeUsb::new();
    single.plug(VID, PID, 64);
    let mut t = single.opener(s, Box::new(Idle)).open().unwrap();
    t.send(ident()).unwrap();
    assert_eq!(single.resets(), 1);
    t.apply(Control::Reset).unwrap();
    assert_eq!(single.resets(), 2);
}
