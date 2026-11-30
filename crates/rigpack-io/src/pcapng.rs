//! pcapng export and import of transcripts (SPEC R10, ADR 0033 WP8, P50), with no dependency. The same format is the
//! wire log ([`crate::wire_log`]): one complete block per event, so a file that ends inside a block is a log that was
//! cut off ([`import`] reads up to the last complete block and says where).
//!
//! # rigpack conventions (written once, here)
//!
//! * Little endian. One Section Header Block, with the transcript description as its `opt_comment` (none when there is
//!   no description). Then one Interface Description Block per transport kind: link type [`LINKTYPE_STREAM`] (147,
//!   `LINKTYPE_USER0`) for a stream transcript and [`LINKTYPE_PACKET`] (148, `LINKTYPE_USER1`) for a packet transcript,
//!   with `if_tsresol` 3 (milliseconds). Then one Enhanced Packet Block per event, in order.
//! * A send is outbound and a recv is inbound (`epb_flags`, bits 0-1: 1 inbound, 2 outbound). The packet data is the
//!   frame. The timestamp of a recv or a tick is its event time; a send, a disconnect and a control carry the time of
//!   the last recv or tick before them (0 at the start).
//! * A tick, a disconnect and a control are packets of length 0, with no direction flags, and an `opt_comment` with the
//!   words of the debug capture: `timeout`, `disconnect` and `control <json>`.
//! * A redacted span of a frame is an `opt_comment` `redacted <key> <kind> <offset> <size>` on its packet.
//! * Option order in an Enhanced Packet Block: `epb_flags` (send and recv only), then the comments, then the end.
//! * A pcapng of another tool imports as well: packets with direction flags become sends and recvs at their time
//!   (`if_tsresol` is honoured, default microseconds). Unknown blocks are skipped. Both byte orders are read.

use rigpack_proto::{GeneratedKind, Millis};

use crate::error::{IoError, Result};
use crate::transcript::{control_from_json, control_to_json, Event, Kind, Redaction, Transcript};

/// The link type of a stream transcript (`LINKTYPE_USER0`).
pub const LINKTYPE_STREAM: u16 = 147;
/// The link type of a packet transcript (`LINKTYPE_USER1`).
pub const LINKTYPE_PACKET: u16 = 148;

const SHB: u32 = 0x0A0D_0D0A;
const IDB: u32 = 1;
const EPB: u32 = 6;
const BYTE_ORDER_MAGIC: u32 = 0x1A2B_3C4D;

fn push_option(out: &mut Vec<u8>, code: u16, value: &[u8]) {
    out.extend_from_slice(&code.to_le_bytes());
    out.extend_from_slice(&(value.len() as u16).to_le_bytes());
    out.extend_from_slice(value);
    out.resize(out.len().div_ceil(4) * 4, 0);
}

fn end_options(out: &mut Vec<u8>) {
    out.extend_from_slice(&[0, 0, 0, 0]);
}

fn block(kind: u32, body: &[u8]) -> Vec<u8> {
    let total = (body.len() + 12) as u32;
    let mut out = Vec::with_capacity(total as usize);
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&total.to_le_bytes());
    out.extend_from_slice(body);
    out.extend_from_slice(&total.to_le_bytes());
    out
}

/// The Section Header Block, with the description as its comment.
pub fn section_header(description: Option<&str>) -> Vec<u8> {
    let mut body = Vec::new();
    body.extend_from_slice(&BYTE_ORDER_MAGIC.to_le_bytes());
    body.extend_from_slice(&1u16.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&(-1i64).to_le_bytes());
    if let Some(d) = description {
        push_option(&mut body, 1, d.as_bytes());
        end_options(&mut body);
    }
    block(SHB, &body)
}

/// The Interface Description Block of a transport kind (milliseconds).
pub fn interface_block(kind: Kind) -> Vec<u8> {
    let link = match kind {
        Kind::Stream => LINKTYPE_STREAM,
        Kind::Packet => LINKTYPE_PACKET,
    };
    let mut body = Vec::new();
    body.extend_from_slice(&link.to_le_bytes());
    body.extend_from_slice(&0u16.to_le_bytes());
    body.extend_from_slice(&0u32.to_le_bytes());
    push_option(&mut body, 9, &[3]);
    end_options(&mut body);
    block(IDB, &body)
}

