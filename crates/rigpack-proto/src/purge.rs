//! The purge declaration of a sequence (schema 0.3.8, capabilities P21 and P22): where the session core discards stray
//! input on a serial line, and an optional port reset. The declaration is data: it sends no frame and gates nothing.

use serde::Deserialize;

use crate::action::Millis;
use crate::error::{ProtoError, Result};
use crate::plan::{SequenceDef, SequenceKind};

/// The schema version that introduced `purge`.
const PURGE_SINCE: (u64, u64, u64) = (0, 3, 8);

/// A port reset before a session: the modem lines go off and on, then the core waits `settle_ms`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct ResetDecl {
    /// The wait after the lines are back on, in milliseconds on the pump's clock.
    pub settle_ms: Millis,
}

/// The purge points of a sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct PurgeDecl {
    /// Purge at the start of each session on its link, after the initial line settings.
    #[serde(default)]
    pub after_open: bool,
    /// Purge after each later line setting (the one after an accepted rate change).
    #[serde(default)]
    pub after_rate_change: bool,
    /// Purge before every frame.
    #[serde(default)]
    pub before_send: bool,
    /// How long a drain receives, in milliseconds on the link's clock.
    pub window_ms: Millis,
    /// A port reset before the session.
    #[serde(default)]
    pub reset: Option<ResetDecl>,
}

fn bad(key: &str, message: &str) -> ProtoError {
    ProtoError::Spec {
        step: key.to_string(),
        message: message.to_string(),
    }
}

/// The semantic checks of the `purge` declarations, once: the schema version, the sequence kind, a serial transport,
/// the rate-change step for `after_rate_change`, and a declaration that does something.
pub(crate) fn check(
    v: &serde_json::Value,
    sequences: &[SequenceDef],
    serial: bool,
    rate_change_step: Option<&str>,
) -> Result<()> {
    let old = crate::link::version_of(v).is_some_and(|x| x < PURGE_SINCE);
    for q in sequences {
        let Some(p) = &q.purge else { continue };
        if old {
            return Err(bad(
                &q.key,
                "purge needs a schema_version of 0.3.8 or above",
            ));
        }
        if q.kind == SequenceKind::Packet {
            return Err(bad(&q.key, "purge is not allowed on a packet sequence"));
        }
        if !serial {
            return Err(bad(&q.key, "purge needs a serial transport"));
        }
        if p.after_rate_change && !rate_change_step.is_some_and(|s| q.steps.iter().any(|x| x == s))
        {
            return Err(bad(
                &q.key,
                "after_rate_change needs the rate_change step among the steps of the sequence",
            ));
        }
        if !(p.after_open || p.after_rate_change || p.before_send || p.reset.is_some()) {
            return Err(bad(
                &q.key,
                "purge declares none of after_open, after_rate_change, before_send or reset",
            ));
        }
    }
    Ok(())
}
