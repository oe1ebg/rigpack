//! The read whose size comes from a prepare answer (schema 0.3.20, capability P41).
//!
//! * [`PreparedDecl`] is the `prepared_read` object of `protocol.json`: the prepare step, the declared wait for its
//!   answer, where the size sits in the answer, the limits of the size and the block step and size of the read.
//! * [`PreparedRead`] is the machine: it sends the declared connect frame (schema 1.3.0, once, after the optional `discard_ms` window), the declared enter frame (schema 1.1.0), the prepare frame, waits no longer than `wait_ms`, takes the total size
//!   from the answer, and only then sends block reads up to that size. A missing or late answer ends the run with
//!   `timeout` at the prepare step; a size outside the limits ends it with `unexpected-answer` at
//!   [`SIZE_SOURCE`]. In both cases no block read is sent. The size is never taken from a data block. A declared
//!   leave frame follows the last block, and a declared `block_retry` repeats a block read that failed with `timeout`,
//!   `short-answer` or `checksum`.

use serde::Deserialize;
use serde_json::Value;

use crate::action::{Action, Millis, Outcome, Reason};
use crate::diagnostic_read::{check_size_field, read_uint};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, LeaveFrame, Mode, Resolved};
use crate::plan::{ByteOrder, FramingDef, Protocol, StepDef};
use crate::timing::{check_block_retry, BlockReadRetry, Repeat};

/// The schema version that introduced `prepared_read`.
const SINCE: (u64, u64, u64) = (0, 3, 20);

/// The region name of every refusal of the declaration.
pub const REGION: &str = "prepared_read";

/// The step name of a failure of the size taken from the prepare answer.
pub const SIZE_SOURCE: &str = "prepared_read.size";

/// The schema version that introduced `enter_step`, `leave_step` and `block_retry`.
const MODE_SINCE: (u64, u64, u64) = (1, 1, 0);

/// The schema version that introduced `connect_step` and `discard_ms` (issue 492).
const CONNECT_SINCE: (u64, u64, u64) = (1, 3, 0);

/// The `prepared_read` object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct PreparedDecl {
    /// The step whose answer carries the size.
    pub prepare_step: String,
    /// The longest wait for the prepare answer, in milliseconds.
    pub wait_ms: Millis,
    /// Offset of the size in the body of the prepare answer.
    pub size_offset: usize,
    /// Width of the size: 1, 2 or 4.
    pub size_width: usize,
    /// Byte order of the size.
    pub size_byte_order: ByteOrder,
    /// The smallest size that is accepted.
    pub min_size: usize,
    /// The largest size that is accepted.
    pub max_size: usize,
    /// The step of a block read.
    pub block_step: String,
    /// The size of a block read, in bytes.
    pub block_size: usize,
    /// The step that enters the radio's mode before the prepare frame (schema 1.1.0); declared with `leave_step`.
    #[serde(default)]
    pub enter_step: Option<String>,
    /// The step that leaves the mode after the last block (schema 1.1.0); declared with `enter_step`.
    #[serde(default)]
    pub leave_step: Option<String>,
    /// The bounded repeat of one block read (schema 1.1.0), in the form of the `block_read` retry.
    #[serde(default)]
    pub block_retry: Option<BlockReadRetry>,
    /// The step that comes first, once, before the enter frame (schema 1.3.0).
    #[serde(default)]
    pub connect_step: Option<String>,
    /// The longest time, in milliseconds, in which received bytes are dropped before the first frame (schema 1.3.0).
    #[serde(default)]
    pub discard_ms: Option<Millis>,
}

fn bad(message: String) -> ProtoError {
    ProtoError::Spec {
        step: REGION.to_string(),
        message,
    }
}

/// The semantic checks of `prepared_read`, once.
pub(crate) fn check(
    v: &Value,
    steps: &[StepDef],
    framings: &[FramingDef],
) -> Result<Option<PreparedDecl>> {
    let Some(raw) = v.get("prepared_read") else {
        return Ok(None);
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(bad(
            "prepared_read needs a schema_version of 0.3.20 or above".to_string(),
        ));
    }
    let d: PreparedDecl = serde_json::from_value(raw.clone()).map_err(|e| bad(e.to_string()))?;
    if (d.connect_step.is_some() || d.discard_ms.is_some())
        && crate::link::version_of(v).is_some_and(|x| x < CONNECT_SINCE)
    {
        return Err(bad(
            "connect_step and discard_ms need a schema_version of 1.3.0 or above".to_string(),
        ));
    }
    let uses_mode = d.enter_step.is_some() || d.leave_step.is_some() || d.block_retry.is_some();
    if uses_mode && crate::link::version_of(v).is_some_and(|x| x < MODE_SINCE) {
        return Err(bad(
            "enter_step, leave_step and block_retry need a schema_version of 1.1.0 or above"
                .to_string(),
        ));
    }
    for s in [&d.prepare_step, &d.block_step]
        .into_iter()
        .chain(d.enter_step.iter())
        .chain(d.leave_step.iter())
        .chain(d.connect_step.iter())
    {
        if !steps.iter().any(|x| &x.key == s) {
            return Err(bad(format!("step {s:?} names no step")));
        }
    }
    if let Some(r) = &d.block_retry {
        check_block_retry(REGION, "block_retry", r)?;
    }
    if d.wait_ms == 0 {
        return Err(bad("wait_ms is 0".to_string()));
    }
    check_size_field(
        REGION,
        d.size_offset,
        d.size_width,
        &d.prepare_step,
        steps,
        framings,
    )?;
    if d.min_size == 0 || d.max_size == 0 || d.min_size > d.max_size {
        return Err(bad(format!(
            "min_size {} and max_size {} must be at least 1 with min_size not above max_size",
            d.min_size, d.max_size
        )));
    }
    if d.block_size == 0 {
        return Err(bad("block_size is 0".to_string()));
    }
    Ok(Some(d))
}

