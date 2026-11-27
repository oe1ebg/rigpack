//! The radio-started clone read (SPEC G3, R10; schema 0.3.10, capability P25), against the generated scenarios of
//! `conformance/toyclone/radio_started/`: a radio whose operator starts the send, and one that never starts. The
//! machine of the `clone_read_radio_started` sequence replays them through the session core (`run_session`, the native
//! pump) behind the read-path gate: it sends nothing before the radio's first frame and acknowledges every block with a
//! frame of the pack's `read_allowlist`.

use std::fs;

use serde_json::Value;

use rigpack_io::{run_session, Clock, Event, SessionPath, StreamLink, Transcript};
use rigpack_pack_toyclone::driver::identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::clone_read_radio_started;
use rigpack_proto::{GatePath, Millis, Outcome, Reason};

use super::root;

/// A clock that notes every sleep.
#[derive(Default)]
struct Sleeps(Vec<Millis>);

impl Clock for Sleeps {
    fn sleep(&mut self, ms: Millis) {
        self.0.push(ms);
    }
}

fn scenario(name: &str) -> (Value, Transcript) {
    let text = fs::read_to_string(root().join("toyclone/radio_started").join(name)).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    let t = Transcript::from_json(&doc).unwrap();
    (doc, t)
}

fn image(doc: &Value) -> Vec<u8> {
    fs::read(root().join(doc["radio_started"]["image"].as_str().unwrap())).unwrap()
}

#[test]
fn the_scenarios_follow_the_transcript_schema_and_the_manifest_lists_them() {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    for name in ["radio_started", "never_starts"] {
        let file = format!("toyclone/radio_started/{name}.json");
        assert!(manifest["files"].get(&file).is_some(), "{file}");
        let (doc, _) = scenario(&format!("{name}.json"));
        assert_eq!(doc["radio_started"]["scenario"], name);
        assert_eq!(doc["radio_started"]["sequence"], "clone_read_radio_started");
    }
}

#[test]
fn a_radio_started_read_acknowledges_every_block_and_returns_the_image() {
    let (doc, t) = scenario("radio_started.json");
    let basic = image(&doc);
    // the radio's first frame comes before any host frame
    let first = t
        .events
        .iter()
        .find(|e| matches!(e, Event::Send(_) | Event::Recv { .. }))
        .unwrap();
    assert!(matches!(first, Event::Recv { .. }));
    let mut fake = t.stream_fake();
    let end = run_session::<TcGate>(
        "replay",
        SessionPath::Read,
        &identity(&basic).unwrap(),
        &mut *clone_read_radio_started().map(Box::new).unwrap(),
        &mut StreamLink::new(&mut fake),
        &mut Sleeps::default(),
    )
    .unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(basic.clone())));
    assert_eq!(fake.unconsumed_sends(), 0);
    let recorded: Vec<Vec<u8>> = t
        .events
        .iter()
        .filter_map(|e| match e {
            Event::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect();
    let sent: Vec<Vec<u8>> = fake.sent().iter().map(|f| f.bytes.clone()).collect();
    assert_eq!(sent, recorded);
    assert!(!sent.is_empty() && sent.iter().all(|f| f[0] == 0x4B));
    assert_eq!(end.frames, sent.len());
}

#[test]
fn a_radio_that_never_starts_ends_with_a_timeout_and_nothing_is_sent() {
    let (doc, t) = scenario("never_starts.json");
    let basic = fs::read(root().join(doc["radio_started"]["image"].as_str().unwrap())).unwrap();
    let mut fake = t.stream_fake();
    let end = run_session::<TcGate>(
        "replay",
        SessionPath::Read,
        &identity(&basic).unwrap(),
        &mut *clone_read_radio_started().map(Box::new).unwrap(),
        &mut StreamLink::new(&mut fake),
        &mut Sleeps::default(),
    )
    .unwrap();
    let failure = end.outcome.unwrap_err();
    assert_eq!(failure.reason, Reason::Timeout);
    assert_eq!(failure.step, "radio_started");
    assert_eq!(end.frames, 0);
    assert!(fake.sent().is_empty());
    let _ = GatePath::Read;
}
