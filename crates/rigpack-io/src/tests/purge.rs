//! The typed purge control (schema transcript 0.1.1): its name, the fakes, the transcript, the capture and the
//! transports that refuse it. The serial transport's own test is in `serial.rs` (it needs the port double).

use serde_json::json;

use super::{ident, script, settings};
use crate::{
    Control, Event, Kind, PacketFake, PacketStream, PacketTransport, Recorder, StreamFake,
    StreamTransport, Tap, Transcript,
};

#[test]
fn the_purge_control_is_named_purge() {
    assert_eq!(Control::Purge.name(), "purge");
}

#[test]
fn the_stream_fake_lists_every_purge_in_order_and_a_purge_consumes_no_send() {
    let t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Control(Control::Purge),
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Recv {
                at: 5,
                bytes: vec![1],
            },
        ],
    );
    let mut f: StreamFake = t.stream_fake();
    f.apply(Control::Timeout(3)).unwrap();
    f.apply(Control::Purge).unwrap();
    assert_eq!(f.unconsumed_sends(), 1);
    f.apply(Control::Purge).unwrap();
    assert_eq!(f.unconsumed_sends(), 1, "a purge is not a send");
    assert_eq!(
        f.applied(),
        [Control::Timeout(3), Control::Purge, Control::Purge]
    );
    assert!(f.sent().is_empty());
    f.send(ident()).unwrap();
    assert_eq!(f.recv(10).unwrap(), vec![1]);
}

#[test]
fn a_purge_drops_what_the_fake_still_holds_of_a_chunked_answer() {
    let mut f = script(Kind::Stream)
        .stream_fake()
        .with_delivery(crate::Delivery::ByByte);
    f.send(ident()).unwrap();
    assert_eq!(f.recv(10).unwrap(), vec![1]);
    f.apply(Control::Purge).unwrap();
    assert_eq!(f.recv(10).unwrap(), vec![4]);
}

#[test]
fn the_packet_fake_records_a_purge() {
    let mut p: PacketFake = script(Kind::Packet).packet_fake();
    p.apply(Control::Purge).unwrap();
    assert_eq!(p.applied(), [Control::Purge]);
}

#[test]
fn the_packet_stream_adapter_passes_a_purge_on_and_holds_no_input_of_its_own() {
    let fake = script(Kind::Packet).packet_fake();
    let settings = rigpack_pack_toyclone::proto::protocol()
        .usb()
        .expect("toyclone declares usb settings")
        .clone();
    let mut s = PacketStream::new(fake, &settings);
    s.apply(Control::Purge).unwrap();
    assert!(s.vendor_requests(&Control::Purge).unwrap().is_empty());
    assert_eq!(s.into_inner().applied(), [Control::Purge]);
}

#[test]
fn a_purge_event_loads_saves_and_round_trips_in_a_transcript() {
    let mut t = Transcript::new(Kind::Stream, vec![Event::Control(Control::Purge)]);
    t.events.push(Event::Control(Control::Line(settings())));
    let text = t.to_json_string();
    assert!(text.contains(r#""kind":"purge""#) || text.contains(r#""kind": "purge""#));
    let again = Transcript::from_json_str(&text).unwrap();
    assert_eq!(again, t);
    assert_eq!(again.to_json_string(), text);
    let doc = json!({"schema_version": "1.0.0",
        "events": [{"control": {"kind": "purge"}}]});
    let loaded = Transcript::from_json(&doc).unwrap();
    assert_eq!(loaded.events, [Event::Control(Control::Purge)]);
}

#[test]
fn a_capture_of_a_session_with_a_purge_records_the_control_event() {
    let t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Recv {
                at: 0,
                bytes: vec![9, 9],
            },
            Event::Control(Control::Purge),
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Recv {
                at: 5,
                bytes: vec![1, 2, 3],
            },
        ],
    );
    let mut r: Recorder<_> = Tap::record(t.stream_fake());
    assert_eq!(r.recv(10).unwrap(), vec![9, 9]);
    r.apply(Control::Purge).unwrap();
    r.send(ident()).unwrap();
    r.recv(10).unwrap();
    let got = r.transcript(Kind::Stream);
    assert_eq!(got.events, t.events);
    // the text form of a capture carries it too, and parses back
    let mut c = Tap::capture(t.stream_fake(), Vec::new());
    c.recv(10).unwrap();
    c.apply(Control::Purge).unwrap();
    c.send(ident()).unwrap();
    c.recv(10).unwrap();
    let text = String::from_utf8(c.into_writer()).unwrap();
    let parsed = crate::parse_capture(&text, Kind::Stream).unwrap();
    assert_eq!(parsed.events, t.events);
}

#[cfg(feature = "usb")]
#[test]
fn a_usb_packet_transport_refuses_a_purge_and_no_kit_transport_maps_it_to_a_vendor_request() {
    use crate::usb::{PlainUsb, UsbAdapter};
    use crate::IoError;
    let e = PlainUsb.operation(&Control::Purge).unwrap_err();
    assert!(
        matches!(&e, IoError::Unsupported(m) if m.contains("purge")),
        "{e}"
    );
    assert!(PlainUsb
        .vendor_requests(&Control::Purge)
        .unwrap()
        .is_empty());
    let f = script(Kind::Stream).stream_fake();
    assert!(StreamTransport::vendor_requests(&f, &Control::Purge)
        .unwrap()
        .is_empty());
    let p = script(Kind::Packet).packet_fake();
    assert!(PacketTransport::vendor_requests(&p, &Control::Purge)
        .unwrap()
        .is_empty());
}
