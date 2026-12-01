//! A fake TC-1: a stateful, sans-IO radio that holds an image in memory, answers the made-up block-clone protocol
//! of the pack and applies writes (SPEC R10, R11). It opens no port and reads no clock; a test wraps it in a
//! transport of its own.
//!
//! Requests are recognised by building them again with the pack's hooks ([`TcHooks`]), so the fake accepts exactly
//! the frames the machines send. The answers follow the frame description of [`crate::proto`]: a block read is
//! answered `41 addr(2) len(2) data chk`, a block write `06 addr(2) 00 00 chk`, the ident `TCOK <model code>` and
//! the end frame `TCDONE`, the declared rate-change request `TCRATE OK`. Anything else is not answered.
//!
//! Line rate (opt-in, [`FakeRadio::with_line_rate`]): the radio answers only while the rate its bench reports
//! ([`FakeRadio::set_line_rate`], on each line setting) equals its own. On the declared rate-change request it
//! acknowledges at the old rate and then switches to the declared rate; a reopened line puts it back to its base rate.
//! Without the opt-in it ignores line rates.
//!
//! Live items: the radio holds a made-up value per item of the protocol (volume 5, squelch 2, backlight 1), as the
//! decimal text the item hooks encode. A get is answered with the item's answer prefix and the value, a set with its
//! set answer (the command itself for `echo`) after it applied the value. Live frames end with CR.
//!
//! Timing (opt-in, schema 0.3.9): the first answer can come late ([`FakeRadio::with_first_answer_delay`], read back with
//! [`FakeRadio::answer_delay`] after the answer), the answer to the n-th block read request can be lost once
//! ([`FakeRadio::lose_block_answer`]) and the ident answer can follow itself ([`FakeRadio::repeat_ident`], the copies
//! come from [`FakeRadio::take_copies`]). Without them the radio answers at once, completely and once.
//!
//! Radio-started read (opt-in, schema 0.3.10): a radio that [`FakeRadio::starts_send`] sends the first block of its
//! plan when the line opens ([`FakeRadio::open_bytes`]) and the next block as the answer to the acknowledgement of the
//! previous one; without that acknowledgement it sends nothing more. A radio that [`FakeRadio::never_starts`] sends
//! nothing unprompted. The default radio sends nothing unprompted either.
//!
//! Injections: a set that is acknowledged but not applied ([`FakeRadio::ack_set_without_apply`]), a refusal (`ERR`) of
//! the get or the set of an item ([`FakeRadio::nak_get`], [`FakeRadio::nak_set`]), a drop at the n-th live set frame
//! ([`DropAt::LiveSet`]), a different model code or firmware in the header, a byte changed before a given ident, a byte
//! corrupted after a write, a volatile byte altered after a write, a drop (at a block write, after the end frame or
//! after a rate-change acknowledgement) that ends after a given number of reopen attempts, or never, and a rate
//! change that is acknowledged without a switch.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rigpack_proto::{Block, BlockHooks, Millis, RadioStartedHooks};

use crate::diag::{DIAG_MODEL, DIAG_REQUEST};
use crate::driver::regions_of_model;
use crate::proto::{
    checksum, protocol, TcHooks, END_G2, IDENT_G2, IDENT_MODEL, PREPARE_ANSWER, PREPARE_REQUEST,
    RATE_ACK, VARIANT_QUERY,
};
use crate::toyclone_spec;

/// When the radio goes away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropAt {
    /// On receiving the n-th block-write frame (1 for the first), which it neither applies nor answers.
    WriteFrame(usize),
    /// Right after it answered the end frame of a write.
    AfterWrite,
    /// Right after it acknowledged the n-th rate-change request (1 for the first).
    RateChange(usize),
    /// On receiving the n-th live set frame (1 for the first), which it neither applies nor answers.
    LiveSet(usize),
}

