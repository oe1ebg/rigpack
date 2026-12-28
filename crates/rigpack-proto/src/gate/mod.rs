//! The gate (SPEC R9, ADR 0006, ADR 0012, ADR 0015): the one place where frame bytes become a [`GatedFrame`] and a
//! USB vendor control request becomes a [`GatedVendorRequest`].
//!
//! The rules come only from the dictionary of a compiled-in pack type ([`GatePack::PROTOCOL`], a `&'static str`
//! that the pack embeds with `include_str!`), and refinements only from its [`GatePack::REFINEMENTS`]. The gate is
//! generic over that type. No public function takes rules, matchers, refinements or a protocol dictionary at run
//! time; the public items of this module are exactly:
//!
//! * [`GatePack`] (its id, dictionary, refinements and resolvers), [`Refinement`] (compiled-in pack data),
//! * [`Gate::new`]`(path, &Session)`, [`Gate::check`]`(frame)`, [`Gate::gate_actions`]`(actions)`,
//!   [`Gate::check_vendor`]`(&request)`, [`Gate::explain`]`(frame)` (read only, in `explain.rs`),
//! * [`Session`] (opt-in ids, a target identity, session bounds: run-time inputs that only narrow),
//! * [`GatedFrame`] (private constructor), [`Refusal`], [`GatedAction`], [`GatePath`], [`FrameView`],
//!   [`FieldValue`], [`Explanation`] (the verdict of [`Gate::explain`]: an entry id or a [`Refusal`], never frame
//!   bytes and never convertible into a [`GatedFrame`]),
//! * [`VendorRequest`], [`VendorData`], [`VendorDirection`] (an inert request that bridge code builds) and
//!   [`GatedVendorRequest`] (private constructor).
//!
//! # Decision
//!
//! * The read path admits the enabled `read_allowlist` entries. The write path admits the enabled `write_set`
//!   entries plus the read path: `write_set` is tried first, then `read_allowlist`, each in dictionary order, and the
//!   first admitting entry is named.
//! * An entry is enabled when it has no opt-in, or when its opt-in is enabled and the opt-in's `paths` contain the
//!   path. A target identity removes the entries whose `targets` do not contain it.
//! * An entry admits when its kit matcher matches (a structured matcher checks the framing and the checksum of its
//!   layout first), every session bound it names holds, and its refinement (if any) accepts.
//! * Deny wins: a frame that matches a deny entry is refused unless every admitting entry is in that entry's
//!   `except` list. Deny entries ignore session bounds (a bound never lifts a deny).
//! * Otherwise the refusal names the first entry that matched but was not enabled (`OptInDisabled`) or that a session
//!   bound refused (`BoundExceeded`), else `NotAdmitted`.
//!
//! # The padded request form (schema 0.3.22, capability P38, ADR 0033 approval (a))
//!
//! * An allow entry with a `request_framing` (a `fixed_padded` framing of the dictionary) decides only a frame that
//!   passes the strict check of that framing ([`crate::fixed_padded::FixedPadded::strict_valid`]: exactly its size, a
//!   valid length inside the frame, only the pad byte from the valid length up to the checksum, the sum8 of the
//!   declared coverage only). Its match, opt-in, targets, session bounds and refinement then decide on the valid
//!   bytes, exactly as for an unpadded frame. A frame that fails the check does not match the entry, so the entry never
//!   admits the unpadded valid bytes. An entry without `request_framing` sees the whole frame.
//! * Deny entries see the whole frame and, for every framing an allow entry names whose strict check the frame
//!   passes, its valid bytes: a match on either denies (the `except` rule is unchanged). The gated frame is always the
//!   whole frame.
//!
//! # Credential frames (schema 0.3.33, P60, ADR 0040 WP-A2)
//!
//! * The `credential_allowlist` entries admit only the unlock and re-lock frames of a declared unlock entry. They
//!   decide only in a gate built with the kit's per-run secret marker ([`Gate::new_with_secret`], in
//!   `credential.rs`): the driver builds it from the secret the caller supplied for the run. The marker holds no secret
//!   value; the gate never sees the secret.
//! * In a marked gate a credential entry admits a frame when the gate's path is a path of its unlock entry and its
//!   structured match holds (the framing and the checksum of its layout included). It is tried after the write set
//!   and the read allowlist; the first admitting entry is named. Deny entries still win unless they list the entry in
//!   `except`.
//! * Without the marker no credential entry decides: a credential frame gets the default refusal (`NotAdmitted`). No
//!   refusal kind is added, and the opt-ins, targets, bounds and every ordinary entry decide exactly as before.
//!   [`Gate::new`] and [`Gate::explain`] of an unmarked gate never admit a credential frame.
//!
//! # Vendor control requests (schema 0.3.3, ADR 0015)
//!
//! * The rules are the pack's `vendor_control` table. A [`VendorRequest`] is admitted on the gate's path only when an
//!   enabled `requests` entry whose `paths` contain that path matches its direction, request, value, index and
//!   length (the OUT data length or the IN length). The first such entry in dictionary order is named. A request
//!   entry is admitted on exactly its own `paths`: the write path does not add the read path here.
//! * An entry is enabled when it has no opt-in, or when its opt-in is enabled and the opt-in's `paths` contain the
//!   path. Targets and session bounds do not apply to vendor entries.
//! * Deny wins, always: a request that matches a `deny` entry is refused (`Denied`), whether or not an entry admits
//!   it. Vendor deny entries have no `except`.
//! * Otherwise the refusal names the first entry on the path that matched but was not enabled (`OptInDisabled`),
//!   else `NotAdmitted`.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::marker::PhantomData;

