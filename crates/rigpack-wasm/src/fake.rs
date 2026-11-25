//! The fake radios of the test module (feature `fake-radios`; SPEC R16, ADR 0028). Only the test product's wasm crate
//! turns the feature on, and the package build makes that module in a separate folder that is not in the package's files
//! list. The normal module has none of this.
//!
//! A fake is rigpack-io's `FakeOpener` or `FakePacketOpener`, scripted by conformance transcripts. A frame reaches a fake
//! as the core's own `GatedFrame`: when a session emits a send step, the frame is moved here (never rebuilt from
//! JavaScript bytes). `send(bytes)` takes that frame and compares: when the bytes from JavaScript differ from it, the
//! send fails and nothing is recorded; otherwise the frame is handed to the fake as it is.
//!
//! Every method returns a plain object: `{ok: true, ...}` or `{ok: false, reason, message}` with the reason the pump
//! maps to a failed or disconnected event.

use std::cell::RefCell;

use js_sys::{Array, Object, Reflect, Uint8Array};
use rigpack_io::transport::{Opener, PacketOpener, PacketTransport, StreamTransport};
use rigpack_io::{FakeOpener, FakePacketOpener, IoError, Transcript};
use rigpack_proto::GatedFrame;
use wasm_bindgen::prelude::*;

thread_local! {
    static PENDING: RefCell<Option<GatedFrame>> = const { RefCell::new(None) };
}

