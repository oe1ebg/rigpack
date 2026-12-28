//! The step machines of the driver operations on the session core (SPEC G3, R10): identify, read, write with backup,
//! live get, live set, the rate search, the reconnect and the backup save, each in the rule order of its entry in
//! [`super`] and with the same error codes.
//!
//! A flow is built from a few leaves, each one [`Step`] and its answer, sequenced with [`FlowExt::then`]: an error
//! ends the flow where it happens, and nothing after it is emitted. The sessions are [`Exchange`]s.

use std::path::{Path, PathBuf};

use rigpack_codec::format::walker::sha256_hex;
use rigpack_proto::write_policy::AccessPath;
use rigpack_proto::{
    Action, ApprovedImage, BlockPlan, CompatResult, GatePath, GeneratedValues, Identity, Millis,
    OperatorValues, PreserveRecord, ProtoError, RateSearch, ReadMode, TransportSettings,
    VendorRequest, WriteKind,
};
use serde_json::Value;

use super::exchange::{Exchange, GateFn, Held, Setup};
use super::live::{LiveOutcome, LivePlan, LiveReport, LiveSet, LiveValues};
use super::live_declared;
use super::readback;
use super::rules::{
    backup_files, block_plan_of, check_access, check_backup, check_compat, check_declarations,
    check_id, check_keys, check_link_opt_in, check_minimum, check_model, check_size,
    check_write_allowance, compare_live, compat_image, declared_rates, drift_of, gate_requests,
    identity_of, image_of, live_record, live_sessions, missing, missing_access, overlay,
    packet_size, payload_files, plan, plan_drift, preserve_image, protocol_of, read_rule,
    saved_backup, values_of, write_kind, BackupFiles, PayloadFiles, PlanFacts, ReadRule,
    SavedBackup, DRIFT_CHECK,
};
use super::served::{ServedCheck, Serving};
use super::step::{
    unexpected, BoxFlow, Event, Flow, GatedControl, Poll, Progress, Step, StoreFailure,
};
use super::unlock::{session_gate, session_unlock, SessionUnlock};
use super::{
    DriverOptions, DryRunPlan, PackFns, PlannedSecretView, RateFound, ReadImage, Report,
    SecretGuardRecord, SessionEnd, SessionPath, StoredPayload, Unchanged, Written,
};
use crate::error::{DriverError, IoError};
use crate::transport::Control;

/// The session name of an identify.
const IDENTIFY: &str = "identify";

/// A result, as a flow.
struct Done<T>(Option<Result<T, DriverError>>);

impl<T> Flow<T> for Done<T> {
    fn resume(&mut self, _: Option<Event>) -> Poll<T> {
        Poll::Ready(self.0.take().expect("a result is taken once"))
    }
}

/// `result` as a flow that emits nothing.
pub(crate) fn done<'a, T: 'a>(result: Result<T, DriverError>) -> BoxFlow<'a, T> {
    Box::new(Done(Some(result)))
}

/// How an answer is read: `Err` hands back an event that does not answer the step.
type Decode<'a, T> = Box<dyn FnOnce(Event) -> Result<Result<T, DriverError>, Event> + 'a>;

/// One step and its answer.
struct Ask<'a, T> {
    step: Option<Step>,
    decode: Option<Decode<'a, T>>,
}

impl<T> Flow<T> for Ask<'_, T> {
    fn resume(&mut self, event: Option<Event>) -> Poll<T> {
        match event {
            None => Poll::Emit(self.step.take().expect("a step is asked once")),
            Some(event) => {
                let decode = self.decode.take().expect("a step is answered once");
                Poll::Ready(decode(event).unwrap_or_else(|event| Err(unexpected(Some(event)))))
            }
        }
    }
}

pub(super) fn ask<'a, T: 'a>(
    step: Step,
    decode: impl FnOnce(Event) -> Result<Result<T, DriverError>, Event> + 'a,
) -> BoxFlow<'a, T> {
    Box::new(Ask {
        step: Some(step),
        decode: Some(Box::new(decode)),
    })
}

/// A flow, then the flow its result builds.
struct Then<'a, A, B> {
    first: BoxFlow<'a, A>,
    next: Option<Box<dyn FnOnce(A) -> BoxFlow<'a, B> + 'a>>,
    second: Option<BoxFlow<'a, B>>,
}

impl<A, B> Flow<B> for Then<'_, A, B> {
    fn resume(&mut self, event: Option<Event>) -> Poll<B> {
        if let Some(second) = self.second.as_mut() {
            return second.resume(event);
        }
        match self.first.resume(event) {
            Poll::Emit(step) => Poll::Emit(step),
            Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
            Poll::Ready(Ok(a)) => {
                let next = self.next.take().expect("a flow goes on once");
                self.second.insert(next(a)).resume(None)
            }
        }
    }
}

/// Sequencing of flows.
pub(crate) trait FlowExt<'a, A: 'a> {
    /// This flow, then the flow that its result builds; an error ends both.
    fn then<B: 'a>(self, next: impl FnOnce(A) -> BoxFlow<'a, B> + 'a) -> BoxFlow<'a, B>;
}

impl<'a, A: 'a> FlowExt<'a, A> for BoxFlow<'a, A> {
    fn then<B: 'a>(self, next: impl FnOnce(A) -> BoxFlow<'a, B> + 'a) -> BoxFlow<'a, B> {
        Box::new(Then {
            first: self,
            next: Some(Box::new(next)),
            second: None,
        })
    }
}

/// The flow `next` builds from a rule's result; an error ends it.
pub(super) fn and<'a, A, B: 'a>(
    result: Result<A, DriverError>,
    next: impl FnOnce(A) -> BoxFlow<'a, B>,
) -> BoxFlow<'a, B> {
    match result {
        Ok(a) => next(a),
        Err(e) => done(Err(e)),
    }
}

// ------------------------------------------------------------------ the leaves

/// Is the backup folder usable.
pub(super) fn folder<'a>(path: PathBuf) -> BoxFlow<'a, bool> {
    ask(Step::Folder(path), |event| match event {
        Event::Folder { usable } => Ok(Ok(usable)),
        event => Err(event),
    })
}

/// Open the link; a failure is `io`.
pub(super) fn open<'a>(receive: Option<usize>) -> BoxFlow<'a, ()> {
    ask(Step::Open { receive }, |event| match event {
        Event::Opened => Ok(Ok(())),
        Event::Failed(error) => Ok(Err(DriverError::Io(error))),
        event => Err(event),
    })
}

/// One reconnect attempt: `None` when the link opened, else the error of the failed open.
fn attempt<'a>(receive: Option<usize>) -> BoxFlow<'a, Option<IoError>> {
    ask(Step::Open { receive }, |event| match event {
        Event::Opened => Ok(Ok(None)),
        Event::Failed(error) => Ok(Ok(Some(error))),
        event => Err(event),
    })
}

/// Wait on the pump's clock.
pub(super) fn sleep<'a>(ms: Millis) -> BoxFlow<'a, ()> {
    ask(Step::Sleep(ms), |event| match event {
        Event::Slept => Ok(Ok(())),
        event => Err(event),
    })
}

/// Store a file under the store rules: a different existing file is `backup-exists-different`, a write or flush
/// failure `backup-io`.
pub(super) fn store<'a>(path: PathBuf, bytes: Vec<u8>) -> BoxFlow<'a, ()> {
    let named = path.clone();
    ask(Step::Store { path, bytes }, move |event| match event {
        Event::Stored => Ok(Ok(())),
        Event::StoreFailed(StoreFailure::Different) => {
            Ok(Err(DriverError::BackupExistsDifferent { path: named }))
        }
        Event::StoreFailed(StoreFailure::Io(source)) => Ok(Err(DriverError::BackupIo {
            path: named,
            source,
        })),
        event => Err(event),
    })
}

