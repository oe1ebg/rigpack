//! Unit tests of the device-info read and of the private redaction (P47): filtering with and without the request, the
//! mask on a recorder, a debug capture and a wire log, and the transcript kind `private`.

use std::cell::RefCell;
use std::io::Write;
use std::rc::Rc;

use rigpack_proto::{
    DeviceEntry, DeviceInfoDecl, EntryType, GeneratedKind, HostValue, InfoValue, TextEncoding,
};

use crate::capture::Tap;
use crate::device_info::{read_device_info_with, DeviceInfoError, PrivateMask};
use crate::pcapng::{export, import};
use crate::tests::{block0, ident};
use crate::transcript::{RedactionKind, PLACEHOLDER};
use crate::{DriverError, Event, EventLog, Kind, StreamTransport, Transcript};

fn decl() -> DeviceInfoDecl {
    let e = |name: &str, kind, sub, offset, length, private| DeviceEntry {
        name: name.into(),
        kind,
        id: 1,
        sub,
        offset,
        length,
        private,
    };
    DeviceInfoDecl {
        answer_offset: 2,
        entries: vec![
            e(
                "a.name",
                EntryType::Text(TextEncoding::Ascii),
                0,
                0,
                4,
                false,
            ),
            e(
                "a.serial",
                EntryType::Text(TextEncoding::Ascii),
                0,
                4,
                4,
                true,
            ),
            e("b.raw", EntryType::Bytes, 1, 0, 2, false),
        ],
    }
}

fn records(id: u32, sub: u32) -> Result<Vec<u8>, DriverError> {
    assert_eq!(id, 1);
    Ok(match sub {
        0 => b"abcdSECR".to_vec(),
        _ => vec![0xde, 0xad],
    })
}

#[test]
fn private_entries_are_left_out_unless_asked_for() {
    let d = decl();
    let r = read_device_info_with("p", "m", &d, false, records).unwrap();
    let names: Vec<_> = r.entries.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["a.name", "b.raw"]);
    assert_eq!(r.left_out, ["a.serial"]);
    assert!(r.entries.iter().all(|e| !e.private));
    let json = r.to_json().to_string();
    assert!(!json.contains("SECR") && !json.contains("5345"), "{json}");
    assert!(json.contains("a.serial"));
    assert_eq!(r.entries[0].value, InfoValue::Text("abcd".into()));
    assert_eq!(r.entries[1].value, InfoValue::Bytes("dead".into()));
}

#[test]
fn with_the_request_every_entry_is_there_in_order_and_private_ones_are_marked() {
    let r = read_device_info_with("p", "m", &decl(), true, records).unwrap();
    let names: Vec<_> = r
        .entries
        .iter()
        .map(|e| (e.name.as_str(), e.private))
        .collect();
    assert_eq!(
        names,
        [("a.name", false), ("a.serial", true), ("b.raw", false)]
    );
    assert!(r.left_out.is_empty());
    assert_eq!(r.entries[1].value, InfoValue::Text("SECR".into()));
    assert_eq!(r.to_json()["entries"][1]["private"], true);
}

#[test]
fn each_record_is_read_once_in_declaration_order() {
    let mut seen = Vec::new();
    read_device_info_with("p", "m", &decl(), true, |id, sub| {
        seen.push((id, sub));
        records(id, sub)
    })
    .unwrap();
    assert_eq!(seen, [(1, 0), (1, 1)]);
}

#[test]
fn a_failed_record_read_or_a_short_record_ends_the_read_without_a_partial_result() {
    let e = read_device_info_with("p", "m", &decl(), true, |_, sub| {
        if sub == 0 {
            records(1, 0)
        } else {
            Err(DriverError::Pack(rigpack_proto::ProtoError::Spec {
                step: "record_read".into(),
                message: "unexpected answer".into(),
            }))
        }
    })
    .unwrap_err();
    assert!(matches!(e, DeviceInfoError::Read(_)), "{e}");
    let e = read_device_info_with("p", "m", &decl(), false, |_, _| Ok(vec![1]))
        .unwrap_err()
        .to_string();
    assert!(e.contains("a.name"), "{e}");
}

fn mask() -> PrivateMask {
    PrivateMask::new(vec![(
        ident().bytes().to_vec(),
        vec![("owner.name".to_string(), 2, 2)],
    )])
}

#[test]
fn the_mask_counts_received_bytes_from_the_first_byte_after_the_request_across_chunks() {
    let m = PrivateMask::new(vec![(vec![1], vec![("x".to_string(), 3, 4)])]);
    let mut s = m.state();
    // nothing is armed before the request
    assert_eq!(s.received(&[9; 8]).1, Vec::new());
    s.sent(&[2]);
    assert_eq!(s.received(&[9; 8]).1, Vec::new());
    s.sent(&[1]);
    let (a, spans) = s.received(&[7; 5]);
    assert_eq!(a, [7, 7, 7, PLACEHOLDER, PLACEHOLDER]);
    assert_eq!(spans, [("x".to_string(), 3, 2)]);
    let (b, spans) = s.received(&[7; 4]);
    assert_eq!(b, [PLACEHOLDER, PLACEHOLDER, 7, 7]);
    assert_eq!(spans, [("x".to_string(), 0, 2)]);
    // the span is passed: later bytes are untouched
    assert_eq!(s.received(&[7; 4]).0, [7; 4]);
}

