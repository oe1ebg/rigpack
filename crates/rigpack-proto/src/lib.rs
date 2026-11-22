//! `rigpack-proto`: the protocol machines of rigpack (SPEC R8). Sans-IO: no sockets, no serial port, no
//! reading of a clock, no asynchronous runtime; the caller owns the transport and the timers and passes the time in.
//!
//! * [`machine`]: the [`Machine`] trait, `start(now)`, `feed(bytes, now)`, `tick(now)` and `disconnected()`, each
//!   returning an ordered list of [`Action`]s.
//! * [`framer`]: the terminator, length-prefixed and fixed-size framers the spec's `framing` entries choose.
//! * [`plan`]: `protocol.json` parsed once ([`Protocol`]): transport settings, framings, steps with their timeouts,
//!   sequences, the block plan and the live items.
//! * [`block_clone`]: the block-clone machine (a plan from the spec, hooks in code).
//! * [`live_memory`]: the live-memory machine (one command per item).
//!
//! # Actions and their order
//!
//! * [`Action::Configure`]: the serial settings of the spec; emitted once at the start, before the first `Send`.
//! * [`Action::Send`]: frame bytes. Every `Send` is followed in the same list by a [`Action::Wait`] whose deadline
//!   is `now` plus the step's timeout from the spec.
//! * [`Action::Progress`]: step, done, total; before the `Send` of the next step.
//! * [`Action::SaveBackup`]: the write run's full backup; before the first block-write `Send`.
//! * [`Action::Done`] / [`Action::Failed`]: exactly one of them ends a run; the machine returns nothing afterwards.
//!
//! # No transport, no gate
//!
//! The frame bytes of a `Send` are not a transport value. Only the gate may turn frame bytes into transport values
//! (SPEC R9, the next change). This crate defines no transport and writes to no device, and it holds no gate and no
//! write policy; nothing in it widens or replaces one.

pub mod action;
pub mod block_clone;
pub mod error;
pub mod framer;
pub mod live_memory;
pub mod machine;
pub mod plan;

#[cfg(any(test, feature = "testkit"))]
pub mod testkit;

pub use action::{Action, Failure, Millis, Outcome, Parity, Reason, TransportSettings};
pub use block_clone::{BlockClone, BlockHooks};
pub use error::{ProtoError, Result};
pub use framer::{framer_for, FixedFramer, Framer, LengthFramer, TerminatorFramer};
pub use live_memory::{ItemHooks, LiveMemory};
pub use machine::{AnswerError, Machine};
pub use plan::{Block, BlockPlan, FramingDef, FramingKind, ItemDef, Protocol};

#[cfg(test)]
mod tests;
