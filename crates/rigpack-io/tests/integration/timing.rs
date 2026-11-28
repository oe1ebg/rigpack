//! The declared timing and the bounded retry (SPEC G3, R10; schema 0.3.9, capabilities P23 and P24), against the
//! generated scenarios of `conformance/toyclone/timing/`: a slow first answer, a lost block answer, a repeated start
//! answer and a write session with a lost backup answer. The timed sequences replay them through the session core
//! (`run_session`, the native pump); the plain sequences see the same bytes and fail as a session without the
//! declarations does today.

use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use rigpack_io::{
    run_session, save_backup, Clock, Control, DriverError, SessionEnd, SessionPath, StreamFake,
    StreamLink, Transcript,
};
use rigpack_pack_toyclone::driver::identity;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::proto::{clone_read, clone_read_timed, clone_write_timed};
use rigpack_proto::{GatePath, ImagePolicy, Machine, Millis, Outcome, Reason};

use super::root;

/// A clock that notes every sleep, in order.
#[derive(Default)]
struct Sleeps(Vec<Millis>);

impl Clock for Sleeps {
    fn sleep(&mut self, ms: Millis) {
        self.0.push(ms);
    }
}

fn scenario(name: &str) -> (Value, Transcript) {
    let text = fs::read_to_string(root().join("toyclone/timing").join(name)).unwrap();
    let doc: Value = serde_json::from_str(&text).unwrap();
    rigpack_spec::schema::validate("transcript.schema.json", &doc, name).unwrap();
    let t = Transcript::from_json(&doc).unwrap();
    (doc, t)
}

fn file(doc: &Value, key: &str) -> Vec<u8> {
    fs::read(root().join(doc["timing"][key].as_str().unwrap())).unwrap()
}

type Ran = (Result<SessionEnd, DriverError>, StreamFake, Vec<Millis>);

fn read(machine: &mut dyn Machine, transcript: &Transcript, image: &[u8]) -> Ran {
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

fn recorded_sends(t: &Transcript) -> Vec<Vec<u8>> {
    t.events
        .iter()
        .filter_map(|e| match e {
            rigpack_io::Event::Send(b) => Some(b.clone()),
            _ => None,
        })
        .collect()
}

fn sent(fake: &StreamFake) -> Vec<Vec<u8>> {
    fake.sent().iter().map(|f| f.bytes.clone()).collect()
}

#[test]
fn the_scenarios_follow_the_transcript_schema_and_the_manifest_lists_them() {
    let manifest: Value =
        serde_json::from_slice(&fs::read(root().join("MANIFEST.json")).unwrap()).unwrap();
    for name in [
        "slow_first_answer",
        "lost_block_answer",
        "repeated_start_answer",
        "write_lost_backup",
    ] {
        let file = format!("toyclone/timing/{name}.json");
        assert!(manifest["files"].get(&file).is_some(), "{file}");
        let (doc, _) = scenario(&format!("{name}.json"));
        assert_eq!(doc["timing"]["scenario"], name);
    }
}

#[test]
fn a_slow_first_answer_completes_with_the_timed_sequence_and_times_out_with_a_plain_one() {
    let (doc, t) = scenario("slow_first_answer.json");
    let basic = file(&doc, "image");
    let (result, fake, _) = read(&mut clone_read_timed().unwrap(), &t, &basic);
    assert_eq!(result.unwrap().outcome, Ok(Outcome::Image(basic.clone())));
    assert_eq!(fake.unconsumed_sends(), 0);
    let (result, _, _) = read(&mut clone_read().unwrap(), &t, &basic);
    let failure = result.unwrap().outcome.unwrap_err();
    assert_eq!(failure.reason, Reason::Timeout);
    assert_eq!(failure.step, "ident");
}

#[test]
fn a_lost_block_answer_costs_one_drain_and_one_repeated_request() {
    let (doc, t) = scenario("lost_block_answer.json");
    let basic = file(&doc, "image");
    let (result, fake, sleeps) = read(&mut clone_read_timed().unwrap(), &t, &basic);
    let end = result.unwrap();
    assert_eq!(end.outcome, Ok(Outcome::Image(basic.clone())));
    assert!(end.discarded.is_empty());
    // the recorded frames, the repeated request included, and one pause before the repeat
    assert_eq!(sent(&fake), recorded_sends(&t));
    let lost = doc["timing"]["lost_block"].as_u64().unwrap() as usize;
    let frames = sent(&fake);
    assert_eq!(frames[lost + 1], frames[lost + 2]);
    let pause = doc["timing"]["pause_ms"].as_u64().unwrap();
    assert_eq!(sleeps.iter().filter(|s| **s == pause).count(), 1);
    assert!(fake.sent().iter().all(|f| f.path == GatePath::Read));
    assert_eq!(fake.unconsumed_sends(), 0);
    // a plain sequence does not repeat: the lost answer times out at the repeated bytes
    let (result, _, sleeps) = read(&mut clone_read().unwrap(), &t, &basic);
    assert!(!sleeps.contains(&pause));
    let end = result;
    assert!(end.is_err() || end.unwrap().outcome.is_err());
}

#[test]
fn a_repeated_start_answer_is_dropped_and_the_frames_are_those_of_a_clean_read() {
    let (doc, t) = scenario("repeated_start_answer.json");
    let basic = file(&doc, "image");
    let (result, fake, _) = read(&mut clone_read_timed().unwrap(), &t, &basic);
    assert_eq!(result.unwrap().outcome, Ok(Outcome::Image(basic.clone())));
    assert_eq!(sent(&fake), recorded_sends(&t));
    assert_eq!(fake.unconsumed_sends(), 0);
    let (result, _, _) = read(&mut clone_read().unwrap(), &t, &basic);
    let failure = result.unwrap().outcome.unwrap_err();
    assert_eq!(failure.reason, Reason::UnexpectedAnswer);
}

#[test]
fn a_write_session_with_a_lost_backup_answer_sends_nothing_twice_and_ends_with_timeout() {
    let (doc, t) = scenario("write_lost_backup.json");
    let basic = file(&doc, "image");
    let edit = file(&doc, "edit");
    let image = ImagePolicy::<TcGate>::load()
        .unwrap()
        .approve(&basic, edit)
        .unwrap();
    let dir: PathBuf = std::env::temp_dir().join(format!("rigpack-timing-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    let id = identity(&basic).unwrap();
    let saved = save_backup::<TcGate>(&dir, &id, &basic).unwrap();
    let mut fake = t.stream_fake();
    let mut m = clone_write_timed(image).unwrap();
    let result = run_session::<TcGate>(
        "replay",
        SessionPath::Write(&saved),
        &id,
        &mut m,
        &mut StreamLink::new(&mut fake),
        &mut Sleeps::default(),
    );
    fs::remove_dir_all(&dir).unwrap();
    let end = result.unwrap();
    let failure = end.outcome.unwrap_err();
    assert_eq!(failure.reason, Reason::Timeout);
    let lost = doc["timing"]["lost_block"].as_u64().unwrap() as u32;
    assert_eq!(failure.address, Some(lost * 256));
    let frames = sent(&fake);
    assert_eq!(frames, recorded_sends(&t));
    for (i, f) in frames.iter().enumerate() {
        assert!(!frames[..i].contains(f), "frame {i} was sent twice");
        assert_ne!(f[0], 0x57, "no write frame goes out");
    }
    assert!(end.discarded.is_empty());
    let _ = Control::Purge;
}