/// Store a payload or plan file (P49) under the store rules: a different existing file is `payload-exists-different`,
/// a write or flush failure `payload-io`.
fn store_payload<'a>(path: PathBuf, bytes: Vec<u8>) -> BoxFlow<'a, ()> {
    let named = path.clone();
    ask(Step::Store { path, bytes }, move |event| match event {
        Event::Stored => Ok(Ok(())),
        Event::StoreFailed(StoreFailure::Different) => {
            Ok(Err(DriverError::PayloadExistsDifferent { path: named }))
        }
        Event::StoreFailed(StoreFailure::Io(source)) => Ok(Err(DriverError::PayloadIo {
            path: named,
            source,
        })),
        event => Err(event),
    })
}

/// Store the payload, then the plan (P49): both answered as stored before the run goes on.
fn store_files<'a>(files: PayloadFiles) -> BoxFlow<'a, StoredPayload> {
    let PayloadFiles {
        payload,
        payload_bytes,
        plan,
        plan_bytes,
        stored,
    } = files;
    store_payload(payload, payload_bytes)
        .then(move |()| store_payload(plan, plan_bytes))
        .then(move |()| done(Ok(stored)))
}

/// The link's vendor requests of a control.
fn map_control<'a>(control: Control) -> BoxFlow<'a, Vec<VendorRequest>> {
    ask(Step::Map(control), |event| match event {
        Event::Requests(requests) => Ok(Ok(requests)),
        Event::Failed(error) => Ok(Err(DriverError::Io(error))),
        event => Err(event),
    })
}

/// Apply a gated control or perform a gated vendor request.
fn apply<'a>(step: Step) -> BoxFlow<'a, ()> {
    ask(step, |event| match event {
        Event::Applied => Ok(Ok(())),
        Event::Failed(error) => Ok(Err(DriverError::Io(error))),
        event => Err(event),
    })
}

// ------------------------------------------------------------------ sessions

/// A machine failure of a session `name` as a driver error, with the leave's outcome when a leave frame was due. A
/// prepared read that fails at its own region (not at a step of its declaration) found a pack fault before any frame:
/// a connect step whose hook gave a frame at the build and none at the run (R8.12). That is a pack error, not a
/// failure of the radio.
pub(super) fn failed(
    name: &'static str,
    end: SessionEnd,
) -> Result<rigpack_proto::Outcome, DriverError> {
    let leave = end.leave;
    end.outcome.map_err(|failure| {
        let error = if failure.step == rigpack_proto::prepared_read::REGION {
            DriverError::Pack(ProtoError::Spec {
                step: failure.step,
                message: "the connect hook gave no frame for the declared connect step".to_string(),
            })
        } else {
            DriverError::MachineFailed {
                session: name,
                failure,
            }
        };
        super::exchange::left(error, leave)
    })
}

/// `pack` for the sessions of a run that no longer take the caller's interrupt (the read-back of a sent write, a live
/// set): a progress step answered with [`Event::Interrupted`] is noted there ([`super::exchange`]).
pub(super) fn uninterruptible(pack: PackFns) -> PackFns {
    PackFns {
        interruptible: false,
        ..pack
    }
}

/// `pack` for the own read session of a read run (an image read in any transport, a diagnostic or record read): it
/// subscribes after the mode was entered and cancels before leave (ADR 0040 WP-E2). No other session gets it.
pub(super) fn subscribing(pack: PackFns) -> PackFns {
    PackFns {
        subscribing: true,
        ..pack
    }
}

/// Whether the read sessions of `pack` take the subscription gate: the table is [`subscribing`] and the protocol
/// declares subscriptions (with their opt-in). Every other session, and every pack without subscriptions, keeps the
/// gate it had.
fn subscribes(pack: &PackFns) -> bool {
    pack.subscribing
        && protocol_of(pack.protocol).is_ok_and(|p| p.subscriptions().opt_in().is_some())
}

/// The read-path gate of a session of `pack` for `identity`, with the read-only opt-in `extra` when given: for the read
/// session of a read run of a protocol with subscriptions the gate with the subscription opt-in as well
/// ([`PackFns::subscription_gate`]); otherwise [`PackFns::opt_in_gate`] or [`PackFns::gate`], as before.
pub(super) fn read_gate(
    pack: &PackFns,
    identity: &Identity,
    extra: Option<&str>,
) -> Result<GateFn, ProtoError> {
    match (subscribes(pack), extra) {
        (true, extra) => (pack.subscription_gate)(identity, extra),
        (false, Some(opt_in)) => (pack.opt_in_gate)(identity, opt_in),
        (false, None) => (pack.gate)(GatePath::Read, identity, &[]),
    }
}

/// An interrupt point of an interruptible run between its sessions (ADR 0033 WP14): with `asked` set, a progress step
/// of `session` that the native pump answers with [`Event::Interrupted`] while the caller's handle is raised, which
/// ends the run with `interrupted`. Without `asked` nothing is emitted.
pub(super) fn interrupt_point<'a>(asked: bool, session: &'static str) -> BoxFlow<'a, ()> {
    if !asked {
        return done(Ok(()));
    }
    let step = Step::Progress(Progress {
        session,
        step: "interrupt".to_string(),
        done: 0,
        total: 0,
    });
    ask(step, |event| match event {
        Event::Noted => Ok(Ok(())),
        Event::Interrupted => Ok(Err(DriverError::Interrupted)),
        event => Err(event),
    })
}

/// The empty identity of a session that has none (identify, probe).
pub(super) fn nobody() -> Identity {
    Identity {
        model: String::new(),
        firmware: String::new(),
        size: 0,
    }
}

/// A session behind `gate`, with the declared rates of the pack. A read-path session of a run whose pack table is
/// [`subscribing`] subscribes after the mode was entered and cancels before leave ([`super::exchange`]); no other
/// session does.
#[allow(clippy::too_many_arguments)]
pub(super) fn exchange<'a>(
    pack: PackFns,
    name: &'static str,
    path: GatePath,
    digest: String,
    identity: Identity,
    machine: Held<'a>,
    gate: GateFn,
    probe: bool,
    served: Option<ServedCheck>,
) -> BoxFlow<'a, SessionEnd> {
    unlocked_exchange(
        pack, name, path, digest, identity, machine, gate, probe, served, None,
    )
}

/// [`exchange`] of a session that starts with `unlock` (schema 0.3.33, [`super::unlock`]): `gate` is then the marked
/// gate of the session's path.
#[allow(clippy::too_many_arguments)]
fn unlocked_exchange<'a>(
    pack: PackFns,
    name: &'static str,
    path: GatePath,
    digest: String,
    identity: Identity,
    machine: Held<'a>,
    gate: GateFn,
    probe: bool,
    served: Option<ServedCheck>,
    unlock: Option<SessionUnlock>,
) -> BoxFlow<'a, SessionEnd> {
    and(declared_rates(pack.protocol), move |rates| {
        Box::new(Exchange::new(Setup {
            pack,
            name,
            path,
            digest,
            identity,
            machine,
            gate,
            rates,
            probe,
            served,
            subscribe: pack.subscribing & (path == GatePath::Read) & !probe,
            unlock,
        })) as BoxFlow<'a, SessionEnd>
    })
}

