//! The driver's check of a request-driven write (SPEC G3, R10, R16; schema 0.3.15, P26, ADR 0026 option 2), with
//! the toypacket pack and no data files.
//!
//! * The session core driven by hand with a scripted machine and a gate that counts its calls: a served frame is
//!   gated and sent only when it is the approved image's slice of a request the session received; a frame one byte
//!   off, at another address, of another count or for a request outside the image is refused with
//!   `served-bytes-differ` before the gate, and nothing of its batch reaches the link. In a request-driven write a
//!   plain frame is refused unless the read path admits it (a control frame). A checked frame that the gate refuses
//!   ends with `gate-refused`.
//! * Whole writes over a packet link to the toypacket fake radio that asks in its own order and size: the backup is
//!   saved before the first write-path frame, the read-back runs after the write session and compares, a radio that
//!   commits another byte ends with `readback-mismatch`, a dry run opens nothing.

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use rigpack_pack_toypacket::fake_radio::{FakeRadio, Reply, Who};
use rigpack_pack_toypacket::proto::{announce_message, cmd, message, mode};
use rigpack_pack_toypacket::{image as tp_image, tp_codec, TpGate};
use rigpack_proto::{
    Action, DriverPack, GatePath, GatedFrame, Identity, Machine, Millis, Outcome, Served,
};
use serde_json::{json, Value};

use super::exchange::{Exchange, GateFn, Held, PathGate, Setup};
use super::served::{differ, ServedCheck, Serving};
use super::step::{Core, Event, Output, Step};
use super::{run_packets, Driver, DriverOptions, PackFns, Report, SessionEnd};
use crate::error::DriverError;
use crate::transport::{Control, PacketOpener, PacketTransport};
use crate::IoError;

// ------------------------------------------------------------------ images

fn doc(channel: &str, firmware: &str) -> Value {
    json!({
        "header": {"magic": "TPKT", "model_code": "TP1A", "firmware": firmware},
        "directory": [
            {"table": "channels", "flags": 0, "record_size": 16},
            {"table": "zones", "flags": 0, "record_size": 20},
            {"table": "settings", "flags": 0, "record_size": 12}],
        "channels": [
            {"freq_khz": 446006, "name": "Home", "mode": "NFM", "power": 2, "dwell_ms": 300},
            {"freq_khz": 145500, "name": "Rel", "mode": "FM", "power": 1, "dwell_ms": 0},
            {"freq_khz": 433500, "name": channel, "mode": 7, "power": 3, "dwell_ms": 5000},
            {"freq_khz": 118250, "name": "Air", "mode": "AM", "power": 0, "dwell_ms": 120}],
        "zones": [
            {"name": "Local", "members": 3, "first_channel": 0, "locked": false, "depth": 2},
            {"name": "Far", "members": 1, "first_channel": 3, "locked": true, "depth": 8}],
        "settings": {"pin": 7316, "volume": 11, "language": "de", "label": "Base"},
    })
}

/// What a radio of the request-driven identity holds before the write.
fn held() -> Vec<u8> {
    tp_image::encode(&tp_codec(), &doc("Dor1", "RQ-1.0")).unwrap()
}

/// The image to write: another name in channel 2.
fn edited() -> Vec<u8> {
    tp_image::encode(&tp_codec(), &doc("Xyz9", "RQ-1.0")).unwrap()
}

/// The request-driven identity (TP1A with the made-up firmware RQ-1.0).
fn rq() -> Identity {
    TpGate::identity(&held()).unwrap()
}

/// A host-driven identity of the same model.
fn plain_identity() -> Identity {
    Identity {
        firmware: "1.01".into(),
        ..rq()
    }
}

/// The first and the last byte that differ between the held and the edited image.
fn changed() -> (usize, usize) {
    let (a, b) = (held(), edited());
    let d: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    (d[0], *d.last().unwrap())
}

fn request(address: u16, count: u16) -> Vec<u8> {
    message(cmd::REQUEST, mode::NORMAL, address, count, &[])
}