/// The line rates of a radio with the opt-in: its base rate and its rate now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line {
    base: u32,
    current: u32,
}

/// Whether the radio starts a clone send by itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Start {
    /// Sends nothing unprompted (the default).
    Off,
    /// Sends the first block at open and each next block after an acknowledgement.
    Sends,
    /// A radio-started session whose operator never starts the send.
    Never,
}

/// How the radio answers the prepare request of a prepared read (schema 0.3.20, P41).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prepare {
    /// The answer comes after this many milliseconds (0: at once).
    After(Millis),
    /// The radio never answers.
    Silent,
}

/// The fake radio.
#[derive(Debug, Clone)]
pub struct FakeRadio {
    image: Vec<u8>,
    connected: bool,
    drop: Option<(DropAt, Option<u32>)>,
    attempts: u32,
    writes: usize,
    idents: usize,
    change: Option<(usize, usize, u8)>,
    corrupt: Option<usize>,
    /// After a write, the radio holds exactly these bytes (a radio that did not take the merged image).
    hold_after_write: Option<Vec<u8>>,
    volatile: bool,
    line: Option<Line>,
    heard: Option<u32>,
    rate_changes: usize,
    no_switch: bool,
    live: BTreeMap<String, String>,
    live_sets: usize,
    unapplied: BTreeSet<String>,
    nak_gets: BTreeSet<String>,
    nak_sets: BTreeSet<String>,
    silent_gets: BTreeSet<String>,
    late: BTreeMap<String, Vec<u8>>,
    interrupt_at: Option<usize>,
    interrupt: Arc<AtomicBool>,
    stray: Vec<u8>,
    stray_due: bool,
    first_delay: Millis,
    delay: Millis,
    prepare: Prepare,
    prepare_size: Option<u16>,
    answered: bool,
    lose_read: Option<usize>,
    reads: usize,
    ident_copies: usize,
    copies_due: usize,
    start: Start,
    sent: usize,
    first_due: bool,
    gen2: bool,
    variant: Option<Vec<u8>>,
    /// Edits the radio applies to its image when it commits a write: (offset, bits to flip).
    commit_flips: Vec<(usize, u8)>,
    /// A range of the image the radio rewrites when it commits a write: every byte of it grows by one.
    commit_rewrites: Vec<(usize, usize)>,
    /// The privileged (diagnostics) mode of the line: set by the diagnostics request, cleared when the line opens.
    privileged: bool,
    diagnostics: usize,
    /// The bits the radio flips at `offset` when it answers its second diagnostics request of a line.
    drift: Option<(usize, u8)>,
    /// The radio answers the diagnostics request although its model is not the diagnostic one (P45: a backup read
    /// that opens under the image's model before the radio's model is known).
    diagnostics_any: bool,
    restart: Option<Option<usize>>,
    armed: Option<usize>,
    silent: Option<Option<usize>>,
}

const ANSWER: u8 = 0x41;
const ACK: u8 = 0x06;

fn sealed(mut f: Vec<u8>) -> Vec<u8> {
    f.push(checksum(&f));
    f
}

fn be16(b: &[u8]) -> usize {
    usize::from(b[0]) << 8 | usize::from(b[1])
}

/// Write `text` padded with spaces into the header field `key` of `image`.
fn put_header(image: &mut [u8], key: &str, text: &str) {
    if let Some(f) = toyclone_spec().field(key) {
        let mut v = text.as_bytes().to_vec();
        v.resize(f.size, b' ');
        image[f.offset..f.offset + f.size].copy_from_slice(&v);
    }
}

