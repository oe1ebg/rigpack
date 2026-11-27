//! The block-clone machine: read or write a whole image block by block, driven by the block plan of the pack's
//! `protocol.json` and by the pack's [`BlockHooks`].
//!
//! * Read: `ident`, every read block in plan order (a `Progress` after each), `Done(Image)`.
//! * Write: `ident`, a full backup read that ends in `SaveBackup(image)`, every write block in plan order with an
//!   answer after each (with `partial_write` in the plan, only the blocks where the image differs from the backup,
//!   see [`BlockPlan::write_blocks`]), the end frame when the sequence has an `end` step and the hooks have a frame, `Done`. The
//!   image is an [`ApprovedImage`] of the write policy; a backup block that differs from the backup the image was
//!   approved against ends the run with `unexpected-answer` at that block, before any write frame.
//!
//! * Rate change (schema 0.3.2): a read or write sequence may have the step of the spec's `rate_change` object after
//!   `ident`. The machine then sends the hooks' request for the new rate and waits with that step's timeout; after an
//!   accepted answer its next batch starts with `Configure` (the spec's serial settings with the new rate), before the
//!   `Send` of the first block. A refused or missing answer ends the run with the usual reasons.
//! * Probe ([`BlockClone::probe`]): only the `ident` of a sequence, no `Configure`; an accepted ident ends the run
//!   with `Done(Completed)`. A rate search runs it once per attempt on a line it has configured itself.
//!
//! The step names are `ident`, `read_block`, `write_block` and `end` (and the spec's rate-change step); their framings
//! and timeouts are the spec's.

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{Block, BlockPlan, Protocol, SequenceKind};
use crate::purge::PurgeDecl;
use crate::timing::{BlockReadRetry, Repeat, TimingDecl};
use crate::write_policy::ApprovedImage;

/// What the pack supplies in code: frames and answer checks.
pub trait BlockHooks {
    /// The ident request.
    fn ident_request(&self) -> Vec<u8>;
    /// Check the ident answer (model, firmware).
    fn check_ident(&self, answer: &[u8]) -> std::result::Result<(), AnswerError>;
    /// The request that reads `block`.
    fn read_request(&self, block: &Block) -> Vec<u8>;
    /// Check the answer to a block read and return its data (`block.length` bytes).
    fn read_answer(
        &self,
        block: &Block,
        answer: &[u8],
    ) -> std::result::Result<Vec<u8>, AnswerError>;
    /// The frame that writes `data` to `block`.
    fn write_frame(&self, block: &Block, data: &[u8]) -> Vec<u8>;
    /// Check the ack of a block write.
    fn check_write_ack(&self, block: &Block, answer: &[u8])
        -> std::result::Result<(), AnswerError>;
    /// The optional end frame of a write.
    fn end_frame(&self) -> Option<Vec<u8>> {
        None
    }
    /// Check the answer to the end frame.
    fn check_end(&self, _answer: &[u8]) -> std::result::Result<(), AnswerError> {
        Ok(())
    }
    /// The request that asks the radio for the line rate `rate` (schema 0.3.2). `None`: the pack has none, and a
    /// sequence with the rate-change step cannot be built.
    fn rate_change_request(&self, _rate: u32) -> Option<Vec<u8>> {
        None
    }
    /// Check the answer to the rate-change request.
    fn check_rate_change(&self, _answer: &[u8]) -> std::result::Result<(), AnswerError> {
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ident,
    RateChange,
    Read(usize),
    Backup(usize),
    Write(usize),
    End,
}

/// The block-clone machine.
pub struct BlockClone<H: BlockHooks> {
    core: Core,
    hooks: H,
    plan: BlockPlan,
    /// The blocks a write run sends (the plan's write blocks, or only the changed ones: P8).
    write_blocks: Vec<Block>,
    write_image: Option<ApprovedImage>,
    image: Vec<u8>,
    phase: Phase,
    ident: Resolved,
    /// The read step (a probe never reads: its ident step stands in).
    read: Resolved,
    write: Option<Resolved>,
    end: Option<Resolved>,
    /// The rate-change step, its request and the new rate.
    rate: Option<(Resolved, Vec<u8>, u32)>,
    probe: bool,
    /// The purge declaration of the sequence (schema 0.3.8).
    purge: Option<PurgeDecl>,
    /// The timing of the sequence (schema 0.3.9).
    timing: Option<TimingDecl>,
    /// The block-read retry: a read run only, never a write run, a backup read or a probe.
    retry: Option<BlockReadRetry>,
    /// The repeats the block in force has used.
    attempts: u32,
}

/// What a run does.
enum Mode {
    Read,
    Write(ApprovedImage),
    Probe,
}

impl<H: BlockHooks> BlockClone<H> {
    /// A read run of the sequence `sequence` (a `block_clone` sequence with the steps `ident` and `read_block`).
    pub fn read(protocol: &Protocol, sequence: &str, hooks: H) -> Result<BlockClone<H>> {
        BlockClone::build(protocol, sequence, hooks, Mode::Read)
    }