/// What the pack supplies in code.
pub trait PreparedHooks {
    /// The prepare frame.
    fn prepare_frame(&self) -> Vec<u8>;
    /// The body of the prepare answer (the declared size field sits in it).
    fn prepare_answer(&self, frame: &[u8]) -> std::result::Result<Vec<u8>, AnswerError>;
    /// The read of `length` bytes at `address`.
    fn block_frame(&self, address: u32, length: usize) -> Vec<u8>;
    /// The data of a block answer (`length` bytes).
    fn block_answer(
        &self,
        address: u32,
        length: usize,
        frame: &[u8],
    ) -> std::result::Result<Vec<u8>, AnswerError>;
    /// The frame of the connect step (declared `connect_step`). A pack that declares the step supplies it.
    fn connect_frame(&self) -> Option<Vec<u8>> {
        None
    }
    /// Check the answer of the connect frame.
    fn connect_answer(&self, _frame: &[u8]) -> std::result::Result<(), AnswerError> {
        Err(AnswerError::Unexpected)
    }
    /// The name of the session bound that the accepted prepare answer narrows (R10.22): the machine reports the
    /// size of the answer under it, and the session core narrows that bound of the read session to the size. The
    /// default names none, and the machine reports nothing.
    fn size_bound(&self) -> Option<&'static str> {
        None
    }
    /// The frame that enters the mode (declared `enter_step`). A pack that declares the step supplies it.
    fn enter_frame(&self) -> Option<Vec<u8>> {
        None
    }
    /// Check the answer of the enter frame.
    fn enter_answer(&self, _frame: &[u8]) -> std::result::Result<(), AnswerError> {
        Err(AnswerError::Unexpected)
    }
    /// The frame that leaves the mode (declared `leave_step`). A pack that declares the step supplies it.
    fn leave_frame(&self) -> Option<Vec<u8>> {
        None
    }
    /// Check the answer of the leave frame.
    fn leave_answer(&self, _frame: &[u8]) -> std::result::Result<(), AnswerError> {
        Err(AnswerError::Unexpected)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Connect,
    Enter,
    Prepare,
    Blocks,
    Leave,
}

/// The prepared read machine.
pub struct PreparedRead<H: PreparedHooks> {
    core: Core,
    hooks: H,
    decl: PreparedDecl,
    prepare: Resolved,
    block: Resolved,
    enter: Option<Resolved>,
    leave: Option<Resolved>,
    connect: Option<Resolved>,
    /// The drain window that is still to come before the first frame.
    discard: Option<Millis>,
    phase: Phase,
    mode: Mode,
    attempts: u32,
    deadline: Millis,
    total: Option<usize>,
    image: Vec<u8>,
}

impl<H: PreparedHooks> PreparedRead<H> {
    /// A prepared read over the protocol's `prepared_read` declaration.
    pub fn read(protocol: &Protocol, hooks: H) -> Result<PreparedRead<H>> {
        let decl = protocol
            .prepared_read()
            .ok_or_else(|| bad("the protocol declares no prepared read".to_string()))?
            .clone();
        let mut prepare = protocol.resolve(&decl.prepare_step)?;
        prepare.timeout_ms = decl.wait_ms;
        let enter = decl
            .enter_step
            .as_deref()
            .map(|k| protocol.resolve(k))
            .transpose()?;
        let leave = decl
            .leave_step
            .as_deref()
            .map(|k| protocol.resolve(k))
            .transpose()?;
        let connect = decl
            .connect_step
            .as_deref()
            .map(|k| protocol.resolve(k))
            .transpose()?;
        if connect.is_some() != hooks.connect_frame().is_some() {
            return Err(bad(
                "connect_step and the connect frame of the hooks must both be present or both be absent"
                    .to_string(),
            ));
        }
        let discard = decl.discard_ms;
        if (enter.is_some() && hooks.enter_frame().is_none())
            || (leave.is_some() && hooks.leave_frame().is_none())
        {
            return Err(bad(
                "enter_step and leave_step are declared, but the hooks supply no enter or leave frame".to_string(),
            ));
        }
        Ok(PreparedRead {
            core: Core::new(protocol.clone()),
            hooks,
            prepare,
            block: protocol.resolve(&decl.block_step)?,
            decl,
            phase: if connect.is_some() {
                Phase::Connect
            } else if enter.is_some() {
                Phase::Enter
            } else {
                Phase::Prepare
            },
            discard,
            mode: if enter.is_some() {
                Mode::NotEntered
            } else {
                Mode::None
            },
            enter,
            leave,
            connect,
            attempts: 0,
            deadline: 0,
            total: None,
            image: Vec::new(),
        })
    }

