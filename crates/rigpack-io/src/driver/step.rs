//! The session core of rigpack-io (SPEC G3, R10; ADR 0028): every radio session of the driver as a sans-IO step
//! machine.
//!
//! A [`Core`] runs one driver operation (identify, read, write with backup, live get, live set, the rate search, or
//! one session of [`super::run_session`]). It never blocks and performs nothing itself: [`Core::start`] and
//! [`Core::step`] hand back one [`Output`] at a time, either a [`Step`] for the pump to carry out or the operation's
//! end. The pump answers each step with exactly one [`Event`]:
//!
//! | step                         | answer                                                                    |
//! |------------------------------|---------------------------------------------------------------------------|
//! | [`Step::Folder`]             | [`Event::Folder`]: does the backup folder exist and accept a file         |
//! | [`Step::Open`]               | [`Event::Opened`], or [`Event::Failed`]: open or reopen the link          |
//! | [`Step::Sleep`]              | [`Event::Slept`]: wait on the pump's clock                                |
//! | [`Step::Clock`]              | [`Event::Tick`]: the link's clock now                                     |
//! | [`Step::Send`]               | [`Event::Sent`], [`Event::Disconnected`] or [`Event::Failed`]             |
//! | [`Step::Receive`]            | [`Event::Received`], [`Event::Disconnected`] or [`Event::Failed`]         |
//! | [`Step::Map`]                | [`Event::Requests`] or [`Event::Failed`]: the link's vendor requests      |
//! | [`Step::Control`], [`Step::Vendor`] | [`Event::Applied`], [`Event::Disconnected`] or [`Event::Failed`]   |
//! | [`Step::Store`]              | [`Event::Stored`] or [`Event::StoreFailed`]                               |
//! | [`Step::Progress`]           | [`Event::Noted`], or [`Event::Interrupted`] (see below)                   |
//!
//! An event that does not answer the pending step ends the run with `io`; after its end a core emits nothing more.
//!
//! A native pump that holds the caller's interrupt handle ([`super::Interrupt`], schema 0.3.16, P30) answers a
//! [`Step::Progress`] with [`Event::Interrupted`] while the handle is raised. The core takes it only at the interrupt
//! points of a live set of a model with live-set options (before each set item and before the link session); at every
//! other progress step it reads it as [`Event::Noted`]. A pump without a handle never sends it. The cores of the
//! interruptible entries (ADR 0033 WP14: identify, read, write and restore) also take it at the progress points of their
//! sessions; a sent write's read-back and compare run to their end before a raised handle ends the run.
//!
//! The rules live here, in this order and with these codes, never in a pump: the pack id, the image checks, the dry
//! run, the backup folder (asked before anything is opened), the gate of every action batch (built with
//! [`super::pack_gate`] on the session's own path, narrowed only by the announced bounds of a write session and by the
//! bounds that accepted answers announce in a read session, R10.22, ADR 0054), the declared rates, the
//! disconnect rules, the backup digest, the identity checks, the image policy, the reconnect (its attempts, its delay)
//! and the compares. A frame leaves the core only as a [`GatedFrame`] that the gate created, a vendor request only as a
//! [`GatedVendorRequest`], and a line setting only as a [`GatedControl`] whose rate the pack declares. The whole batch
//! is gated before any of it is emitted. The core computes the backup files (name, image, sidecar) and emits no
//! write-path frame before the pump confirmed both stored ([`Event::Stored`]).
//!
//! The read and write entries take the caller's per-run secret ([`Core::with_secret`], ADR 0040 WP-A4) and check it
//! when the core starts, before any step, with the native driver's rule and codes (`secret-missing`, `secret-invalid`).
//! An admitted secret is held for the core's run only: its sessions on a declared path unlock behind the marked gate
//! exactly as in [`super::Driver::with_secret`], and it is dropped at the end. No step, event, end or error carries it.
//!
//! The core uses no file, no thread, no wall clock and no transport. [`super::run_session`] and [`super::Driver`] are
//! its native pump.
//!
//! No step carries bytes to send other than a gated frame:
//!
//! ```compile_fail,E0308
//! use rigpack_io::driver::step::Step;
//! let _ = Step::Send { frame: vec![1u8], not_before: 0 };
//! ```
//!
//! and a gated control is made only by the core:
//!
//! ```compile_fail,E0451
//! use rigpack_io::driver::step::GatedControl;
//! use rigpack_io::Control;
//! let _ = GatedControl { control: Control::Reset };
//! ```

