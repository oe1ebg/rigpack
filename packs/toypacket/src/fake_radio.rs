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
//! * A padded write (schema 0.3.22, P38): [`FakeRadio::with_padded_writes`] makes it take stream blocks only in the
//!   padded request framing; an unpadded block, or a padded one that fails the strict check, is refused.
//! * A diagnostic mode (schema 0.3.20, P40): `diag enter` opens it, `diag size` and `diag read` answer for the numbered
//!   regions of [`diagnostic_blob`], and `leave` closes it. [`FakeRadio::with_diagnostic_size`] makes the radio report
//!   another size for a region. A record is a table entry of the image, read by `read entry`.
//!
//! * Live items (made up, ADR 0017): `live get` and `live set` answer from the radio's own live state while it is in
//!   programming mode. [`FakeRadio::refusing_live_item`] refuses a set, [`FakeRadio::dropping_at_live_set`] loses the
//!   link at the first set and [`FakeRadio::ignoring_live_item`] acknowledges a set and keeps the old value.
//!
//! Error injection: no answer, a short answer, a wrong checksum, a refusal or a disconnect, at the packet with a
//! given index. The fake holds no clock and does no I/O.

use std::collections::VecDeque;

use crate::image::read_layout;
use crate::proto::{
    answer, checksum, cmd, decode_live, fixed_answer, message, mode, protocol, request_framing,
    CLASS_MAINTENANCE, CLASS_NORMAL, LIVE_MAXIMA, PASSWORD, RELOCK_SYNC, SELECTOR, SETSECRET_SYNC,
    STATUS_NAK, STATUS_OK, STATUS_PASSWORD, SYNC, UNLOCK_SYNC,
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
    /// Whether the radio takes stream blocks only in the padded request framing (schema 0.3.22, P38).
    padded_writes: bool,
    /// The unit number of the last stamp frame the radio took (schema 0.3.27, P52).
    stamp: Option<u16>,
    /// Whether the radio is in its diagnostic mode.
    diag: bool,
    /// The size the radio reports for a region instead of its own.
    diag_size: Option<(u8, u16)>,
    /// Whether the radio serves a record read outside the programming mode.
    open_records: bool,
    /// Whether the file session is open (schema 0.3.23).
    files: bool,
    /// The selected file.
    file_sel: Option<usize>,
    /// The size the radio reports for a selected file instead of its own.
    file_select: Option<u16>,
    /// Whether the radio answers a chunk with one byte too few.
    file_short: bool,
    /// Whether the radio answers an enter with a request for a password (made up) instead of an accepted answer.
    asks_password: bool,
    /// The live items: key and current value, in the order of [`LIVE_MAXIMA`].
    live: Vec<(&'static str, u64)>,
    /// The live item whose set is refused.
    live_refused: Option<&'static str>,
    /// The live item whose set is acknowledged and not applied.
    live_ignored: Option<&'static str>,
    /// Whether the link drops at a live set.
    live_drop: bool,
    /// The phrase of a locked radio (schema 0.3.33, P58): every command but an unlock is refused until the phrase
    /// arrives, and a leave locks the radio again.
    lock: Option<Vec<u8>>,
    /// Whether the locked radio is unlocked now.
    unlocked: bool,
    /// How many unlock frames (right or wrong) the radio got.
    unlock_frames: usize,
    /// How many re-lock frames the radio accepted.
    relocks: usize,
    /// Whether the radio refuses every re-lock frame.
    relock_refused: bool,
    /// The form in which a locked radio echoes the received phrase in the body of its unlock answer (made up).
    echo: Option<Echo>,
}

/// The form of the phrase that an echoing locked radio puts in the body of its unlock answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Echo {
    /// The phrase without its trailing padding bytes (the pad byte of the pack, a space).
    Plain,
    /// The phrase as the unlock frame holds it: the whole field, padding included.
    Padded,
}