/// A session on the gate of its path ([`super::pack_gate`]); the write path has the saved backup's digest. With
/// `serving` on, a request-driven write of the identity checks its frames before the gate ([`super::served`]). In a
/// run with a secret, a session of an identity and path that an unlock entry covers runs behind the marked gate and
/// unlocks first ([`super::unlock`]).
pub(super) fn session_on<'a>(
    pack: PackFns,
    name: &'static str,
    digest: Option<String>,
    identity: Identity,
    machine: Held<'a>,
    serving: Serving,
) -> BoxFlow<'a, SessionEnd> {
    let (path, digest) = match digest {
        None => (GatePath::Read, String::new()),
        Some(digest) => (GatePath::Write, digest),
    };
    let subscribing = path == GatePath::Read && subscribes(&pack);
    let built = session_unlock(&pack, &identity, path)
        .and_then(|unlock| {
            let plain = || match path {
                GatePath::Read => read_gate(&pack, &identity, None),
                GatePath::Write => (pack.gate)(path, &identity, &[]),
            };
            let gate = session_gate(
                &pack,
                path,
                &identity,
                None,
                &[],
                subscribing,
                unlock.as_ref(),
                plain,
            );
            gate.map(|gate| (gate, unlock))
        })
        .and_then(|(gate, unlock)| {
            ServedCheck::of(&pack, &identity, serving).map(|check| (gate, check, unlock))
        });
    and(built, move |(gate, check, unlock)| {
        unlocked_exchange(
            pack, name, path, digest, identity, machine, gate, false, check, unlock,
        )
    })
}

/// The session of [`super::run_session`].
pub(crate) fn session<'a>(
    pack: &PackFns,
    name: &'static str,
    path: SessionPath<'_>,
    identity: &Identity,
    machine: Held<'a>,
) -> BoxFlow<'a, SessionEnd> {
    // a write-path session of the caller has no approved image: a request-driven write refuses every served frame
    let (digest, serving) = match path {
        SessionPath::Read => (None, Serving::Off),
        SessionPath::Write(saved) => (Some(saved.sha256().to_string()), Serving::Write(None)),
    };
    session_on(*pack, name, digest, identity.clone(), machine, serving)
}

/// A read session on the open link with the machine that `factory` builds for `identity`, on the read path.
fn machine_session<'a>(
    pack: PackFns,
    factory: fn(&Identity) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError>,
    identity: Identity,
    name: &'static str,
) -> BoxFlow<'a, Vec<u8>> {
    and(factory(&identity).map_err(DriverError::Pack), move |m| {
        session_on(pack, name, None, identity, Held::Owned(m), Serving::Off)
            .then(move |end| done(failed(name, end).map(image_of)))
    })
}

/// The announced size of a prepared-announced read (R8.11), as the driver last saw it.
pub(super) type AnnouncedCell = std::rc::Rc<std::cell::Cell<Option<usize>>>;

/// A machine that keeps the size its inner machine announces in a cell after every call that can change it. It hands
/// every call on unchanged: no frame, step, timeout, retry, mode or leave differs from the inner machine's.
pub(super) struct Announcing {
    pub(super) inner: Box<dyn rigpack_proto::Machine>,
    pub(super) announced: AnnouncedCell,
}

impl Announcing {
    fn noted(&mut self, actions: Vec<Action>) -> Vec<Action> {
        self.announced.set(self.inner.announced_size());
        actions
    }
}

impl rigpack_proto::Machine for Announcing {
    fn start(&mut self, now: Millis) -> Vec<Action> {
        let actions = self.inner.start(now);
        self.noted(actions)
    }
    fn feed(&mut self, bytes: &[u8], now: Millis) -> Vec<Action> {
        let actions = self.inner.feed(bytes, now);
        self.noted(actions)
    }
    fn tick(&mut self, now: Millis) -> Vec<Action> {
        let actions = self.inner.tick(now);
        self.noted(actions)
    }
    fn disconnected(&mut self) -> Vec<Action> {
        let actions = self.inner.disconnected();
        self.noted(actions)
    }
    fn purge(&self) -> Option<rigpack_proto::PurgeDecl> {
        self.inner.purge()
    }
    fn pause_before_send(&mut self) -> Millis {
        self.inner.pause_before_send()
    }
    fn take_repeat(&mut self) -> Option<rigpack_proto::Repeat> {
        self.inner.take_repeat()
    }
    fn take_answer_bound(&mut self) -> Option<(&'static str, u64)> {
        self.inner.take_answer_bound()
    }
    fn take_events(&mut self) -> Vec<rigpack_proto::events::Event> {
        self.inner.take_events()
    }
    fn mode(&self) -> rigpack_proto::Mode {
        self.inner.mode()
    }
    fn leave_frame(&self) -> Option<rigpack_proto::LeaveFrame> {
        self.inner.leave_frame()
    }
    fn accepts_leave_answer(&self, bytes: &[u8]) -> bool {
        self.inner.accepts_leave_answer(bytes)
    }
    fn subscriptions(&self) -> Vec<rigpack_proto::SubscriptionFrames> {
        self.inner.subscriptions()
    }
    fn accepts_subscription_answer(&self, step: &str, bytes: &[u8]) -> bool {
        self.inner.accepts_subscription_answer(step, bytes)
    }
    fn announced_size(&self) -> Option<usize> {
        self.inner.announced_size()
    }
}

/// A read session of a prepared-announced read (R8.11): [`machine_session`] with the machine that `factory` builds,
/// whose announced size lands in `announced`.
fn announcing_session<'a>(
    pack: PackFns,
    factory: fn(&Identity) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError>,
    identity: Identity,
    name: &'static str,
    announced: AnnouncedCell,
) -> BoxFlow<'a, Vec<u8>> {
    and(
        factory(&identity).map_err(DriverError::Pack),
        move |inner| {
            let m: Box<dyn rigpack_proto::Machine> = Box::new(Announcing { inner, announced });
            session_on(pack, name, None, identity, Held::Owned(m), Serving::Off)
                .then(move |end| done(failed(name, end).map(image_of)))
        },
    )
}

/// A full read of `identity` on the open link (a read, a backup, a read-back): for a model with a secret view (P32)
/// the privileged read behind the read-path gate with the view's read-only opt-in, else the plan read, whose machine
/// `plan_read` builds ([`machine_session`]).
fn full_read<'a>(
    pack: PackFns,
    plan_read: fn(&Identity) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError>,
    identity: Identity,
    name: &'static str,
) -> BoxFlow<'a, Vec<u8>> {
    match (pack.readback)(&identity).secret_view() {
        None => machine_session(pack, plan_read, identity, name),
        Some(view) => opt_in_session(pack, pack.privileged_read, &view.opt_in, identity, name)
            .then(move |end| done(failed(name, end).map(image_of))),
    }
}

/// A session on the open link with the machine that `factory` builds for `identity`, behind the read-path gate of the
/// pack's session with the read-only `opt_in` enabled as well ([`PackFns::opt_in_gate`], P32). It is always a
/// read-path session: no write-path gate is built for it.
fn opt_in_session<'a>(
    pack: PackFns,
    factory: fn(&Identity) -> Result<Box<dyn rigpack_proto::Machine>, ProtoError>,
    opt_in: &str,
    identity: Identity,
    name: &'static str,
) -> BoxFlow<'a, SessionEnd> {
    let built = factory(&identity)
        .map_err(DriverError::Pack)
        .and_then(|m| session_unlock(&pack, &identity, GatePath::Read).map(|u| (m, u)))
        .and_then(|(m, unlock)| {
            let plain = || read_gate(&pack, &identity, Some(opt_in));
            let path = GatePath::Read;
            session_gate(
                &pack,
                path,
                &identity,
                Some(opt_in),
                &[],
                subscribes(&pack),
                unlock.as_ref(),
                plain,
            )
            .map(|g| (m, g, unlock))
        });
    and(built, move |(machine, gate, unlock)| {
        let machine = Held::Owned(machine);
        unlocked_exchange(
            pack,
            name,
            GatePath::Read,
            String::new(),
            identity,
            machine,
            gate,
            false,
            None,
            unlock,
        )
    })
}

