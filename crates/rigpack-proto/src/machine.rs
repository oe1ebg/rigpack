//! The [`Machine`] trait and what the two machine kinds share ([`Core`]).

use crate::action::{Action, Failure, Millis, Outcome, Reason, TransportSettings};
use crate::error::{ProtoError, Result};
use crate::events::Event;
use crate::framer::{framer_for, Framer};
use crate::plan::{FramingDef, Protocol};
use crate::purge::PurgeDecl;
use crate::timing::{self, Repeat, TimingDecl};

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
    /// Where the session core purges stray serial input around this run (schema 0.3.8). The default is none: the run
    /// has no purge point, and a purge never changes the frames the machine sends.
    fn purge(&self) -> Option<PurgeDecl> {
        None
    }
    /// The pause (schema 0.3.9) that the session core keeps between the last answer and the frame that the last call
    /// asked to send. The default is none. A pause only delays the frame; the machine has put it in the deadline.
    fn pause_before_send(&mut self) -> Millis {
        0
    }
    /// Takes the repeat that the last call asked for (schema 0.3.9): the session core drains the line for the window and
    /// waits the pause before it sends the repeated frame. The default is none. A repeated frame is gated like any other.
    fn take_repeat(&mut self) -> Option<Repeat> {
        None
    }
    /// Takes the unsolicited events (schema 0.3.28) that arrived since the last call, in arrival order. An event is never
    /// an answer, never a stray and never moves a deadline. The default is none.
    fn take_events(&mut self) -> Vec<Event> {
        Vec::new()
    }
    /// Takes the session bound that an answer the machine accepted announced since the last call, as `(bound, value)`
    /// (R10.22, ADR 0055). The session core narrows that bound of a read-path session to the smaller of the bound in
    /// force and the value, for the rest of that session. The pack's compiled code names the bound; the value comes
    /// only from an accepted answer. The default reports nothing.
    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        None
    }
    /// Where the machine is with the radio's mode (ADR 0033 WP14). The default is [`Mode::None`].
    fn mode(&self) -> Mode {
        Mode::None
    }
    /// The leave frame the session core sends once after a failure, an interrupt or a disconnect, when the mode is
    /// [`Mode::Entered`], when it is [`Mode::Entering`] and the enter frame was handed to the link (R10.23), or when it
    /// is [`Mode::Leaving`] or [`Mode::Left`] and the ending drops the machine's own leave frame unsent (R10.19). The
    /// core finds that frame by its bytes, so every call in a session returns the same bytes, those of the machine's
    /// own leave frame. The default is none.
    fn leave_frame(&self) -> Option<LeaveFrame> {
        None
    }
    /// Whether the bytes that arrived after the leave frame hold an answer that the pack's leave-answer check accepts.
    /// The default accepts nothing.
    fn accepts_leave_answer(&self, _bytes: &[u8]) -> bool {
        false
    }
    /// The subscribe and cancel frames of the protocol's declared subscriptions (schema 0.3.32, ADR 0040 WP-E2), in
    /// declaration order, for a session core that subscribes after the mode was entered and cancels before leave. The
    /// machine builds the bytes (the layouts are the pack's), so a machine that needs none keeps the default: none.
    /// Only the session core of a read run asks; a session that does not subscribe never sends them.
    fn subscriptions(&self) -> Vec<SubscriptionFrames> {
        Vec::new()
    }
    /// Whether `bytes`, heard after a subscribe or cancel frame of the step `step`, hold an answer that the pack accepts.
    /// The default accepts nothing.
    fn accepts_subscription_answer(&self, _step: &str, _bytes: &[u8]) -> bool {
        false
    }
    /// The total size the radio announced in its prepare answer, once the machine has taken it. A read-only query for
    /// the driver; it changes no frame, step, timeout or retry. The default is none.
    fn announced_size(&self) -> Option<usize> {
        None
    }
}

/// The frame of one step of a subscription: the bytes, the step and the declared wait for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StepFrame {
    /// The frame bytes. The session core hands them to the gate of its own path before they reach the transport.
    pub frame: Vec<u8>,
    /// The name of the step.
    pub step: String,
    /// The declared wait for the answer, in milliseconds.
    pub timeout_ms: Millis,
}

/// The subscribe and cancel frames of one declared event (schema 0.3.32).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubscriptionFrames {
    /// The id of the declared event.
    pub event: String,
    /// The frame that subscribes to the event.
    pub subscribe: StepFrame,
    /// The frame that cancels the subscription.
    pub cancel: StepFrame,
}

