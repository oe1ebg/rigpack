use serde_json::json;

use super::script;
use crate::{Control, Event, IoError, Kind, Transcript};

fn load(v: serde_json::Value) -> Result<Transcript, IoError> {
    Transcript::from_json(&v)
}

fn event_of(e: IoError) -> usize {
    match e {
        IoError::Transcript { event, .. } => event,
        other => panic!("{other}"),
    }
}

#[test]
fn a_transcript_survives_load_save_load() {
    let mut t = script(Kind::Packet);
    t.description = Some("demo".into());
    t.events.push(Event::Tick(30));
    t.events.push(Event::Disconnect);
    t.events
        .push(Event::Control(Control::Line(super::settings())));
    t.events.push(Event::Control(Control::ModemLines {
        dtr: true,
        rts: false,
    }));
    t.events.push(Event::Control(Control::Timeout(40)));
    t.events.push(Event::Control(Control::Reset));
    let text = t.to_json_string();
    let again = Transcript::from_json_str(&text).unwrap();
    assert_eq!(again, t);
    assert_eq!(again.to_json_string(), text);
}

#[test]
fn the_defaults_and_other_top_level_keys() {
    let t = load(json!({"schema_version": "1.0.0", "events": [], "machine": "x", "outcome": {}}))
        .unwrap();
    assert_eq!(t, Transcript::default());
    assert_eq!(t.kind, Kind::Stream);
}

#[test]
fn bad_documents_are_refused_naming_the_event() {
    let v = "1.0.0";
    let cases = [
        (
            json!({"schema_version": v, "events": [{"send": "00"}, {"send": "abc"}]}),
            1,
        ),
        (json!({"schema_version": v, "events": [{"send": "AB"}]}), 0),
        (
            json!({"schema_version": v, "events": [{"tick": 1}, {"tick": 1}, {"nope": 1}]}),
            2,
        ),
        (
            json!({"schema_version": v, "events": [{"send": "00", "tick": 1}]}),
            0,
        ),
        (json!({"schema_version": v, "events": [{"recv": "00"}]}), 0),
        (
            json!({"schema_version": v, "events": [{"control": {"kind": "line"}}]}),
            0,
        ),
        (json!({"schema_version": "0.9.0", "events": []}), 0),
        (json!({"events": []}), 0),
        (
            json!({"schema_version": v, "events": [], "kind": "bulk"}),
            0,
        ),
        (json!({"schema_version": v}), 0),
    ];
    for (doc, event) in cases {
        let e = load(doc.clone()).unwrap_err();
        assert_eq!(event_of(e), event, "{doc}");
    }
    let e = Transcript::from_json_str("{").unwrap_err();
    assert_eq!(event_of(e), 0);
}

#[test]
fn control_values_are_checked() {
    let bad = [
        json!({"kind": "line", "rate": 9600, "data_bits": 8, "parity": "mark", "stop_bits": 1}),
        json!({"kind": "line", "rate": 99999999999u64, "data_bits": 8, "parity": "odd", "stop_bits": 1}),
        json!({"kind": "line", "rate": 9600, "data_bits": 300, "parity": "odd", "stop_bits": 1}),
    ];
    for c in bad {
        let doc = json!({"schema_version": "1.0.0", "events": [{"control": c}]});
        assert!(load(doc).is_err());
    }
    let e = super::super::transcript::control_from_json(&json!({"kind": "x"}), 3).unwrap_err();
    assert_eq!(event_of(e), 3);
    let e = super::super::transcript::control_from_json(&json!({"kind": "modem"}), 4).unwrap_err();
    assert_eq!(event_of(e), 4);
    let e =
        super::super::transcript::control_from_json(&json!({"kind": "timeout"}), 5).unwrap_err();
    assert_eq!(event_of(e), 5);
}

#[test]
fn replay_builds_the_fakes() {
    use crate::{PacketTransport, StreamTransport};
    let t = script(Kind::Stream);
    let mut s = t.stream_fake();
    s.send(super::ident()).unwrap();
    assert_eq!(s.recv(100).unwrap(), vec![1, 2, 3]);
    let mut p = t.packet_fake();
    p.send(super::ident()).unwrap();
    assert_eq!(p.recv(100, 16).unwrap(), vec![1, 2, 3]);
}