fn data(address: u16, count: u16, bytes: &[u8]) -> Vec<u8> {
    message(cmd::WRITE, mode::NORMAL, address, count, bytes)
}

/// The data frame of the approved (edited) image for a request.
fn slice(address: u16, count: u16) -> Vec<u8> {
    let e = edited();
    data(
        address,
        count,
        &e[address as usize..(address + count) as usize],
    )
}

fn serve(address: u16, count: u16, frame: Vec<u8>) -> Action {
    Action::Serve(Served {
        request: request(address, count),
        frame,
    })
}

/// A control frame of the write: the plain leave, which the read path admits.
fn leave() -> Vec<u8> {
    message(cmd::LEAVE, mode::NORMAL, 0, 0, &[])
}

// ------------------------------------------------------------------ the session core by hand

/// A machine that answers each call with the next scripted batch.
struct Scripted(VecDeque<Vec<Action>>);

impl Scripted {
    fn new(batches: Vec<Vec<Action>>) -> Scripted {
        Scripted(batches.into())
    }

    fn next(&mut self) -> Vec<Action> {
        self.0.pop_front().unwrap_or_default()
    }
}

impl Machine for Scripted {
    fn start(&mut self, _: Millis) -> Vec<Action> {
        self.next()
    }
    fn feed(&mut self, _: &[u8], _: Millis) -> Vec<Action> {
        self.next()
    }
    fn tick(&mut self, _: Millis) -> Vec<Action> {
        self.next()
    }
    fn disconnected(&mut self) -> Vec<Action> {
        vec![serve(0, 1, slice(0, 1))]
    }
}

/// The gate of a path that counts the frames (`Send`) it was asked about.
struct Counting {
    inner: GateFn,
    calls: Rc<Cell<usize>>,
}

impl PathGate for Counting {
    fn actions(
        &self,
        actions: Vec<Action>,
    ) -> Result<Vec<rigpack_proto::GatedAction>, rigpack_proto::Refusal> {
        let frames = actions
            .iter()
            .filter(|a| matches!(a, Action::Send(_)))
            .count();
        self.calls.set(self.calls.get() + frames);
        self.inner.actions(actions)
    }

    fn vendor(
        &self,
        request: &rigpack_proto::VendorRequest,
    ) -> Result<rigpack_proto::GatedVendorRequest, rigpack_proto::Refusal> {
        self.inner.vendor(request)
    }
}

/// What a hand-driven session did.
struct Ran {
    end: Result<SessionEnd, DriverError>,
    sent: Vec<Vec<u8>>,
    gate_calls: usize,
}

fn pack() -> PackFns {
    Driver::<TpGate>::fns()
}

fn check(identity: &Identity, serving: Serving) -> Option<ServedCheck> {
    ServedCheck::of(&pack(), identity, serving).unwrap()
}

fn approved_check() -> Option<ServedCheck> {
    check(&rq(), Serving::Write(Some(edited())))
}

/// Run `batches` on one session of `path` for `identity`, with `served` as its check; each receive gets the next of
/// `radio` (a timeout when none is left).
fn run_on(
    path: GatePath,
    identity: Identity,
    served: Option<ServedCheck>,
    batches: Vec<Vec<Action>>,
    radio: Vec<Vec<u8>>,
) -> Ran {
    let calls = Rc::new(Cell::new(0));
    let gate = Counting {
        inner: (pack().gate)(path, &identity, &[]).unwrap(),
        calls: calls.clone(),
    };
    let mut machine = Scripted::new(batches);
    let mut radio: VecDeque<Vec<u8>> = radio.into();
    let digest = match path {
        GatePath::Read => String::new(),
        GatePath::Write => "unused".to_string(),
    };
    let exchange = Exchange::new(Setup {
        pack: pack(),
        name: "write",
        path,
        digest,
        identity,
        machine: Held::Lent(&mut machine),
        gate: Box::new(gate),
        rates: Vec::new(),
        probe: false,
        served,
        subscribe: false,
        unlock: None,
    });
    let mut core = Core::new(Box::new(exchange));
    let mut sent = Vec::new();
    let mut now = 0;
    let mut output = core.start();
    let end = loop {
        let step = match output {
            Output::Step(step) => step,
            Output::End(end) => break end,
        };
        now += 1;
        output = core.step(match step {
            Step::Clock => Event::Tick { now },
            Step::Send { frame, .. } => {
                sent.push(frame.bytes().to_vec());
                Event::Sent { now }
            }
            Step::Receive { .. } => match radio.pop_front() {
                Some(bytes) => Event::Received { bytes, now },
                None => Event::Failed(IoError::Timeout),
            },
            Step::Progress(_) => Event::Noted,
            other => panic!("unexpected step {other:?}"),
        });
    };
    Ran {
        end,
        sent,
        gate_calls: calls.get(),
    }
}