impl FakeRadio {
    /// A connected radio that holds `image`.
    pub fn new(image: Vec<u8>) -> FakeRadio {
        FakeRadio {
            image,
            connected: true,
            drop: None,
            attempts: 0,
            writes: 0,
            idents: 0,
            change: None,
            corrupt: None,
            hold_after_write: None,
            volatile: false,
            line: None,
            heard: None,
            rate_changes: 0,
            no_switch: false,
            live: [("volume", "5"), ("squelch", "2"), ("backlight", "1")]
                .into_iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            live_sets: 0,
            unapplied: BTreeSet::new(),
            nak_gets: BTreeSet::new(),
            nak_sets: BTreeSet::new(),
            silent_gets: BTreeSet::new(),
            late: BTreeMap::new(),
            interrupt_at: None,
            interrupt: Arc::new(AtomicBool::new(false)),
            stray: Vec::new(),
            stray_due: false,
            first_delay: 0,
            prepare: Prepare::After(0),
            prepare_size: None,
            delay: 0,
            answered: false,
            lose_read: None,
            reads: 0,
            ident_copies: 0,
            copies_due: 0,
            start: Start::Off,
            sent: 0,
            first_due: false,
            gen2: false,
            variant: None,
            commit_flips: Vec::new(),
            commit_rewrites: Vec::new(),
            privileged: false,
            diagnostics: 0,
            drift: None,
            diagnostics_any: false,
            restart: None,
            armed: None,
            silent: None,
        }
    }

    /// Restart mode (P31): after a write, once the read-back has read the whole image, the radio restarts. It stays
    /// silent to `silent_probes` ident requests (the restart probes of a restore run), then answers the next one with
    /// the identity of its image (`TCOK2 <model> <firmware>`, the made-up identify answer that names the model) and
    /// takes live sets.
    pub fn restarts_after(mut self, silent_probes: usize) -> FakeRadio {
        self.restart = Some(Some(silent_probes));
        self
    }

    /// Restart mode (P31) of a radio that never comes back: after the read-back every ident request stays unanswered.
    pub fn never_restarts(mut self) -> FakeRadio {
        self.restart = Some(None);
        self
    }

    /// When the radio commits a write, it flips the bits `bits` of the byte at `offset` (P32: a masked bit or one outside
    /// a declared mask, depending on the arguments).
    pub fn flip_at_commit(mut self, offset: usize, bits: u8) -> FakeRadio {
        self.commit_flips.push((offset, bits));
        self
    }

    /// When the radio commits a write, it rewrites the `size` bytes at `offset` (each grows by one).
    pub fn rewrite_at_commit(mut self, offset: usize, size: usize) -> FakeRadio {
        self.commit_rewrites.push((offset, size));
        self
    }

    /// The radio flips the bits `bits` of the byte at `offset` when it answers the second diagnostics request of a line
    /// (a drift across the declared command). The count restarts when the line opens again ([`FakeRadio::reopen`]).
    pub fn drift_on_diagnostics(mut self, offset: usize, bits: u8) -> FakeRadio {
        self.drift = Some((offset, bits));
        self
    }

    /// The radio answers the diagnostics request whatever its model is, and returns its stored bytes on a privileged
    /// line: the backup read of a write whose image model has a secret view opens with that request (P45).
    pub fn answering_diagnostics(mut self) -> FakeRadio {
        self.diagnostics_any = true;
        self
    }

    /// The radio speaks generation 2 (schema 0.3.11): it answers the ident `TC?` and its own ident `TC2?` with
    /// `TCOK2 <model> <firmware>` of the header of its image, and acknowledges the end frame `TC2END`. Its firmware
    /// is that of the header ([`FakeRadio::with_firmware`]): below the minimum it is a radio the driver refuses.
    pub fn as_generation_2(mut self) -> FakeRadio {
        self.gen2 = true;
        self
    }

    /// The radio answers the variant query `TCVAR?` with `reply` (the normal answer or a declared error reply).
    /// Without it the query is not answered.
    pub fn with_variant_reply(mut self, reply: &[u8]) -> FakeRadio {
        self.variant = Some(reply.to_vec());
        self
    }

