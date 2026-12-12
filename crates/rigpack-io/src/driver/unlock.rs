//! The per-run secret and the unlock and re-lock steps of the driver (schema 0.3.33, P60, ADR 0040 WP-A2).
//!
//! * The secret is one explicit per-run input of the read and write entries ([`super::Driver::with_secret`]). Before
//!   anything opens (also in a dry run) [`admit`] checks it against the unlock entry that applies to the run's known
//!   identity on a path of the run: a required slot without a secret is `secret-missing`, a secret of the wrong
//!   encoding or length `secret-invalid`; neither names the value or its length. A secret for an identity that no
//!   unlock entry covers is dropped at once and the run goes on as without it.
//! * [`scoped`] holds the admitted secret for the run only and drops it when the run ends. Inside it, every session of
//!   the read and write flows on a path its unlock entry lists ([`session_unlock`]) runs behind a gate built with the
//!   per-run marker (`Gate::new_with_secret`) and starts with one unlock exchange; with a declared re-lock it ends with
//!   one re-lock exchange before its leave ([`super::exchange`]). Identify, probes, live get and set, side reads, files
//!   and the restore run outside the scope and never unlock.
//! * A session core's read and write entries make the same check when the core starts ([`Admission`], ADR 0040 WP-A4)
//!   and enter the same run state at each of its resumes ([`Scoped`]), so a pumped core unlocks as the driver does.
//! * The pack builds the unlock frame without the secret; the kit fills the declared field
//!   ([`rigpack_proto::UnlockEntry::fill_secret`]). The pack's compiled-in checks judge the answers.
//! * A refused, missing or late re-lock answer is noted for the run and the session goes on to its leave. No later
//!   session that leads to a write opens: before the write session has opened (a read, a write's backup read or drift
//!   check) the run ends there with `relock-failed`, before any further frame. Once the write session has opened, its
//!   write is kept: the read-back and the verification read that check it still run, and a run that would succeed then
//!   ends with `relock-failed`. It names the first session and step whose re-lock failed, lists every session whose
//!   re-lock failed and says whether the write was done and verified and is kept (the write session opened) or nothing
//!   further was written; either way it says the radio may be left unlocked.
//!
//! Nothing here holds a rule: the gate decides every frame.

use std::cell::RefCell;
use std::rc::Rc;

use rigpack_proto::machine::{Core, Flow, Resolved};
use rigpack_proto::{
    Action, GatePath, Identity, Machine, Millis, Outcome, Protocol, Reason, SecretValue,
    UnlockEntry, UnlockPath,
};

use super::exchange::GateFn;
use super::rules::protocol_of;
use super::PackFns;
use crate::capture::Watch;
use crate::error::DriverError;

/// The secret of the run in force on this thread, the re-locks that failed in it and whether its write session opened.
struct Run {
    secret: Rc<SecretValue>,
    /// Every session whose re-lock failed, with its declared re-lock step, in order.
    relock_failed: Vec<(String, String)>,
    /// A write-path session of the run has opened: from then on a failed re-lock no longer stops the sessions that
    /// read back and verify the write.
    wrote: bool,
}

impl Run {
    /// The run's end after a failed re-lock: the first session and step whose re-lock failed, every session whose
    /// re-lock failed in order, and whether the write session opened. It is the run's result only when the run would
    /// otherwise succeed or a session is stopped before the write, so `written` means the write was done and verified.
    fn relock_error(&self) -> Option<DriverError> {
        self.relock_failed
            .first()
            .map(|(session, step)| DriverError::RelockFailed {
                session: session.clone(),
                step: step.clone(),
                sessions: self.relock_failed.iter().map(|(s, _)| s.clone()).collect(),
                written: self.wrote,
            })
    }
}

thread_local! {
    /// The run in force ([`scoped`]): none outside a read or write run that admitted a secret.
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
}

/// The run that was in force before a scoped run: put back when the scoped run ends, also by a panic.
struct Outer(Option<Run>);

impl Drop for Outer {
    fn drop(&mut self) {
        let outer = self.0.take();
        RUN.with(|r| r.replace(outer));
    }
}

/// The pack's protocol and its unlock entry that applies to `identity` on one of `paths`.
fn applicable(
    pack: &PackFns,
    identity: &Identity,
    paths: &[UnlockPath],
) -> Option<(Protocol, UnlockEntry)> {
    let protocol = protocol_of(pack.protocol).ok()?;
    let entry = paths
        .iter()
        .find_map(|p| protocol.unlock().for_identity(identity, *p).cloned())?;
    Some((protocol, entry))
}

