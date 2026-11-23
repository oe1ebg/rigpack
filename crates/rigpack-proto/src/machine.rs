//! The [`Machine`] trait and what the two machine kinds share ([`Core`]).

use crate::action::{Action, Failure, Millis, Outcome, Reason, TransportSettings};
use crate::error::Result;
use crate::framer::{framer_for, Framer};
use crate::plan::{FramingDef, Protocol};

/// A sans-IO protocol machine: events in, [`Action`]s out. Nothing in it opens a port, sleeps or reads a clock; the
/// caller owns the transport and the timers and passes the time in (`now`, milliseconds on its monotonic clock).
///
/// Machines are deterministic: the same events give the same actions. A run ends with exactly one `Done` or
/// `Failed`; every call after that returns no action.
pub trait Machine {
    /// Begin the run. Emits `Configure` (the spec's serial settings, when it declares a serial transport) before the
    /// first `Send`. Later, a `Configure` comes only directly after an accepted rate-change answer, before the next
    /// `Send` (the order rule of [`Action`]).
    fn start(&mut self, now: Millis) -> Vec<Action>;
    /// Bytes arrived. Chunking does not matter: the machine buffers an incomplete frame.
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action>;
    /// Time has passed. A deadline that has run out ends the run with `timeout` (or `short-answer` when part of an
    /// answer is buffered).
    fn tick(&mut self, now: Millis) -> Vec<Action>;
    /// The radio is gone. Ends the run with `disconnected`.
    fn disconnected(&mut self) -> Vec<Action>;
}

/// Why a hook refused an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerError {
    /// The radio refused the frame.
    Nak,
    /// The checksum is wrong.
    Checksum,
    /// A complete answer of the wrong form or ident.
    Unexpected,
}

impl From<AnswerError> for Reason {
    fn from(e: AnswerError) -> Reason {
        match e {
            AnswerError::Nak => Reason::Nak,
            AnswerError::Checksum => Reason::Checksum,
            AnswerError::Unexpected => Reason::UnexpectedAnswer,
        }
    }
}

/// A step resolved against the spec: its name, the framing of its answer and its timeout.
#[derive(Debug, Clone)]
pub struct Resolved {
    /// The step name.
    pub key: String,
    /// The framing of the answer.
    pub framing: FramingDef,
    /// The wait for the answer.
    pub timeout_ms: Millis,
}

impl Protocol {
    /// A step with its framing.
    pub fn resolve(&self, step: &str) -> Result<Resolved> {
        let s = self.step(step)?;
        Ok(Resolved {
            key: s.key.clone(),
            framing: self.framing(&s.framing)?.clone(),
            timeout_ms: s.timeout_ms,
        })
    }
}

/// The machine kinds implement this; [`Machine`] is implemented for them.
pub trait Flow {
    /// The shared state.
    fn core(&mut self) -> &mut Core;
    /// Emit the first actions.
    fn begin(&mut self, now: Millis, out: &mut Vec<Action>);
    /// A complete answer frame arrived for the step in force.
    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>);
}

#[derive(Debug, Clone, Default)]
struct Context {
    step: String,
    address: Option<u32>,
    key: Option<String>,
}

/// State every machine has: the framer of the answer in force, its deadline and where the run is.
pub struct Core {
    protocol: Protocol,
    started: bool,
    done: bool,
    framer: Option<Box<dyn Framer>>,
    deadline: Option<Millis>,
    ctx: Context,
}

impl Core {
    /// A core for a protocol.
    pub fn new(protocol: Protocol) -> Core {
        Core {
            protocol,
            started: false,
            done: false,
            framer: None,
            deadline: None,
            ctx: Context::default(),
        }
    }

    /// The protocol.
    pub fn protocol(&self) -> &Protocol {
        &self.protocol
    }

    /// Emit `Configure` when the protocol declares a serial transport. A protocol with only a `usb` object has
    /// none, and nothing is emitted: the caller opens the packet transport from [`Protocol::usb`].
    pub fn configure(&self, out: &mut Vec<Action>) {
        if let Some(t) = &self.protocol.transport {
            out.push(Action::Configure(t.clone()));
        }
    }

    /// Emit `Configure` with the protocol's serial settings and `rate` (after an accepted rate change). A protocol
    /// without a serial transport emits nothing; the block-clone machine refuses a rate change without one.
    pub fn configure_rate(&self, out: &mut Vec<Action>, rate: u32) {
        if let Some(t) = &self.protocol.transport {
            out.push(Action::Configure(TransportSettings { rate, ..t.clone() }));
        }
    }

    /// Emit a `Send` and its `Wait`, and expect the answer of `step`. `size` overrides a fixed-size framing.
    pub fn send(
        &mut self,
        out: &mut Vec<Action>,
        now: Millis,
        step: &Resolved,
        frame: Vec<u8>,
        size: Option<usize>,
        at: (Option<u32>, Option<&str>),
    ) {
        let mut f = framer_for(&step.framing);
        if let Some(n) = size {
            f.set_size(n);
        }
        self.framer = Some(f);
        let deadline = now.saturating_add(step.timeout_ms);
        self.deadline = Some(deadline);
        self.ctx = Context {
            step: step.key.clone(),
            address: at.0,
            key: at.1.map(str::to_string),
        };
        out.push(Action::Send(frame));
        out.push(Action::Wait(deadline));
    }

    /// End the run with `Done`.
    pub fn finish(&mut self, out: &mut Vec<Action>, outcome: Outcome) {
        self.end();
        out.push(Action::Done(outcome));
    }

    /// End the run with `Failed` in the step in force.
    pub fn fail(&mut self, out: &mut Vec<Action>, reason: Reason) {
        let c = self.ctx.clone();
        self.fail_at(out, reason, &c.step, c.address, c.key);
    }

    /// End the run with `Failed` in the named step.
    pub fn fail_at(
        &mut self,
        out: &mut Vec<Action>,
        reason: Reason,
        step: &str,
        address: Option<u32>,
        key: Option<String>,
    ) {
        self.end();
        out.push(Action::Failed(Failure {
            reason,
            step: step.to_string(),
            address,
            key,
        }));
    }

    fn end(&mut self) {
        self.done = true;
        self.framer = None;
        self.deadline = None;
    }
}

impl<T: Flow> Machine for T {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        let mut out = Vec::new();
        let c = self.core();
        if c.started || c.done {
            return out;
        }
        c.started = true;
        self.begin(now, &mut out);
        out
    }

    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let mut out = Vec::new();
        let c = self.core();
        if c.done || !c.started {
            return out;
        }
        let Some(framer) = c.framer.as_mut() else {
            return out;
        };
        match framer.push(bytes) {
            Err(_) => c.fail(&mut out, Reason::UnexpectedAnswer),
            Ok(frames) => {
                if let Some(first) = frames.into_iter().next() {
                    self.answer(first, now, &mut out);
                }
            }
        }
        out
    }

    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let mut out = Vec::new();
        let c = self.core();
        if c.done || !c.started {
            return out;
        }
        if c.deadline.is_some_and(|d| now >= d) {
            let partial = c.framer.as_ref().is_some_and(|f| f.pending_len() > 0);
            let reason = if partial {
                Reason::ShortAnswer
            } else {
                Reason::Timeout
            };
            c.fail(&mut out, reason);
        }
        out
    }

    fn disconnected(&mut self) -> Vec<Action> {
        let mut out = Vec::new();
        let c = self.core();
        if !c.done && c.started {
            c.fail(&mut out, Reason::Disconnected);
        }
        out
    }
}