/// The drift check of a model that declares one (P32), on a freshly opened link: the pack's drift machine on a
/// read-path session with the check's read-only opt-in, then the compare of its two reads (`drift-detected`). A model
/// without a drift check opens nothing here.
fn drift_check<'a>(pack: PackFns, identity: Identity, receive: Option<usize>) -> BoxFlow<'a, ()> {
    let Some(check) = (pack.readback)(&identity).drift_check().cloned() else {
        return done(Ok(()));
    };
    let ranges = check.ranges.clone();
    open(receive)
        .then(move |()| opt_in_session(pack, pack.drift, &check.opt_in, identity, DRIFT_CHECK))
        .then(move |end| done(failed(DRIFT_CHECK, end).and_then(|o| drift_of(&ranges, o))))
}

/// The verification read of a model that declares one (schema 0.3.29, ADR 0039), on a freshly opened link after the
/// read-back: the pack's verification machine on a read-path session with the read's read-only opt-in, which must
/// return exactly the bytes of the declared ranges. A failed, short or interrupted read is an error, never `None`.
/// A model without a verification read opens nothing and sends nothing here (`None`).
fn verification_read<'a>(
    pack: PackFns,
    identity: Identity,
    receive: Option<usize>,
) -> BoxFlow<'a, Option<Vec<u8>>> {
    let decls = (pack.readback)(&identity);
    let Some(opt_in) = decls.verification_read().map(|v| v.opt_in.clone()) else {
        return done(Ok(None));
    };
    let size = decls.verification_size();
    open(receive)
        .then(move |()| {
            opt_in_session(
                pack,
                pack.verification,
                &opt_in,
                identity,
                readback::VERIFICATION,
            )
        })
        .then(move |end| {
            done(
                failed(readback::VERIFICATION, end)
                    .and_then(|o| readback::verification_of(size, o))
                    .map(Some),
            )
        })
}

/// The write session of an approved image on the open link, with the saved backup's digest.
fn write_session<'a>(
    pack: PackFns,
    identity: Identity,
    image: ApprovedImage,
    digest: String,
    values: &OperatorValues,
) -> BoxFlow<'a, ()> {
    let approved = image.image().to_vec();
    and(
        (pack.write)(&identity, image, values).map_err(DriverError::Pack),
        move |m| {
            let serving = Serving::Write(Some(approved));
            session_on(
                pack,
                "write",
                Some(digest),
                identity,
                Held::Owned(m),
                serving,
            )
            .then(|end| done(failed("write", end).map(drop)))
        },
    )
}

// ------------------------------------------------------------------ the backup

/// The backup folder of the options, when it is usable.
fn usable_dir<'a>(dir: Option<PathBuf>) -> BoxFlow<'a, Option<PathBuf>> {
    match dir {
        None => done(Ok(None)),
        Some(path) => folder(path.clone()).then(move |usable| done(Ok(usable.then_some(path)))),
    }
}

/// The backup folder of the options, which must be usable (`backup-dir-missing`).
pub(super) fn backup_dir<'a>(options: &DriverOptions) -> BoxFlow<'a, PathBuf> {
    let path = options.backup_dir.clone();
    usable_dir(options.backup_dir.clone())
        .then(move |dir| done(dir.ok_or(DriverError::BackupDirMissing { path })))
}

/// Save `backup` of a radio of `identity` in `dir`: both files stored and flushed, then the [`SavedBackup`].
pub(crate) fn save<'a>(
    dir: &Path,
    pack_id: &str,
    identity: &Identity,
    backup: &[u8],
) -> BoxFlow<'a, SavedBackup> {
    and(backup_files(dir, pack_id, identity, backup), |files| {
        let BackupFiles {
            image,
            image_bytes,
            sidecar,
            sidecar_bytes,
            sha256,
        } = files;
        let named = (image.clone(), sidecar.clone());
        store(image, image_bytes)
            .then(move |()| store(sidecar, sidecar_bytes))
            .then(move |()| done(Ok(saved_backup(named.0, named.1, sha256))))
    })
}

/// Open the link again: at most `attempts` times, each after `delay` milliseconds. The attempt that opened it (1 for
/// the first), or `reconnect-exhausted` naming the error of the last failed open.
pub(crate) fn reconnect<'a>(
    attempts: u32,
    delay: Millis,
    receive: Option<usize>,
) -> BoxFlow<'a, u32> {
    retry(1, attempts, delay, receive, None)
}

fn retry<'a>(
    n: u32,
    attempts: u32,
    delay: Millis,
    receive: Option<usize>,
    last: Option<IoError>,
) -> BoxFlow<'a, u32> {
    if n > attempts {
        return done(Err(DriverError::ReconnectExhausted { attempts, last }));
    }
    sleep(delay)
        .then(move |()| attempt(receive))
        .then(move |failed| match failed {
            None => done(Ok(n)),
            Some(error) => retry(n + 1, attempts, delay, receive, Some(error)),
        })
}

// ------------------------------------------------------------------ write

/// The packet write: the receive size from the pack's USB settings, then [`write_variant`].
pub(crate) fn write_packets_variant<'a>(
    pack: PackFns,
    options: DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> BoxFlow<'a, Report> {
    and(packet_size(pack.protocol), move |n| {
        write_variant(pack, options, variant_confirmed, image, Some(n))
    })
}

/// [`write_variant`] without the variant confirmation.
#[cfg(test)]
pub(crate) fn write<'a>(
    pack: PackFns,
    options: DriverOptions,
    image: Vec<u8>,
    receive: Option<usize>,
) -> BoxFlow<'a, Report> {
    write_variant(pack, options, false, image, receive)
}

/// Steps 1 to 3, then the live write (steps 4 to 10). `variant_confirmed` is this write's confirmation of a declared
/// variant difference (P34): it reaches only the dry-run plan and the model comparison of step 5. The write runs the
/// secret guard of step 5 (P48).
pub(crate) fn write_variant<'a>(
    pack: PackFns,
    options: DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
    receive: Option<usize>,
) -> BoxFlow<'a, Report> {
    write_guarded(pack, options, variant_confirmed, image, receive, true, true)
}