use std::path::PathBuf;

use rigpack_proto::{
    DriverPack, GatedFrame, GatedVendorRequest, Identity, Machine, Millis, ReadMode, VendorRequest,
};
use serde_json::Value;

use super::exchange::Held;
use super::flow::FlowExt;
use super::rules::{check_id, gatt_settings};
use super::unlock::{self, Admission, Scoped};
use super::{
    flow, Driver, DriverOptions, LiveReport, LiveValues, PackFns, RateFound, ReadImage, Report,
    SessionEnd, SessionPath,
};
use crate::ble::GATT_MAX_RECEIVE;
use crate::error::{DriverError, IoError, RadioEvent};
use crate::transport::Control;

/// A line setting the core admitted: its rate is one the pack declares. Only the core makes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GatedControl {
    control: Control,
}

impl GatedControl {
    /// A control the core admitted.
    pub(crate) fn new(control: Control) -> GatedControl {
        GatedControl { control }
    }

    /// The control, for the link that applies it.
    pub fn into_control(self) -> Control {
        self.control
    }
}

/// How far a session is: a machine's `Progress`, with the session's name. It changes nothing that is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// The session.
    pub session: &'static str,
    /// The machine's step.
    pub step: String,
    /// Done so far.
    pub done: usize,
    /// In total.
    pub total: usize,
}

/// What the core asks the pump to do. Each step is answered by one [`Event`].
#[derive(Debug)]
pub enum Step {
    /// Tell whether this backup folder is usable (an existing directory).
    Folder(PathBuf),
    /// Open the link, or open it again. A packet link receives at most `receive` bytes at a time.
    Open {
        /// The receive size of a packet link (none for a stream link, or when the opener knows it).
        receive: Option<usize>,
    },
    /// Wait this many milliseconds on the pump's clock.
    Sleep(Millis),
    /// Tell the link's clock.
    Clock,
    /// Send this frame on the link, not before the link's clock reads `not_before`.
    Send {
        /// The frame the gate admitted.
        frame: GatedFrame,
        /// Wait on the pump's clock until the link's clock reads this, then send.
        not_before: Millis,
    },
    /// Receive what arrives on the link by `deadline` (on the link's clock).
    Receive {
        /// The deadline.
        deadline: Millis,
    },
    /// Tell the inert vendor requests that carry out this control on the link (none when the link applies it
    /// itself). Nothing is applied.
    Map(Control),
    /// Apply this line setting on the link.
    Control(GatedControl),
    /// Perform this vendor request on the link.
    Vendor(GatedVendorRequest),
    /// Store a backup file or a live record: create it new and flush it; keep an existing equal file; never
    /// overwrite a different one.
    Store {
        /// The file.
        path: PathBuf,
        /// Its content.
        bytes: Vec<u8>,
    },
    /// Show how far the session is.
    Progress(Progress),
}

/// Why the pump could not store a file.
#[derive(Debug)]
pub enum StoreFailure {
    /// A file of that name exists with other content; it was kept.
    Different,
    /// The file could not be written or flushed.
    Io(std::io::Error),
}