    /// The radio starts a clone send by itself: its first block comes when the line opens, each next block after the
    /// acknowledgement of the previous one (the radio-started read).
    pub fn starts_send(mut self) -> FakeRadio {
        self.start = Start::Sends;
        self.first_due = true;
        self
    }

    /// The radio never starts a send (its operator does not press the key): it sends nothing unprompted.
    pub fn never_starts(mut self) -> FakeRadio {
        self.start = Start::Never;
        self
    }

    /// The number of blocks the radio has sent by itself since the line opened.
    pub fn blocks_sent(&self) -> usize {
        self.sent
    }

    /// The data frame of the `i`-th block of the read plan, as a block read answers it.
    fn data_frame(&self, i: usize) -> Option<Vec<u8>> {
        let b = protocol().block_plan().ok()?.read.get(i).copied()?;
        let (a, n) = (b.address as usize, b.length);
        let data = self.image.get(a..a + n)?;
        let mut f = vec![ANSWER, (a >> 8) as u8, a as u8, (n >> 8) as u8, n as u8];
        f.extend_from_slice(data);
        Some(sealed(f))
    }

    /// The first answer of the radio comes `ms` milliseconds after the request on the bench's fake clock.
    pub fn with_first_answer_delay(mut self, ms: Millis) -> FakeRadio {
        self.first_delay = ms;
        self
    }

    /// The radio answers the prepare request `ms` milliseconds late (read back with [`FakeRadio::answer_delay`]).
    pub fn with_prepare_delay(mut self, ms: Millis) -> FakeRadio {
        self.prepare = Prepare::After(ms);
        self
    }

    /// The radio never answers the prepare request.
    pub fn without_prepare_answer(mut self) -> FakeRadio {
        self.prepare = Prepare::Silent;
        self
    }

    /// The radio reports `size` in its prepare answer instead of the size of its image.
    pub fn with_prepare_size(mut self, size: u16) -> FakeRadio {
        self.prepare_size = Some(size);
        self
    }

    /// How late the answer that [`FakeRadio::answer`] gave last comes: the delay for the first answer, 0 after it.
    pub fn answer_delay(&self) -> Millis {
        self.delay
    }

    /// The radio does not answer the `n`-th block read request (1 for the first), once. A repeat of the request is
    /// the next request and is answered.
    pub fn lose_block_answer(mut self, n: usize) -> FakeRadio {
        self.lose_read = Some(n);
        self
    }

    /// The radio sends its ident answer `extra` more times after the first answer, each time the bench takes them
    /// with [`FakeRadio::take_copies`].
    pub fn repeat_ident(mut self, extra: usize) -> FakeRadio {
        self.ident_copies = extra;
        self
    }

    /// The extra copies of the ident answer that follow the answer just given: empty when there are none or they were
    /// taken already.
    pub fn take_copies(&mut self) -> Vec<Vec<u8>> {
        let n = std::mem::take(&mut self.copies_due);
        (0..n)
            .map(|_| format!("TCOK {IDENT_MODEL}\r\n").into_bytes())
            .collect()
    }

    /// The radio sends these made-up stray bytes when the line opens, before any answer (a cable that is noisy at
    /// open). Without this option the radio sends nothing until it is asked.
    pub fn with_stray_bytes(mut self, bytes: &[u8]) -> FakeRadio {
        self.stray = bytes.to_vec();
        self.stray_due = !bytes.is_empty();
        self
    }

    /// The bytes the radio sends when the line has just opened: the stray bytes, once per open; empty when the radio
    /// has none or they were taken already.
    pub fn open_bytes(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if self.connected && std::mem::take(&mut self.stray_due) {
            out.extend_from_slice(&self.stray);
        }
        if self.connected && self.start == Start::Sends && std::mem::take(&mut self.first_due) {
            if let Some(f) = self.data_frame(0) {
                out.extend(f);
                self.sent = 1;
            }
        }
        out
    }