/// [`write_variant`], with the secret guard of step 5 (P48) when `guard` is set. A restore's write step runs without
/// it: its dry-run plan lists no secret view and its written report has the guard unchecked.
///
/// In an interruptible run ([`PackFns::interruptible`], ADR 0033 WP14) the interrupt is taken at the progress points of
/// the backup read, the drift check and the write session up to its last write frame. Once the write session has sent
/// its last write frame, the reconnect, the read-back and the compare run to their end without it; a failed read-back
/// or compare keeps its own code. With `ask_after` set, the handle is asked once more after the compare, and a raised
/// one ends the run with `interrupted`; a restore's write step leaves that to its restart step.
pub(crate) fn write_guarded<'a>(
    pack: PackFns,
    options: DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
    receive: Option<usize>,
    guard: bool,
    ask_after: bool,
) -> BoxFlow<'a, Report> {
    let checked = check_id(pack.id).and_then(|()| {
        let identity = (pack.identity)(&image).ok_or(DriverError::ImageUnknown)?;
        // R10.16: every declaration hook of the pack must return its dictionary's declaration for the image's
        // identity, before any line opens and in a dry run too; a restore's write step runs it here as well
        check_declarations(&pack, &identity)?;
        if image.len() != identity.size {
            return Err(DriverError::ImageSizePlan {
                model: identity.model,
                image: image.len(),
                plan: identity.size,
            });
        }
        check_minimum((pack.minimum)(), &identity.firmware, true)?;
        // P43: a forbidden write allowance of the image's model is refused before any line opens, flag or not
        check_write_allowance(&pack, &identity.model)?;
        // P44: the clone write kind needs the pack's clone entry, before any line opens and in a dry run too
        let kind = write_kind(&pack, options.clone)?;
        // P52: the operator values against the slots of the image's identity, before any line opens and in a dry
        // run too; a restore's write step has none, so an identity with a required slot is refused here
        crate::operator::check(&(pack.operator_slots)(&identity), &options.operator_values)?;
        Ok((identity, kind))
    });
    and(checked, move |(identity, kind)| {
        usable_dir(options.backup_dir.clone()).then(move |dir| {
            let model_status = (pack.model_access)(&identity.model).status;
            let missing = missing_access(
                missing(options.live, dir.is_some()),
                model_status,
                options.allow_unverified,
            );
            and(block_plan_of(pack.protocol), move |block_plan| {
                // the dry-run plan of this run: the dry run reports it, and a live write with an expected plan
                // compares its digest (ADR 0044 S2), so both come from this one function
                let build = |identity: Identity| {
                    let decls = (pack.readback)(&identity);
                    // P48: the declared secret views, listed only; nothing is compared in a dry run
                    let secret_views = decls
                        .secret_view()
                        .filter(|_| guard)
                        .map(|v| PlannedSecretView {
                            key: v.key.clone(),
                            ranges: v.ranges.clone(),
                        })
                        .into_iter()
                        .collect();
                    let operator_values = crate::operator::planned(
                        &(pack.operator_slots)(&identity),
                        &options.operator_values,
                    );
                    let planned = plan(
                        &block_plan,
                        identity,
                        image.len(),
                        missing,
                        options.all_blocks,
                    );
                    DryRunPlan {
                        variants: (pack.variants)().variants_of(&planned.identity.model),
                        variant_confirmed,
                        compatibility: (pack.compat)().planned_for(&planned.identity.model),
                        preserve: (pack.radio_owned)().planned(kind),
                        model_status,
                        allow_unverified: options.allow_unverified,
                        sessions: plan_drift(planned.sessions, &block_plan, decls.drift_check()),
                        secret_views,
                        allow_secret_change: options.allow_secret_change,
                        operator_values,
                        image_sha256: sha256_hex(&image),
                        ..planned
                    }
                };
                match (options.live, dir) {
                    (false, _) => done(Ok(Report::DryRun(build(identity)))),
                    (true, None) => done(Err(DriverError::BackupDirMissing {
                        path: options.backup_dir.clone(),
                    })),
                    (true, Some(dir)) => {
                        // ADR 0044 S2: after every check a dry run makes and after the backup-folder check, and
                        // before the overlay, any line, the backup read, any stored file and any frame, the run's own
                        // plan must have the digest the caller confirmed. The value reaches only this comparison.
                        if let Some(expected) = options.expected_plan.clone() {
                            let actual = super::digest::plan_digest(&build(identity.clone()));
                            if actual != expected {
                                return done(Err(DriverError::PlanDiffers { expected, actual }));
                            }
                        }
                        // P33: the generated values are laid in once, before any line opens and before the backup
                        // read, so a refusal sends nothing; the image policy (rule 7) then sees the overlaid image
                        let decls = (pack.generated)(&identity);
                        let before = image.clone();
                        let overlaid = overlay(
                            &decls,
                            options.sources.as_ref(),
                            (pack.regions)(&identity),
                            image,
                        );
                        and(overlaid, move |image| {
                            let live = Live {
                                pack,
                                options,
                                variant_confirmed,
                                dir,
                                block_plan,
                                receive,
                                decls,
                                before,
                                kind,
                                guard,
                                ask_after,
                            };
                            live.write(identity, image)
                        })
                    }
                }
            })
        })
    })
}

/// A live write whose preconditions hold.
struct Live {
    pack: PackFns,
    options: DriverOptions,
    /// This write's confirmation of a declared variant difference: it reaches only step 5.
    variant_confirmed: bool,
    dir: PathBuf,
    /// The pack's block plan: it picks the blocks the write sends.
    block_plan: BlockPlan,
    receive: Option<usize>,
    /// The generated values the pack declares for the identity (P33).
    decls: GeneratedValues,
    /// The image before the overlay: the counts of the write report compare against it.
    before: Vec<u8>,
    /// The write kind of the run (P44): `clone` with the run's explicit option.
    kind: Option<WriteKind>,
    /// The run has the secret guard of step 5 (P48); a restore's write step has not.
    guard: bool,
    /// An interruptible run asks the caller's handle once after the compare ([`write_guarded`]).
    ask_after: bool,
}

impl Live {
    /// Steps 4 to 7: the backup read, checked, saved, and the image approved. After the identity checks of step 5 (with
    /// the model decision of P45) the model access of P43 decides on the radio's model and the image's, with this
    /// write's explicit flag; then a write-as-is pair takes the radio's model string and a convert pair runs its rule
    /// over the backup; then the pack's radio-owned parts are laid in from the backup (P44). All of it comes before the
    /// backup is saved, before the drift check and before any write-path gate or the write factory. Last, the secret
    /// guard (P48) compares that image with the privileged backup in every range of the image identity's secret view:
    /// a difference without this run's `allow_secret_change` is `secret-differs`. The image that comes out is the one
    /// the policy approves and the read-back compares against.
    fn write<'a>(self, identity: Identity, image: Vec<u8>) -> BoxFlow<'a, Report> {
        let pack = self.pack;
        let confirmed = self.variant_confirmed;
        let flag = self.options.allow_unverified;
        let kind = self.kind;
        let guard = self.guard;
        let allow_secret_change = self.options.allow_secret_change;
        let operator_values = self.options.operator_values.clone();
        let id = identity.clone();
        open(self.receive)
            .then(move |()| full_read(pack, pack.read, id, "backup"))
            .then(move |backup| {
                let checked = check_compat(
                    &(pack.compat)(),
                    &(pack.variants)(),
                    confirmed,
                    (pack.minimum)(),
                    (&identity, &image),
                    ((pack.identity)(&backup), &backup),
                )
                .and_then(|(radio, decision)| {
                    // R10.16: a radio of another identity than the image's (a variant or a convertible model) gets the
                    // declaration check for its own identity, before the backup is saved
                    if radio != identity {
                        check_declarations(&pack, &radio)?;
                    }
                    // the backup identity is known here: the radio's model, then the image's
                    [&radio.model, &identity.model]
                        .into_iter()
                        .try_for_each(|m| check_access(&pack, m, AccessPath::Write, flag))?;
                    let (run, image, compatibility) =
                        compat_image(&pack, &decision, &identity, radio, image, &backup)?;
                    // P52: the operator values again, against the slots of the identity the write session runs
                    // under, before the backup is saved and before any write-path frame
                    let values =
                        crate::operator::check(&(pack.operator_slots)(&run), &operator_values)?;
                    // P44: the radio-owned parts, after the model decision and before the backup is saved
                    let (image, preserve) = preserve_image(&pack, &image, &backup, kind)?;
                    // P48: the secret guard, the last check of step 5, against the image identity's secret view
                    let decls = (pack.readback)(&identity);
                    let checked = guard & decls.secret_view().is_some();
                    let differing = match checked {
                        true => readback::secret_diffs(
                            &image,
                            &backup,
                            (pack.regions)(&identity),
                            &decls,
                        ),
                        false => Vec::new(),
                    };
                    if let Some(d) = differing.first().filter(|_| !allow_secret_change) {
                        return Err(DriverError::SecretDiffers {
                            view: d.key.clone(),
                            offset: d.offset,
                            size: d.size,
                            region: d.region.clone(),
                        });
                    }
                    let secret_guard = SecretGuardRecord {
                        checked,
                        allow_secret_change,
                        differing,
                    };
                    Ok((run, image, (compatibility, preserve, secret_guard), values))
                });
                and(checked, move |(run, image, reports, values)| {
                    save(&self.dir, pack.id, &run, &backup).then(move |saved| {
                        and((pack.approve)(&backup, image), move |approved| {
                            self.approved(run, saved, approved, reports, values)
                        })
                    })
                })
            })
    }