/// The pump's answer to a [`Step`].
#[derive(Debug)]
pub enum Event {
    /// The backup folder is usable, or not.
    Folder {
        /// It is an existing directory that accepts a file.
        usable: bool,
    },
    /// The link is open.
    Opened,
    /// The wait is over.
    Slept,
    /// The link's clock reads `now`.
    Tick {
        /// The link's clock.
        now: Millis,
    },
    /// The frame was sent; the link's clock reads `now`.
    Sent {
        /// The link's clock after the send.
        now: Millis,
    },
    /// These bytes arrived; the link's clock reads `now`.
    Received {
        /// What arrived.
        bytes: Vec<u8>,
        /// The link's clock after the receive.
        now: Millis,
    },
    /// The link's vendor requests for the control, in order.
    Requests(Vec<VendorRequest>),
    /// The control or the vendor request was applied.
    Applied,
    /// The file was stored and flushed, or an equal one was kept.
    Stored,
    /// The file was not stored.
    StoreFailed(StoreFailure),
    /// The progress was shown.
    Noted,
    /// The progress was shown, and the caller's interrupt handle is raised (schema 0.3.16, P30): the answer of a native
    /// pump with an interrupt handle to a [`Step::Progress`].
    Interrupted,
    /// The link is gone (as [`Event::Failed`] with [`IoError::Disconnected`]).
    Disconnected,
    /// The link, the opener or the transport failed (a timeout, a disconnect, a fault).
    Failed(IoError),
}

/// What the core hands back: a step for the pump, or the end of the operation.
#[derive(Debug)]
pub enum Output<T> {
    /// Carry this out and answer it.
    Step(Step),
    /// The operation ended: its result, or the error of the rule that ended it.
    End(Result<T, DriverError>),
}

/// A flow's answer: a step to emit, or its result.
pub(crate) enum Poll<T> {
    Emit(Step),
    Ready(Result<T, DriverError>),
}

/// A step machine: called first without an event, then with the answer to each step it emitted.
pub(crate) trait Flow<T> {
    fn resume(&mut self, event: Option<Event>) -> Poll<T>;
}

/// A boxed flow.
pub(crate) type BoxFlow<'a, T> = Box<dyn Flow<T> + 'a>;

/// The error of an event that does not answer the pending step (`io`).
pub(crate) fn unexpected(event: Option<Event>) -> DriverError {
    DriverError::Io(IoError::Unsupported(format!(
        "the event {event:?} does not answer the pending step of the session core"
    )))
}

thread_local! {
    /// The unsolicited events of the innermost collecting scope ([`collecting`]) on this thread: none outside one.
    static COLLECTED: std::cell::RefCell<Option<Vec<RadioEvent>>> =
        const { std::cell::RefCell::new(None) };
}

/// The scope that was in force before a collecting scope: put back when the collecting scope ends, also by a panic.
struct Scope(Option<Vec<RadioEvent>>);

impl Drop for Scope {
    fn drop(&mut self) {
        let outer = self.0.take();
        COLLECTED.with(|c| c.replace(outer));
    }
}

/// Run `run` in a fresh collecting scope: returns its result and the events [`collect`] and [`forward`] handed in
/// meanwhile, in arrival order. The scope in force before is put back unchanged.
pub(crate) fn collecting<R>(run: impl FnOnce() -> R) -> (R, Vec<RadioEvent>) {
    let _outer = Scope(COLLECTED.with(|c| c.replace(Some(Vec::new()))));
    let result = run();
    let events = COLLECTED.with(|c| c.borrow_mut().take());
    (result, events.unwrap_or_default())
}

/// The unsolicited events a machine set aside in the session `session` (`Machine::take_events`), handed to the
/// collecting scope in force. Information only: nothing reads them to decide anything.
pub(crate) fn collect(session: &'static str, events: Vec<rigpack_proto::Event>) {
    forward(
        events
            .into_iter()
            .map(|e| RadioEvent {
                session: session.to_string(),
                id: e.id,
                at_ms: e.at,
                frame: e.frame,
                warning: None,
            })
            .collect(),
    );
}

/// Hand collected events to the collecting scope in force; outside one they are dropped.
pub(crate) fn forward(events: Vec<RadioEvent>) {
    if events.is_empty() {
        return;
    }
    COLLECTED.with(|c| {
        if let Some(collected) = c.borrow_mut().as_mut() {
            collected.extend(events);
        }
    });
}

