use super::{block0, ident, script, settings};
use crate::{
    Control, Delivery, Event, Injection, InjectionKind, IoError, Kind, PacketFake, PacketTransport,
    StreamFake, StreamTransport, Transcript,
};

fn stream() -> StreamFake {
    script(Kind::Stream).stream_fake()
}

fn packet() -> PacketFake {
    script(Kind::Packet).packet_fake()
}

fn inject(send: usize, kind: InjectionKind) -> Injection {
    Injection { send, kind }
}

/// Everything the stream fake delivers for the first answer: the bytes and the clock after each receive.
fn drain(f: &mut StreamFake) -> (Vec<u8>, Vec<u64>) {
    let (mut all, mut times) = (Vec::new(), Vec::new());
    f.send(ident()).unwrap();
    while let Ok(b) = f.recv(10) {
        all.extend(b);
        times.push(f.now());
    }
    (all, times)
}

#[test]
fn each_control_is_applied_and_recorded_on_both_fakes() {
    let controls = [
        Control::Line(settings()),
        Control::ModemLines {
            dtr: true,
            rts: false,
        },
        Control::Timeout(75),
    ];
    let mut s = stream();
    let mut p = packet();
    for c in controls.clone() {
        s.apply(c.clone()).unwrap();
        p.apply(c).unwrap();
    }
    assert_eq!(s.applied(), controls);
    assert_eq!(p.applied(), controls);
    assert_eq!(s.read_timeout(), Some(75));
    p.reset().unwrap();
    p.apply(Control::Reset).unwrap();
    assert_eq!(&p.applied()[3..], [Control::Reset, Control::Reset]);
    for c in controls {
        assert!(!c.name().is_empty());
    }
    assert_eq!(Control::Reset.name(), "reset");
}

#[test]
fn a_packet_only_control_on_a_stream_transport_is_unsupported() {
    let mut s = stream();
    assert!(matches!(
        s.apply(Control::Reset),
        Err(IoError::Unsupported(_))
    ));
    assert!(s.applied().is_empty());
}

#[test]
fn a_script_control_is_consumed_when_applied() {
    let t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Control(Control::Timeout(5)),
            Event::Control(Control::Reset),
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Control(Control::Reset),
            Event::Recv {
                at: 3,
                bytes: vec![1],
            },
        ],
    );
    let mut f = t.stream_fake();
    f.apply(Control::Timeout(5)).unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(10).unwrap(), vec![1]);
}

#[test]
fn the_clock_follows_the_script_and_a_wait_without_an_answer_ends_at_the_deadline() {
    let mut f = stream();
    f.send(ident()).unwrap();
    assert_eq!(f.now(), 0);
    assert_eq!(f.recv(100).unwrap(), vec![1, 2, 3]);
    assert_eq!(f.now(), 5);
    assert_eq!(f.recv(100).unwrap(), vec![4, 5]);
    assert_eq!(f.now(), 9);
    // the next event is a send: nothing is due
    assert!(matches!(f.recv(50), Err(IoError::Timeout)));
    assert_eq!(f.now(), 50);
    // a deadline in the past does not run the clock back
    assert!(matches!(f.recv(10), Err(IoError::Timeout)));
    assert_eq!(f.now(), 50);
    f.send(block0()).unwrap();
    // the answer is at 20, later than the deadline
    assert!(f.recv(60).is_ok());
    assert_eq!(f.now(), 50);
    assert_eq!(f.sent().len(), 2);
    assert_eq!(f.sent()[0].bytes, [0x54, 0x43, 0x3f, 0x0d, 0x0a]);
    assert!(!f.sent()[0].entry.is_empty());
    assert_eq!(f.unconsumed_sends(), 0);
}

#[test]
fn an_answer_after_the_deadline_waits() {
    let mut f = stream();
    f.send(ident()).unwrap();
    assert!(matches!(f.recv(2), Err(IoError::Timeout)));
    assert_eq!(f.now(), 2);
    assert_eq!(f.recv(5).unwrap(), vec![1, 2, 3]);
}

#[test]
fn a_recorded_tick_ends_the_wait() {
    let t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Tick(30),
            Event::Tick(90),
        ],
    );
    let mut f = t.stream_fake();
    f.send(ident()).unwrap();
    assert!(matches!(f.recv(40), Err(IoError::Timeout)));
    assert_eq!(f.now(), 40);
    // the second tick is beyond this deadline and stays
    assert!(matches!(f.recv(50), Err(IoError::Timeout)));
    assert_eq!(f.now(), 50);
    let mut p = t.packet_fake();
    p.send(ident()).unwrap();
    assert!(matches!(p.recv(40, 8), Err(IoError::Timeout)));
    assert_eq!(p.now(), 40);
}

