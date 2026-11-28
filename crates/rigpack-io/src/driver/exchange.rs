//! The session step machine of the core: one machine on one gate path for one identity, on a link the pump holds
//! (SPEC G3, R10).
//!
//! It starts the machine on the link's clock, gates every action batch as a whole on the session's path before any of
//! it is emitted, emits a declared `Configure` as a [`GatedControl`] (or as the gated vendor requests of the link's
//! bridge) and keeps `inter_frame_ms` between two sends ([`Step::Send`]'s `not_before`), asks for what arrives until
//! the machine's deadline, and hands the machine bytes and ticks until it ends with `Done` or `Failed`.
//!
//! * A refused frame or vendor request ends the session with `gate-refused`, a `Configure` whose rate the pack does
//!   not declare with `configure-rate`; nothing of that batch is emitted.
//! * On the write path every admitted frame is shown to the pack's `announced` hook in batch order. An announced bound
//!   narrows the gate of the rest of the session (the rest of the batch included); a value above the bound in force,
//!   or a bound the static session lacks, ends the session before that frame is emitted (`announced-bound`).
//! * A `SaveBackup` must have the saved backup's SHA-256 (`backup-digest`); a read path has none.
//! * A disconnect ends the session: the machine is asked once for its failure and no further frame is emitted. The
//!   write path ends with `write-disconnected`; on a read path a machine that answers with frames ends it with
//!   `send-after-disconnect`, one that answers with its failure with `machine-failed`.
//! * A probe session ends on a batch with a `Configure` before anything of it is emitted (`probe-configure`).
//! * A machine's purge declaration (schema 0.3.8) adds chores that send no frame and gate nothing: a port reset (the
//!   modem lines off and on, then `settle_ms` on the pump's clock) before the machine starts, and a purge (a drain
//!   receive of at most `window_ms` on the link's clock, then [`Control::Purge`]) before the first frame
//!   (`after_open`), before the next frame after a later line setting (`after_rate_change`) or before every frame
//!   (`before_send`). Their controls take the map, gate and apply path of every control. The drained bytes never reach
//!   the machine; they are kept in the session end. A machine without a declaration runs exactly as before.
//! * A machine's timing (schema 0.3.9) only delays frames. A declared pause ([`Machine::pause_before_send`]) keeps the
//!   frames of the batch at least that long after the event that produced it, on the pump's clock; with
//!   `inter_frame_ms` the longer wait is kept. A repeat ([`Machine::take_repeat`]) is a drain of its window (the bytes
//!   are kept like those of a purge drain) and its pause before the repeated frame, which the gate has checked again
//!   with its batch like every other frame. Nothing is added, removed or reordered.
//! * A request-driven write session (schema 0.3.15, P26) checks every frame before its gate ([`super::served`]): a
//!   served data frame must be the approved image's slice of a request the session received, and a plain frame must
//!   be a control frame the read path admits. Anything else ends the session with `served-bytes-differ`; nothing of
//!   that batch is emitted. A served frame in any other session ends it the same way.

use std::collections::VecDeque;

use rigpack_proto::{
    Action, Failure, Gate, GatePack, GatePath, GatedAction, GatedVendorRequest, Identity, Machine,
    Millis, Outcome, PurgeDecl, Reason, Refusal, Repeat, TransportSettings, VendorRequest,
};

use super::rules::{check_digest, gate_requests};
use super::served::{outside, CheckedFrame, ServedCheck};
use super::step::{unexpected, Event, Flow, GatedControl, Poll, Progress, Step};
use super::{PackFns, SessionEnd};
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

/// The session bounds a write session narrowed: name and value in force.
pub(crate) type Narrowed = Vec<(&'static str, u64)>;

/// The machine of a session: built by the core, or lent by the caller of [`super::run_session`].
pub(crate) enum Held<'a> {
    Owned(Box<dyn Machine>),
    Lent(&'a mut dyn Machine),
}

impl Held<'_> {
    fn get(&mut self) -> &mut dyn Machine {
        match self {
            Held::Owned(machine) => &mut **machine,
            Held::Lent(machine) => &mut **machine,
        }
    }
}

/// An action after the gate: a gated action, or a `Configure` with the gated vendor requests that carry out its line
/// setting on the link (none when the link applies the control itself).
enum Ready {
    Action(GatedAction),
    Configure(TransportSettings, Vec<GatedVendorRequest>),
}

