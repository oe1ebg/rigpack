//! The device-info read (SPEC R10, R20; schema 0.3.21, capability P47), against the recorded scenarios of
//! `conformance/toypacket/device_info/`: every record that the declared entries need is read in a session of its own,
//! the private entries stay out of the output unless asked for, and their bytes are placeholder bytes in the recorded
//! wire log and the debug capture whether or not they were asked for.

use std::cell::RefCell;
use std::fs;
use std::io::Write;
use std::rc::Rc;

use serde_json::Value;

use rigpack_io::capture::Tap;
use rigpack_io::device_info::{
    holds_private, read_device_info, read_device_info_packets, DeviceInfoError, PrivateMask,
};
use rigpack_io::pcapng::import;
use rigpack_io::{
    DynPacket, Event, EventLog, FakeOpener, FakePacketOpener, IoError, Kind, PacketOpener,
    PacketTransport, Transcript,
};
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{DriverPack, Identity};

use super::driver::Counted;
use super::root;

const PLACEHOLDER: u8 = 0x2a;

fn json(path: &str) -> Value {
    serde_json::from_str(
        &fs::read_to_string(root().join("toypacket/device_info").join(path)).unwrap(),
    )
    .unwrap()
}

fn sessions(scenario: &str) -> Vec<Transcript> {
    (1..=3)
        .map(|n| {
            let doc = json(&format!("{scenario}/{n:02}-record.json"));
            rigpack_spec::schema::validate("transcript.schema.json", &doc, scenario).unwrap();
            Transcript::from_json(&doc).unwrap()
        })
        .collect()
}

fn redacted(scenario: &str) -> Vec<Transcript> {
    (1..=3)
        .map(|n| {
            let doc = json(&format!("{scenario}/redacted/{n:02}-record.json"));
            rigpack_spec::schema::validate("transcript.schema.json", &doc, scenario).unwrap();
            Transcript::from_json(&doc).unwrap()
        })
        .collect()
}

fn identity() -> Identity {
    let doc = json("ok/01-record.json");
    let image = fs::read(root().join(doc["driver"]["image"].as_str().unwrap())).unwrap();
    TpGate::identity(&image).unwrap()
}

#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// An opener whose every transport is watched by a wire log and a debug capture, both with the private mask.
struct Watched {
    inner: FakePacketOpener,
    log: EventLog<Shared>,
    capture: Shared,
    mask: Option<PrivateMask>,
}

impl PacketOpener for Watched {
    fn open(&mut self) -> Result<Box<dyn PacketTransport>, IoError> {
        let t: Box<dyn PacketTransport> = Box::new(
            Tap::capture(DynPacket(self.inner.open()?), self.capture.clone())
                .masking(self.mask.clone()),
        );
        Ok(Box::new(
            Tap::wire(DynPacket(t), &self.log, Kind::Packet)?.masking(self.mask.clone()),
        ))
    }
}

struct Run {
    result: Result<rigpack_io::device_info::DeviceInfo, DeviceInfoError>,
    wire: Vec<u8>,
    capture: String,
    attempts: usize,
}

fn run(sessions: Vec<Transcript>, include_private: bool) -> Run {
    let wire = Shared::default();
    let mut opener = Watched {
        inner: FakePacketOpener::new(sessions),
        log: EventLog::create(wire.clone(), None).unwrap(),
        capture: Shared::default(),
        mask: PrivateMask::of_pack::<TpGate>(),
    };
    assert!(opener.mask.is_some());
    let result = read_device_info_packets::<TpGate>(
        &identity(),
        include_private,
        &mut opener,
        &mut Counted(0),
    );
    let attempts = opener.inner.attempts();
    let capture = String::from_utf8(opener.capture.0.borrow().clone()).unwrap();
    let wire = wire.0.borrow().clone();
    Run {
        result,
        wire,
        capture,
        attempts,
    }
}

const PRIVATE_VALUES: [&str; 2] = [
    "534e34373131",             // the serial, as ASCII hex
    "4d00780020004f0077006c00", // the owner, as UTF-16LE hex
];

#[test]
fn the_output_without_and_with_the_request_is_the_expected_one() {
    let expected = json("ok/expected.json");
    for (key, include) in [("without_private", false), ("with_private", true)] {
        let r = run(sessions("ok"), include);
        let info = r.result.unwrap_or_else(|e| panic!("{key}: {e}"));
        assert_eq!(info.to_json(), expected[key], "{key}");
        // one session per record, each with one request and one answer
        assert_eq!(r.attempts, 3, "{key}");
        let text = info.to_json().to_string();
        let shown = PRIVATE_VALUES.iter().any(|_| text.contains("SN4711"));
        assert_eq!(shown, include, "{key}");
    }
    let without = expected["without_private"].to_string();
    assert!(!without.contains("SN4711") && !without.contains("Mx Owl"));
    assert_eq!(
        expected["without_private"]["left_out"],
        serde_json::json!(["info.serial", "info.owner"])
    );
}

