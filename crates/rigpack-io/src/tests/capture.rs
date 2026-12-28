use std::io::{self, Write};

use super::{block0, ident, script, settings};
use crate::{
    parse_capture, Capture, Control, Event, IoError, Kind, PacketTransport, Recorder,
    StreamTransport, Tap,
};

fn run_stream(t: &mut impl StreamTransport) {
    t.apply(Control::Line(settings())).unwrap();
    t.send(ident()).unwrap();
    t.recv(100).unwrap();
    t.recv(100).unwrap();
    t.send(block0()).unwrap();
    t.recv(100).unwrap();
}

#[test]
fn a_recorder_over_a_fake_reproduces_its_script() {
    let t = script(Kind::Stream);
    let mut r: Recorder<_> = Tap::record(t.stream_fake());
    run_stream(&mut r);
    let got = r.transcript(Kind::Stream);
    assert_eq!(got.events[0], Event::Control(Control::Line(settings())));
    assert_eq!(got.events[1..], t.events[..]);
}

#[test]
fn a_recorder_notes_timeouts_and_disconnects_and_passes_errors_through() {
    let mut t = script(Kind::Stream);
    t.events.push(Event::Disconnect);
    let mut r = Tap::record(t.stream_fake());
    r.send(ident()).unwrap();
    r.recv(100).unwrap();
    r.recv(100).unwrap();
    assert!(matches!(r.recv(50), Err(IoError::Timeout)));
    assert!(r.send(ident()).is_err());
    r.send(block0()).unwrap();
    r.recv(100).unwrap();
    assert!(matches!(r.recv(100), Err(IoError::Disconnected)));
    assert_eq!(r.now(), 50);
    let got = r.transcript(Kind::Stream).events;
    assert_eq!(got[3], Event::Tick(50));
    assert_eq!(got.last(), Some(&Event::Disconnect));
    assert_eq!(got.len(), 7);
}

#[test]
fn a_recorder_over_a_packet_fake() {
    let t = script(Kind::Packet);
    let mut r = Tap::record(t.packet_fake());
    r.apply(Control::Timeout(3)).unwrap();
    r.send(ident()).unwrap();
    r.recv(100, 16).unwrap();
    r.recv(100, 16).unwrap();
    r.send(block0()).unwrap();
    r.recv(100, 16).unwrap();
    assert!(matches!(r.recv(100, 16), Err(IoError::Timeout)));
    r.reset().unwrap();
    assert_eq!(r.now(), 120);
    let got = r.transcript(Kind::Packet);
    assert_eq!(got.events[1..6], t.events[..]);
    assert_eq!(got.events[6], Event::Tick(120));
    assert_eq!(got.events[7], Event::Control(Control::Reset));
}

#[test]
fn a_capture_names_the_gate_path_and_entry_and_parses_back() {
    let t = script(Kind::Stream);
    let mut c = Capture::capture(t.stream_fake(), Vec::new());
    run_stream(&mut c);
    assert!(matches!(c.recv(150), Err(IoError::Timeout)));
    let text = String::from_utf8(c.into_writer()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].starts_with("0 control {"));
    assert!(lines[1].starts_with("0 send 54433f0d0a path=read entry="));
    assert!(!lines[1].ends_with("entry="));
    assert_eq!(lines[2], "5 recv 010203");
    assert_eq!(lines.last(), Some(&"150 timeout"));
    let parsed = parse_capture(&format!("# a comment\n\n{text}"), Kind::Stream).unwrap();
    let mut want = vec![Event::Control(Control::Line(settings()))];
    want.extend(t.events.clone());
    want.push(Event::Tick(150));
    assert_eq!(parsed.events, want);
}

#[test]
fn a_capture_of_a_packet_run_and_of_a_failed_send() {
    let t = script(Kind::Packet);
    let mut c = Tap::capture(t.packet_fake(), Vec::new());
    assert!(c.send(block0()).is_err());
    c.send(ident()).unwrap();
    c.reset().unwrap();
    c.apply(Control::ModemLines {
        dtr: true,
        rts: true,
    })
    .unwrap();
    assert!(matches!(c.recv(1, 1), Err(IoError::Timeout)));
    let text = String::from_utf8(c.into_writer()).unwrap();
    assert_eq!(text.lines().count(), 4);
    let p = parse_capture(&text, Kind::Packet).unwrap();
    assert_eq!(p.kind, Kind::Packet);
    assert_eq!(p.events.len(), 4);
}

