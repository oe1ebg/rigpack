//! A synthetic demo protocol (made-up facts) for the tests of this crate, with its hooks and a scripted radio.
//!
//! Image of 10 bytes in blocks of 4 (4, 4, 2). Block read: request `52 addr len chk`, answer `41 len data.. chk`
//! (length-prefixed). Block write: `57 addr len data.. chk`, answer `06 06` (fixed size) or `15 15` (refused). Text
//! commands end with `0a`. Every number and text is invented.

use serde_json::{json, Value};

use crate::action::Action;
use crate::block_clone::BlockHooks;
use crate::live_memory::ItemHooks;
use crate::machine::{AnswerError, Machine};
use crate::plan::{Block, ItemDef, Protocol};

/// The demo `protocol.json`.
pub fn demo_json() -> Value {
    let m = json!({"evidence": "?", "source": ["capture"]});
    let with = |mut v: Value| {
        v.as_object_mut()
            .unwrap()
            .extend(m.as_object().unwrap().clone());
        v
    };
    json!({
        "schema_version": "0.1.0",
        "spec_version": "1.0.0",
        "transport": with(json!({"rate": 9600, "data_bits": 8, "parity": "none", "stop_bits": 1, "inter_frame_ms": 5})),
        "framings": [
            with(json!({"key": "line", "kind": "terminator", "terminator": "0a", "max_length": 32})),
            with(json!({"key": "blk", "kind": "length_prefixed", "length_offset": 1, "length_width": 1,
                        "byte_order": "be", "adjust": 3, "max_length": 16})),
            with(json!({"key": "ack", "kind": "fixed_size", "size": 2}))
        ],
        "block_plan": with(json!({"image_size": 10, "block_size": 4,
            "read": [{"start": 0, "length": 10}], "write": [{"start": 0, "length": 10}]})),
        "items": [
            with(json!({"key": "gain", "get": "G?", "set": "G {value}", "answer_prefix": "G=", "set_answer": "echo"})),
            with(json!({"key": "mode", "get": "M?", "set": "M {value}", "answer_prefix": "M=", "set_answer": "OK"}))
        ],
        "steps": [
            with(json!({"key": "ident", "framing": "line", "timeout_ms": 100})),
            with(json!({"key": "read_block", "framing": "blk", "timeout_ms": 200})),
            with(json!({"key": "write_block", "framing": "ack", "timeout_ms": 200})),
            with(json!({"key": "end", "framing": "line", "timeout_ms": 100})),
            with(json!({"key": "live_get", "framing": "line", "timeout_ms": 50})),
            with(json!({"key": "live_set", "framing": "line", "timeout_ms": 50}))
        ],
        "sequences": [
            with(json!({"key": "demo_read", "kind": "block_clone", "steps": ["ident", "read_block"]})),
            with(json!({"key": "demo_write", "kind": "block_clone", "steps": ["ident", "read_block", "write_block", "end"]})),
            with(json!({"key": "demo_write_plain", "kind": "block_clone", "steps": ["ident", "read_block", "write_block"]})),
            with(json!({"key": "demo_get", "kind": "live_memory", "steps": ["live_get"], "nak": "ERR"})),
            with(json!({"key": "demo_set", "kind": "live_memory", "steps": ["live_set"], "nak": "ERR"}))
        ]
    })
}

/// The demo protocol, parsed.
pub fn demo_protocol() -> Protocol {
    Protocol::from_value(&demo_json()).expect("the demo protocol is valid")
}

/// The sum of the bytes, modulo 256.
pub fn sum(b: &[u8]) -> u8 {
    b.iter().fold(0u8, |a, &x| a.wrapping_add(x))
}

/// The demo hooks (block frames and the value codec).
pub struct DemoHooks;