/// The session core of one driver operation, with the result type `T`.
pub struct Core<'a, T> {
    flow: Option<BoxFlow<'a, T>>,
    pending: bool,
    /// The unsolicited events of the sessions that ended so far, in arrival order.
    events: Vec<RadioEvent>,
    /// The secret check of a read or write entry, made once when the core starts.
    admission: Option<Admission>,
    /// The caller's per-run secret ([`Core::with_secret`]), until the core starts.
    secret: Option<rigpack_proto::SecretValue>,
    /// The run state of the admitted secret, from the start to the end of the run.
    run: Option<Scoped>,
}

impl<T> std::fmt::Debug for Core<'_, T> {
    /// Whether the core has ended, waits for an answer and holds a secret; never a secret byte or length.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("ended", &self.flow.is_none())
            .field("pending", &self.pending)
            .field(
                "secret",
                &unlock::held(self.secret.is_some() || self.run.is_some()),
            )
            .finish_non_exhaustive()
    }
}

impl<'a, T> Core<'a, T> {
    pub(crate) fn new(flow: BoxFlow<'a, T>) -> Core<'a, T> {
        Core {
            flow: Some(flow),
            pending: false,
            events: Vec::new(),
            admission: None,
            secret: None,
            run: None,
        }
    }

    /// A read or write entry's core: [`Core::new`] with the secret check of `admission` when it starts.
    pub(super) fn admitting(flow: BoxFlow<'a, T>, admission: Admission) -> Core<'a, T> {
        Core {
            admission: Some(admission),
            ..Core::new(flow)
        }
    }

    /// This core with `secret` as the secret of its run only (schema 0.3.33, ADR 0040 WP-A4), as
    /// [`super::Driver::with_secret`] for the native driver. A read or write entry checks it when the core starts, before
    /// its first step, against the unlock entry that applies to the run's known identity on a path of the run (the
    /// given identity of a read, the image's of a write): a required slot without a secret is `secret-missing`, a
    /// secret of the wrong encoding or length `secret-invalid`, and a secret no unlock entry covers is dropped. An
    /// admitted secret is held for this core's run only, makes every session on a declared path unlock behind the marked
    /// gate as the native driver does, and is dropped at the run's end. A core of any other entry drops it unused.
    /// Without it a read or write entry makes the same check with no secret.
    pub fn with_secret(self, secret: rigpack_proto::SecretValue) -> Core<'a, T> {
        let secret = self.admission.as_ref().map(|_| secret);
        Core { secret, ..self }
    }

    /// Takes the unsolicited events (ADR 0037) that arrived in the sessions of this core since the last call, in
    /// arrival order, each with the name of its session: after the core's end (`Ok` or `Err`) they are all of the
    /// run's. Information only: no rule, gate or result of the core depends on them.
    pub fn take_events(&mut self) -> Vec<RadioEvent> {
        std::mem::take(&mut self.events)
    }

    /// The first output.
    pub fn start(&mut self) -> Output<T> {
        self.resume(None)
    }

    /// The next output, after `event` answered the last step.
    pub fn step(&mut self, event: Event) -> Output<T> {
        self.resume(Some(event))
    }

    fn resume(&mut self, event: Option<Event>) -> Output<T> {
        if self.flow.is_some() {
            if let Some(admission) = self.admission.take() {
                // the first call: the secret is checked before anything else, as in the native driver's run
                match admission.admit(self.secret.take()) {
                    Ok(run) => self.run = run,
                    Err(e) => {
                        self.flow = None;
                        return Output::End(Err(e));
                    }
                }
            }
        }
        let Some(flow) = self.flow.as_mut() else {
            return Output::End(Err(DriverError::Io(IoError::Unsupported(
                "the session core has ended".to_string(),
            ))));
        };
        let run = &mut self.run;
        let (poll, events) = if self.pending == event.is_some() {
            collecting(|| {
                let resume = || {
                    flow.resume(event.map(|e| match e {
                        Event::Disconnected => Event::Failed(IoError::Disconnected),
                        e => e,
                    }))
                };
                match run.as_mut() {
                    Some(run) => run.within(resume),
                    None => resume(),
                }
            })
        } else {
            (Poll::Ready(Err(unexpected(event))), Vec::new())
        };
        self.events.extend(events);
        match poll {
            Poll::Emit(step) => {
                self.pending = true;
                Output::Step(step)
            }
            Poll::Ready(result) => {
                self.flow = None;
                Output::End(match self.run.take() {
                    Some(run) => run.finish(result),
                    None => result,
                })
            }
        }
    }
}

/// A write of `image` (or its dry run) over stream links, in the rule order of [`super::Driver::write`], without the
/// variant confirmation.
pub fn write<P: DriverPack + 'static>(
    options: &DriverOptions,
    image: Vec<u8>,
) -> Core<'static, Report> {
    write_variant::<P>(options, false, image)
}

