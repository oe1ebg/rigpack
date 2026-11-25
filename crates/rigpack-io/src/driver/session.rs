//! The one session loop ([`run_session`]), over a [`SessionLink`] (a stream or a packet link, [`super::link`]), and
//! the reconnect.
//!
//! A session starts its machine, gates every action batch on the session's path, applies `Configure` as a typed
//! line [`Control`] and keeps `inter_frame_ms` between two sends, waits for answers until the machine's deadline
//! on the link's clock, and hands the machine bytes and ticks until it ends with `Done` or `Failed`.
//!
//! The whole batch is gated before anything in it is performed: a refused frame ends the session, and nothing of
//! its batch is sent (`gate-refused`). A `Configure` whose rate the pack does not declare (its `transport` rate, its
//! `rate_search` candidates, its `rate_change` rate) ends the session the same way, while the batch is gated
//! (`configure-rate`): nothing of that batch is sent or applied. On the write path every frame the gate admitted is
//! shown to the pack's `announced` hook, in batch order. A frame that announces a session bound narrows it: the gate
//! of the rest of the session, the rest of the same batch included, is rebuilt from the pack's static session with
//! that bound set to the announced value. A bound only narrows: an announced value above the bound in force, or a
//! bound the static session lacks, ends the write session before the announcing frame is sent (`announced-bound`).
//! The narrowing lasts for that write session only.
//!
//! A write-path session needs a [`SavedBackup`]: its `SaveBackup` must have that backup's SHA-256 (`backup-digest`).
//! A read-path session has none, and any `SaveBackup` ends it with `backup-digest`.
//!
//! A disconnect ends the session in the driver, whatever the machine answers: the machine is asked once for its
//! failure, and no further frame reaches that link. On the write path the session ends with `write-disconnected`;
//! on a read path a machine that answers with frames ends it with `send-after-disconnect`, one that answers with its
//! failure with `machine-failed`.
//!
//! A link behind a bridge maps a control to inert vendor requests ([`SessionLink::vendor_requests`], ADR 0015). The
//! session gates every one of them with the gate of its path and session while it gates the batch, before anything
//! of the batch is performed, and then hands them to the link in order in place of applying the control. A refused
//! request ends the session as `gate-refused`: nothing of that control, of its batch or after it reaches the link.
//! The rate search gates the line setting of each candidate with the read-path gate of the empty session the same way.
//!
//! A declared `Configure` is applied wherever the machine emits it, in batch order: at the start, and after an
//! accepted rate-change answer (schema 0.3.2), so the new line settings are in force before the next frame is sent.
//! Nothing else changes, and nothing is retried or reopened. A probe session of the rate search ([`probe`]) runs on a
//! line the search has set; a probe batch with a `Configure` ends the search before anything of it is performed
//! (`probe-configure`).
//!
//! The identify session ([`identify`], ADR 0023) runs on this loop too, on the read path behind the gate of the empty
//! session; every rule of a read-path session applies to it unchanged.

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::{
    Action, ApprovedImage, DriverPack, Failure, Gate, GatePack, GatePath, GatedAction,
    GatedVendorRequest, Identity, Machine, Millis, Outcome, Reason, Refusal, TransportSettings,
    VendorRequest,
};

use super::backup::SavedBackup;
use super::link::{LinkOpener, SessionLink};
use super::{protocol_of, Clock, Driver, PackFns};
use crate::error::{DriverError, IoError};
use crate::transport::Control;

/// A gate of one path: its decision on an action batch and on a vendor request.
pub(crate) trait PathGate {
    /// [`Gate::gate_actions`].
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal>;
    /// [`Gate::check_vendor`].
    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal>;
}

impl<P: GatePack> PathGate for Gate<P> {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        self.gate_actions(actions)
    }

    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        self.check_vendor(request)
    }
}

/// The gate of one path of a pack.
pub(crate) type GateFn = Box<dyn PathGate>;

/// An action after the gate: a gated action, or a `Configure` with the gated vendor requests that carry out its line
/// setting on the link (none when the link applies the control itself).
enum Ready {
    Action(GatedAction),
    Configure(TransportSettings, Vec<GatedVendorRequest>),
}