/// The run's secret, checked before anything opens: `identity` is the run's known identity (none when it is not known
/// yet) and `paths` the paths of the run's sessions. `Ok(None)` when no unlock entry applies (a supplied secret is
/// dropped here) or the slot is optional and none was supplied. An admitted secret comes with the unlock entry that
/// admitted it, for the run's capture watch ([`Scoped::new`]).
pub(crate) fn admit(
    pack: &PackFns,
    identity: Option<&Identity>,
    paths: &[UnlockPath],
    secret: Option<SecretValue>,
) -> Result<Option<(SecretValue, UnlockEntry)>, DriverError> {
    let Some((_, entry)) = identity.and_then(|id| applicable(pack, id, paths)) else {
        return Ok(None);
    };
    let slot = &entry.secret;
    match secret {
        None if slot.required => Err(DriverError::SecretMissing {
            slot: slot.key.clone(),
            min: slot.min,
            max: slot.max,
            encoding: slot.encoding_name(),
        }),
        Some(s) if !slot.accepts(&s) => Err(DriverError::SecretInvalid {
            slot: slot.key.clone(),
            min: slot.min,
            max: slot.max,
            encoding: slot.encoding_name(),
        }),
        secret => Ok(secret.map(|s| (s, entry))),
    }
}

/// The run state of one admitted secret, carried between the calls that make up the run: the native driver enters it
/// once around the whole run ([`scoped`]), a session core ([`super::step::Core`]) at each of its resumes. It holds the
/// secret, the failed re-locks and whether the write session opened; dropping it drops the secret.
///
/// It also holds the run's capture watch ([`crate::capture::Watch`]) from its creation to its end: while it lives,
/// every capture tap on this thread redacts the secret's padded and plain forms in the received bytes. The watch is
/// not tied to [`Scoped::within`], because a session core's pump does its transport I/O between resumes.
pub(crate) struct Scoped(Option<Run>, #[allow(dead_code)] Watch);

impl Scoped {
    /// The run state of `secret`, admitted by `entry`, before anything of the run happened. The run's capture watch
    /// starts here.
    pub(crate) fn new(secret: SecretValue, entry: &UnlockEntry) -> Scoped {
        // the plain encoded form is the padded form's first `len` bytes; a secret wider than the field has neither
        // form, and no frame of the run can carry it (the fill refuses it before the session opens)
        let padded = entry.padded_secret(&secret);
        let mut plain = padded
            .as_ref()
            .map(|p| p[..secret.len()].to_vec())
            .unwrap_or_default();
        let watch = Watch::new(&entry.secret.key, padded, &plain);
        plain.fill(0);
        Scoped(
            Some(Run {
                secret: Rc::new(secret),
                relock_failed: Vec::new(),
                wrote: false,
            }),
            watch,
        )
    }

    /// Run `run` with this run in force on this thread, then take the run state back. The run that was in force before
    /// is put back unchanged, also by a panic.
    pub(crate) fn within<R>(&mut self, run: impl FnOnce() -> R) -> R {
        let _outer = Outer(RUN.with(|r| r.replace(self.0.take())));
        let result = run();
        self.0 = RUN.with(|r| r.borrow_mut().take());
        result
    }

    /// The run's end, and the secret dropped: a run that succeeds after a failed re-lock ends with `relock-failed`.
    pub(crate) fn finish<R>(mut self, result: Result<R, DriverError>) -> Result<R, DriverError> {
        let failed = self.0.take().and_then(|run| run.relock_error());
        match (result, failed) {
            (Ok(_), Some(e)) => Err(e),
            (result, _) => result,
        }
    }
}

/// Run `run` with `secret` as the run's secret, then drop it. A run that succeeds after a failed re-lock ends with
/// `relock-failed`. Without a secret `run` runs unchanged.
pub(crate) fn scoped<R>(
    secret: Option<(SecretValue, UnlockEntry)>,
    run: impl FnOnce() -> Result<R, DriverError>,
) -> Result<R, DriverError> {
    let Some((secret, entry)) = secret else {
        return run();
    };
    let mut scope = Scoped::new(secret, &entry);
    let result = scope.within(run);
    scope.finish(result)
}

/// A read run of `identity` with the caller's `secret`: [`admit`] on the read path, then `run` [`scoped`].
pub(crate) fn read_run<R>(
    pack: &PackFns,
    identity: &Identity,
    secret: Option<SecretValue>,
    run: impl FnOnce() -> Result<R, DriverError>,
) -> Result<R, DriverError> {
    admit(pack, Some(identity), &[UnlockPath::Read], secret).and_then(|s| scoped(s, run))
}

/// A write run of `image` with the caller's `secret`: [`admit`] for the image's identity on both paths (an image the
/// pack cannot tell drops the secret; the run then refuses it), then `run` [`scoped`].
pub(crate) fn write_run<R>(
    pack: &PackFns,
    image: Vec<u8>,
    secret: Option<SecretValue>,
    run: impl FnOnce(Vec<u8>) -> Result<R, DriverError>,
) -> Result<R, DriverError> {
    let identity = (pack.identity)(&image);
    let paths = [UnlockPath::Read, UnlockPath::Write];
    admit(pack, identity.as_ref(), &paths, secret).and_then(|s| scoped(s, || run(image)))
}

/// The secret check of a session core's read or write entry ([`super::step::Core::with_secret`]): the check of
/// [`read_run`] or [`write_run`], made when the core starts, before its first step.
pub(crate) struct Admission {
    pack: PackFns,
    identity: Option<Identity>,
    paths: &'static [UnlockPath],
}

impl Admission {
    /// The check of a read of `identity`: on the read path, as [`read_run`].
    pub(crate) fn read(pack: &PackFns, identity: &Identity) -> Admission {
        Admission {
            pack: *pack,
            identity: Some(identity.clone()),
            paths: &[UnlockPath::Read],
        }
    }

    /// The check of a write of `image`: the image's identity on both paths, as [`write_run`].
    pub(crate) fn write(pack: &PackFns, image: &[u8]) -> Admission {
        Admission {
            pack: *pack,
            identity: (pack.identity)(image),
            paths: &[UnlockPath::Read, UnlockPath::Write],
        }
    }

    /// [`admit`] `secret`: the run state of an admitted secret, none when the run goes on without one.
    pub(crate) fn admit(self, secret: Option<SecretValue>) -> Result<Option<Scoped>, DriverError> {
        admit(&self.pack, self.identity.as_ref(), self.paths, secret)
            .map(|s| s.map(|(secret, entry)| Scoped::new(secret, &entry)))
    }
}

/// What the `Debug` output of a driver shows of its secret: whether one is held, never a byte or a length.
pub(crate) fn held(held: bool) -> &'static str {
    match held {
        true => "<held>",
        false => "<none>",
    }
}