/// Where a machine is with the radio's mode (ADR 0033 WP14). The session core asks it after a session ended by an error,
/// an interrupt or a disconnect, to decide whether the declared leave frame is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The machine has no mode: nothing is ever left. The default.
    #[default]
    None,
    /// The machine has a mode and has not entered it (before the enter frame, or the enter was refused).
    NotEntered,
    /// The enter frame is out and its answer has not been taken: the radio may or may not be in its mode (R10.23). It
    /// ends as `Entered` (accepted answer) or `NotEntered` (a clear refusal, Nak). Any other ending leaves it here.
    Entering,
    /// The mode was entered and the machine has not sent its own leave frame.
    Entered,
    /// The machine is leaving by its own leave frame and has no accepted answer yet. Once the core handed that frame to
    /// the link, the driver sends no second one. While the frame is still unsent (a session that ends drops the rest of
    /// a batch), the core sends the declared leave frame once (R10.19).
    Leaving,
    /// The machine's own leave frame was answered. The same rule as for `Leaving` holds for an unsent frame.
    Left,
}

/// The leave frame of a machine that entered its mode: the frame, the step it belongs to and the wait for its answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaveFrame {
    /// The frame bytes. The session core hands them to the gate of its own path before they reach the transport.
    pub frame: Vec<u8>,
    /// The name of the leave step.
    pub step: String,
    /// The declared wait for the answer, in milliseconds.
    pub timeout_ms: Millis,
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
    /// The purge declaration of the sequence the machine runs (schema 0.3.8); none by default.
    fn purge_decl(&self) -> Option<PurgeDecl> {
        None
    }
    /// Whether a push or a poll that releases several frames hands every one of them to [`Flow::answer`] in order,
    /// until one of them makes the machine send or end (schema 0.3.16). A tolerant live machine skips a stray frame and
    /// needs the frames behind it; the default hands over the first only.
    fn all_frames(&self) -> bool {
        false
    }
    /// A run failed with `reason` at the step in force (schema 0.3.9). A machine that repeats the frame answers `true`
    /// after it has emitted the repeated `Send` and its `Wait`; the default does not repeat.
    fn retry_failure(&mut self, _reason: Reason, _now: Millis, _out: &mut Vec<Action>) -> bool {
        false
    }
    /// See [`Machine::mode`]; the default is no mode.
    fn mode(&self) -> Mode {
        Mode::None
    }
    /// See [`Machine::leave_frame`]; the default is none.
    fn leave_frame(&self) -> Option<LeaveFrame> {
        None
    }
    /// See [`Machine::accepts_leave_answer`]; the default accepts nothing.
    fn accepts_leave_answer(&self, _bytes: &[u8]) -> bool {
        false
    }
    /// See [`Machine::subscriptions`]; the default is none.
    fn subscriptions(&self) -> Vec<SubscriptionFrames> {
        Vec::new()
    }
    /// See [`Machine::accepts_subscription_answer`]; the default accepts nothing.
    fn accepts_subscription_answer(&self, _step: &str, _bytes: &[u8]) -> bool {
        false
    }
    /// See [`Machine::announced_size`]; the default is none.
    fn announced_size(&self) -> Option<usize> {
        None
    }
}

/// The copies of the start answer a run accepts (schema 0.3.9).
#[derive(Debug, Default)]
struct StartCopies {
    limit: u32,
    seen: u32,
    answer: Option<Vec<u8>>,
    held: Vec<u8>,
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
    timing: Option<TimingDecl>,
    /// The line rate in force, for scaled deadlines.
    rate: u32,
    sent: bool,
    pause: Millis,
    repeat: Option<Repeat>,
    copies: StartCopies,
    /// The key of the framing of the answer in force.
    framing: String,
    events: Vec<Event>,
    /// The session bound that an accepted answer announced, not yet taken (R10.22).
    answer_bound: Option<(&'static str, u64)>,
}

impl Core {
    /// Report that an accepted answer announces `value` for the session bound `bound` (R10.22). The session core
    /// takes it through [`Machine::take_answer_bound`]. A second report of the same bound before the take keeps
    /// the smaller value, so two announcements in one receive never widen the bound; a report of another bound
    /// replaces the first.
    pub fn report_answer_bound(&mut self, bound: &'static str, value: u64) {
        self.answer_bound = match self.answer_bound {
            Some((name, old)) if name == bound => Some((bound, old.min(value))),
            _ => Some((bound, value)),
        };
    }

    /// Take the reported answer bound, once.
    pub fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.answer_bound.take()
    }