use serde::Deserialize;
use thiserror::Error;

use crate::action::Action;
use crate::error::{ProtoError, Result};
use crate::write_policy::Resolver;

mod credential;
mod explain;
mod frame;
pub(crate) mod layout;
mod matcher;
pub(crate) mod rules;
mod vendor;

pub use explain::Explanation;
pub use frame::GatedFrame;
pub use layout::{FieldValue, FrameView};
pub use vendor::{GatedVendorRequest, VendorData, VendorDirection, VendorRequest};

use matcher::{Env, Verdict};
use rules::{Entry, Rules};

/// The path of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GatePath {
    /// Reads: the read allowlist.
    Read,
    /// Writes: the write set plus the read path.
    Write,
}

impl fmt::Display for GatePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            GatePath::Read => "read",
            GatePath::Write => "write",
        })
    }
}

/// A named pack predicate. It is ANDed with the kit matcher of every entry that names it, so it can only narrow.
pub struct Refinement {
    /// The name entries use in `refinement`.
    pub name: &'static str,
    /// True when the frame may pass. It sees the frame through the entry's layout.
    pub accepts: fn(&FrameView<'_>) -> bool,
}

/// A compiled-in pack type: the source of the gate rules, the refinements and the image-policy resolvers. Used as a
/// generic parameter only.
pub trait GatePack {
    /// The pack's id: a lower-case dotted key (`[a-z0-9]+(\.[a-z0-9]+)*`). The driver of `rigpack-io` names the
    /// backup files and the sidecar's `pack` field with it and refuses an id of another form. It has no default.
    const ID: &'static str;
    /// The pack's `protocol.json`, embedded at compile time (`include_str!`).
    const PROTOCOL: &'static str;
    /// The refinements the dictionary names (each one named by at least one entry).
    const REFINEMENTS: &'static [Refinement];
    /// The resolvers the image policy names (each one named by a preserved part).
    const RESOLVERS: &'static [Resolver];
}

/// The run-time inputs of a gate. They only narrow it.
#[derive(Debug, Clone, Copy, Default)]
pub struct Session<'a> {
    /// Opt-ins to enable; each one must be declared.
    pub opt_ins: &'a [&'a str],
    /// The target identity: entries whose `targets` do not contain it are removed.
    pub target: Option<&'a str>,
    /// Named session bounds; they cap `address_range.hi`. A bound an entry names but the session lacks fails it.
    pub bounds: &'a [(&'a str, u64)],
}

/// Why the gate refused a frame or a vendor request.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Refusal {
    /// A deny entry matched.
    #[error("denied by {deny}")]
    Denied {
        /// The deny entry.
        deny: String,
    },
    /// No entry of the path admits the frame.
    #[error("not admitted on the {path} path")]
    NotAdmitted {
        /// The path.
        path: GatePath,
    },
    /// An entry matches, but its opt-in is not enabled on this path.
    #[error("{entry} needs the opt-in {opt_in} on this path")]
    OptInDisabled {
        /// The entry.
        entry: String,
        /// Its opt-in.
        opt_in: String,
    },
    /// An entry matches, but a session bound refuses the frame (or the session lacks the bound).
    #[error("{entry} exceeds the session bound {bound}")]
    BoundExceeded {
        /// The entry.
        entry: String,
        /// The bound.
        bound: String,
    },
}

/// An action of a machine after the gate: a `Send` becomes a [`GatedFrame`], everything else passes unchanged.
#[derive(Debug)]
pub enum GatedAction {
    /// A frame the gate admitted.
    Send(GatedFrame),
    /// Any other action.
    Other(Action),
}

/// The gate of one path, for the pack type `P`.
pub struct Gate<P: GatePack> {
    core: Core,
    pack: PhantomData<fn() -> P>,
}

