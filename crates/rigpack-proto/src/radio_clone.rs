//! The radio-started clone read (schema 0.3.10, capability P25): the person at the radio starts the send, and the
//! machine sends nothing until the radio's first frame arrives.
//!
//! * [`RadioStartedDecl`] is the `radio_started` object of a sequence of the kind `radio_started_clone`: the bound of the
//!   wait for the first frame and the step whose framing and timeout apply to the radio's data frames.
//! * [`RadioStarted`] is the machine. Its start emits `Configure` (a serial transport), one `Progress` whose step is
//!   [`WAIT_STEP`] and a `Wait` of `first_frame_ms`, and no `Send`. Each complete data frame that the hooks accept as the
//!   next block of the read plan is answered with the hooks' acknowledgement frame, then the machine waits with the
//!   data step's timeout. After the acknowledgement of the last block it ends with `Done(Image)`. It never emits
//!   `SaveBackup`. Every acknowledgement goes through the read-path gate of the driver like any other frame.

use serde::Deserialize;

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{Block, Protocol, SequenceDef, SequenceKind, StepDef};

/// The step name of the wait for the radio's first frame (`Progress` and a timeout there). It is not a step of the
/// protocol.
pub const WAIT_STEP: &str = "radio_started";

/// The most the wait for the first frame may be, in milliseconds.
pub const MAX_FIRST_FRAME_MS: Millis = 600_000;

/// The schema version that introduced `radio_started`.
const RADIO_STARTED_SINCE: (u64, u64, u64) = (0, 3, 10);

/// The `radio_started` object of a sequence.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RadioStartedDecl {
    /// The bound of the wait for the radio's first frame, in milliseconds.
    pub first_frame_ms: Millis,
    /// The step whose framing and timeout apply to the radio's data frames.
    pub data_step: String,
}

fn bad(key: &str, message: String) -> ProtoError {
    ProtoError::Spec {
        step: key.to_string(),
        message,
    }
}

/// The semantic checks of the `radio_started` declarations, once: the schema version, the sequence kind, the bound
/// and the data step.
pub(crate) fn check(
    v: &serde_json::Value,
    sequences: &[SequenceDef],
    steps: &[StepDef],
) -> Result<()> {
    let old = crate::link::version_of(v).is_some_and(|x| x < RADIO_STARTED_SINCE);
    for q in sequences {
        let started = q.kind == SequenceKind::RadioStartedClone;
        if !started && q.radio_started.is_none() {
            continue;
        }
        if old {
            return Err(bad(
                &q.key,
                "radio_started needs a schema_version of 0.3.10 or above".to_string(),
            ));
        }
        if !started {
            return Err(bad(
                &q.key,
                "radio_started needs a sequence of the kind radio_started_clone".to_string(),
            ));
        }
        let Some(d) = &q.radio_started else {
            return Err(bad(
                &q.key,
                "a radio_started_clone sequence needs a radio_started object".to_string(),
            ));
        };
        if d.first_frame_ms == 0 || d.first_frame_ms > MAX_FIRST_FRAME_MS {
            return Err(bad(
                &q.key,
                format!(
                    "first_frame_ms {} must be from 1 to {MAX_FIRST_FRAME_MS}",
                    d.first_frame_ms
                ),
            ));
        }
        if !steps.iter().any(|s| s.key == d.data_step) {
            return Err(bad(
                &q.key,
                format!(
                    "the data step {:?} is not a step of the protocol",
                    d.data_step
                ),
            ));
        }
    }
    Ok(())
}

/// What the pack supplies in code: the check of a data frame and the acknowledgement.
pub trait RadioStartedHooks {
    /// Check the radio's data frame as the data of `block` (its address and form included) and return the data
    /// (`block.length` bytes).
    fn data_answer(&self, block: &Block, frame: &[u8])
        -> std::result::Result<Vec<u8>, AnswerError>;
    /// The frame that acknowledges the data of `block`. The pack lists it in its `read_allowlist`.
    fn acknowledgement(&self, block: &Block) -> Vec<u8>;
}

/// The radio-started read machine.
pub struct RadioStarted<H: RadioStartedHooks> {
    core: Core,
    hooks: H,
    blocks: Vec<Block>,
    image: Vec<u8>,
    next: usize,
    data: Resolved,
    first_frame_ms: Millis,
}

impl<H: RadioStartedHooks> RadioStarted<H> {
    /// A run of the sequence `sequence` (a `radio_started_clone` sequence) over the read plan of the protocol.
    pub fn read(protocol: &Protocol, sequence: &str, hooks: H) -> Result<RadioStarted<H>> {
        let seq = protocol.sequence(sequence, SequenceKind::RadioStartedClone)?;
        let decl = seq.radio_started.as_ref().ok_or_else(|| {
            bad(
                sequence,
                "the sequence has no radio_started object".to_string(),
            )
        })?;
        let plan = protocol.block_plan()?;
        Ok(RadioStarted {
            core: Core::new(protocol.clone()),
            hooks,
            blocks: plan.read.clone(),
            image: vec![0; plan.image_size],
            next: 0,
            data: protocol.resolve(&decl.data_step)?,
            first_frame_ms: decl.first_frame_ms,
        })
    }
}

impl<H: RadioStartedHooks> Flow for RadioStarted<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        out.push(Action::Progress {
            step: WAIT_STEP.to_string(),
            done: 0,
            total: self.blocks.len(),
        });
        let first = self.blocks.first().map(|b| b.address);
        self.core
            .expect(out, now, &self.data, self.first_frame_ms, WAIT_STEP, first);
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let Some(block) = self.blocks.get(self.next).copied() else {
            self.core.fail(out, Reason::UnexpectedAnswer);
            return;
        };
        let data = match self.hooks.data_answer(&block, &frame) {
            Ok(d) if d.len() == block.length => d,
            Ok(_) => {
                self.core.fail(out, Reason::UnexpectedAnswer);
                return;
            }
            Err(e) => {
                self.core.fail(out, Reason::from(e));
                return;
            }
        };
        let a = block.address as usize;
        self.image[a..a + block.length].copy_from_slice(&data);
        self.next += 1;
        out.push(Action::Progress {
            step: self.data.key.clone(),
            done: self.next,
            total: self.blocks.len(),
        });
        let ack = self.hooks.acknowledgement(&block);
        self.core
            .send(out, now, &self.data, ack, (Some(block.address), None));
        if self.next == self.blocks.len() {
            let img = std::mem::take(&mut self.image);
            self.core.finish(out, Outcome::Image(img));
        }
    }
}