/// A request-driven write session with the approved image: the radio asks `asks` in turn, the machine answers each
/// with the matching batch of `serves`, then ends.
fn write_run(asks: &[(u16, u16)], serves: Vec<Action>) -> Ran {
    let mut batches = vec![vec![Action::Wait(10)]];
    batches.extend(serves.into_iter().map(|s| vec![s, Action::Wait(10)]));
    batches.push(vec![Action::Done(Outcome::Completed)]);
    let mut radio = Vec::new();
    for &(a, n) in asks {
        radio.push(request(a, n));
    }
    // the acknowledgement of the last served frame ends the script
    radio.push(vec![0xAC]);
    run_on(GatePath::Write, rq(), approved_check(), batches, radio)
}

fn refusal(ran: &Ran) -> (usize, String, String) {
    match ran.end.as_ref().unwrap_err() {
        DriverError::ServedBytesDiffer {
            offset,
            region,
            detail,
        } => (*offset, region.clone(), detail.clone()),
        other => panic!("not served-bytes-differ: {other:?}"),
    }
}

/// The region key of the toypacket layout that holds `offset`.
fn region_at(offset: usize) -> String {
    match differ((pack().regions)(&rq()), offset, String::new()) {
        DriverError::ServedBytesDiffer { region, .. } => region,
        _ => unreachable!(),
    }
}

#[test]
fn only_a_write_session_of_the_declared_identity_has_the_check() {
    assert!(check(&rq(), Serving::Off).is_none());
    assert!(check(&plain_identity(), Serving::Write(Some(edited()))).is_none());
    assert!(check(&rq(), Serving::Write(None)).is_some());
    assert!(approved_check().is_some());
    // the read-path gate that tells control frames is built from the pack: its error is a `pack` error
    let mut broken = pack();
    broken.gate = |_, _, _| {
        Err(rigpack_proto::ProtoError::Spec {
            step: "gate".into(),
            message: "broken".into(),
        })
    };
    let e = ServedCheck::of(&broken, &rq(), Serving::Write(None))
        .err()
        .unwrap();
    assert_eq!(e.code(), "pack");
}

#[test]
fn slices_in_the_radios_order_and_size_and_a_repeat_are_checked_gated_and_sent() {
    let (lo, hi) = changed();
    let (lo, hi) = (lo as u16, hi as u16);
    let asks = [(hi, 1), (lo, hi - lo + 1), (lo, hi - lo + 1), (0, 3)];
    let serves: Vec<Action> = asks
        .iter()
        .map(|&(a, n)| serve(a, n, slice(a, n)))
        .collect();
    let ran = write_run(&asks, serves);
    let end = ran.end.unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Completed));
    let want: Vec<Vec<u8>> = asks.iter().map(|&(a, n)| slice(a, n)).collect();
    assert_eq!(
        ran.sent, want,
        "exactly the requested slices, in the radio's order"
    );
    assert_eq!(ran.sent[1], ran.sent[2], "the repeat is served again");
    assert_eq!(
        ran.gate_calls, 4,
        "every checked frame still goes through the gate"
    );
}