    /// The radio listens at the line rate `rate` only (and at the declared rate after a rate change).
    pub fn with_line_rate(mut self, rate: u32) -> FakeRadio {
        self.line = Some(Line {
            base: rate,
            current: rate,
        });
        self
    }

    /// The radio acknowledges a rate-change request but keeps its rate.
    pub fn ack_without_switch(mut self) -> FakeRadio {
        self.no_switch = true;
        self
    }

    /// The bench set its line to `rate`.
    pub fn set_line_rate(&mut self, rate: u32) {
        self.heard = Some(rate);
    }

    /// The rate the radio listens at now (`None` without the opt-in).
    pub fn line_rate(&self) -> Option<u32> {
        self.line.map(|l| l.current)
    }

    /// The radio holds the live item `key` with the encoded (decimal) value `value`.
    pub fn with_live_value(mut self, key: &str, value: &str) -> FakeRadio {
        self.live.insert(key.to_string(), value.to_string());
        self
    }

    /// The encoded value the radio holds for the live item `key`.
    pub fn live_value(&self, key: &str) -> Option<&str> {
        self.live.get(key).map(String::as_str)
    }

    /// The radio acknowledges a set of the live item `key` but keeps the old value.
    pub fn ack_set_without_apply(mut self, key: &str) -> FakeRadio {
        self.unapplied.insert(key.to_string());
        self
    }

    /// The radio answers the get of the live item `key` with the refusal of the protocol.
    pub fn nak_get(mut self, key: &str) -> FakeRadio {
        self.nak_gets.insert(key.to_string());
        self
    }

    /// The radio answers the set of the live item `key` with the refusal of the protocol.
    pub fn nak_set(mut self, key: &str) -> FakeRadio {
        self.nak_sets.insert(key.to_string());
        self
    }

    /// The radio does not answer the get of the live item `key` (the answer times out).
    pub fn silent_get(mut self, key: &str) -> FakeRadio {
        self.silent_gets.insert(key.to_string());
        self
    }

    /// The radio sends `bytes` (a late answer of an earlier item, say) right before its answer to the get or the set
    /// of the live item `key`.
    pub fn late_answer_before(mut self, key: &str, bytes: &[u8]) -> FakeRadio {
        self.late.insert(key.to_string(), bytes.to_vec());
        self
    }

    /// The radio raises its interrupt flag ([`FakeRadio::interrupt_flag`]) when it receives the n-th live set frame
    /// (1 for the first), after it has answered it: the caller's interrupt in the middle of a live set.
    pub fn interrupt_at_live_set(mut self, n: usize) -> FakeRadio {
        self.interrupt_at = Some(n);
        self
    }

    /// The flag [`FakeRadio::interrupt_at_live_set`] raises; the caller's interrupt handle shares it.
    pub fn interrupt_flag(&self) -> Arc<AtomicBool> {
        self.interrupt.clone()
    }

    /// The image the radio holds now.
    pub fn image(&self) -> &[u8] {
        &self.image
    }

    /// The header holds the model code `code` instead.
    pub fn with_model(mut self, code: &str) -> FakeRadio {
        put_header(&mut self.image, "tc.header.model_code", code);
        self
    }

    /// The radio holds `bytes` at `offset` instead (a radio whose stored bytes differ from an image's, for example in the
    /// range of a secret view, P48). A range outside the image leaves the image as it is.
    pub fn with_bytes(mut self, offset: usize, bytes: &[u8]) -> FakeRadio {
        if let Some(target) = self.image.get_mut(offset..offset + bytes.len()) {
            target.copy_from_slice(bytes);
        }
        self
    }

    /// The header holds the firmware `firmware` instead.
    pub fn with_firmware(mut self, firmware: &str) -> FakeRadio {
        put_header(&mut self.image, "tc.header.firmware", firmware);
        self
    }