    /// A probe run of the sequence `sequence`: only its `ident` step, no `Configure` (the caller has set the line).
    /// An accepted ident answer ends the run with `Done(Completed)`.
    pub fn probe(protocol: &Protocol, sequence: &str, hooks: H) -> Result<BlockClone<H>> {
        BlockClone::build(protocol, sequence, hooks, Mode::Probe)
    }

    /// A write run of an image the write policy approved ([`crate::ImagePolicy::approve`]); there is no write of
    /// plain bytes. An image of the wrong size does not fail here: the run ends with `image-size` before anything is
    /// sent. The sequence needs `ident`, `read_block` (the backup) and `write_block`; `end` is optional.
    pub fn write(
        protocol: &Protocol,
        sequence: &str,
        hooks: H,
        image: ApprovedImage,
    ) -> Result<BlockClone<H>> {
        BlockClone::build(protocol, sequence, hooks, Mode::Write(image))
    }

    fn build(protocol: &Protocol, sequence: &str, hooks: H, mode: Mode) -> Result<BlockClone<H>> {
        let seq = protocol.sequence(sequence, SequenceKind::BlockClone)?;
        let has = |s: &str| seq.steps.iter().any(|x| x == s);
        let need = |s: &str| -> Result<Resolved> {
            if has(s) {
                protocol.resolve(s)
            } else {
                Err(ProtoError::Spec {
                    step: sequence.to_string(),
                    message: format!("the sequence has no step {s:?}"),
                })
            }
        };
        let ident = need("ident")?;
        let (probe, write_image) = match mode {
            Mode::Probe => {
                let mut core = Core::new(protocol.clone());
                core.set_timing(seq.timing);
                return Ok(BlockClone {
                    core,
                    hooks,
                    plan: BlockPlan {
                        image_size: 0,
                        read: Vec::new(),
                        write: Vec::new(),
                        partial_write: false,
                        growth: None,
                    },
                    write_blocks: Vec::new(),
                    write_image: None,
                    image: Vec::new(),
                    phase: Phase::Ident,
                    read: ident.clone(),
                    ident,
                    write: None,
                    end: None,
                    rate: None,
                    probe: true,
                    purge: None,
                    timing: seq.timing,
                    retry: None,
                    attempts: 0,
                });
            }
            Mode::Read => (false, None),
            Mode::Write(image) => (false, Some(image)),
        };
        let plan = protocol.block_plan()?.clone();
        let rate = match &protocol.rate_change {
            Some(c) if has(&c.step) => Some(Self::rate_step(protocol, sequence, &hooks, c)?),
            _ => None,
        };
        let write = match write_image {
            Some(_) => Some(need("write_block")?),
            None => None,
        };
        let write_blocks = write_image
            .as_ref()
            .map_or_else(Vec::new, |w| plan.write_blocks(w));
        let mut core = Core::new(protocol.clone());
        core.set_timing(seq.timing);
        if let Some(c) = seq.retry.and_then(|r| r.repeated_start) {
            core.accept_start_copies(c.limit);
        }
        let retry = match (&write_image, seq.retry) {
            (None, Some(r)) => r.block_read,
            _ => None,
        };
        Ok(BlockClone {
            core,
            image: vec![0; plan.image_size],
            write_blocks,
            plan,
            write_image,
            phase: Phase::Ident,
            ident,
            read: need("read_block")?,
            write,
            end: if has("end") {
                Some(protocol.resolve("end")?)
            } else {
                None
            },
            rate,
            hooks,
            probe,
            purge: seq.purge,
            timing: seq.timing,
            retry,
            attempts: 0,
        })
    }