/// A step of a purge declaration that sends no frame: a control (map, gate, apply), a wait, or a drain.
#[derive(Debug, Clone, PartialEq)]
enum Chore {
    Control(Control),
    Sleep(Millis),
    Drain(Millis),
}

/// Where the session goes on once its chores are done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum After {
    /// Start the machine (after a reset).
    Start,
    /// Go on with the gated batch (after a purge before a frame).
    Perform,
}

/// What the session waits for.
enum State {
    /// The link's clock, to start the machine.
    Start,
    /// The link's vendor requests of this line setting.
    Mapping(TransportSettings),
    /// The confirmation of a send.
    Sending,
    /// The confirmation of a control or a vendor request.
    Applying,
    /// The confirmation of a progress.
    Noting,
    /// What arrived by the deadline.
    Receiving,
    /// The link's clock after a timeout, to tick the machine.
    Ticking,
    /// The link's vendor requests of a chore's control.
    ChoreMapping(Control),
    /// The confirmation of a chore's control or vendor request.
    ChoreApplying,
    /// The end of a chore's wait.
    ChoreSleeping,
    /// The link's clock, to set the deadline of a drain of this window.
    DrainClock(Millis),
    /// What a drain received by this deadline.
    Draining(Millis),
    /// Nothing more.
    Over,
}

/// The parts of a session that do not change while it runs.
pub(crate) struct Setup<'a> {
    pub(crate) pack: PackFns,
    pub(crate) name: &'static str,
    pub(crate) path: GatePath,
    pub(crate) digest: String,
    pub(crate) identity: Identity,
    pub(crate) machine: Held<'a>,
    pub(crate) gate: GateFn,
    pub(crate) rates: Vec<u32>,
    pub(crate) probe: bool,
    /// The driver's check of a request-driven write session (P26); none in every other session.
    pub(crate) served: Option<ServedCheck>,
}

/// One session.
pub(crate) struct Exchange<'a> {
    setup: Setup<'a>,
    narrowed: Narrowed,
    deadline: Millis,
    next_send: Millis,
    spacing: Millis,
    frames: usize,
    queue: VecDeque<Action>,
    ready: VecDeque<Ready>,
    vendor: VecDeque<GatedVendorRequest>,
    state: State,
    purge: Option<PurgeDecl>,
    purge_due: bool,
    chores: VecDeque<Chore>,
    after: After,
    discarded: Vec<Vec<u8>>,
    /// The earliest time of the next frame by the machine's declared pause (schema 0.3.9).
    paused_until: Millis,
    /// The drain and pause the machine asked for before the next frame (schema 0.3.9).
    repeat: Option<Repeat>,
}

