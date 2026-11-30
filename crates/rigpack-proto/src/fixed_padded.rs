//! The fixed padded framing (schema 0.3.18, capability P38): a frame of exactly `size` bytes with a valid-length
//! field, padding of `pad_byte` up to the last byte, and a trailing sum8 checksum.
//!
//! The valid length is the length field's value plus `adjust`: the bytes ahead of the padding, header included. The
//! checksum covers the bytes from `start` up to the checksum (coverage `padded`) or up to the valid length (coverage
//! `unpadded`). [`FixedPadded::build`] writes the declared coverage; [`FixedPadded::parse`] accepts either one and
//! reports which one verified. The padding content is not checked beyond the checksum. Sans-IO.

use serde::Deserialize;
use serde_json::Value;

use crate::error::{ProtoError, Result};
use crate::plan::{ByteOrder, FramingDef, FramingKind};

/// Which bytes the trailing sum8 covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Coverage {
    /// From `start` up to the checksum byte: the padding is covered.
    Padded,
    /// From `start` up to the valid length: the padding is not covered.
    Unpadded,
}

/// The `checksum` object of a fixed padded framing (only `sum8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct PaddedChecksum {
    /// Offset of the first covered byte. The loader refuses a negative value and one after the length field.
    pub start: i64,
    /// What the checksum covers.
    pub coverage: Coverage,
}

/// The members of a `fixed_padded` framing entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct FixedPaddedDef {
    /// The frame size.
    pub size: usize,
    /// Offset of the length field.
    pub length_offset: usize,
    /// Width of the length field: 1, 2 or 4.
    pub length_width: usize,
    /// Byte order of the length field.
    pub byte_order: ByteOrder,
    /// Added to the field's value to get the valid length.
    pub adjust: i64,
    /// The padding byte.
    #[serde(deserialize_with = "hex_byte")]
    pub pad_byte: u8,
    /// The checksum.
    pub checksum: PaddedChecksum,
}

fn hex_byte<'de, D: serde::Deserializer<'de>>(d: D) -> std::result::Result<u8, D::Error> {
    let s = String::deserialize(d)?;
    u8::from_str_radix(&s, 16).map_err(serde::de::Error::custom)
}

/// A frame that was cut and verified: its valid bytes and the coverage that verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaddedFrame {
    /// The first valid-length bytes of the frame.
    pub valid: Vec<u8>,
    /// The coverage under which the checksum verified; the declared one when both verify.
    pub variant: Coverage,
}

/// Why a frame was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fault {
    /// The size or the valid length does not fit.
    Length(String),
    /// The checksum verifies under neither coverage.
    Checksum(String),
}

/// A fixed padded framing, ready to build and parse frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedPadded {
    key: String,
    d: FixedPaddedDef,
}

fn sum8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

impl FixedPadded {
    /// The framing `key` with the members `d`.
    pub fn new(key: &str, d: FixedPaddedDef) -> FixedPadded {
        FixedPadded {
            key: key.to_string(),
            d,
        }
    }

    /// The framing of a spec entry; an error naming the key when the entry is of another kind.
    pub fn from_def(def: &FramingDef) -> Result<FixedPadded> {
        match &def.kind {
            FramingKind::FixedPadded(d) => Ok(FixedPadded::new(&def.key, *d)),
            _ => Err(ProtoError::Spec {
                step: def.key.clone(),
                message: "is not a fixed_padded framing".to_string(),
            }),
        }
    }

    /// The framing key.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// The frame size.
    pub fn size(&self) -> usize {
        self.d.size
    }

    /// The declared coverage.
    pub fn coverage(&self) -> Coverage {
        self.d.checksum.coverage
    }

    fn start(&self) -> usize {
        usize::try_from(self.d.checksum.start).unwrap_or(0)
    }

    fn field_end(&self) -> usize {
        self.d.length_offset + self.d.length_width
    }

    fn err(&self, offset: u64, message: String) -> ProtoError {
        ProtoError::Framing {
            step: self.key.clone(),
            offset,
            message,
        }
    }

    /// The checksum under `coverage` for a frame with `valid` valid bytes.
    fn checksum(&self, frame: &[u8], valid: usize, coverage: Coverage) -> u8 {
        let end = match coverage {
            Coverage::Padded => self.d.size - 1,
            Coverage::Unpadded => valid,
        };
        sum8(&frame[self.start()..end])
    }

    /// Build a frame from the valid bytes (the header with a length field to fill, and the data): write the valid
    /// length, pad with the pad byte up to the checksum and write the sum8 of the declared coverage.
    pub fn build(&self, valid: &[u8]) -> Result<Vec<u8>> {
        self.build_as(valid, self.d.checksum.coverage)
    }

