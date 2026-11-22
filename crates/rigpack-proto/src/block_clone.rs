//! The block-clone machine: read or write a whole image block by block, driven by the block plan of the pack's
//! `protocol.json` and by the pack's [`BlockHooks`].
//!
//! * Read: `ident`, every read block in plan order (a `Progress` after each), `Done(Image)`.
//! * Write: `ident`, a full backup read that ends in `SaveBackup(image)`, every write block in plan order with an
//!   answer after each, the end frame when the sequence has an `end` step and the hooks have a frame, `Done`. The
//!   image is an [`ApprovedImage`] of the write policy; a backup block that differs from the backup the image was
//!   approved against ends the run with `unexpected-answer` at that block, before any write frame.
//!
//! The step names are `ident`, `read_block`, `write_block` and `end`; their framings and timeouts are the spec's.

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{Block, BlockPlan, Protocol, SequenceKind};
use crate::write_policy::ApprovedImage;

/// What the pack supplies in code: frames and answer checks.
pub trait BlockHooks {
    /// The ident request.
    fn ident_request(&self) -> Vec<u8>;
    /// Check the ident answer (model, firmware).
    fn check_ident(&self, answer: &[u8]) -> std::result::Result<(), AnswerError>;
    /// The request that reads `block`.
    fn read_request(&self, block: &Block) -> Vec<u8>;
    /// The size of the answer to a block read, for a fixed-size framing (`None`: the framing's own size).
    fn read_answer_size(&self, _block: &Block) -> Option<usize> {
        None
    }
    /// Check the answer to a block read and return its data (`block.length` bytes).
    fn read_answer(
        &self,
        block: &Block,
        answer: &[u8],
    ) -> std::result::Result<Vec<u8>, AnswerError>;
    /// The frame that writes `data` to `block`.
    fn write_frame(&self, block: &Block, data: &[u8]) -> Vec<u8>;
    /// The size of the answer to a block write, for a fixed-size framing.
    fn write_answer_size(&self, _block: &Block) -> Option<usize> {
        None
    }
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ident,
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
    write_image: Option<ApprovedImage>,
    image: Vec<u8>,
    phase: Phase,
    ident: Resolved,
    read: Resolved,
    write: Option<Resolved>,
    end: Option<Resolved>,
}

impl<H: BlockHooks> BlockClone<H> {
    /// A read run of the sequence `sequence` (a `block_clone` sequence with the steps `ident` and `read_block`).
    pub fn read(protocol: &Protocol, sequence: &str, hooks: H) -> Result<BlockClone<H>> {
        BlockClone::build(protocol, sequence, hooks, None)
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
        BlockClone::build(protocol, sequence, hooks, Some(image))
    }

    fn build(
        protocol: &Protocol,
        sequence: &str,
        hooks: H,
        write_image: Option<ApprovedImage>,
    ) -> Result<BlockClone<H>> {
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
        let writing = write_image.is_some();
        let plan = protocol.block_plan()?.clone();
        Ok(BlockClone {
            core: Core::new(protocol.clone()),
            hooks,
            image: vec![0; plan.image_size],
            plan,
            write_image,
            phase: Phase::Ident,
            ident: need("ident")?,
            read: need("read_block")?,
            write: if writing {
                Some(need("write_block")?)
            } else {
                None
            },
            end: if has("end") {
                Some(protocol.resolve("end")?)
            } else {
                None
            },
        })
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
                self.core.send(out, now, &self.ident, f, None, (None, None));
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
                let size = self.hooks.read_answer_size(&b);
                self.core
                    .send(out, now, &self.read, f, size, (Some(b.address), None));
            }
            Phase::Write(i) => {
                let Some(b) = self.plan.write.get(i).copied() else {
                    self.enter(Phase::End, now, out);
                    return;
                };
                let img = self
                    .write_image
                    .as_ref()
                    .map_or(&[][..], ApprovedImage::image);
                let a = b.address as usize;
                let f = self.hooks.write_frame(&b, &img[a..a + b.length]);
                let size = self.hooks.write_answer_size(&b);
                if let Some(w) = &self.write {
                    self.core
                        .send(out, now, w, f, size, (Some(b.address), None));
                }
            }
            Phase::End => match (&self.end, self.hooks.end_frame()) {
                (Some(step), Some(f)) => self.core.send(out, now, step, f, None, (None, None)),
                _ => self.core.finish(out, Outcome::Completed),
            },
        }
    }

    fn judge(&mut self, frame: &[u8], out: &mut Vec<Action>) -> Option<Phase> {
        let phase = self.phase;
        let verdict = match phase {
            Phase::Ident => self.hooks.check_ident(frame),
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
            Phase::Write(i) => self.hooks.check_write_ack(&self.plan.write[i], frame),
            Phase::End => self.hooks.check_end(frame),
        };
        match verdict {
            Ok(()) => Some(phase),
            Err(e) => {
                self.core.fail(out, Reason::from(e));
                None
            }
        }
    }
}

impl<H: BlockHooks> Flow for BlockClone<H> {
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
        self.core.configure(out);
        self.enter(Phase::Ident, now, out);
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let Some(phase) = self.judge(&frame, out) else {
            return;
        };
        let next = match phase {
            Phase::Ident if self.write_image.is_some() => Phase::Backup(0),
            Phase::Ident => Phase::Read(0),
            Phase::Read(i) => {
                Self::progress(out, &self.read.key, i + 1, self.plan.read.len());
                Phase::Read(i + 1)
            }
            Phase::Backup(i) => {
                Self::progress(out, &self.read.key, i + 1, self.plan.read.len());
                Phase::Backup(i + 1)
            }
            Phase::Write(i) => {
                Self::progress(out, "write_block", i + 1, self.plan.write.len());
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