impl BlockHooks for DemoHooks {
    fn ident_request(&self) -> Vec<u8> {
        b"ID\n".to_vec()
    }
    fn check_ident(&self, answer: &[u8]) -> Result<(), AnswerError> {
        if answer == b"DEMO1\n" {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }
    fn read_request(&self, b: &Block) -> Vec<u8> {
        let mut f = vec![0x52, b.address as u8, b.length as u8];
        f.push(sum(&f));
        f
    }
    fn read_answer(&self, b: &Block, a: &[u8]) -> Result<Vec<u8>, AnswerError> {
        match a.first() {
            Some(0x15) => return Err(AnswerError::Nak),
            Some(0x41) => {}
            _ => return Err(AnswerError::Unexpected),
        }
        let (body, chk) = a.split_at(a.len() - 1);
        if sum(body) != chk[0] {
            return Err(AnswerError::Checksum);
        }
        let data = body[2..].to_vec();
        if data.len() != b.length {
            return Err(AnswerError::Unexpected);
        }
        Ok(data)
    }
    fn write_frame(&self, b: &Block, data: &[u8]) -> Vec<u8> {
        let mut f = vec![0x57, b.address as u8, b.length as u8];
        f.extend_from_slice(data);
        f.push(sum(&f));
        f
    }
    fn check_write_ack(&self, _b: &Block, a: &[u8]) -> Result<(), AnswerError> {
        match a {
            [0x06, 0x06] => Ok(()),
            [0x15, 0x15] => Err(AnswerError::Nak),
            [x, y] if sum(&[*x]) != *y => Err(AnswerError::Checksum),
            _ => Err(AnswerError::Unexpected),
        }
    }
    fn end_frame(&self) -> Option<Vec<u8>> {
        Some(b"END\n".to_vec())
    }
    fn check_end(&self, a: &[u8]) -> Result<(), AnswerError> {
        if a == b"OK\n" {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }
}

impl ItemHooks for DemoHooks {
    fn encode(&self, _i: &ItemDef, v: &Value) -> Result<String, String> {
        v.as_i64()
            .map(|n| n.to_string())
            .ok_or_else(|| "not an integer".to_string())
    }
    fn decode(&self, _i: &ItemDef, p: &[u8]) -> Result<Value, AnswerError> {
        let t = std::str::from_utf8(p).map_err(|_| AnswerError::Unexpected)?;
        t.trim()
            .parse::<i64>()
            .map(Value::from)
            .map_err(|_| AnswerError::Unexpected)
    }
}

/// How the scripted radio misbehaves.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// Behaves.
    None,
    /// Answers nothing from the n-th request on (0 is the ident).
    Silent(usize),
    /// Answers the n-th request with a refusal.
    Nak(usize),
    /// Answers the n-th request with a wrong checksum.
    Checksum(usize),
    /// Answers the n-th request with half of the answer.
    Short(usize),
    /// Answers the n-th request with a wrong form.
    Wrong(usize),
}

/// A scripted radio: it holds an image and answers the frames of the demo protocol.
pub struct DemoRadio {
    /// The image it holds.
    pub image: Vec<u8>,
    /// What goes wrong.
    pub fault: Fault,
    /// Frames it received.
    pub seen: Vec<Vec<u8>>,
}

impl DemoRadio {
    /// A radio that holds `image`.
    pub fn new(image: Vec<u8>, fault: Fault) -> DemoRadio {
        DemoRadio {
            image,
            fault,
            seen: Vec::new(),
        }
    }

    /// The bytes the radio answers to one frame (empty: nothing).
    pub fn reply(&mut self, f: &[u8]) -> Vec<u8> {
        let n = self.seen.len();
        self.seen.push(f.to_vec());
        let mut r = self.honest(f);
        match self.fault {
            Fault::Silent(k) if n >= k => r.clear(),
            Fault::Nak(k) if n == k => {
                r = if f[0] == 0x57 {
                    vec![0x15, 0x15]
                } else if f[0] == 0x52 {
                    vec![0x15, 0, 0x15]
                } else {
                    b"ERR\n".to_vec()
                }
            }
            Fault::Checksum(k) if n == k => {
                if let Some(l) = r.last_mut() {
                    *l = l.wrapping_add(1);
                }
            }
            Fault::Short(k) if n == k => r.truncate(r.len() / 2),
            Fault::Wrong(k) if n == k => r = b"???\n".to_vec(),
            _ => {}
        }
        r
    }

    fn honest(&mut self, f: &[u8]) -> Vec<u8> {
        match f {
            b"ID\n" => b"DEMO1\n".to_vec(),
            b"END\n" => b"OK\n".to_vec(),
            b"G?\n" => b"G=7\n".to_vec(),
            b"M?\n" => b"M=3\n".to_vec(),
            [b'G', b' ', ..] => f.to_vec(),
            [b'M', ..] => b"OK\n".to_vec(),
            [0x52, a, l, _] => {
                let (a, l) = (*a as usize, *l as usize);
                let mut r = vec![0x41, l as u8];
                r.extend_from_slice(&self.image[a..a + l]);
                r.push(sum(&r));
                r
            }
            [0x57, a, l, ..] => {
                let (a, l) = (*a as usize, *l as usize);
                self.image[a..a + l].copy_from_slice(&f[3..3 + l]);
                vec![0x06, 0x06]
            }
            _ => Vec::new(),
        }
    }
}

/// Run a machine against a radio, delivering each answer in chunks of `chunk` bytes (0: whole). The clock is
/// advanced 1 ms per call, and 1000 ms when the radio is silent or the answer stays partial. Returns every action.
pub fn drive(m: &mut dyn Machine, radio: &mut DemoRadio, chunk: usize) -> Vec<Action> {
    let mut batch = m.start(0);
    let mut all = batch.clone();
    let mut now = 0;
    loop {
        if matches!(all.last(), Some(Action::Done(_) | Action::Failed(_))) {
            return all;
        }
        let Some(frame) = batch.iter().rev().find_map(|a| match a {
            Action::Send(f) => Some(f.clone()),
            _ => None,
        }) else {
            return all;
        };
        let reply = radio.reply(&frame);
        batch = Vec::new();
        now += 1;
        let size = if chunk == 0 {
            reply.len().max(1)
        } else {
            chunk
        };
        for part in reply.chunks(size) {
            batch.extend(m.feed(part, now));
            now += 1;
        }
        if batch.is_empty() {
            batch.extend(m.tick(now + 1000));
        }
        if batch.is_empty() {
            return all;
        }
        all.extend(batch.clone());
    }
}