    /// Steps 7 to 10: the payload store (P49), then the unchanged stop, or the drift check, the write, the reconnect,
    /// the read-back and the compare. The payload is the approved image after the all-blocks choice, the very bytes the
    /// write session is built with; it and the plan are stored in the backup's folder before any further line opens.
    fn approved<'a>(
        self,
        identity: Identity,
        saved: SavedBackup,
        approved: ApprovedImage,
        (compatibility, preserve, secret_guard): (CompatResult, PreserveRecord, SecretGuardRecord),
        values: OperatorValues,
    ) -> BoxFlow<'a, Report> {
        let Live {
            pack,
            options,
            dir,
            block_plan,
            receive,
            decls,
            before,
            kind,
            ask_after,
            ..
        } = self;
        let approved = match options.all_blocks {
            true => approved.all_blocks(),
            false => approved,
        };
        let write_blocks = block_plan.write_blocks(&approved);
        let blocks = write_blocks.len();
        let expected = approved.image().to_vec();
        let generated = decls.entries(&before, &expected);
        let files = payload_files(
            &dir,
            pack.id,
            &expected,
            &PlanFacts {
                identity: &identity,
                backup_sha256: saved.sha256(),
                kind,
                all_blocks: approved.is_all_blocks(),
                blocks: &write_blocks,
                compatibility: &compatibility,
                preserve: &preserve,
                secret_guard: &secret_guard,
                generated: &generated,
                operator_values: &values,
            },
        );
        store_files(files).then(move |stored_payload| {
            // partial mode with nothing to write: stop after the store, before any further line or the write factory
            let partial = block_plan.partial_write & !approved.is_all_blocks();
            if partial & (blocks == 0) & (approved.image() == approved.backup()) {
                let (backup, sidecar, sha256) = saved.into_parts();
                return done(Ok(Report::Unchanged(Unchanged {
                    identity,
                    backup,
                    sidecar,
                    sha256,
                    compatibility,
                    preserve,
                    stored_payload,
                })));
            }
            Live::send(
                (pack, ask_after),
                options,
                receive,
                identity,
                saved,
                approved,
                (blocks, expected, generated),
                (compatibility, preserve, secret_guard, stored_payload),
                values,
            )
        })
    }

    /// Steps 8 to 10 after the store: the drift check, the write session, the reconnect, the read-back and the compare.
    #[allow(clippy::too_many_arguments)]
    fn send<'a>(
        (pack, ask_after): (PackFns, bool),
        options: DriverOptions,
        receive: Option<usize>,
        identity: Identity,
        saved: SavedBackup,
        approved: ApprovedImage,
        (blocks, expected, generated): (usize, Vec<u8>, Vec<rigpack_proto::GeneratedEntry>),
        (compatibility, preserve, secret_guard, stored_payload): (
            CompatResult,
            PreserveRecord,
            SecretGuardRecord,
            StoredPayload,
        ),
        values: OperatorValues,
    ) -> BoxFlow<'a, Report> {
        let digest = saved.sha256().to_string();
        let operator_values = crate::operator::used(&values);
        let (id, id2, id3) = (identity.clone(), identity.clone(), identity.clone());
        // once the write session has ended, its write was sent: the reconnect, the read-back and the compare run to
        // their end without the interrupt (ADR 0033 WP14), and a raised handle is taken only after them
        let settled = uninterruptible(pack);
        let ask = pack.interruptible & ask_after;
        drift_check(pack, identity.clone(), receive)
            .then(move |()| open(receive))
            .then(move |()| write_session(pack, id, approved, digest, &values))
            .then(move |()| {
                reconnect(
                    options.reconnect_attempts,
                    options.reconnect_delay_ms,
                    receive,
                )
            })
            .then(move |attempts| {
                full_read(settled, pack.read, id2, "read-back")
                    .then(move |read| {
                        // the verification read (ADR 0039) runs after every read-back of a model that declares
                        // one; nothing switches it off
                        verification_read(settled, id3, receive).then(move |v| done(Ok((read, v))))
                    })
                    .then(move |(read, verification)| {
                        let compared = readback::compare(
                            &expected,
                            &read,
                            verification.as_deref(),
                            (pack.regions)(&identity),
                            &(pack.readback)(&identity),
                        );
                        and(compared, move |readback_tolerance| {
                            let (backup, sidecar, sha256) = saved.into_parts();
                            interrupt_point(ask, "read-back").then(move |()| {
                                done(Ok(Report::Written(Written {
                                    identity,
                                    backup,
                                    sidecar,
                                    sha256,
                                    reconnect_attempts: attempts,
                                    blocks_written: blocks,
                                    readback_tolerance,
                                    generated,
                                    compatibility,
                                    preserve,
                                    secret_guard,
                                    stored_payload,
                                    operator_values,
                                })))
                            })
                        })
                    })
            })
    }
}

// ------------------------------------------------------------------ read

/// The packet read: the receive size from the pack's USB settings, then [`read`].
pub(crate) fn read_packets<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    mode: ReadMode,
) -> BoxFlow<'a, ReadImage> {
    and(packet_size(pack.protocol), move |n| {
        read(pack, options, identity, Some(n), mode)
    })
}

/// The read entry: the id, the rule of the read mode (a grown read needs the pack's `read_growth`), the backup
/// directory, one read-path session with the machine of the mode, the identity read, the save. No mode builds a
/// write-path gate or calls the write factory or the image policy.
pub(crate) fn read<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    receive: Option<usize>,
    mode: ReadMode,
) -> BoxFlow<'a, ReadImage> {
    let checked = check_id(pack.id)
        .and_then(|()| check_minimum((pack.minimum)(), &identity.firmware, false))
        // P43: a forbidden read allowance of the expected model is refused before any line opens
        .and_then(|()| check_access(&pack, &identity.model, AccessPath::Read, false))
        .and_then(|()| read_rule(pack.protocol, mode))
        // R8.10: the sans-IO prepared machine is built once before any line opens, so a mismatch between the
        // pack's prepared hooks and its declaration is a pack error with no frame and no backup
        .and_then(|rule| match rule {
            ReadRule::Prepared | ReadRule::PreparedAnnounced { .. } => {
                rule.factory(&pack)(&identity)
                    .map(|_| rule)
                    .map_err(DriverError::Pack)
            }
            _ => Ok(rule),
        });
    and(checked, move |rule| {
        backup_dir(&options).then(move |dir| {
            let id = identity.clone();
            // the size the prepared machine announces (R8.11); no other mode reads it
            let announced = AnnouncedCell::default();
            let noted = announced.clone();
            open(receive)
                .then(move |()| {
                    let factory = rule.factory(&pack);
                    // the read session of a read run, and only it, subscribes (ADR 0040 WP-E2)
                    let reading = subscribing(pack);
                    match rule {
                        ReadRule::Plan => full_read(reading, factory, id, "read"),
                        ReadRule::PreparedAnnounced { .. } => {
                            announcing_session(reading, factory, id, "read", noted)
                        }
                        _ => machine_session(reading, factory, id, "read"),
                    }
                })
                .then(move |image| {
                    let radio = rule
                        .radio(&pack, &identity, &image, announced.get())
                        .and_then(|(radio, expected)| {
                            radio
                                .ok_or(DriverError::BackupUnknown)
                                .map(|r| (r, expected))
                        })
                        .and_then(|(radio, expected)| {
                            check_model(&identity, &radio)?;
                            check_size(&expected, &radio, image.len())?;
                            // P43: the identity that was read, again, before the image is saved
                            check_access(&pack, &radio.model, AccessPath::Read, false)?;
                            Ok(radio)
                        });
                    and(radio, move |radio| {
                        save(&dir, pack.id, &radio, &image).then(move |saved| {
                            let (backup, sidecar, sha256) = saved.into_parts();
                            done(Ok(ReadImage {
                                identity: radio,
                                image,
                                backup,
                                sidecar,
                                sha256,
                            }))
                        })
                    })
                })
        })
    })
}

