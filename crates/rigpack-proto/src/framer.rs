//! Pluggable framers: bytes are pushed in, complete frames come out, an incomplete rest stays buffered.
//!
//! Five kinds share the [`Framer`] trait: [`TerminatorFramer`] (a frame ends with a byte sequence),
//! [`LengthFramer`] (a frame holds its own length), [`PaddedFramer`] (a length-prefixed answer that the radio pads
//! after the frame, schema 0.3.6), [`FixedFramer`] (every frame has the same size) and [`FixedPaddedFramer`] (a fixed
//! size with a valid length, padding and a trailing checksum, schema 0.3.18). The spec's `framing` entry chooses one ([`framer_for`]). The frames that come out do not depend on how the bytes were split into pushes.

use crate::action::Millis;
use crate::error::{ProtoError, Result};
use crate::fixed_padded::{Fault, FixedPadded};
use crate::plan::{ByteOrder, FramingDef, FramingKind};

/// The buffer and the stream position that every framer keeps.
#[derive(Debug, Clone)]
pub struct Stream {
    name: String,
    buf: Vec<u8>,
    /// Stream offset of `buf[0]`.
    offset: u64,
}

impl Stream {
    fn new(name: &str) -> Stream {
        Stream {
            name: name.to_string(),
            buf: Vec::new(),
            offset: 0,
        }
    }

    fn take(&mut self, n: usize) -> Vec<u8> {
        self.offset += n as u64;
        self.buf.drain(..n).collect()
    }

    fn error(&mut self, message: String) -> ProtoError {
        let e = ProtoError::Framing {
            step: self.name.clone(),
            offset: self.offset,
            message,
        };
        self.offset += self.buf.len() as u64;
        self.buf.clear();
        e
    }

    fn short(&mut self, message: String) -> ProtoError {
        let e = ProtoError::ShortFrame {
            step: self.name.clone(),
            offset: self.offset,
            message,
        };
        self.offset += self.buf.len() as u64;
        self.buf.clear();
        e
    }

    fn too_long(&mut self, max: usize) -> ProtoError {
        self.error(format!("frame longer than {max} bytes"))
    }
}

/// One framing of the byte stream.
pub trait Framer {
    /// The buffer and the position.
    fn stream(&mut self) -> &mut Stream;
    /// Cut the next complete frame off the buffer: `Ok(None)` when it is incomplete, an error when it is too long
    /// or malformed. After an error the buffer is empty.
    fn next_frame(&mut self) -> Result<Option<Vec<u8>>>;
    /// The buffered rest of an incomplete frame.
    fn pending(&self) -> &[u8];

    /// Push received bytes; return every frame they complete, in order.
    fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
        self.stream().buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        while let Some(f) = self.next_frame()? {
            out.push(f);
        }
        Ok(out)
    }

    /// How many bytes of an incomplete frame are buffered.
    fn pending_len(&self) -> usize {
        self.pending().len()
    }

    /// Push received bytes that arrived at `now` (milliseconds on the caller's clock). Framers without a time rule
    /// ignore `now`; a [`PaddedFramer`] first releases the frame of an idle gap that `now` closes.
    fn push_at(&mut self, bytes: &[u8], _now: Millis) -> Result<Vec<Vec<u8>>> {
        self.push(bytes)
    }

    /// Time has passed: the frames that the idle gap at `now` releases. None for a framer without a time rule.
    fn poll(&mut self, _now: Millis) -> Result<Vec<Vec<u8>>> {
        Ok(Vec::new())
    }

    /// The time at which buffered bytes need a look (a [`PaddedFramer`]: the last byte plus the idle gap).
    fn wake_at(&self) -> Option<Millis> {
        None
    }

    /// A complete frame is buffered and waits for its idle gap.
    fn waiting_for_gap(&self) -> bool {
        false
    }
}

/// A frame ends with a terminator of one or more bytes.
#[derive(Debug, Clone)]
pub struct TerminatorFramer {
    s: Stream,
    terminator: Vec<u8>,
    max: usize,
}

impl TerminatorFramer {
    /// A framer for `terminator` (not empty) and frames of at most `max` bytes, terminator included.
    pub fn new(name: &str, terminator: Vec<u8>, max: usize) -> TerminatorFramer {
        TerminatorFramer {
            s: Stream::new(name),
            terminator,
            max,
        }
    }
}

impl Framer for TerminatorFramer {
    fn stream(&mut self) -> &mut Stream {
        &mut self.s
    }

    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let t = &self.terminator;
        let found = self.s.buf.windows(t.len()).position(|w| w == t.as_slice());
        match found {
            Some(i) if i + t.len() <= self.max => Ok(Some(self.s.take(i + t.len()))),
            Some(_) => Err(self.s.too_long(self.max)),
            None if self.s.buf.len() >= self.max => Err(self.s.too_long(self.max)),
            None => Ok(None),
        }
    }

    fn pending(&self) -> &[u8] {
        &self.s.buf
    }
}

