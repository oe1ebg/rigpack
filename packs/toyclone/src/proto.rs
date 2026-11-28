//! The made-up serial protocol of the TC-1 (`spec/protocol.json` is its single definition): a block clone and live
//! get and set. The spec holds the framings, the block plan, the item commands and the timeouts; this module holds
//! the hooks in code: the checksum, the frames and the value codecs. Every byte value and text is invented.
//!
//! Block frames (all numbers big endian): read request `52 addr(2) len(2) chk`; read answer `41 addr(2) len(2) data
//! chk`; write frame `57 addr(2) len(2) data chk`; write answer `06 addr(2) 00 00 chk`. A refusal has the kind `15`
//! instead. The checksum is the sum of all bytes before it, modulo 256. The ident request is `TC?` and the answer
//! `TCOK <model code>`; the end frame is `TCEND`, answered with `TCDONE`. The rate-change request is `TCRATE <rate>`,
//! answered with `TCRATE OK` at the old rate; the spec's `rate_change` rate (25000) is the only one its gate admits.
//! Every text frame ends with CR LF.

use std::sync::OnceLock;

use serde_json::Value;

use rigpack_proto::{
    AnswerError, ApprovedImage, Block, BlockClone, BlockHooks, ItemDef, ItemHooks, LiveMemory,
    ProtoError, Protocol, RadioStarted, RadioStartedHooks,
};

use crate::toyclone_spec;

/// The model code that answers the ident of layout `a` (made up).
pub const IDENT_MODEL: &str = "TC1A";
const READ: u8 = 0x52;
const ANSWER: u8 = 0x41;
const WRITE: u8 = 0x57;
const ACK: u8 = 0x06;
const NAK: u8 = 0x15;
/// The kind byte of the host's acknowledgement of a block in a radio-started read (made up).
pub const BLOCK_ACK: u8 = 0x4B;

/// The sum of the bytes, modulo 256.
pub fn checksum(data: &[u8]) -> u8 {
    data.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

fn header(kind: u8, b: &Block) -> Vec<u8> {
    let (a, l) = (b.address as u16, b.length as u16);
    vec![kind, (a >> 8) as u8, a as u8, (l >> 8) as u8, l as u8]
}

fn sealed(mut f: Vec<u8>) -> Vec<u8> {
    f.push(checksum(&f));
    f
}

/// The hooks of the TC-1 protocol.
pub struct TcHooks;

impl BlockHooks for TcHooks {
    fn ident_request(&self) -> Vec<u8> {
        b"TC?\r\n".to_vec()
    }

    fn check_ident(&self, answer: &[u8]) -> Result<(), AnswerError> {
        if answer == format!("TCOK {IDENT_MODEL}\r\n").as_bytes() {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }

    fn read_request(&self, block: &Block) -> Vec<u8> {
        sealed(header(READ, block))
    }

    fn read_answer(&self, block: &Block, answer: &[u8]) -> Result<Vec<u8>, AnswerError> {
        let Some((&kind, _)) = answer.split_first() else {
            return Err(AnswerError::Unexpected);
        };
        if kind != ANSWER && kind != NAK {
            return Err(AnswerError::Unexpected);
        }
        let (body, chk) = answer.split_at(answer.len() - 1);
        if body.len() < 5 {
            return Err(AnswerError::Unexpected);
        }
        if checksum(body) != chk[0] {
            return Err(AnswerError::Checksum);
        }
        if kind == NAK {
            return Err(AnswerError::Nak);
        }
        if body[..5] != header(ANSWER, block)[..] {
            return Err(AnswerError::Unexpected);
        }
        Ok(body[5..].to_vec())
    }

    fn write_frame(&self, block: &Block, data: &[u8]) -> Vec<u8> {
        let mut f = header(WRITE, block);
        f.extend_from_slice(data);
        sealed(f)
    }

    fn check_write_ack(&self, block: &Block, answer: &[u8]) -> Result<(), AnswerError> {
        if answer.len() != 6 {
            return Err(AnswerError::Unexpected);
        }
        let (body, chk) = answer.split_at(answer.len() - 1);
        if checksum(body) != chk[0] {
            return Err(AnswerError::Checksum);
        }
        let want = [(block.address >> 8) as u8, block.address as u8, 0, 0];
        match body[0] {
            NAK => Err(AnswerError::Nak),
            ACK if body[1..] == want => Ok(()),
            _ => Err(AnswerError::Unexpected),
        }
    }

    fn end_frame(&self) -> Option<Vec<u8>> {
        Some(b"TCEND\r\n".to_vec())
    }

    fn check_end(&self, answer: &[u8]) -> Result<(), AnswerError> {
        if answer == b"TCDONE\r\n" {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }

    fn rate_change_request(&self, rate: u32) -> Option<Vec<u8>> {
        Some(format!("TCRATE {rate}\r\n").into_bytes())
    }

    fn check_rate_change(&self, answer: &[u8]) -> Result<(), AnswerError> {
        if answer == RATE_ACK {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }
}

impl RadioStartedHooks for TcHooks {
    fn data_answer(&self, block: &Block, frame: &[u8]) -> Result<Vec<u8>, AnswerError> {
        BlockHooks::read_answer(self, block, frame)
    }

    fn acknowledgement(&self, block: &Block) -> Vec<u8> {
        let a = block.address as u16;
        sealed(vec![BLOCK_ACK, (a >> 8) as u8, a as u8])
    }
}

/// The answer to an accepted rate-change request (made up).
pub const RATE_ACK: &[u8] = b"TCRATE OK\r\n";

impl ItemHooks for TcHooks {
    fn encode(&self, item: &ItemDef, value: &Value) -> Result<String, String> {
        if item.key == "backlight" {
            if let Some(name) = value.as_str() {
                return toyclone_spec()
                    .enum_code("tc.backlight", name)
                    .map(|c| c.to_string())
                    .ok_or_else(|| format!("{name:?} is not a backlight"));
            }
        }
        value
            .as_u64()
            .map(|n| n.to_string())
            .ok_or_else(|| "expected a non-negative integer".to_string())
    }

    fn decode(&self, item: &ItemDef, payload: &[u8]) -> Result<Value, AnswerError> {
        let n: i64 = std::str::from_utf8(payload)
            .ok()
            .and_then(|t| t.parse().ok())
            .ok_or(AnswerError::Unexpected)?;
        if item.key == "backlight" {
            let name = toyclone_spec()
                .enum_name("tc.backlight", n)
                .ok_or(AnswerError::Unexpected)?;
            return Ok(Value::from(name));
        }
        Ok(Value::from(n))
    }
}

/// The protocol of the pack, parsed once from its `protocol.json`.
pub fn protocol() -> &'static Protocol {
    static P: OnceLock<Protocol> = OnceLock::new();
    P.get_or_init(|| Protocol::from_spec(toyclone_spec()).expect("the toyclone protocol is valid"))
}

/// A machine that reads the whole image from the radio.
pub fn clone_read() -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::read(protocol(), "clone_read", TcHooks)
}

/// A clone read of the `clone_read_purge` sequence: the same frames as [`clone_read`], with the purge declaration of
/// the sequence (a port reset, then a drain after the line opens). Its values are made up.
pub fn clone_read_purge() -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::read(protocol(), "clone_read_purge", TcHooks)
}

/// A clone read that the radio starts (the `clone_read_radio_started` sequence, schema 0.3.10): the machine sends nothing
/// until the radio's first block arrives and acknowledges each block with `4B addr(2) chk`. Its values are made up.
pub fn clone_read_radio_started() -> Result<RadioStarted<TcHooks>, ProtoError> {
    RadioStarted::read(protocol(), "clone_read_radio_started", TcHooks)
}

/// The probe of the rate search: the ident of the `probe` sequence only, with no `Configure`.
pub fn probe() -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::probe(protocol(), "probe", TcHooks)
}