/// The Enhanced Packet Block of one event of interface `interface`, at `time`, with the redacted spans of its frame
/// (see the module docs for the conventions).
pub fn packet_block(
    interface: u32,
    event: &Event,
    time: Millis,
    redactions: &[&Redaction],
) -> Vec<u8> {
    let (data, flags, comment): (&[u8], Option<u32>, Option<String>) = match event {
        Event::Send(b) => (b, Some(2), None),
        Event::Recv { bytes, .. } => (bytes, Some(1), None),
        Event::Tick(_) => (&[], None, Some("timeout".into())),
        Event::Disconnect => (&[], None, Some("disconnect".into())),
        Event::Control(c) => (&[], None, Some(format!("control {}", control_to_json(c)))),
    };
    let mut body = Vec::new();
    body.extend_from_slice(&interface.to_le_bytes());
    body.extend_from_slice(&((time >> 32) as u32).to_le_bytes());
    body.extend_from_slice(&(time as u32).to_le_bytes());
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(&(data.len() as u32).to_le_bytes());
    body.extend_from_slice(data);
    body.resize(body.len().div_ceil(4) * 4, 0);
    if let Some(f) = flags {
        push_option(&mut body, 2, &f.to_le_bytes());
    }
    if let Some(c) = comment {
        push_option(&mut body, 1, c.as_bytes());
    }
    for r in redactions {
        let text = format!(
            "redacted {} {} {} {}",
            r.key,
            r.kind.name(),
            r.offset,
            r.size
        );
        push_option(&mut body, 1, text.as_bytes());
    }
    end_options(&mut body);
    block(EPB, &body)
}

/// The time a block of `event` carries, given the time of the last recv or tick (which it then becomes).
pub(crate) fn event_time(event: &Event, last: &mut Millis) -> Millis {
    if let Event::Recv { at, .. } | Event::Tick(at) = event {
        *last = *at;
    }
    *last
}

/// A transcript as pcapng bytes (the conventions are in the module docs). The same transcript always gives the same
/// bytes.
pub fn export(transcript: &Transcript) -> Vec<u8> {
    let mut out = section_header(transcript.description.as_deref());
    out.extend(interface_block(transcript.kind));
    let mut last = 0;
    for (i, event) in transcript.events.iter().enumerate() {
        let time = event_time(event, &mut last);
        let spans: Vec<&Redaction> = transcript
            .redactions
            .iter()
            .filter(|r| r.event == i)
            .collect();
        out.extend(packet_block(0, event, time, &spans));
    }
    out
}

/// What [`import`] read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcapngRead {
    /// The transcript of every complete block.
    pub transcript: Transcript,
    /// `Some(offset)` when the file ends inside a block (a log cut off) or is empty: the start of the first incomplete
    /// block. `None` for a complete file.
    pub cut_off: Option<usize>,
}

/// Whether `bytes` start like a pcapng file (the section header block type).
pub fn is_pcapng(bytes: &[u8]) -> bool {
    bytes.starts_with(&SHB.to_le_bytes())
}

#[derive(Clone, Copy)]
struct Order(bool);

impl Order {
    fn u16(self, b: &[u8]) -> u16 {
        let a = [b[0], b[1]];
        if self.0 {
            u16::from_le_bytes(a)
        } else {
            u16::from_be_bytes(a)
        }
    }
    fn u32(self, b: &[u8]) -> u32 {
        let a = [b[0], b[1], b[2], b[3]];
        if self.0 {
            u32::from_le_bytes(a)
        } else {
            u32::from_be_bytes(a)
        }
    }
}

type Options<'a> = Vec<(u16, &'a [u8])>;

fn options<'a>(mut rest: &'a [u8], order: Order, offset: usize, name: &str) -> Result<Options<'a>> {
    let mut out = Vec::new();
    while rest.len() >= 4 {
        let (code, len) = (order.u16(rest), order.u16(&rest[2..]) as usize);
        if code == 0 {
            break;
        }
        if 4 + len > rest.len() {
            return Err(IoError::pcapng(
                offset,
                format!("{name} option"),
                format!("option {code} of {len} byte(s) runs past its block"),
            ));
        }
        out.push((code, &rest[4..4 + len]));
        rest = &rest[(4 + len.div_ceil(4) * 4).min(rest.len())..];
    }
    Ok(out)
}