/// [`write`] with this write's confirmation of a declared variant difference (P34, [`super::Driver::confirm_variant`]).
pub fn write_variant<P: DriverPack + 'static>(
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    let admission = Admission::write(&Driver::<P>::fns(), &image);
    Core::admitting(
        flow::write_variant(
            Driver::<P>::fns(),
            options.clone(),
            variant_confirmed,
            image,
            None,
        ),
        admission,
    )
}

/// [`write`] over packet links: the receive size comes from the pack's USB settings.
pub fn write_packets<P: DriverPack + 'static>(
    options: &DriverOptions,
    image: Vec<u8>,
) -> Core<'static, Report> {
    write_packets_variant::<P>(options, false, image)
}

/// [`write_variant`] over packet links.
pub fn write_packets_variant<P: DriverPack + 'static>(
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    let admission = Admission::write(&Driver::<P>::fns(), &image);
    Core::admitting(
        flow::write_packets_variant(
            Driver::<P>::fns(),
            options.clone(),
            variant_confirmed,
            image,
        ),
        admission,
    )
}

/// A read of a radio of `identity` over stream links ([`super::Driver::read`]).
pub fn read<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
) -> Core<'static, ReadImage> {
    read_with::<P>(options, identity, ReadMode::Plan)
}

/// [`read`] in a read mode ([`super::Driver::read_with`]).
pub fn read_with<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    Core::admitting(
        flow::read(
            Driver::<P>::fns(),
            options.clone(),
            identity.clone(),
            None,
            mode,
        ),
        Admission::read(&Driver::<P>::fns(), identity),
    )
}

/// [`read`] over packet links.
pub fn read_packets<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
) -> Core<'static, ReadImage> {
    read_packets_with::<P>(options, identity, ReadMode::Plan)
}

/// [`read_with`] over packet links.
pub fn read_packets_with<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    Core::admitting(
        flow::read_packets(Driver::<P>::fns(), options.clone(), identity.clone(), mode),
        Admission::read(&Driver::<P>::fns(), identity),
    )
}

/// [`write_variant`] with the interruptible table ([`super::Driver::write_interruptible`], ADR 0033 WP14): before the
/// last write frame, the `interrupted` answer to a progress step ends the run with `interrupted`, the leave frame is
/// sent once when the radio's mode was entered, and no later session runs. After it, the read-back of the sent write
/// runs to its end and is compared; a failed compare keeps its code, and then one more progress step answered with
/// `interrupted` ends the run with `interrupted`. Every other rule of [`write_variant`] holds; with no `interrupted`
/// answer the result is that of [`write_variant`] (with that one more progress step after the compare).
pub fn write_variant_interruptible<P: DriverPack + 'static>(
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    let admission = Admission::write(&Driver::<P>::fns(), &image);
    Core::admitting(
        flow::write_variant(
            Driver::<P>::interruptible_fns(),
            options.clone(),
            variant_confirmed,
            image,
            None,
        ),
        admission,
    )
}