#[test]
fn a_payload_one_byte_off_is_refused_before_the_gate_and_never_sent() {
    // in the header region, after a frame that was checked and sent
    let mut bytes = edited()[0..8].to_vec();
    bytes[5] ^= 0x01;
    let ran = write_run(
        &[(60, 2), (0, 8)],
        vec![serve(60, 2, slice(60, 2)), serve(0, 8, data(0, 8, &bytes))],
    );
    let (offset, region, detail) = refusal(&ran);
    assert_eq!(offset, 5, "the offset of the differing byte");
    assert_eq!(region, region_at(5));
    assert_ne!(region, "image", "a region of the layout holds the header");
    assert!(detail.contains("payload"), "{detail}");
    assert_eq!(
        ran.gate_calls, 1,
        "the gate was not consulted for the frame"
    );
    assert_eq!(
        ran.sent,
        vec![slice(60, 2)],
        "the transport got nothing of it"
    );

    // in the changed bytes, outside every region of the layout
    let (lo, _) = changed();
    let mut bytes = edited()[lo..lo + 4].to_vec();
    bytes[2] ^= 0x01;
    let at = lo as u16;
    let ran = write_run(&[(at, 4)], vec![serve(at, 4, data(at, 4, &bytes))]);
    let (offset, region, _) = refusal(&ran);
    assert_eq!(offset, lo + 2);
    assert_eq!(region, region_at(lo + 2));
    assert_eq!(ran.gate_calls, 0);
    assert!(ran.sent.is_empty());
}

#[test]
fn a_frame_at_another_address_or_of_another_count_is_refused() {
    let ran = write_run(&[(60, 4)], vec![serve(60, 4, slice(61, 4))]);
    let (offset, _, detail) = refusal(&ran);
    assert_eq!(offset, 60);
    assert!(detail.contains("address"), "{detail}");
    assert!(ran.sent.is_empty());
    assert_eq!(ran.gate_calls, 0);

    let ran = write_run(&[(60, 4)], vec![serve(60, 4, slice(60, 3))]);
    let (offset, _, detail) = refusal(&ran);
    assert_eq!(offset, 60);
    assert!(detail.contains("count"), "{detail}");
    assert!(ran.sent.is_empty());
    assert_eq!(ran.gate_calls, 0);
}

#[test]
fn a_request_outside_the_image_is_refused_before_anything_is_sent_for_it() {
    let len = edited().len() as u16;
    // the machine could not serve: its frame is empty
    let ran = write_run(&[(len - 2, 10)], vec![serve(len - 2, 10, Vec::new())]);
    let (offset, region, detail) = refusal(&ran);
    assert_eq!(
        offset,
        usize::from(len),
        "the first byte that is not in the image"
    );
    assert_eq!(region, "image");
    assert!(detail.contains("not inside the image"), "{detail}");
    assert!(ran.sent.is_empty());
    assert_eq!(ran.gate_calls, 0);

    let ran = write_run(&[(len + 5, 1)], vec![serve(len + 5, 1, Vec::new())]);
    assert_eq!(refusal(&ran).0, usize::from(len) + 5);
    assert!(ran.sent.is_empty());

    // a served frame for zero bytes
    let ran = write_run(&[(7, 0)], vec![serve(7, 0, data(7, 0, &[]))]);
    assert_eq!(refusal(&ran).0, 7);
    assert!(ran.sent.is_empty());
}

#[test]
fn a_frame_for_a_request_the_session_did_not_receive_is_refused() {
    // the radio asked for 60/4, the machine answers 64/4
    let ran = write_run(&[(60, 4)], vec![serve(64, 4, slice(64, 4))]);
    let (offset, _, detail) = refusal(&ran);
    assert_eq!(offset, 0);
    assert!(detail.contains("not received"), "{detail}");
    assert!(ran.sent.is_empty());

    // an empty request is never received
    let ran = write_run(
        &[(60, 4)],
        vec![Action::Serve(Served {
            request: Vec::new(),
            frame: slice(60, 4),
        })],
    );
    assert!(refusal(&ran).2.contains("not received"));

    // what the radio sent does not decode as a request
    let junk = vec![1, 2, 3];
    let ran = run_on(
        GatePath::Write,
        rq(),
        approved_check(),
        vec![
            vec![Action::Wait(10)],
            vec![
                Action::Serve(Served {
                    request: junk.clone(),
                    frame: slice(60, 4),
                }),
                Action::Wait(10),
            ],
        ],
        vec![junk],
    );
    assert!(refusal(&ran).2.contains("does not decode"));
    assert!(ran.sent.is_empty());
}

