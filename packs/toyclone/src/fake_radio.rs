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
//! Injections: a different model code or firmware in the header, a byte changed before a given ident, a byte
//! corrupted after a write, a volatile byte altered after a write, a drop (at a block write, after the end frame or
//! after a rate-change acknowledgement) that ends after a given number of reopen attempts, or never, and a rate
//! change that is acknowledged without a switch.

use rigpack_proto::{Block, BlockHooks};

use crate::driver::regions_of_model;
use crate::proto::{checksum, protocol, TcHooks, IDENT_MODEL, RATE_ACK};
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
}

/// The line rates of a radio with the opt-in: its base rate and its rate now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Line {
    base: u32,
    current: u32,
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
    volatile: bool,
    line: Option<Line>,
    heard: Option<u32>,
    rate_changes: usize,
    no_switch: bool,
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
            volatile: false,
            line: None,
            heard: None,
            rate_changes: 0,
            no_switch: false,
        }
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

    /// The image the radio holds now.
    pub fn image(&self) -> &[u8] {
        &self.image
    }

    /// The header holds the model code `code` instead.
    pub fn with_model(mut self, code: &str) -> FakeRadio {
        put_header(&mut self.image, "tc.header.model_code", code);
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
        if !self.connected || self.line.is_some_and(|l| self.heard != Some(l.current)) {
            return None;
        }
        let hooks = TcHooks;
        let declared = protocol().rate_change.as_ref().map_or(0, |c| c.rate);
        if Some(frame.to_vec()) == hooks.rate_change_request(declared) {
            self.rate_changes += 1;
            if let Some(l) = self.line.as_mut().filter(|_| !self.no_switch) {
                l.current = declared;
            }
            self.go_away(DropAt::RateChange(self.rate_changes));
            return Some(RATE_ACK.to_vec());
        }
        if frame == hooks.ident_request() {
            self.idents += 1;
            if let Some((_, at, value)) = self.change.filter(|c| c.0 == self.idents) {
                self.image[at] = value;
            }
            return Some(format!("TCOK {IDENT_MODEL}\r\n").into_bytes());
        }
        if Some(frame.to_vec()) == hooks.end_frame() {
            self.after_write();
            return Some(b"TCDONE\r\n".to_vec());
        }
        let head = frame.get(..5)?;
        let block = Block {
            address: be16(&head[1..3]) as u32,
            length: be16(&head[3..5]),
        };
        let (a, n) = (block.address as usize, block.length);
        let data = self.image.get(a..a + n)?.to_vec();
        if frame == hooks.read_request(&block) {
            let mut f = vec![ANSWER];
            f.extend_from_slice(&head[1..5]);
            f.extend_from_slice(&data);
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

    fn after_write(&mut self) {
        if let Some(at) = self.corrupt {
            self.image[at] ^= 0xff;
        }
        if let Some(at) = self.volatile_offset().filter(|_| self.volatile) {
            self.image[at] = self.image[at].wrapping_add(1);
        }
        self.go_away(DropAt::AfterWrite);
    }
}
