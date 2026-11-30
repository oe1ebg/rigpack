//! A sans-IO fake TP-1 (made up): it takes one OUT packet and returns its IN answer. It holds an image, a password and
//! an identity (normal or maintenance), and it knows the programming mode:
//!
//! * a wrong password is refused, and so is every command before the enter (and the maintenance mode);
//! * `ident` answers the class (normal or maintenance), the model code and the firmware of the image header;
//! * `read` and `read entry` answer from the image;
//! * `announce` opens a buffer of the announced length; `write` fills it at the block's address; a block that leaves
//!   the buffer is refused;
//! * `leave` decompresses the stream and installs the image only when exactly the announced length arrived and the
//!   result has the announced image length; otherwise it is refused and the image stays as it was.
//!
//! * A radio that asks (schema 0.3.15, P26): [`FakeRadio::requesting`] gives it a list of slices it asks for, in its own
//!   order and size, and [`FakeRadio::next_request`] hands out the next request packet (a repeat and a skipped slice are
//!   just entries or gaps of the list; the last request asks for zero bytes). A `write` block then lands at its image
//!   address in a copy of the image; the leave installs the copy.
//!
//! * A fixed padded read (schema 0.3.18, P38): [`FakeRadio::with_fixed_answers`] makes it answer each block read in the
//!   fixed padded framing, per block with a checksum over the padding, over the valid bytes only, or over neither.
//!
//! * A padded write (schema 0.3.20, P38): [`FakeRadio::with_padded_writes`] makes it take stream blocks only in the
//!   padded request framing; an unpadded block, or a padded one that fails the strict check, is refused.
//!
//! Error injection: no answer, a short answer, a wrong checksum, a refusal or a disconnect, at the packet with a
//! given index. The fake holds no clock and does no I/O.

use std::collections::VecDeque;

use crate::image::read_layout;
use crate::proto::{
    answer, checksum, cmd, fixed_answer, message, mode, request_framing, CLASS_MAINTENANCE,
    CLASS_NORMAL, PASSWORD, SELECTOR, STATUS_NAK, STATUS_OK, SYNC,
};
use crate::seal::decompress;
use crate::tp_spec;
use rigpack_proto::Coverage;

/// Who the radio says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Who {
    /// The normal identity.
    Normal,
    /// The maintenance identity (refused by every machine of the pack).
    Maintenance,
}

/// An injected error, applied to the answer of the packet with this index (0 is the first packet the radio gets).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// No error.
    None,
    /// The radio does not answer.
    NoAnswer(usize),
    /// Only the first half of the answer arrives.
    ShortAnswer(usize),
    /// The last byte (the checksum) of the answer is wrong.
    BadChecksum(usize),
    /// The radio refuses the command.
    Nak(usize),
    /// The radio is gone.
    Disconnect(usize),
}

/// How the radio frames one block answer of a fixed padded read (schema 0.3.18, P38).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FixedStyle {
    /// The checksum covers the padding.
    Padded,
    /// The checksum covers only the valid bytes.
    Unpadded,
    /// The checksum verifies under neither coverage.
    Neither,
}

/// What the radio does with a packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reply {
    /// The IN packet.
    Packet(Vec<u8>),
    /// Nothing comes back.
    Silence,
    /// The radio is gone.
    Gone,
}

/// The fake TP-1.
#[derive(Debug, Clone)]
pub struct FakeRadio {
    image: Vec<u8>,
    password: Vec<u8>,
    who: Who,
    fault: Fault,
    packets: usize,
    entered: bool,
    announced: Option<(usize, usize)>,
    stream: Vec<u8>,
    received: usize,
    clock: Option<u16>,
    /// Edits the radio applies to its image when it commits a write (P32): bits to flip at an offset.
    commit_flips: Vec<(usize, u8)>,
    /// Ranges of the image the radio rewrites when it commits a write: every byte grows by one.
    commit_rewrites: Vec<(usize, usize)>,
    /// The slices a requesting radio still asks for (address, count), then the zero-count request that ends it.
    asks: VecDeque<(u16, u16)>,
    /// The copy of the image a requested write fills; installed at the leave.
    pending: Option<Vec<u8>>,
    /// Whether the radio sent the zero-count request.
    asked_end: bool,
    /// The framing of the block answers of a fixed padded read: one style per block read, in order; `None` answers
    /// in plain packets. A read past the list is answered `Padded`.
    fixed: Option<Vec<FixedStyle>>,
    /// How many block reads the radio has answered.
    reads: usize,
    /// Whether the radio takes stream blocks only in the padded request framing (schema 0.3.20, P38).
    padded_writes: bool,
}