/// The made-up values the live items start with, in the order of [`LIVE_MAXIMA`].
pub const LIVE_DEFAULTS: [u64; 2] = [7, 2];

/// The made-up files of the fake radio: name and size (schema 0.3.23, P42).
pub const FILES: [(&str, usize); 3] = [("alpha.dat", 100), ("beta.dat", 64), ("gamma.dat", 0)];

/// The content of the made-up file `index`.
pub fn file_content(index: usize) -> Option<Vec<u8>> {
    let (_, n) = *FILES.get(index)?;
    Some(
        (0..n)
            .map(|i| ((i * 7 + index * 13 + 5) % 251) as u8)
            .collect(),
    )
}

/// The made-up diagnostic region `region` of the fake radio: region 1 has 100 bytes, region 2 has 40, any other none.
pub fn diagnostic_blob(region: u32) -> Option<Vec<u8>> {
    let (n, a, b) = match region {
        1 => (100usize, 3usize, 1usize),
        2 => (40, 5, 2),
        _ => return None,
    };
    Some((0..n).map(|i| ((i * a + b) % 251) as u8).collect())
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
            stamp: None,
            diag: false,
            diag_size: None,
            open_records: false,
            files: false,
            file_sel: None,
            file_select: None,
            file_short: false,
            asks_password: false,
            live: LIVE_MAXIMA
                .iter()
                .zip(LIVE_DEFAULTS)
                .map(|((key, _), value)| (*key, value))
                .collect(),
            live_refused: None,
            live_ignored: None,
            live_drop: false,
            lock: None,
            unlocked: false,
            unlock_frames: 0,
            relocks: 0,
            relock_refused: false,
            echo: None,
        }
    }

    /// The same radio locked with `phrase` (schema 0.3.33, P58): it refuses every command until a good unlock frame
    /// arrives, takes a re-lock frame, and is locked again after a leave. The set-secret frame is always refused.
    pub fn locked(mut self, phrase: &[u8]) -> FakeRadio {
        self.lock = Some(phrase.to_vec());
        self
    }

    /// The same locked radio echoing the received phrase in the body of its unlock answer, in the form `echo`. The
    /// answer stays a good answer.
    pub fn echoing(mut self, echo: Echo) -> FakeRadio {
        self.echo = Some(echo);
        self
    }

    /// The same locked radio refusing every re-lock frame.
    pub fn refusing_relock(mut self) -> FakeRadio {
        self.relock_refused = true;
        self
    }

    /// How many unlock frames the radio got, right or wrong.
    pub fn unlock_frames(&self) -> usize {
        self.unlock_frames
    }

    /// How many re-lock frames the radio accepted.
    pub fn relocks(&self) -> usize {
        self.relocks
    }

    /// Whether a locked radio is unlocked now.
    pub fn unlocked(&self) -> bool {
        self.unlocked
    }

    /// The answer of a locked radio to a frame, when it decides before the ordinary commands: an unlock, a re-lock,
    /// the set-secret frame, or any other frame while the radio is locked. `None`: the ordinary commands decide.
    #[allow(clippy::type_complexity)]
    fn respond_locked(&mut self, packet: &[u8]) -> Option<Option<(u16, Vec<u8>)>> {
        let phrase = self.lock.clone()?;
        let sum_ok = |n: usize| packet.len() == n && checksum(&packet[..n - 1]) == packet[n - 1];
        match packet.first().copied() {
            Some(UNLOCK_SYNC) => {
                self.unlock_frames += 1;
                let ok = sum_ok(6) && packet[1..5] == phrase[..];
                self.unlocked |= ok;
                let status = if ok { STATUS_OK } else { STATUS_NAK };
                let body: &[u8] = match (ok, self.echo) {
                    (true, Some(Echo::Padded)) => &phrase,
                    (true, Some(Echo::Plain)) => {
                        let end = phrase.iter().rposition(|b| *b != b' ').map_or(0, |i| i + 1);
                        &phrase[..end]
                    }
                    _ => &[],
                };
                Some(Some((cmd::UNLOCK, answer(cmd::UNLOCK, status, body))))
            }
            Some(RELOCK_SYNC) => {
                let ok = sum_ok(2) && self.unlocked && !self.relock_refused;
                if ok {
                    self.unlocked = false;
                    self.relocks += 1;
                }
                let status = if ok { STATUS_OK } else { STATUS_NAK };
                Some(Some((cmd::RELOCK, answer(cmd::RELOCK, status, &[]))))
            }
            Some(SETSECRET_SYNC) => Some(Self::nak(cmd::SET_SECRET)),
            _ if !self.unlocked => {
                let command = u16::from_be_bytes([*packet.get(3)?, *packet.get(4)?]);
                if command == cmd::LEAVE {
                    return None;
                }
                Some(Self::nak(command))
            }
            _ => None,
        }
    }

    /// The same radio answering a good enter with a request for a password (status [`STATUS_PASSWORD`]). The radio is
    /// in its mode then; the pack has no password mode, so its machines refuse and leave.
    pub fn asking_for_password(mut self) -> FakeRadio {
        self.asks_password = true;
        self
    }

    /// The unit number the radio received in a stamp frame (schema 0.3.27, P52), or `None` when it received none.
    pub fn stamp(&self) -> Option<u16> {
        self.stamp
    }

    /// The same radio taking every stream block only in the padded request framing (schema 0.3.22, P38): a block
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

    /// The same radio serving a record read (a table entry) outside the programming mode (schema 0.3.20, P46).
    pub fn with_open_records(mut self) -> FakeRadio {
        self.open_records = true;
        self
    }

    /// The same radio reporting `size` for the diagnostic region `region` (an oversize or a zero size, say).
    pub fn with_diagnostic_size(mut self, region: u8, size: u16) -> FakeRadio {
        self.diag_size = Some((region, size));
        self
    }

    /// The same radio reporting `size` for every selected file (an oversize, say).
    pub fn with_file_select_size(mut self, size: u16) -> FakeRadio {
        self.file_select = Some(size);
        self
    }

    /// The same radio ending every chunk one byte early.
    pub fn with_short_chunks(mut self) -> FakeRadio {
        self.file_short = true;
        self
    }

    /// The same radio refusing every set of the live item `key` with [`STATUS_NAK`].
    pub fn refusing_live_item(mut self, key: &'static str) -> FakeRadio {
        self.live_refused = Some(key);
        self
    }

    /// The same radio acknowledging a set of the live item `key` and keeping the old value.
    pub fn ignoring_live_item(mut self, key: &'static str) -> FakeRadio {
        self.live_ignored = Some(key);
        self
    }

    /// The same radio losing the link when it gets a live set.
    pub fn dropping_at_live_set(mut self) -> FakeRadio {
        self.live_drop = true;
        self
    }

    /// The current value of the live item `key`.
    pub fn live_value(&self, key: &str) -> Option<u64> {
        self.live.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }

    /// The same radio with another value of the live item `key`.
    pub fn with_live_value(mut self, key: &str, value: u64) -> FakeRadio {
        self.set_live(key, value);
        self
    }

    fn set_live(&mut self, key: &str, value: u64) {
        if let Some(item) = self.live.iter_mut().find(|(k, _)| *k == key) {
            item.1 = value;
        }
    }

    /// The answer body of a live get with the command `text`.
    fn live_read(&self, text: &str) -> Option<Vec<u8>> {
        self.live.iter().find_map(|(key, value)| {
            let item = protocol().item(key)?;
            (item.get == text).then(|| format!("{}{value}", item.answer_prefix).into_bytes())
        })
    }

    /// Apply a live set with the command `text` and return the answer body; `None` refuses it.
    fn live_write(&mut self, text: &str) -> Option<Vec<u8>> {
        let (key, value, set_answer) = self.live.iter().find_map(|(key, _)| {
            let item = protocol().item(key)?;
            let (head, tail) = item.set.split_once("{value}")?;
            let digits = text.strip_prefix(head)?.strip_suffix(tail)?;
            let value = decode_live(key, digits.as_bytes())?.as_u64()?;
            Some((*key, value, item.set_answer.clone()))
        })?;
        if self.live_refused == Some(key) {
            return None;
        }
        if self.live_ignored != Some(key) {
            self.set_live(key, value);
        }
        Some(if set_answer == "echo" {
            text.as_bytes().to_vec()
        } else {
            set_answer.into_bytes()
        })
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
        if self.live_drop && packet.get(3..5) == Some(&cmd::LIVE_SET.to_be_bytes()) {
            return Reply::Gone;
        }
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
        if let Some(decided) = self.respond_locked(packet) {
            return decided;
        }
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
                if self.asks_password {
                    return Some((command, answer(command, STATUS_PASSWORD, &[])));
                }
                ok(&[])
            } else {
                Self::nak(command)
            };
        }
        match command {
            cmd::DIAG_ENTER if p.len() == 8 && md == mode::DIAGNOSTIC => {
                self.diag = true;
                return ok(&[]);
            }
            cmd::DIAG_SIZE if self.diag && p.len() == 8 => {
                let size = match (self.diag_size, diagnostic_blob(u32::from(md))) {
                    (Some((r, n)), _) if r == md => Some(n),
                    (_, Some(blob)) => Some(blob.len() as u16),
                    _ => None,
                };
                return match size {
                    Some(n) => ok(&n.to_be_bytes()),
                    None => Self::nak(command),
                };
            }
            cmd::DIAG_READ if self.diag && p.len() == 8 => {
                let (a, l) = (word(&p[4..6]), word(&p[6..8]));
                let data = diagnostic_blob(u32::from(md))
                    .and_then(|b| b.get(a..a + l).map(<[u8]>::to_vec));
                return match data {
                    Some(data) if l > 0 => {
                        let mut body = p[4..8].to_vec();
                        body.extend_from_slice(&data);
                        ok(&body)
                    }
                    _ => Self::nak(command),
                };
            }
            // an opt-in radio serves a record read as one request of its own, without the programming mode (schema 0.3.20, P46)
            cmd::READ_ENTRY if self.open_records && !self.entered && p.len() == 7 => {
                return match self.entry(p[4], word(&p[5..7])) {
                    Some(record) => {
                        let mut body = p[4..7].to_vec();
                        body.push(record.len() as u8);
                        body.extend_from_slice(&record);
                        ok(&body)
                    }
                    None => Self::nak(command),
                };
            }
            // the file session of schema 0.3.23 (P42) needs no programming mode; it is read only
            cmd::FILE_OPEN if p.len() == 8 && md == mode::FILE_READ => {
                self.files = true;
                return ok(&[]);
            }
            cmd::FILE_COUNT if self.files && p.len() == 8 => return ok(&[FILES.len() as u8]),
            cmd::FILE_ENTRY if self.files && p.len() == 8 => {
                return match FILES.get(word(&p[4..6])) {
                    Some((name, size)) => {
                        let mut body = vec![p[5]];
                        body.extend_from_slice(&(*size as u16).to_be_bytes());
                        body.extend_from_slice(format!("{name:<12}").as_bytes());
                        ok(&body)
                    }
                    None => Self::nak(command),
                };
            }
            cmd::FILE_SELECT if self.files && p.len() > 8 => {
                let name = String::from_utf8_lossy(&p[8..]).to_string();
                return match FILES.iter().position(|f| f.0 == name) {
                    Some(i) => {
                        self.file_sel = Some(i);
                        let size = self.file_select.unwrap_or(FILES[i].1 as u16);
                        ok(&size.to_be_bytes())
                    }
                    None => Self::nak(command),
                };
            }
            cmd::FILE_READ if self.files && p.len() == 8 => {
                let (n, l) = (word(&p[4..6]), word(&p[6..8]));
                let content = self.file_sel.and_then(file_content).unwrap_or_default();
                let at = n * 32;
                let end = (at + l).min(content.len());
                return match content.get(at..end) {
                    Some(d) if l > 0 && !d.is_empty() => {
                        let d = if self.file_short {
                            &d[..d.len() - 1]
                        } else {
                            d
                        };
                        let mut body = p[4..6].to_vec();
                        body.extend_from_slice(d);
                        ok(&body)
                    }
                    _ => Self::nak(command),
                };
            }
            cmd::FILE_CLOSE if self.files && p.len() == 8 => {
                self.files = false;
                return ok(&[]);
            }
            cmd::LEAVE if self.diag && !self.entered && p.len() == 8 && md == mode::NORMAL => {
                self.diag = false;
                return ok(&[]);
            }
            _ => {}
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
            cmd::STAMP if p.len() == 8 && md == mode::NORMAL && word(&p[4..6]) != 0 => {
                self.stamp = Some(word(&p[4..6]) as u16);
                ok(&p[4..8])
            }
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
                self.unlocked = false;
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
            cmd::LIVE_GET | cmd::LIVE_SET
                if self.entered && p.len() >= 8 && p.len() == 8 + word(&p[6..8]) =>
            {
                let body = std::str::from_utf8(&p[8..]).ok().and_then(|text| {
                    if command == cmd::LIVE_GET {
                        self.live_read(text)
                    } else {
                        self.live_write(text)
                    }
                });
                match body {
                    Some(body) => ok(&body),
                    None => Self::nak(command),
                }
            }
            cmd::CLOCK if p.len() == 8 && word(&p[4..6]) < 1440 => {
                self.clock = Some(word(&p[4..6]) as u16);
                ok(&[])
            }
            _ => Self::nak(command),
        }
    }

    /// The record `entry` of the table `table` of the image, by the directory. The made-up device-info records
    /// ([`device_info_record`]) answer from their own table.
    fn entry(&self, table: u8, entry: usize) -> Option<Vec<u8>> {
        if let Some(record) = device_info_record(table, entry) {
            return Some(record);
        }
        let layout = read_layout(tp_spec(), &self.image).ok()?;
        let e = layout.entries.iter().find(|e| e.id == i64::from(table))?;
        if entry >= e.count || e.record_size > 255 {
            return None;
        }
        let at = e.offset + entry * e.record_size;
        self.image.get(at..at + e.record_size).map(<[u8]>::to_vec)
    }
}

