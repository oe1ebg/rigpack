//! The read whose size comes from a prepare answer (schema 0.3.20, capability P41).
//!
//! * [`PreparedDecl`] is the `prepared_read` object of `protocol.json`: the prepare step, the declared wait for its
//!   answer, where the size sits in the answer, the limits of the size and the block step and size of the read.
//! * [`PreparedRead`] is the machine: it sends the prepare frame, waits no longer than `wait_ms`, takes the total size
//!   from the answer, and only then sends block reads up to that size. A missing or late answer ends the run with
//!   `timeout` at the prepare step; a size outside the limits ends it with `unexpected-answer` at
//!   [`SIZE_SOURCE`]. In both cases no block read is sent. The size is never taken from a data block.

use serde::Deserialize;
use serde_json::Value;

use crate::action::{Action, Millis, Outcome, Reason};
use crate::diagnostic_read::{check_size_field, read_uint};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{ByteOrder, FramingDef, Protocol, StepDef};

/// The schema version that introduced `prepared_read`.
const SINCE: (u64, u64, u64) = (0, 3, 20);

/// The region name of every refusal of the declaration.
pub const REGION: &str = "prepared_read";

/// The step name of a failure of the size taken from the prepare answer.
pub const SIZE_SOURCE: &str = "prepared_read.size";

/// The members of schema 1.1.0 that the schema admits and the machine does not run yet (issue 474).
const NOT_RUN: [&str; 3] = ["enter_step", "leave_step", "block_retry"];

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
    // reading without a declared mode or retry would be a silent misreading of the pack
    if let Some(member) = NOT_RUN.into_iter().find(|m| raw.get(m).is_some()) {
        return Err(bad(format!(
            "{member} is declared, but this kit does not run enter_step, leave_step or block_retry yet (issue 474)"
        )));
    }
    let d: PreparedDecl = serde_json::from_value(raw.clone()).map_err(|e| bad(e.to_string()))?;
    for s in [&d.prepare_step, &d.block_step] {
        if !steps.iter().any(|x| &x.key == s) {
            return Err(bad(format!("step {s:?} names no step")));
        }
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
}

/// The prepared read machine.
pub struct PreparedRead<H: PreparedHooks> {
    core: Core,
    hooks: H,
    decl: PreparedDecl,
    prepare: Resolved,
    block: Resolved,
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
        Ok(PreparedRead {
            core: Core::new(protocol.clone()),
            hooks,
            prepare,
            block: protocol.resolve(&decl.block_step)?,
            decl,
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

    fn blocks(&self, total: usize) -> usize {
        total.div_ceil(self.decl.block_size)
    }
}

impl<H: PreparedHooks> Flow for PreparedRead<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        self.deadline = now.saturating_add(self.decl.wait_ms);
        let f = self.hooks.prepare_frame();
        self.core.send(out, now, &self.prepare, f, (None, None));
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let Some(total) = self.total else {
            if now > self.deadline {
                self.core.fail(out, Reason::Timeout);
                return;
            }
            let body = match self.hooks.prepare_answer(&frame) {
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
            out.push(Action::Progress {
                step: self.block.key.clone(),
                done: 0,
                total: self.blocks(total),
            });
            self.next_block(total, now, out);
            return;
        };
        let at = self.image.len();
        let length = self.decl.block_size.min(total - at);
        match self.hooks.block_answer(at as u32, length, &frame) {
            Ok(d) if d.len() == length => self.image.extend_from_slice(&d),
            Ok(_) => {
                self.core.fail(out, Reason::UnexpectedAnswer);
                return;
            }
            Err(e) => {
                self.core.fail(out, Reason::from(e));
                return;
            }
        }
        out.push(Action::Progress {
            step: self.block.key.clone(),
            done: self.image.len().div_ceil(self.decl.block_size),
            total: self.blocks(total),
        });
        if self.image.len() < total {
            self.next_block(total, now, out);
        } else {
            let img = std::mem::take(&mut self.image);
            self.core.finish(out, Outcome::Image(img));
        }
    }
}
