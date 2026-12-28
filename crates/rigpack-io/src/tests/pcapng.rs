//! Unit tests of the pcapng writer and reader (P50).

use rigpack_proto::{GeneratedKind, HostValue, TransportSettings};

use crate::pcapng::{export, import, is_pcapng, LINKTYPE_PACKET, LINKTYPE_STREAM};
use crate::transport::Control;
use crate::{Event, IoError, Kind, Transcript};

pub(crate) fn rich(kind: Kind) -> Transcript {
    let mut t = Transcript::new(
        kind,
        vec![
            Event::Control(Control::Line(TransportSettings {
                rate: 9600,
                data_bits: 8,
                parity: rigpack_proto::Parity::Even,
                stop_bits: 1,
                inter_frame_ms: 0,
            })),
            Event::Send(vec![1, 2, 3]),
            Event::Recv {
                at: 5,
                bytes: vec![9, 8, 7, 6, 5],
            },
            Event::Send(vec![4]),
            Event::Tick(40),
            Event::Control(Control::ModemLines {
                dtr: true,
                rts: false,
            }),
            Event::Disconnect,
        ],
    );
    t.description = Some("a test transcript".into());
    t
}

fn u32le(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(b[at..at + 4].try_into().unwrap())
}

/// The `(offset, type, total)` of every block.
pub(crate) fn blocks(b: &[u8]) -> Vec<(usize, u32, usize)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while pos < b.len() {
        let total = u32le(b, pos + 4) as usize;
        out.push((pos, u32le(b, pos), total));
        pos += total;
    }
    out
}

#[test]
fn export_is_deterministic_and_well_formed() {
    let t = rich(Kind::Stream);
    let a = export(&t);
    assert_eq!(a, export(&t));
    assert!(is_pcapng(&a));
    assert_eq!(&a[8..12], &[0x4d, 0x3c, 0x2b, 0x1a]);
    let list = blocks(&a);
    assert_eq!(list.len(), 2 + t.events.len());
    for (pos, _, total) in &list {
        assert_eq!(total % 4, 0);
        assert_eq!(u32le(&a, pos + total - 4) as usize, *total);
    }
    assert_eq!(list[0].1, 0x0A0D0D0A);
    assert_eq!(list[1].1, 1);
    assert!(list[2..].iter().all(|b| b.1 == 6));
}

#[test]
fn link_type_follows_the_kind() {
    for (kind, link) in [
        (Kind::Stream, LINKTYPE_STREAM),
        (Kind::Packet, LINKTYPE_PACKET),
    ] {
        let a = export(&rich(kind));
        let idb = blocks(&a)[1].0;
        assert_eq!(
            u16::from_le_bytes(a[idb + 8..idb + 10].try_into().unwrap()),
            link
        );
    }
}

#[test]
fn directions_and_data() {
    let a = export(&Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(vec![0xaa, 0xbb]),
            Event::Recv {
                at: 3,
                bytes: vec![0xcc],
            },
        ],
    ));
    let list = blocks(&a);
    let (s, r) = (list[2].0, list[3].0);
    assert_eq!(&a[s + 28..s + 30], &[0xaa, 0xbb]);
    assert_eq!(&a[r + 28..r + 29], &[0xcc]);
    // the epb_flags option follows the padded data: code 2, length 4, value
    assert_eq!(u32le(&a, s + 32), 0x0004_0002);
    assert_eq!(u32le(&a, s + 36), 2);
    assert_eq!(u32le(&a, r + 32), 0x0004_0002);
    assert_eq!(u32le(&a, r + 36), 1);
    // the send carries the time of the last event before it (0), the recv its own
    assert_eq!(u32le(&a, s + 16), 0);
    assert_eq!(u32le(&a, r + 16), 3);
}

#[test]
fn round_trip() {
    for kind in [Kind::Stream, Kind::Packet] {
        let t = rich(kind);
        let r = import(&export(&t)).unwrap();
        assert_eq!(r.transcript, t);
        assert_eq!(r.cut_off, None);
    }
    let empty = Transcript::new(Kind::Packet, vec![]);
    assert_eq!(import(&export(&empty)).unwrap().transcript, empty);
}