impl<'a> Exchange<'a> {
    pub(crate) fn new(mut setup: Setup<'a>) -> Exchange<'a> {
        let purge = setup.machine.get().purge();
        let purge_due = purge.is_some_and(|p| p.after_open || p.before_send);
        Exchange {
            setup,
            narrowed: Vec::new(),
            deadline: 0,
            next_send: 0,
            spacing: 0,
            frames: 0,
            queue: VecDeque::new(),
            ready: VecDeque::new(),
            vendor: VecDeque::new(),
            state: State::Start,
            purge,
            purge_due,
            chores: VecDeque::new(),
            after: After::Start,
            discarded: Vec::new(),
            paused_until: 0,
            repeat: None,
        }
    }

    /// The first step: the port reset of the purge declaration, or the link's clock to start the machine.
    fn begin(&mut self) -> Poll<SessionEnd> {
        if let Some(reset) = self.purge.and_then(|p| p.reset) {
            self.chores = VecDeque::from([
                Chore::Control(Control::ModemLines {
                    dtr: false,
                    rts: false,
                }),
                Chore::Control(Control::ModemLines {
                    dtr: true,
                    rts: true,
                }),
                Chore::Sleep(reset.settle_ms),
            ]);
            self.after = After::Start;
            return self.chore();
        }
        self.state = State::Start;
        Poll::Emit(Step::Clock)
    }

    /// The next chore; when none is left, go on where the chores began.
    fn chore(&mut self) -> Poll<SessionEnd> {
        if let Some(request) = self.vendor.pop_front() {
            self.state = State::ChoreApplying;
            return Poll::Emit(Step::Vendor(request));
        }
        match self.chores.pop_front() {
            Some(Chore::Control(control)) => {
                self.state = State::ChoreMapping(control.clone());
                Poll::Emit(Step::Map(control))
            }
            Some(Chore::Sleep(ms)) => {
                self.state = State::ChoreSleeping;
                Poll::Emit(Step::Sleep(ms))
            }
            Some(Chore::Drain(window)) => {
                self.state = State::DrainClock(window);
                Poll::Emit(Step::Clock)
            }
            None => match self.after {
                After::Start => {
                    self.state = State::Start;
                    Poll::Emit(Step::Clock)
                }
                After::Perform => self.perform(),
            },
        }
    }

    /// The link's vendor requests of a chore's control: every one gated, then performed in order; with none, the link
    /// applies the control itself.
    fn chore_mapped(&mut self, control: Control, requests: Vec<VendorRequest>) -> Poll<SessionEnd> {
        match gate_requests(&*self.setup.gate, self.setup.path, &requests) {
            Ok(gated) if gated.is_empty() => {
                self.state = State::ChoreApplying;
                Poll::Emit(Step::Control(GatedControl::new(control)))
            }
            Ok(gated) => {
                self.vendor = gated.into();
                self.chore()
            }
            Err(e) => Poll::Ready(Err(e)),
        }
    }

    /// What a drain received: kept, never fed to the machine. The drain goes on until nothing arrives or its deadline
    /// has passed.
    fn drained(&mut self, bytes: Vec<u8>, now: Millis, deadline: Millis) -> Poll<SessionEnd> {
        let done = bytes.is_empty() || now >= deadline;
        self.keep(bytes);
        if done {
            return self.chore();
        }
        self.state = State::Draining(deadline);
        Poll::Emit(Step::Receive { deadline })
    }

    fn keep(&mut self, bytes: Vec<u8>) {
        if !bytes.is_empty() {
            self.discarded.push(bytes);
        }
    }

    /// A new batch of the machine, produced at `now`: the probe rule, then the gate of the whole batch, then its
    /// steps. A batch with a frame takes the machine's declared pause and repeat along (schema 0.3.9).
    fn batch(&mut self, actions: Vec<Action>, now: Millis) -> Poll<SessionEnd> {
        if self.setup.probe && actions.iter().any(|a| matches!(a, Action::Configure(_))) {
            return Poll::Ready(Err(DriverError::ProbeConfigure));
        }
        if actions
            .iter()
            .any(|a| matches!(a, Action::Send(_) | Action::Serve(_)))
        {
            let machine = self.setup.machine.get();
            self.paused_until = match machine.pause_before_send() {
                0 => 0,
                pause => now.saturating_add(pause),
            };
            self.repeat = machine.take_repeat();
        }
        self.queue = actions.into();
        self.gate_next()
    }

    /// Gate the rest of the batch; a `Configure` first asks the link for its vendor requests.
    fn gate_next(&mut self) -> Poll<SessionEnd> {
        match self.gate_rest() {
            Ok(Some(step)) => Poll::Emit(step),
            Ok(None) => self.perform(),
            Err(e) => Poll::Ready(Err(e)),
        }
    }

    fn gate_rest(&mut self) -> Result<Option<Step>, DriverError> {
        let path = self.setup.path;
        while let Some(action) = self.queue.pop_front() {
            self.check_rate(&action)?;
            let action = self.check_served(action)?;
            if let Action::Configure(settings) = action {
                let control = Control::Line(settings.clone());
                self.state = State::Mapping(settings);
                return Ok(Some(Step::Map(control)));
            }
            let gated = self
                .setup
                .gate
                .actions(vec![action])
                .map_err(|refusal| DriverError::GateRefused { path, refusal })?;
            gated.iter().try_for_each(|g| self.narrow(g))?;
            self.ready.extend(gated.into_iter().map(Ready::Action));
        }
        Ok(None)
    }

    /// The link's vendor requests of a `Configure`: every one gated before anything of the batch is emitted.
    fn mapped(
        &mut self,
        settings: TransportSettings,
        requests: Vec<VendorRequest>,
    ) -> Poll<SessionEnd> {
        match gate_requests(&*self.setup.gate, self.setup.path, &requests) {
            Ok(gated) => {
                self.ready.push_back(Ready::Configure(settings, gated));
                self.gate_next()
            }
            Err(e) => Poll::Ready(Err(e)),
        }
    }

    /// The driver's check before the gate (P26): a served frame becomes the gate input only as a [`CheckedFrame`]; in
    /// a request-driven write session a plain frame must be a control frame. A served frame outside such a session is
    /// refused.
    fn check_served(&mut self, action: Action) -> Result<Action, DriverError> {
        match (action, self.setup.served.as_mut()) {
            (Action::Serve(served), Some(check)) => {
                check.check(served).map(CheckedFrame::into_gate_input)
            }
            (Action::Serve(_), None) => Err(outside()),
            (Action::Send(frame), Some(check)) => check.plain(&frame).map(|()| Action::Send(frame)),
            (action, _) => Ok(action),
        }
    }

    /// A `Configure` must set a rate the pack declares.
    fn check_rate(&self, action: &Action) -> Result<(), DriverError> {
        match action {
            Action::Configure(settings) if !self.setup.rates.contains(&settings.rate) => {
                Err(DriverError::UndeclaredRate {
                    rate: settings.rate,
                    declared: self.setup.rates.clone(),
                })
            }
            _ => Ok(()),
        }
    }

    /// Narrow the write gate when `gated` is a frame that announces a session bound. The announced value must not
    /// exceed the bound in force, and the static session must have the bound.
    fn narrow(&mut self, gated: &GatedAction) -> Result<(), DriverError> {
        let pack = self.setup.pack;
        let announced = match (self.setup.path, gated) {
            (GatePath::Write, GatedAction::Send(frame)) => (pack.announced)(frame.bytes()),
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
                (pack.bounds)(&self.setup.identity)
                    .into_iter()
                    .find(|(name, _)| name == bound)
                    .map(|(_, v)| v)
            });
        match limit {
            Some(limit) if value <= limit => {
                self.narrowed.retain(|(name, _)| *name != bound);
                self.narrowed.push((bound, value));
                self.setup.gate =
                    (pack.gate)(GatePath::Write, &self.setup.identity, &self.narrowed)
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

    /// The next step of the gated batch, in order; when the batch is used up, wait for what arrives.
    fn perform(&mut self) -> Poll<SessionEnd> {
        if let Some(request) = self.vendor.pop_front() {
            self.state = State::Applying;
            return Poll::Emit(Step::Vendor(request));
        }
        while let Some(ready) = self.ready.pop_front() {
            let action = match ready {
                Ready::Configure(settings, vendor) => {
                    if self.frames > 0 && self.purge.is_some_and(|p| p.after_rate_change) {
                        self.purge_due = true;
                    }
                    self.spacing = settings.inter_frame_ms;
                    self.state = State::Applying;
                    self.vendor = vendor.into();
                    return match self.vendor.pop_front() {
                        Some(request) => Poll::Emit(Step::Vendor(request)),
                        None => {
                            Poll::Emit(Step::Control(GatedControl::new(Control::Line(settings))))
                        }
                    };
                }
                Ready::Action(action) => action,
            };
            match action {
                GatedAction::Send(frame) => {
                    if let Some(r) = self.repeat.take() {
                        self.ready
                            .push_front(Ready::Action(GatedAction::Send(frame)));
                        self.chores = VecDeque::from([Chore::Drain(r.window_ms)]);
                        if r.pause_ms > 0 {
                            self.chores.push_back(Chore::Sleep(r.pause_ms));
                        }
                        self.after = After::Perform;
                        return self.chore();
                    }
                    if let (true, Some(p)) = (self.purge_due, self.purge) {
                        self.purge_due = false;
                        self.ready
                            .push_front(Ready::Action(GatedAction::Send(frame)));
                        self.chores = VecDeque::from([
                            Chore::Drain(p.window_ms),
                            Chore::Control(Control::Purge),
                        ]);
                        self.after = After::Perform;
                        return self.chore();
                    }
                    self.state = State::Sending;
                    return Poll::Emit(Step::Send {
                        frame,
                        not_before: self.next_send.max(self.paused_until),
                    });
                }
                GatedAction::Other(Action::Wait(deadline)) => self.deadline = deadline,
                GatedAction::Other(Action::SaveBackup(backup)) => {
                    if let Err(e) = check_digest(&self.setup.digest, &backup) {
                        return Poll::Ready(Err(e));
                    }
                }
                GatedAction::Other(Action::Done(outcome)) => return self.end(Ok(outcome)),
                GatedAction::Other(Action::Failed(failure)) => return self.end(Err(failure)),
                // the gate hands a `Send` back as a gated frame, and a `Configure` never reaches it: what is left is
                // a `Progress`
                GatedAction::Other(other) => {
                    if let Action::Progress { step, done, total } = other {
                        self.state = State::Noting;
                        return Poll::Emit(Step::Progress(Progress {
                            session: self.setup.name,
                            step,
                            done,
                            total,
                        }));
                    }
                }
            }
        }
        self.state = State::Receiving;
        Poll::Emit(Step::Receive {
            deadline: self.deadline,
        })
    }

    fn end(&mut self, outcome: Result<Outcome, Failure>) -> Poll<SessionEnd> {
        Poll::Ready(Ok(SessionEnd {
            outcome,
            frames: self.frames,
            discarded: std::mem::take(&mut self.discarded),
        }))
    }

    /// The link failed while a send, a control or a receive was pending: a disconnect ends the session under the
    /// disconnect rules, anything else is `io`.
    fn failed(&mut self, error: IoError) -> Poll<SessionEnd> {
        match error {
            IoError::Disconnected => Poll::Ready(Err(self.disconnected())),
            error => Poll::Ready(Err(DriverError::Io(error))),
        }
    }

    /// The link reported a disconnect: the session ends here, and nothing more is emitted. The machine is asked once
    /// for its failure; a `Send` in its answer is never gated or emitted.
    fn disconnected(&mut self) -> DriverError {
        let name = self.setup.name;
        let answer = self.setup.machine.get().disconnected();
        let frames = answer
            .iter()
            .filter(|a| matches!(a, Action::Send(_) | Action::Serve(_)))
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
        match (self.setup.path, frames) {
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
}

impl Flow<SessionEnd> for Exchange<'_> {
    fn resume(&mut self, event: Option<Event>) -> Poll<SessionEnd> {
        let state = std::mem::replace(&mut self.state, State::Over);
        match (state, event) {
            (State::Start, None) => self.begin(),
            (State::Start, Some(Event::Tick { now })) => {
                let actions = self.setup.machine.get().start(now);
                self.batch(actions, now)
            }
            (State::Mapping(settings), Some(Event::Requests(requests))) => {
                self.mapped(settings, requests)
            }
            (State::Mapping(_), Some(Event::Failed(error))) => {
                Poll::Ready(Err(DriverError::Io(error)))
            }
            (State::Sending, Some(Event::Sent { now })) => {
                self.purge_due = self.purge.is_some_and(|p| p.before_send);
                self.frames += 1;
                self.next_send = now.saturating_add(self.spacing);
                self.perform()
            }
            // an interrupt takes effect only between the sessions of a live set, never inside one
            (State::Applying, Some(Event::Applied))
            | (State::Noting, Some(Event::Noted | Event::Interrupted)) => self.perform(),
            (State::Receiving, Some(Event::Received { bytes, now })) => {
                if let Some(check) = self.setup.served.as_mut() {
                    check.hear(&bytes);
                }
                let actions = self.setup.machine.get().feed(&bytes, now);
                self.batch(actions, now)
            }
            (State::Receiving, Some(Event::Failed(IoError::Timeout))) => {
                self.state = State::Ticking;
                Poll::Emit(Step::Clock)
            }
            (State::Ticking, Some(Event::Tick { now })) => {
                let actions = self.setup.machine.get().tick(now);
                self.batch(actions, now)
            }
            (State::ChoreMapping(control), Some(Event::Requests(requests))) => {
                self.chore_mapped(control, requests)
            }
            (State::ChoreApplying, Some(Event::Applied))
            | (State::ChoreSleeping, Some(Event::Slept)) => self.chore(),
            (State::DrainClock(window), Some(Event::Tick { now })) => {
                let deadline = now.saturating_add(window);
                self.state = State::Draining(deadline);
                Poll::Emit(Step::Receive { deadline })
            }
            (State::Draining(deadline), Some(Event::Received { bytes, now })) => {
                self.drained(bytes, now, deadline)
            }
            (State::Draining(_), Some(Event::Failed(IoError::Timeout))) => self.chore(),
            (
                State::Sending
                | State::Applying
                | State::Receiving
                | State::ChoreMapping(_)
                | State::ChoreApplying
                | State::Draining(_),
                Some(Event::Failed(error)),
            ) => self.failed(error),
            (_, event) => Poll::Ready(Err(unexpected(event))),
        }
    }
}