#[test]
fn a_frame_that_is_no_data_frame_is_refused() {
    let ran = write_run(&[(60, 4)], vec![serve(60, 4, request(60, 4))]);
    let (offset, _, detail) = refusal(&ran);
    assert_eq!(offset, 60);
    assert!(detail.contains("no data frame"), "{detail}");
    assert!(ran.sent.is_empty());
}

#[test]
fn a_session_without_an_approved_image_refuses_every_served_frame() {
    let ran = run_on(
        GatePath::Write,
        rq(),
        check(&rq(), Serving::Write(None)),
        vec![
            vec![Action::Wait(10)],
            vec![serve(60, 4, slice(60, 4)), Action::Wait(10)],
        ],
        vec![request(60, 4)],
    );
    let (offset, _, detail) = refusal(&ran);
    assert_eq!(offset, 60);
    assert!(detail.contains("no approved image"), "{detail}");
    assert!(ran.sent.is_empty());
    assert_eq!(ran.gate_calls, 0);
}

#[test]
fn a_served_frame_outside_a_request_driven_write_is_refused() {
    for path in [GatePath::Write, GatePath::Read] {
        let ran = run_on(
            path,
            plain_identity(),
            None,
            vec![vec![serve(60, 4, slice(60, 4)), Action::Wait(10)]],
            vec![],
        );
        let (offset, region, detail) = refusal(&ran);
        assert_eq!((offset, region.as_str()), (0, "image"));
        assert!(
            detail.contains("outside a request-driven write"),
            "{detail}"
        );
        assert!(ran.sent.is_empty());
        assert_eq!(ran.gate_calls, 0);
    }
}

#[test]
fn a_control_frame_passes_on_to_the_gate_and_is_sent() {
    let ran = run_on(
        GatePath::Write,
        rq(),
        approved_check(),
        vec![
            vec![Action::Send(leave()), Action::Wait(10)],
            vec![Action::Done(Outcome::Completed)],
        ],
        vec![vec![0xAC]],
    );
    assert_eq!(ran.end.unwrap().outcome, Ok(Outcome::Completed));
    assert_eq!(ran.sent, vec![leave()]);
    assert_eq!(ran.gate_calls, 1);
}

/// A plain frame the write path admits but that is no control frame never reaches the gate: whether or not it decodes
/// as the declared data frame, and whatever its layout.
#[test]
fn a_plain_write_frame_is_refused_before_the_gate_whatever_its_layout() {
    let write_gate = (pack().gate)(GatePath::Write, &rq(), &[]).unwrap();
    let decl = <TpGate as DriverPack>::request_write(&rq()).unwrap();
    // a write block of the approved bytes: the declared data layout
    let block = slice(60, 4);
    // the announce: another layout of the write set
    let announce = announce_message(100, 172);
    for (frame, decodes) in [(&block, true), (&announce, false)] {
        assert_eq!(decl.decode_data(frame).is_some(), decodes, "{frame:02x?}");
        assert!(
            write_gate
                .actions(vec![Action::Send(frame.clone())])
                .is_ok(),
            "the write path admits {frame:02x?}"
        );
        let ran = run_on(
            GatePath::Write,
            rq(),
            approved_check(),
            vec![vec![Action::Send(frame.clone()), Action::Wait(10)]],
            vec![],
        );
        let (offset, _, detail) = refusal(&ran);
        assert_eq!(offset, if decodes { 60 } else { 0 });
        assert!(detail.contains("no control frame"), "{detail}");
        assert_eq!(ran.gate_calls, 0, "the gate was not consulted");
        assert!(ran.sent.is_empty());
    }
}