#[test]
fn round_trip_with_redactions() {
    let mut t = Transcript::new(
        Kind::Stream,
        vec![
            Event::Send(vec![1, b'q', b'r', b'x', b'z', 2]),
            Event::Recv {
                at: 7,
                bytes: vec![b'q', b'r', b'x', b'z'],
            },
        ],
    );
    let values = [HostValue {
        key: "who".into(),
        kind: GeneratedKind::HostName,
        bytes: b"qrxz".to_vec(),
    }];
    t = t.redacted(&values);
    assert_eq!(t.redactions.len(), 2);
    let a = export(&t);
    assert!(!a.windows(4).any(|w| w == b"qrxz"));
    let back = import(&a).unwrap().transcript;
    assert_eq!(back, t);
    assert_eq!(
        back.restored(&values).unwrap().events[0],
        Event::Send(vec![1, b'q', b'r', b'x', b'z', 2])
    );
}

/// The same content, big endian.
fn to_big_endian(le: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for (pos, kind, total) in blocks(le) {
        let body = &le[pos + 8..pos + total - 4];
        let swap = |b: &[u8]| u32::from_le_bytes(b.try_into().unwrap()).to_be_bytes();
        out.extend(swap(&kind.to_le_bytes()));
        out.extend((total as u32).to_be_bytes());
        match kind {
            0x0A0D0D0A => {
                out.extend(swap(&body[..4]));
                out.extend(u16::from_le_bytes([body[4], body[5]]).to_be_bytes());
                out.extend(u16::from_le_bytes([body[6], body[7]]).to_be_bytes());
                out.extend(i64::from_le_bytes(body[8..16].try_into().unwrap()).to_be_bytes());
                out.extend(swap_options(&body[16..]));
            }
            1 => {
                out.extend(u16::from_le_bytes([body[0], body[1]]).to_be_bytes());
                out.extend(&body[2..4]);
                out.extend(swap(&body[4..8]));
                out.extend(swap_options(&body[8..]));
            }
            _ => {
                for i in 0..5 {
                    out.extend(swap(&body[i * 4..i * 4 + 4]));
                }
                let cap = u32::from_le_bytes(body[12..16].try_into().unwrap()) as usize;
                let padded = cap.div_ceil(4) * 4;
                out.extend(&body[20..20 + padded]);
                out.extend(swap_options(&body[20 + padded..]));
            }
        }
        out.extend((total as u32).to_be_bytes());
    }
    out
}

/// Options with big-endian codes and lengths (flag values are four byte words).
fn swap_options(mut o: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    while o.len() >= 4 {
        let (code, len) = (
            u16::from_le_bytes([o[0], o[1]]),
            u16::from_le_bytes([o[2], o[3]]) as usize,
        );
        out.extend(code.to_be_bytes());
        out.extend((len as u16).to_be_bytes());
        if code == 0 {
            break;
        }
        let value = &o[4..4 + len];
        if code == 2 {
            out.extend(u32::from_le_bytes(value.try_into().unwrap()).to_be_bytes());
        } else {
            out.extend(value);
        }
        let padded = len.div_ceil(4) * 4;
        out.extend(&o[4 + len..4 + padded]);
        o = &o[4 + padded..];
    }
    out
}

#[test]
fn big_endian_reads_the_same() {
    let t = rich(Kind::Packet);
    let be = to_big_endian(&export(&t));
    assert_eq!(&be[8..12], &[0x1a, 0x2b, 0x3c, 0x4d]);
    assert_eq!(import(&be).unwrap().transcript, t);
}

#[test]
fn unknown_blocks_are_skipped() {
    let t = rich(Kind::Stream);
    let a = export(&t);
    let list = blocks(&a);
    let mut with = a[..list[3].0].to_vec();
    // a custom block type 0x40000001 with 4 bytes of body
    with.extend(0x4000_0001u32.to_le_bytes());
    with.extend(16u32.to_le_bytes());
    with.extend([1, 2, 3, 4]);
    with.extend(16u32.to_le_bytes());
    with.extend(&a[list[3].0..]);
    assert_eq!(import(&with).unwrap().transcript, t);
}

