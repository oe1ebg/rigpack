//! Unit tests of the redaction of the unlock secret (ADR 0040 WP-A3; SPEC G3, R10): the made-up locked toypacket
//! protocol, a gate built with the per-run marker, and every sink that sees a sent frame. Data-free: the secrets are
//! made up.

use rigpack_pack_toypacket::proto::{protocol, unlock_request};
use rigpack_pack_toypacket::TpGate;
use rigpack_proto::{
    Gate, GatePath, GatedFrame, GeneratedKind, HostValue, SecretValue, Session, UnlockPath,
};

use crate::pcapng::{export, import};
use crate::{
    parse_capture, Event, EventLog, IoError, Kind, PacketTransport, Redaction, RedactionKind, Tap,
    Transcript,
};

/// The unlock frame of toypacket filled with `secret` and admitted by a marked read gate.
fn admitted(secret: &str) -> GatedFrame {
    let value = SecretValue::new(secret);
    let filled = filled(secret);
    // the test builds the marked gate by the function value: the driver's table of pack functions stays the only
    // caller of the constructor in `rigpack-io/src`
    let marked = Gate::<TpGate>::new_with_secret;
    marked(GatePath::Read, &Session::default(), &value)
        .unwrap()
        .check(&filled)
        .unwrap()
}

fn filled(secret: &str) -> Vec<u8> {
    let p = protocol();
    let e = p
        .unlock()
        .for_identity(&locked_identity(), UnlockPath::Read)
        .unwrap();
    e.fill_secret(&unlock_request(), &SecretValue::new(secret))
        .unwrap()
}

fn locked_identity() -> rigpack_proto::Identity {
    rigpack_proto::Identity {
        model: "TP1A".into(),
        firmware: rigpack_pack_toypacket::proto::LOCKED_FIRMWARE.into(),
        size: 0,
    }
}

/// A packet fake that takes exactly the filled frame of `secret`.
fn fake(secret: &str) -> crate::PacketFake {
    Transcript::new(Kind::Packet, vec![Event::Send(filled(secret))]).packet_fake()
}

const PLACEHOLDER_FRAME: [u8; 6] = [0xb1, 0x2a, 0x2a, 0x2a, 0x2a, 0x2a];

#[test]
fn the_admitted_unlock_frame_reports_the_field_and_the_checksum_whatever_the_secret() {
    for secret in ["ok", "kx9", "Zq7m"] {
        let f = admitted(secret);
        assert_eq!(
            f.bytes(),
            filled(secret),
            "{secret}: the bytes are unchanged"
        );
        assert_eq!(f.secret_ranges(), [1..5, 5..6], "{secret}");
        assert_eq!(f.secret_key(), Some("tp_phrase"), "{secret}");
    }
}

#[test]
fn a_recorder_replaces_the_secret_ranges_and_two_secrets_record_the_same_transcript() {
    let record = |secret: &str| {
        let mut tap = Tap::record(fake(secret));
        tap.send(admitted(secret)).unwrap();
        tap.transcript(Kind::Packet)
    };
    let (a, b) = (record("ok"), record("Zq7m"));
    assert_eq!(a, b);
    assert_eq!(a.events, [Event::Send(PLACEHOLDER_FRAME.to_vec())]);
    let kinds: Vec<_> = a
        .redactions
        .iter()
        .map(|r| (r.key.as_str(), r.kind, r.event, r.offset, r.size))
        .collect();
    assert_eq!(
        kinds,
        [
            ("tp_phrase", RedactionKind::Secret, 0, 1, 4),
            ("tp_phrase", RedactionKind::Secret, 0, 5, 1)
        ]
    );
    // the transcript loads, validates and saves unchanged
    let text = a.to_json_string();
    assert!(text.contains("\"secret\""));
    assert!(text.contains("\"schema_version\": \"1.0.1\""));
    let again = Transcript::from_json_str(&text).unwrap();
    assert_eq!(again, a);
    assert_eq!(again.to_json_string(), text);
}