struct Interface {
    link: u16,
    ticks_per_second: u128,
}

fn resolution(value: Option<&[u8]>, offset: usize) -> Result<u128> {
    let Some(&b) = value.and_then(|v| v.first()) else {
        return Ok(1_000_000);
    };
    let n = u32::from(b & 0x7f);
    let base: u128 = if b & 0x80 == 0 { 10 } else { 2 };
    let max = if base == 10 { 30 } else { 100 };
    if n > max {
        return Err(IoError::pcapng(
            offset,
            "interface description",
            format!("if_tsresol {b:#04x} is out of range"),
        ));
    }
    Ok(base.pow(n))
}

fn host_kind(name: &str) -> Option<GeneratedKind> {
    match name {
        "host_name" => Some(GeneratedKind::HostName),
        "adapter_address" => Some(GeneratedKind::AdapterAddress),
        "local_time" => Some(GeneratedKind::LocalTime),
        _ => None,
    }
}

fn is_rigpack_comment(text: &str) -> bool {
    text == "timeout"
        || text == "disconnect"
        || text.starts_with("control ")
        || text.starts_with("redacted ")
}

/// Read pcapng bytes into a transcript. Both byte orders are read and unknown blocks are skipped. A malformed block is
/// refused with its byte offset and its name ([`IoError::Pcapng`]); a file that only ends inside a block is not
/// malformed: the events of the complete blocks come back with the offset of the cut ([`PcapngRead::cut_off`]).
pub fn import(bytes: &[u8]) -> Result<PcapngRead> {
    let mut transcript = Transcript::new(Kind::Stream, Vec::new());
    let cut = |t: Transcript, at: usize| {
        Ok(PcapngRead {
            transcript: t,
            cut_off: Some(at),
        })
    };
    let head = SHB.to_le_bytes();
    let known = bytes.len().min(4);
    if bytes[..known] != head[..known] {
        return Err(IoError::pcapng(
            0,
            "section header",
            "the first block is not a section header",
        ));
    }
    if bytes.len() < 12 {
        return cut(transcript, 0);
    }
    let order = match bytes[8..12] {
        [0x4d, 0x3c, 0x2b, 0x1a] => Order(true),
        [0x1a, 0x2b, 0x3c, 0x4d] => Order(false),
        _ => return Err(IoError::pcapng(0, "section header", "bad byte-order magic")),
    };
    let mut interfaces: Vec<Interface> = Vec::new();
    let mut pos = 0usize;
    while pos < bytes.len() {
        let remaining = bytes.len() - pos;
        if remaining < 8 {
            return cut(transcript, pos);
        }
        let (kind, total) = (
            order.u32(&bytes[pos..]),
            order.u32(&bytes[pos + 4..]) as usize,
        );
        let name = match kind {
            SHB => "section header",
            IDB => "interface description",
            EPB => "enhanced packet",
            _ => "block",
        };
        if total < 12 || total % 4 != 0 {
            return Err(IoError::pcapng(
                pos,
                name,
                format!("total length {total} is below 12 or not a multiple of 4"),
            ));
        }
        if total > remaining {
            return cut(transcript, pos);
        }
        if order.u32(&bytes[pos + total - 4..]) as usize != total {
            return Err(IoError::pcapng(
                pos,
                name,
                "leading and trailing lengths differ",
            ));
        }
        let body = &bytes[pos + 8..pos + total - 4];
        match kind {
            SHB if pos == 0 => {
                if body.len() < 16 {
                    return Err(IoError::pcapng(pos, name, "block is too short"));
                }
                let opts = options(&body[16..], order, pos, name)?;
                transcript.description = opts
                    .iter()
                    .find(|(c, _)| *c == 1)
                    .map(|(_, v)| String::from_utf8_lossy(v).into_owned());
            }
            IDB => {
                if body.len() < 8 {
                    return Err(IoError::pcapng(pos, name, "block is too short"));
                }
                let opts = options(&body[8..], order, pos, name)?;
                let res = opts.iter().find(|(c, _)| *c == 9).map(|(_, v)| *v);
                if interfaces.is_empty() && order.u16(body) == LINKTYPE_PACKET {
                    transcript.kind = Kind::Packet;
                }
                interfaces.push(Interface {
                    link: order.u16(body),
                    ticks_per_second: resolution(res, pos)?,
                });
            }
            EPB => packet(&mut transcript, body, order, pos, &interfaces)?,
            _ => {}
        }
        pos += total;
    }
    Ok(PcapngRead {
        transcript,
        cut_off: None,
    })
}

