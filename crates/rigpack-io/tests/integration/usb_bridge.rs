//! toyclone's stream protocol over a fake USB bridge (SPEC R10, R11, R16; ADR 0015), through the one session loop:
//! the packet-to-stream adapter over `UsbPacketTransport` over the fake backend. Test-only bridge code maps the line
//! settings to toyclone's made-up vendor requests; the fake bridge carries toyclone's fake radio and puts the made-up
//! IN header in front of each packet. A second case maps the line setting to a request toyclone's table does not list:
//! the gate refuses it before anything reaches the device.
//! Run with `cargo test -p rigpack-io --features integration,usb`.

#![cfg(feature = "usb")]

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use rigpack_io::usb::fake::{FakeUsb, InStep};
use rigpack_io::usb::{PlainUsb, UsbAdapter, UsbOperation};
use rigpack_io::{
    run_session, Clock, Control, DriverError, PacketOpener, PacketStream, SessionEnd, SessionPath,
    StreamLink, Transcript,
};
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_proto::{
    DriverPack, GatePack, GatePath, Millis, Outcome, Protocol, Refusal, UsbSettings, VendorRequest,
};

use super::doubles::{tc_bridge_line, tc_bridge_modem, TC_BRIDGE_HEADER, TC_BRIDGE_UNLISTED};
use super::root;

struct NoSleep;

impl Clock for NoSleep {
    fn sleep(&mut self, _ms: Millis) {}
}

/// The test-only bridge code of the toy bridge.
struct ToyBridge {
    unlisted: bool,
}

impl UsbAdapter for ToyBridge {
    fn setup(&self, settings: &UsbSettings) -> Vec<UsbOperation> {
        vec![UsbOperation::ClaimInterface(settings.interface)]
    }
    fn operation(&self, control: &Control) -> rigpack_io::Result<UsbOperation> {
        PlainUsb.operation(control)
    }
    fn vendor_requests(&self, control: &Control) -> rigpack_io::Result<Vec<VendorRequest>> {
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

fn usb() -> UsbSettings {
    let v: serde_json::Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
    Protocol::from_value(&v).unwrap().usb().unwrap().clone()
}

/// The recorded serial success scenario: its backup session, and the image its radio holds.
fn recorded() -> (Transcript, Vec<u8>) {
    let doc: serde_json::Value = serde_json::from_slice(
        &fs::read(root().join("toyclone/driver/success/01-backup.json")).unwrap(),
    )
    .unwrap();
    let held = fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap();
    (Transcript::from_json(&doc).unwrap(), held)
}

fn read(link: &mut StreamLink<'_>, image: &[u8]) -> Result<SessionEnd, DriverError> {
    let id = TcGate::identity(image).unwrap();
    let mut m = TcGate::read_machine(&id).unwrap();
    run_session::<TcGate>("read", SessionPath::Read, &id, &mut *m, link, &mut NoSleep)
}

/// A fake bus with the toy bridge in front of toyclone's fake radio holding `held`.
fn bridge(held: Vec<u8>) -> FakeUsb {
    let s = usb();
    let fake = FakeUsb::new();
    fake.plug(s.device.vendor_id, s.device.product_id, 64);
    let radio = Rc::new(RefCell::new(FakeRadio::new(held)));
    let room = s.in_buffer_size - s.in_header_bytes;
    fake.respond_with_steps(move |out| {
        let answer = radio.borrow_mut().answer(out).unwrap_or_default();
        answer
            .chunks(room)
            .map(|c| InStep::Packet([&TC_BRIDGE_HEADER[..], c].concat()))
            .collect()
    });
    fake
}

fn read_over_bridge(
    fake: &FakeUsb,
    image: &[u8],
    unlisted: bool,
) -> Result<SessionEnd, DriverError> {
    let s = usb();
    let mut t = fake
        .opener(s.clone(), Box::new(NoSleep))
        .with_adapter(ToyBridge { unlisted })
        .open()
        .unwrap();
    let mut stream = PacketStream::new(&mut *t, &s);
    let mut link = StreamLink::new(&mut stream);
    read(&mut link, image)
}

#[test]
fn toyclone_reads_over_the_fake_usb_bridge_like_the_recorded_serial_session() {
    let (transcript, held) = recorded();
    let mut serial = transcript.stream_fake();
    let recorded_end = read(&mut StreamLink::new(&mut serial), &held).unwrap();
    assert_eq!(recorded_end.outcome, Ok(Outcome::Image(held.clone())));
    let fake = bridge(held.clone());
    let end = read_over_bridge(&fake, &held, false).unwrap();
    assert_eq!(
        end.outcome, recorded_end.outcome,
        "the same image as the serial recording"
    );
    assert_eq!(end.frames, recorded_end.frames);
    let line = rigpack_pack_toyclone::proto::protocol()
        .transport
        .clone()
        .unwrap();
    assert_eq!(
        fake.controls(),
        tc_bridge_line(&line),
        "the gated line-setting requests, in order"
    );
    assert_eq!(fake.control_entries(), ["tc_bridge_rate", "tc_bridge_line"]);
    let sent: Vec<Vec<u8>> = fake.outs().into_iter().map(|(_, d)| d).collect();
    let recorded_sends: Vec<Vec<u8>> = transcript
        .events
        .iter()
        .filter_map(|e| match e {
            rigpack_io::Event::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        sent, recorded_sends,
        "the same frames as the serial recording"
    );
}

#[test]
fn an_unlisted_bridge_request_never_reaches_the_fake_usb_device() {
    let (_, held) = recorded();
    let fake = bridge(held.clone());
    let e = read_over_bridge(&fake, &held, true).unwrap_err();
    assert_eq!(e.code(), "gate-refused");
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
    assert!(fake.controls().is_empty(), "no control transfer");
    assert!(fake.outs().is_empty(), "no frame of the session");
}
