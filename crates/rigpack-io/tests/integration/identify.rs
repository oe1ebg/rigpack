//! The identity read (SPEC G3, R10, R11; ADR 0023) against the recorded `identify` scenarios of
//! `conformance/toyclone/driver/` and `conformance/toypacket/driver/`: `Driver::identify` over the stream fake in every
//! delivery mode and `Driver::identify_packets` over the packet fake return the identity in the scenario's meta, over
//! one line or device and read-path frames only. A frame the empty session does not admit is refused and sends
//! nothing, and a pack without an identify machine opens nothing.

use std::fs;

use serde_json::Value;

use rigpack_io::{
    Delivery, Driver, DriverOptions, FakeOpener, FakePacketOpener, SystemClock, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::driver::identity as tp_identity;
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_proto::{GatePath, Identity};

use super::doubles::{TcBadPlan, TcIdentBlock, TcIdentWrite, TcNarrowRead};
use super::root;

const DELIVERIES: [Delivery; 3] = [Delivery::AsRecorded, Delivery::ByByte, Delivery::Chunks(7)];

/// The transcript of the `identify` scenario of `pack` and the identity its meta names.
fn scenario(pack: &str) -> (Transcript, Identity) {
    let doc: Value = serde_json::from_slice(
        &fs::read(root().join(format!("{pack}/driver/identify/01-identify.json"))).unwrap(),
    )
    .unwrap();
    let meta = &doc["driver"];
    assert_eq!(
        (meta["expect"].as_str(), meta["session"].as_str()),
        (Some("ok"), Some("identify"))
    );
    let identity = Identity {
        model: meta["identity"]["model"].as_str().unwrap().to_string(),
        firmware: meta["identity"]["firmware"].as_str().unwrap().to_string(),
        size: meta["identity"]["size"].as_u64().unwrap() as usize,
    };
    (Transcript::from_json(&doc).unwrap(), identity)
}

fn driver<P: rigpack_proto::DriverPack + 'static>() -> Driver<P> {
    Driver::new(DriverOptions::default())
}

#[test]
fn the_stream_identify_replays_its_transcript_in_every_delivery_mode() {
    let (transcript, identity) = scenario("toyclone");
    for delivery in DELIVERIES {
        let mut opener = FakeOpener::new(vec![transcript.clone()]).with_delivery(delivery);
        let got = driver::<TcGate>()
            .identify(&mut opener, &mut SystemClock)
            .unwrap();
        assert_eq!(got, identity, "{delivery:?}");
        assert_eq!(opener.attempts(), 1);
        let link = opener.links()[0].borrow();
        assert_eq!(link.unconsumed_sends(), 0);
        let sent = link.sent();
        assert_eq!(sent.len(), 1, "the ident request only");
        assert_eq!(
            (sent[0].path, sent[0].entry.as_str()),
            (GatePath::Read, "rd_ident")
        );
    }
}

#[test]
fn the_packet_identify_replays_its_transcript_and_tells_the_identity_of_the_image() {
    let (transcript, identity) = scenario("toypacket");
    let image = fs::read(root().join("toypacket/proto/radio_normal.tpimg")).unwrap();
    assert_eq!(Some(identity.clone()), tp_identity(&image));
    let mut opener = FakePacketOpener::new(vec![transcript]);
    let got = driver::<TpGate>()
        .identify_packets(&mut opener, &mut SystemClock)
        .unwrap();
    assert_eq!(got, identity);
    assert_eq!(opener.attempts(), 1);
    let link = opener.links()[0].borrow();
    assert_eq!(link.unconsumed_sends(), 0);
    let entries: Vec<(GatePath, &str)> = link
        .sent()
        .iter()
        .map(|f| (f.path, f.entry.as_str()))
        .collect();
    assert_eq!(
        entries,
        [
            (GatePath::Read, "rd_enter"),
            (GatePath::Read, "rd_ident"),
            (GatePath::Read, "rd_leave")
        ]
    );
}

#[test]
fn a_frame_the_empty_session_does_not_admit_is_refused_and_nothing_reaches_the_link() {
    let (transcript, _) = scenario("toyclone");
    // a block read needs the bound image_length; an end frame of a write is not on the read path
    let mut opener = FakeOpener::new(vec![transcript.clone()]);
    let e = driver::<TcIdentBlock>()
        .identify(&mut opener, &mut SystemClock)
        .unwrap_err();
    assert_eq!(e.code(), "gate-refused");
    assert!(opener.links()[0].borrow().sent().is_empty());
    let mut opener = FakeOpener::new(vec![transcript]);
    let e = driver::<TcIdentWrite>()
        .identify(&mut opener, &mut SystemClock)
        .unwrap_err();
    assert_eq!(e.code(), "gate-refused");
    assert!(opener.links()[0].borrow().sent().is_empty());
}

#[test]
fn a_pack_without_an_identify_machine_opens_nothing() {
    let (transcript, _) = scenario("toyclone");
    let mut opener = FakeOpener::new(vec![transcript]);
    let e = driver::<TcNarrowRead>()
        .identify(&mut opener, &mut SystemClock)
        .unwrap_err();
    assert_eq!(e.code(), "pack");
    assert_eq!(opener.attempts(), 0);
}

#[test]
fn a_packet_identify_needs_the_usb_settings_before_anything_is_opened() {
    // the dictionary of this pack cannot be parsed, so it has no usb settings
    let mut opener = FakePacketOpener::new(vec![]);
    let e = driver::<TcBadPlan>()
        .identify_packets(&mut opener, &mut SystemClock)
        .unwrap_err();
    assert_eq!(e.code(), "pack");
    assert_eq!(opener.attempts(), 0);
}
