//! The timing and the retry declarations of a sequence (schema 0.3.9, capabilities P23 and P24). They are data: the
//! machines compute deadlines from them on the caller's clock, and the session core keeps the pauses and the drains.
//! Neither sends a frame of its own, and a repeated frame passes the gate like every other frame.

use serde::Deserialize;

use crate::action::{Millis, Parity, TransportSettings};
use crate::error::{ProtoError, Result};
use crate::plan::{FramingKind, SequenceDef, SequenceKind, StepDef};

/// The schema version that introduced `timing` and `retry`.
const TIMING_SINCE: (u64, u64, u64) = (0, 3, 9);

/// The most repeats (or accepted copies) a retry declaration may allow.
pub const MAX_RETRY: u32 = 8;

/// The timing of a sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct TimingDecl {
    /// The wait for the answer to the first frame of a run, in milliseconds.
    #[serde(default)]
    pub first_answer_ms: Option<Millis>,
    /// Every answer deadline adds the time the frame and the largest answer take on the serial line.
    #[serde(default)]
    pub scale_timeouts: bool,
    /// The pause before the `end` frame of a block-clone write.
    #[serde(default)]
    pub before_end_ms: Option<Millis>,
    /// The pause between two live sets.
    #[serde(default)]
    pub between_sets_ms: Option<Millis>,
}

/// The bounded repeat of one block read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct BlockReadRetry {
    /// The most repeats of one block read.
    pub limit: u32,
    /// The drain before a repeat, in milliseconds on the link's clock.
    pub window_ms: Millis,
    /// A pause after the drain, before the repeat.
    #[serde(default)]
    pub pause_ms: Option<Millis>,
}

/// The bounded acceptance of copies of the start answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RepeatedStart {
    /// The most copies that are accepted.
    pub limit: u32,
}

/// The retry of a sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct RetryDecl {
    /// A block read may be repeated (read runs only).
    #[serde(default)]
    pub block_read: Option<BlockReadRetry>,
    /// Copies of the start answer are accepted.
    #[serde(default)]
    pub repeated_start: Option<RepeatedStart>,
}

/// What the session core does before it sends a repeated frame: drain for `window_ms`, then wait `pause_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Repeat {
    /// The drain window.
    pub window_ms: Millis,
    /// The pause after the drain.
    pub pause_ms: Millis,
}

/// The time `bytes` bytes take on the serial line at the settings' rate: start bit, data bits, parity bit unless there
/// is none, and stop bits per character, rounded up to whole milliseconds.
pub fn line_time_ms(settings: &TransportSettings, rate: u32, bytes: usize) -> Millis {
    let parity = u64::from(settings.parity != Parity::None);
    let bits = 1 + u64::from(settings.data_bits) + parity + u64::from(settings.stop_bits);
    let total = (bytes as u64).saturating_mul(bits).saturating_mul(1000);
    total.div_ceil(u64::from(rate.max(1)))
}

/// The largest answer of a framing, in bytes.
pub fn largest_answer(kind: &FramingKind) -> usize {
    match kind {
        FramingKind::Terminator { max_length, .. } => *max_length,
        FramingKind::LengthPrefixed {
            max_length,
            padding,
            ..
        } => max_length + padding.map_or(0, |p| p.max_padding),
        FramingKind::FixedSize { size } => *size,
        FramingKind::FixedPadded(d) => d.size,
    }
}

fn bad(key: &str, message: &str) -> ProtoError {
    ProtoError::Spec {
        step: key.to_string(),
        message: message.to_string(),
    }
}

fn check_timing(q: &SequenceDef, t: &TimingDecl, serial: bool, steps: &[StepDef]) -> Result<()> {
    let has = |s: &str| q.steps.iter().any(|x| x == s);
    if t.first_answer_ms.is_none()
        && !t.scale_timeouts
        && t.before_end_ms.is_none()
        && t.between_sets_ms.is_none()
    {
        return Err(bad(
            &q.key,
            "timing declares none of first_answer_ms, scale_timeouts, before_end_ms or between_sets_ms",
        ));
    }
    if t.scale_timeouts && !serial {
        return Err(bad(&q.key, "scale_timeouts needs a serial transport"));
    }
    if let Some(first) = t.first_answer_ms {
        let timeout = q
            .steps
            .first()
            .and_then(|k| steps.iter().find(|s| &s.key == k))
            .map_or(0, |s| s.timeout_ms);
        if first == 0 || first < timeout {
            return Err(bad(
                &q.key,
                &format!(
                    "first_answer_ms {first} must not be 0 or below the timeout_ms {timeout} of the first step"
                ),
            ));
        }
    }
    if t.before_end_ms.is_some() && !has("end") {
        return Err(bad(
            &q.key,
            "before_end_ms needs an end step in the sequence",
        ));
    }
    if t.between_sets_ms.is_some() && q.kind != SequenceKind::LiveMemory {
        return Err(bad(&q.key, "between_sets_ms needs a live_memory sequence"));
    }
    Ok(())
}

fn check_limit(key: &str, what: &str, limit: u32) -> Result<()> {
    if limit == 0 || limit > MAX_RETRY {
        return Err(bad(
            key,
            &format!("{what} limit {limit} must be from 1 to {MAX_RETRY}"),
        ));
    }
    Ok(())
}

/// The limits of a block read retry, for the `retry` of a sequence and for the prepared read: `what` names the member
/// in the refusal at `key`.
pub(crate) fn check_block_retry(key: &str, what: &str, r: &BlockReadRetry) -> Result<()> {
    check_limit(key, what, r.limit)?;
    if r.window_ms == 0 {
        return Err(bad(key, &format!("{what} window_ms must not be 0")));
    }
    Ok(())
}

fn check_retry(q: &SequenceDef, r: &RetryDecl) -> Result<()> {
    if r.block_read.is_none() && r.repeated_start.is_none() {
        return Err(bad(
            &q.key,
            "retry declares neither block_read nor repeated_start",
        ));
    }
    if let Some(b) = &r.block_read {
        if q.kind != SequenceKind::BlockClone || !q.steps.iter().any(|x| x == "read_block") {
            return Err(bad(
                &q.key,
                "block_read needs a block_clone sequence with a read_block step",
            ));
        }
        check_block_retry(&q.key, "block_read", b)?;
    }
    if let Some(s) = &r.repeated_start {
        check_limit(&q.key, "repeated_start", s.limit)?;
    }
    Ok(())
}

/// The semantic checks of the `timing` and `retry` declarations, once: the schema version, the sequence kind and the
/// fit of every member to its sequence, and the limits.
pub(crate) fn check(
    v: &serde_json::Value,
    sequences: &[SequenceDef],
    serial: bool,
    steps: &[StepDef],
) -> Result<()> {
    let old = crate::link::version_of(v).is_some_and(|x| x < TIMING_SINCE);
    for q in sequences {
        if q.timing.is_none() && q.retry.is_none() {
            continue;
        }
        if old {
            return Err(bad(
                &q.key,
                "timing and retry need a schema_version of 0.3.9 or above",
            ));
        }
        if q.kind == SequenceKind::Packet {
            return Err(bad(
                &q.key,
                "timing and retry are not allowed on a packet sequence",
            ));
        }
        if let Some(t) = &q.timing {
            check_timing(q, t, serial, steps)?;
        }
        if let Some(r) = &q.retry {
            check_retry(q, r)?;
        }
    }
    Ok(())
}