#[test]
fn a_wrong_frame_is_unexpected_and_names_the_send() {
    let mut f = stream();
    f.send(ident()).unwrap();
    let e = f.send(ident()).unwrap_err();
    assert!(matches!(
        &e,
        IoError::UnexpectedFrame { index: 1, expected, got }
            if expected.is_empty() && got == "54433f0d0a"
    ));
    let mut f = stream();
    let e = f.send(block0()).unwrap_err();
    assert!(matches!(
        &e,
        IoError::UnexpectedFrame { index: 0, expected, got }
            if expected == "54433f0d0a" && got == "520000010053"
    ));
    assert!(e.to_string().contains("send 0"));
    let mut f = packet();
    assert!(f.send(block0()).is_err());
    // an exhausted script expects nothing
    let mut f = Transcript::default().packet_fake();
    assert!(f.send(ident()).is_err());
}

#[test]
fn a_disconnect_ends_every_later_call() {
    let t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Disconnect,
        ],
    );
    let mut f = t.stream_fake();
    f.send(ident()).unwrap();
    assert!(matches!(f.recv(10), Err(IoError::Disconnected)));
    assert!(f.is_disconnected());
    assert!(matches!(f.recv(10), Err(IoError::Disconnected)));
    assert!(matches!(f.send(ident()), Err(IoError::Disconnected)));
    assert!(matches!(
        f.apply(Control::Timeout(1)),
        Err(IoError::Disconnected)
    ));
    // a disconnect met by a send
    let t = Transcript::new(Kind::Packet, vec![Event::Disconnect]);
    let mut p = t.packet_fake();
    assert!(matches!(p.send(ident()), Err(IoError::Disconnected)));
    assert!(matches!(p.recv(1, 1), Err(IoError::Disconnected)));
    assert!(matches!(p.reset(), Err(IoError::Disconnected)));
}

#[test]
fn a_send_handed_to_a_disconnected_link_is_refused_counted_and_not_recorded() {
    let t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(vec![0x54, 0x43, 0x3f, 0x0d, 0x0a]),
            Event::Disconnect,
        ],
    );
    let mut f = t.stream_fake();
    f.send(ident()).unwrap();
    assert_eq!(f.refused_sends(), 0);
    assert!(matches!(f.recv(10), Err(IoError::Disconnected)));
    assert!(matches!(f.send(ident()), Err(IoError::Disconnected)));
    assert_eq!(f.refused_sends(), 1);
    assert_eq!(f.sent().len(), 1);
    // a disconnect met by a send counts too
    let t = Transcript::new(Kind::Packet, vec![Event::Disconnect]);
    let mut p = t.packet_fake();
    assert!(p.send(ident()).is_err());
    assert_eq!(p.refused_sends(), 1);
    assert!(p.sent().is_empty());
}

#[test]
fn the_three_delivery_modes_give_the_same_bytes_at_the_same_times() {
    let (bytes, times) = drain(&mut stream());
    assert_eq!(bytes, [1, 2, 3, 4, 5]);
    assert_eq!(times, [5, 9]);
    let (bytes, times) = drain(&mut stream().with_delivery(Delivery::ByByte));
    assert_eq!(bytes, [1, 2, 3, 4, 5]);
    assert_eq!(times, [5, 5, 5, 9, 9]);
    let (bytes, times) = drain(&mut stream().with_delivery(Delivery::Chunks(2)));
    assert_eq!(bytes, [1, 2, 3, 4, 5]);
    assert_eq!(times, [5, 5, 9]);
    let (bytes, _) = drain(&mut stream().with_delivery(Delivery::Chunks(0)));
    assert_eq!(bytes, [1, 2, 3, 4, 5]);
}

#[test]
fn a_packet_is_one_event_truncated_to_the_buffer() {
    let mut p = packet();
    p.send(ident()).unwrap();
    assert_eq!(p.recv(100, 2).unwrap(), vec![1, 2]);
    assert_eq!(p.recv(100, 16).unwrap(), vec![4, 5]);
    let t = Transcript::new(
        Kind::Packet,
        vec![Event::Recv {
            at: 1,
            bytes: vec![],
        }],
    );
    assert_eq!(t.packet_fake().recv(5, 8).unwrap(), Vec::<u8>::new());
    assert_eq!(t.stream_fake().recv(5).unwrap(), Vec::<u8>::new());
}

#[test]
fn an_injected_drop_times_out_at_the_deadline() {
    let mut f = stream()
        .with_injection(inject(0, InjectionKind::Drop))
        .unwrap();
    f.send(ident()).unwrap();
    assert!(matches!(f.recv(40), Err(IoError::Timeout)));
    assert_eq!(f.now(), 40);
    let mut p = packet()
        .with_injection(inject(0, InjectionKind::Drop))
        .unwrap();
    p.send(ident()).unwrap();
    assert!(matches!(p.recv(40, 8), Err(IoError::Timeout)));
    assert_eq!(p.now(), 40);
}