/// A foreign file: microsecond timestamps by default, no rigpack comments.
fn foreign() -> Vec<u8> {
    let block = |kind: u32, body: &[u8]| {
        let total = (body.len() + 12) as u32;
        let mut b = kind.to_le_bytes().to_vec();
        b.extend(total.to_le_bytes());
        b.extend(body);
        b.extend(total.to_le_bytes());
        b
    };
    let mut shb = 0x1A2B3C4Du32.to_le_bytes().to_vec();
    shb.extend([1, 0, 0, 0]);
    shb.extend((-1i64).to_le_bytes());
    let mut idb = vec![1, 0, 0, 0];
    idb.extend(0u32.to_le_bytes());
    let epb = |ts_us: u64, data: &[u8], dir: u32| {
        let mut b = 0u32.to_le_bytes().to_vec();
        b.extend(((ts_us >> 32) as u32).to_le_bytes());
        b.extend((ts_us as u32).to_le_bytes());
        b.extend((data.len() as u32).to_le_bytes());
        b.extend((data.len() as u32).to_le_bytes());
        b.extend(data);
        b.resize(b.len().div_ceil(4) * 4, 0);
        b.extend([2, 0, 4, 0]);
        b.extend(dir.to_le_bytes());
        b.extend([0, 0, 0, 0]);
        b
    };
    let mut out = block(0x0A0D0D0A, &shb);
    out.extend(block(1, &idb));
    out.extend(block(6, &epb(2_500_000, &[1, 2], 2)));
    out.extend(block(6, &epb(3_000_000, &[3], 1)));
    out
}

#[test]
fn a_foreign_file_imports_as_sends_and_recvs() {
    let t = import(&foreign()).unwrap().transcript;
    assert_eq!(t.kind, Kind::Stream);
    assert_eq!(t.description, None);
    assert_eq!(
        t.events,
        vec![
            Event::Send(vec![1, 2]),
            Event::Recv {
                at: 3000,
                bytes: vec![3]
            }
        ]
    );
}

fn offset_of(e: IoError) -> (usize, String) {
    match e {
        IoError::Pcapng { offset, block, .. } => (offset, block),
        other => panic!("not a pcapng error: {other}"),
    }
}

fn refused(bytes: &[u8]) -> (usize, String) {
    offset_of(import(bytes).unwrap_err())
}

#[test]
fn malformed_files_are_refused_with_offset_and_block() {
    let a = export(&rich(Kind::Stream));
    let list = blocks(&a);
    // not a section header
    assert_eq!(
        refused(b"hello world, not pcapng"),
        (0, "section header".into())
    );
    // bad byte-order magic
    let mut m = a.clone();
    m[8] = 0;
    assert_eq!(refused(&m), (0, "section header".into()));
    // total length below 12 and not a multiple of 4, in the third block
    let at = list[2].0;
    let mut m = a.clone();
    m[at + 4..at + 8].copy_from_slice(&8u32.to_le_bytes());
    assert_eq!(refused(&m), (at, "enhanced packet".into()));
    let mut m = a.clone();
    m[at + 4..at + 8].copy_from_slice(&30u32.to_le_bytes());
    assert_eq!(refused(&m), (at, "enhanced packet".into()));
    // trailing length differs
    let mut m = a.clone();
    let end = at + list[2].2;
    m[end - 4] ^= 4;
    assert_eq!(refused(&m), (at, "enhanced packet".into()));
    // captured length larger than the block
    let mut m = a.clone();
    m[at + 20..at + 24].copy_from_slice(&1000u32.to_le_bytes());
    assert_eq!(refused(&m), (at, "enhanced packet".into()));
    // a packet on an undefined interface
    let mut m = a.clone();
    m[at + 8..at + 12].copy_from_slice(&5u32.to_le_bytes());
    assert_eq!(refused(&m), (at, "enhanced packet".into()));
    // an option that runs past its block (the flags option length)
    let mut m = a.clone();
    m[at + 30..at + 32].copy_from_slice(&200u16.to_le_bytes());
    let (off, name) = refused(&m);
    assert_eq!(off, at);
    assert!(name.starts_with("enhanced packet"));
}

