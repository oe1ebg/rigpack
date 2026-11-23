//! The one session loop, over a stream or a packet link ([`super::link`]), and the reconnect.
//!
//! A session starts its machine, gates every action batch on the session's path, applies `Configure` as a typed
//! line [`Control`] and keeps `inter_frame_ms` between two sends, waits for answers until the machine's deadline
//! on the link's clock, and hands the machine bytes and ticks until it ends with `Done` or `Failed`.
//!
//! The whole batch is gated before anything in it is performed: a refused frame ends the session, and nothing of
//! its batch is sent. On the write path every frame the gate admitted is shown to the pack's `announced` hook, in
//! batch order. A frame that announces a session bound narrows it: the gate of the rest of the session, the rest of
//! the same batch included, is rebuilt from the pack's static session with that bound set to the announced value. A
//! bound only narrows: an announced value above the bound in force, or a bound the static session lacks, ends the
//! write session before the announcing frame is sent (`announced-bound`). The narrowing lasts for that write session
//! only.
//!
//! A disconnect ends the session in the driver, whatever the machine answers: the machine is asked once for its
//! failure, and no further frame reaches that link. On the write path the session ends with `write-disconnected`;
//! on a read path a machine that answers with frames ends it with `send-after-disconnect`, one that answers with its
//! failure with `machine-failed`.
//!
//! A `Configure` is applied wherever the machine emits it, in batch order: at the start, and after an accepted
//! rate-change answer (schema 0.3.2), so the new line settings are in force before the next frame is sent. Nothing
//! else changes, and nothing is retried or reopened. A probe session of the rate search ([`probe`]) runs on a line
//! the search has set; a probe batch with a `Configure` ends the search before anything of it is performed
//! (`probe-configure`).

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::{
    Action, ApprovedImage, Failure, GatePath, GatedAction, Identity, Machine, Millis, Outcome,
    Reason, Refusal,
};

use super::link::{Link, LinkOpener};
use super::{Clock, PackFns};
use crate::error::{DriverError, IoError};
use crate::transport::Control;

/// A gate of one path, as a function of an action batch.
pub(crate) type GateFn = Box<dyn Fn(Vec<Action>) -> Result<Vec<GatedAction>, Refusal>>;

/// The session bounds a write session narrowed: name and value in force.
pub(crate) type Narrowed = Vec<(&'static str, u64)>;

/// How a run of a machine ended: its image (empty unless a read), or its failure.
pub(crate) type Ended = Result<Vec<u8>, Failure>;

/// How a batch ended.
enum Step {
    Wait,
    Done(Vec<u8>),
    Failed(Failure),
}

struct Session<'a> {
    link: &'a mut dyn Link,
    clock: &'a mut dyn Clock,
    pack: &'a PackFns,
    identity: &'a Identity,
    gate: GateFn,
    narrowed: Narrowed,
    path: GatePath,
    digest: &'a str,
    deadline: Millis,
    next_send: Millis,
    spacing: Millis,
    probe: bool,
}

/// A machine failure of a session `name` as a driver error.
fn failed(name: &'static str) -> impl Fn(Ended) -> Result<Vec<u8>, DriverError> {
    move |ended| {
        ended.map_err(|failure| DriverError::MachineFailed {
            session: name,
            failure,
        })
    }
}

/// A read session: the image the read machine of `identity` reads over the read path.
pub(crate) fn read(
    pack: &PackFns,
    identity: &Identity,
    mut link: Box<dyn Link>,
    clock: &mut dyn Clock,
    name: &'static str,
) -> Result<Vec<u8>, DriverError> {
    (pack.read)(identity)
        .and_then(|m| (pack.gate)(GatePath::Read, identity, &[]).map(|g| (m, g)))
        .map_err(DriverError::Pack)
        .and_then(|(mut m, gate)| {
            Session::new(
                &mut *link,
                clock,
                (pack, identity),
                gate,
                GatePath::Read,
                "",
            )
            .drive(&mut *m, name)
        })
        .and_then(failed(name))
}