/// The made-up values of the device-info records (schema 0.3.21, P47): `(table, entry, record bytes)`. The text of a
/// text field is zero padded; the serial and the owner are the private entries of the list.
pub const DEVICE_INFO_RECORDS: [(u8, usize, &[u8]); 3] = [
    (
        1,
        4,
        &[
            b'T', b'P', b'D', b'E', b'V', b'I', b'C', b'E', 0x01, 0x02, b'S', b'N', b'4', b'7',
            b'1', b'1',
        ],
    ),
    (
        2,
        5,
        &[
            b'T', 0, b'o', 0, b'y', 0, 0, 0, 0, 0, 0, 0, b'M', 0, b'x', 0, b' ', 0, b'O', 0, b'w',
            0, b'l', 0,
        ],
    ),
    (
        3,
        6,
        &[
            0x03, 0x02, 0x01, 0x00, 0xa1, 0xb2, 0xc3, 0xd4, 0, 0, 0, 0, 0, 0, 0, 0,
        ],
    ),
];

/// The made-up device-info record of the table `table` and the entry `entry`, when it is one.
pub fn device_info_record(table: u8, entry: usize) -> Option<Vec<u8>> {
    DEVICE_INFO_RECORDS
        .iter()
        .find(|(t, e, _)| *t == table && *e == entry)
        .map(|(_, _, r)| r.to_vec())
}
