//! The session loop over a stream transport, and the reconnect.
//!
//! A session starts its machine, gates every action batch on the session's path, applies `Configure` as a typed
//! line [`Control`] and keeps `inter_frame_ms` between two sends, waits for answers until the machine's deadline
//! on the transport's clock, and hands the machine bytes and ticks until it ends with `Done` or `Failed`.
//!
//! A disconnect ends the session in the driver, whatever the machine answers: the machine is asked once for its
//! failure, and no further frame reaches that link. On the write path the session ends with `write-disconnected`;
//! on a read path a machine that answers with frames ends it with `send-after-disconnect`, one that answers with its
//! failure with `machine-failed`.

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::{
    Action, ApprovedImage, Failure, GatePath, GatedAction, Identity, Machine, Millis, Outcome,
    Reason, Refusal,
};

use super::{Clock, PackFns};
use crate::error::{DriverError, IoError};
use crate::transport::{Control, Opener, StreamTransport};

/// A gate of one path, as a function of an action batch.
pub(crate) type GateFn = Box<dyn Fn(Vec<Action>) -> Result<Vec<GatedAction>, Refusal>>;

/// How a batch ended.
enum Step {
    Wait,
    Done(Vec<u8>),
    Failed(Failure),
}

struct Session<'a> {
    link: Box<dyn StreamTransport>,
    clock: &'a mut dyn Clock,
    gate: GateFn,
    path: GatePath,
    digest: &'a str,
    deadline: Millis,
    next_send: Millis,
    spacing: Millis,
}

/// A read session: the image the read machine of `identity` reads over the read path.
pub(crate) fn read(
    pack: &PackFns,
    identity: &Identity,
    link: Box<dyn StreamTransport>,
    clock: &mut dyn Clock,
    name: &'static str,
) -> Result<Vec<u8>, DriverError> {
    (pack.read)(identity)
        .and_then(|m| (pack.gate)(GatePath::Read, identity).map(|g| (m, g)))
        .map_err(DriverError::Pack)
        .and_then(|(mut m, gate)| {
            Session::new(link, clock, gate, GatePath::Read, "").drive(&mut *m, name)
        })
}

/// The write session of an approved image over the write path. Its `SaveBackup` must have the digest `saved`. A
/// disconnect ends it with `write-disconnected`, whatever the write machine answers.
pub(crate) fn write(
    pack: &PackFns,
    identity: &Identity,
    image: ApprovedImage,
    link: Box<dyn StreamTransport>,
    clock: &mut dyn Clock,
    saved: &str,
) -> Result<(), DriverError> {
    (pack.write)(identity, image)
        .and_then(|m| (pack.gate)(GatePath::Write, identity).map(|g| (m, g)))
        .map_err(DriverError::Pack)
        .and_then(|(mut m, gate)| {
            Session::new(link, clock, gate, GatePath::Write, saved).drive(&mut *m, "write")
        })
        .map(drop)
}

/// Open the line again: at most `attempts` times, each after `delay` milliseconds on the clock. Returns the line and
/// the attempt that opened it (1 for the first).
pub(crate) fn reconnect(
    opener: &mut dyn Opener,
    clock: &mut dyn Clock,
    attempts: u32,
    delay: Millis,
) -> Result<(Box<dyn StreamTransport>, u32), DriverError> {
    for n in 1..=attempts {
        clock.sleep(delay);
        if let Ok(link) = opener.open() {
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
        link: Box<dyn StreamTransport>,
        clock: &'a mut dyn Clock,
        gate: GateFn,
        path: GatePath,
        digest: &'a str,
    ) -> Session<'a> {
        Session {
            link,
            clock,
            gate,
            path,
            digest,
            deadline: 0,
            next_send: 0,
            spacing: 0,
        }
    }

    /// Run `machine` to its end: the image of a read (empty for a write), or the error.
    fn drive(
        mut self,
        machine: &mut dyn Machine,
        name: &'static str,
    ) -> Result<Vec<u8>, DriverError> {
        let mut actions = machine.start(self.link.now());
        loop {
            let path = self.path;
            let gated = (self.gate)(actions)
                .map_err(|refusal| DriverError::GateRefused { path, refusal })?;
            let next = match self.perform(gated) {
                Ok(Step::Wait) => self.receive(machine),
                Ok(Step::Done(image)) => return Ok(image),
                Ok(Step::Failed(failure)) => {
                    return Err(DriverError::MachineFailed {
                        session: name,
                        failure,
                    })
                }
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