/// Replace the first occurrence of `from` by `to` (same length) in a pcapng export.
fn patch(a: &[u8], from: &[u8], to: &[u8]) -> Vec<u8> {
    assert_eq!(from.len(), to.len());
    let at = a.windows(from.len()).position(|w| w == from).unwrap();
    let mut m = a.to_vec();
    m[at..at + from.len()].copy_from_slice(to);
    m
}

#[test]
fn a_bad_comment_is_refused_without_quoting_it() {
    let a = export(&rich(Kind::Stream));
    // a control comment whose JSON is broken, and one whose kind is unknown
    for (from, to) in [
        (&b"\"kind\":\"line\""[..], &b"\"kind\":QXJVKW"[..]),
        (&b"\"kind\":\"line\""[..], &b"\"kind\":\"QXJV\""[..]),
    ] {
        let m = patch(&a, from, to);
        let e = import(&m).unwrap_err();
        assert!(matches!(e, IoError::Pcapng { .. }), "{e}");
        assert!(!e.to_string().contains("QXJV"), "{e}");
    }
    // a redaction comment with a bad kind
    let mut t = rich(Kind::Stream);
    t.redactions.push(crate::Redaction {
        key: "k".into(),
        kind: crate::RedactionKind::Secret,
        event: 1,
        offset: 0,
        size: 1,
    });
    let a = export(&t);
    let from = a
        .windows(8)
        .position(|w| w == b"redacted")
        .expect("redaction comment");
    let mut m = a.clone();
    assert_eq!(&m[from..from + 18], b"redacted k secret ");
    m[from + 11..from + 17].copy_from_slice(b"QXJVKW");
    let e = import(&m).unwrap_err();
    assert!(matches!(e, IoError::Pcapng { .. }), "{e}");
    assert!(!e.to_string().contains("QXJV"), "{e}");
}

#[test]
fn rigpack_comments_need_a_rigpack_link_type() {
    let mut a = export(&rich(Kind::Stream));
    let idb = blocks(&a)[1].0;
    a[idb + 8..idb + 10].copy_from_slice(&1u16.to_le_bytes());
    let (off, name) = refused(&a);
    assert_eq!(name, "enhanced packet");
    assert!(off > idb);
}

#[test]
fn a_cut_file_reads_up_to_the_last_complete_block() {
    let t = rich(Kind::Stream);
    let a = export(&t);
    let list = blocks(&a);
    let ends: Vec<usize> = list.iter().map(|b| b.0 + b.2).collect();
    for n in 0..a.len() {
        let r = import(&a[..n]).unwrap();
        let done = ends.iter().filter(|e| **e <= n).count();
        let events = done.saturating_sub(2);
        assert_eq!(r.transcript.events, t.events[..events], "cut at {n}");
        match ends.iter().position(|e| *e == n) {
            // a file that ends on a block boundary is a complete file (empty is the cut at 0)
            Some(_) => assert_eq!(r.cut_off, None, "cut at {n}"),
            None => {
                let start = list.iter().map(|b| b.0).rfind(|s| *s <= n);
                assert_eq!(r.cut_off, Some(start.unwrap_or(0)), "cut at {n}");
            }
        }
    }
    let r = import(&a).unwrap();
    assert_eq!((r.cut_off, r.transcript), (None, t));
    assert_eq!(import(&[]).unwrap().cut_off, Some(0));
}

#[test]
fn malformed_content_before_the_cut_is_still_refused() {
    let a = export(&rich(Kind::Stream));
    let list = blocks(&a);
    let mut m = a[..list[4].0 + 10].to_vec();
    let at = list[2].0;
    m[at + 20..at + 24].copy_from_slice(&1000u32.to_le_bytes());
    assert_eq!(refused(&m), (at, "enhanced packet".into()));
}