#[test]
fn restoring_host_values_leaves_the_secret_ranges_as_placeholder_bytes() {
    let mut t = Transcript::new(
        Kind::Packet,
        vec![Event::Send(vec![1, b'h', b'h', 0x2a, 0x2a, 9])],
    );
    t.redactions.push(Redaction {
        key: "who".into(),
        kind: RedactionKind::Host(GeneratedKind::HostName),
        event: 0,
        offset: 1,
        size: 2,
    });
    t.redactions.push(Redaction {
        key: "tp_phrase".into(),
        kind: RedactionKind::Secret,
        event: 0,
        offset: 3,
        size: 2,
    });
    let values = [HostValue {
        key: "who".into(),
        kind: GeneratedKind::HostName,
        bytes: b"AB".to_vec(),
    }];
    let back = t.restored(&values).unwrap();
    assert_eq!(
        back.events,
        [Event::Send(vec![1, b'A', b'B', 0x2a, 0x2a, 9])]
    );
    // a replay with the fixed sources needs no value for the secret either
    assert_eq!(t.restored_fixed().events.len(), 1);
}

#[test]
fn the_kind_secret_has_its_name_and_the_schema_lists_it() {
    assert_eq!(RedactionKind::Secret.name(), "secret");
    assert_eq!(RedactionKind::parse("secret"), Some(RedactionKind::Secret));
    let schema: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../spec/schema/transcript.schema.json"
    ))
    .unwrap();
    assert_eq!(schema["x-schema-version"], "1.0.1");
    let kinds = &schema["properties"]["redactions"]["items"]["properties"]["kind"]["enum"];
    assert!(kinds.as_array().unwrap().iter().any(|k| k == "secret"));
}

#[test]
fn a_debug_capture_shows_the_unlock_line_with_placeholder_bytes() {
    for secret in ["ok", "Zq7m"] {
        let mut tap = Tap::capture(fake(secret), Vec::new());
        tap.send(admitted(secret)).unwrap();
        let text = String::from_utf8(tap.into_writer()).unwrap();
        let plain = filled(secret);
        let hex = |b: &[u8]| b.iter().map(|x| format!("{x:02x}")).collect::<String>();
        assert!(!text.contains(&hex(&plain[1..5])), "{text}");
        assert!(!text.contains(&hex(&plain[1..5]).to_uppercase()), "{text}");
        assert!(!text.contains(secret), "{text}");
        assert!(text.contains("path=read entry=cr_unlock"), "{text}");
        assert!(text.contains(&hex(&PLACEHOLDER_FRAME)), "{text}");
        let back = parse_capture(&text, Kind::Packet).unwrap();
        assert_eq!(back.events, [Event::Send(PLACEHOLDER_FRAME.to_vec())]);
    }
}

#[test]
fn a_wire_log_keeps_the_unlock_packet_in_full_length_without_the_secret() {
    let mut logs = Vec::new();
    for secret in ["ok", "Zq7m"] {
        let log = EventLog::create(Vec::new(), None).unwrap();
        let mut tap = Tap::wire(fake(secret), &log, Kind::Packet).unwrap();
        tap.send(admitted(secret)).unwrap();
        let bytes = log.with_writer(|w| w.clone());
        assert!(!bytes.windows(2).any(|w| w == b"ok"), "{secret}");
        assert!(!bytes.windows(4).any(|w| w == b"Zq7m"), "{secret}");
        assert!(bytes.windows(6).any(|w| w == PLACEHOLDER_FRAME), "{secret}");
        let read = import(&bytes).unwrap().transcript;
        assert_eq!(read.events, [Event::Send(PLACEHOLDER_FRAME.to_vec())]);
        assert_eq!(read.redactions.len(), 2);
        assert!(read
            .redactions
            .iter()
            .all(|r| r.kind == RedactionKind::Secret && r.key == "tp_phrase"));
        logs.push(bytes);
    }
    assert_eq!(logs[0], logs[1]);
}

#[test]
fn a_capture_export_and_import_keep_the_secret_redactions() {
    let mut tap = Tap::record(fake("Zq7m"));
    tap.send(admitted("Zq7m")).unwrap();
    let t = tap.transcript(Kind::Packet);
    let bytes = export(&t);
    assert!(!bytes.windows(4).any(|w| w == b"Zq7m"));
    assert_eq!(import(&bytes).unwrap().transcript, t);
}

#[test]
fn a_refused_unlock_frame_shows_placeholder_bytes_in_the_error() {
    // the fake expects another unlock frame than the one that is sent
    let mut f = fake("ok");
    let e = f.send(admitted("Zq7m")).unwrap_err();
    let IoError::UnexpectedFrame { expected, got, .. } = &e else {
        panic!("{e:?}");
    };
    assert_eq!(got, "b12a2a2a2a2a");
    assert_eq!(expected, "b12a2a2a2a2a");
    for text in [format!("{e}"), format!("{e:?}")] {
        assert!(
            !text.contains("5a71376d") && !text.contains("6f6b"),
            "{text}"
        );
        assert!(!text.contains("Zq7m"), "{text}");
    }
    // a frame that is not a credential frame is still shown in full
    let mut f = Transcript::new(Kind::Packet, vec![Event::Send(vec![1, 2, 3])]).packet_fake();
    let e = f
        .send(super::frame(&[0x54, 0x43, 0x3f, 0x0d, 0x0a]))
        .unwrap_err();
    assert!(
        matches!(&e, IoError::UnexpectedFrame { got, .. } if got == "54433f0d0a"),
        "{e:?}"
    );
}

