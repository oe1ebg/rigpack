//! The two read-path machines of the made-up model `TC1E` (schema 0.3.13, capability P32): the privileged read of its
//! secret view and its drift check. Both send only `read_allowlist` frames: the diagnostics request `TCDIAG?` (the entry
//! `rd_diagnostics`, which needs the read-only opt-in `tc_diagnostics`) in the place of the ident request, and the block
//! reads of `rd_block`. A `TC1E` answers the diagnostics request `TCOK TC1E`, and from then on returns its secret bytes
//! in full; its normal read (the plain ident) returns the fill. Every byte value and text is invented.

use rigpack_proto::machine::{Core, Flow, Resolved};
use rigpack_proto::readback::gather;
use rigpack_proto::{
    Action, AnswerError, Block, BlockClone, BlockHooks, Machine, Millis, Outcome, ProtoError,
    Reason, Span,
};

use crate::proto::{protocol, TcHooks};

/// The model code that answers the diagnostics request (made up).
pub const DIAG_MODEL: &str = "TC1E";
/// The diagnostics request, the bytes of the `rd_diagnostics` entry (made up).
pub const DIAG_REQUEST: &[u8] = b"TCDIAG?\r\n";

/// The hooks of the diagnostics exchange: the diagnostics request in the place of the ident request; the block frames are
/// those of [`TcHooks`].
pub struct DiagHooks;

impl BlockHooks for DiagHooks {
    fn ident_request(&self) -> Vec<u8> {
        DIAG_REQUEST.to_vec()
    }

    fn check_ident(&self, answer: &[u8]) -> Result<(), AnswerError> {
        if answer == format!("TCOK {DIAG_MODEL}\r\n").as_bytes() {
            Ok(())
        } else {
            Err(AnswerError::Unexpected)
        }
    }

    fn read_request(&self, block: &Block) -> Vec<u8> {
        TcHooks.read_request(block)
    }

    fn read_answer(&self, block: &Block, answer: &[u8]) -> Result<Vec<u8>, AnswerError> {
        TcHooks.read_answer(block, answer)
    }

    fn write_frame(&self, block: &Block, data: &[u8]) -> Vec<u8> {
        TcHooks.write_frame(block, data)
    }

    fn check_write_ack(&self, block: &Block, answer: &[u8]) -> Result<(), AnswerError> {
        TcHooks.check_write_ack(block, answer)
    }
}

/// The privileged read of a `TC1E`: the plan read of `clone_read` with the diagnostics request as its first frame.
pub fn privileged_read() -> Result<BlockClone<DiagHooks>, ProtoError> {
    BlockClone::read(protocol(), "clone_read", DiagHooks)
}

enum Phase {
    /// The diagnostics request of round 0 (before) or 1 (after: this is the declared command).
    Command(usize),
    /// The block `.1` of the blocks that hold a declared byte, in round `.0`.
    Read(usize, usize),
}

/// The drift-check machine of a `TC1E`: it reads the blocks that hold a declared range, sends the diagnostics request
/// (the declared command) and reads the same blocks again. It ends with the image of the ranges before the command
/// followed by the image of the ranges after it.
pub struct Drift {
    core: Core,
    ident: Resolved,
    read: Resolved,
    blocks: Vec<Block>,
    ranges: Vec<Span>,
    image: Vec<u8>,
    before: Vec<u8>,
    phase: Phase,
}

impl Drift {
    /// The drift machine over the ranges of the made-up check of `TC1E`.
    pub fn new(ranges: &[Span]) -> Result<Drift, ProtoError> {
        let plan = protocol().block_plan()?;
        let blocks = plan
            .read
            .iter()
            .copied()
            .filter(|b| {
                let (a, n) = (b.address as usize, b.length);
                ranges
                    .iter()
                    .any(|s| s.offset < a + n && a < s.offset + s.size)
            })
            .collect();
        Ok(Drift {
            core: Core::new(protocol().clone()),
            ident: protocol().resolve("ident")?,
            read: protocol().resolve("read_block")?,
            blocks,
            ranges: ranges.to_vec(),
            image: vec![0; plan.image_size],
            before: Vec::new(),
            phase: Phase::Command(0),
        })
    }

    fn command(&mut self, now: Millis, out: &mut Vec<Action>) {
        let f = DiagHooks.ident_request();
        self.core.send(out, now, &self.ident, f, (None, None));
    }

    fn request(&mut self, i: usize, now: Millis, out: &mut Vec<Action>) {
        let b = self.blocks[i];
        let f = DiagHooks.read_request(&b);
        self.core
            .send(out, now, &self.read, f, (Some(b.address), None));
    }
}