/// The toypacket protocol with its request-driven write declared on the announce layout: the block-write frames are
/// of another layout than its data frame.
fn announce_decl(identity: &Identity) -> Option<rigpack_proto::RequestWrite> {
    static P: std::sync::OnceLock<rigpack_proto::Protocol> = std::sync::OnceLock::new();
    P.get_or_init(|| {
        let mut v = rigpack_pack_toypacket::tp_spec()
            .dictionary("protocol.json")
            .unwrap()
            .clone();
        v["request_write"][0]["data"] = json!({
            "layout": "tp_packet_announce",
            "address": "tp_announce_msg.transfer_length",
            "count": "tp_announce_msg.image_length"
        });
        v["request_write"][0]["payload_offset"] = json!(12);
        rigpack_proto::Protocol::from_value(&v).unwrap()
    })
    .request_write()
    .for_identity(identity)
}

/// The owner's condition: a plain frame that the block-write rule admits, of another layout than the declared data
/// frame, is refused before the gate.
#[test]
fn a_plain_block_write_of_another_layout_than_the_data_frame_is_refused_before_the_gate() {
    let mut pack = pack();
    pack.request_write = announce_decl;
    let decl = announce_decl(&rq()).unwrap();
    // two bytes: too short for the announce layout's fields
    let block = slice(60, 2);
    assert!(decl.decode_data(&block).is_none());
    let write_gate = (pack.gate)(GatePath::Write, &rq(), &[]).unwrap();
    assert!(write_gate
        .actions(vec![Action::Send(block.clone())])
        .is_ok());
    let served = ServedCheck::of(&pack, &rq(), Serving::Write(Some(edited()))).unwrap();
    let ran = run_on(
        GatePath::Write,
        rq(),
        served,
        vec![vec![Action::Send(block), Action::Wait(10)]],
        vec![],
    );
    let (offset, _, detail) = refusal(&ran);
    assert_eq!(offset, 0);
    assert!(detail.contains("no control frame"), "{detail}");
    assert_eq!(ran.gate_calls, 0, "the gate was not consulted");
    assert!(ran.sent.is_empty());
}

#[test]
fn a_checked_frame_the_gate_refuses_ends_with_gate_refused_and_nothing_is_sent() {
    // 65 bytes: inside the image and equal to it, above the block-write rule's length range of 64
    let ran = write_run(&[(0, 65)], vec![serve(0, 65, slice(0, 65))]);
    assert!(
        matches!(
            ran.end,
            Err(DriverError::GateRefused {
                path: GatePath::Write,
                ..
            })
        ),
        "{:?}",
        ran.end
    );
    assert_eq!(ran.gate_calls, 1);
    assert!(ran.sent.is_empty());
}

#[test]
fn a_disconnect_ends_the_write_and_a_served_answer_is_never_sent() {
    let calls = Rc::new(Cell::new(0));
    let mut machine = Scripted::new(vec![vec![serve(0, 1, slice(0, 1)), Action::Wait(10)]]);
    let exchange = Exchange::new(Setup {
        pack: pack(),
        name: "read",
        path: GatePath::Read,
        digest: String::new(),
        identity: rq(),
        machine: Held::Lent(&mut machine),
        gate: Box::new(Counting {
            inner: (pack().gate)(GatePath::Read, &rq(), &[]).unwrap(),
            calls: calls.clone(),
        }),
        rates: Vec::new(),
        probe: false,
        served: None,
        subscribe: false,
        unlock: None,
    });
    let mut core = Core::new(Box::new(exchange));
    let mut output = core.start();
    let mut steps = 0;
    let end = loop {
        let step = match output {
            Output::Step(step) => step,
            Output::End(end) => break end,
        };
        steps += 1;
        output = core.step(match step {
            Step::Clock if steps == 1 => Event::Tick { now: 0 },
            _ => Event::Failed(IoError::Disconnected),
        });
    };
    // the served frame of the first batch is refused before any receive
    assert!(matches!(end, Err(DriverError::ServedBytesDiffer { .. })));
    // a disconnect while receiving: the machine's served answer counts as a frame and is never sent
    let mut machine = Scripted::new(vec![vec![Action::Wait(10)]]);
    let exchange = Exchange::new(Setup {
        pack: pack(),
        name: "read",
        path: GatePath::Read,
        digest: String::new(),
        identity: rq(),
        machine: Held::Lent(&mut machine),
        gate: (pack().gate)(GatePath::Read, &rq(), &[]).unwrap(),
        rates: Vec::new(),
        probe: false,
        served: None,
        subscribe: false,
        unlock: None,
    });
    let mut core = Core::new(Box::new(exchange));
    let mut output = core.start();
    let end = loop {
        let step = match output {
            Output::Step(step) => step,
            Output::End(end) => break end,
        };
        output = core.step(match step {
            Step::Clock => Event::Tick { now: 0 },
            _ => Event::Failed(IoError::Disconnected),
        });
    };
    assert!(
        matches!(end, Err(DriverError::SendAfterDisconnect { frames: 1, .. })),
        "{end:?}"
    );
}