    /// The rate-change step of a sequence: its resolved step, the hooks' request for the new rate, and the rate. It
    /// needs a serial transport and a request from the hooks.
    fn rate_step(
        protocol: &Protocol,
        sequence: &str,
        hooks: &H,
        change: &crate::plan::RateChange,
    ) -> Result<(Resolved, Vec<u8>, u32)> {
        let refuse = |message: String| ProtoError::Spec {
            step: sequence.to_string(),
            message,
        };
        if protocol.transport.is_none() {
            return Err(refuse(format!(
                "the step {:?} needs a serial transport",
                change.step
            )));
        }
        let request = hooks.rate_change_request(change.rate).ok_or_else(|| {
            refuse(format!(
                "the hooks have no request for the step {:?}",
                change.step
            ))
        })?;
        Ok((protocol.resolve(&change.step)?, request, change.rate))
    }

    fn progress(out: &mut Vec<Action>, step: &str, done: usize, total: usize) {
        out.push(Action::Progress {
            step: step.to_string(),
            done,
            total,
        });
    }

    fn enter(&mut self, phase: Phase, now: Millis, out: &mut Vec<Action>) {
        self.phase = phase;
        match phase {
            Phase::Ident => {
                let f = self.hooks.ident_request();
                self.core.send(out, now, &self.ident, f, (None, None));
            }
            Phase::RateChange => {
                if let Some((step, request, _)) = &self.rate {
                    self.core
                        .send(out, now, step, request.clone(), (None, None));
                }
            }
            Phase::Read(i) | Phase::Backup(i) => {
                let Some(b) = self.plan.read.get(i).copied() else {
                    if matches!(phase, Phase::Read(_)) {
                        let img = std::mem::take(&mut self.image);
                        self.core.finish(out, Outcome::Image(img));
                    } else {
                        out.push(Action::SaveBackup(self.image.clone()));
                        self.enter(Phase::Write(0), now, out);
                    }
                    return;
                };
                let f = self.hooks.read_request(&b);
                self.core
                    .send(out, now, &self.read, f, (Some(b.address), None));
            }
            Phase::Write(i) => {
                let Some(b) = self.write_blocks.get(i).copied() else {
                    self.enter(Phase::End, now, out);
                    return;
                };
                let img = self
                    .write_image
                    .as_ref()
                    .map_or(&[][..], ApprovedImage::image);
                let a = b.address as usize;
                let f = self.hooks.write_frame(&b, &img[a..a + b.length]);
                if let Some(w) = &self.write {
                    self.core.send(out, now, w, f, (Some(b.address), None));
                }
            }
            Phase::End => match (&self.end, self.hooks.end_frame()) {
                (Some(step), Some(f)) => {
                    let pause = self.timing.and_then(|t| t.before_end_ms).unwrap_or(0);
                    self.core
                        .send_delayed(out, now, step, f, (None, None), pause, None);
                }
                _ => self.core.finish(out, Outcome::Completed),
            },
        }
    }

