//! The purge of stray input and the port reset (SPEC G3, R10; schema 0.3.8, capabilities P21 and P22), against the
//! generated scenario `conformance/toyclone/purge/stray_bytes.json`: a cable that sends stray bytes when the line
//! opens. With the sequence `clone_read_purge` the session resets the port, drains and purges the stray bytes and
//! reads the image; with the plain `clone_read` sequence the same bytes reach the machine and the read fails, as a
//! session without a purge declaration does today.

use std::fs;

use serde_json::Value;

use rigpack_io::{
    run_session, Clock, Control, Event, SessionPath, StreamFake, StreamLink, Transcript,
};
use rigpack_pack_toyclone::driver::identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{clone_read, clone_read_purge};
use rigpack_proto::{GatePath, Machine, Millis, Outcome, Reason};

use super::root;

/// A clock that notes every sleep, in order.
#[derive(Default)]
struct Sleeps(Vec<Millis>);

impl Clock for Sleeps {
    fn sleep(&mut self, ms: Millis) {
        self.0.push(ms);
    }
}

fn scenario() -> Value {
    let text = fs::read_to_string(root().join("toyclone/purge/stray_bytes.json")).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn image(doc: &Value) -> Vec<u8> {
    fs::read(root().join(doc["purge"]["image"].as_str().unwrap())).unwrap()
}

fn hex(doc: &Value, key: &str) -> Vec<u8> {
    rigpack_io::hex::decode(doc["purge"][key].as_str().unwrap()).unwrap()
}

fn run(
    machine: &mut dyn Machine,
    transcript: &Transcript,
    image: &[u8],
) -> (
    std::result::Result<rigpack_io::SessionEnd, rigpack_io::DriverError>,
    StreamFake,
    Vec<Millis>,
) {
    let mut fake = transcript.stream_fake();
    let mut clock = Sleeps::default();
    let result = run_session::<TcGate>(
        "replay",
        SessionPath::Read,
        &identity(image).unwrap(),
        machine,
        &mut StreamLink::new(&mut fake),
        &mut clock,
    );
    (result, fake, clock.0)
}

#[test]
fn the_new_driver_transcript_follows_the_transcript_schema() {
    let doc = scenario();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, "stray_bytes").unwrap();
    assert_eq!(doc["schema_version"], "1.0.0");
    let t = Transcript::from_json(&doc).unwrap();
    assert!(t.events.contains(&Event::Control(Control::Purge)));
}

#[test]
fn with_the_purge_sequence_the_read_succeeds_and_the_stray_bytes_are_reported_discarded() {
    let doc = scenario();
    let basic = image(&doc);
    let transcript = Transcript::from_json(&doc).unwrap();
    let mut m = clone_read_purge().unwrap();
    let (result, fake, sleeps) = run(&mut m, &transcript, &basic);
    let end = result.unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(basic.clone())));
    assert_eq!(end.discarded, vec![hex(&doc, "stray")]);
    assert_eq!(end.discarded, [hex(&doc, "stray")]);
    // one purge control and the reset's modem-line controls, in this order, before the first frame
    let purges = fake
        .applied()
        .iter()
        .filter(|c| **c == Control::Purge)
        .count();
    assert_eq!(purges, 1);
    let modem: Vec<&Control> = fake
        .applied()
        .iter()
        .filter(|c| matches!(c, Control::ModemLines { .. }))
        .collect();
    assert_eq!(
        modem,
        [
            &Control::ModemLines {
                dtr: false,
                rts: false
            },
            &Control::ModemLines {
                dtr: true,
                rts: true
            }
        ]
    );
    assert_eq!(sleeps.first(), Some(&40), "the settle delay of the reset");
    // a purge sends no frame: every frame sent is a read-path frame of the plain read
    assert!(fake.sent().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(fake.sent().len(), end.frames);
    assert_eq!(fake.unconsumed_sends(), 0);
}

#[test]
fn with_the_plain_sequence_the_same_transcript_fails_as_today() {
    let doc = scenario();
    let basic = image(&doc);
    let t = Transcript::from_json(&doc).unwrap();
    // A session without a purge sees the stray bytes together with the answer to its ident: the bytes that arrive
    // between the open and the answer come after its first frame.
    let mut events: Vec<Event> = Vec::new();
    let mut stray: Vec<Event> = Vec::new();
    let mut sent = false;
    for e in t.events.iter().cloned() {
        match e {
            Event::Control(_) => {}
            Event::Recv { .. } if !sent => stray.push(e),
            Event::Send(_) if !sent => {
                sent = true;
                events.push(e);
                events.append(&mut stray);
            }
            other => events.push(other),
        }
    }
    let plain = Transcript::new(t.kind, events);
    let mut m = clone_read().unwrap();
    let (result, _, sleeps) = run(&mut m, &plain, &basic);
    let end = result.unwrap();
    assert!(
        end.discarded.is_empty(),
        "a session without a purge discards nothing"
    );
    assert!(sleeps.is_empty(), "no reset, no settle sleep");
    let failure = end
        .outcome
        .expect_err("the stray bytes break the ident answer");
    assert!(
        matches!(failure.reason, Reason::UnexpectedAnswer | Reason::Checksum),
        "{failure:?}"
    );
}