// ------------------------------------------------------------------ whole writes over a packet link

/// The toypacket fake radio behind packet links: it answers each frame, and when it has nothing to answer it sends its
/// next request. The log holds every frame sent (path and entry) and, at the first write-path frame, whether the
/// backup and its sidecar were on disk.
#[derive(Clone)]
struct Asking {
    radio: Rc<RefCell<FakeRadio>>,
    asks: Vec<(u16, u16)>,
    dir: PathBuf,
    log: Rc<RefCell<Vec<String>>>,
    opens: Rc<Cell<usize>>,
    now: Rc<Cell<Millis>>,
}

impl Asking {
    /// A radio that asks `asks` in the write session (the second open; its backup read's leave would install the
    /// pending copy of a radio that asks earlier).
    fn new(radio: FakeRadio, asks: &[(u16, u16)], dir: &Path) -> Asking {
        Asking {
            radio: Rc::new(RefCell::new(radio)),
            asks: asks.to_vec(),
            dir: dir.to_path_buf(),
            log: Rc::default(),
            opens: Rc::default(),
            now: Rc::default(),
        }
    }

    fn log(&self) -> Vec<String> {
        self.log.borrow().clone()
    }
}

struct AskingLink {
    bench: Asking,
    pending: Option<Vec<u8>>,
}

impl PacketOpener for Asking {
    fn open(&mut self) -> crate::Result<Box<dyn PacketTransport>> {
        self.opens.set(self.opens.get() + 1);
        self.log.borrow_mut().push("open".into());
        if self.opens.get() == 2 {
            let mut radio = self.radio.borrow_mut();
            let idle = FakeRadio::new(Vec::new(), Who::Normal);
            *radio = std::mem::replace(&mut *radio, idle).requesting(&self.asks);
        }
        Ok(Box::new(AskingLink {
            bench: self.clone(),
            pending: None,
        }))
    }
}

impl PacketTransport for AskingLink {
    fn send(&mut self, frame: GatedFrame) -> crate::Result<()> {
        let b = &self.bench;
        if frame.path() == GatePath::Write
            && !b.log.borrow().iter().any(|l| l.starts_with("write "))
        {
            let files = fs::read_dir(&b.dir).unwrap().count();
            b.log.borrow_mut().push(format!("files {files}"));
        }
        let path = match frame.path() {
            GatePath::Read => "read",
            GatePath::Write => "write",
        };
        b.log.borrow_mut().push(format!("{path} {}", frame.entry()));
        self.pending = match b.radio.borrow_mut().handle(&frame.into_send()) {
            Reply::Packet(p) => Some(p),
            _ => None,
        };
        Ok(())
    }

    fn recv(&mut self, timeout: Millis, _max_len: usize) -> crate::Result<Vec<u8>> {
        let b = &self.bench;
        match self
            .pending
            .take()
            .or_else(|| b.radio.borrow_mut().next_request())
        {
            Some(bytes) => Ok(bytes),
            None => {
                b.now.set(b.now.get() + timeout);
                Err(IoError::Timeout)
            }
        }
    }

    fn now(&self) -> Millis {
        self.bench.now.get()
    }

    fn apply(&mut self, _control: Control) -> crate::Result<()> {
        Ok(())
    }

    fn reset(&mut self) -> crate::Result<()> {
        Ok(())
    }
}

struct Quiet;

