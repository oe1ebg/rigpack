//! The credential frame class of the gate (schema 0.3.33, P59, ADR 0040 WP-A2): the marked gate and the decision of
//! the `credential_allowlist` entries.
//!
//! [`Gate::new_with_secret`] is the only constructor of a marked gate. It takes the run's secret as proof that the
//! caller supplied one and never reads it: no byte, length or text of the secret reaches the gate. The driver of
//! `rigpack-io` calls it with the secret of its per-run input; no shell, binding or MCP code calls it.

use super::matcher::{Env, Verdict};
use super::rules::CredEntry;
use super::{load_rules, Core, Gate, GatePack, GatePath, Session};
use crate::credential::SecretValue;
use crate::error::Result;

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

#[cfg(test)]
#[path = "credential_tests.rs"]
mod tests;