/// The fixed padded frame of the answer packet `packet` in `style`.
fn fixed_reply(packet: &[u8], style: FixedStyle) -> Vec<u8> {
    let coverage = match style {
        FixedStyle::Padded => Coverage::Padded,
        FixedStyle::Unpadded | FixedStyle::Neither => Coverage::Unpadded,
    };
    let mut frame = fixed_answer(packet, coverage);
    if style == FixedStyle::Neither {
        let right = [Coverage::Padded, Coverage::Unpadded]
            .map(|c| fixed_answer(packet, c)[frame.len() - 1]);
        let last = frame.len() - 1;
        frame[last] = (0..=255u8).find(|b| !right.contains(b)).unwrap_or(0);
    }
    frame
}

fn word(b: &[u8]) -> usize {
    b.iter().fold(0, |a, &x| (a << 8) | usize::from(x))
}

impl FakeRadio {
    /// A radio holding `image`, with the made-up password of the pack.
    pub fn new(image: Vec<u8>, who: Who) -> FakeRadio {
        FakeRadio::with_password(image, who, PASSWORD)
    }

    /// A radio with another password (the machines of the pack then fail at the enter step).
    pub fn with_password(image: Vec<u8>, who: Who, password: &[u8]) -> FakeRadio {
        FakeRadio {
            image,
            password: password.to_vec(),
            who,
            fault: Fault::None,
            packets: 0,
            entered: false,
            announced: None,
            stream: Vec::new(),
            received: 0,
            clock: None,
            commit_flips: Vec::new(),
            commit_rewrites: Vec::new(),
            asks: VecDeque::new(),
            pending: None,
            asked_end: false,
            fixed: None,
            reads: 0,
            padded_writes: false,
        }
    }

    /// The same radio taking every stream block only in the padded request framing (schema 0.3.20, P38): a block
    /// that is not a frame of exactly the framing's size with a valid length, pure padding and the declared sum8 is
    /// refused; an accepted one is handled by its valid bytes (the whole packet).
    pub fn with_padded_writes(mut self) -> FakeRadio {
        self.padded_writes = true;
        self
    }

    /// The same radio answering every block read in the fixed padded framing (schema 0.3.18, P38): block `i` in the
    /// style `styles[i]` (padded for a block past the list).
    pub fn with_fixed_answers(mut self, styles: &[FixedStyle]) -> FakeRadio {
        self.fixed = Some(styles.to_vec());
        self
    }

    /// A radio that writes at its own requests: it asks for these slices (address, count) in this order, then for zero
    /// bytes. The write blocks it gets land at their image addresses in a copy of its image, which the leave installs.
    pub fn requesting(mut self, asks: &[(u16, u16)]) -> FakeRadio {
        self.asks = asks.iter().copied().collect();
        self.pending = Some(self.image.clone());
        self.asked_end = false;
        self
    }

    /// The next request packet of a requesting radio: a slice, then the request for zero bytes, then none.
    pub fn next_request(&mut self) -> Option<Vec<u8>> {
        self.pending.as_ref()?;
        if let Some((a, n)) = self.asks.pop_front() {
            return Some(message(cmd::REQUEST, mode::NORMAL, a, n, &[]));
        }
        if self.asked_end {
            return None;
        }
        self.asked_end = true;
        Some(message(cmd::REQUEST, mode::NORMAL, 0, 0, &[]))
    }

    /// When the radio commits a write (the leave that installs the image), it flips the bits `bits` of the byte at
    /// `offset` (P32: a bit inside a declared mask, or outside it).
    pub fn flip_at_commit(mut self, offset: usize, bits: u8) -> FakeRadio {
        self.commit_flips.push((offset, bits));
        self
    }

