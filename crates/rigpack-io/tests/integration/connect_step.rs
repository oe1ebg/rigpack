//! The connect step and the discard window of the prepared read (SPEC R8.10, R8.12; schema 1.3.0), over the fake USB
//! device through the one session loop. The pack is toyclone with a prepared read that declares a connect step: its
//! ident request is the connect frame, which toyclone's read allowlist admits, and toyclone's fake radio answers it.
//! Stale bytes sit in the receive buffer when the line opens. The fake device refuses the purge control, so a window
//! that works here drains with receives only.
//! Run with `cargo test -p rigpack-io --features integration,usb`.

#![cfg(feature = "usb")]

use std::cell::RefCell;
use std::fs;
use std::rc::Rc;

use serde_json::{json, Value};

use rigpack_io::usb::fake::{FakeUsb, InStep};
use rigpack_io::usb::{PlainUsb, UsbAdapter, UsbOperation};
use rigpack_io::{
    run_session, Clock, Control, PacketOpener, PacketStream, SessionEnd, SessionPath, StreamLink,
};
use rigpack_pack_toyclone::fake_radio::FakeRadio;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::TcPrepared;
use rigpack_proto::{
    AnswerError, DriverPack, GatePack, Machine, Millis, Outcome, PreparedHooks, PreparedRead,
    Protocol, Reason, UsbSettings, VendorRequest,
};

use super::doubles::{tc_bridge_line, tc_bridge_modem, TC_BRIDGE_HEADER};
use super::root;

const CONNECT: &[u8] = b"TC?\r\n";
const STALE: &[u8] = b"TCOLD\r\n";

struct NoSleep;

impl Clock for NoSleep {
    fn sleep(&mut self, _ms: Millis) {}
}

struct ToyBridge;

impl UsbAdapter for ToyBridge {
    fn setup(&self, settings: &UsbSettings) -> Vec<UsbOperation> {
        vec![UsbOperation::ClaimInterface(settings.interface)]
    }
    fn operation(&self, control: &Control) -> rigpack_io::Result<UsbOperation> {
        PlainUsb.operation(control)
    }
    fn vendor_requests(&self, control: &Control) -> rigpack_io::Result<Vec<VendorRequest>> {
        Ok(match control {
            Control::Line(line) => tc_bridge_line(line),
            Control::ModemLines { dtr, rts } => vec![tc_bridge_modem(*dtr, *rts)],
            _ => Vec::new(),
        })
    }
}

/// The hooks of toyclone's prepared read, with the connect frame of the declaration when `connect` is set.
struct Hooks {
    connect: bool,
}