/// What a gate holds; not generic, so that every branch is one piece of code.
struct Core {
    path: GatePath,
    rules: Rules,
    open: BTreeSet<String>,
    target: Option<String>,
    bounds: BTreeMap<String, u64>,
    refinements: &'static [Refinement],
    /// Built with the per-run secret marker: the credential entries decide (schema 0.3.33).
    marked: bool,
}

/// Load the rules of a pack type: its dictionary, checked, and the names it provides.
pub(crate) fn load_rules(
    protocol: &str,
    refinements: &[Refinement],
    resolvers: &[Resolver],
) -> Result<Rules> {
    let v: serde_json::Value = serde_json::from_str(protocol).map_err(|e| ProtoError::Spec {
        step: "protocol.json".to_string(),
        message: e.to_string(),
    })?;
    let rules = Rules::load(&v)?;
    let names: Vec<&str> = refinements.iter().map(|r| r.name).collect();
    let resolver_names: Vec<&str> = resolvers.iter().map(|r| r.name).collect();
    rules.bind(&names, &resolver_names)?;
    Ok(rules)
}

impl Core {
    fn new(
        rules: Rules,
        refinements: &'static [Refinement],
        path: GatePath,
        session: &Session<'_>,
    ) -> Result<Core> {
        let mut open = BTreeSet::new();
        for o in session.opt_ins {
            let Some(paths) = rules.opt_ins.get(*o) else {
                return Err(ProtoError::Rules {
                    id: o.to_string(),
                    message: "enabling an undeclared opt-in".to_string(),
                });
            };
            if paths.contains(&path) {
                open.insert(o.to_string());
            }
        }
        Ok(Core {
            path,
            rules,
            open,
            target: session.target.map(str::to_string),
            bounds: session
                .bounds
                .iter()
                .map(|(k, v)| (k.to_string(), *v))
                .collect(),
            refinements,
            marked: false,
        })
    }

    /// The one evaluation of `frame` on this gate: the id of the admitting entry, or the refusal. [`Core::check`]
    /// maps it into a [`GatedFrame`]; [`Gate::explain`] reports it as an [`Explanation`] and creates nothing.
    fn evaluate(&self, frame: &[u8]) -> std::result::Result<String, Refusal> {
        decide(self, frame)
    }

    fn check(&self, frame: &[u8]) -> std::result::Result<GatedFrame, Refusal> {
        let id = self.evaluate(frame)?;
        // the verdict and the id are those of `evaluate`; an admitted unlock frame of a marked gate also carries the
        // byte ranges of its secret, so that every output can redact them (ADR 0040 WP-A3)
        let secret = if self.marked {
            let env = Env {
                layouts: &self.rules.layouts,
                bounds: &self.bounds,
            };
            credential::secret_of(self.path, &self.rules.credentials, &env, frame)
        } else {
            None
        };
        Ok(GatedFrame::new(frame.to_vec(), self.path, id).with_secret(secret))
    }

    fn check_vendor(
        &self,
        request: &VendorRequest,
    ) -> std::result::Result<GatedVendorRequest, Refusal> {
        decide_vendor(self.path, &self.rules, &self.open, request)
            .map(|id| GatedVendorRequest::new(request.clone(), self.path, id))
    }

    fn gate_actions(&self, actions: Vec<Action>) -> std::result::Result<Vec<GatedAction>, Refusal> {
        actions
            .into_iter()
            .map(|a| match a {
                Action::Send(f) => self.check(&f).map(GatedAction::Send),
                other => Ok(GatedAction::Other(other)),
            })
            .collect()
    }
}

impl<P: GatePack> Gate<P> {
    /// The gate of `path` for the pack type `P`, narrowed by `session`. Fails when the dictionary is invalid, the
    /// pack type's names do not fit it, or the session enables an undeclared opt-in.
    pub fn new(path: GatePath, session: &Session<'_>) -> Result<Gate<P>> {
        load_rules(P::PROTOCOL, P::REFINEMENTS, P::RESOLVERS)
            .and_then(|rules| Core::new(rules, P::REFINEMENTS, path, session))
            .map(Gate::wrap)
    }

    /// The gate of already loaded and bound rules (the tests of this crate use it for changed dictionaries).
    #[cfg(test)]
    pub(crate) fn with_rules(
        rules: Rules,
        refinements: &'static [Refinement],
        path: GatePath,
        session: &Session<'_>,
    ) -> Result<Gate<P>> {
        Core::new(rules, refinements, path, session).map(Gate::wrap)
    }

    fn wrap(core: Core) -> Gate<P> {
        Gate {
            core,
            pack: PhantomData,
        }
    }

    /// The path of this gate.
    pub fn path(&self) -> GatePath {
        self.core.path
    }

