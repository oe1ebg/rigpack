//! The grown read (SPEC G3, R10; schema 0.3.6, capability P28), against the recorded scenarios `grown_read` and
//! `grown_read_over_max` of `conformance/toypacket/driver/`: a header that declares a made-up total inside the limits
//! and below the plan size, and one above the maximum. The growing machine of the pack replays them over the packet
//! fake through the session core (`run_session`) behind the read-path gate.

use std::fs;

use serde_json::Value;

use rigpack_io::{run_session, Clock, Event, PacketLink, SessionPath, Transcript};
use rigpack_pack_toypacket::driver::{grown_identity, identity};
use rigpack_pack_toypacket::gate::TpGate;
use rigpack_pack_toypacket::proto::read_sized;
use rigpack_proto::{Millis, Outcome, Reason};

use super::root;

struct Quiet;

impl Clock for Quiet {
    fn sleep(&mut self, _ms: Millis) {}
}

fn scenario(name: &str) -> (Value, Transcript, Vec<u8>) {
    let text = fs::read_to_string(
        root()
            .join("toypacket/driver")
            .join(name)
            .join("01-read.json"),
    )
    .unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
    let t = Transcript::from_json(&doc).unwrap();
    (doc, t, image)
}

fn run(name: &str) -> (Value, rigpack_io::SessionEnd, usize, Vec<u8>) {
    let (doc, t, image) = scenario(name);
    let mut fake = t.packet_fake();
    let end = run_session::<TpGate>(
        "replay",
        SessionPath::Read,
        &identity(&image).unwrap(),
        &mut read_sized().unwrap(),
        &mut PacketLink::new(&mut fake, 65536),
        &mut Quiet,
    )
    .unwrap();
    let sends = t
        .events
        .iter()
        .filter(|e| matches!(e, Event::Send(_)))
        .count();
    (doc, end, sends, image)
}

#[test]
fn a_grown_read_inside_the_limits_returns_an_image_of_exactly_the_declared_total() {
    let (doc, end, sends, image) = run("grown_read");
    let total = doc["driver"]["total"].as_u64().unwrap() as usize;
    let Ok(Outcome::Image(got)) = end.outcome else {
        panic!("{:?}", end.outcome)
    };
    assert_eq!(got.len(), total);
    assert!(total < image.len());
    assert_eq!(&got[..18], &image[..18]);
    assert_eq!(&got[22..], &image[22..total]);
    assert_eq!(end.frames, sends);
    // the grown identity of the returned image has the grown size; the plan identity of it is none
    assert_eq!(grown_identity(&got).unwrap().size, total);
    assert!(identity(&got).is_none());
}

#[test]
fn a_header_above_the_maximum_sends_no_frame_after_the_first_block_read_but_the_leave() {
    let (doc, end, sends, _) = run("grown_read_over_max");
    assert_eq!(doc["driver"]["expect"], "machine-failed");
    let failure = end.outcome.unwrap_err();
    assert_eq!(failure.reason, Reason::ImageSize);
    // enter, ident, one block read, then the one leave frame the session core sends after the failure (ADR 0033, WP14)
    assert_eq!(sends, 4);
    assert_eq!(end.frames, 4);
    assert_eq!(doc["driver"]["leave"], "answered");
}