    fn judge(&mut self, frame: &[u8], now: Millis, out: &mut Vec<Action>) -> Option<Phase> {
        let phase = self.phase;
        let verdict = match phase {
            Phase::Ident => self.hooks.check_ident(frame),
            Phase::RateChange => self.hooks.check_rate_change(frame),
            Phase::Read(i) | Phase::Backup(i) => {
                let b = self.plan.read[i];
                let a = b.address as usize;
                let approved = match (phase, &self.write_image) {
                    (Phase::Backup(_), Some(w)) => w.backup().get(a..a + b.length),
                    _ => None,
                };
                self.hooks.read_answer(&b, frame).and_then(|d| {
                    if approved.is_some_and(|want| want != d.as_slice()) {
                        Err(AnswerError::Unexpected)
                    } else if d.len() == b.length {
                        self.image[a..a + b.length].copy_from_slice(&d);
                        Ok(())
                    } else {
                        Err(AnswerError::Unexpected)
                    }
                })
            }
            Phase::Write(i) => self.hooks.check_write_ack(&self.write_blocks[i], frame),
            Phase::End => self.hooks.check_end(frame),
        };
        match verdict {
            Ok(()) => Some(phase),
            Err(e) => {
                let reason = Reason::from(e);
                if !self.repeat_read(reason, now, out) {
                    self.core.fail(out, reason);
                }
                None
            }
        }
    }
}

impl<H: BlockHooks> BlockClone<H> {
    /// Repeat the read of the block in force (schema 0.3.9): only in a read run that declares `block_read`, only after
    /// a timeout, a short answer or a checksum error, and only while the block has repeats left. The same request is
    /// sent again; the session core drains the line and pauses before it, and the gate checks the frame again.
    fn repeat_read(&mut self, reason: Reason, now: Millis, out: &mut Vec<Action>) -> bool {
        let (Phase::Read(i), Some(r)) = (self.phase, self.retry) else {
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
        let b = self.plan.read[i];
        let f = self.hooks.read_request(&b);
        let repeat = Repeat {
            window_ms: r.window_ms,
            pause_ms: r.pause_ms.unwrap_or(0),
        };
        self.core.send_delayed(
            out,
            now,
            &self.read,
            f,
            (Some(b.address), None),
            0,
            Some(repeat),
        );
        true
    }
}

impl<H: BlockHooks> Flow for BlockClone<H> {
    fn retry_failure(&mut self, reason: Reason, now: Millis, out: &mut Vec<Action>) -> bool {
        self.repeat_read(reason, now, out)
    }

    fn purge_decl(&self) -> Option<PurgeDecl> {
        self.purge
    }

    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        if let Some(img) = &self.write_image {
            if img.image().len() != self.plan.image_size {
                self.core
                    .fail_at(out, Reason::ImageSize, "image_size", None, None);
                return;
            }
        }
        if !self.probe {
            self.core.configure(out);
        }
        self.enter(Phase::Ident, now, out);
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let Some(phase) = self.judge(&frame, now, out) else {
            return;
        };
        self.attempts = 0;
        if phase == Phase::Ident {
            self.core.arm_start(frame.clone());
        } else {
            self.core.disarm_start();
        }
        let first = if self.write_image.is_some() {
            Phase::Backup(0)
        } else {
            Phase::Read(0)
        };
        let next = match phase {
            Phase::Ident if self.probe => {
                self.core.finish(out, Outcome::Completed);
                return;
            }
            Phase::Ident if self.rate.is_some() => Phase::RateChange,
            Phase::Ident => first,
            Phase::RateChange => {
                if let Some((_, _, rate)) = &self.rate {
                    self.core.configure_rate(out, *rate);
                }
                first
            }
            Phase::Read(i) => {
                Self::progress(out, &self.read.key, i + 1, self.plan.read.len());
                Phase::Read(i + 1)
            }
            Phase::Backup(i) => {
                Self::progress(out, &self.read.key, i + 1, self.plan.read.len());
                Phase::Backup(i + 1)
            }
            Phase::Write(i) => {
                Self::progress(out, "write_block", i + 1, self.write_blocks.len());
                Phase::Write(i + 1)
            }
            Phase::End => {
                self.core.finish(out, Outcome::Completed);
                return;
            }
        };
        self.enter(next, now, out);
    }
}
