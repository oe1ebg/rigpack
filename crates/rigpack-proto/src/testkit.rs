//! A synthetic demo protocol (made-up facts) for the tests of this crate, with its hooks, its gate rules and image
//! policy (the pack type [`DemoPack`], one refinement and one resolver) and a scripted radio.
//!
//! Image of 10 bytes in blocks of 4 (4, 4, 2). Block read: request `52 addr len chk`, answer `41 len data.. chk`
//! (length-prefixed). Block write: `57 addr len data.. chk`, answer `06 06` (fixed size) or `15 15` (refused). Text
//! commands end with `0a`. Every number and text is invented.

use std::ops::Range;

use serde_json::Value;

use crate::action::Action;
use crate::block_clone::BlockHooks;
use crate::gate::{FieldValue, FrameView, GatePack, Refinement};
use crate::live_memory::ItemHooks;
use crate::machine::{AnswerError, Machine};
use crate::plan::{Block, ItemDef, Protocol};
use crate::write_policy::{ApprovedImage, ImagePolicy, Resolver};

/// The demo `protocol.json` (schema 0.2.0, with gate rules and an image policy), compiled in as the demo pack type's
/// dictionary.
pub const DEMO_PROTOCOL: &str = r#"{
 "schema_version": "0.3.0",
 "spec_version": "1.0.0",
 "transport": {
  "rate": 9600,
  "data_bits": 8,
  "parity": "none",
  "stop_bits": 1,
  "inter_frame_ms": 5,
  "evidence": "?",
  "source": ["capture"]
 },
 "framings": [
  {
   "key": "line",
   "kind": "terminator",
   "terminator": "0a",
   "max_length": 32,
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "blk",
   "kind": "length_prefixed",
   "length_offset": 1,
   "length_width": 1,
   "byte_order": "be",
   "adjust": 3,
   "max_length": 16,
   "evidence": "?",
   "source": ["capture"]
  },
  {"key": "ack", "kind": "fixed_size", "size": 2, "evidence": "?", "source": ["capture"]}
 ],
 "block_plan": {
  "image_size": 10,
  "block_size": 4,
  "read": [{"start": 0, "length": 10}],
  "write": [{"start": 0, "length": 10}],
  "evidence": "?",
  "source": ["capture"]
 },
 "items": [
  {
   "key": "gain",
   "get": "G?",
   "set": "G {value}",
   "answer_prefix": "G=",
   "set_answer": "echo",
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "mode",
   "get": "M?",
   "set": "M {value}",
   "answer_prefix": "M=",
   "set_answer": "OK",
   "evidence": "?",
   "source": ["capture"]
  }
 ],
 "steps": [
  {"key": "ident", "framing": "line", "timeout_ms": 100, "evidence": "?", "source": ["capture"]},
  {"key": "read_block", "framing": "blk", "timeout_ms": 200, "evidence": "?", "source": ["capture"]},
  {"key": "write_block", "framing": "ack", "timeout_ms": 200, "evidence": "?", "source": ["capture"]},
  {"key": "end", "framing": "line", "timeout_ms": 100, "evidence": "?", "source": ["capture"]},
  {"key": "live_get", "framing": "line", "timeout_ms": 50, "evidence": "?", "source": ["capture"]},
  {"key": "live_set", "framing": "line", "timeout_ms": 50, "evidence": "?", "source": ["capture"]}
 ],
 "sequences": [
  {
   "key": "demo_read",
   "kind": "block_clone",
   "steps": ["ident", "read_block"],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "demo_write",
   "kind": "block_clone",
   "steps": ["ident", "read_block", "write_block", "end"],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "demo_write_plain",
   "kind": "block_clone",
   "steps": ["ident", "read_block", "write_block"],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "demo_get",
   "kind": "live_memory",
   "steps": ["live_get"],
   "nak": "ERR",
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "demo_set",
   "kind": "live_memory",
   "steps": ["live_set"],
   "nak": "ERR",
   "evidence": "?",
   "source": ["capture"]
  }
 ],
 "frame_layouts": [
  {
   "key": "blk_req",
   "kind": "binary",
   "fields": [
    {"name": "op", "offset": 0, "width": 1},
    {"name": "addr", "offset": 1, "width": 1},
    {"name": "len", "offset": 2, "width": 1}
   ],
   "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1},
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "blk_write",
   "kind": "binary",
   "fields": [
    {"name": "op", "offset": 0, "width": 1},
    {"name": "addr", "offset": 1, "width": 1},
    {"name": "len", "offset": 2, "width": 1}
   ],
   "length": {"field": "len", "adjust": 4},
   "checksum": {"kind": "sum8", "start": 0, "end": -1, "at": -1},
   "payload": {"start": 3, "end": -1},
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "env",
   "kind": "binary",
   "fields": [{"name": "head", "offset": 0, "width": 1}, {"name": "size", "offset": 1, "width": 2, "byte_order": "le"}],
   "length": {"field": "size", "adjust": 4},
   "checksum": {"kind": "sum8", "start": 1, "end": -1, "at": -1},
   "payload": {"start": 3, "end": -1, "layout": "inner"},
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "inner",
   "kind": "binary",
   "fields": [
    {"name": "cmd", "offset": 0, "width": 2, "byte_order": "be"},
    {"name": "sel", "offset": 2, "width": 1},
    {"name": "mode", "offset": 3, "width": 1},
    {"name": "addr", "offset": 4, "width": 4, "byte_order": "le"},
    {"name": "n", "offset": 8, "width": 2, "byte_order": "le"}
   ],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "line",
   "kind": "text",
   "terminator": "0a",
   "separator": "20",
   "value_type": "decimal",
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "key": "tline",
   "kind": "text",
   "terminator": "0a",
   "separator": "3d",
   "value_type": "text",
   "evidence": "?",
   "source": ["capture"]
  }
 ],
 "opt_ins": [
  {
   "id": "diag",
   "description": "A made-up diagnostic read.",
   "paths": ["read"],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "expert",
   "description": "A made-up wide mode set.",
   "paths": ["read", "write"],
   "evidence": "?",
   "source": ["capture"]
  }
 ],
 "read_allowlist": [
  {"id": "r_ident", "match": {"kind": "literal", "bytes": "49440a"}, "evidence": "?", "source": ["capture"]},
  {
   "id": "r_block",
   "match": {
    "kind": "structured",
    "layout": "blk_req",
    "where": [
     {"field": "op", "equals": 82},
     {"frame_length": [4, 4]},
     {"address_range": {"address": "addr", "length": "len", "lo": 0, "hi": 10, "bound": "image_length"}}
    ]
   },
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "r_get",
   "match": {"kind": "regex", "pattern": "[GM]\\?\\n"},
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "r_diag",
   "match": {"kind": "literal", "bytes": "444941470a"},
   "opt_in": "diag",
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "r_ctl",
   "match": {
    "kind": "structured",
    "layout": "env",
    "where": [
     {"field": "head", "equals": 170},
     {"payload_length": [10, 10]},
     {
      "payload": [
       {"field": "cmd", "equals": 258},
       {"field": "sel", "one_of": [1, 2]},
       {"field": "mode", "range": [0, 3]},
       {"address_range": {"address": "addr", "length": "n", "lo": 16, "hi": 4096}}
      ]
     }
    ]
   },
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "r_name",
   "match": {
    "kind": "structured",
    "layout": "tline",
    "where": [{"field": "key", "equals": "NAME"}, {"field": "value", "one_of": ["A", "B"]}]
   },
   "evidence": "?",
   "source": ["capture"]
  }
 ],
 "write_set": [
  {
   "id": "w_block",
   "match": {
    "kind": "structured",
    "layout": "blk_write",
    "where": [
     {"field": "op", "equals": 87},
     {"payload_length": [1, 4]},
     {"address_range": {"address": "addr", "length": "len", "lo": 0, "hi": 10, "bound": "image_length"}}
    ]
   },
   "targets": ["DEMO1"],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "w_gain",
   "match": {
    "kind": "structured",
    "layout": "line",
    "where": [{"field": "key", "equals": "G"}, {"field": "value", "range": [0, 15]}]
   },
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "w_mode",
   "match": {
    "kind": "structured",
    "layout": "line",
    "where": [{"field": "key", "equals": "M"}, {"field": "value", "range": [0, 9]}]
   },
   "refinement": "demo_even",
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "w_any_mode",
   "match": {"kind": "structured", "layout": "line", "where": [{"field": "key", "equals": "M"}]},
   "opt_in": "expert",
   "evidence": "?",
   "source": ["capture"]
  },
  {"id": "w_end", "match": {"kind": "literal", "bytes": "454e440a"}, "evidence": "?", "source": ["capture"]}
 ],
 "deny": [
  {
   "id": "d_set",
   "match": {"kind": "regex", "pattern": "[A-Z] [0-9]+\\n"},
   "except": ["w_gain", "w_mode"],
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "d_erase",
   "match": {"kind": "literal", "bytes": "45524153450a"},
   "evidence": "?",
   "source": ["capture"]
  },
  {
   "id": "d_mode_query",
   "match": {"kind": "literal", "bytes": "4d3f0a"},
   "evidence": "?",
   "source": ["capture"]
  }
 ],
 "image_policy": {
  "writable": [{"id": "body", "start": 2, "length": 8, "evidence": "?", "source": ["capture"]}],
  "preserved": [
   {"id": "head", "start": 0, "length": 2, "evidence": "?", "source": ["capture"]},
   {"id": "marked", "resolver": "demo_marked", "evidence": "?", "source": ["capture"]}
  ],
  "evidence": "?",
  "source": ["capture"]
 }
}"#;