// ------------------------------------------------------------------ identify

/// The packet identify: the id, the receive size from the pack's USB settings, then [`identify`].
pub(crate) fn identify_packets<'a>(pack: PackFns) -> BoxFlow<'a, Identity> {
    and(
        check_id(pack.id).and_then(|()| packet_size(pack.protocol)),
        move |n| identify(pack, Some(n)),
    )
}

/// The identify entry: the id, the machine and the gate, one link, one read-path session behind the gate of the
/// empty session, the identity of its outcome.
pub(crate) fn identify<'a>(pack: PackFns, receive: Option<usize>) -> BoxFlow<'a, Identity> {
    let built = check_id(pack.id)
        .and_then(|()| (pack.identify)().map_err(DriverError::Pack))
        .and_then(|m| {
            (pack.probe_gate)()
                .map(|g| (m, g))
                .map_err(DriverError::Pack)
        });
    and(built, move |(machine, gate)| {
        open(receive)
            .then(move |()| {
                let (path, machine) = (GatePath::Read, Held::Owned(machine));
                exchange(
                    pack,
                    IDENTIFY,
                    path,
                    String::new(),
                    nobody(),
                    machine,
                    gate,
                    false,
                    None,
                )
            })
            .then(move |end| {
                let identity = failed(IDENTIFY, end)
                    .and_then(|o| identity_of(o, IDENTIFY))
                    .and_then(|identity| {
                        check_minimum((pack.minimum)(), &identity.firmware, false)
                            .map(|()| identity)
                    });
                // an interruptible identify asks once more after its session: a raised handle returns no identity
                and(identity, move |identity| {
                    interrupt_point(pack.interruptible, IDENTIFY).then(move |()| done(Ok(identity)))
                })
            })
    })
}

// ------------------------------------------------------------------ the rate search

/// The search: the pack's `rate_search` and serial `transport` (`pack`), then each candidate in order.
pub(crate) fn search<'a>(pack: PackFns) -> BoxFlow<'a, RateFound> {
    let settings = protocol_of(pack.protocol)
        .and_then(|p| match (p.rate_search, p.transport) {
            (Some(search), Some(line)) => Ok((search, line)),
            _ => Err(ProtoError::Spec {
                step: "rate_search".to_string(),
                message: "a rate search needs the pack's rate_search and a serial transport"
                    .to_string(),
            }),
        })
        .map_err(DriverError::Pack);
    and(settings, move |(search, line)| {
        candidate(pack, search, line, 0)
    })
}

/// The candidate `index`: one line set to its rate behind the read-path gate of the empty session, then its probes;
/// when every candidate is used up, `rate-not-found`.
fn candidate<'a>(
    pack: PackFns,
    search: RateSearch,
    line: TransportSettings,
    index: usize,
) -> BoxFlow<'a, RateFound> {
    let Some(&rate) = search.rates.get(index) else {
        return done(Err(DriverError::RateNotFound {
            rates: search.rates,
            attempts: search.attempts,
        }));
    };
    let control = Control::Line(TransportSettings {
        rate,
        ..line.clone()
    });
    open(None)
        .then(move |()| {
            and(
                (pack.probe_gate)().map_err(DriverError::Pack),
                move |gate| {
                    map_control(control.clone()).then(move |requests| {
                        let gated = gate_requests(&*gate, GatePath::Read, &requests);
                        and(gated, move |gated| set_line(control, gated))
                    })
                },
            )
        })
        .then(move |()| probes(pack, search, line, index, rate, 1))
}

/// Carry out a line setting: its gated vendor requests in order, or (none) the control itself.
fn set_line<'a>(
    control: Control,
    gated: Vec<rigpack_proto::GatedVendorRequest>,
) -> BoxFlow<'a, ()> {
    if gated.is_empty() {
        return apply(Step::Control(GatedControl::new(control)));
    }
    gated.into_iter().fold(done(Ok(())), |flow, request| {
        flow.then(move |()| apply(Step::Vendor(request)))
    })
}

/// The probe `attempt` of a candidate, after the pause when it is not the first.
fn probes<'a>(
    pack: PackFns,
    search: RateSearch,
    line: TransportSettings,
    index: usize,
    rate: u32,
    attempt: u32,
) -> BoxFlow<'a, RateFound> {
    if attempt > search.attempts {
        return candidate(pack, search, line, index + 1);
    }
    let pause = match attempt {
        1 => done(Ok(())),
        _ => sleep(search.pause_ms),
    };
    pause
        .then(move |()| probe(pack))
        .then(move |answered| match answered {
            true => done(Ok(RateFound {
                rate,
                candidate: index + 1,
                attempt,
            })),
            false => probes(pack, search, line, index, rate, attempt + 1),
        })
}

/// One probe on the set line: the pack's probe machine behind the read-path gate of the empty session. `true`: the
/// radio answered; `false`: the probe failed. An error ends the search.
fn probe<'a>(pack: PackFns) -> BoxFlow<'a, bool> {
    let built = (pack.probe)()
        .and_then(|m| (pack.probe_gate)().map(|g| (m, g)))
        .map_err(DriverError::Pack);
    and(built, move |(machine, gate)| {
        let machine = Held::Owned(machine);
        exchange(
            pack,
            "probe",
            GatePath::Read,
            String::new(),
            nobody(),
            machine,
            gate,
            true,
            None,
        )
        .then(|end| done(Ok(end.outcome.is_ok())))
    })
}

// ------------------------------------------------------------------ live get and live set

/// The keys as the factories take them.
pub(super) fn key_refs(keys: &[String]) -> Vec<&str> {
    keys.iter().map(String::as_str).collect()
}

/// The pairs as the factories take them.
pub(super) fn pair_refs(pairs: &[(String, Value)]) -> Vec<(&str, Value)> {
    pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect()
}

/// The live get entry: the id, the keys, the factory, one line, one read-path session.
pub(crate) fn live_get<'a>(
    pack: PackFns,
    identity: Identity,
    keys: Vec<String>,
) -> BoxFlow<'a, LiveValues> {
    live_get_on(pack, identity, keys, false)
}

/// [`live_get`] over packet transports: after the keys, a pack without USB settings is `pack`, before anything is
/// opened. The receive size itself is the packet lines' ([`super::session::SizedPacketLines`]).
pub(crate) fn live_get_packets<'a>(
    pack: PackFns,
    identity: Identity,
    keys: Vec<String>,
) -> BoxFlow<'a, LiveValues> {
    live_get_on(pack, identity, keys, true)
}

/// The receive-size rule of a live entry: over packets (`packets`), the pack's USB settings must declare one.
fn live_receive(pack: &PackFns, packets: bool) -> Result<(), DriverError> {
    match packets {
        true => packet_size(pack.protocol).map(drop),
        false => Ok(()),
    }
}

fn live_get_on<'a>(
    pack: PackFns,
    identity: Identity,
    keys: Vec<String>,
    packets: bool,
) -> BoxFlow<'a, LiveValues> {
    let checked = check_id(pack.id)
        .and_then(|()| check_minimum((pack.minimum)(), &identity.firmware, false))
        .and_then(|()| check_keys(keys.iter().map(String::as_str)))
        .and_then(|()| live_receive(&pack, packets));
    and(checked, move |()| {
        get_session(pack, identity.clone(), keys, "live-get")
            .then(move |values| done(Ok(LiveValues { identity, values })))
    })
}