    /// Decide `frame`: a [`GatedFrame`] that names the admitting entry, or the [`Refusal`].
    pub fn check(&self, frame: &[u8]) -> std::result::Result<GatedFrame, Refusal> {
        self.core.check(frame)
    }

    /// Decide a vendor control `request`: a [`GatedVendorRequest`] that names the admitting entry, or the
    /// [`Refusal`]. The rules are the pack's `vendor_control` table; a pack without one admits no request.
    pub fn check_vendor(
        &self,
        request: &VendorRequest,
    ) -> std::result::Result<GatedVendorRequest, Refusal> {
        self.core.check_vendor(request)
    }

    /// Turn every `Send` of `actions` into a [`GatedFrame`]. The first refused frame ends the batch with its
    /// refusal; the caller then ends the run (nothing of the batch is sent).
    pub fn gate_actions(
        &self,
        actions: Vec<Action>,
    ) -> std::result::Result<Vec<GatedAction>, Refusal> {
        self.core.gate_actions(actions)
    }
}

fn decide(core: &Core, frame: &[u8]) -> std::result::Result<String, Refusal> {
    let Core {
        path,
        rules,
        open,
        target,
        bounds,
        refinements,
        marked,
    } = core;
    let (path, target) = (*path, target.as_deref());
    let env = Env {
        layouts: &rules.layouts,
        bounds,
    };
    let entries: Vec<&Entry> = match path {
        GatePath::Write => rules.write.iter().chain(&rules.read).collect(),
        GatePath::Read => rules.read.iter().collect(),
    };
    let mut admitters: Vec<&str> = Vec::new();
    let mut soft: Option<Refusal> = None;
    for e in entries {
        let removed =
            matches!((target, &e.targets), (Some(t), Some(ts)) if !ts.iter().any(|x| x == t));
        if removed {
            continue;
        }
        let subject = match &e.framing {
            None => frame,
            Some(f) => match f.strict_valid(frame) {
                Some(valid) => valid,
                None => continue,
            },
        };
        let (verdict, view) = e.matcher.eval(subject, &env);
        let closed = e.opt_in.as_ref().filter(|o| !open.contains(*o));
        let refusal = match (verdict, closed) {
            (Verdict::No, _) => continue,
            (_, Some(o)) => Refusal::OptInDisabled {
                entry: e.id.clone(),
                opt_in: o.clone(),
            },
            (Verdict::Bound(b), None) => Refusal::BoundExceeded {
                entry: e.id.clone(),
                bound: b.to_string(),
            },
            (Verdict::Yes, None) => {
                let accepts = refinements
                    .iter()
                    .filter(|r| e.refinement.as_deref() == Some(r.name))
                    .all(|r| (r.accepts)(&view));
                if accepts {
                    admitters.push(&e.id);
                }
                continue;
            }
        };
        soft.get_or_insert(refusal);
    }
    if *marked {
        admitters.extend(credential::admitting(path, &rules.credentials, &env, frame));
    }
    let subjects: Vec<&[u8]> = std::iter::once(frame)
        .chain(rules.padded.iter().filter_map(|f| f.strict_valid(frame)))
        .collect();
    for d in &rules.deny {
        let lifted =
            !admitters.is_empty() && admitters.iter().all(|a| d.except.iter().any(|x| x == a));
        let matched = subjects
            .iter()
            .any(|s| d.matcher.eval(s, &env).0 != Verdict::No);
        if matched && !lifted {
            return Err(Refusal::Denied { deny: d.id.clone() });
        }
    }
    match (admitters.first(), soft) {
        (Some(id), _) => Ok(id.to_string()),
        (None, Some(r)) => Err(r),
        (None, None) => Err(Refusal::NotAdmitted { path }),
    }
}

fn decide_vendor(
    path: GatePath,
    rules: &Rules,
    open: &BTreeSet<String>,
    request: &VendorRequest,
) -> std::result::Result<String, Refusal> {
    if let Some(d) = rules.vendor_deny.iter().find(|d| d.matches(request)) {
        return Err(Refusal::Denied { deny: d.id.clone() });
    }
    let mut soft: Option<Refusal> = None;
    for e in rules.vendor.iter().filter(|e| e.paths.contains(&path)) {
        if !e.matches(request) {
            continue;
        }
        match e.opt_in.as_ref().filter(|o| !open.contains(*o)) {
            None => return Ok(e.id.clone()),
            Some(o) => {
                soft.get_or_insert(Refusal::OptInDisabled {
                    entry: e.id.clone(),
                    opt_in: o.clone(),
                });
            }
        }
    }
    Err(soft.unwrap_or(Refusal::NotAdmitted { path }))
}