/// One probe of the rate search on `link`, which the search has set to the candidate rate: the pack's probe machine
/// behind the read-path gate of the empty session. `Ok(Ok(_))`: the radio answered; `Ok(Err(_))`: the probe failed
/// (no answer); an error ends the search (a refused frame, a disconnect, a `Configure`, a transport fault).
pub(crate) fn probe(
    pack: &PackFns,
    link: &mut dyn Link,
    clock: &mut dyn Clock,
) -> Result<Ended, DriverError> {
    let identity = Identity {
        model: String::new(),
        firmware: String::new(),
        size: 0,
    };
    (pack.probe)()
        .and_then(|m| (pack.probe_gate)().map(|g| (m, g)))
        .map_err(DriverError::Pack)
        .and_then(|(mut m, gate)| {
            let mut s = Session::new(link, clock, (pack, &identity), gate, GatePath::Read, "");
            s.probe = true;
            s.drive(&mut *m, "probe")
        })
}

/// The write session of an approved image over the write path. Its `SaveBackup` must have the digest `saved`. A
/// disconnect ends it with `write-disconnected`, whatever the write machine answers.
pub(crate) fn write(
    pack: &PackFns,
    identity: &Identity,
    image: ApprovedImage,
    mut link: Box<dyn Link>,
    clock: &mut dyn Clock,
    saved: &str,
) -> Result<(), DriverError> {
    (pack.write)(identity, image)
        .and_then(|m| (pack.gate)(GatePath::Write, identity, &[]).map(|g| (m, g)))
        .map_err(DriverError::Pack)
        .and_then(|(mut m, gate)| {
            Session::new(
                &mut *link,
                clock,
                (pack, identity),
                gate,
                GatePath::Write,
                saved,
            )
            .drive(&mut *m, "write")
        })
        .and_then(failed("write"))
        .map(drop)
}

/// Open the link again: at most `attempts` times, each after `delay` milliseconds on the clock. Returns the link and
/// the attempt that opened it (1 for the first).
pub(crate) fn reconnect(
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
    attempts: u32,
    delay: Millis,
) -> Result<(Box<dyn Link>, u32), DriverError> {
    for n in 1..=attempts {
        clock.sleep(delay);
        if let Ok(link) = opener.open_link() {
            return Ok((link, n));
        }
    }
    Err(DriverError::ReconnectExhausted { attempts })
}

/// The write machine's backup against the saved one.
fn check_digest(saved: &str, backup: &[u8]) -> Result<(), DriverError> {
    let got = sha256_hex(backup);
    if got == saved {
        Ok(())
    } else {
        Err(DriverError::BackupDigest {
            saved: saved.to_string(),
            got,
        })
    }
}