impl PreparedHooks for Hooks {
    fn prepare_frame(&self) -> Vec<u8> {
        TcPrepared.prepare_frame()
    }
    fn prepare_answer(&self, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.prepare_answer(frame)
    }
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8> {
        TcPrepared.block_frame(address, length)
    }
    fn block_answer(&self, a: u32, l: usize, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcPrepared.block_answer(a, l, frame)
    }
    fn connect_frame(&self) -> Option<Vec<u8>> {
        self.connect.then(|| CONNECT.to_vec())
    }
    fn connect_answer(&self, frame: &[u8]) -> Result<(), AnswerError> {
        if frame.starts_with(b"TCOK") {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }
}

/// toyclone's dictionary at schema 1.3.0 with the given members in its prepared read.
fn protocol(members: Value) -> Protocol {
    let mut v: Value = serde_json::from_str(TcGate::PROTOCOL).unwrap();
    v["schema_version"] = json!("1.3.0");
    v["prepared_read"]
        .as_object_mut()
        .unwrap()
        .extend(members.as_object().unwrap().clone());
    Protocol::from_value(&v).unwrap()
}

fn usb() -> UsbSettings {
    protocol(json!({})).usb().unwrap().clone()
}

fn held() -> Vec<u8> {
    fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap()
}

/// What the fake radio does with the connect frame.
#[derive(Clone, Copy, PartialEq)]
enum Connect {
    Answered,
    Refused,
    Silent,
}

/// A fake bus with toyclone's fake radio behind the toy bridge; `stale` is in the receive buffer at open.
fn bus(connect: Connect, stale: bool) -> FakeUsb {
    let s = usb();
    let fake = FakeUsb::new();
    fake.plug(s.device.vendor_id, s.device.product_id, 64);
    let radio = Rc::new(RefCell::new(FakeRadio::new(held())));
    let room = s.in_buffer_size - s.in_header_bytes;
    fake.respond_with_steps(move |out| {
        let answer = match (out == CONNECT, connect) {
            (true, Connect::Silent) => return Vec::new(),
            (true, Connect::Refused) => b"TCNO\r\n".to_vec(),
            _ => radio.borrow_mut().answer(out).unwrap_or_default(),
        };
        answer
            .chunks(room)
            .map(|c| InStep::Packet([&TC_BRIDGE_HEADER[..], c].concat()))
            .collect()
    });
    if stale {
        fake.push_in(InStep::Packet([&TC_BRIDGE_HEADER[..], STALE].concat()));
    }
    fake
}

/// One prepared read over the fake bus with the declaration `members`.
fn read(fake: &FakeUsb, members: Value, connect: bool) -> SessionEnd {
    let declaration = protocol(members);
    let machine = PreparedRead::read(&declaration, Hooks { connect }).unwrap();
    let mut machine: Box<dyn Machine> = Box::new(machine);
    let s = usb();
    let mut t = fake
        .opener(s.clone(), Box::new(NoSleep))
        .with_adapter(ToyBridge)
        .open()
        .unwrap();
    let mut stream = PacketStream::new(&mut *t, &s);
    let mut link = StreamLink::new(&mut stream);
    let id = TcGate::identity(&held()).unwrap();
    run_session::<TcGate>(
        "read",
        SessionPath::Read,
        &id,
        &mut *machine,
        &mut link,
        &mut NoSleep,
    )
    .unwrap()
}

/// The frames the device received, without zero-length packets.
fn frames(fake: &FakeUsb) -> Vec<Vec<u8>> {
    fake.outs()
        .into_iter()
        .map(|(_, d)| d)
        .filter(|d| !d.is_empty())
        .collect()
}

#[test]
fn an_accepted_connect_answer_comes_before_the_prepare_frame_and_is_sent_once() {
    let fake = bus(Connect::Answered, false);
    let end = read(&fake, json!({"connect_step": "ident"}), true);
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    let sent = frames(&fake);
    assert_eq!(sent[0], CONNECT);
    assert_eq!(sent[1], b"TCPREP?\r\n");
    assert_eq!(sent.iter().filter(|f| *f == CONNECT).count(), 1);
}

#[test]
fn a_refused_connect_answer_ends_the_run_with_one_frame_and_no_leave() {
    let fake = bus(Connect::Refused, false);
    let end = read(&fake, json!({"connect_step": "ident"}), true);
    let failure = end.outcome.unwrap_err();
    assert_eq!(
        (failure.reason, failure.step.as_str()),
        (Reason::UnexpectedAnswer, "ident")
    );
    assert_eq!(frames(&fake), vec![CONNECT.to_vec()]);
    assert_eq!(end.frames, 1);
    assert!(end.leave.is_none());
}

#[test]
fn a_lost_connect_answer_is_a_timeout_at_the_connect_step_with_one_frame() {
    let fake = bus(Connect::Silent, false);
    let end = read(&fake, json!({"connect_step": "ident"}), true);
    let failure = end.outcome.unwrap_err();
    assert_eq!(
        (failure.reason, failure.step.as_str()),
        (Reason::Timeout, "ident")
    );
    assert_eq!(frames(&fake), vec![CONNECT.to_vec()]);
    assert!(end.leave.is_none());
}

#[test]
fn stale_bytes_without_a_discard_window_are_taken_as_the_connect_answer() {
    let fake = bus(Connect::Answered, true);
    let end = read(&fake, json!({"connect_step": "ident"}), true);
    let failure = end.outcome.unwrap_err();
    assert_eq!(failure.step, "ident");
    assert_eq!(frames(&fake), vec![CONNECT.to_vec()]);
}

#[test]
fn a_discard_window_drops_stale_bytes_over_the_usb_packet_link_without_a_purge() {
    let fake = bus(Connect::Answered, true);
    let end = read(
        &fake,
        json!({"connect_step": "ident", "discard_ms": 50}),
        true,
    );
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert_eq!(end.discarded.concat(), STALE);
    // the window is the receives only: the device saw the line settings and no other control
    assert_eq!(fake.control_entries(), ["tc_bridge_rate", "tc_bridge_line"]);
    let sent = frames(&fake);
    assert_eq!(sent[0], CONNECT);
    assert_eq!(sent.iter().filter(|f| *f == CONNECT).count(), 1);
}

#[test]
fn a_discard_window_without_a_connect_step_comes_before_the_prepare_frame() {
    let fake = bus(Connect::Answered, true);
    let end = read(&fake, json!({"discard_ms": 50}), false);
    assert_eq!(end.outcome, Ok(Outcome::Image(held())));
    assert_eq!(end.discarded.concat(), STALE);
    assert_eq!(frames(&fake)[0], b"TCPREP?\r\n");
}
