//! The diagnostic read (schema 0.3.20, capability P40): a mode of its own, a query for the size of a numbered region,
//! and chunked reads of that region.
//!
//! * [`DiagnosticDecl`] is the `diagnostic_read` object of `protocol.json`: the enter, size, read and leave steps, where
//!   the size sits in the size answer, the chunk size and the numbered regions with their largest sizes.
//! * [`DiagnosticRead`] is the machine: enter, size query, the chunk reads, leave, and `Done(Image(region bytes))`. A
//!   size above the region's maximum, or of 0, ends the run with `unexpected-answer` before any chunk read is sent.
//!   The machine never emits `SaveBackup`: the driver saves the blob apart from image backups.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{ByteOrder, Protocol, StepDef};

/// The schema version that introduced `diagnostic_read`.
const SINCE: (u64, u64, u64) = (0, 3, 20);

/// The region name of every refusal of the declaration.
pub const REGION: &str = "diagnostic_read";

/// One numbered region of the diagnostic read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct DiagnosticRegion {
    /// The region number.
    pub number: u32,
    /// The largest size the radio may report for the region, in bytes.
    pub max_size: usize,
}

/// The `diagnostic_read` object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct DiagnosticDecl {
    /// The step that enters the diagnostic mode.
    pub enter_step: String,
    /// The step that asks for the size of a region.
    pub size_step: String,
    /// Offset of the size in the body of the size answer.
    pub size_offset: usize,
    /// Width of the size: 1, 2 or 4.
    pub size_width: usize,
    /// Byte order of the size.
    pub size_byte_order: ByteOrder,
    /// The step of a chunk read.
    pub read_step: String,
    /// The size of a chunk, in bytes.
    pub chunk_size: usize,
    /// The step that leaves the diagnostic mode.
    pub leave_step: String,
    /// The numbered regions.
    pub regions: Vec<DiagnosticRegion>,
}

impl DiagnosticDecl {
    /// The region with this number, when declared.
    pub fn region(&self, number: u32) -> Option<&DiagnosticRegion> {
        self.regions.iter().find(|r| r.number == number)
    }
}

fn bad(message: String) -> ProtoError {
    ProtoError::Spec {
        step: REGION.to_string(),
        message,
    }
}

/// The unsigned value of `width` bytes at `offset` of `body`, or `None` when the field ends outside it.
pub(crate) fn read_uint(body: &[u8], offset: usize, width: usize, order: ByteOrder) -> Option<u64> {
    let raw = body.get(offset..offset.checked_add(width)?)?;
    Some(match order {
        ByteOrder::Be => raw.iter().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
        ByteOrder::Le => raw.iter().rev().fold(0u64, |a, &b| (a << 8) | u64::from(b)),
    })
}

/// The checks every size field of a declaration shares: the width and the end inside the largest answer of the step.
pub(crate) fn check_size_field(
    region: &str,
    offset: usize,
    width: usize,
    step: &str,
    protocol_steps: &[StepDef],
    framings: &[crate::plan::FramingDef],
) -> Result<()> {
    let err = |m: String| ProtoError::Spec {
        step: region.to_string(),
        message: m,
    };
    if !matches!(width, 1 | 2 | 4) {
        return Err(err(format!("size width {width} must be 1, 2 or 4")));
    }
    let Some(s) = protocol_steps.iter().find(|s| s.key == step) else {
        return Err(err(format!("step {step:?} names no step")));
    };
    if let Some(f) = framings.iter().find(|f| f.key == s.framing) {
        let largest = crate::timing::largest_answer(&f.kind);
        if offset + width > largest {
            return Err(err(format!(
                "the size field (offset {offset}, width {width}) does not end inside the answer of step {step:?} (at most {largest} bytes)"
            )));
        }
    }
    Ok(())
}

/// The semantic checks of `diagnostic_read`, once.
pub(crate) fn check(
    v: &Value,
    steps: &[StepDef],
    framings: &[crate::plan::FramingDef],
) -> Result<Option<DiagnosticDecl>> {
    let Some(raw) = v.get("diagnostic_read") else {
        return Ok(None);
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(bad(
            "diagnostic_read needs a schema_version of 0.3.20 or above".to_string(),
        ));
    }
    let d: DiagnosticDecl = serde_json::from_value(raw.clone()).map_err(|e| bad(e.to_string()))?;
    for s in [&d.enter_step, &d.size_step, &d.read_step, &d.leave_step] {
        if !steps.iter().any(|x| &x.key == s) {
            return Err(bad(format!("step {s:?} names no step")));
        }
    }
    check_size_field(
        REGION,
        d.size_offset,
        d.size_width,
        &d.size_step,
        steps,
        framings,
    )?;
    let mut seen = BTreeSet::new();
    for r in &d.regions {
        if !seen.insert(r.number) {
            return Err(bad(format!("region number {} is declared twice", r.number)));
        }
        if r.max_size == 0 {
            return Err(bad(format!("region {} has a max_size of 0", r.number)));
        }
    }
    let largest = d.regions.iter().map(|r| r.max_size).max().unwrap_or(0);
    if d.chunk_size == 0 || d.chunk_size > largest {
        return Err(bad(format!(
            "chunk_size {} must be from 1 to the largest region size {largest}",
            d.chunk_size
        )));
    }
    Ok(Some(d))
}