/// Note that the re-lock of `session` at `step` failed; every one is kept, the first one is reported.
pub(crate) fn note_relock_failed(session: &str, step: &str) {
    RUN.with(|r| {
        r.borrow_mut().iter_mut().for_each(|run| {
            run.relock_failed
                .push((session.to_string(), step.to_string()));
        })
    });
}

/// The sessions whose re-lock failed in the run in force, with their steps, in order (none outside a run).
#[cfg(test)]
pub(crate) fn relocks_failed() -> Vec<(String, String)> {
    RUN.with(|r| {
        r.borrow()
            .as_ref()
            .map(|run| run.relock_failed.clone())
            .unwrap_or_default()
    })
}

/// Whether a session on `path` may open in the run in force: after a failed re-lock no session opens until the write
/// session has; the read-back and the verification read after it still do. A write-path session marks the write.
fn may_open(path: GatePath) -> Result<Option<Rc<SecretValue>>, DriverError> {
    RUN.with(|r| {
        let mut run = r.borrow_mut();
        let Some(run) = run.as_mut() else {
            return Ok(None);
        };
        if let Some(e) = run.relock_error().filter(|_| !run.wrote) {
            return Err(e);
        }
        run.wrote |= path == GatePath::Write;
        Ok(Some(Rc::clone(&run.secret)))
    })
}

/// The unlock and re-lock exchanges of one session, with the marked gate's secret.
pub(crate) struct SessionUnlock {
    /// The secret of the run, for the marked gate of the session (a write session rebuilds it when it narrows).
    pub(crate) secret: Rc<SecretValue>,
    /// The unlock exchange; it sends the filled unlock frame once.
    pub(crate) unlock: Box<dyn Machine>,
    /// The re-lock exchange, when the entry declares a re-lock.
    pub(crate) relock: Option<Box<dyn Machine>>,
    /// The declared unlock step.
    pub(crate) unlock_step: String,
    /// The declared re-lock step (empty without one).
    pub(crate) relock_step: String,
}