#[test]
fn an_injected_replacement_is_the_answer() {
    let mut f = stream()
        .with_injection(inject(0, InjectionKind::Replace(vec![0x15, 0x16])))
        .unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(100).unwrap(), vec![0x15, 0x16]);
    assert_eq!(f.now(), 5);
    assert!(matches!(f.recv(30), Err(IoError::Timeout)));
    let mut p = packet()
        .with_injection(inject(0, InjectionKind::Replace(vec![7])))
        .unwrap();
    p.send(ident()).unwrap();
    assert_eq!(p.recv(100, 8).unwrap(), vec![7]);
    // a send without an answer cannot be replaced
    let t = Transcript::new(Kind::Stream, vec![Event::Send(vec![1])]);
    assert!(t
        .stream_fake()
        .with_injection(inject(0, InjectionKind::Replace(vec![1])))
        .is_err());
}

#[test]
fn an_injected_truncation_cuts_the_answer() {
    let mut f = stream()
        .with_injection(inject(0, InjectionKind::Truncate(4)))
        .unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(100).unwrap(), vec![1, 2, 3]);
    assert_eq!(f.recv(100).unwrap(), vec![4]);
    assert!(matches!(f.recv(100), Err(IoError::Timeout)));
    let mut f = stream()
        .with_injection(inject(0, InjectionKind::Truncate(2)))
        .unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(100).unwrap(), vec![1, 2]);
    assert!(matches!(f.recv(100), Err(IoError::Timeout)));
}

#[test]
fn an_injected_xor_changes_one_byte() {
    let mut f = stream()
        .with_injection(inject(
            0,
            InjectionKind::Xor {
                offset: 4,
                mask: 0xff,
            },
        ))
        .unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(100).unwrap(), vec![1, 2, 3]);
    assert_eq!(f.recv(100).unwrap(), vec![4, 0xfa]);
    let mut f = stream()
        .with_injection(inject(0, InjectionKind::Xor { offset: 1, mask: 1 }))
        .unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(100).unwrap(), vec![1, 3, 3]);
    assert!(stream()
        .with_injection(inject(0, InjectionKind::Xor { offset: 5, mask: 1 }))
        .is_err());
}

#[test]
fn an_injected_disconnect_ends_the_session() {
    let mut f = stream()
        .with_injection(inject(1, InjectionKind::Disconnect))
        .unwrap();
    f.send(ident()).unwrap();
    assert_eq!(f.recv(100).unwrap(), vec![1, 2, 3]);
    assert_eq!(f.recv(100).unwrap(), vec![4, 5]);
    f.send(block0()).unwrap();
    assert!(matches!(f.recv(100), Err(IoError::Disconnected)));
    assert!(matches!(f.recv(100), Err(IoError::Disconnected)));
}

#[test]
fn injections_are_refused_for_a_missing_send_and_after_the_start() {
    assert!(stream()
        .with_injection(inject(2, InjectionKind::Drop))
        .is_err());
    let mut f = stream();
    f.send(ident()).unwrap();
    assert!(f.with_injection(inject(0, InjectionKind::Drop)).is_err());
}

#[test]
fn the_fake_opener_hands_out_one_fake_per_transcript_and_fails_on_a_disconnect() {
    use crate::{FakeOpener, Opener};
    let gone = Transcript::new(Kind::Stream, vec![Event::Disconnect]);
    let mut opener =
        FakeOpener::new(vec![gone, script(Kind::Stream)]).with_delivery(Delivery::ByByte);
    assert!(matches!(opener.open().err(), Some(IoError::Disconnected)));
    let mut link = opener.open().unwrap();
    link.apply(Control::Timeout(5)).unwrap();
    link.send(super::ident()).unwrap();
    assert_eq!(link.recv(100).unwrap(), vec![1]);
    assert_eq!(link.now(), 5);
    assert!(matches!(opener.open().err(), Some(IoError::Disconnected)));
    assert_eq!(opener.attempts(), 3);
    assert_eq!(opener.links().len(), 1);
    let fake = opener.links()[0].borrow();
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.read_timeout(), Some(5));
}

#[test]
fn the_fake_packet_opener_hands_out_one_packet_fake_per_transcript_and_fails_on_a_disconnect() {
    use crate::{FakePacketOpener, PacketOpener};
    let gone = Transcript::new(Kind::Packet, vec![Event::Disconnect]);
    let mut opener = FakePacketOpener::new(vec![gone, script(Kind::Packet)]);
    assert!(matches!(opener.open().err(), Some(IoError::Disconnected)));
    let mut link = opener.open().unwrap();
    link.apply(Control::Timeout(5)).unwrap();
    link.reset().unwrap();
    link.send(super::ident()).unwrap();
    assert_eq!(link.recv(100, 2).unwrap(), vec![1, 2]);
    assert_eq!(link.now(), 5);
    assert!(matches!(opener.open().err(), Some(IoError::Disconnected)));
    assert_eq!(opener.attempts(), 3);
    assert_eq!(opener.links().len(), 1);
    let fake = opener.links()[0].borrow();
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.read_timeout(), Some(5));
    assert_eq!(fake.applied(), [Control::Timeout(5), Control::Reset]);
    assert_eq!(fake.unconsumed_sends(), 1);
}