/// Gate the vendor requests that carry out `control` on `link`, every one before any is performed: the gated
/// requests in order (none when the link applies the control itself), or the refusal of the first one.
pub(crate) fn gate_control(
    link: &dyn SessionLink,
    gate: &dyn PathGate,
    path: GatePath,
    control: &Control,
) -> Result<Vec<GatedVendorRequest>, DriverError> {
    link.vendor_requests(control)
        .map_err(DriverError::Io)?
        .iter()
        .map(|r| {
            gate.vendor(r)
                .map_err(|refusal| DriverError::GateRefused { path, refusal })
        })
        .collect()
}

/// Carry out `control` on `link`: the gated vendor requests in order, or (none) the control itself.
pub(crate) fn apply_control(
    link: &mut dyn SessionLink,
    control: Control,
    gated: Vec<GatedVendorRequest>,
) -> Result<(), DriverError> {
    if gated.is_empty() {
        return link.apply(control).map_err(DriverError::Io);
    }
    for request in gated {
        link.vendor(request).map_err(DriverError::Io)?;
    }
    Ok(())
}

/// The session bounds a write session narrowed: name and value in force.
pub(crate) type Narrowed = Vec<(&'static str, u64)>;

/// The gate path of a session, and on the write path the backup the kit saved before it.
#[derive(Debug, Clone, Copy)]
pub enum SessionPath<'a> {
    /// The read path: the pack's `read_allowlist`. A `SaveBackup` ends the session (`backup-digest`).
    Read,
    /// The write path: the pack's `write_set` plus the read path. The machine's `SaveBackup` must have the SHA-256
    /// of this backup.
    Write(&'a SavedBackup),
}

/// How a session ended when no rule ended it: the machine's outcome (`Done`) or its failure (`Failed`), and the
/// frames sent on the link.
#[derive(Debug, Clone, PartialEq)]
pub struct SessionEnd {
    /// `Ok` with the outcome of `Done`, `Err` with the failure of `Failed`.
    pub outcome: Result<Outcome, Failure>,
    /// The frames sent.
    pub frames: usize,
}

/// How a batch ended.
enum Step {
    Wait,
    End(Result<Outcome, Failure>),
}

struct Session<'a> {
    link: &'a mut dyn SessionLink,
    clock: &'a mut dyn Clock,
    pack: &'a PackFns,
    identity: &'a Identity,
    gate: GateFn,
    narrowed: Narrowed,
    path: GatePath,
    digest: &'a str,
    rates: Vec<u32>,
    deadline: Millis,
    next_send: Millis,
    spacing: Millis,
    frames: usize,
    probe: bool,
}

/// Run `machine` to its end on one gate path for `identity`, over `link`, waiting on `clock` (SPEC G3, R10): the
/// one session loop of rigpack. The gate is [`super::pack_gate`]`::<P>` of the path (on the write path narrowed by
/// the announced bounds); every action batch is gated as a whole before anything in it is performed. `name` names
/// the session in the errors (`backup`, `write`, `read-back`, `read`, or the caller's own).
///
/// Returns the machine's outcome or failure and the frames sent, or the error of the rule that ended the session:
/// `gate-refused`, `configure-rate`, `announced-bound`, `backup-digest`, `write-disconnected`,
/// `send-after-disconnect`, `machine-failed` (a read-path disconnect), `io`, `pack`.
pub fn run_session<P: DriverPack + 'static>(
    name: &'static str,
    path: SessionPath<'_>,
    identity: &Identity,
    machine: &mut dyn Machine,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
) -> Result<SessionEnd, DriverError> {
    run(
        &Driver::<P>::fns(),
        name,
        path,
        identity,
        machine,
        link,
        clock,
    )
}

/// [`run_session`] over the table of a pack's functions.
pub(crate) fn run(
    pack: &PackFns,
    name: &'static str,
    path: SessionPath<'_>,
    identity: &Identity,
    machine: &mut dyn Machine,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
) -> Result<SessionEnd, DriverError> {
    let (gate_path, digest) = match path {
        SessionPath::Read => (GatePath::Read, ""),
        SessionPath::Write(saved) => (GatePath::Write, saved.sha256()),
    };
    (pack.gate)(gate_path, identity, &[])
        .map_err(DriverError::Pack)
        .and_then(|gate| Session::new(link, clock, (pack, identity), gate, gate_path, digest))
        .and_then(|s| s.drive(machine, name))
}