/// A frame holds its length: at `offset`, `width` bytes (1, 2 or 4) in the given byte order. The frame is that value
/// plus `adjust` bytes long, header and trailer included.
#[derive(Debug, Clone)]
pub struct LengthFramer {
    s: Stream,
    offset: usize,
    width: usize,
    order: ByteOrder,
    adjust: i64,
    max: usize,
}

impl LengthFramer {
    /// A framer for the length field at `offset`, of `width` bytes, with `adjust` and a maximum frame size.
    pub fn new(
        name: &str,
        offset: usize,
        width: usize,
        order: ByteOrder,
        adjust: i64,
        max: usize,
    ) -> LengthFramer {
        LengthFramer {
            s: Stream::new(name),
            offset,
            width,
            order,
            adjust,
            max,
        }
    }
}

impl Framer for LengthFramer {
    fn stream(&mut self) -> &mut Stream {
        &mut self.s
    }

    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        match self.cut() {
            Cut::Short => Ok(None),
            Cut::Frame(n) if self.s.buf.len() < n => Ok(None),
            Cut::Frame(n) => Ok(Some(self.s.take(n))),
            Cut::TooLong => Err(self.s.too_long(self.max)),
            Cut::Bad(value) => Err(self.s.error(format!(
                "length field {value} does not fit the frame header"
            ))),
        }
    }

    fn pending(&self) -> &[u8] {
        &self.s.buf
    }
}

/// What the length field says about the buffered bytes.
enum Cut {
    /// The field is not complete yet.
    Short,
    /// The frame is this long.
    Frame(usize),
    /// The frame would be longer than the maximum.
    TooLong,
    /// The field's value does not fit the frame header.
    Bad(u64),
}

impl LengthFramer {
    fn cut(&self) -> Cut {
        let end = self.offset + self.width;
        if self.s.buf.len() < end {
            return Cut::Short;
        }
        let raw = &self.s.buf[self.offset..end];
        let value = match self.order {
            ByteOrder::Be => raw.iter().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
            ByteOrder::Le => raw.iter().rev().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
        };
        let total = i64::try_from(value)
            .ok()
            .and_then(|v| v.checked_add(self.adjust));
        match total {
            Some(n) if n >= end as i64 && n as u64 <= self.max as u64 => Cut::Frame(n as usize),
            Some(n) if n > self.max as i64 => Cut::TooLong,
            _ => Cut::Bad(value),
        }
    }
}

/// A length-prefixed answer that the radio pads after the frame (schema 0.3.6, capability P27).
///
/// The frame is cut by its length field as in [`LengthFramer`]. The bytes after it are padding and are dropped. The
/// frame is released only once the line has been idle for `idle_ms` after the last received byte: a [`Framer::poll`]
/// or a [`Framer::push_at`] at or after that time closes the gap, and the frame is released before any new bytes are
/// taken. More than `max_padding` padding bytes is a framing error (a missing idle gap); an idle gap with an
/// incomplete frame buffered is a [`ProtoError::ShortFrame`]. The frames and the dropped bytes do not depend on how
/// bytes of the same time are split into pushes.
#[derive(Debug, Clone)]
pub struct PaddedFramer {
    inner: LengthFramer,
    idle_ms: Millis,
    max_padding: usize,
    last: Millis,
}

impl PaddedFramer {
    /// A padded framer over `inner`'s length field, with the idle gap and the most padding bytes.
    pub fn new(inner: LengthFramer, idle_ms: Millis, max_padding: usize) -> PaddedFramer {
        PaddedFramer {
            inner,
            idle_ms,
            max_padding,
            last: 0,
        }
    }

    fn gap_at(&self) -> Millis {
        self.last.saturating_add(self.idle_ms)
    }

    fn check(&mut self) -> Result<()> {
        match self.inner.cut() {
            Cut::Short => Ok(()),
            Cut::Frame(n) if self.inner.s.buf.len() <= n.saturating_add(self.max_padding) => Ok(()),
            Cut::Frame(_) => Err(self.inner.s.error(format!(
                "more than {} padding bytes after the frame: missing idle gap",
                self.max_padding
            ))),
            Cut::TooLong => Err(self.inner.s.too_long(self.inner.max)),
            Cut::Bad(value) => Err(self.inner.s.error(format!(
                "length field {value} does not fit the frame header"
            ))),
        }
    }

    /// The idle gap has come: release the frame, drop the padding, or refuse a short frame.
    fn release(&mut self) -> Result<Vec<Vec<u8>>> {
        let have = self.inner.s.buf.len();
        match self.inner.cut() {
            Cut::Frame(n) if have >= n => {
                let frame = self.inner.s.take(n);
                self.inner.s.offset += self.inner.s.buf.len() as u64;
                self.inner.s.buf.clear();
                Ok(vec![frame])
            }
            Cut::Frame(n) => Err(self
                .inner
                .s
                .short(format!("idle gap after {have} of {n} bytes"))),
            _ => Err(self.inner.s.short(format!(
                "idle gap after {have} bytes, before the length field is complete"
            ))),
        }
    }
}