impl Flow for Drift {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        self.command(now, out);
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        match self.phase {
            Phase::Command(round) => {
                if let Err(e) = DiagHooks.check_ident(&frame) {
                    self.core.fail(out, Reason::from(e));
                } else if self.blocks.is_empty() {
                    self.core.fail(out, Reason::UnexpectedAnswer);
                } else {
                    self.phase = Phase::Read(round, 0);
                    self.request(0, now, out);
                }
            }
            Phase::Read(round, i) => {
                let b = self.blocks[i];
                match DiagHooks.read_answer(&b, &frame) {
                    Err(e) => self.core.fail(out, Reason::from(e)),
                    Ok(data) => {
                        let a = b.address as usize;
                        self.image[a..a + data.len()].copy_from_slice(&data);
                        if i + 1 < self.blocks.len() {
                            self.phase = Phase::Read(round, i + 1);
                            self.request(i + 1, now, out);
                        } else if round == 0 {
                            self.before = gather(&self.image, &self.ranges);
                            self.phase = Phase::Command(1);
                            self.command(now, out);
                        } else {
                            let mut both = std::mem::take(&mut self.before);
                            both.extend(gather(&self.image, &self.ranges));
                            self.core.finish(out, Outcome::Image(both));
                        }
                    }
                }
            }
        }
    }
}

/// The drift-check machine of the declared check of `TC1E`, boxed.
pub fn drift(ranges: &[Span]) -> Result<Box<dyn Machine>, ProtoError> {
    Drift::new(ranges).map(|m| Box::new(m) as _)
}

/// The verification-read machine of a `TC1D` (schema 0.3.29): it sends the diagnostics request (the read-only opt-in
/// `tc_diagnostics`, the entry `rd_diagnostics`) in the place of the ident request, then reads the blocks that hold a
/// declared range, with `rd_block` frames only. It ends with the bytes of the declared ranges, in range order
/// ([`gather`] order).
pub struct Verify {
    core: Core,
    ident: Resolved,
    read: Resolved,
    blocks: Vec<Block>,
    ranges: Vec<Span>,
    image: Vec<u8>,
    next: Option<usize>,
}

impl Verify {
    /// The verification machine over the ranges of the made-up verification read of `TC1D`.
    pub fn new(ranges: &[Span]) -> Result<Verify, ProtoError> {
        let plan = protocol().block_plan()?;
        let blocks = plan
            .read
            .iter()
            .copied()
            .filter(|b| {
                let (a, n) = (b.address as usize, b.length);
                ranges
                    .iter()
                    .any(|s| s.offset < a + n && a < s.offset + s.size)
            })
            .collect();
        Ok(Verify {
            core: Core::new(protocol().clone()),
            ident: protocol().resolve("ident")?,
            read: protocol().resolve("read_block")?,
            blocks,
            ranges: ranges.to_vec(),
            image: vec![0; plan.image_size],
            next: None,
        })
    }

    fn request(&mut self, i: usize, now: Millis, out: &mut Vec<Action>) {
        let b = self.blocks[i];
        let f = DiagHooks.read_request(&b);
        self.core
            .send(out, now, &self.read, f, (Some(b.address), None));
    }
}

impl Flow for Verify {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        let f = DiagHooks.ident_request();
        self.core.send(out, now, &self.ident, f, (None, None));
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let Some(i) = self.next else {
            if let Err(e) = DiagHooks.check_ident(&frame) {
                self.core.fail(out, Reason::from(e));
            } else if self.blocks.is_empty() {
                self.core.fail(out, Reason::UnexpectedAnswer);
            } else {
                self.next = Some(0);
                self.request(0, now, out);
            }
            return;
        };
        let b = self.blocks[i];
        match DiagHooks.read_answer(&b, &frame) {
            Err(e) => self.core.fail(out, Reason::from(e)),
            Ok(data) => {
                let a = b.address as usize;
                self.image[a..a + data.len()].copy_from_slice(&data);
                if i + 1 < self.blocks.len() {
                    self.next = Some(i + 1);
                    self.request(i + 1, now, out);
                } else {
                    let bytes = gather(&self.image, &self.ranges);
                    self.core.finish(out, Outcome::Image(bytes));
                }
            }
        }
    }
}

/// The verification-read machine of the declared verification read of `TC1D`, boxed.
pub fn verification(ranges: &[Span]) -> Result<Box<dyn Machine>, ProtoError> {
    Verify::new(ranges).map(|m| Box::new(m) as _)
}