    /// When the radio commits a write, it rewrites the `size` bytes at `offset` (each grows by one).
    pub fn rewrite_at_commit(mut self, offset: usize, size: usize) -> FakeRadio {
        self.commit_rewrites.push((offset, size));
        self
    }

    fn commit(&mut self) {
        for &(at, bits) in &self.commit_flips {
            self.image[at] ^= bits;
        }
        for &(at, size) in &self.commit_rewrites {
            for b in &mut self.image[at..at + size] {
                *b = b.wrapping_add(1);
            }
        }
    }

    /// The same radio, its header declaring the total `total` (a made-up size, little endian) for a sized read
    /// (schema 0.3.6). The radio still holds the whole image: a sized read takes `total` bytes of it, and a total
    /// outside the limits of the plan stops that read after its first block.
    pub fn with_declared_size(mut self, total: u32) -> FakeRadio {
        if let Some(f) = tp_spec().field("tp.header.total_size") {
            if let Some(b) = self.image.get_mut(f.offset..f.offset + f.size) {
                b.copy_from_slice(&total.to_le_bytes()[..f.size.min(4)]);
            }
        }
        self
    }

    /// The same radio with an injected error.
    pub fn with_fault(mut self, fault: Fault) -> FakeRadio {
        self.fault = fault;
        self
    }

    /// The image the radio holds now.
    pub fn image(&self) -> &[u8] {
        &self.image
    }

    /// True while the radio is in programming mode.
    pub fn entered(&self) -> bool {
        self.entered
    }

    /// The minute of the day the clock was last set to.
    pub fn clock(&self) -> Option<u16> {
        self.clock
    }

    /// How many packets the radio has received.
    pub fn packets(&self) -> usize {
        self.packets
    }

    /// One OUT packet in, the IN answer out.
    pub fn handle(&mut self, packet: &[u8]) -> Reply {
        let index = self.packets;
        self.packets += 1;
        let (command, answered) = match self.respond(packet) {
            Some(r) => r,
            None => return Reply::Silence,
        };
        let mut reply = answered;
        if command == cmd::READ && reply.len() > 8 && reply[6] == STATUS_OK {
            if let Some(styles) = &self.fixed {
                let style = styles
                    .get(self.reads)
                    .copied()
                    .unwrap_or(FixedStyle::Padded);
                self.reads += 1;
                reply = fixed_reply(&reply, style);
            }
        }
        match self.fault {
            Fault::NoAnswer(i) if i == index => return Reply::Silence,
            Fault::Disconnect(i) if i == index => return Reply::Gone,
            Fault::ShortAnswer(i) if i == index => reply.truncate(reply.len() / 2),
            Fault::BadChecksum(i) if i == index => {
                let last = reply.len() - 1;
                reply[last] ^= 0xFF;
            }
            Fault::Nak(i) if i == index => reply = answer(command, STATUS_NAK, &[]),
            _ => {}
        }
        Reply::Packet(reply)
    }

    fn nak(command: u16) -> Option<(u16, Vec<u8>)> {
        Some((command, answer(command, STATUS_NAK, &[])))
    }