/// Keep the frame of the send step that was just emitted.
pub(crate) fn stash(frame: GatedFrame) {
    PENDING.with(|p| *p.borrow_mut() = Some(frame));
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn set(o: &Object, k: &str, v: JsValue) {
    let _ = Reflect::set(o, &JsValue::from_str(k), &v);
}

fn ok() -> Object {
    let o = Object::new();
    set(&o, "ok", JsValue::TRUE);
    o
}

fn fail(reason: &str, message: &str) -> JsValue {
    let o = Object::new();
    set(&o, "ok", JsValue::FALSE);
    set(&o, "reason", JsValue::from_str(reason));
    set(&o, "message", JsValue::from_str(message));
    o.into()
}

fn io_fail(e: IoError) -> JsValue {
    match e {
        IoError::Timeout => fail("timeout", "timeout"),
        IoError::Disconnected => fail("disconnected", "disconnected"),
        IoError::Unsupported(m) => fail("unsupported", &m),
        other => fail("io", &other.to_string()),
    }
}

fn transcripts(list: &JsValue) -> Result<Vec<Transcript>, JsValue> {
    let list: Array = list
        .clone()
        .dyn_into()
        .map_err(|_| JsValue::from_str("transcripts: expected a list"))?;
    list.iter()
        .map(|t| {
            let v: serde_json::Value = serde_wasm_bindgen::from_value(t)
                .map_err(|e| JsValue::from_str(&format!("transcript: {e}")))?;
            Transcript::from_json(&v).map_err(|e| JsValue::from_str(&format!("transcript: {e}")))
        })
        .collect()
}

/// A fake stream radio or a fake packet radio.
#[wasm_bindgen]
pub struct FakeRadio {
    stream: FakeOpener,
    packet: FakePacketOpener,
    stream_link: Option<Box<dyn StreamTransport>>,
    packet_link: Option<Box<dyn PacketTransport>>,
    packets: bool,
}

#[wasm_bindgen]
impl FakeRadio {
    /// A fake stream radio, one transcript per open.
    pub fn stream(list: JsValue) -> Result<FakeRadio, JsValue> {
        Ok(FakeRadio {
            stream: FakeOpener::new(transcripts(&list)?),
            packet: FakePacketOpener::new(Vec::new()),
            stream_link: None,
            packet_link: None,
            packets: false,
        })
    }

    /// A fake packet radio, one transcript per open.
    pub fn packet(list: JsValue) -> Result<FakeRadio, JsValue> {
        Ok(FakeRadio {
            stream: FakeOpener::new(Vec::new()),
            packet: FakePacketOpener::new(transcripts(&list)?),
            stream_link: None,
            packet_link: None,
            packets: true,
        })
    }

    /// Open (or open again) the next link.
    pub fn open(&mut self) -> JsValue {
        let r = if self.packets {
            self.packet.open().map(|l| self.packet_link = Some(l))
        } else {
            self.stream.open().map(|l| self.stream_link = Some(l))
        };
        match r {
            Ok(()) => ok().into(),
            Err(e) => io_fail(e),
        }
    }

    /// Send what the pending send step of the core carries. A send of other bytes fails and records nothing.
    pub fn send(&mut self, bytes: &[u8]) -> JsValue {
        let Some(frame) = PENDING.with(|p| p.borrow_mut().take()) else {
            return fail("unsupported", "no gated frame is pending");
        };
        if frame.bytes() != bytes {
            PENDING.with(|p| *p.borrow_mut() = Some(frame));
            return fail("unsupported", "the bytes differ from the gated frame");
        }
        let r = match (&mut self.stream_link, &mut self.packet_link) {
            (Some(l), _) if !self.packets => l.send(frame),
            (_, Some(l)) => l.send(frame),
            _ => return fail("disconnected", "not open"),
        };
        match r {
            Ok(()) => ok().into(),
            Err(e) => io_fail(e),
        }
    }

    /// Receive by `deadline` (stream) or within `timeout` at most `max_len` bytes (packet).
    pub fn recv(&mut self, deadline: f64, max_len: Option<usize>) -> JsValue {
        let r = match (&mut self.stream_link, &mut self.packet_link) {
            (Some(l), _) if !self.packets => l.recv(deadline as u64),
            (_, Some(l)) => l.recv(deadline as u64, max_len.unwrap_or(usize::MAX)),
            _ => return fail("disconnected", "not open"),
        };
        match r {
            Ok(b) => {
                let o = ok();
                set(&o, "bytes", Uint8Array::from(b.as_slice()).into());
                o.into()
            }
            Err(e) => io_fail(e),
        }
    }

    /// The link's virtual clock.
    pub fn now(&self) -> f64 {
        match (&self.stream_link, &self.packet_link) {
            (Some(l), _) if !self.packets => l.now() as f64,
            (_, Some(l)) => l.now() as f64,
            _ => 0.0,
        }
    }

    /// Apply a control (the plain form of a control step).
    pub fn apply(&mut self, control: JsValue) -> JsValue {
        let v: serde_json::Value = match serde_wasm_bindgen::from_value(control) {
            Ok(v) => v,
            Err(e) => return fail("unsupported", &e.to_string()),
        };
        let c = match crate::radio::control_of(&v) {
            Ok(c) => c,
            Err(e) => return fail("unsupported", &e.message),
        };
        let r = match (&mut self.stream_link, &mut self.packet_link) {
            (Some(l), _) if !self.packets => l.apply(c),
            (_, Some(l)) => l.apply(c),
            _ => return fail("disconnected", "not open"),
        };
        match r {
            Ok(()) => ok().into(),
            Err(e) => io_fail(e),
        }
    }

    /// Reset a packet link.
    pub fn reset(&mut self) -> JsValue {
        match &mut self.packet_link {
            Some(l) => match l.reset() {
                Ok(()) => ok().into(),
                Err(e) => io_fail(e),
            },
            None => fail("disconnected", "not open"),
        }
    }

    /// How many opens were attempted.
    pub fn opens(&self) -> usize {
        if self.packets {
            self.packet.attempts()
        } else {
            self.stream.attempts()
        }
    }

    /// How many scripted sends of the transcripts no frame has matched yet, over every link it handed out (0 when the
    /// transcripts were consumed completely).
    pub fn unconsumed(&self) -> usize {
        let stream: usize = self
            .stream
            .links()
            .iter()
            .map(|l| l.borrow().unconsumed_sends())
            .sum();
        let packet: usize = self
            .packet
            .links()
            .iter()
            .map(|l| l.borrow().unconsumed_sends())
            .sum();
        stream + packet
    }

    /// The frames the fake was sent over every link it handed out: `[{path, hex}]`.
    pub fn sent(&self) -> JsValue {
        let list = Array::new();
        let push = |path: rigpack_proto::GatePath, bytes: &[u8]| {
            let o = Object::new();
            set(
                &o,
                "path",
                JsValue::from_str(&format!("{path:?}").to_lowercase()),
            );
            set(&o, "hex", JsValue::from_str(&hex(bytes)));
            list.push(&o);
        };
        for l in self.stream.links() {
            for f in l.borrow().sent() {
                push(f.path, &f.bytes);
            }
        }
        for l in self.packet.links() {
            for f in l.borrow().sent() {
                push(f.path, &f.bytes);
            }
        }
        list.into()
    }
}