/// The demo `protocol.json` as a value.
pub fn demo_json() -> Value {
    serde_json::from_str(DEMO_PROTOCOL).expect("the demo protocol is JSON")
}

/// Refinement of the demo: a mode set value must be even.
fn demo_even(v: &FrameView<'_>) -> bool {
    matches!(v.field("value"), Some(FieldValue::Int(n)) if n % 2 == 0)
}

/// Resolver of the demo: every byte of the backup that is `ff` is preserved.
fn demo_marked(backup: &[u8]) -> Vec<Range<usize>> {
    (0..backup.len())
        .filter(|&i| backup[i] == 0xff)
        .map(|i| i..i + 1)
        .collect()
}

/// The demo pack type: its dictionary, one refinement and one resolver.
pub struct DemoPack;

impl GatePack for DemoPack {
    const ID: &'static str = "demo";
    const PROTOCOL: &'static str = DEMO_PROTOCOL;
    const REFINEMENTS: &'static [Refinement] = &[Refinement {
        name: "demo_even",
        accepts: demo_even,
    }];
    const RESOLVERS: &'static [Resolver] = &[Resolver {
        name: "demo_marked",
        resolve: demo_marked,
    }];
}

/// The approved demo image `image` against `backup`.
pub fn approved(backup: &[u8], image: &[u8]) -> ApprovedImage {
    ImagePolicy::<DemoPack>::load()
        .expect("the demo policy loads")
        .approve(backup, image.to_vec())
        .expect("the demo image is approved")
}

/// The demo protocol, parsed.
pub fn demo_protocol() -> Protocol {
    Protocol::from_value(&demo_json()).expect("the demo protocol is valid")
}

/// The demo protocol with `block_plan.partial_write` on (schema 0.3.4): a write sends only the changed blocks.
pub fn demo_protocol_partial() -> Protocol {
    let mut v = demo_json();
    v["schema_version"] = Value::from("0.3.4");
    v["block_plan"]["partial_write"] = Value::from(true);
    Protocol::from_value(&v).expect("the partial demo protocol is valid")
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
