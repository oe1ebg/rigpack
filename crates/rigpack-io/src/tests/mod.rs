//! Unit tests of rigpack-io. Data-free: transcripts are written inline, the serial port is a test double.

use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{protocol, IMAGE_LENGTH};
use rigpack_proto::{Gate, GatePath, GatedFrame, Parity, Session, TransportSettings};

use crate::{Event, Kind, Transcript};

mod backup_dir;
pub(crate) mod bench;
mod ble;
mod capture;
mod capture_import;
mod declaration_hooks;
mod declaration_hooks_packets;
mod device_info;
pub(crate) mod doubles;
mod driver;
mod fake;
mod generated;
mod generated_driver;
mod generation;
mod hex;
mod owned_hook;
mod packet_stream;
pub(crate) mod pcapng;
mod purge;
mod report;
mod secret_redaction;
mod serial;
mod transcript;
#[cfg(feature = "usb")]
mod usb;
#[cfg(feature = "usb")]
mod usb_layout;
mod variant;
mod wire_log;

/// A frame the toyclone read gate admits (the ident request).
pub(crate) fn ident() -> GatedFrame {
    frame(&[0x54, 0x43, 0x3f, 0x0d, 0x0a])
}

/// A frame the toyclone read gate admits: block read at address 0 (the second one of the clone read).
pub(crate) fn block0() -> GatedFrame {
    frame(&[0x52, 0x00, 0x00, 0x01, 0x00, 0x53])
}

pub(crate) fn frame(bytes: &[u8]) -> GatedFrame {
    let size = protocol().block_plan().unwrap().image_size as u64;
    let bounds = [(IMAGE_LENGTH, size)];
    Gate::<TcGate>::new(
        GatePath::Read,
        &Session {
            bounds: &bounds,
            ..Session::default()
        },
    )
    .unwrap()
    .check(bytes)
    .unwrap()
}

pub(crate) fn settings() -> TransportSettings {
    TransportSettings {
        rate: 9600,
        data_bits: 8,
        parity: Parity::Even,
        stop_bits: 2,
        inter_frame_ms: 0,
    }
}

/// ident request, a two-part answer, a block request, a one-part answer.
pub(crate) fn script(kind: Kind) -> Transcript {
    Transcript::new(
        kind,
        vec![
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Recv {
                at: 5,
                bytes: vec![1, 2, 3],
            },
            Event::Recv {
                at: 9,
                bytes: vec![4, 5],
            },
            Event::Send(vec![0x52, 0x00, 0x00, 0x01, 0x00, 0x53]),
            Event::Recv {
                at: 20,
                bytes: vec![6, 7, 8, 9],
            },
        ],
    )
}

/// The system backend maps a permission refusal of the open and of the claim to its own error (read from the source,
/// as below).
#[test]
fn the_system_usb_backend_maps_a_denied_access() {
    let source = include_str!("../usb/nusb_backend.rs");
    assert!(source.contains("ErrorKind::PermissionDenied => IoError::UsbPermissionDenied"));
    assert!(source.contains("map_access(\"open\", e)"));
    assert!(source.contains("_ => map_access(\"claim interface\", e)"));
}

/// The system backend maps an unsupported reset or configuration to its own error, and picks the Windows limits by
/// the build target alone (read from the source, as below).
#[test]
fn the_system_usb_backend_maps_an_unsupported_device_control() {
    let source = include_str!("../usb/nusb_backend.rs");
    assert!(source.contains("ErrorKind::Unsupported => IoError::UsbControlUnsupported"));
    assert!(source.contains("map_control(DeviceControl::SetConfiguration, e)"));
    assert!(source.contains("map_control(DeviceControl::Reset, e)"));
    let limits = source
        .split_once("fn control_limits")
        .and_then(|(_, rest)| rest.split_once("fn list"))
        .expect("the backend reports its limits")
        .0;
    assert!(limits.contains("cfg!(target_os = \"windows\")"));
    assert!(limits.contains("ControlLimits::WINDOWS") && limits.contains("ControlLimits::NONE"));
    assert!(!limits.contains("env::") && !limits.contains("self."));
}

/// Nothing in rigpack detaches an operating-system driver from a USB interface: the system backend never calls a
/// detach function of the USB crate (the source is read at compile time, so this runs without the `usb` feature).
#[test]
fn the_system_usb_backend_never_detaches_a_driver() {
    let source = include_str!("../usb/nusb_backend.rs");
    assert!(
        source.contains("claim_interface"),
        "the plain claim is used"
    );
    assert!(
        !source.to_lowercase().contains("detach"),
        "the system backend must not call any detach function"
    );
    assert!(source.contains("ErrorKind::Busy => IoError::InterfaceHeld"));
    assert!(source.contains("ErrorKind::Unsupported => IoError::UsbDriverMissing"));
    // the device trait has no such operation either
    let device_trait = include_str!("../usb/mod.rs");
    assert!(!device_trait.to_lowercase().contains("fn detach"));
}