#[test]
fn the_recordings_hold_placeholder_bytes_for_the_private_entries_with_and_without_the_request() {
    let want = redacted("ok");
    for include in [false, true] {
        let r = run(sessions("ok"), include);
        r.result.unwrap();
        // the wire log: no private value, placeholders where the private entries sit, the same redactions as expected
        let hex: String = r.wire.iter().map(|b| format!("{b:02x}")).collect();
        for v in PRIVATE_VALUES {
            assert!(!hex.contains(v), "include={include}: {v} in the wire log");
            assert!(
                !r.capture.contains(v),
                "include={include}: {v} in the capture"
            );
        }
        let log = import(&r.wire).unwrap().transcript;
        let frames = |events: &[Event]| -> Vec<Event> {
            events
                .iter()
                .filter(|e| matches!(e, Event::Send(_) | Event::Recv { .. }))
                .map(|e| match e {
                    Event::Recv { bytes, .. } => Event::Recv {
                        at: 0,
                        bytes: bytes.clone(),
                    },
                    other => other.clone(),
                })
                .collect()
        };
        let expected_events: Vec<Event> = want.iter().flat_map(|t| frames(&t.events)).collect();
        assert_eq!(frames(&log.events), expected_events, "include={include}");
        let mut seen = Vec::new();
        for r in &log.redactions {
            let before = log.events[..r.event]
                .iter()
                .filter(|e| matches!(e, Event::Send(_) | Event::Recv { .. }))
                .count();
            seen.push((r.key.clone(), r.kind.name(), before, r.offset, r.size));
        }
        let mut expected_spans = Vec::new();
        let mut before = 0;
        for t in &want {
            for r in &t.redactions {
                expected_spans.push((
                    r.key.clone(),
                    r.kind.name(),
                    before + r.event,
                    r.offset,
                    r.size,
                ));
            }
            before += t.events.len();
        }
        assert_eq!(seen, expected_spans, "include={include}");
        assert_eq!(seen.len(), 2);
        assert!(seen.iter().all(|s| s.1 == "private"));
        // the debug capture shows placeholders at the same places
        let cap_recv: Vec<&str> = r
            .capture
            .lines()
            .filter(|l| l.contains(" recv "))
            .map(|l| l.rsplit(' ').next().unwrap())
            .collect();
        let want_recv: Vec<String> = want
            .iter()
            .flat_map(|t| t.events.iter())
            .filter_map(|e| match e {
                Event::Recv { bytes, .. } => {
                    Some(bytes.iter().map(|b| format!("{b:02x}")).collect::<String>())
                }
                _ => None,
            })
            .collect();
        assert_eq!(cap_recv, want_recv, "include={include}");
        assert!(want_recv.iter().any(|h| h.contains("2a2a2a2a")));
    }
}

#[test]
fn the_expected_transcripts_are_the_unredacted_ones_with_placeholders_at_the_private_spans() {
    let (plain, red) = (sessions("ok"), redacted("ok"));
    for (p, r) in plain.iter().zip(&red) {
        assert_eq!(p.events.len(), r.events.len());
        for (a, b) in p.events.iter().zip(&r.events) {
            match (a, b) {
                (Event::Recv { bytes: x, .. }, Event::Recv { bytes: y, .. }) => {
                    let spans: Vec<_> = r.redactions.iter().collect();
                    for (i, (u, v)) in x.iter().zip(y).enumerate() {
                        let inside = spans.iter().any(|s| i >= s.offset && i < s.offset + s.size);
                        assert_eq!(*v == PLACEHOLDER && inside, inside);
                        if !inside {
                            assert_eq!(u, v);
                        }
                    }
                }
                _ => assert_eq!(a, b),
            }
        }
    }
}

#[test]
fn a_short_answer_ends_the_read_naming_the_entry_and_returns_no_partial_result() {
    let want = json("short_answer/expected.json");
    let r = run(sessions("short_answer"), false);
    let e = r.result.unwrap_err();
    assert!(matches!(e, DeviceInfoError::Decode(_)), "{e}");
    assert!(
        e.to_string()
            .contains(want["error_contains"].as_str().unwrap()),
        "{e}"
    );
}

#[test]
fn a_failed_record_read_ends_the_device_info_read_with_that_error() {
    let mut s = sessions("ok");
    // the answer of the second record does not belong to its request
    let doc = json("ok/01-record.json");
    let other = Transcript::from_json(&doc).unwrap();
    s[1] = Transcript::new(
        Kind::Packet,
        vec![s[1].events[0].clone(), other.events[1].clone()],
    );
    let r = run(s, true);
    let e = r.result.unwrap_err();
    assert!(matches!(e, DeviceInfoError::Read(_)), "{e}");
}

#[test]
fn a_pack_without_a_declared_list_is_refused_before_anything_is_opened() {
    let image = fs::read(root().join("toyclone/files/image_a_basic.tcimg")).unwrap();
    let identity = TcGate::identity(&image).unwrap();
    let mut opener = FakeOpener::new(Vec::new());
    let e = read_device_info::<TcGate>(&identity, false, &mut opener, &mut Counted(0)).unwrap_err();
    assert!(matches!(e, DeviceInfoError::NotDeclared { .. }), "{e}");
    assert!(e.to_string().contains("no device-info"), "{e}");
    assert_eq!(opener.attempts(), 0);
    assert!(PrivateMask::of_pack::<TcGate>().is_none());
}

#[test]
fn a_record_that_holds_a_private_entry_is_known_to_the_pack() {
    assert!(holds_private::<TpGate>(1, 4));
    assert!(holds_private::<TpGate>(2, 5));
    assert!(!holds_private::<TpGate>(3, 6));
    assert!(!holds_private::<TpGate>(1, 0));
    assert!(!holds_private::<TcGate>(1, 0));
}