impl super::Clock for Quiet {
    fn sleep(&mut self, _ms: Millis) {}
}

fn temp_dir(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!(
        "rigpack-driver-served-unit-{}-{name}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}

fn live(dir: &Path) -> DriverOptions {
    DriverOptions {
        live: true,
        backup_dir: Some(dir.to_path_buf()),
        reconnect_attempts: 2,
        reconnect_delay_ms: 5,
        ..DriverOptions::default()
    }
}

/// The asks of a radio that repeats one request and skips the slices that equal the backup.
fn asks() -> Vec<(u16, u16)> {
    let (lo, hi) = changed();
    let mid = (lo + hi) / 2;
    vec![
        ((mid + 1) as u16, (hi - mid) as u16),
        (lo as u16, (mid + 1 - lo) as u16),
        (lo as u16, (mid + 1 - lo) as u16),
    ]
}

#[test]
fn a_live_request_driven_write_saves_the_backup_first_and_reads_back_after() {
    let dir = temp_dir("ok");
    let mut bench = Asking::new(FakeRadio::new(held(), Who::Normal), &asks(), &dir);
    let report = run_packets(&pack(), &live(&dir), edited(), &mut bench, &mut Quiet).unwrap();
    let Report::Written(w) = report else {
        panic!("not written: {report:?}")
    };
    assert!(w.backup.exists() && w.sidecar.exists());
    assert_eq!(bench.radio.borrow().image(), edited().as_slice());
    let log = bench.log();
    let first_write = log.iter().position(|l| l.starts_with("write ")).unwrap();
    assert_eq!(
        log[first_write - 1],
        "files 4",
        "backup, sidecar, payload and plan on disk before the first write frame: {log:?}"
    );
    let blocks: Vec<&String> = log.iter().filter(|l| *l == "write wr_block").collect();
    assert_eq!(blocks.len(), 3, "every request served, the repeat too");
    // three opens: backup, write, read-back; the read-back reads after the last data frame
    assert_eq!(bench.opens.get(), 3);
    let last_open = log.iter().rposition(|l| l == "open").unwrap();
    let last_block = log.iter().rposition(|l| l == "write wr_block").unwrap();
    assert!(last_open > last_block);
    assert!(log[last_open..].iter().any(|l| l == "read rd_block"));
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_read_back_difference_after_a_request_driven_write_is_readback_mismatch() {
    let dir = temp_dir("mismatch");
    let (lo, _) = changed();
    let radio = FakeRadio::new(held(), Who::Normal).flip_at_commit(lo, 0x01);
    let mut bench = Asking::new(radio, &asks(), &dir);
    let e = run_packets(&pack(), &live(&dir), edited(), &mut bench, &mut Quiet).unwrap_err();
    assert_eq!(e.code(), "readback-mismatch", "{e:?}");
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_radio_asking_outside_the_image_ends_with_served_bytes_differ_and_no_data_frame() {
    let dir = temp_dir("outside");
    let len = held().len() as u16;
    let mut bench = Asking::new(FakeRadio::new(held(), Who::Normal), &[(len - 4, 8)], &dir);
    let e = run_packets(&pack(), &live(&dir), edited(), &mut bench, &mut Quiet).unwrap_err();
    assert_eq!(e.code(), "served-bytes-differ", "{e:?}");
    assert!(!bench.log().iter().any(|l| l == "write wr_block"));
    assert_eq!(bench.radio.borrow().image(), held().as_slice());
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_dry_run_of_the_declared_identity_opens_nothing() {
    let dir = temp_dir("dry");
    let mut bench = Asking::new(FakeRadio::new(held(), Who::Normal), &asks(), &dir);
    let report = run_packets(
        &pack(),
        &DriverOptions::default(),
        edited(),
        &mut bench,
        &mut Quiet,
    )
    .unwrap();
    assert!(
        matches!(report, Report::DryRun(ref p) if p.identity == rq()),
        "{report:?}"
    );
    assert_eq!(bench.opens.get(), 0);
    assert!(bench.log().is_empty());
    fs::remove_dir_all(&dir).unwrap();
}