/// [`write_variant_interruptible`] over packet links.
pub fn write_packets_variant_interruptible<P: DriverPack + 'static>(
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    let admission = Admission::write(&Driver::<P>::fns(), &image);
    Core::admitting(
        flow::write_packets_variant(
            Driver::<P>::interruptible_fns(),
            options.clone(),
            variant_confirmed,
            image,
        ),
        admission,
    )
}

/// [`read_with`] with the interruptible table ([`super::Driver::read_with_interruptible`]): the `interrupted` answer
/// to a progress step ends the run with `interrupted` and nothing is saved. With no `interrupted` answer the steps and
/// the result are those of [`read_with`].
pub fn read_with_interruptible<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    Core::admitting(
        flow::read(
            Driver::<P>::interruptible_fns(),
            options.clone(),
            identity.clone(),
            None,
            mode,
        ),
        Admission::read(&Driver::<P>::fns(), identity),
    )
}

/// [`read_with_interruptible`] over packet links.
pub fn read_packets_with_interruptible<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    Core::admitting(
        flow::read_packets(
            Driver::<P>::interruptible_fns(),
            options.clone(),
            identity.clone(),
            mode,
        ),
        Admission::read(&Driver::<P>::fns(), identity),
    )
}

/// An identify over a stream link ([`super::Driver::identify`]).
pub fn identify<P: DriverPack + 'static>() -> Core<'static, Identity> {
    Core::new(flow::identify(Driver::<P>::fns(), None))
}

/// [`identify`] over a packet link.
pub fn identify_packets<P: DriverPack + 'static>() -> Core<'static, Identity> {
    Core::new(flow::identify_packets(Driver::<P>::fns()))
}

/// [`identify`] with the interruptible table ([`super::Driver::identify_interruptible`], ADR 0033 WP14): the
/// `interrupted` answer to a progress step ends the run with `interrupted` and no identity, after the leave frame once
/// when the radio's mode was entered. With no `interrupted` answer the frames and the result are those of [`identify`].
pub fn identify_interruptible<P: DriverPack + 'static>() -> Core<'static, Identity> {
    Core::new(flow::identify(Driver::<P>::interruptible_fns(), None))
}

/// [`identify_interruptible`] over a packet link.
pub fn identify_packets_interruptible<P: DriverPack + 'static>() -> Core<'static, Identity> {
    Core::new(flow::identify_packets(Driver::<P>::interruptible_fns()))
}

/// The receive size of a GATT step core: [`GATT_MAX_RECEIVE`], independent of any USB settings, after the pack's id
/// is a key and the pack declares `ble` settings (`pack` otherwise, before any step), as in the native GATT runs.
fn gatt_receive(pack: &PackFns) -> Result<usize, DriverError> {
    check_id(pack.id)?;
    gatt_settings(pack.protocol)?;
    Ok(GATT_MAX_RECEIVE)
}

/// [`identify`] over a GATT link: the frames, gate paths and rule order of [`identify_packets`], with a receive size of
/// [`GATT_MAX_RECEIVE`]. A pack without `ble` settings ends with `pack` before any open step.
pub fn identify_gatt<P: DriverPack + 'static>() -> Core<'static, Identity> {
    gatt_identify(Driver::<P>::fns())
}

/// [`identify_gatt`] with the interruptible table (as [`identify_interruptible`]).
pub fn identify_gatt_interruptible<P: DriverPack + 'static>() -> Core<'static, Identity> {
    gatt_identify(Driver::<P>::interruptible_fns())
}

/// The GATT identify core of a function table.
pub(super) fn gatt_identify(pack: PackFns) -> Core<'static, Identity> {
    Core::new(flow::and(gatt_receive(&pack), move |n| {
        flow::identify(pack, Some(n))
    }))
}