    /// Before it answers its `ident`-th ident request (1 for the first), the radio sets the byte at `offset` to
    /// `value` (a change between two reads).
    pub fn change_before_ident(mut self, ident: usize, offset: usize, value: u8) -> FakeRadio {
        self.change = Some((ident, offset, value));
        self
    }

    /// After a write, the byte at `offset` is inverted.
    pub fn corrupt_after_write(mut self, offset: usize) -> FakeRadio {
        self.corrupt = Some(offset);
        self
    }

    /// After a write, the radio holds exactly `image`: the read-back then differs from the merged image (P44).
    pub fn hold_after_write(mut self, image: Vec<u8>) -> FakeRadio {
        self.hold_after_write = Some(image);
        self
    }

    /// After a write, the first byte of the first volatile range of the image's layout changes.
    pub fn alter_volatile_after_write(mut self) -> FakeRadio {
        self.volatile = true;
        self
    }

    /// The radio goes away `at`, and comes back at the `returns_after`-th reopen attempt (`None`: never).
    pub fn drop_at(mut self, at: DropAt, returns_after: Option<u32>) -> FakeRadio {
        self.drop = Some((at, returns_after));
        self
    }

    /// The offset of the first volatile byte of the held image's layout, if it has one.
    pub fn volatile_offset(&self) -> Option<usize> {
        let model = toyclone_spec()
            .field("tc.header.model_code")
            .and_then(|f| self.image.get(f.offset..f.offset + f.size))
            .and_then(|b| std::str::from_utf8(b).ok())
            .unwrap_or_default();
        rigpack_codec::volatile_spans(regions_of_model(model))
            .first()
            .map(|s| s.offset)
    }

    /// True while the radio is there.
    pub fn connected(&self) -> bool {
        self.connected
    }

    /// The reopen attempts counted since the radio went away.
    pub fn attempts(&self) -> u32 {
        self.attempts
    }

    /// An attempt to open the line to the radio: true when the radio is there (again).
    pub fn reopen(&mut self) -> bool {
        self.heard = None;
        self.stray_due = !self.stray.is_empty();
        self.first_due = self.start == Start::Sends;
        self.sent = 0;
        self.privileged = false;
        self.diagnostics = 0;
        if let Some(l) = &mut self.line {
            l.current = l.base;
        }
        if !self.connected {
            self.attempts += 1;
            let back = self.drop.and_then(|(_, n)| n);
            self.connected = back.is_some_and(|n| self.attempts >= n);
        }
        self.connected
    }

    fn go_away(&mut self, at: DropAt) {
        if self.drop.is_some_and(|(d, _)| d == at) {
            self.connected = false;
            self.attempts = 0;
        }
    }

    /// The answer to one complete request frame, or `None` (no answer: a frame the radio does not know, or the
    /// radio is gone).
    pub fn answer(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        let answer = self.answer_now(frame);
        self.delay = if let (true, Prepare::After(ms)) = (frame == PREPARE_REQUEST, self.prepare) {
            ms
        } else if answer.is_some() && !self.answered {
            self.first_delay
        } else {
            0
        };
        self.answered |= answer.is_some();
        answer
    }

