//! What a machine returns: the [`Action`]s, the [`Outcome`] of a finished run and the [`Failure`] of a failed one.

use std::fmt;

use serde::Deserialize;
use serde_json::Value;

use crate::driver_pack::Identity;

/// A point in time or a span, in milliseconds on the caller's monotonic clock. The machines never read a clock.
pub type Millis = u64;

/// Parity of the serial line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Parity {
    /// No parity bit.
    None,
    /// Even parity.
    Even,
    /// Odd parity.
    Odd,
}

/// The settings of the serial line a run needs (the `transport` of `protocol.json`). A machine hands them to the
/// caller in [`Action::Configure`]; the caller applies them to its own port.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct TransportSettings {
    /// Bits per second.
    pub rate: u32,
    /// Data bits per character.
    pub data_bits: u8,
    /// Parity.
    pub parity: Parity,
    /// Stop bits.
    pub stop_bits: u8,
    /// Pause the caller keeps between two sent frames, in milliseconds.
    pub inter_frame_ms: Millis,
}

/// Why a run failed. A closed list with stable codes ([`Reason::code`]); `docs/PACKS.md` has the same table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason {
    /// A deadline passed with no complete answer and nothing buffered.
    Timeout,
    /// The radio refused a frame.
    Nak,
    /// A deadline passed with a partial answer buffered.
    ShortAnswer,
    /// The checksum of an answer is wrong.
    Checksum,
    /// The caller reported that the radio is gone.
    Disconnected,
    /// A complete answer of the wrong form, or of the wrong ident.
    UnexpectedAnswer,
    /// The image to write does not have the size of the plan.
    ImageSize,
}

impl Reason {
    /// Every reason, in the order of the documentation.
    pub const ALL: [Reason; 7] = [
        Reason::Timeout,
        Reason::Nak,
        Reason::ShortAnswer,
        Reason::Checksum,
        Reason::Disconnected,
        Reason::UnexpectedAnswer,
        Reason::ImageSize,
    ];

    /// The stable code: `timeout`, `nak`, `short-answer`, `checksum`, `disconnected`, `unexpected-answer` or
    /// `image-size`.
    pub fn code(self) -> &'static str {
        match self {
            Reason::Timeout => "timeout",
            Reason::Nak => "nak",
            Reason::ShortAnswer => "short-answer",
            Reason::Checksum => "checksum",
            Reason::Disconnected => "disconnected",
            Reason::UnexpectedAnswer => "unexpected-answer",
            Reason::ImageSize => "image-size",
        }
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// A failed run: the reason, the step it happened in and, where it applies, the block address or the item key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// Why.
    pub reason: Reason,
    /// The step (the region name of the protocol) the run was in.
    pub step: String,
    /// The block address, for a block step.
    pub address: Option<u32>,
    /// The item key, for a live step.
    pub key: Option<String>,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} in step {}", self.reason, self.step)?;
        if let Some(a) = self.address {
            write!(f, " at address {a:#06x}")?;
        }
        if let Some(k) = &self.key {
            write!(f, " (item {k})")?;
        }
        Ok(())
    }
}

/// The result of a run that succeeded.
#[derive(Debug, Clone, PartialEq)]
pub enum Outcome {
    /// A clone read: the image.
    Image(Vec<u8>),
    /// A live get: the values, in request order.
    Values(Vec<(String, Value)>),
    /// A clone write or a live set that every answer accepted.
    Completed,
    /// An identity read: the model, and the firmware and size when the exchange tells them. Where the pack cannot
    /// tell the firmware, it is `""`; where it cannot tell the size, it is 0.
    Identity(Identity),
    /// A live get or live set of a model with live-set options (schema 0.3.16, P30): the result of every requested
    /// item, in request order. A refused or an unanswered item does not end the run.
    Items(Vec<(String, ItemResult)>),
}

/// What became of one item of a live get or live set of a model with live-set options (schema 0.3.16).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemResult {
    /// A get answered with this value.
    Value(Value),
    /// A set the radio acknowledged.
    Set,
    /// The radio refused the item (its declared refusal answer).
    Refused,
    /// No right answer came within the item's timeout. A stray answer never fills the item.
    Unanswered,
}

/// The data frame a request-driven machine serves, with the radio's request it answers (schema 0.3.15).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Served {
    /// The radio's request frame, as the machine received it.
    pub request: Vec<u8>,
    /// The data frame bytes. Empty when the request cannot be served from the approved image: an empty frame decodes as
    /// no data frame, so the driver's check refuses it.
    pub frame: Vec<u8>,
}

/// One thing the caller has to do. A call into a machine returns these in order.
///
/// Order rules: a run starts with at most one `Configure`, before the first `Send`; after the first `Send` a
/// `Configure` comes only directly after an accepted rate-change answer, first in that batch and before the next
/// `Send` (schema 0.3.2); every `Send` is followed in the same list by a `Wait`; `Progress` comes before the `Send` of
/// the next step; a run ends with exactly one `Done` or `Failed`, and the machine returns nothing after it.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    /// Apply these serial settings before anything more is sent: at the start, or right after an accepted
    /// rate-change answer.
    Configure(TransportSettings),
    /// Frame bytes the machine wants sent.
    ///
    /// These are plain frame bytes, not a transport value.
    /// Only the gate may turn frame bytes into transport values (SPEC R9): [`crate::Gate::gate_actions`] turns every
    /// `Send` into a [`crate::GatedFrame`] on the path of the run, or refuses it.
    Send(Vec<u8>),
    /// A data frame of a request-driven write (schema 0.3.15, P26): the frame the machine serves for the radio's request.
    ///
    /// It is a distinct typed action, never a plain [`Action::Send`]. A request-driven machine emits it in place of a
    /// `Send`, so the order rules of `Send` apply (a `Wait` follows). The gate does not turn it into a transport value on
    /// its own: only the driver's check of the frame against the approved image, which comes before the gate, lets it on
    /// to the write-path gate. A caller that does not know the action sends nothing.
    Serve(Served),
    /// From now on the machine waits for input until this deadline, on the caller's monotonic clock in
    /// milliseconds. If nothing completes by then, the caller calls `tick`. Only the last `Wait` is in force.
    Wait(Millis),
    /// How far the run is: the step, blocks or items done and the total. It changes nothing that is sent.
    Progress {
        /// The step.
        step: String,
        /// Done so far.
        done: usize,
        /// In total.
        total: usize,
    },
    /// The write run holds the full backup it read. The caller stores it; no write frame is emitted before this.
    SaveBackup(Vec<u8>),
    /// The run ended well. The last action.
    Done(Outcome),
    /// The run failed. The last action; no `Send` follows it.
    Failed(Failure),
}
