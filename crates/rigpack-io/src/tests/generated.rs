//! The generated values of a write (schema 0.3.14, P33): the sources, the redaction of host values in transcripts and
//! captures, and the exact replay.

use rigpack_proto::{GeneratedKind, HostValue, Snapshot};

use super::ident;
use crate::capture::Tap;
use crate::sources::{fixed, utc_from_unix};
use crate::transcript::{redact_bytes, Redaction, PLACEHOLDER};
use crate::{Event, Kind, StreamTransport, Transcript};

fn host(key: &str, kind: GeneratedKind, bytes: &[u8]) -> HostValue {
    HostValue {
        key: key.to_string(),
        kind,
        bytes: bytes.to_vec(),
    }
}

fn hosts() -> Vec<HostValue> {
    vec![
        host("name", GeneratedKind::HostName, b"fixed-host"),
        host("mac", GeneratedKind::AdapterAddress, &[2, 0, 0x5e, 0, 0, 1]),
    ]
}

fn frame_with_values() -> Vec<u8> {
    let mut f = vec![9u8, 9];
    f.extend_from_slice(b"fixed-host");
    f.extend_from_slice(&[7, 7]);
    f.extend_from_slice(&[2, 0, 0x5e, 0, 0, 1]);
    f
}

#[test]
fn the_fixed_sources_are_constants_and_the_system_sources_are_a_snapshot() {
    assert_eq!(fixed(), Snapshot::fixed());
    assert_eq!(fixed().clock_secs, 1_700_000_000);
    let a = crate::sources::system(Some(b"h".to_vec()), None);
    assert_eq!(a.host_name.as_deref(), Some(&b"h"[..]));
    assert!(a.adapter_address.is_none());
    assert!(a.clock_secs > 1_700_000_000);
    assert_eq!(a.local, utc_from_unix(a.clock_secs));
}

#[test]
fn the_utc_date_and_time_of_a_unix_second() {
    let t = utc_from_unix(1_700_000_000);
    assert_eq!(
        (t.year, t.month, t.day, t.hour, t.minute, t.second),
        (2023, 11, 14, 22, 13, 20)
    );
    assert_eq!(t, Snapshot::fixed().local);
    let leap = utc_from_unix(1_709_164_800); // 2024-02-29 00:00:00
    assert_eq!((leap.year, leap.month, leap.day), (2024, 2, 29));
    let epoch = utc_from_unix(0);
    assert_eq!(
        (epoch.year, epoch.month, epoch.day, epoch.second),
        (1970, 1, 1, 0)
    );
}

#[test]
fn host_values_are_replaced_with_the_placeholder_and_the_spans_are_recorded() {
    let (out, spans) = redact_bytes(&frame_with_values(), &hosts());
    assert!(!out.windows(10).any(|w| w == b"fixed-host"));
    assert!(out[2..12].iter().all(|b| *b == PLACEHOLDER));
    assert_eq!(out[..2], [9, 9]);
    assert_eq!(out[12..14], [7, 7]);
    assert_eq!(
        spans,
        [
            ("name".to_string(), GeneratedKind::HostName, 2, 10),
            ("mac".to_string(), GeneratedKind::AdapterAddress, 14, 6),
        ]
    );
    // no value, no span; an empty value is never searched
    let (same, none) = redact_bytes(&[1, 2, 3], &[host("e", GeneratedKind::HostName, &[])]);
    assert_eq!((same, none.len()), (vec![1, 2, 3], 0));
}

fn transcript() -> Transcript {
    Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(frame_with_values()),
            Event::Recv {
                at: 5,
                bytes: frame_with_values(),
            },
            Event::Tick(9),
        ],
    )
}

#[test]
fn a_transcript_holds_no_host_value_and_a_replay_with_the_same_values_is_exact() {
    let t = transcript().redacted(&hosts());
    let json = t.to_json_string();
    assert!(!json.contains(&hex_of(b"fixed-host")), "{json}");
    assert_eq!(t.redactions.len(), 4);
    assert_eq!(
        t.redactions[0],
        Redaction {
            key: "name".into(),
            kind: crate::transcript::RedactionKind::Host(GeneratedKind::HostName),
            event: 0,
            offset: 2,
            size: 10
        }
    );
    // the JSON round trip keeps the spans, and the injected values put the frames back
    let back = Transcript::from_json_str(&json).unwrap();
    assert_eq!(back, t);
    let restored = back.restored(&hosts()).unwrap();
    assert_eq!(restored.events, transcript().events);
    assert!(restored.redactions.is_empty());
    // the replay of the fixed sources puts back the fixed values
    assert_eq!(back.restored_fixed().events, transcript().events);
    assert_eq!(back.stream_fake().sent().len(), 0);
}

fn hex_of(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[test]
fn a_replay_with_another_host_name_differs_from_the_recorded_frame() {
    let t = transcript().redacted(&hosts());
    let mut other = hosts();
    other[0] = host("name", GeneratedKind::HostName, b"other-host");
    let restored = t.restored(&other).unwrap();
    assert_ne!(restored.events, transcript().events);
    assert_eq!(restored.events[0], {
        let mut f = frame_with_values();
        f[2..12].copy_from_slice(b"other-host");
        Event::Send(f)
    });
    // a missing value, a value of another size and a span outside its frame are refused
    assert!(t.restored(&other[1..]).is_err());
    other[0] = host("name", GeneratedKind::HostName, b"short");
    assert!(t.restored(&other).is_err());
    let mut bad = t.clone();
    bad.redactions[0].event = 2;
    assert!(bad.restored(&hosts()).is_err());
    bad.redactions[0].event = 9;
    assert!(bad.restored(&hosts()).is_err());
}

#[test]
fn random_and_clock_values_are_never_redacted_and_a_transcript_without_spans_replays_as_before() {
    let plain = transcript();
    assert!(plain.redactions.is_empty());
    assert_eq!(plain.restored_fixed(), plain);
    let json = plain.to_json();
    assert!(json.get("redactions").is_none());
    assert_eq!(Transcript::from_json(&json).unwrap(), plain);
    // a value that is not passed is not hidden
    let only_name = plain.redacted(&hosts()[..1]);
    assert!(only_name
        .events
        .iter()
        .any(|e| matches!(e, Event::Send(b) if b.ends_with(&[2, 0, 0x5e, 0, 0, 1]))));
}

#[test]
fn a_recorder_and_a_capture_redact_what_they_are_told_to() {
    let mut script = Transcript::new(Kind::Stream, vec![Event::Send(ident().bytes().to_vec())]);
    script.events.push(Event::Recv {
        at: 1,
        bytes: frame_with_values(),
    });
    let mut c = Tap::capture(script.stream_fake(), Vec::new()).redacting(hosts());
    c.send(ident()).unwrap();
    c.recv(10).unwrap();
    let text = String::from_utf8(c.into_writer()).unwrap();
    assert!(!text.contains(&hex_of(b"fixed-host")), "{text}");
    assert!(text.contains("2a2a2a2a2a2a2a2a2a2a"), "{text}");
    // a recorder keeps each redacted span with its key
    let mut rec = Tap::record(script.stream_fake()).redacting(hosts());
    rec.send(ident()).unwrap();
    rec.recv(10).unwrap();
    let t = rec.transcript(Kind::Stream);
    assert_eq!(t.redactions.len(), 2);
    assert!(t.redactions.iter().all(|r| r.event == 1));
}