fn packet(
    t: &mut Transcript,
    body: &[u8],
    order: Order,
    pos: usize,
    interfaces: &[Interface],
) -> Result<()> {
    let name = "enhanced packet";
    if body.len() < 20 {
        return Err(IoError::pcapng(pos, name, "block is too short"));
    }
    let iface = interfaces.get(order.u32(body) as usize).ok_or_else(|| {
        IoError::pcapng(
            pos,
            name,
            format!(
                "the packet names the undefined interface {}",
                order.u32(body)
            ),
        )
    })?;
    let stamp = (u64::from(order.u32(&body[4..])) << 32) | u64::from(order.u32(&body[8..]));
    let time = (u128::from(stamp) * 1000 / iface.ticks_per_second) as Millis;
    let captured = order.u32(&body[12..]) as usize;
    if captured > body.len() - 20 {
        return Err(IoError::pcapng(
            pos,
            name,
            format!(
                "captured length {captured} is larger than the block ({} byte(s) of data room)",
                body.len() - 20
            ),
        ));
    }
    let data = &body[20..20 + captured];
    let opt_start = (20 + captured.div_ceil(4) * 4).min(body.len());
    let opts = options(&body[opt_start..], order, pos, name)?;
    let comments: Vec<String> = opts
        .iter()
        .filter(|(c, _)| *c == 1)
        .map(|(_, v)| String::from_utf8_lossy(v).into_owned())
        .collect();
    let rigpack = comments.iter().any(|c| is_rigpack_comment(c));
    if rigpack && iface.link != LINKTYPE_STREAM && iface.link != LINKTYPE_PACKET {
        return Err(IoError::pcapng(
            pos,
            name,
            format!(
                "rigpack comments on an interface of link type {}, not {LINKTYPE_STREAM} or {LINKTYPE_PACKET}",
                iface.link
            ),
        ));
    }
    let flags = opts
        .iter()
        .find(|(c, v)| *c == 2 && v.len() == 4)
        .map(|(_, v)| order.u32(v) & 3);
    let index = t.events.len();
    let bad = |m: String| IoError::pcapng(pos, name, m);
    let mut event = None;
    let mut spans = Vec::new();
    for c in &comments {
        if c == "timeout" {
            event = Some(Event::Tick(time));
        } else if c == "disconnect" {
            event = Some(Event::Disconnect);
        } else if let Some(json) = c.strip_prefix("control ") {
            let v = serde_json::from_str(json).map_err(|e| bad(format!("control: {e}")))?;
            let control = control_from_json(&v, index).map_err(|e| bad(e.to_string()))?;
            event = Some(Event::Control(control));
        } else if let Some(rest) = c.strip_prefix("redacted ") {
            let w: Vec<&str> = rest.split_whitespace().collect();
            let parsed = match w[..] {
                [key, kind, off, size] => host_kind(kind)
                    .zip(off.parse::<usize>().ok())
                    .zip(size.parse::<usize>().ok())
                    .map(|((kind, offset), size)| Redaction {
                        key: key.to_string(),
                        kind,
                        event: index,
                        offset,
                        size,
                    }),
                _ => None,
            };
            spans.push(parsed.ok_or_else(|| bad(format!("bad redaction comment {c:?}")))?);
        }
    }
    let event = match (event, flags) {
        (Some(e), _) => e,
        (None, Some(2)) => Event::Send(data.to_vec()),
        (None, Some(1)) => Event::Recv {
            at: time,
            bytes: data.to_vec(),
        },
        (None, _) if data.is_empty() => return Ok(()),
        (None, _) => Event::Recv {
            at: time,
            bytes: data.to_vec(),
        },
    };
    if matches!(event, Event::Send(_) | Event::Recv { .. }) {
        t.redactions.extend(spans);
    }
    t.events.push(event);
    Ok(())
}
