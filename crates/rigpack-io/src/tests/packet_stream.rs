//! Unit tier of the packet-to-stream adapter (ADR 0015) over the packet fake: the made-up two-byte IN header is
//! stripped, empty and header-only packets yield nothing, a short packet is an error that names its length, the
//! deadline and a disconnect end a receive, a frame split over several packets reaches the framer in order, and
//! sends, controls and vendor requests pass through unchanged.

use rigpack_proto::{
    Framer, GatePath, Millis, Session, TerminatorFramer, UsbMatch, UsbSettings, VendorRequest,
};

use super::{block0, ident};
use crate::packet_stream::PacketStream;
use crate::{
    Control, Event, IoError, Kind, PacketFake, PacketTransport, StreamTransport, Transcript,
};

const HEADER: [u8; 2] = [0x31, 0x60];

fn settings(header: usize) -> UsbSettings {
    UsbSettings {
        device: UsbMatch {
            vendor_id: 1,
            product_id: 2,
        },
        interface: 0,
        endpoint_out: 0x02,
        endpoint_in: 0x81,
        in_buffer_size: 16,
        observed_endpoint_in: None,
        in_header_bytes: header,
        send_timeout_ms: 100,
        recv_timeout_ms: 100,
        zero_length_packets: false,
        reset_on_start: false,
        reenumeration: None,
        layouts: Vec::new(),
    }
}

fn with_header(payload: &[u8]) -> Vec<u8> {
    let mut p = HEADER.to_vec();
    p.extend_from_slice(payload);
    p
}

fn recv(at: Millis, bytes: Vec<u8>) -> Event {
    Event::Recv { at, bytes }
}

/// An adapter over a packet fake that expects the ident request and answers with `packets`.
fn stream(packets: Vec<Event>) -> PacketStream<PacketFake> {
    let mut events = vec![Event::Send(ident().bytes().to_vec())];
    events.extend(packets);
    let mut s = PacketStream::new(
        Transcript::new(Kind::Packet, events).packet_fake(),
        &settings(2),
    );
    s.send(ident()).unwrap();
    s
}

#[test]
fn a_send_is_the_gated_frame_unchanged_in_one_packet() {
    let mut s = stream(vec![]);
    s.send(block0()).unwrap_err();
    let fake = s.into_inner();
    assert_eq!(fake.sent().len(), 1);
    assert_eq!(fake.sent()[0].bytes, ident().bytes());
}

#[test]
fn the_header_is_stripped_from_each_packet() {
    let mut s = stream(vec![
        recv(3, with_header(b"TCOK")),
        recv(4, with_header(b" TC1A\r\n")),
    ]);
    assert_eq!(s.recv(100).unwrap(), b"TCOK");
    assert_eq!(s.now(), 3);
    assert_eq!(s.recv(100).unwrap(), b" TC1A\r\n");
}

#[test]
fn empty_and_header_only_packets_yield_no_bytes_and_no_error() {
    let mut s = stream(vec![
        recv(1, Vec::new()),
        recv(2, HEADER.to_vec()),
        recv(3, Vec::new()),
        recv(5, with_header(b"ok")),
    ]);
    assert_eq!(s.recv(100).unwrap(), b"ok");
    assert_eq!(s.now(), 5);
    // only empty and header-only packets before the deadline: a timeout at the deadline
    let mut s = stream(vec![recv(1, HEADER.to_vec()), recv(2, Vec::new())]);
    assert!(matches!(s.recv(50), Err(IoError::Timeout)));
    assert_eq!(s.now(), 50);
}

#[test]
fn a_packet_shorter_than_the_header_is_an_error_that_names_its_length() {
    let mut s = stream(vec![recv(1, vec![0x31])]);
    let e = s.recv(100).unwrap_err();
    assert!(
        matches!(
            e,
            IoError::ShortPacket {
                length: 1,
                header: 2
            }
        ),
        "{e}"
    );
    assert!(e.to_string().contains("1 byte"), "{e}");
}

#[test]
fn nothing_by_the_deadline_is_a_timeout_and_a_passed_deadline_receives_nothing() {
    let mut s = stream(vec![recv(80, with_header(b"late"))]);
    assert!(matches!(s.recv(40), Err(IoError::Timeout)));
    assert_eq!(s.now(), 40);
    assert!(matches!(s.recv(40), Err(IoError::Timeout)));
    assert!(matches!(s.recv(10), Err(IoError::Timeout)));
    assert_eq!(s.recv(100).unwrap(), b"late");
}

#[test]
fn a_disconnect_ends_the_receive() {
    let mut s = stream(vec![recv(1, HEADER.to_vec()), Event::Disconnect]);
    assert!(matches!(s.recv(100), Err(IoError::Disconnected)));
}