impl Framer for PaddedFramer {
    fn stream(&mut self) -> &mut Stream {
        &mut self.inner.s
    }

    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        self.check()?;
        Ok(None)
    }

    fn pending(&self) -> &[u8] {
        &self.inner.s.buf
    }

    fn push(&mut self, bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
        let at = self.last;
        self.push_at(bytes, at)
    }

    fn push_at(&mut self, bytes: &[u8], now: Millis) -> Result<Vec<Vec<u8>>> {
        let out = self.poll(now)?;
        if !bytes.is_empty() {
            self.inner.s.buf.extend_from_slice(bytes);
            self.last = now;
            self.check()?;
        }
        Ok(out)
    }

    fn poll(&mut self, now: Millis) -> Result<Vec<Vec<u8>>> {
        if self.inner.s.buf.is_empty() || now < self.gap_at() {
            return Ok(Vec::new());
        }
        self.release()
    }

    fn wake_at(&self) -> Option<Millis> {
        (!self.inner.s.buf.is_empty()).then(|| self.gap_at())
    }

    fn waiting_for_gap(&self) -> bool {
        matches!(self.inner.cut(), Cut::Frame(n) if self.inner.s.buf.len() >= n)
    }
}

/// Every frame has the same size.
#[derive(Debug, Clone)]
pub struct FixedFramer {
    s: Stream,
    size: usize,
}

impl FixedFramer {
    /// A framer for frames of `size` bytes.
    pub fn new(name: &str, size: usize) -> FixedFramer {
        FixedFramer {
            s: Stream::new(name),
            size,
        }
    }
}

impl Framer for FixedFramer {
    fn stream(&mut self) -> &mut Stream {
        &mut self.s
    }

    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        if self.s.buf.len() >= self.size {
            Ok(Some(self.s.take(self.size)))
        } else {
            Ok(None)
        }
    }

    fn pending(&self) -> &[u8] {
        &self.s.buf
    }
}

/// Every frame has the same size, a valid-length field and padding up to a trailing sum8 (schema 0.3.18, P38).
///
/// A frame whose checksum verifies under neither coverage is a [`ProtoError::Checksum`]; a valid length that does not
/// fit is a [`ProtoError::Framing`]. Both carry the stream offset of the frame's first byte and leave the buffer
/// empty. The frames and errors do not depend on how the bytes were split into pushes.
#[derive(Debug, Clone)]
pub struct FixedPaddedFramer {
    s: Stream,
    frame: FixedPadded,
}

impl FixedPaddedFramer {
    /// A framer for the frames of `frame`.
    pub fn new(frame: FixedPadded) -> FixedPaddedFramer {
        FixedPaddedFramer {
            s: Stream::new(frame.key()),
            frame,
        }
    }
}

impl Framer for FixedPaddedFramer {
    fn stream(&mut self) -> &mut Stream {
        &mut self.s
    }

    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let size = self.frame.size();
        if self.s.buf.len() < size {
            return Ok(None);
        }
        match self.frame.check(&self.s.buf[..size]) {
            Ok(_) => Ok(Some(self.s.take(size))),
            Err(Fault::Length(m)) => Err(self.s.error(m)),
            Err(Fault::Checksum(m)) => {
                let e = ProtoError::Checksum {
                    step: self.s.name.clone(),
                    offset: self.s.offset,
                    message: m,
                };
                self.s.offset += self.s.buf.len() as u64;
                self.s.buf.clear();
                Err(e)
            }
        }
    }

    fn pending(&self) -> &[u8] {
        &self.s.buf
    }
}

/// The framer the spec's `framing` entry asks for.
pub fn framer_for(def: &FramingDef) -> Box<dyn Framer> {
    match &def.kind {
        FramingKind::Terminator {
            terminator,
            max_length,
        } => Box::new(TerminatorFramer::new(
            &def.key,
            terminator.clone(),
            *max_length,
        )),
        FramingKind::LengthPrefixed {
            length_offset,
            length_width,
            byte_order,
            adjust,
            max_length,
            padding,
        } => {
            let framer = LengthFramer::new(
                &def.key,
                *length_offset,
                *length_width,
                *byte_order,
                *adjust,
                *max_length,
            );
            match padding {
                Some(p) => Box::new(PaddedFramer::new(framer, p.idle_ms, p.max_padding)),
                None => Box::new(framer),
            }
        }
        FramingKind::FixedSize { size } => Box::new(FixedFramer::new(&def.key, *size)),
        FramingKind::FixedPadded(d) => {
            Box::new(FixedPaddedFramer::new(FixedPadded::new(&def.key, *d)))
        }
    }
}