    fn next_block(&mut self, total: usize, now: Millis, out: &mut Vec<Action>) {
        let at = self.image.len();
        let length = self.decl.block_size.min(total - at);
        let f = self.hooks.block_frame(at as u32, length);
        self.core
            .send(out, now, &self.block, f, (Some(at as u32), None));
    }

    /// The drain of the discard window, once: it comes before the first frame of the run only.
    fn drain(&mut self) -> Option<Repeat> {
        self.discard.take().map(|window_ms| Repeat {
            window_ms,
            pause_ms: 0,
        })
    }

    /// The prepare frame; its wait starts now, after the window when the prepare frame is the first.
    fn send_prepare(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.phase = Phase::Prepare;
        let drain = self.drain();
        let window = drain.map_or(0, |r| r.window_ms);
        self.deadline = now.saturating_add(window).saturating_add(self.decl.wait_ms);
        let f = self.hooks.prepare_frame();
        self.core
            .send_delayed(out, now, &self.prepare, f, (None, None), 0, drain);
    }

    /// The enter frame when one is declared, else the prepare frame.
    fn send_enter_or_prepare(&mut self, now: Millis, out: &mut Vec<Action>) {
        match (self.enter.clone(), self.hooks.enter_frame()) {
            (Some(enter), Some(f)) => {
                // from the batch with the enter frame until its answer: the radio may be in its mode (R10.23)
                self.phase = Phase::Enter;
                self.mode = Mode::Entering;
                let drain = self.drain();
                self.core
                    .send_delayed(out, now, &enter, f, (None, None), 0, drain);
            }
            _ => self.send_prepare(now, out),
        }
    }

    /// Repeat the block in force (schema 1.1.0): only after a timeout, a short answer or a checksum error, and only
    /// while the block has repeats left. The enter, prepare and leave steps are never repeated.
    fn repeat_block(&mut self, reason: Reason, now: Millis, out: &mut Vec<Action>) -> bool {
        let (Phase::Blocks, Some(r), Some(total)) = (self.phase, self.decl.block_retry, self.total)
        else {
            return false;
        };
        let retryable = matches!(
            reason,
            Reason::Timeout | Reason::ShortAnswer | Reason::Checksum
        );
        if !retryable || self.attempts >= r.limit {
            return false;
        }
        self.attempts += 1;
        let at = self.image.len();
        let length = self.decl.block_size.min(total - at);
        let f = self.hooks.block_frame(at as u32, length);
        let repeat = Repeat {
            window_ms: r.window_ms,
            pause_ms: r.pause_ms.unwrap_or(0),
        };
        self.core.send_delayed(
            out,
            now,
            &self.block,
            f,
            (Some(at as u32), None),
            0,
            Some(repeat),
        );
        true
    }

    fn blocks(&self, total: usize) -> usize {
        total.div_ceil(self.decl.block_size)
    }
}