    fn answer_now(&mut self, frame: &[u8]) -> Option<Vec<u8>> {
        if !self.connected || self.line.is_some_and(|l| self.heard != Some(l.current)) {
            return None;
        }
        let hooks = TcHooks;
        if frame == PREPARE_REQUEST {
            if self.prepare == Prepare::Silent {
                return None;
            }
            let size = self.prepare_size.unwrap_or(self.image.len() as u16);
            let mut a = PREPARE_ANSWER.to_vec();
            a.extend_from_slice(&size.to_be_bytes());
            a.extend_from_slice(b"\r\n");
            return Some(a);
        }
        if self.start == Start::Sends && self.sent > 0 {
            let previous = protocol()
                .block_plan()
                .ok()?
                .read
                .get(self.sent - 1)
                .copied()?;
            if frame == hooks.acknowledgement(&previous) {
                let next = self.data_frame(self.sent)?;
                self.sent += 1;
                return Some(next);
            }
        }
        let declared = protocol().rate_change.as_ref().map_or(0, |c| c.rate);
        if Some(frame.to_vec()) == hooks.rate_change_request(declared) {
            self.rate_changes += 1;
            if let Some(l) = self.line.as_mut().filter(|_| !self.no_switch) {
                l.current = declared;
            }
            self.go_away(DropAt::RateChange(self.rate_changes));
            return Some(RATE_ACK.to_vec());
        }
        if frame == hooks.ident_request() || (self.gen2 && frame == IDENT_G2) {
            if let Some(left) = self.silent {
                match left {
                    None => return None,
                    Some(0) => {
                        self.silent = None;
                        let id = crate::driver::identity(&self.image)?;
                        return Some(
                            format!("TCOK2 {} {}\r\n", id.model, id.firmware).into_bytes(),
                        );
                    }
                    Some(n) => {
                        self.silent = Some(Some(n - 1));
                        return None;
                    }
                }
            }
            self.idents += 1;
            self.copies_due = self.ident_copies;
            if let Some((_, at, value)) = self.change.filter(|c| c.0 == self.idents) {
                self.image[at] = value;
            }
            if self.gen2 {
                let id = crate::driver::identity(&self.image)?;
                return Some(format!("TCOK2 {} {}\r\n", id.model, id.firmware).into_bytes());
            }
            return Some(format!("TCOK {IDENT_MODEL}\r\n").into_bytes());
        }
        if frame == DIAG_REQUEST && (self.is_diagnostic_model() || self.diagnostics_any) {
            self.privileged = true;
            self.diagnostics += 1;
            if let Some((at, bits)) = self.drift.filter(|_| self.diagnostics == 2) {
                self.image[at] ^= bits;
            }
            return Some(format!("TCOK {DIAG_MODEL}\r\n").into_bytes());
        }
        if frame == VARIANT_QUERY {
            return self.variant.clone();
        }
        if Some(frame.to_vec()) == hooks.end_frame() || (self.gen2 && frame == END_G2) {
            self.after_write();
            return Some(b"TCDONE\r\n".to_vec());
        }
        if let Some(answer) = self.live_answer(frame) {
            return answer;
        }
        let head = frame.get(..5)?;
        let block = Block {
            address: be16(&head[1..3]) as u32,
            length: be16(&head[3..5]),
        };
        let (a, n) = (block.address as usize, block.length);
        let data = self.image.get(a..a + n)?.to_vec();
        if frame == hooks.read_request(&block) {
            self.reads += 1;
            if let Some(n) = self.armed {
                let all = protocol().block_plan().ok()?.read.len();
                if n + 1 >= all {
                    self.armed = None;
                    self.silent = self.restart;
                } else {
                    self.armed = Some(n + 1);
                }
            }
            if self.lose_read == Some(self.reads) {
                return None;
            }
            let mut f = vec![ANSWER];
            f.extend_from_slice(&head[1..5]);
            f.extend_from_slice(&self.masked(a, data));
            return Some(sealed(f));
        }
        let payload = frame.get(5..5 + n)?;
        if frame != hooks.write_frame(&block, payload) {
            return None;
        }
        self.writes += 1;
        self.go_away(DropAt::WriteFrame(self.writes));
        if !self.connected {
            return None;
        }
        self.image[a..a + n].copy_from_slice(payload);
        Some(sealed(vec![ACK, head[1], head[2], 0, 0]))
    }

    /// The answer to a live frame: `None` when the frame is not a live frame, `Some(None)` when the radio does not
    /// answer it, `Some(Some(answer))` otherwise. A frame counts only when it equals the one the pack's items build.
    fn live_answer(&mut self, frame: &[u8]) -> Option<Option<Vec<u8>>> {
        let (key, answer) = self.live_answer_of(frame)?;
        let Some(mut bytes) = answer else {
            return Some(None);
        };
        if let Some(late) = self.late.get(&key) {
            let mut all = late.clone();
            all.extend_from_slice(&bytes);
            bytes = all;
        }
        Some(Some(bytes))
    }

