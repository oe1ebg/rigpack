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
//! * On a read path (not a probe of the rate search) the bound that the machine reports for an answer it accepted
//!   ([`Machine::take_answer_bound`], R10.22, ADR 0055) narrows the gate before its batch is gated: the bound becomes
//!   the smaller of the bound in force and the value, and the rebuilt gate gates the whole batch and the rest of the
//!   session. A session gate is rebuilt from the pack's static session with the target, the opt-ins, the subscription
//!   and the secret marker kept; the empty-session gate of identify and of a restart probe is rebuilt as the
//!   empty-session gate. A larger value or a bound the static session lacks changes nothing and is no error; a report
//!   never widens a gate. The write path ignores the report.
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
//! * The leave (ADR 0033 WP14, P39): a session whose machine reports its mode entered ([`Mode::Entered`]) when it
//!   ends by the machine's failure, by the error of a rule above, by a disconnect, or by an interrupt of an
//!   interruptible run, sends the machine's declared leave frame ([`Machine::leave_frame`]) once. The rest of the batch
//!   is dropped. The frame goes through the gate of the session's own path like every other frame; a refused frame is
//!   not sent (`refused`). After a disconnect it is handed once to the same link, which never reopens (`unsent` when
//!   the link fails the send). It is answered when the bytes that arrive by the leave step's declared timeout hold an
//!   answer the machine accepts ([`Machine::accepts_leave_answer`]), and unanswered otherwise. It is never repeated
//!   and never retried, and its outcome never changes the code of the error: a machine failure keeps its outcome, and
//!   an error is wrapped in [`DriverError::Left`]. A machine with no mode, or one that never entered it, sends nothing
//!   more. A machine whose mode is entering ([`Mode::Entering`]: its enter frame is out and its answer was not
//!   taken) counts as entered once the core handed one of its frames to the link while it reported that mode (R10.23):
//!   then it gets the leave above, without subscribe or cancel frames; a gate-refused or unsent enter frame gets
//!   none. A machine that is leaving or has left its mode counts as left only once the core handed its own leave
//!   frame to the link (R10.19): then nothing more is sent, also when the link failed that send or its answer is
//!   missing. When the session ends while that frame is still unsent (gated and waiting behind a progress, say, or in
//!   a batch held back for a re-lock or for cancel frames), the core sends the declared leave frame once by the leave
//!   above, after the re-lock that is still due (none after a disconnect); no subscribe, cancel or re-lock frame is
//!   sent a second time. An event that does not answer the pending step ends the
//!   session with `io` and no leave (the pump broke the core's contract).
//! * The interrupt of an interruptible run ends the session at a progress point, with the leave above. On the write
//!   path the last progress of the write (after the machine's `SaveBackup`, its `done` at its `total`) follows the last
//!   write frame's answer: there the interrupt is not taken, the session runs to its end, and the run's read-back of
//!   the sent write runs before the run ends ([`super::flow`]).
//! * The subscriptions (ADR 0040 WP-E2): a subscribing session (only the own read session of a read run,
//!   [`super::flow::subscribing`]) sends, right after the machine's mode became [`Mode::Entered`] and before the
//!   machine's next frame, one subscribe frame for each of [`Machine::subscriptions`], in declaration order. Each goes
//!   through the gate of the session's path and waits for its answer until its step's declared timeout
//!   ([`Machine::accepts_subscription_answer`]). Before the machine's own leave frame (its mode turned leaving or left,
//!   or it is done while entered), and before the core's leave frame after a failure, a rule, an interrupt or a
//!   disconnect while the mode is entered, it sends one cancel frame for every subscribe frame it sent, in the same
//!   order, the same way. A machine that is leaving or has left gets no cancel frame from the core. Each frame is sent
//!   at most once and never retried, and no link is reopened for it. A subscribe or cancel frame that is refused by the
//!   gate, not sent, refused by the radio or not answered only adds a [`SubscriptionWarning`] to the run's side list
//!   ([`super::step::forward`]); the session goes on, and its outcome, its error and the leave outcome stay as they
//!   are. The machine's batch that waited for the subscribe or cancel frames goes on with its waits moved by the time
//!   they took on the link's clock, so their waits never use up the machine's. The answer is the bytes the pack
//!   accepts: the bytes heard with it before or after it (an event frame, say) are not part of it and stay on the line,
//!   to reach the machine with its next receive (or a drain), as if the core had not read them; the events among them
//!   are collected as before (ADR 0037). Every other session sends none of them.
//! * The unlock and the re-lock (schema 0.3.33, P60, ADR 0040 WP-A2): a session that [`super::unlock`] unlocks runs
//!   behind the marked gate of its path and starts with one unlock exchange before the machine starts: one frame, its
//!   answer with the framing and timeout of the declared step, judged by the pack's check. A refused, missing or late
//!   answer, or a disconnect during it, ends the session with `unlock-refused`, which names the session and the step;
//!   the machine never starts, so nothing else of the session is sent. With a declared re-lock, the session sends one
//!   re-lock frame after its data work and before any leave frame: before the machine's own leave frame, before the
//!   machine's end (success or failure), and before the leave frame of an error or an interrupt; never after a
//!   disconnect. A failed re-lock is noted for the run ([`super::unlock::note_relock_failed`]) and the session goes on
//!   to its leave; the run then opens no later session that leads to a write ([`super::unlock`]).
//!   Neither frame is repeated, retried or sent again after a reconnect; neither passes the served check
//!   of a request-driven write.
//! * The nesting (schema 0.3.33, P60): a session that both unlocks and subscribes sends, in this order, the unlock,
//!   the subscribe frames, the machine's data work, the cancel frames, the re-lock and the leave frame. The unlock and
//!   re-lock exchanges never send a subscribe or cancel frame. A disconnect while the cancel frames are sent clears the
//!   re-lock: none is sent after a disconnect.