#[test]
fn a_frame_split_over_several_packets_reaches_the_framer_in_order() {
    let answer = b"TCOK TC1A\r\n";
    let packets = answer
        .chunks(3)
        .enumerate()
        .map(|(i, c)| recv(i as Millis + 1, with_header(c)))
        .collect();
    let mut s = stream(packets);
    let mut framer = TerminatorFramer::new("line", b"\r\n".to_vec(), 64);
    let mut frames = Vec::new();
    while frames.is_empty() {
        frames = framer.push(&s.recv(100).unwrap()).unwrap();
    }
    assert_eq!(frames, [answer.to_vec()]);
}

#[test]
fn without_a_header_every_non_empty_packet_is_payload() {
    let events = vec![
        Event::Send(ident().bytes().to_vec()),
        recv(1, Vec::new()),
        recv(2, vec![7]),
    ];
    let mut s = PacketStream::new(
        Transcript::new(Kind::Packet, events).packet_fake(),
        &settings(0),
    );
    s.send(ident()).unwrap();
    assert_eq!(s.recv(10).unwrap(), [7]);
}

/// A packet transport behind a bridge: it maps a modem-line control to one vendor request and records what it
/// performs.
struct Bridged {
    fake: PacketFake,
    done: Vec<(u8, String)>,
}

impl PacketTransport for Bridged {
    fn send(&mut self, frame: rigpack_proto::GatedFrame) -> crate::Result<()> {
        self.fake.send(frame)
    }
    fn recv(&mut self, timeout: Millis, max_len: usize) -> crate::Result<Vec<u8>> {
        self.fake.recv(timeout, max_len)
    }
    fn now(&self) -> Millis {
        self.fake.now()
    }
    fn apply(&mut self, control: Control) -> crate::Result<()> {
        self.fake.apply(control)
    }
    fn reset(&mut self) -> crate::Result<()> {
        self.fake.reset()
    }
    fn vendor_requests(&self, control: &Control) -> crate::Result<Vec<VendorRequest>> {
        Ok(match control {
            Control::ModemLines { dtr, rts } => {
                vec![super::doubles::tc_bridge_modem(*dtr, *rts)]
            }
            _ => Vec::new(),
        })
    }
    fn vendor(&mut self, request: rigpack_proto::GatedVendorRequest) -> crate::Result<Vec<u8>> {
        self.done
            .push((request.request(), request.entry().to_string()));
        Ok(vec![1])
    }
}

#[test]
fn controls_and_vendor_requests_pass_through_to_the_packet_transport() {
    use rigpack_pack_toyclone::gate::TcGate;
    let mut s = PacketStream::new(
        Bridged {
            fake: Transcript::new(Kind::Packet, vec![]).packet_fake(),
            done: Vec::new(),
        },
        &settings(2),
    );
    s.apply(Control::Timeout(5)).unwrap();
    let modem = Control::ModemLines {
        dtr: true,
        rts: false,
    };
    let requests = s.vendor_requests(&modem).unwrap();
    assert_eq!(requests, [VendorRequest::out(51, 1, 0, Vec::new())]);
    assert!(s.vendor_requests(&Control::Timeout(1)).unwrap().is_empty());
    let gate = rigpack_proto::Gate::<TcGate>::new(GatePath::Read, &Session::default()).unwrap();
    let gated = gate.check_vendor(&requests[0]).unwrap();
    assert_eq!(s.vendor(gated).unwrap(), [1]);
    let inner = s.into_inner();
    assert_eq!(inner.done, [(51, "tc_bridge_modem".to_string())]);
    assert_eq!(inner.fake.applied(), [Control::Timeout(5)]);
}

#[test]
fn a_transport_without_a_bridge_maps_no_control_and_performs_no_vendor_request() {
    use rigpack_pack_toyclone::gate::TcGate;
    let mut s = PacketStream::new(
        Transcript::new(Kind::Packet, vec![]).packet_fake(),
        &settings(2),
    );
    let modem = Control::ModemLines {
        dtr: true,
        rts: true,
    };
    assert!(s.vendor_requests(&modem).unwrap().is_empty());
    let gate = rigpack_proto::Gate::<TcGate>::new(GatePath::Read, &Session::default()).unwrap();
    let gated = gate
        .check_vendor(&super::doubles::tc_bridge_modem(true, true))
        .unwrap();
    let e = s.vendor(gated).unwrap_err();
    assert!(matches!(e, IoError::Unsupported(_)), "{e}");
    assert!(e.to_string().contains("tc_bridge_modem"), "{e}");
}