/// A clone read that changes the line rate after the ident (the `clone_read_rate` sequence).
pub fn clone_read_rate() -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::read(protocol(), "clone_read_rate", TcHooks)
}

/// A clone write that changes the line rate after the ident (the `clone_write_rate` sequence), of an approved image
/// like [`clone_write`].
pub fn clone_write_rate(image: ApprovedImage) -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::write(protocol(), "clone_write_rate", TcHooks, image)
}

/// A machine that writes an approved image to the radio, after a full backup read. The only way to an
/// [`ApprovedImage`] is `ImagePolicy::<TcGate>::load()?.approve(backup, image)`: the image-level write policy of the
/// pack checks the image against the backup (the image read from the radio before), so a change outside the writable
/// ranges is refused before any machine or frame exists.
pub fn clone_write(image: ApprovedImage) -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::write(protocol(), "clone_write", TcHooks, image)
}

/// A machine that reads the live items `keys`.
pub fn live_get(keys: &[&str]) -> Result<LiveMemory<TcHooks>, ProtoError> {
    LiveMemory::get(protocol(), "live_get", TcHooks, keys)
}

/// A machine that sets the live items of `pairs`.
pub fn live_set(pairs: &[(&str, Value)]) -> Result<LiveMemory<TcHooks>, ProtoError> {
    LiveMemory::set(protocol(), "live_set", TcHooks, pairs)
}

/// A clone read of the `clone_read_timed` sequence (schema 0.3.9): the frames of [`clone_read`], with a slow first
/// answer, scaled timeouts, a bounded block-read retry and a bounded repeated start answer. Its values are made up.
pub fn clone_read_timed() -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::read(protocol(), "clone_read_timed", TcHooks)
}

/// A clone write of the `clone_write_timed` sequence: the frames of [`clone_write`], with the timing of the timed read,
/// a pause before the end frame and a retry declaration that the write path ignores. Its values are made up.
pub fn clone_write_timed(image: ApprovedImage) -> Result<BlockClone<TcHooks>, ProtoError> {
    BlockClone::write(protocol(), "clone_write_timed", TcHooks, image)
}

/// A machine that sets the live items of `pairs` with the pause between sets of the `live_set_paced` sequence.
pub fn live_set_paced(pairs: &[(&str, Value)]) -> Result<LiveMemory<TcHooks>, ProtoError> {
    LiveMemory::set(protocol(), "live_set_paced", TcHooks, pairs)
}

/// The session bound every toyclone driver session carries: the image size of the block plan caps block addresses.
pub const IMAGE_LENGTH: &str = "image_length";