/// [`read_with`] over a GATT link: the flow of [`read_packets_with`], with a receive size of [`GATT_MAX_RECEIVE`]. A
/// pack without `ble` settings ends with `pack` before any step.
pub fn read_gatt_with<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    gatt_read(Driver::<P>::fns(), options, identity, mode)
}

/// [`read_gatt_with`] with the interruptible table (as [`read_with_interruptible`]).
pub fn read_gatt_with_interruptible<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    gatt_read(Driver::<P>::interruptible_fns(), options, identity, mode)
}

fn gatt_read(
    pack: PackFns,
    options: &DriverOptions,
    identity: &Identity,
    mode: ReadMode,
) -> Core<'static, ReadImage> {
    let admission = Admission::read(&pack, identity);
    let (options, identity) = (options.clone(), identity.clone());
    Core::admitting(
        flow::and(gatt_receive(&pack), move |n| {
            flow::read(pack, options, identity, Some(n), mode)
        }),
        admission,
    )
}

/// [`write_variant`] over a GATT link: the flow of [`write_packets_variant`] (dry run by default, backup before the
/// write, identity checks, policy, write, reconnect, read-back and compare), with a receive size of
/// [`GATT_MAX_RECEIVE`]. A pack without `ble` settings ends with `pack` before any step.
pub fn write_gatt_variant<P: DriverPack + 'static>(
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    gatt_write(Driver::<P>::fns(), options, variant_confirmed, image)
}

/// [`write_gatt_variant`] with the interruptible table (as [`write_variant_interruptible`]).
pub fn write_gatt_variant_interruptible<P: DriverPack + 'static>(
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    gatt_write(
        Driver::<P>::interruptible_fns(),
        options,
        variant_confirmed,
        image,
    )
}

fn gatt_write(
    pack: PackFns,
    options: &DriverOptions,
    variant_confirmed: bool,
    image: Vec<u8>,
) -> Core<'static, Report> {
    let admission = Admission::write(&pack, &image);
    let options = options.clone();
    Core::admitting(
        flow::and(gatt_receive(&pack), move |n| {
            flow::write_variant(pack, options, variant_confirmed, image, Some(n))
        }),
        admission,
    )
}

/// A live get of `keys` ([`super::Driver::live_get`]).
pub fn live_get<P: DriverPack + 'static>(
    identity: &Identity,
    keys: &[&str],
) -> Core<'static, LiveValues> {
    Core::new(flow::live_get(
        Driver::<P>::fns(),
        identity.clone(),
        owned_keys(keys),
    ))
}

/// A live set of `pairs` (or its dry run) ([`super::Driver::live_set`]).
pub fn live_set<P: DriverPack + 'static>(
    options: &DriverOptions,
    identity: &Identity,
    pairs: &[(&str, Value)],
) -> Core<'static, LiveReport> {
    Core::new(
        flow::live_set(
            Driver::<P>::fns(),
            options.clone(),
            identity.clone(),
            owned_pairs(pairs),
        )
        .then(|o| flow::done(Ok(o.report))),
    )
}

/// The serial rate search ([`super::Driver::search_rate`]).
pub fn search_rate<P: DriverPack + 'static>() -> Core<'static, RateFound> {
    Core::new(flow::search(Driver::<P>::fns()))
}

/// One session of `machine` on `path` for `identity`, on a link that is already open ([`super::run_session`]).
pub fn session<'a, P: DriverPack + 'static>(
    name: &'static str,
    path: SessionPath<'_>,
    identity: &Identity,
    machine: &'a mut dyn Machine,
) -> Core<'a, SessionEnd> {
    Core::new(flow::session(
        &Driver::<P>::fns(),
        name,
        path,
        identity,
        Held::Lent(machine),
    ))
}

/// The keys, owned.
pub(crate) fn owned_keys(keys: &[&str]) -> Vec<String> {
    keys.iter().map(|k| k.to_string()).collect()
}

/// The pairs, owned.
pub(crate) fn owned_pairs(pairs: &[(&str, Value)]) -> Vec<(String, Value)> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.clone()))
        .collect()
}