#[test]
fn a_capture_of_a_disconnect() {
    let mut t = script(Kind::Stream);
    t.events.truncate(1);
    t.events.push(Event::Disconnect);
    let mut c = Tap::capture(t.stream_fake(), Vec::new());
    c.send(ident()).unwrap();
    assert!(c.recv(10).is_err());
    let text = String::from_utf8(c.into_writer()).unwrap();
    assert!(text.ends_with("0 disconnect\n"));
    let p = parse_capture(&text, Kind::Stream).unwrap();
    assert_eq!(p.events.last(), Some(&Event::Disconnect));
}

#[test]
fn a_failing_writer_is_an_io_error() {
    struct Broken;
    impl Write for Broken {
        fn write(&mut self, _: &[u8]) -> io::Result<usize> {
            Err(io::Error::other("full"))
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut c = Tap::capture(script(Kind::Stream).stream_fake(), Broken);
    let e = c.send(ident()).unwrap_err();
    assert!(matches!(&e, IoError::Io { operation, .. } if operation == "capture"));
    assert!(e.to_string().contains("full"));
}

#[test]
fn bad_capture_lines_are_refused_naming_the_event() {
    let cases = [
        ("0 send 54433f0d0a\n5 recv 0g\n", 1),
        ("x recv 00\n", 0),
        ("5\n", 0),
        ("5 sing 00\n", 0),
        ("5 control {\n", 0),
        ("5 control {\"kind\": \"nope\"}\n", 0),
        ("0 send abc\n", 0),
    ];
    for (text, event) in cases {
        match parse_capture(text, Kind::Stream) {
            Err(IoError::Transcript { event: e, .. }) => assert_eq!(e, event, "{text}"),
            other => panic!("{text}: {other:?}"),
        }
    }
    // a send without a verdict, as an older capture wrote it
    let t = parse_capture("1 send 00\n2 disconnect\n", Kind::Stream).unwrap();
    assert_eq!(t.events, vec![Event::Send(vec![0]), Event::Disconnect]);
}

#[test]
fn a_bad_capture_line_names_its_physical_line_and_never_quotes_it() {
    use crate::capture::parse_capture;
    for (text, line, fault) in [
        ("# c\n\nZQXMARK\n", 3, "no time"),
        ("# c\n\n5\n", 3, "no event"),
        ("# c\n5 ZQXMARK\n", 2, "unknown event"),
        ("\n\n5 send ZQXMARK\n", 3, "bad hex"),
        ("5 control {ZQXMARK\n", 1, "bad control"),
    ] {
        let e = parse_capture(text, Kind::Stream).unwrap_err().to_string();
        assert!(e.contains(&format!("capture line {line}: ")), "{e}");
        assert!(e.contains(fault), "{e}");
        assert!(!e.contains("ZQXMARK"), "{e}");
    }
    let e = parse_capture(
        "1 control {\"kind\":\"line\",\"parity\":\"none\",\"rate\":97531864209,\"data_bits\":8,\"stop_bits\":1}\n",
        Kind::Stream,
    )
    .unwrap_err()
    .to_string();
    assert!(!e.contains("97531864209"), "{e}");
    assert!(e.contains("capture line 1: "), "{e}");
    let e = parse_capture("\n5 control {\"kind\":\"x\"}\n", Kind::Stream)
        .unwrap_err()
        .to_string();
    assert!(e.contains("capture line 2: "), "{e}");
}

#[test]
fn a_bad_control_line_states_its_reason_once_and_holds_no_content() {
    use crate::capture::parse_capture;
    let e = parse_capture(
        "3 control {\"kind\":\"line\",\"parity\":\"none\",\"rate\":97531864209,\"data_bits\":8,\"stop_bits\":1}\n",
        Kind::Stream,
    )
    .unwrap_err()
    .to_string();
    assert!(e.contains("capture line 1: "), "{e}");
    assert_eq!(e.matches("control: rate is too large").count(), 1, "{e}");
    assert_eq!(e.matches("transcript event").count(), 1, "{e}");
    assert!(!e.contains("97531864209"), "{e}");
}
