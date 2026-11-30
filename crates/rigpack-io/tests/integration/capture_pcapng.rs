//! pcapng export and import (SPEC R10, P50) against the made-up fixtures of `conformance/toyclone/capture_export/`: the
//! export equals the generator's pcapng byte for byte, the import equals the generator's transcript, and the log cut off
//! mid-session reads up to its last complete event with the generator's offset.

use std::fs;

use rigpack_io::pcapng::{export, import};
use rigpack_io::Transcript;
use serde_json::Value;

use super::root;

fn file(name: &str) -> Vec<u8> {
    fs::read(root().join("toyclone/capture_export").join(name)).unwrap()
}

fn transcript() -> Transcript {
    Transcript::from_json_str(std::str::from_utf8(&file("session.transcript.json")).unwrap())
        .unwrap()
}

fn expected() -> Value {
    serde_json::from_slice(&file("expected.json")).unwrap()
}

#[test]
fn the_export_equals_the_generators_pcapng_byte_for_byte() {
    assert_eq!(export(&transcript()), file("session.pcapng"));
}

#[test]
fn the_import_equals_the_generators_transcript() {
    let r = import(&file("session.pcapng")).unwrap();
    assert_eq!(r.cut_off, None);
    assert_eq!(r.transcript, transcript());
    assert_eq!(r.transcript.events.len() as u64, expected()["event_count"]);
}

#[test]
fn the_cut_off_log_reads_up_to_its_last_complete_event() {
    let want = expected();
    let r = import(&file("session.cut.pcapng")).unwrap();
    let complete = want["complete_events_of_cut"].as_u64().unwrap() as usize;
    assert_eq!(r.cut_off.map(|o| o as u64), want["cut_offset"].as_u64());
    assert_eq!(r.transcript.events, transcript().events[..complete]);
    // every cut position of the whole file reads without an error
    let whole = file("session.pcapng");
    for n in 0..whole.len() {
        import(&whole[..n]).unwrap();
    }
}