#[test]
fn a_gatt_write_shows_the_secret_ranges_as_placeholder_bytes_in_its_debug_and_its_mismatch() {
    use crate::ble::{GattBackend, GattService, GattValue};
    use crate::{declared_layout, GattFake, GattTransport};
    use rigpack_proto::{BleReplyKind, BleSettings, BleWriteKind};

    let ble = BleSettings {
        service: "0000aa00-0000-1000-8000-00805f9b34fb".to_string(),
        write_characteristic: "0000aa01-0000-1000-8000-00805f9b34fb".to_string(),
        reply_characteristic: "0000aa02-0000-1000-8000-00805f9b34fb".to_string(),
        write_kind: BleWriteKind::WithoutResponse,
        reply_kind: BleReplyKind::Notify,
        min_mtu: 6,
    };
    let secret = "Zq7m";
    let raw = filled(secret);

    // the fake reports a mismatch without the secret bytes, on a chunk that holds part of them
    let t = Transcript::new(Kind::Packet, vec![Event::Send(vec![0, 0, 0])]);
    let fake = GattFake::for_settings(&t, &ble, 6).unwrap();
    let mut tr = GattTransport::open(fake, &ble).unwrap();
    let e = tr.send(admitted(secret)).unwrap_err().to_string();
    assert!(e.contains("b12a2a"), "{e}");
    assert!(!e.contains(&crate::hex::encode(&raw[..3])), "{e}");

    // a value's Debug hides them too
    struct Spy(Vec<String>);
    impl GattBackend for Spy {
        fn services(&self) -> Vec<GattService> {
            declared_layout(&BleSettings {
                service: "0000aa00-0000-1000-8000-00805f9b34fb".to_string(),
                write_characteristic: "0000aa01-0000-1000-8000-00805f9b34fb".to_string(),
                reply_characteristic: "0000aa02-0000-1000-8000-00805f9b34fb".to_string(),
                write_kind: BleWriteKind::WithoutResponse,
                reply_kind: BleReplyKind::Notify,
                min_mtu: 6,
            })
        }
        fn mtu(&self) -> u16 {
            6
        }
        fn write(&mut self, value: GattValue) -> crate::Result<()> {
            self.0.push(format!("{value:?}"));
            Ok(())
        }
        fn recv(&mut self, _t: u64) -> crate::Result<Vec<u8>> {
            Err(IoError::Timeout)
        }
        fn now(&self) -> u64 {
            0
        }
        fn purge(&mut self) -> crate::Result<()> {
            Ok(())
        }
    }
    let mut tr = GattTransport::open(Spy(Vec::new()), &ble).unwrap();
    tr.send(admitted(secret)).unwrap();
    let shown = tr.into_inner().0;
    assert_eq!(shown.len(), 2);
    assert!(shown[0].contains("b12a2a"), "{}", shown[0]);
    assert!(shown[1].contains("2a2a2a"), "{}", shown[1]);
    for s in &shown {
        assert!(!s.contains(&crate::hex::encode(&raw[1..3])), "{s}");
    }
}

// The scan of received bytes for the run's secret (ADR 0040 follow-up): the made-up secret "Zq7m", its plain form and
// its form padded to a six byte field.

const PLAIN: &[u8] = b"Zq7m";
const PADDED: &[u8] = b"Zq7m\0\0";

fn watch() -> crate::capture::Watch {
    crate::capture::Watch::new("tp_phrase", Some(PADDED.to_vec()), PLAIN)
}

/// A packet fake that delivers `chunks` as received events, one every millisecond; an empty chunk is a timeout.
fn replies(chunks: &[&[u8]]) -> crate::PacketFake {
    let events = chunks
        .iter()
        .enumerate()
        .map(|(i, c)| match c.is_empty() {
            true => Event::Tick(i as u64 + 1),
            false => Event::Recv {
                at: i as u64 + 1,
                bytes: c.to_vec(),
            },
        })
        .collect();
    Transcript::new(Kind::Packet, events).packet_fake()
}