/// The rates a `Configure` may set: the pack's `transport` rate, its `rate_search` candidates and its `rate_change`
/// rate, sorted.
pub(crate) fn declared_rates(protocol: &str) -> Result<Vec<u32>, DriverError> {
    protocol_of(protocol).map_err(DriverError::Pack).map(|p| {
        let mut rates: Vec<u32> = p
            .transport
            .map(|t| t.rate)
            .into_iter()
            .chain(p.rate_search.into_iter().flat_map(|s| s.rates))
            .chain(p.rate_change.map(|c| c.rate))
            .collect();
        rates.sort_unstable();
        rates.dedup();
        rates
    })
}

/// A machine failure of a session `name` as a driver error.
pub(crate) fn failed(name: &'static str) -> impl Fn(SessionEnd) -> Result<Outcome, DriverError> {
    move |end| {
        end.outcome.map_err(|failure| DriverError::MachineFailed {
            session: name,
            failure,
        })
    }
}

/// The image of a read's outcome; another outcome has none.
pub(crate) fn image_of(outcome: Outcome) -> Vec<u8> {
    match outcome {
        Outcome::Image(image) => image,
        _ => Vec::new(),
    }
}

/// A read session: the image the read machine of `identity` reads over the read path.
pub(crate) fn read(
    pack: &PackFns,
    identity: &Identity,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
    name: &'static str,
) -> Result<Vec<u8>, DriverError> {
    (pack.read)(identity)
        .map_err(DriverError::Pack)
        .and_then(|mut m| {
            run(
                pack,
                name,
                SessionPath::Read,
                identity,
                &mut *m,
                link,
                clock,
            )
        })
        .and_then(failed(name))
        .map(image_of)
}

/// One probe of the rate search on `link`, which the search has set to the candidate rate: the pack's probe machine
/// behind the read-path gate of the empty session, on the session loop of [`run_session`]. `Ok(Ok(_))`: the radio
/// answered; `Ok(Err(_))`: the probe failed (no answer); an error ends the search (a refused frame, a disconnect, a
/// `Configure`, a transport fault).
pub(crate) fn probe(
    pack: &PackFns,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
) -> Result<Result<Outcome, Failure>, DriverError> {
    let identity = Identity {
        model: String::new(),
        firmware: String::new(),
        size: 0,
    };
    (pack.probe)()
        .and_then(|m| (pack.probe_gate)().map(|g| (m, g)))
        .map_err(DriverError::Pack)
        .and_then(|(m, gate)| {
            Session::new(link, clock, (pack, &identity), gate, GatePath::Read, "").map(|s| (m, s))
        })
        .and_then(|(mut m, mut s)| {
            s.probe = true;
            s.drive(&mut *m, "probe")
        })
        .map(|end| end.outcome)
}

/// The identify session (ADR 0023): the pack's identify `machine` on `link` behind `gate`, the read-path gate of the
/// empty session, on this session loop. Its identity is empty (no bounds to narrow, nothing to compare), and it has
/// no saved backup, so any `SaveBackup` ends it (`backup-digest`).
pub(crate) fn identify(
    pack: &PackFns,
    machine: &mut dyn Machine,
    gate: GateFn,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
    name: &'static str,
) -> Result<SessionEnd, DriverError> {
    let identity = Identity {
        model: String::new(),
        firmware: String::new(),
        size: 0,
    };
    Session::new(link, clock, (pack, &identity), gate, GatePath::Read, "")
        .and_then(|s| s.drive(machine, name))
}