impl<'a> Session<'a> {
    fn new(
        link: &'a mut dyn Link,
        clock: &'a mut dyn Clock,
        (pack, identity): (&'a PackFns, &'a Identity),
        gate: GateFn,
        path: GatePath,
        digest: &'a str,
    ) -> Session<'a> {
        Session {
            link,
            clock,
            pack,
            identity,
            gate,
            narrowed: Vec::new(),
            path,
            digest,
            deadline: 0,
            next_send: 0,
            spacing: 0,
            probe: false,
        }
    }

    /// Run `machine` to its end: the image of a read (empty for a write) or the machine's failure, or the error that
    /// ended the session.
    fn drive(
        mut self,
        machine: &mut dyn Machine,
        name: &'static str,
    ) -> Result<Ended, DriverError> {
        let mut actions = machine.start(self.link.now());
        loop {
            if self.probe && actions.iter().any(|a| matches!(a, Action::Configure(_))) {
                return Err(DriverError::ProbeConfigure);
            }
            let gated = self.gate_batch(actions)?;
            let next = match self.perform(gated) {
                Ok(Step::Wait) => self.receive(machine),
                Ok(Step::Done(image)) => return Ok(Ok(image)),
                Ok(Step::Failed(failure)) => return Ok(Err(failure)),
                Err(e) => Err(e),
            };
            actions = match next {
                Ok(actions) => actions,
                Err(DriverError::Io(IoError::Disconnected)) => {
                    return Err(self.disconnected(machine, name))
                }
                Err(e) => return Err(e),
            };
        }
    }

    /// Gate a whole batch, one action after the other, before anything in it is performed. On the write path a
    /// frame that announces a bound narrows the gate of every later action.
    fn gate_batch(&mut self, actions: Vec<Action>) -> Result<Vec<GatedAction>, DriverError> {
        let path = self.path;
        let mut out = Vec::with_capacity(actions.len());
        for action in actions {
            let gated = (self.gate)(vec![action])
                .map_err(|refusal| DriverError::GateRefused { path, refusal })?;
            gated.iter().try_for_each(|g| self.narrow(g))?;
            out.extend(gated);
        }
        Ok(out)
    }

    /// Narrow the write gate when `gated` is a frame that announces a session bound. The announced value must not
    /// exceed the bound in force, and the static session must have the bound.
    fn narrow(&mut self, gated: &GatedAction) -> Result<(), DriverError> {
        let announced = match (self.path, gated) {
            (GatePath::Write, GatedAction::Send(frame)) => (self.pack.announced)(frame.bytes()),
            _ => None,
        };
        let Some((bound, value)) = announced else {
            return Ok(());
        };
        let limit = self
            .narrowed
            .iter()
            .find(|(name, _)| *name == bound)
            .map(|&(_, v)| v)
            .or_else(|| {
                (self.pack.bounds)(self.identity)
                    .into_iter()
                    .find(|(name, _)| name == bound)
                    .map(|(_, v)| v)
            });
        match limit {
            Some(limit) if value <= limit => {
                self.narrowed.retain(|(name, _)| *name != bound);
                self.narrowed.push((bound, value));
                self.gate = (self.pack.gate)(GatePath::Write, self.identity, &self.narrowed)
                    .map_err(DriverError::Pack)?;
                Ok(())
            }
            limit => Err(DriverError::AnnouncedBound {
                bound: bound.to_string(),
                announced: value,
                limit,
            }),
        }
    }

    /// The link reported a disconnect: the session ends here, and nothing more is sent on it. The machine is asked
    /// once for its failure; a `Send` in its answer is never gated or sent.
    fn disconnected(&self, machine: &mut dyn Machine, name: &'static str) -> DriverError {
        let answer = machine.disconnected();
        let frames = answer
            .iter()
            .filter(|a| matches!(a, Action::Send(_)))
            .count();
        let failure = answer
            .into_iter()
            .find_map(|a| match a {
                Action::Failed(failure) => Some(failure),
                _ => None,
            })
            .unwrap_or_else(|| Failure {
                reason: Reason::Disconnected,
                step: name.to_string(),
                address: None,
                key: None,
            });
        match (self.path, frames) {
            (GatePath::Write, _) => DriverError::WriteDisconnected { failure },
            (GatePath::Read, 0) => DriverError::MachineFailed {
                session: name,
                failure,
            },
            (GatePath::Read, frames) => DriverError::SendAfterDisconnect {
                session: name,
                frames,
            },
        }
    }

    /// Carry out a gated batch in order.
    fn perform(&mut self, gated: Vec<GatedAction>) -> Result<Step, DriverError> {
        for action in gated {
            match action {
                GatedAction::Send(frame) => {
                    let now = self.link.now();
                    self.clock.sleep(self.next_send.saturating_sub(now));
                    self.link.send(frame).map_err(DriverError::Io)?;
                    self.next_send = self.link.now().saturating_add(self.spacing);
                }
                GatedAction::Other(Action::Configure(settings)) => {
                    self.spacing = settings.inter_frame_ms;
                    self.link
                        .apply(Control::Line(settings))
                        .map_err(DriverError::Io)?;
                }
                GatedAction::Other(Action::Wait(deadline)) => self.deadline = deadline,
                GatedAction::Other(Action::SaveBackup(backup)) => {
                    check_digest(self.digest, &backup)?;
                }
                GatedAction::Other(Action::Done(Outcome::Image(image))) => {
                    return Ok(Step::Done(image))
                }
                GatedAction::Other(Action::Done(_)) => return Ok(Step::Done(Vec::new())),
                GatedAction::Other(Action::Failed(failure)) => return Ok(Step::Failed(failure)),
                GatedAction::Other(_) => {}
            }
        }
        Ok(Step::Wait)
    }

    /// Wait for bytes until the deadline in force and hand the machine what arrived, or the timeout. A disconnect
    /// is an error the session loop ends on.
    fn receive(&mut self, machine: &mut dyn Machine) -> Result<Vec<Action>, DriverError> {
        match self.link.recv(self.deadline) {
            Ok(bytes) => Ok(machine.feed(&bytes, self.link.now())),
            Err(IoError::Timeout) => Ok(machine.tick(self.link.now())),
            Err(e) => Err(DriverError::Io(e)),
        }
    }
}