/// Receive every chunk through a recorder under `watch`: what the caller got, and the transcript.
fn record_run(chunks: &[&[u8]]) -> (Vec<Vec<u8>>, Transcript) {
    let _watch = watch();
    let mut tap = Tap::record(replies(chunks));
    let mut got = Vec::new();
    for c in chunks.iter().filter(|c| !c.is_empty()) {
        got.push(tap.recv(1000, 64).unwrap());
        assert_eq!(&got[got.len() - 1], c, "the caller gets the real bytes");
    }
    (got, tap.transcript(Kind::Packet))
}

fn recvs(t: &Transcript) -> Vec<Vec<u8>> {
    t.events
        .iter()
        .filter_map(|e| match e {
            Event::Recv { bytes, .. } => Some(bytes.clone()),
            _ => None,
        })
        .collect()
}

fn secrets(t: &Transcript) -> Vec<(usize, usize, usize)> {
    t.redactions
        .iter()
        .filter(|r| r.kind == RedactionKind::Secret)
        .inspect(|r| assert_eq!(r.key, "tp_phrase"))
        .map(|r| (r.event, r.offset, r.size))
        .collect()
}

#[test]
fn a_plain_echo_in_one_chunk_is_overwritten_and_noted() {
    let (_, t) = record_run(&[b"ab Zq7m cd"]);
    assert_eq!(recvs(&t), [b"ab **** cd".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 4)]);
}

#[test]
fn a_padded_echo_is_overwritten_over_its_whole_width() {
    let (_, t) = record_run(&[b"ab Zq7m\0\0 cd"]);
    assert_eq!(recvs(&t), [b"ab ****** cd".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 6)]);
}

#[test]
fn two_matches_in_one_chunk_are_both_overwritten() {
    let (_, t) = record_run(&[b"Zq7m-Zq7m\0\0-Zq7m"]);
    assert_eq!(recvs(&t), [b"****-******-****".to_vec()]);
    assert_eq!(secrets(&t), [(0, 0, 4), (0, 5, 6), (0, 12, 4)]);
}

#[test]
fn a_chunk_without_the_secret_is_recorded_as_it_came() {
    let (_, t) = record_run(&[b"Zq7", b"x Zq", b"7 end"]);
    assert_eq!(
        recvs(&t),
        [b"Zq7".to_vec(), b"x Zq".to_vec(), b"7 end".to_vec()]
    );
    assert!(secrets(&t).is_empty());
}

#[test]
fn a_plain_echo_split_over_two_chunks_is_overwritten_in_both() {
    let (_, t) = record_run(&[b"ab Zq", b"7m cd"]);
    assert_eq!(recvs(&t), [b"ab **".to_vec(), b"** cd".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 2), (1, 0, 2)]);
}

#[test]
fn a_padded_echo_split_over_two_chunks_is_overwritten_over_its_whole_width() {
    let (_, t) = record_run(&[b"ab Zq7m", b"\0\0 cd"]);
    assert_eq!(recvs(&t), [b"ab ****".to_vec(), b"** cd".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 4), (1, 0, 2)]);
}

#[test]
fn an_echo_split_over_three_chunks_is_overwritten_in_all_three() {
    let (_, t) = record_run(&[b"ab Z", b"q7", b"m cd"]);
    assert_eq!(
        recvs(&t),
        [b"ab *".to_vec(), b"**".to_vec(), b"* cd".to_vec()]
    );
    assert_eq!(secrets(&t), [(0, 3, 1), (1, 0, 2), (2, 0, 1)]);
    // the lengths are the delivered ones
    assert_eq!(
        recvs(&t).iter().map(Vec::len).collect::<Vec<_>>(),
        [4, 2, 4]
    );
}

#[test]
fn a_timeout_between_the_halves_stays_between_the_events() {
    let (_, t) = {
        let _watch = watch();
        let mut tap = Tap::record(replies(&[b"ab Zq", b"", b"7m cd"]));
        assert_eq!(tap.recv(1000, 64).unwrap(), b"ab Zq");
        assert!(matches!(tap.recv(1000, 64), Err(IoError::Timeout)));
        assert_eq!(tap.recv(1000, 64).unwrap(), b"7m cd");
        ((), tap.transcript(Kind::Packet))
    };
    assert!(matches!(t.events[0], Event::Recv { .. }));
    assert!(matches!(t.events[1], Event::Tick(_)));
    assert!(matches!(t.events[2], Event::Recv { .. }));
    assert_eq!(recvs(&t), [b"ab **".to_vec(), b"** cd".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 2), (2, 0, 2)]);
}