/// The unlock of a session of `identity` on `path` in the run in force: `None` outside a scoped run, for an identity
/// or path no unlock entry covers, and for an identity or probe session (the caller decides that). The unlock frame
/// comes from the pack without the secret and is filled by the kit; a pack that supplies none, or a frame the secret
/// does not fit, is an error before the session opens anything. After a failed re-lock and before the write session
/// has opened, every session ends here with `relock-failed` ([`may_open`]).
pub(crate) fn session_unlock(
    pack: &PackFns,
    identity: &Identity,
    path: GatePath,
) -> Result<Option<SessionUnlock>, DriverError> {
    let Some(secret) = may_open(path)? else {
        return Ok(None);
    };
    let upath = match path {
        GatePath::Read => UnlockPath::Read,
        GatePath::Write => UnlockPath::Write,
    };
    let Some((protocol, entry)) = applicable(pack, identity, &[upath]) else {
        return Ok(None);
    };
    let missing = |what: &str| {
        DriverError::Pack(rigpack_proto::ProtoError::Spec {
            step: format!("unlock {}", entry.key),
            message: format!(
                "the pack supplies no {what} frame for the model {}",
                identity.model
            ),
        })
    };
    let blank = (pack.unlock_frame)(identity, &entry).ok_or_else(|| missing("unlock"))?;
    let slot = &entry.secret;
    let invalid = DriverError::SecretInvalid {
        slot: slot.key.clone(),
        min: slot.min,
        max: slot.max,
        encoding: slot.encoding_name(),
    };
    let filled = entry.fill_secret(&blank, &secret).ok_or(invalid)?;
    let relock_frame = entry
        .relock
        .as_ref()
        .map(|_| (pack.relock_frame)(identity, &entry).ok_or_else(|| missing("re-lock")))
        .transpose()?;
    // the declared steps exist in a loaded protocol (its unlock loader checks them), so they resolve
    let relock_key = entry.relock.as_ref().map(|s| s.step.as_str());
    protocol
        .resolve(&entry.unlock.step)
        .and_then(|u| {
            relock_key
                .map(|k| protocol.resolve(k))
                .transpose()
                .map(|r| (u, r))
        })
        .map_err(DriverError::Pack)
        .map(|(unlock_step, relock_step)| {
            let exchange =
                |step: Resolved, frame: Vec<u8>, accepts: AnswerCheck, configure: bool| {
                    Box::new(Exchange1 {
                        core: Core::new(protocol.clone()),
                        step,
                        frame: Some(frame),
                        entry: entry.clone(),
                        accepts,
                        configure,
                    }) as Box<dyn Machine>
                };
            let relock = relock_step
                .zip(relock_frame)
                .map(|(step, frame)| exchange(step, frame, pack.accepts_relock, false));
            Some(SessionUnlock {
                secret,
                unlock: exchange(unlock_step, filled, pack.accepts_unlock, true),
                relock,
                unlock_step: entry.unlock.step.clone(),
                relock_step: relock_key.unwrap_or_default().to_string(),
            })
        })
}

/// The gate of a session: the marked gate when the session unlocks (with the subscription opt-in of a `subscribing`
/// read session), else the gate `plain` builds.
#[allow(clippy::too_many_arguments)]
pub(crate) fn session_gate(
    pack: &PackFns,
    path: GatePath,
    identity: &Identity,
    opt_in: Option<&str>,
    narrowed: &[(&'static str, u64)],
    subscribing: bool,
    unlock: Option<&SessionUnlock>,
    plain: impl FnOnce() -> Result<GateFn, rigpack_proto::ProtoError>,
) -> Result<GateFn, DriverError> {
    match unlock {
        Some(u) => (pack.marked_gate)(path, identity, opt_in, narrowed, subscribing, &u.secret),
        None => plain(),
    }
    .map_err(DriverError::Pack)
}

/// The pack's check of an unlock or re-lock answer.
pub(crate) type AnswerCheck = fn(&UnlockEntry, &[u8]) -> bool;

/// The machine of one unlock or re-lock exchange: one frame, its answer with the framing and timeout of the declared
/// step, judged by the pack's compiled-in check. It never repeats the frame and never retries: a refused, missing,
/// late or cut answer ends it with its failure. Unsolicited events are set aside by the machine core.
struct Exchange1 {
    core: Core,
    step: Resolved,
    frame: Option<Vec<u8>>,
    entry: UnlockEntry,
    accepts: AnswerCheck,
    configure: bool,
}

impl Flow for Exchange1 {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        if self.configure {
            self.core.configure(out);
        }
        let frame = self.frame.take().unwrap_or_default();
        self.core.send(out, now, &self.step, frame, (None, None));
    }

    fn answer(&mut self, frame: Vec<u8>, _now: Millis, out: &mut Vec<Action>) {
        if (self.accepts)(&self.entry, &frame) {
            self.core.finish(out, Outcome::Completed);
        } else {
            self.core.fail(out, Reason::Nak);
        }
    }
}
