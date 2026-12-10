//! The credential frame class of the gate (schema 0.3.33, P60, ADR 0040 WP-A2): the marked gate and the decision of
//! the `credential_allowlist` entries.
//!
//! [`Gate::new_with_secret`] is the only constructor of a marked gate. It takes the run's secret as proof that the
//! caller supplied one and never reads it: no byte, length or text of the secret reaches the gate. The driver of
//! `rigpack-io` calls it with the secret of its per-run input; no shell, binding or MCP code calls it.

use super::matcher::{Env, Verdict};
use super::rules::CredEntry;
use super::{load_rules, Core, Gate, GatePack, GatePath, GatedFrame, Session};
use crate::credential::SecretValue;
use crate::error::Result;
use std::ops::Range;

impl<P: GatePack> Gate<P> {
    /// [`Gate::new`] with the per-run secret marker: the `credential_allowlist` entries of the pack's dictionary admit
    /// their unlock and re-lock frames on the paths of their unlock entries. `secret` is proof that the caller supplied
    /// a secret for this run; the gate never reads it and keeps nothing of it. Every other decision is that of
    /// [`Gate::new`] with the same `session`.
    pub fn new_with_secret(
        path: GatePath,
        session: &Session<'_>,
        secret: &SecretValue,
    ) -> Result<Gate<P>> {
        let _proof: &SecretValue = secret;
        load_rules(P::PROTOCOL, P::REFINEMENTS, P::RESOLVERS)
            .and_then(|rules| Core::new(rules, P::REFINEMENTS, path, session))
            .map(|core| Core {
                marked: true,
                ..core
            })
            .map(Gate::wrap)
    }

    /// [`Gate::with_rules`] with the marker (the tests of this crate use it for changed dictionaries).
    #[cfg(test)]
    pub(crate) fn with_rules_marked(
        rules: super::rules::Rules,
        refinements: &'static [super::Refinement],
        path: GatePath,
        session: &Session<'_>,
    ) -> Result<Gate<P>> {
        Core::new(rules, refinements, path, session).map(|core| {
            Gate::wrap(Core {
                marked: true,
                ..core
            })
        })
    }
}

/// The ids of the credential entries that admit `frame` on `path` in a marked gate, in dictionary order: an entry of a
/// path of its unlock entry whose structured match holds (its layout's framing and checksum first).
pub(super) fn admitting<'r>(
    path: GatePath,
    entries: &'r [CredEntry],
    env: &Env<'_>,
    frame: &[u8],
) -> Vec<&'r str> {
    entries
        .iter()
        .filter(|e| e.paths.contains(&path))
        .filter(|e| e.matcher.eval(frame, env).0 == Verdict::Yes)
        .map(|e| e.id.as_str())
        .collect()
}

impl GatedFrame {
    /// The sorted byte ranges that hold the secret of an unlock frame that a credential entry admitted in a marked
    /// gate: the declared field over its full width and every checksum byte over it (ADR 0040 WP-A3). Every output
    /// that shows a sent frame redacts them. Empty for every other frame.
    pub fn secret_ranges(&self) -> &[Range<usize>] {
        self.secret().map_or(&[], |(_, r)| r.as_slice())
    }

    /// The secret slot key of such an unlock frame; `None` for every other frame.
    pub fn secret_key(&self) -> Option<&str> {
        self.secret().map(|(k, _)| k.as_str())
    }
}

/// The secret of an admitted `frame` in a marked gate (ADR 0040 WP-A3): the slot key and the byte ranges that hold
/// the secret, when an unlock-frame credential entry of `path` admits it. The ranges are the declared field over its
/// full width and every checksum byte over it; when the layouts do not give them, the whole frame. `None` for every
/// other frame. It reads the layouts only, never the secret, and decides nothing.
pub(super) fn secret_of(
    path: GatePath,
    entries: &[CredEntry],
    env: &Env<'_>,
    frame: &[u8],
) -> Option<(String, Vec<Range<usize>>)> {
    entries
        .iter()
        .filter(|e| e.paths.contains(&path))
        .filter_map(|e| e.unlock.as_ref().map(|u| (e, u)))
        .find(|(e, _)| e.matcher.eval(frame, env).0 == Verdict::Yes)
        .map(|(_, u)| {
            // the matcher has checked the layout, so the ranges exist; should they not, the whole frame is secret
            let whole: Vec<Range<usize>> = std::iter::once(0..frame.len()).collect();
            let ranges = u.secret_ranges(frame.len()).unwrap_or(whole);
            (u.secret.key.clone(), ranges)
        })
}

#[cfg(test)]
#[path = "credential_tests.rs"]
mod tests;
