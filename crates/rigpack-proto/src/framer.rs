//! Pluggable framers: bytes are pushed in, complete frames come out, an incomplete rest stays buffered.
//!
//! Three kinds share the [`Framer`] trait: [`TerminatorFramer`] (a frame ends with a byte sequence),
//! [`LengthFramer`] (a frame holds its own length) and [`FixedFramer`] (every frame has the same size). The spec's
//! `framing` entry chooses one ([`framer_for`]). The frames that come out do not depend on how the bytes were split
//! into pushes.

use crate::error::{ProtoError, Result};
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
    /// Change the frame size of a fixed-size framer (a machine step may override it); other kinds ignore it.
    fn set_size(&mut self, _size: usize) {}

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
        let end = self.offset + self.width;
        if self.s.buf.len() < end {
            return Ok(None);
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
            Some(n) if n >= end as i64 && n as u64 <= self.max as u64 => {
                let n = n as usize;
                if self.s.buf.len() < n {
                    Ok(None)
                } else {
                    Ok(Some(self.s.take(n)))
                }
            }
            Some(n) if n > self.max as i64 => Err(self.s.too_long(self.max)),
            _ => Err(self.s.error(format!(
                "length field {value} does not fit the frame header"
            ))),
        }
    }

    fn pending(&self) -> &[u8] {
        &self.s.buf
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

    fn set_size(&mut self, size: usize) {
        self.size = size;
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
        } => Box::new(LengthFramer::new(
            &def.key,
            *length_offset,
            *length_width,
            *byte_order,
            *adjust,
            *max_length,
        )),
        FramingKind::FixedSize { size } => Box::new(FixedFramer::new(&def.key, *size)),
    }
}