    /// [`FixedPadded::build`] with the checksum of `coverage` instead of the declared one: the frame of a radio that
    /// sums the other way. [`FixedPadded::parse`] accepts it.
    pub fn build_as(&self, valid: &[u8], coverage: Coverage) -> Result<Vec<u8>> {
        let d = &self.d;
        let n = valid.len();
        if n < self.field_end() {
            return Err(self.err(
                0,
                format!(
                    "{n} valid bytes do not hold the length field (ends at {})",
                    self.field_end()
                ),
            ));
        }
        if n > d.size - 1 {
            return Err(self.err(
                0,
                format!(
                    "{n} valid bytes do not fit ahead of the checksum of a {}-byte frame",
                    d.size
                ),
            ));
        }
        let value = i64::try_from(n)
            .ok()
            .and_then(|n| n.checked_sub(d.adjust))
            .and_then(|v| u64::try_from(v).ok())
            .filter(|v| *v < 1u64 << (8 * d.length_width))
            .ok_or_else(|| {
                self.err(
                    0,
                    format!(
                        "valid length {n} cannot be written in a {}-byte length field",
                        d.length_width
                    ),
                )
            })?;
        let mut frame = vec![d.pad_byte; d.size];
        frame[..n].copy_from_slice(valid);
        let be = value.to_be_bytes();
        let mut field = be[8 - d.length_width..].to_vec();
        if d.byte_order == ByteOrder::Le {
            field.reverse();
        }
        frame[d.length_offset..self.field_end()].copy_from_slice(&field);
        frame[d.size - 1] = self.checksum(&frame, n, coverage);
        Ok(frame)
    }

    /// Check one frame: the length field, then either coverage's checksum.
    pub(crate) fn check(&self, frame: &[u8]) -> std::result::Result<PaddedFrame, Fault> {
        let d = &self.d;
        if frame.len() != d.size {
            return Err(Fault::Length(format!(
                "frame of {} bytes, expected {}",
                frame.len(),
                d.size
            )));
        }
        let raw = &frame[d.length_offset..self.field_end()];
        let value = match d.byte_order {
            ByteOrder::Be => raw.iter().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
            ByteOrder::Le => raw.iter().rev().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
        };
        let valid = i64::try_from(value)
            .ok()
            .and_then(|v| v.checked_add(d.adjust))
            .and_then(|v| usize::try_from(v).ok())
            .filter(|v| *v >= self.field_end() && *v < d.size)
            .ok_or_else(|| {
                Fault::Length(format!(
                    "length field {value} does not give a valid length from {} to {}",
                    self.field_end(),
                    d.size - 1
                ))
            })?;
        let declared = d.checksum.coverage;
        let other = match declared {
            Coverage::Padded => Coverage::Unpadded,
            Coverage::Unpadded => Coverage::Padded,
        };
        let have = frame[d.size - 1];
        let variant = [declared, other]
            .into_iter()
            .find(|c| self.checksum(frame, valid, *c) == have)
            .ok_or_else(|| {
                Fault::Checksum(format!(
                    "checksum {have:#04x} verifies under neither coverage (padded {:#04x}, unpadded {:#04x})",
                    self.checksum(frame, valid, Coverage::Padded),
                    self.checksum(frame, valid, Coverage::Unpadded)
                ))
            })?;
        Ok(PaddedFrame {
            valid: frame[..valid].to_vec(),
            variant,
        })
    }

    /// The strict check of a request frame (schema 0.3.22, P38): the valid bytes of `frame` when it has exactly the
    /// size of the framing, a length field that gives a valid length inside the frame, only the pad byte from the valid
    /// length up to the checksum, and the sum8 of the declared coverage (never the other one) as its last byte.
    /// Anything else gives `None`. [`FixedPadded::parse`] is the lenient check of an answer.
    pub fn strict_valid<'a>(&self, frame: &'a [u8]) -> Option<&'a [u8]> {
        let checked = self.check(frame).ok()?;
        let valid = checked.valid.len();
        let pad = frame[valid..self.d.size - 1]
            .iter()
            .all(|&b| b == self.d.pad_byte);
        (checked.variant == self.d.checksum.coverage && pad).then(|| &frame[..valid])
    }

    /// Parse one frame: the valid bytes and the coverage that verified (the declared one when both do).
    pub fn parse(&self, frame: &[u8]) -> Result<PaddedFrame> {
        self.check(frame).map_err(|f| match f {
            Fault::Length(message) => self.err(0, message),
            Fault::Checksum(message) => ProtoError::Checksum {
                step: self.key.clone(),
                offset: 0,
                message,
            },
        })
    }
}

/// The checks of the `fixed_padded` framings, once: the schema version, the place of the length field and of the
/// checksum start.
pub(crate) fn check(v: &Value, framings: &[FramingDef]) -> Result<()> {
    for def in framings {
        let FramingKind::FixedPadded(d) = &def.kind else {
            continue;
        };
        let bad = |message: String| ProtoError::Spec {
            step: def.key.clone(),
            message,
        };
        if crate::link::version_of(v).is_some_and(|x| x < (0, 3, 18)) {
            return Err(bad(
                "fixed_padded needs a schema_version of 0.3.18 or above".to_string(),
            ));
        }
        let end = d.length_offset + d.length_width;
        if end >= d.size {
            return Err(bad(format!(
                "the length field (offset {}, width {}) must lie inside the {}-byte frame ahead of the checksum byte",
                d.length_offset, d.length_width, d.size
            )));
        }
        match usize::try_from(d.checksum.start) {
            Ok(s) if s <= end => {}
            _ => {
                return Err(bad(format!(
                    "checksum start {} must lie between 0 and the end of the length field ({end})",
                    d.checksum.start
                )))
            }
        }
    }
    Ok(())
}