    /// The item a live frame is for, and the answer to it (see [`FakeRadio::live_answer`]).
    fn live_answer_of(&mut self, frame: &[u8]) -> Option<(String, Option<Vec<u8>>)> {
        const CR: &[u8] = b"\r";
        let text = std::str::from_utf8(frame.strip_suffix(CR)?).ok()?;
        let nak = b"ERR\r".to_vec();
        let keys: Vec<String> = self.live.keys().cloned().collect();
        for item in keys.iter().filter_map(|k| protocol().item(k)) {
            let key = item.key.clone();
            if text == item.get {
                if self.silent_gets.contains(&key) {
                    return Some((key, None));
                }
                if self.nak_gets.contains(&key) {
                    return Some((key, Some(nak)));
                }
                let value = self.live.get(&key)?;
                let answer = format!("{}{value}\r", item.answer_prefix).into_bytes();
                return Some((key, Some(answer)));
            }
            let Some((head, tail)) = item.set.split_once("{value}") else {
                continue;
            };
            let Some(value) = text
                .strip_prefix(head)
                .and_then(|t| t.strip_suffix(tail))
                .filter(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit()))
            else {
                continue;
            };
            self.live_sets += 1;
            if self.interrupt_at == Some(self.live_sets) {
                self.interrupt.store(true, Ordering::SeqCst);
            }
            self.go_away(DropAt::LiveSet(self.live_sets));
            if !self.connected {
                return Some((key, None));
            }
            if self.nak_sets.contains(&key) {
                return Some((key, Some(nak)));
            }
            if !self.unapplied.contains(&key) {
                self.live.insert(key.clone(), value.to_string());
            }
            let set_answer = if item.set_answer == "echo" {
                text.to_string()
            } else {
                item.set_answer.clone()
            };
            return Some((key, Some(format!("{set_answer}\r").into_bytes())));
        }
        None
    }

    /// Whether the held image is that of the made-up diagnostic model.
    fn is_diagnostic_model(&self) -> bool {
        toyclone_spec()
            .field("tc.header.model_code")
            .and_then(|f| self.image.get(f.offset..f.offset + f.size))
            .is_some_and(|b| b == DIAG_MODEL.as_bytes())
    }

    /// The bytes of a block read at `address`: a diagnostic model returns the fill in the ranges of its secret view
    /// unless the line is privileged.
    fn masked(&self, address: usize, mut data: Vec<u8>) -> Vec<u8> {
        if self.privileged || !self.is_diagnostic_model() {
            return data;
        }
        let view = protocol().readback().for_model(DIAG_MODEL);
        if let Some(v) = view.secret_view() {
            for s in &v.ranges {
                for at in s.offset..s.offset + s.size {
                    if (address..address + data.len()).contains(&at) {
                        data[at - address] = v.fill;
                    }
                }
            }
        }
        data
    }

    fn after_write(&mut self) {
        for &(at, bits) in &self.commit_flips {
            self.image[at] ^= bits;
        }
        for &(at, size) in &self.commit_rewrites {
            for b in &mut self.image[at..at + size] {
                *b = b.wrapping_add(1);
            }
        }
        if let Some(at) = self.corrupt {
            self.image[at] ^= 0xff;
        }
        if let Some(held) = &self.hold_after_write {
            self.image.clone_from(held);
        }
        if let Some(at) = self.volatile_offset().filter(|_| self.volatile) {
            self.image[at] = self.image[at].wrapping_add(1);
        }
        self.go_away(DropAt::AfterWrite);
        self.armed = self.restart.map(|_| 0);
    }
}