    /// A core for a protocol.
    pub fn new(protocol: Protocol) -> Core {
        let rate = protocol.transport.as_ref().map_or(0, |t| t.rate);
        Core {
            protocol,
            timing: None,
            rate,
            sent: false,
            pause: 0,
            repeat: None,
            copies: StartCopies::default(),
            framing: String::new(),
            events: Vec::new(),
            answer_bound: None,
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
    pub fn configure_rate(&mut self, out: &mut Vec<Action>, rate: u32) {
        self.rate = rate;
        if let Some(t) = &self.protocol.transport {
            out.push(Action::Configure(TransportSettings { rate, ..t.clone() }));
        }
    }

    /// Declare the timing of the sequence the machine runs (schema 0.3.9).
    pub fn set_timing(&mut self, timing: Option<TimingDecl>) {
        self.timing = timing;
    }

    /// Accept up to `limit` copies of the start answer once it is armed (schema 0.3.9).
    pub fn accept_start_copies(&mut self, limit: u32) {
        self.copies.limit = limit;
    }

    /// The start answer was accepted: copies of it are dropped until [`Core::disarm_start`].
    pub fn arm_start(&mut self, answer: Vec<u8>) {
        if self.copies.limit > 0 {
            self.copies.answer = Some(answer);
        }
    }

    /// The first answer of a later step was accepted: copies of the start answer are no longer dropped.
    pub fn disarm_start(&mut self) {
        self.copies.answer = None;
        self.copies.held.clear();
    }

    /// Drop the copies of the start answer at the front of `bytes`. `None`: one copy too many. A tail that is only
    /// the beginning of a copy is held back until the next bytes tell.
    fn drop_copies(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let c = &mut self.copies;
        let Some(answer) = c.answer.as_ref() else {
            return Some(bytes.to_vec());
        };
        let mut data = std::mem::take(&mut c.held);
        data.extend_from_slice(bytes);
        while data.starts_with(answer) {
            c.seen += 1;
            if c.seen > c.limit {
                return None;
            }
            data.drain(..answer.len());
        }
        if !data.is_empty() && answer.starts_with(&data) {
            c.held = data;
            return Some(Vec::new());
        }
        Some(data)
    }

    /// Set the unsolicited events aside (schema 0.3.28): a complete frame of the framing in force that matches a declared
    /// event goes to the event list with its arrival time; the other frames are returned. Nothing else changes, so the
    /// deadline in force stays.
    fn route_events(&mut self, frames: Vec<Vec<u8>>, now: Millis) -> Vec<Vec<u8>> {
        if self.protocol.events().is_empty() {
            return frames;
        }
        let mut rest = Vec::new();
        for frame in frames {
            let hit = self
                .protocol
                .events()
                .iter()
                .find(|e| e.matches(&self.framing, &frame))
                .map(|e| e.id.clone());
            match hit {
                Some(id) => self.events.push(Event { id, frame, at: now }),
                None => rest.push(frame),
            }
        }
        rest
    }

    /// Emit a `Send` and its `Wait`, and expect the answer of `step`.
    pub fn send(
        &mut self,
        out: &mut Vec<Action>,
        now: Millis,
        step: &Resolved,
        frame: Vec<u8>,
        at: (Option<u32>, Option<&str>),
    ) {
        self.send_delayed(out, now, step, frame, at, 0, None);
    }

    /// [`Core::send`] with the session core's delays (schema 0.3.9): `pause` before the frame, or a repeat (a drain
    /// and a pause) before it. The deadline starts after the delays. The first frame of a run waits `first_answer_ms`
    /// when the sequence declares it, and with `scale_timeouts` every deadline adds the time on the line.
    #[allow(clippy::too_many_arguments)]
    pub fn send_delayed(
        &mut self,
        out: &mut Vec<Action>,
        now: Millis,
        step: &Resolved,
        frame: Vec<u8>,
        at: (Option<u32>, Option<&str>),
        pause: Millis,
        repeat: Option<Repeat>,
    ) {
        self.framer = Some(framer_for(&step.framing));
        self.framing.clone_from(&step.framing.key);
        self.pause = pause;
        self.repeat = repeat;
        let delay =
            pause.saturating_add(repeat.map_or(0, |r| r.window_ms.saturating_add(r.pause_ms)));
        let mut wait = step.timeout_ms;
        if let Some(t) = self.timing {
            if !self.sent {
                wait = t.first_answer_ms.unwrap_or(wait);
            }
            if let (true, Some(settings)) = (t.scale_timeouts, &self.protocol.transport) {
                let bytes = frame.len() + timing::largest_answer(&step.framing.kind);
                wait = wait.saturating_add(timing::line_time_ms(settings, self.rate, bytes));
            }
        }
        self.sent = true;
        let deadline = now.saturating_add(delay).saturating_add(wait);
        self.deadline = Some(deadline);
        self.ctx = Context {
            step: step.key.clone(),
            address: at.0,
            key: at.1.map(str::to_string),
        };
        out.push(Action::Send(frame));
        out.push(Action::Wait(deadline));
    }

    /// Wait for a frame without sending one (the radio-started read, schema 0.3.10): the framer and the deadline of
    /// `step` apply, but the wait is `wait` milliseconds. A timeout is reported at `label`. Emits only a `Wait`.
    pub fn expect(
        &mut self,
        out: &mut Vec<Action>,
        now: Millis,
        step: &Resolved,
        wait: Millis,
        label: &str,
        address: Option<u32>,
    ) {
        self.framer = Some(framer_for(&step.framing));
        self.framing.clone_from(&step.framing.key);
        let deadline = now.saturating_add(wait);
        self.deadline = Some(deadline);
        self.ctx = Context {
            step: label.to_string(),
            address,
            key: None,
        };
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

    /// The failure reason of a framing error: a short frame at an idle gap is `short-answer`, a frame that verifies under no checksum coverage is `checksum`, any other is
    /// `unexpected-answer`.
    fn reason_of(e: &ProtoError) -> Reason {
        match e {
            ProtoError::ShortFrame { .. } => Reason::ShortAnswer,
            ProtoError::Checksum { .. } => Reason::Checksum,
            _ => Reason::UnexpectedAnswer,
        }
    }

    fn end(&mut self) {
        self.done = true;
        self.framer = None;
        self.deadline = None;
    }
}

/// Hand the released frames to the machine: the first one, or in order up to the first that makes it act.
trait AnswerFrames {
    fn answer_frames(&mut self, frames: Vec<Vec<u8>>, now: Millis, out: &mut Vec<Action>);
}

impl<T: Flow> AnswerFrames for T {
    fn answer_frames(&mut self, frames: Vec<Vec<u8>>, now: Millis, out: &mut Vec<Action>) {
        let all = self.all_frames();
        for frame in frames {
            self.answer(frame, now, out);
            if !all || !out.is_empty() {
                break;
            }
        }
    }
}

impl<T: Flow> Machine for T {
    fn mode(&self) -> Mode {
        Flow::mode(self)
    }

    fn leave_frame(&self) -> Option<LeaveFrame> {
        Flow::leave_frame(self)
    }

    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        Flow::accepts_leave_answer(self, bytes)
    }

    fn subscriptions(&self) -> Vec<SubscriptionFrames> {
        Flow::subscriptions(self)
    }

    fn accepts_subscription_answer(&self, step: &str, bytes: &[u8]) -> bool {
        Flow::accepts_subscription_answer(self, step, bytes)
    }

    fn announced_size(&self) -> Option<usize> {
        Flow::announced_size(self)
    }

    fn purge(&self) -> Option<PurgeDecl> {
        self.purge_decl()
    }

    fn pause_before_send(&mut self) -> Millis {
        self.core().pause
    }

    fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.core().events)
    }

    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.core().take_answer_bound()
    }

    fn take_repeat(&mut self) -> Option<Repeat> {
        self.core().repeat.take()
    }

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
        if c.framer.is_none() {
            return out;
        }
        let Some(bytes) = c.drop_copies(bytes) else {
            c.fail(&mut out, Reason::UnexpectedAnswer);
            return out;
        };
        if bytes.is_empty() && c.copies.answer.is_some() {
            return out;
        }
        let Some(framer) = c.framer.as_mut() else {
            return out;
        };
        let pushed = framer.push_at(&bytes, now);
        match pushed {
            Err(e) => {
                let reason = Core::reason_of(&e);
                if !self.retry_failure(reason, now, &mut out) {
                    self.core().fail(&mut out, reason);
                }
            }
            Ok(frames) => {
                let frames = self.core().route_events(frames, now);
                if frames.is_empty() {
                    let c = self.core();
                    let wake = c.framer.as_ref().and_then(|f| f.wake_at());
                    let deadline = c.deadline;
                    if let (Some(w), Some(d)) = (wake, deadline) {
                        out.push(Action::Wait(w.min(d)));
                    }
                } else {
                    self.answer_frames(frames, now, &mut out);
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
        let polled = match c.framer.as_mut() {
            Some(f) => f.poll(now),
            None => Ok(Vec::new()),
        };
        match polled {
            Err(e) => {
                let reason = Core::reason_of(&e);
                if !self.retry_failure(reason, now, &mut out) {
                    self.core().fail(&mut out, reason);
                }
                return out;
            }
            Ok(frames) => {
                let frames = self.core().route_events(frames, now);
                if !frames.is_empty() {
                    self.answer_frames(frames, now, &mut out);
                    return out;
                }
            }
        }
        let c = self.core();
        if c.deadline.is_some_and(|d| now >= d) {
            let partial = c.framer.as_ref().is_some_and(|f| f.pending_len() > 0);
            let reason = if c.framer.as_ref().is_some_and(|f| f.waiting_for_gap()) {
                Reason::UnexpectedAnswer
            } else if partial {
                Reason::ShortAnswer
            } else {
                Reason::Timeout
            };
            if !self.retry_failure(reason, now, &mut out) {
                self.core().fail(&mut out, reason);
            }
        } else if let (Some(w), Some(d)) = (c.framer.as_ref().and_then(|f| f.wake_at()), c.deadline)
        {
            out.push(Action::Wait(w.min(d)));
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