/// The write session of an approved image over the write path. Its `SaveBackup` must have the digest of `saved`. A
/// disconnect ends it with `write-disconnected`, whatever the write machine answers.
pub(crate) fn write(
    pack: &PackFns,
    identity: &Identity,
    image: ApprovedImage,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
    saved: &SavedBackup,
) -> Result<(), DriverError> {
    (pack.write)(identity, image)
        .map_err(DriverError::Pack)
        .and_then(|mut m| {
            let path = SessionPath::Write(saved);
            run(pack, "write", path, identity, &mut *m, link, clock)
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
) -> Result<(Box<dyn SessionLink>, u32), DriverError> {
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
    /// A session over `link` behind `gate`, with the declared rates of the pack.
    fn new(
        link: &'a mut dyn SessionLink,
        clock: &'a mut dyn Clock,
        (pack, identity): (&'a PackFns, &'a Identity),
        gate: GateFn,
        path: GatePath,
        digest: &'a str,
    ) -> Result<Session<'a>, DriverError> {
        declared_rates(pack.protocol).map(|rates| Session {
            link,
            clock,
            pack,
            identity,
            gate,
            narrowed: Vec::new(),
            path,
            digest,
            rates,
            deadline: 0,
            next_send: 0,
            spacing: 0,
            frames: 0,
            probe: false,
        })
    }

    /// Run `machine` to its end: its outcome or failure and the frames sent, or the error that ended the session.
    fn drive(
        mut self,
        machine: &mut dyn Machine,
        name: &'static str,
    ) -> Result<SessionEnd, DriverError> {
        let mut actions = machine.start(self.link.now());
        loop {
            if self.probe && actions.iter().any(|a| matches!(a, Action::Configure(_))) {
                return Err(DriverError::ProbeConfigure);
            }
            let gated = self.gate_batch(actions)?;
            let next = match self.perform(gated) {
                Ok(Step::Wait) => self.receive(machine),
                Ok(Step::End(outcome)) => {
                    return Ok(SessionEnd {
                        outcome,
                        frames: self.frames,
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

    /// A `Configure` must set a rate the pack declares.
    fn check_rate(&self, action: &Action) -> Result<(), DriverError> {
        match action {
            Action::Configure(settings) if !self.rates.contains(&settings.rate) => {
                Err(DriverError::UndeclaredRate {
                    rate: settings.rate,
                    declared: self.rates.clone(),
                })
            }
            _ => Ok(()),
        }
    }

    /// Gate a whole batch, one action after the other, before anything in it is performed: a `Configure` must set a
    /// declared rate and every vendor request of its line setting must be admitted, a frame must be admitted. On the
    /// write path a frame that announces a bound narrows the gate of every later action.
    fn gate_batch(&mut self, actions: Vec<Action>) -> Result<Vec<Ready>, DriverError> {
        let path = self.path;
        let mut out = Vec::with_capacity(actions.len());
        for action in actions {
            self.check_rate(&action)?;
            if let Action::Configure(settings) = action {
                let control = Control::Line(settings.clone());
                let gated = gate_control(&*self.link, &*self.gate, path, &control)?;
                out.push(Ready::Configure(settings, gated));
                continue;
            }
            let gated = self
                .gate
                .actions(vec![action])
                .map_err(|refusal| DriverError::GateRefused { path, refusal })?;
            gated.iter().try_for_each(|g| self.narrow(g))?;
            out.extend(gated.into_iter().map(Ready::Action));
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
    fn perform(&mut self, gated: Vec<Ready>) -> Result<Step, DriverError> {
        for ready in gated {
            let action = match ready {
                Ready::Configure(settings, vendor) => {
                    self.spacing = settings.inter_frame_ms;
                    apply_control(&mut *self.link, Control::Line(settings), vendor)?;
                    continue;
                }
                Ready::Action(action) => action,
            };
            match action {
                GatedAction::Send(frame) => {
                    let now = self.link.now();
                    self.clock.sleep(self.next_send.saturating_sub(now));
                    self.link.send(frame).map_err(DriverError::Io)?;
                    self.frames += 1;
                    self.next_send = self.link.now().saturating_add(self.spacing);
                }
                GatedAction::Other(Action::Wait(deadline)) => self.deadline = deadline,
                GatedAction::Other(Action::SaveBackup(backup)) => {
                    check_digest(self.digest, &backup)?;
                }
                GatedAction::Other(Action::Done(outcome)) => return Ok(Step::End(Ok(outcome))),
                GatedAction::Other(Action::Failed(failure)) => return Ok(Step::End(Err(failure))),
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