    fn respond(&mut self, packet: &[u8]) -> Option<(u16, Vec<u8>)> {
        let valid;
        let packet = if self.padded_writes && packet.get(3..5) == Some(&cmd::WRITE.to_be_bytes()) {
            match request_framing().strict_valid(packet) {
                Some(v) => {
                    valid = v.to_vec();
                    &valid[..]
                }
                None => return Self::nak(cmd::WRITE),
            }
        } else {
            packet
        };
        let n = packet.len();
        if n < 11 || packet[0] != SYNC || word(&packet[1..3]) + 4 != n {
            return None;
        }
        if checksum(&packet[..n - 1]) != packet[n - 1] {
            return None;
        }
        let p = &packet[3..n - 1];
        let command = word(&p[..2]) as u16;
        if p[2] != SELECTOR {
            return Self::nak(command);
        }
        let md = p[3];
        let ok = |body: &[u8]| Some((command, answer(command, STATUS_OK, body)));
        if command == cmd::ENTER {
            let good = md == mode::PROGRAMMING && p.len() >= 8 && p[8..] == self.password[..];
            return if good {
                self.entered = true;
                ok(&[])
            } else {
                Self::nak(command)
            };
        }
        if !self.entered {
            return Self::nak(command);
        }
        match command {
            cmd::IDENT => {
                let class = match self.who {
                    Who::Normal => CLASS_NORMAL,
                    Who::Maintenance => CLASS_MAINTENANCE,
                };
                let mut body = vec![class];
                body.extend_from_slice(self.image.get(4..16).unwrap_or(&[0; 12]));
                ok(&body)
            }
            cmd::READ if p.len() == 8 => {
                let (a, l) = (word(&p[4..6]), word(&p[6..8]));
                match self.image.get(a..a + l) {
                    Some(data) if l > 0 => {
                        let mut body = p[4..8].to_vec();
                        body.extend_from_slice(data);
                        ok(&body)
                    }
                    _ => Self::nak(command),
                }
            }
            cmd::READ_ENTRY if p.len() == 7 => match self.entry(p[4], word(&p[5..7])) {
                Some(record) => {
                    let mut body = p[4..7].to_vec();
                    body.push(record.len() as u8);
                    body.extend_from_slice(&record);
                    ok(&body)
                }
                None => Self::nak(command),
            },
            cmd::ANNOUNCE if p.len() == 12 => {
                let (t, i) = (word(&p[4..8]), word(&p[8..12]));
                if t == 0 || i == 0 {
                    return Self::nak(command);
                }
                self.announced = Some((t, i));
                self.stream = vec![0; t];
                self.received = 0;
                ok(&[])
            }
            cmd::WRITE if self.pending.is_some() && p.len() == 8 + word(&p[6..8]) => {
                let (a, l) = (word(&p[4..6]), word(&p[6..8]));
                match self.pending.as_mut().and_then(|im| im.get_mut(a..a + l)) {
                    Some(at) if l > 0 => {
                        at.copy_from_slice(&p[8..]);
                        ok(&p[4..8])
                    }
                    _ => Self::nak(command),
                }
            }
            cmd::WRITE if p.len() >= 8 && p.len() == 8 + word(&p[6..8]) => {
                let (a, l) = (word(&p[4..6]), word(&p[6..8]));
                match self.announced {
                    Some((t, _)) if l > 0 && a + l <= t => {
                        self.stream[a..a + l].copy_from_slice(&p[8..]);
                        self.received += l;
                        ok(&p[4..8])
                    }
                    _ => Self::nak(command),
                }
            }
            cmd::LEAVE if p.len() == 8 && md == mode::NORMAL => {
                if let Some(image) = self.pending.take() {
                    self.image = image;
                    self.commit();
                }
                if let Some((t, i)) = self.announced.take() {
                    let image = decompress(&self.stream, i).ok().filter(|im| im.len() == i);
                    match image {
                        Some(im) if self.received == t => {
                            self.image = im;
                            self.commit();
                        }
                        _ => {
                            self.stream.clear();
                            return Self::nak(command);
                        }
                    }
                    self.stream.clear();
                }
                self.entered = false;
                ok(&[])
            }
            cmd::CLOCK if p.len() == 8 && word(&p[4..6]) < 1440 => {
                self.clock = Some(word(&p[4..6]) as u16);
                ok(&[])
            }
            _ => Self::nak(command),
        }
    }

    /// The record `entry` of the table `table` of the image, by the directory.
    fn entry(&self, table: u8, entry: usize) -> Option<Vec<u8>> {
        let layout = read_layout(tp_spec(), &self.image).ok()?;
        let e = layout.entries.iter().find(|e| e.id == i64::from(table))?;
        if entry >= e.count || e.record_size > 255 {
            return None;
        }
        let at = e.offset + entry * e.record_size;
        self.image.get(at..at + e.record_size).map(<[u8]>::to_vec)
    }
}