/// What the pack supplies in code: the frames and the checks of the answers.
pub trait DiagnosticHooks {
    /// The frame that enters the diagnostic mode.
    fn enter_frame(&self) -> Vec<u8>;
    /// Check the answer of the enter frame.
    fn enter_answer(&self, frame: &[u8]) -> std::result::Result<(), AnswerError>;
    /// The size query of a region.
    fn size_frame(&self, region: u32) -> Vec<u8>;
    /// The body of a size answer (the declared size field sits in it).
    fn size_answer(&self, frame: &[u8]) -> std::result::Result<Vec<u8>, AnswerError>;
    /// The chunk read of `length` bytes at `offset` of a region.
    fn chunk_frame(&self, region: u32, offset: usize, length: usize) -> Vec<u8>;
    /// The data of a chunk answer (`length` bytes).
    fn chunk_answer(
        &self,
        frame: &[u8],
        offset: usize,
        length: usize,
    ) -> std::result::Result<Vec<u8>, AnswerError>;
    /// The frame that leaves the diagnostic mode.
    fn leave_frame(&self) -> Vec<u8>;
    /// Check the answer of the leave frame.
    fn leave_answer(&self, frame: &[u8]) -> std::result::Result<(), AnswerError>;
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Enter,
    Size,
    Chunk,
    Leave,
}

/// The diagnostic read machine.
pub struct DiagnosticRead<H: DiagnosticHooks> {
    core: Core,
    hooks: H,
    decl: DiagnosticDecl,
    max: usize,
    region: u32,
    phase: Phase,
    enter: Resolved,
    size: Resolved,
    read: Resolved,
    leave: Resolved,
    total: usize,
    blob: Vec<u8>,
}

impl<H: DiagnosticHooks> DiagnosticRead<H> {
    /// A read of `region`. A region the protocol does not declare, or a protocol without the declaration, is a spec
    /// error.
    pub fn read(protocol: &Protocol, region: u32, hooks: H) -> Result<DiagnosticRead<H>> {
        let decl = protocol
            .diagnostic_read()
            .ok_or_else(|| bad("the protocol declares no diagnostic read".to_string()))?
            .clone();
        let max = decl
            .region(region)
            .ok_or_else(|| bad(format!("region {region} is not declared")))?
            .max_size;
        Ok(DiagnosticRead {
            core: Core::new(protocol.clone()),
            hooks,
            max,
            region,
            phase: Phase::Enter,
            enter: protocol.resolve(&decl.enter_step)?,
            size: protocol.resolve(&decl.size_step)?,
            read: protocol.resolve(&decl.read_step)?,
            leave: protocol.resolve(&decl.leave_step)?,
            decl,
            total: 0,
            blob: Vec::new(),
        })
    }

    fn chunks(&self) -> usize {
        self.total.div_ceil(self.decl.chunk_size)
    }

    fn next_chunk(&mut self, now: Millis, out: &mut Vec<Action>) {
        let offset = self.blob.len();
        let length = self.decl.chunk_size.min(self.total - offset);
        let f = self.hooks.chunk_frame(self.region, offset, length);
        self.core
            .send(out, now, &self.read, f, (Some(offset as u32), None));
    }
}

impl<H: DiagnosticHooks> Flow for DiagnosticRead<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        let f = self.hooks.enter_frame();
        self.core.send(out, now, &self.enter, f, (None, None));
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        match self.phase {
            Phase::Enter => {
                if let Err(e) = self.hooks.enter_answer(&frame) {
                    self.core.fail(out, Reason::from(e));
                    return;
                }
                self.phase = Phase::Size;
                let f = self.hooks.size_frame(self.region);
                self.core.send(out, now, &self.size, f, (None, None));
            }
            Phase::Size => {
                let body = match self.hooks.size_answer(&frame) {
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
                let Some(size) = size.filter(|&n| n >= 1 && n <= self.max as u64) else {
                    let shown = size.map_or_else(|| "missing".to_string(), |n| n.to_string());
                    self.core.fail_at(
                        out,
                        Reason::UnexpectedAnswer,
                        REGION,
                        None,
                        Some(format!(
                            "size {shown} of region {} (1 to {})",
                            self.region, self.max
                        )),
                    );
                    return;
                };
                self.total = size as usize;
                self.phase = Phase::Chunk;
                out.push(Action::Progress {
                    step: self.read.key.clone(),
                    done: 0,
                    total: self.chunks(),
                });
                self.next_chunk(now, out);
            }
            Phase::Chunk => {
                let offset = self.blob.len();
                let length = self.decl.chunk_size.min(self.total - offset);
                match self.hooks.chunk_answer(&frame, offset, length) {
                    Ok(d) if d.len() == length => self.blob.extend_from_slice(&d),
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
                    step: self.read.key.clone(),
                    done: self.blob.len().div_ceil(self.decl.chunk_size),
                    total: self.chunks(),
                });
                if self.blob.len() < self.total {
                    self.next_chunk(now, out);
                } else {
                    self.phase = Phase::Leave;
                    let f = self.hooks.leave_frame();
                    self.core.send(out, now, &self.leave, f, (None, None));
                }
            }
            Phase::Leave => {
                if let Err(e) = self.hooks.leave_answer(&frame) {
                    self.core.fail(out, Reason::from(e));
                    return;
                }
                let blob = std::mem::take(&mut self.blob);
                self.core.finish(out, Outcome::Image(blob));
            }
        }
    }
}