#[test]
fn without_a_run_with_a_secret_the_bytes_pass_unchanged() {
    let mut tap = Tap::record(replies(&[b"ab Zq7m cd", b"Zq", b"7m"]));
    for _ in 0..3 {
        tap.recv(1000, 64).unwrap();
    }
    let t = tap.transcript(Kind::Packet);
    assert_eq!(
        recvs(&t),
        [b"ab Zq7m cd".to_vec(), b"Zq".to_vec(), b"7m".to_vec()]
    );
    assert!(t.redactions.is_empty());
}

#[test]
fn after_the_run_ends_the_old_secret_passes_unchanged_and_the_held_tail_is_flushed() {
    let mut tap = Tap::record(replies(&[b"ab Zq", b"7m cd", b"Zq7m"]));
    {
        let _watch = watch();
        tap.recv(1000, 64).unwrap();
        tap.recv(1000, 64).unwrap();
    }
    tap.recv(1000, 64).unwrap();
    let t = tap.transcript(Kind::Packet);
    assert_eq!(
        recvs(&t),
        [b"ab **".to_vec(), b"** cd".to_vec(), b"Zq7m".to_vec()]
    );
    assert_eq!(secrets(&t), [(0, 3, 2), (1, 0, 2)]);
}

#[test]
fn a_sent_frame_flushes_the_held_events_and_starts_a_new_window() {
    let _watch = watch();
    let mut script = replies(&[b"ab Zq"]);
    let _ = &mut script;
    let events = vec![
        Event::Recv {
            at: 1,
            bytes: b"ab Zq".to_vec(),
        },
        Event::Send(filled("ok")),
        Event::Recv {
            at: 2,
            bytes: b"7m cd".to_vec(),
        },
    ];
    let mut tap = Tap::record(Transcript::new(Kind::Packet, events).packet_fake());
    tap.recv(1000, 64).unwrap();
    tap.send(admitted("ok")).unwrap();
    tap.recv(1000, 64).unwrap();
    let t = tap.transcript(Kind::Packet);
    // the halves are not joined across the sent frame
    assert_eq!(recvs(&t), [b"ab Zq".to_vec(), b"7m cd".to_vec()]);
    assert!(matches!(t.events[1], Event::Send(_)));
    assert!(secrets(&t).iter().all(|(event, _, _)| *event == 1));
}

#[test]
fn a_debug_capture_and_a_wire_log_flush_what_they_hold_when_the_tap_ends() {
    let _watch = watch();
    let mut tap = Tap::capture(replies(&[b"ab Zq", b"7m cd"]), Vec::new());
    tap.recv(1000, 64).unwrap();
    tap.recv(1000, 64).unwrap();
    let text = String::from_utf8(tap.into_writer()).unwrap();
    let back = parse_capture(&text, Kind::Packet).unwrap();
    assert_eq!(recvs(&back), [b"ab **".to_vec(), b"** cd".to_vec()]);
    assert!(!text.contains("5a71") && !text.contains("376d"), "{text}");

    let log = EventLog::create(Vec::new(), None).unwrap();
    {
        let mut tap = Tap::wire(replies(&[b"ab Zq", b"7m cd"]), &log, Kind::Packet).unwrap();
        tap.recv(1000, 64).unwrap();
        tap.recv(1000, 64).unwrap();
    }
    let bytes = log.with_writer(|w| w.clone());
    let read = import(&bytes).unwrap().transcript;
    assert_eq!(recvs(&read), [b"ab **".to_vec(), b"** cd".to_vec()]);
    assert_eq!(secrets(&read), [(0, 3, 2), (1, 0, 2)]);
    assert!(!bytes.windows(2).any(|w| w == b"Zq"));
}

#[test]
fn the_watch_shows_no_secret_in_its_debug_output() {
    let w = watch();
    assert!(!format!("{w:?}").contains("Zq7m"));
}

#[test]
fn a_plain_echo_that_could_start_the_padded_form_is_redacted_when_it_does_not_continue_or_the_run_ends(
) {
    // at the end of the run
    let (_, t) = record_run(&[b"ab Zq7m"]);
    assert_eq!(recvs(&t), [b"ab ****".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 4)]);
    // the next bytes are not the padding
    let (_, t) = record_run(&[b"ab Zq7m", b"\0x cd"]);
    assert_eq!(recvs(&t), [b"ab ****".to_vec(), b"\0x cd".to_vec()]);
    assert_eq!(secrets(&t), [(0, 3, 4)]);
}