fn session() -> Transcript {
    Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(ident().bytes().to_vec()),
            Event::Recv {
                at: 0,
                bytes: vec![0x54, 0x43, 1, 2],
            },
            Event::Send(block0().bytes().to_vec()),
            Event::Recv {
                at: 0,
                bytes: vec![1, 2, 3],
            },
        ],
    )
}

fn drive(t: &mut impl StreamTransport) -> Vec<Vec<u8>> {
    let mut got = Vec::new();
    for e in session().events {
        match e {
            Event::Send(b) => t.send(crate::tests::frame(&b)).unwrap(),
            Event::Recv { .. } => got.push(t.recv(100).unwrap()),
            _ => {}
        }
    }
    got
}

#[test]
fn a_recorder_keeps_placeholders_and_private_spans_and_the_caller_still_gets_the_real_bytes() {
    let mut rec = Tap::record(session().stream_fake()).masking(Some(mask()));
    let got = drive(&mut rec);
    assert_eq!(got[0], [0x54, 0x43, 1, 2]);
    let t = rec.transcript(Kind::Stream);
    assert_eq!(
        t.events[1],
        Event::Recv {
            at: 0,
            bytes: vec![0x54, 0x43, PLACEHOLDER, PLACEHOLDER]
        }
    );
    // the other frames are as they were
    assert_eq!(t.events[0], session().events[0]);
    assert_eq!(t.events[2..], session().events[2..]);
    assert_eq!(t.redactions.len(), 1);
    let r = &t.redactions[0];
    assert_eq!(
        (r.key.as_str(), r.kind, r.event, r.offset, r.size),
        ("owner.name", RedactionKind::Private, 1, 2, 2)
    );
    // a transcript with a private span loads and validates, and replay leaves the span as it is
    let back = Transcript::from_json(&t.to_json()).unwrap();
    assert_eq!(back, t);
    assert_eq!(back.restored_fixed().events, t.events);
}

#[test]
fn host_values_and_private_spans_are_both_redacted() {
    let hosts = vec![HostValue {
        key: "host".into(),
        kind: GeneratedKind::HostName,
        bytes: vec![0x54],
    }];
    let mut rec = Tap::record(session().stream_fake())
        .redacting(hosts.clone())
        .masking(Some(mask()));
    drive(&mut rec);
    let t = rec.transcript(Kind::Stream);
    assert_eq!(t.redactions.len(), 3);
    let kinds: Vec<_> = t.redactions.iter().map(|r| r.kind).collect();
    assert!(kinds.contains(&RedactionKind::Private));
    assert!(kinds.contains(&RedactionKind::Host(GeneratedKind::HostName)));
    // the restore puts the host values back and leaves the private span as placeholder bytes
    let restored = t.restored(&hosts).unwrap();
    assert_eq!(
        restored.events[1],
        Event::Recv {
            at: 0,
            bytes: vec![0x54, 0x43, PLACEHOLDER, PLACEHOLDER]
        }
    );
}

#[test]
fn a_debug_capture_holds_the_placeholder_bytes() {
    let mut cap = Tap::capture(session().stream_fake(), Vec::new()).masking(Some(mask()));
    drive(&mut cap);
    let text = String::from_utf8(cap.into_writer()).unwrap();
    assert!(text.contains("recv 54432a2a"), "{text}");
    assert!(!text.contains("recv 54430102"), "{text}");
}

#[derive(Clone, Default)]
struct Sink(Rc<RefCell<Vec<u8>>>);

impl Write for Sink {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_wire_log_holds_the_placeholders_and_its_private_spans_survive_import_and_export() {
    let sink = Sink::default();
    let log = EventLog::create(sink.clone(), None).unwrap();
    let wire = Tap::wire(session().stream_fake(), &log, Kind::Stream)
        .unwrap()
        .masking(Some(mask()));
    let mut rec = Tap::record(wire).masking(Some(mask()));
    drive(&mut rec);
    let recorded = rec.transcript(Kind::Stream);
    let bytes = sink.0.borrow().clone();
    let imported = import(&bytes).unwrap().transcript;
    assert_eq!(
        imported.events[1],
        Event::Recv {
            at: 0,
            bytes: vec![0x54, 0x43, PLACEHOLDER, PLACEHOLDER]
        }
    );
    assert_eq!(imported.redactions, recorded.redactions);
    assert_eq!(imported.redactions[0].kind, RedactionKind::Private);
    // the log is the same as the export of the recorded transcript
    assert_eq!(bytes, export(&recorded));
    let again = import(&export(&imported)).unwrap().transcript;
    assert_eq!(again.redactions, imported.redactions);
}
