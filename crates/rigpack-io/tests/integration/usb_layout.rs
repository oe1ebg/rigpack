//! The USB interface and endpoint table and the descriptor check (SPEC R10, R16, capability row P51): toypacket
//! sessions through the packet driver over the fake USB backend. Run with
//! `cargo test -p rigpack-io --features integration,usb`.

#![cfg(feature = "usb")]

use std::fs;
use std::path::PathBuf;

use rigpack_io::usb::fake::{FakeUsb, InStep};
use rigpack_io::usb::{EndpointLayout, InterfaceLayout, TransferKind};
use rigpack_io::{Clock, Driver, DriverError, DriverOptions, IoError};
use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
use rigpack_pack_toypacket::proto::protocol;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, Millis, UsbSettings};

use super::root;

struct Idle;

impl Clock for Idle {
    fn sleep(&mut self, _ms: Millis) {}
}

fn settings() -> UsbSettings {
    protocol().usb().unwrap().clone()
}

/// The image of the toypacket `success` scenario.
fn image() -> Vec<u8> {
    let manifest: serde_json::Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    let key = manifest["files"]
        .as_object()
        .unwrap()
        .keys()
        .find(|k| k.starts_with("toypacket/driver/success/"))
        .unwrap();
    let doc: serde_json::Value =
        serde_json::from_slice(&fs::read(root().join(key)).unwrap()).unwrap();
    fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap()
}

fn temp_dir(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("rigpack-usb-layout-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn bulk(address: u8) -> EndpointLayout {
    EndpointLayout {
        address,
        kind: TransferKind::Bulk,
    }
}

/// Wire a fake radio to the fake bus.
fn wire(fake: &FakeUsb, image: &[u8]) {
    let mut radio = FakeRadio::new(image.to_vec(), Who::Normal);
    fake.respond_with_steps(move |out| match radio.handle(out) {
        Reply::Packet(p) => vec![InStep::Packet(p)],
        Reply::Silence => vec![],
        Reply::Gone => vec![InStep::Disconnect],
    });
}

fn read(fake: &FakeUsb, name: &str) -> Result<rigpack_io::ReadImage, DriverError> {
    let image = image();
    let mut opener = fake.opener(settings(), Box::new(Idle));
    let identity = TpGate::identity(&image).unwrap();
    let dir = temp_dir(name);
    let got = Driver::<TpGate>::new(DriverOptions {
        backup_dir: Some(dir.clone()),
        ..DriverOptions::default()
    })
    .read_packets(&identity, &mut opener, &mut Idle);
    fs::remove_dir_all(&dir).unwrap();
    got
}

#[test]
fn a_composite_device_under_a_layouts_product_id_completes_a_session() {
    let s = settings();
    let row = s.layouts[0];
    assert!(row.interface != s.interface && row.endpoint_out != s.endpoint_out);

    let plain = FakeUsb::new();
    plain.plug(s.device.vendor_id, s.device.product_id, 64);
    wire(&plain, &image());
    let expected = read(&plain, "plain").unwrap();
    assert!(plain.outs().iter().all(|(e, _)| *e == s.endpoint_out));

    let fake = FakeUsb::new();
    let others = vec![
        InterfaceLayout {
            number: 0,
            endpoints: vec![EndpointLayout {
                address: 0x01,
                kind: TransferKind::Interrupt,
            }],
        },
        InterfaceLayout {
            number: row.interface,
            endpoints: vec![
                bulk(row.endpoint_out),
                bulk(row.endpoint_in),
                bulk(row.observed_endpoint_in.unwrap()),
            ],
        },
        InterfaceLayout {
            number: 5,
            endpoints: vec![bulk(0x03), bulk(0x87)],
        },
    ];
    fake.plug_with_layout(s.device.vendor_id, row.product_id, 64, others);
    wire(&fake, &image());
    let got = read(&fake, "composite").unwrap();

    assert_eq!(got.image, expected.image);
    assert_eq!(got.sha256, expected.sha256);
    assert!(!fake.outs().is_empty());
    assert!(fake.outs().iter().all(|(e, _)| *e == row.endpoint_out));
    assert!(fake
        .in_transfers()
        .iter()
        .all(|e| *e == row.endpoint_in || Some(*e) == row.observed_endpoint_in));
    assert!(!fake.claimed().is_empty());
    assert!(fake.claimed().iter().all(|(_, i)| *i == row.interface));
    assert_eq!(fake.resets(), 0);
}

#[test]
fn a_device_with_an_unknown_layout_is_refused_before_any_frame() {
    let s = settings();
    let row = s.layouts[0];

    // a missing endpoint under the layouts product id
    let fake = FakeUsb::new();
    fake.plug_with_layout(
        s.device.vendor_id,
        row.product_id,
        64,
        vec![InterfaceLayout {
            number: row.interface,
            endpoints: vec![bulk(row.endpoint_out)],
        }],
    );
    wire(&fake, &image());
    let e = read(&fake, "missing").unwrap_err();
    assert!(
        matches!(e, DriverError::Io(IoError::UsbLayoutMismatch { .. })),
        "{e:?}"
    );
    assert!(e.to_string().contains("usb-layout-mismatch"), "{e}");
    assert!(fake.outs().is_empty());
    assert!(fake.claimed().is_empty());
    assert_eq!(fake.resets(), 0);

    // a product id of the vendor id without a row
    let fake = FakeUsb::new();
    fake.plug(s.device.vendor_id, 0x7777, 64);
    wire(&fake, &image());
    let e = read(&fake, "unknown").unwrap_err();
    assert!(
        matches!(e, DriverError::Io(IoError::UsbLayoutMismatch { .. })),
        "{e:?}"
    );
    assert!(fake.opened().is_empty());
    assert!(fake.outs().is_empty());
    assert!(fake.claimed().is_empty());
    assert_eq!(fake.resets(), 0);
}