use std::collections::VecDeque;

use rigpack_proto::{
    Action, Failure, Gate, GatePack, GatePath, GatedAction, GatedVendorRequest, Identity, Machine,
    Millis, Mode, Outcome, ProtoError, PurgeDecl, Reason, Refusal, Repeat, SecretValue, StepFrame,
    TransportSettings, VendorRequest,
};

use super::rules::{check_digest, gate_requests};
use super::served::{outside, CheckedFrame, ServedCheck};
use super::step::{collect, forward, unexpected, Event, Flow, GatedControl, Poll, Progress, Step};
use super::unlock::{note_relock_failed, SessionUnlock};
use super::{PackFns, SessionEnd};
use crate::error::{
    DriverError, IoError, LeaveOutcome, RadioEvent, SubscriptionFrameKind, SubscriptionOutcome,
    SubscriptionWarning,
};
use crate::transport::Control;

/// A gate of one path: its decision on an action batch and on a vendor request.
pub(crate) trait PathGate {
    /// [`Gate::gate_actions`].
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal>;
    /// [`Gate::check_vendor`].
    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal>;
    /// This read-path gate rebuilt with its bounds lowered by `narrowed` and every other input kept (R10.22, ADR 0055):
    /// a session gate from the pack's static session with its target, opt-ins, subscription and the per-run secret
    /// marker given as `secret`; the empty-session gate as the empty-session gate again. `None` for a gate that does not
    /// know its inputs; the session core then admits only what both this gate and the pack's narrowed read gate admit.
    fn narrowed(
        &self,
        _narrowed: &[(&'static str, u64)],
        _secret: Option<&SecretValue>,
    ) -> Option<Result<GateFn, ProtoError>> {
        None
    }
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

/// Two gates of one path as one: a batch or a vendor request passes only when the kept gate admits it and the narrowed
/// gate admits it too; the narrowed gate's decision is the one emitted. A rebuild of a gate that does not know its inputs
/// is this, so that a reported bound never widens it (R10.22).
struct Both {
    kept: GateFn,
    narrowed: GateFn,
}

impl PathGate for Both {
    fn actions(&self, actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        self.kept.actions(actions.clone())?;
        self.narrowed.actions(actions)
    }

    fn vendor(&self, request: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        self.kept.vendor(request)?;
        self.narrowed.vendor(request)
    }
}

/// A gate that admits nothing: it holds the place of a session's gate only while the core rebuilds it.
struct Closed(GatePath);

impl PathGate for Closed {
    fn actions(&self, _actions: Vec<Action>) -> Result<Vec<GatedAction>, Refusal> {
        Err(Refusal::NotAdmitted { path: self.0 })
    }

    fn vendor(&self, _request: &VendorRequest) -> Result<GatedVendorRequest, Refusal> {
        Err(Refusal::NotAdmitted { path: self.0 })
    }
}

/// The session bounds a session narrowed: name and value in force (a write session by its announced frames, a read
/// session by its machine's accepted answers, R10.22).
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

/// How a session that may leave ends: the machine's failure, or the error of a rule.
enum Ending {
    Failure(Failure),
    Error(DriverError),
}

/// A subscribe or cancel frame the session core sends on its own (ADR 0040 WP-E2).
struct Side {
    /// The declared event.
    event: String,
    /// Subscribe or cancel.
    kind: SubscriptionFrameKind,
    /// The frame, its step and its wait.
    frame: StepFrame,
    /// For a subscribe frame: the cancel frame that is due once it was sent.
    cancel: Option<StepFrame>,
}

/// Where the session goes on once its subscribe or cancel frames are done.
enum Resume {
    /// The machine's batch, produced at this time.
    Batch(Vec<Action>, Millis),
    /// The core's leave frame, then the end this way.
    Leave(Ending),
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
    /// The confirmation of the leave frame's send; then the session ends this way.
    LeaveSending(Ending),
    /// What arrived after the leave frame by the deadline, with the bytes heard so far.
    LeaveReceiving {
        ending: Ending,
        deadline: Millis,
        heard: Vec<u8>,
    },
    /// The link's clock, to start the re-lock exchange before the leave of an ending.
    Relock,
    /// The confirmation of the send of a subscribe or cancel frame.
    SideSending(Side),
    /// What arrived after a subscribe or cancel frame by the deadline, with the bytes heard so far.
    SideReceiving {
        side: Side,
        deadline: Millis,
        heard: Vec<u8>,
    },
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
    /// The session subscribes after the mode was entered and cancels before leave (ADR 0040 WP-E2): only the own
    /// read-path session of a read run.
    pub(crate) subscribe: bool,
    /// The unlock and re-lock exchanges of a session that unlocks (schema 0.3.33); none in every other session.
    pub(crate) unlock: Option<SessionUnlock>,
}

/// Where the credential exchanges of a session stand (schema 0.3.33).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cred {
    /// The session does not unlock, or its re-lock is done.
    Off,
    /// The unlock exchange runs; the machine has not started.
    Unlocking,
    /// The unlock was accepted; a declared re-lock is due before any leave frame.
    Open,
    /// The re-lock exchange runs.
    Relocking,
}

/// What follows the re-lock exchange: the machine's held batch, or the leave of the session's ending.
enum AfterRelock {
    Batch(Vec<Action>, Millis),
    Leave(Ending),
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
    /// The machine's mode before it was told of a disconnect (ADR 0033 WP14).
    mode_before: Option<Mode>,
    /// The declared wait for the answer of the leave frame that was sent.
    leave_timeout: Millis,
    /// The pump answered a step with an event that does not answer it: no leave.
    broken: bool,
    /// A write-path session's machine has handed over its backup (`SaveBackup`): what follows is its write.
    saved: bool,
    /// The pending progress is the last one of the write after the backup (its `done` reached its `total`): every
    /// write frame of its count has been sent and answered, so the interrupt is not taken there (ADR 0033 WP14).
    after_write: bool,
    /// The credential exchanges (schema 0.3.33).
    cred: Cred,
    /// What the re-lock exchange holds back.
    after_relock: Option<AfterRelock>,
    /// The subscribe frames were taken up (once, when the mode was first seen entered).
    subscribed: bool,
    /// The cancel frames due, one for every subscribe frame that was sent, in order.
    cancels: Vec<Side>,
    /// The subscribe or cancel frames still to send.
    sides: VecDeque<Side>,
    /// Where the session goes on after them.
    resume: Option<Resume>,
    /// The link's clock as last seen while they were sent and answered.
    side_clock: Millis,
    /// The bytes heard while a subscribe or cancel answer was awaited that are not that answer (an event frame, say):
    /// they stay on the line and reach the machine with its next receive, as if the core had not read them. Bytes
    /// still held when the session ends are kept with the discarded bytes.
    line: Vec<u8>,
    /// The link's clock at the last confirmed send of a machine's frame.
    sent_at: Millis,
    /// The machine's leave frame is due when the session's leave began: its mode was entered, or it was leaving or
    /// had left while its own leave frame was still unsent. The leave frame follows the re-lock.
    leave_entered: bool,
    /// The machine's own leave frame is in its latest batch and not yet handed to the link (gated and waiting, or
    /// the batch is held back for a re-lock or for cancel frames): a leaving or left mode does not count yet (R10.19).
    own_leave_unsent: bool,
    /// The machine's own leave frame was handed to the link once. It stays set: a machine that repeats the frame gets
    /// none from the core.
    own_leave_sent: bool,
    /// A frame of the session's machine was handed to the link while the machine reported its mode entering (R10.23):
    /// the radio may be in its mode, so an ending while it is still entering takes the leave. It stays set.
    entering_sent: bool,
}

impl<'a> Exchange<'a> {
    pub(crate) fn new(mut setup: Setup<'a>) -> Exchange<'a> {
        let purge = setup.machine.get().purge();
        let purge_due = purge.is_some_and(|p| p.after_open || p.before_send);
        let cred = match setup.unlock {
            Some(_) => Cred::Unlocking,
            None => Cred::Off,
        };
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
            mode_before: None,
            leave_timeout: 0,
            broken: false,
            saved: false,
            after_write: false,
            cred,
            after_relock: None,
            subscribed: false,
            cancels: Vec::new(),
            sides: VecDeque::new(),
            resume: None,
            side_clock: 0,
            line: Vec::new(),
            sent_at: 0,
            leave_entered: false,
            own_leave_unsent: false,
            own_leave_sent: false,
            entering_sent: false,
        }
    }

    /// The machine that runs now: the unlock or re-lock exchange while it runs, else the session's machine.
    fn active(&mut self) -> &mut dyn Machine {
        match (self.cred, self.setup.unlock.as_mut()) {
            (Cred::Unlocking, Some(u)) => &mut *u.unlock,
            (
                Cred::Relocking,
                Some(SessionUnlock {
                    relock: Some(r), ..
                }),
            ) => &mut **r,
            _ => self.setup.machine.get(),
        }
    }

    /// Whether a declared re-lock is due now (the unlock was accepted and no re-lock ran yet).
    fn relock_due(&self) -> bool {
        self.cred == Cred::Open
            && self
                .setup
                .unlock
                .as_ref()
                .is_some_and(|u| u.relock.is_some())
    }

    /// Whether `actions` of the session's machine end its data work: its own leave frame or its end. A failure is
    /// not taken here: it reaches [`Exchange::leave`], which sends the cancel frames before the re-lock.
    fn ends_data_work(&mut self, actions: &[Action]) -> bool {
        actions.iter().any(|a| matches!(a, Action::Done(_))) || self.holds_own_leave(actions)
    }

    /// Whether `actions` hold the session machine's own declared leave frame.
    fn holds_own_leave(&mut self, actions: &[Action]) -> bool {
        let Some(leave) = self.setup.machine.get().leave_frame().map(|l| l.frame) else {
            return false;
        };
        actions
            .iter()
            .any(|a| matches!(a, Action::Send(frame) if *frame == leave))
    }

    /// Whether `frame`, about to be handed to the link, is the session machine's own leave frame of its latest batch.
    fn is_own_leave(&mut self, frame: &[u8]) -> bool {
        self.own_leave_unsent
            && matches!(self.cred, Cred::Off | Cred::Open)
            && self
                .setup
                .machine
                .get()
                .leave_frame()
                .is_some_and(|l| l.frame == frame)
    }

    /// Start the re-lock exchange at `now`; `after` goes on once it has ended.
    fn relock(&mut self, after: AfterRelock, now: Millis) -> Poll<SessionEnd> {
        self.cred = Cred::Relocking;
        self.after_relock = Some(after);
        let actions = self.active().start(now);
        self.batch(actions, now)
    }

    /// The end of a credential exchange: an accepted unlock starts the machine, a refused one ends the session with
    /// `unlock-refused`; after the re-lock (a failed one is noted for the run) the held batch or leave goes on.
    fn credential_end(&mut self, accepted: bool) -> Poll<SessionEnd> {
        let unlock = self.setup.unlock.as_ref();
        let (unlock_step, relock_step) = unlock
            .map(|u| (u.unlock_step.clone(), u.relock_step.clone()))
            .unwrap_or_default();
        match (self.cred, accepted) {
            (Cred::Unlocking, true) => {
                self.cred = Cred::Open;
                self.state = State::Start;
                Poll::Emit(Step::Clock)
            }
            (Cred::Unlocking, false) => {
                self.cred = Cred::Off;
                Poll::Ready(Err(DriverError::UnlockRefused {
                    session: self.setup.name.to_string(),
                    step: unlock_step,
                }))
            }
            _ => {
                self.cred = Cred::Off;
                if !accepted {
                    note_relock_failed(self.setup.name, &relock_step);
                }
                // a re-lock always starts with what follows it; without one the session leaves with an error
                let after = self
                    .after_relock
                    .take()
                    .unwrap_or(AfterRelock::Leave(Ending::Error(unexpected(None))));
                match after {
                    AfterRelock::Batch(actions, now) => self.batch(actions, now),
                    AfterRelock::Leave(ending) => self.relock_then_leave(ending),
                }
            }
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
                // bytes held on the line are drained with the rest
                let held = std::mem::take(&mut self.line);
                self.keep(held);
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
        // the bound an accepted answer of this batch's event announced narrows the gate before anything of it is
        // gated (R10.22)
        if let Err(e) = self.narrow_by_answer() {
            return Poll::Ready(Err(e));
        }
        // a batch of the session's machine comes only once the earlier one was handed over in full; while a re-lock
        // runs, the held batch keeps its mark
        if matches!(self.cred, Cred::Off | Cred::Open) {
            self.own_leave_unsent = !self.own_leave_sent && self.holds_own_leave(&actions);
        }
        if let Some(sides) = self.sides_before(&actions) {
            self.sides = sides;
            self.side_clock = now;
            self.resume = Some(Resume::Batch(actions, now));
            return self.side_next();
        }
        if self.setup.probe && actions.iter().any(|a| matches!(a, Action::Configure(_))) {
            return Poll::Ready(Err(DriverError::ProbeConfigure));
        }
        if self.relock_due() && self.ends_data_work(&actions) {
            return self.relock(AfterRelock::Batch(actions, now), now);
        }
        if actions
            .iter()
            .any(|a| matches!(a, Action::Send(_) | Action::Serve(_)))
        {
            let machine = self.active();
            let (pause, repeat) = (machine.pause_before_send(), machine.take_repeat());
            self.paused_until = match pause {
                0 => 0,
                pause => now.saturating_add(pause),
            };
            self.repeat = repeat;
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
            let action = match self.cred {
                Cred::Unlocking | Cred::Relocking => action,
                Cred::Off | Cred::Open => self.check_served(action)?,
            };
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

    /// The bound in force of `bound`: the value this session narrowed it to, else the static session's value. `None`
    /// when the static session lacks the bound.
    fn bound_in_force(&self, bound: &str) -> Option<u64> {
        self.narrowed
            .iter()
            .find(|(name, _)| *name == bound)
            .map(|&(_, v)| v)
            .or_else(|| {
                (self.setup.pack.bounds)(&self.setup.identity)
                    .into_iter()
                    .find(|(name, _)| name == bound)
                    .map(|(_, v)| v)
            })
    }

    /// Narrow the gate of a read-path session by the bound that an accepted answer of its machine announced (R10.22,
    /// ADR 0055). The bound becomes the smaller of the bound in force and the value: a larger value, or a bound the
    /// static session lacks, changes nothing and is no error. The gate is rebuilt with every other input kept
    /// ([`PathGate::narrowed`]) and gates the rest of the batch and every later frame of the session: a session gate
    /// keeps its target, opt-ins, subscription and secret marker; the empty-session gate of identify and of a restart
    /// probe stays the empty-session gate. A gate that does not know its inputs only gets narrower: the rebuild admits
    /// what it and the pack's narrowed read gate both admit. A write-path session ignores the report (only its
    /// announced frames narrow it), and so does a probe of the rate search.
    fn narrow_by_answer(&mut self) -> Result<(), DriverError> {
        let Some((bound, value)) = self.setup.machine.get().take_answer_bound() else {
            return Ok(());
        };
        if self.setup.path != GatePath::Read || self.setup.probe {
            return Ok(());
        }
        match self.bound_in_force(bound) {
            Some(limit) if value < limit => {}
            _ => return Ok(()),
        }
        self.narrowed.retain(|(name, _)| *name != bound);
        self.narrowed.push((bound, value));
        let pack = self.setup.pack;
        let identity = &self.setup.identity;
        let unlock = self.setup.unlock.as_ref();
        let rebuilt = self
            .setup
            .gate
            .narrowed(&self.narrowed, unlock.map(|u| &*u.secret));
        let joined = rebuilt.is_none();
        let narrowed = match rebuilt {
            Some(gate) => gate.map_err(DriverError::Pack),
            // a gate without its inputs: the pack's narrowed read gate, and the gate in force kept besides it
            None => super::unlock::session_gate(
                &pack,
                GatePath::Read,
                identity,
                None,
                &self.narrowed,
                self.setup.subscribe,
                unlock,
                || (pack.gate)(GatePath::Read, identity, &self.narrowed),
            ),
        }?;
        self.setup.gate = match joined {
            true => {
                let kept =
                    std::mem::replace(&mut self.setup.gate, Box::new(Closed(GatePath::Read)));
                Box::new(Both { kept, narrowed })
            }
            false => narrowed,
        };
        Ok(())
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
        match self.bound_in_force(bound) {
            Some(limit) if value <= limit => {
                self.narrowed.retain(|(name, _)| *name != bound);
                self.narrowed.push((bound, value));
                let identity = &self.setup.identity;
                self.setup.gate = super::unlock::session_gate(
                    &pack,
                    GatePath::Write,
                    identity,
                    None,
                    &self.narrowed,
                    false,
                    self.setup.unlock.as_ref(),
                    || (pack.gate)(GatePath::Write, identity, &self.narrowed),
                )?;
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
                    if self.is_own_leave(frame.bytes()) {
                        // handed to the link: from here a leaving or left mode counts, also when the send fails
                        self.own_leave_unsent = false;
                        self.own_leave_sent = true;
                    }
                    if matches!(self.cred, Cred::Off | Cred::Open)
                        && self.setup.machine.get().mode() == Mode::Entering
                    {
                        // handed to the link while entering: the radio may be in its mode, also when the send fails
                        self.entering_sent = true;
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
                    self.saved = self.setup.path == GatePath::Write;
                }
                GatedAction::Other(Action::Done(outcome)) => return self.end(Ok(outcome)),
                GatedAction::Other(Action::Failed(failure)) => return self.end(Err(failure)),
                // the gate hands a `Send` back as a gated frame, and a `Configure` never reaches it: what is left is
                // a `Progress`
                GatedAction::Other(other) => {
                    if let Action::Progress { step, done, total } = other {
                        self.after_write = self.saved & (total > 0) & (done >= total);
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
        if !self.line.is_empty() {
            // what the core heard on the line while it awaited a subscribe or cancel answer comes first
            let bytes = std::mem::take(&mut self.line);
            let now = self.sent_at.max(self.side_clock);
            return self.received(bytes, now);
        }
        self.state = State::Receiving;
        Poll::Emit(Step::Receive {
            deadline: self.deadline,
        })
    }

    /// Bytes for the machine: heard by the served check, fed, and the machine's answer taken as its next batch.
    fn received(&mut self, bytes: Vec<u8>, now: Millis) -> Poll<SessionEnd> {
        if let Some(check) = self.setup.served.as_mut() {
            check.hear(&bytes);
        }
        let actions = self.active().feed(&bytes, now);
        self.batch(actions, now)
    }

    /// The subscribe or cancel frames due before this batch of the machine: the subscribe frames once the mode was
    /// first seen entered; the cancel frames once the machine is leaving or has left its mode by its own frame, or is
    /// done while it is entered. None otherwise.
    fn sides_before(&mut self, actions: &[Action]) -> Option<VecDeque<Side>> {
        // the unlock and re-lock exchanges never send a subscribe or cancel frame
        if !self.setup.subscribe || matches!(self.cred, Cred::Unlocking | Cred::Relocking) {
            return None;
        }
        let machine = self.setup.machine.get();
        let mode = machine.mode();
        if !self.subscribed && mode == Mode::Entered {
            self.subscribed = true;
            let sides: VecDeque<Side> = machine
                .subscriptions()
                .into_iter()
                .map(|s| Side {
                    event: s.event,
                    kind: SubscriptionFrameKind::Subscribe,
                    frame: s.subscribe,
                    cancel: Some(s.cancel),
                })
                .collect();
            return (!sides.is_empty()).then_some(sides);
        }
        let ending = matches!(mode, Mode::Leaving | Mode::Left)
            || actions.iter().any(|a| matches!(a, Action::Done(_)));
        (ending && !self.cancels.is_empty()).then(|| std::mem::take(&mut self.cancels).into())
    }

    /// The next subscribe or cancel frame through the gate of the session's path; a refused one is not sent and only
    /// warned of. When none is left, the session goes on where they began.
    fn side_next(&mut self) -> Poll<SessionEnd> {
        while let Some(side) = self.sides.pop_front() {
            let gated = self
                .setup
                .gate
                .actions(vec![Action::Send(side.frame.frame.clone())]);
            match gated.ok().and_then(|mut g| g.pop()) {
                Some(GatedAction::Send(frame)) => {
                    self.state = State::SideSending(side);
                    return Poll::Emit(Step::Send {
                        frame,
                        not_before: self.next_send,
                    });
                }
                _ => self.warn(&side, SubscriptionOutcome::GateRefused),
            }
        }
        let resume = self
            .resume
            .take()
            .expect("side frames are only ever queued with a place to go on");
        match resume {
            Resume::Batch(actions, then) => {
                // the batch goes on as if the machine had produced it now: its waits start that much later
                let spent = self.side_clock.saturating_sub(then);
                let actions = actions
                    .into_iter()
                    .map(|a| match a {
                        Action::Wait(deadline) => Action::Wait(deadline.saturating_add(spent)),
                        a => a,
                    })
                    .collect();
                self.batch(actions, then.saturating_add(spent))
            }
            Resume::Leave(ending) => self.relock_then_leave(ending),
        }
    }

    /// A subscribe or cancel frame that did not succeed: a warning in the run's side list, nothing else.
    fn warn(&self, side: &Side, outcome: SubscriptionOutcome) {
        forward(vec![RadioEvent::warning(
            self.setup.name,
            &side.event,
            SubscriptionWarning {
                frame: side.kind,
                outcome,
            },
        )]);
    }

    /// Whether the session is sending its cancel frames before a leave of the core.
    fn cancelling(&self) -> bool {
        matches!(self.resume, Some(Resume::Leave(_)))
    }

    /// The answer to a subscribe or cancel frame's send or wait. A disconnect while subscribing ends the session under
    /// the disconnect rules (with the cancel frames of the subscribe frames sent so far); while cancelling, the rest
    /// of the cancel frames and the leave frame are each handed once to the same link.
    fn side(&mut self, state: State, event: Option<Event>) -> Poll<SessionEnd> {
        match (state, event) {
            (State::SideSending(side), Some(Event::Sent { now })) => {
                self.side_clock = self.side_clock.max(now);
                self.frames += 1;
                self.next_send = now.saturating_add(self.spacing);
                if let Some(cancel) = side.cancel.clone() {
                    self.cancels.push(Side {
                        event: side.event.clone(),
                        kind: SubscriptionFrameKind::Cancel,
                        frame: cancel,
                        cancel: None,
                    });
                }
                let deadline = now.saturating_add(side.frame.timeout_ms);
                self.state = State::SideReceiving {
                    side,
                    deadline,
                    heard: Vec::new(),
                };
                Poll::Emit(Step::Receive { deadline })
            }
            (State::SideSending(side), Some(Event::Failed(error))) => {
                self.warn(&side, SubscriptionOutcome::Unsent);
                self.side_failed(error)
            }
            (
                State::SideReceiving {
                    side,
                    deadline,
                    mut heard,
                },
                Some(Event::Received { bytes, now }),
            ) => {
                self.side_clock = self.side_clock.max(now);
                let from = heard.len();
                heard.extend(bytes);
                if let Some((start, end)) = self.answer_span(&side.frame.step, &heard, from) {
                    // the answer is taken; whatever else arrived stays on the line for the machine
                    self.line.extend_from_slice(&heard[..start]);
                    self.line.extend_from_slice(&heard[end..]);
                    return self.side_next();
                }
                if now >= deadline {
                    self.warn(&side, refused_or_unanswered(&heard));
                    self.keep_unanswered(heard);
                    return self.side_next();
                }
                self.state = State::SideReceiving {
                    side,
                    deadline,
                    heard,
                };
                Poll::Emit(Step::Receive { deadline })
            }
            (
                State::SideReceiving {
                    side,
                    deadline,
                    heard,
                },
                Some(Event::Failed(error)),
            ) => {
                let outcome = match error {
                    IoError::Timeout => {
                        // nothing more arrived by the deadline
                        self.side_clock = self.side_clock.max(deadline);
                        refused_or_unanswered(&heard)
                    }
                    _ => SubscriptionOutcome::Unanswered,
                };
                self.warn(&side, outcome);
                self.keep_unanswered(heard);
                self.side_failed(error)
            }
            (_, event) => {
                self.broken = true;
                Poll::Ready(Err(unexpected(event)))
            }
        }
    }

    /// The bytes of a subscribe or cancel wait that ended without an accepted answer: they are the radio's refusal as
    /// far as the core can tell, so they never reach the machine (a refusal changes nothing but the warning). They are
    /// not dropped either: they are kept with the discarded bytes. Bytes held on the line from an earlier answer stay
    /// there for the machine.
    fn keep_unanswered(&mut self, heard: Vec<u8>) {
        self.keep(heard);
    }

    /// Where in `heard` the pack's accepted answer to a subscribe or cancel frame of `step` lies, looking only at
    /// answers that end after `from` (the earlier ends were looked at with the earlier bytes): the first end at which
    /// some window of the bytes is accepted, and the latest start of such a window. So an event frame, or any other
    /// frame, that arrived before or after the answer is not taken as part of it.
    fn answer_span(&mut self, step: &str, heard: &[u8], from: usize) -> Option<(usize, usize)> {
        let machine = self.setup.machine.get();
        (from + 1..=heard.len()).find_map(|end| {
            (0..end)
                .rev()
                .find(|&start| machine.accepts_subscription_answer(step, &heard[start..end]))
                .map(|start| (start, end))
        })
    }

    /// After a subscribe or cancel frame failed on the link: a disconnect while subscribing ends the session; a
    /// disconnect while cancelling clears a due re-lock (none is sent after a disconnect); anything else goes on with
    /// the next frame.
    fn side_failed(&mut self, error: IoError) -> Poll<SessionEnd> {
        match (error, self.cancelling()) {
            (IoError::Disconnected, false) => {
                self.resume = None;
                self.sides.clear();
                Poll::Ready(Err(self.disconnected()))
            }
            (IoError::Disconnected, true) => {
                if self.cred == Cred::Open {
                    self.cred = Cred::Off;
                }
                self.side_next()
            }
            _ => self.side_next(),
        }
    }

    fn end(&mut self, outcome: Result<Outcome, Failure>) -> Poll<SessionEnd> {
        if matches!(self.cred, Cred::Unlocking | Cred::Relocking) {
            return self.credential_end(outcome.is_ok());
        }
        match outcome {
            Ok(outcome) => self.session_end(Ok(outcome), None),
            Err(failure) => self.leave(Ending::Failure(failure)),
        }
    }

    /// The session ends by `ending`. Nothing else of the batch is emitted. When the machine's mode is entered, or it
    /// is entering and one of its frames was handed to the link in that mode (R10.23), or it is leaving or has left
    /// while its own leave frame is still unsent (R10.19), a subscribing session first sends the cancel frames still
    /// due ([`Exchange::side_next`]; none while entering); then a due re-lock runs ([`Exchange::relock_then_leave`]);
    /// then the machine's leave frame goes through the gate of the session's path and is sent once. Otherwise only a
    /// due re-lock runs and the session ends.
    fn leave(&mut self, ending: Ending) -> Poll<SessionEnd> {
        let machine = self.setup.machine.get();
        let mode = self.mode_before.take().unwrap_or_else(|| machine.mode());
        let unsent = std::mem::take(&mut self.own_leave_unsent);
        self.leave_entered = match mode {
            Mode::Entered => true,
            // an uncertain enter outcome counts as entered once a frame was handed to the link in it (R10.23)
            Mode::Entering => self.entering_sent,
            Mode::Leaving | Mode::Left => unsent,
            Mode::None | Mode::NotEntered => false,
        };
        self.queue.clear();
        self.ready.clear();
        self.vendor.clear();
        self.chores.clear();
        self.repeat = None;
        if !self.leave_entered {
            return self.relock_then_leave(ending);
        }
        // a machine that is still entering never subscribed, so it gets no cancel frame
        let cancels = std::mem::take(&mut self.cancels);
        self.sides = match mode {
            Mode::Entering => VecDeque::new(),
            _ => cancels.into(),
        };
        self.resume = Some(Resume::Leave(ending));
        self.side_next()
    }

    /// After the cancel frames of a leave: the due re-lock (it starts on the link's clock and comes back here), then
    /// the leave frame when the mode was entered, else the end of the session.
    fn relock_then_leave(&mut self, ending: Ending) -> Poll<SessionEnd> {
        if self.relock_due() {
            self.cred = Cred::Relocking;
            self.after_relock = Some(AfterRelock::Leave(ending));
            self.state = State::Relock;
            return Poll::Emit(Step::Clock);
        }
        match self.leave_entered {
            true => self.leave_send(ending),
            false => self.close(ending, None),
        }
    }

    /// The machine's declared leave frame through the gate of the session's path, sent once; without one the session
    /// ends here.
    fn leave_send(&mut self, ending: Ending) -> Poll<SessionEnd> {
        let Some(leave) = self.setup.machine.get().leave_frame() else {
            return self.close(ending, None);
        };
        let gated = self.setup.gate.actions(vec![Action::Send(leave.frame)]);
        let Some(GatedAction::Send(frame)) = gated.ok().and_then(|mut g| g.pop()) else {
            return self.close(ending, Some(LeaveOutcome::Refused));
        };
        self.leave_timeout = leave.timeout_ms;
        self.state = State::LeaveSending(ending);
        Poll::Emit(Step::Send {
            frame,
            not_before: self.next_send,
        })
    }

    /// What arrived after the leave frame: answered once the machine accepts the bytes heard so far, unanswered once
    /// the deadline has passed.
    fn heard(
        &mut self,
        ending: Ending,
        deadline: Millis,
        mut heard: Vec<u8>,
        bytes: Vec<u8>,
        now: Millis,
    ) -> Poll<SessionEnd> {
        heard.extend(bytes);
        if self.setup.machine.get().accepts_leave_answer(&heard) {
            return self.close(ending, Some(LeaveOutcome::Answered));
        }
        if now >= deadline {
            return self.close(ending, Some(LeaveOutcome::Unanswered));
        }
        self.state = State::LeaveReceiving {
            ending,
            deadline,
            heard,
        };
        Poll::Emit(Step::Receive { deadline })
    }

    /// The end of a session that ended by `ending`, with the leave's outcome (none when no leave frame was due).
    fn close(&mut self, ending: Ending, leave: Option<LeaveOutcome>) -> Poll<SessionEnd> {
        match ending {
            Ending::Failure(failure) => self.session_end(Err(failure), leave),
            Ending::Error(error) => Poll::Ready(Err(left(error, leave))),
        }
    }

    fn session_end(
        &mut self,
        outcome: Result<Outcome, Failure>,
        leave: Option<LeaveOutcome>,
    ) -> Poll<SessionEnd> {
        // bytes still held on the line when the session ends (heard with a cancel answer before a leave, or after the
        // machine's last batch) reach no machine any more: they are kept with the discarded bytes, never dropped
        let held = std::mem::take(&mut self.line);
        self.keep(held);
        Poll::Ready(Ok(SessionEnd {
            outcome,
            frames: self.frames,
            discarded: std::mem::take(&mut self.discarded),
            leave,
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
        // no re-lock after a disconnect; a cut unlock is a refused one, a cut re-lock a failed one
        let cred = std::mem::replace(&mut self.cred, Cred::Off);
        let steps = self
            .setup
            .unlock
            .as_ref()
            .map(|u| (u.unlock_step.clone(), u.relock_step.clone()))
            .unwrap_or_default();
        match cred {
            Cred::Unlocking => {
                return DriverError::UnlockRefused {
                    session: name.to_string(),
                    step: steps.0,
                }
            }
            Cred::Relocking => note_relock_failed(name, &steps.1),
            Cred::Off | Cred::Open => {}
        }
        self.mode_before = Some(self.setup.machine.get().mode());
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

/// A subscribe or cancel frame whose answer did not come: refused when bytes the pack does not accept arrived,
/// unanswered when nothing did.
fn refused_or_unanswered(heard: &[u8]) -> SubscriptionOutcome {
    match heard.is_empty() {
        true => SubscriptionOutcome::Unanswered,
        false => SubscriptionOutcome::Refused,
    }
}

/// `error`, with the leave's outcome when a leave frame was due.
pub(crate) fn left(error: DriverError, leave: Option<LeaveOutcome>) -> DriverError {
    match leave {
        Some(leave) => DriverError::Left {
            error: Box::new(error),
            leave,
        },
        None => error,
    }
}

impl Flow<SessionEnd> for Exchange<'_> {
    /// The session's answer to `event`. When the session ends, by its outcome, its failure, a rule, a disconnect, an
    /// interrupt or after its leave, the unsolicited events its machine set aside are collected with the session's name
    /// (ADR 0037). That changes nothing of the end. A machine the caller lent ([`super::run_session`]) keeps its
    /// events for the caller.
    fn resume(&mut self, event: Option<Event>) -> Poll<SessionEnd> {
        let poll = self.answer(event);
        if let (Poll::Ready(_), Held::Owned(machine)) = (&poll, &mut self.setup.machine) {
            collect(self.setup.name, machine.take_events());
        }
        if let (Poll::Ready(_), Some(u)) = (&poll, self.setup.unlock.as_mut()) {
            collect(self.setup.name, u.unlock.take_events());
            u.relock
                .iter_mut()
                .for_each(|r| collect(self.setup.name, r.take_events()));
        }
        poll
    }
}

impl Exchange<'_> {
    fn answer(&mut self, event: Option<Event>) -> Poll<SessionEnd> {
        let state = std::mem::replace(&mut self.state, State::Over);
        match (state, event) {
            (State::LeaveSending(ending), Some(Event::Sent { now })) => {
                self.frames += 1;
                let deadline = now.saturating_add(self.leave_timeout);
                self.state = State::LeaveReceiving {
                    ending,
                    deadline,
                    heard: Vec::new(),
                };
                Poll::Emit(Step::Receive { deadline })
            }
            // the link failed the send (after a disconnect, too): the leave is never sent again
            (State::LeaveSending(ending), Some(Event::Failed(_))) => {
                self.close(ending, Some(LeaveOutcome::Unsent))
            }
            (
                State::LeaveReceiving {
                    ending,
                    deadline,
                    heard,
                },
                Some(Event::Received { bytes, now }),
            ) => self.heard(ending, deadline, heard, bytes, now),
            // nothing the machine accepts arrived by the deadline, or the link failed
            (State::LeaveReceiving { ending, .. }, Some(Event::Failed(_))) => {
                self.close(ending, Some(LeaveOutcome::Unanswered))
            }
            (State::LeaveSending(_) | State::LeaveReceiving { .. }, event) => {
                Poll::Ready(Err(unexpected(event)))
            }
            // the subscribe frames go on to the machine's batch, whose errors take the leave rule; the cancel frames
            // before a leave of the core go on to it and end the session
            (state @ (State::SideSending(_) | State::SideReceiving { .. }), event) => {
                let cancelling = self.cancelling();
                match self.side(state, event) {
                    Poll::Ready(Err(error)) if !cancelling && !self.broken => {
                        self.leave(Ending::Error(error))
                    }
                    poll => poll,
                }
            }
            (state, event) => match self.advance(state, event) {
                Poll::Ready(Err(error)) if !self.broken => self.leave(Ending::Error(error)),
                poll => poll,
            },
        }
    }
}

impl Exchange<'_> {
    /// The session's answer to `event` in `state`, before the leave rule.
    fn advance(&mut self, state: State, event: Option<Event>) -> Poll<SessionEnd> {
        match (state, event) {
            (State::Start, None) => self.begin(),
            (State::Start | State::Relock, Some(Event::Tick { now })) => {
                let actions = self.active().start(now);
                self.batch(actions, now)
            }
            (State::Mapping(settings), Some(Event::Requests(requests))) => {
                self.mapped(settings, requests)
            }
            (State::Mapping(_), Some(Event::Failed(error))) => {
                Poll::Ready(Err(DriverError::Io(error)))
            }
            (State::Sending, Some(Event::Sent { now })) => {
                self.sent_at = now;
                self.purge_due = self.purge.is_some_and(|p| p.before_send);
                self.frames += 1;
                self.next_send = now.saturating_add(self.spacing);
                self.perform()
            }
            // an interrupt ends an interruptible run (ADR 0033 WP14); in a live set it takes effect only between its
            // sessions, never inside one. The last progress of a write after its backup comes after its last write
            // frame: the session goes on to its end, and the read-back of the sent write runs before the run ends.
            (State::Noting, Some(Event::Interrupted))
                if self.setup.pack.interruptible & !self.after_write =>
            {
                Poll::Ready(Err(DriverError::Interrupted))
            }
            (State::Applying, Some(Event::Applied))
            | (State::Noting, Some(Event::Noted | Event::Interrupted)) => self.perform(),
            (State::Receiving, Some(Event::Received { bytes, now })) => self.received(bytes, now),
            (State::Receiving, Some(Event::Failed(IoError::Timeout))) => {
                self.state = State::Ticking;
                Poll::Emit(Step::Clock)
            }
            (State::Ticking, Some(Event::Tick { now })) => {
                let actions = self.active().tick(now);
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
            (_, event) => {
                self.broken = true;
                Poll::Ready(Err(unexpected(event)))
            }
        }
    }
}

#[cfg(test)]
mod gate_tests {
    //! The gates the core rebuilds a read session with (R10.22): a request passes the joined gates only when both
    //! admit it, and the place holder admits nothing.

    use rigpack_pack_toyclone::gate::TcGate;
    use rigpack_proto::{Action, Gate, GatePath, Session, VendorRequest};

    use super::{Both, Closed, GateFn, PathGate};

    /// A line-rate request of the toy bridge, which every path admits without an opt-in.
    fn rate() -> VendorRequest {
        VendorRequest::out(0x31, 96, 0, Vec::new())
    }

    /// A status request of the toy bridge, which only its opt-in admits.
    fn status() -> VendorRequest {
        VendorRequest::read(0x34, 0, 0, 1)
    }

    fn ident() -> Vec<Action> {
        vec![Action::Send(b"TC?\r\n".to_vec())]
    }

    fn empty() -> GateFn {
        Box::new(Gate::<TcGate>::new(GatePath::Read, &Session::default()).unwrap())
    }

    fn closed() -> GateFn {
        Box::new(Closed(GatePath::Read))
    }

    #[test]
    fn joined_gates_admit_only_what_both_admit() {
        let both = Both {
            kept: empty(),
            narrowed: empty(),
        };
        assert!(both.actions(ident()).is_ok());
        assert!(both.vendor(&rate()).is_ok());
        assert!(both.vendor(&status()).is_err());
        for both in [
            Both {
                kept: closed(),
                narrowed: empty(),
            },
            Both {
                kept: empty(),
                narrowed: closed(),
            },
        ] {
            assert!(both.actions(ident()).is_err());
            assert!(both.vendor(&rate()).is_err());
        }
    }
}