/// One read-path live-get session `name` of `keys` on a freshly opened line, with a fresh machine of the pack. The
/// machine is built before the line is opened.
fn get_session<'a>(
    pack: PackFns,
    identity: Identity,
    keys: Vec<String>,
    name: &'static str,
) -> BoxFlow<'a, Vec<(String, Value)>> {
    let machine = (pack.live_get)(&identity, &key_refs(&keys)).map_err(DriverError::Pack);
    and(machine, move |m| {
        open(None)
            .then(move |()| session_on(pack, name, None, identity, Held::Owned(m), Serving::Off))
            .then(move |end| done(failed(name, end).and_then(|o| values_of(o, &keys))))
    })
}

/// The live set entry, in the rule order of [`super::live`]. A model with live-set options (schema 0.3.16) runs the
/// steps after the backup in [`live_declared`].
pub(crate) fn live_set<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    pairs: Vec<(String, Value)>,
) -> BoxFlow<'a, LiveOutcome> {
    live_set_on(pack, options, identity, pairs, false)
}

/// [`live_set`] over packet transports: with the machine factories, a pack without USB settings is `pack`, in a dry
/// run too and before anything is opened. The receive size itself is the packet lines'
/// ([`super::session::SizedPacketLines`]).
pub(crate) fn live_set_packets<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    pairs: Vec<(String, Value)>,
) -> BoxFlow<'a, LiveOutcome> {
    live_set_on(pack, options, identity, pairs, true)
}

fn live_set_on<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    pairs: Vec<(String, Value)>,
    packets: bool,
) -> BoxFlow<'a, LiveOutcome> {
    let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
    let declared = (pack.live_set_options)(&identity);
    let checked = check_id(pack.id)
        // R10.16: every declaration hook against the dictionary for the run's identity, before anything is opened and
        // in a dry run too
        .and_then(|()| check_declarations(&pack, &identity))
        .and_then(|()| check_minimum((pack.minimum)(), &identity.firmware, true))
        // P43: a forbidden write allowance is refused before any line opens, flag or not
        .and_then(|()| check_write_allowance(&pack, &identity.model))
        .and_then(|()| check_keys(keys.iter().map(String::as_str)))
        .and_then(|()| check_link_opt_in(&declared, &keys))
        .and_then(|()| {
            (pack.live_set)(&identity, &pair_refs(&pairs))
                .and_then(|_| (pack.live_get)(&identity, &key_refs(&keys)))
                .map_err(DriverError::Pack)
        })
        .and_then(|_| live_receive(&pack, packets));
    and(checked, move |_| match options.live {
        false => usable_dir(options.backup_dir.clone()).then(move |dir| {
            let sessions = live_sessions(pack.protocol, &declared, &keys);
            done(Ok(LiveOutcome {
                report: LiveReport::DryRun(LivePlan {
                    identity,
                    pairs,
                    sessions,
                    missing: missing(false, dir.is_some()),
                }),
                detail: Default::default(),
            }))
        }),
        true => backup_dir(&options).then(move |dir| {
            and(preflight(pack, &identity, &pairs), move |()| {
                live_run(
                    pack,
                    options.allow_unverified,
                    dir,
                    identity,
                    keys,
                    pairs,
                    declared,
                )
            })
        }),
    })
}

/// Step 5: every pair on its own, its set machine started and its first batch gated on the write path, then each set
/// frame the pack lists for the pair ([`rigpack_proto::DriverPack::live_set_frames`]) gated on its own, on the same
/// write-path gate. A factory error is `pack`, a refusal `gate-refused`. The gated frames are dropped here.
pub(super) fn preflight(
    pack: PackFns,
    identity: &Identity,
    pairs: &[(String, Value)],
) -> Result<(), DriverError> {
    let refused = |refusal| DriverError::GateRefused {
        path: GatePath::Write,
        refusal,
    };
    let gate = (pack.gate)(GatePath::Write, identity, &[]).map_err(DriverError::Pack)?;
    pair_refs(pairs).into_iter().try_for_each(|pair| {
        let pair = std::slice::from_ref(&pair);
        (pack.live_set)(identity, pair)
            .map_err(DriverError::Pack)
            .and_then(|mut machine| gate.actions(machine.start(0)).map_err(refused))
            // the set frames the machine sends after its first batch (past an enter frame, say): each gated on its
            // own, then dropped
            .and_then(|_| (pack.live_set_frames)(identity, pair).map_err(DriverError::Pack))
            .and_then(|frames| {
                frames.into_iter().try_for_each(|frame| {
                    gate.actions(vec![Action::Send(frame)])
                        .map(drop)
                        .map_err(refused)
                })
            })
    })
}

/// Steps 6 to 11 of a live set: the backup, then the steps of a model without options, or those of
/// [`live_declared`].
fn live_run<'a>(
    pack: PackFns,
    allow_unverified: bool,
    dir: PathBuf,
    identity: Identity,
    keys: Vec<String>,
    pairs: Vec<(String, Value)>,
    declared: rigpack_proto::LiveSetOptions,
) -> BoxFlow<'a, LiveOutcome> {
    let id = identity.clone();
    let backup = open(None)
        .then(move |()| full_read(pack, pack.read, id, "backup"))
        .then({
            let (dir, identity) = (dir.clone(), identity.clone());
            move |image| {
                let checked = check_backup(
                    (pack.minimum)(),
                    &identity,
                    (pack.identity)(&image),
                    image.len(),
                )
                // P43: after the backup identity check (the radio's model is the identity's), before the backup is
                // saved and before any set session
                .and_then(|()| {
                    check_access(&pack, &identity.model, AccessPath::Write, allow_unverified)
                });
                and(checked, move |()| save(&dir, pack.id, &identity, &image))
            }
        });
    backup.then(move |saved| match declared.is_empty() {
        true => live_plain(pack, dir, identity, keys, pairs, saved),
        false => live_declared::run(pack, dir, identity, pairs, declared, saved),
    })
}

/// Steps 8 to 11 of a live set of a model without live-set options.
fn live_plain<'a>(
    pack: PackFns,
    dir: PathBuf,
    identity: Identity,
    keys: Vec<String>,
    pairs: Vec<(String, Value)>,
    saved: SavedBackup,
) -> BoxFlow<'a, LiveOutcome> {
    {
        get_session(pack, identity.clone(), keys.clone(), "live-get").then(move |old| {
            let (record, text) =
                live_record(&dir, pack.id, &identity, saved.sha256(), &old, &pairs);
            let (id, id2) = (identity.clone(), identity.clone());
            let digest = saved.sha256().to_string();
            let set = pairs.clone();
            store(record.clone(), text)
                .then(move |()| {
                    let machine = (pack.live_set)(&id, &pair_refs(&set)).map_err(DriverError::Pack);
                    and(machine, move |m| {
                        open(None)
                            .then(move |()| {
                                session_on(
                                    pack,
                                    "live-set",
                                    Some(digest),
                                    id,
                                    Held::Owned(m),
                                    Serving::Off,
                                )
                            })
                            .then(|end| done(failed("live-set", end).map(drop)))
                    })
                })
                .then(move |()| get_session(pack, id2, keys, "live-read-back"))
                .then(move |read_back| {
                    and(compare_live(&pairs, &read_back), move |()| {
                        let (backup, sidecar, sha256) = saved.into_parts();
                        done(Ok(LiveOutcome {
                            report: LiveReport::Set(LiveSet {
                                identity,
                                backup,
                                sidecar,
                                sha256,
                                record,
                                old,
                                read_back,
                            }),
                            detail: Default::default(),
                        }))
                    })
                })
        })
    }
}