impl<H: PreparedHooks> Flow for PreparedRead<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn retry_failure(&mut self, reason: Reason, now: Millis, out: &mut Vec<Action>) -> bool {
        self.repeat_block(reason, now, out)
    }

    fn mode(&self) -> Mode {
        self.mode
    }

    fn leave_frame(&self) -> Option<LeaveFrame> {
        let leave = self.leave.as_ref()?;
        Some(LeaveFrame {
            frame: self.hooks.leave_frame()?,
            step: leave.key.clone(),
            timeout_ms: leave.timeout_ms,
        })
    }

    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        self.leave.is_some() && self.hooks.leave_answer(bytes).is_ok()
    }

    fn announced_size(&self) -> Option<usize> {
        self.total
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        match (self.connect.clone(), self.hooks.connect_frame()) {
            (Some(connect), Some(f)) => {
                // the connect step runs outside the mode: a failure here sends no enter and no leave frame
                let drain = self.drain();
                self.core
                    .send_delayed(out, now, &connect, f, (None, None), 0, drain);
            }
            // a declared connect step is never skipped: a hook that gave the frame at the build and gives none now
            // ends the run before any frame; the driver reports it as a pack error at `prepared_read`
            (Some(_), None) => self
                .core
                .fail_at(out, Reason::UnexpectedAnswer, REGION, None, None),
            _ => self.send_enter_or_prepare(now, out),
        }
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        match self.phase {
            Phase::Connect => {
                if let Err(e) = self.hooks.connect_answer(&frame) {
                    self.core.fail(out, Reason::from(e));
                    return;
                }
                // a progress point before the next frame: an interrupt that came while the connect answer was awaited
                // ends the run here, and no enter or prepare frame follows the connect frame
                if let Some(connect) = &self.connect {
                    out.push(Action::Progress {
                        step: connect.key.clone(),
                        done: 1,
                        total: 1,
                    });
                }
                self.send_enter_or_prepare(now, out);
            }
            Phase::Enter => {
                if let Err(e) = self.hooks.enter_answer(&frame) {
                    // only a Nak is a clear refusal; any other answer error leaves the mode uncertain
                    if e == AnswerError::Nak {
                        self.mode = Mode::NotEntered;
                    }
                    self.core.fail(out, Reason::from(e));
                    return;
                }
                self.mode = Mode::Entered;
                self.send_prepare(now, out);
            }
            Phase::Prepare => self.prepare_answered(&frame, now, out),
            Phase::Blocks => self.block_answered(&frame, now, out),
            Phase::Leave => {
                if let Err(e) = self.hooks.leave_answer(&frame) {
                    self.core.fail(out, Reason::from(e));
                    return;
                }
                self.mode = Mode::Left;
                let img = std::mem::take(&mut self.image);
                self.core.finish(out, Outcome::Image(img));
            }
        }
    }
}

impl<H: PreparedHooks> PreparedRead<H> {
    fn prepare_answered(&mut self, frame: &[u8], now: Millis, out: &mut Vec<Action>) {
        if now > self.deadline {
            self.core.fail(out, Reason::Timeout);
            return;
        }
        let body = match self.hooks.prepare_answer(frame) {
            Ok(b) => b,
            Err(e) => {
                self.core.fail(out, Reason::from(e));
                return;
            }
        };
        let size = read_uint(
            &body,
            self.decl.size_offset,
            self.decl.size_width,
            self.decl.size_byte_order,
        );
        let Some(size) =
            size.filter(|&n| n >= self.decl.min_size as u64 && n <= self.decl.max_size as u64)
        else {
            let shown = size.map_or_else(|| "missing".to_string(), |n| n.to_string());
            self.core.fail_at(
                out,
                Reason::UnexpectedAnswer,
                SIZE_SOURCE,
                None,
                Some(format!(
                    "size {shown} outside {} to {}",
                    self.decl.min_size, self.decl.max_size
                )),
            );
            return;
        };
        let total = size as usize;
        self.total = Some(total);
        if let Some(bound) = self.hooks.size_bound() {
            self.core.report_answer_bound(bound, size);
        }
        self.phase = Phase::Blocks;
        out.push(Action::Progress {
            step: self.block.key.clone(),
            done: 0,
            total: self.blocks(total),
        });
        self.next_block(total, now, out);
    }

    fn block_answered(&mut self, frame: &[u8], now: Millis, out: &mut Vec<Action>) {
        let Some(total) = self.total else {
            return;
        };
        let at = self.image.len();
        let length = self.decl.block_size.min(total - at);
        match self.hooks.block_answer(at as u32, length, frame) {
            Ok(d) if d.len() == length => self.image.extend_from_slice(&d),
            Ok(_) => {
                self.core.fail(out, Reason::UnexpectedAnswer);
                return;
            }
            Err(e) => {
                let reason = Reason::from(e);
                if !self.repeat_block(reason, now, out) {
                    self.core.fail(out, reason);
                }
                return;
            }
        }
        self.attempts = 0;
        let progress = Action::Progress {
            step: self.block.key.clone(),
            done: self.image.len().div_ceil(self.decl.block_size),
            total: self.blocks(total),
        };
        if self.image.len() < total {
            out.push(progress);
            self.next_block(total, now, out);
            return;
        }
        match (&self.leave, self.hooks.leave_frame()) {
            (Some(leave), Some(f)) => {
                self.phase = Phase::Leave;
                self.mode = Mode::Leaving;
                // the leave frame goes first: an interrupt at the progress then finds it sent, and the session core
                // sends no second one (R10.19)
                self.core.send(out, now, leave, f, (None, None));
                out.push(progress);
            }
            _ => {
                out.push(progress);
                let img = std::mem::take(&mut self.image);
                self.core.finish(out, Outcome::Image(img));
            }
        }
    }
}
