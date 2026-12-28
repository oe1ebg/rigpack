//! The native pump of the session core ([`super::step`], ADR 0028): [`run_session`] and every driver entry carry out
//! the core's steps over a [`SessionLink`] (a stream or a packet link, [`super::link`]), an opener, the injected
//! [`Clock`] and the backup folder, and hold no rule of their own.
//!
//! The pump performs one step at a time and answers it: it opens or reopens the link through the opener, sleeps on
//! the clock, sends a gated frame (after sleeping until the step's `not_before` on the link's clock), receives until
//! the step's deadline, asks the link for the vendor requests of a control, applies a gated control or performs a
//! gated vendor request, tells whether the backup folder is usable (it exists and accepts a probe file,
//! [`super::backup::probe_dir`]), and stores a file under the store rules
//! ([`super::backup`]). A pump that holds the caller's interrupt handle ([`super::Interrupt`]) answers a progress step
//! with [`Event::Interrupted`] while the handle is raised, and with [`Event::Noted`] otherwise; what an interrupt does
//! is the core's. The rules of a session (the gate of every batch, the declared rates, the announced bounds, the
//! bounds that accepted answers narrow on a read path (R10.22, ADR 0055), the backup digest, the disconnect rules, the probe rule) are the core's ([`super::exchange`]). There is no second
//! loop: every radio session of rigpack runs on the core, with this pump as its native driver.

use rigpack_proto::{
    DriverPack, Failure, GatedFrame, GatedVendorRequest, Identity, Machine, Millis, Outcome,
    VendorRequest,
};

use super::backup;
use super::link::{LinkOpener, Packets, SessionLink};
use super::rules::SavedBackup;
use super::step::{self, Core, Event, Output, Step};
use super::{Clock, Interrupt};
use crate::error::{DriverError, LeaveOutcome, Result};
use crate::transport::{Control, PacketOpener};

#[cfg(test)]
pub(crate) use super::exchange::Narrowed;
#[cfg(test)]
pub(crate) use super::rules::image_of;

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
    pub outcome: std::result::Result<Outcome, Failure>,
    /// The frames sent.
    pub frames: usize,
    /// The byte runs a drain of a purge received and kept from the machine, in order (none without a purge).
    pub discarded: Vec<Vec<u8>>,
    /// What became of the leave frame when the machine failed after it had entered the radio's mode (ADR 0033 WP14):
    /// none when no leave frame was due. The leave frame is counted in `frames` when it was sent.
    pub leave: Option<LeaveOutcome>,
}

/// Run `machine` to its end on one gate path for `identity`, over `link`, waiting on `clock` (SPEC G3, R10): one
/// session of the session core ([`step::session`]), with this function as its native pump. The gate is
/// [`super::pack_gate`]`::<P>` of the path (on the write path narrowed by the announced bounds, on the read path by
/// the bounds that the machine's accepted answers announce, R10.22); every action batch is
/// gated as a whole before anything in it is performed. `name` names the session in the errors (`backup`, `write`,
/// `read-back`, `read`, or the caller's own).
///
/// Once the machine has entered the radio's mode, a session that ends by its failure, by the error of a rule or by a
/// disconnect sends the machine's leave frame once, through the gate of the path (ADR 0033 WP14): the outcome is the
/// session end's `leave` or the error's [`DriverError::Left`], and the code stays the error's.
///
/// Returns the machine's outcome or failure and the frames sent, or the error of the rule that ended the session:
/// `gate-refused`, `configure-rate`, `announced-bound`, `backup-digest`, `write-disconnected`,
/// `send-after-disconnect`, `machine-failed` (a read-path disconnect), `io`, `pack`, and `served-bytes-differ` for a
/// served frame (this entry has no approved image to check one against) or, on the write path of an identity with a
/// request-driven write, a plain frame that the read path does not admit.
pub fn run_session<P: DriverPack + 'static>(
    name: &'static str,
    path: SessionPath<'_>,
    identity: &Identity,
    machine: &mut dyn Machine,
    link: &mut dyn SessionLink,
    clock: &mut dyn Clock,
) -> std::result::Result<SessionEnd, DriverError> {
    let mut pump = Pump {
        lines: None,
        link: Some(Box::new(Lent(link))),
        clock,
        interrupt: None,
    };
    pump.run(step::session::<P>(name, path, identity, machine))
}

/// Open the link again: at most `attempts` times, each after `delay` milliseconds on the clock (the core's
/// [`flow::reconnect`]). Returns the link and the attempt that opened it (1 for the first).
#[cfg(test)]
pub(crate) fn reconnect(
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
    attempts: u32,
    delay: Millis,
) -> std::result::Result<(Box<dyn SessionLink>, u32), DriverError> {
    let mut lines = StreamLines(opener);
    let mut pump = Pump {
        lines: Some(&mut lines),
        link: None,
        clock,
        interrupt: None,
    };
    let n = pump.run(Core::new(super::flow::reconnect(attempts, delay, None)))?;
    Ok((
        pump.link
            .take()
            .expect("the attempt that succeeded opened the link"),
        n,
    ))
}

/// Carry out `core` over the links of `lines`, waiting on `clock`.
pub(crate) fn pump<T>(
    core: Core<'_, T>,
    lines: &mut dyn Lines,
    clock: &mut dyn Clock,
) -> std::result::Result<T, DriverError> {
    let mut pump = Pump {
        lines: Some(lines),
        link: None,
        clock,
        interrupt: None,
    };
    pump.run(core)
}

/// [`pump`] with the caller's interrupt handle: a progress step is answered with [`Event::Interrupted`] while it is
/// raised.
pub(crate) fn pump_interruptible<T>(
    core: Core<'_, T>,
    lines: &mut dyn Lines,
    clock: &mut dyn Clock,
    interrupt: &mut dyn Interrupt,
) -> std::result::Result<T, DriverError> {
    let mut pump = Pump {
        lines: Some(lines),
        link: None,
        clock,
        interrupt: Some(interrupt),
    };
    pump.run(core)
}

/// Carry out `core`, which opens no link and waits on no clock (the backup save).
pub(crate) fn pump_files<T>(core: Core<'_, T>) -> std::result::Result<T, DriverError> {
    let mut pump = Pump {
        lines: None,
        link: None,
        clock: &mut super::SystemClock,
        interrupt: None,
    };
    pump.run(core)
}

/// How the pump opens a link: a stream opener, or a packet opener with the core's receive size.
pub(crate) trait Lines {
    fn open(&mut self, receive: Option<usize>) -> Result<Box<dyn SessionLink>>;
}

/// The links of a stream opener (or of any opener that knows its receive size).
pub(crate) struct StreamLines<'a>(pub(crate) &'a mut dyn LinkOpener);

impl Lines for StreamLines<'_> {
    fn open(&mut self, _receive: Option<usize>) -> Result<Box<dyn SessionLink>> {
        self.0.open_link()
    }
}

/// The links of a packet opener, each receiving at most the core's receive size.
pub(crate) struct PacketLines<'a>(pub(crate) &'a mut dyn PacketOpener);

impl Lines for PacketLines<'_> {
    fn open(&mut self, receive: Option<usize>) -> Result<Box<dyn SessionLink>> {
        Packets {
            opener: &mut *self.0,
            max_len: receive.unwrap_or_default(),
        }
        .open_link()
    }
}

/// The links of a packet opener for a flow whose sessions do not carry the receive size (the live get and live set):
/// each link receives at most `receive`, the `in_buffer_size` of the pack's USB settings, unless the core names its
/// own size. The flow refuses a pack without USB settings (`pack`) before any line opens.
pub(crate) struct SizedPacketLines<'a> {
    pub(crate) opener: &'a mut dyn PacketOpener,
    pub(crate) receive: usize,
}

impl Lines for SizedPacketLines<'_> {
    fn open(&mut self, receive: Option<usize>) -> Result<Box<dyn SessionLink>> {
        Packets {
            opener: &mut *self.opener,
            max_len: receive.unwrap_or(self.receive),
        }
        .open_link()
    }
}

/// The caller's link of [`run_session`], as a link the pump holds.
struct Lent<'a>(&'a mut dyn SessionLink);

impl SessionLink for Lent<'_> {
    fn send(&mut self, frame: GatedFrame) -> Result<()> {
        self.0.send(frame)
    }

    fn recv(&mut self, deadline: Millis) -> Result<Vec<u8>> {
        self.0.recv(deadline)
    }

    fn now(&self) -> Millis {
        self.0.now()
    }

    fn apply(&mut self, control: Control) -> Result<()> {
        self.0.apply(control)
    }

    fn vendor_requests(&self, control: &Control) -> Result<Vec<VendorRequest>> {
        self.0.vendor_requests(control)
    }

    fn vendor(&mut self, request: GatedVendorRequest) -> Result<Vec<u8>> {
        self.0.vendor(request)
    }
}

/// The pump: the opener, the link it holds, the clock, the caller's interrupt handle.
struct Pump<'p, 'l> {
    lines: Option<&'p mut dyn Lines>,
    link: Option<Box<dyn SessionLink + 'l>>,
    clock: &'p mut dyn Clock,
    interrupt: Option<&'p mut dyn Interrupt>,
}

/// A link result as the core's event.
fn answer(result: Result<Event>) -> Event {
    result.unwrap_or_else(Event::Failed)
}

impl Pump<'_, '_> {
    /// Hand the core every answer until it ends. Its unsolicited events go to the collecting scope of the run
    /// ([`Driver::take_events`](super::Driver::take_events)).
    fn run<T>(&mut self, mut core: Core<'_, T>) -> std::result::Result<T, DriverError> {
        let mut output = core.start();
        loop {
            let step = match output {
                Output::Step(step) => step,
                Output::End(result) => {
                    step::forward(core.take_events());
                    return result;
                }
            };
            output = core.step(self.perform(step));
        }
    }

    /// Carry out one step and answer it.
    fn perform(&mut self, step: Step) -> Event {
        let Pump {
            lines,
            link,
            clock,
            interrupt,
        } = self;
        match step {
            Step::Folder(path) => Event::Folder {
                usable: backup::probe_dir(&path).is_ok(),
            },
            Step::Open { receive } => {
                let lines = lines
                    .as_mut()
                    .expect("the core opens links only with an opener");
                match lines.open(receive) {
                    Ok(opened) => {
                        *link = Some(opened);
                        Event::Opened
                    }
                    Err(error) => Event::Failed(error),
                }
            }
            Step::Sleep(ms) => {
                clock.sleep(ms);
                Event::Slept
            }
            Step::Store { path, bytes } => {
                backup::store(&path, &bytes).map_or_else(Event::StoreFailed, |()| Event::Stored)
            }
            Step::Progress(_) => match interrupt.as_mut().is_some_and(|i| i.interrupted()) {
                true => Event::Interrupted,
                false => Event::Noted,
            },
            Step::Clock => Event::Tick {
                now: held(link).now(),
            },
            Step::Send { frame, not_before } => {
                let link = held(link);
                let wait = not_before.saturating_sub(link.now());
                if wait > 0 {
                    clock.sleep(wait);
                }
                answer(link.send(frame).map(|()| Event::Sent { now: link.now() }))
            }
            Step::Receive { deadline } => {
                let link = held(link);
                answer(link.recv(deadline).map(|bytes| Event::Received {
                    bytes,
                    now: link.now(),
                }))
            }
            Step::Map(control) => answer(held(link).vendor_requests(&control).map(Event::Requests)),
            Step::Control(control) => answer(
                held(link)
                    .apply(control.into_control())
                    .map(|()| Event::Applied),
            ),
            Step::Vendor(request) => answer(held(link).vendor(request).map(|_| Event::Applied)),
        }
    }
}

/// The link the pump holds; the core opens one before any step on it.
fn held<'a, 'l>(link: &'a mut Option<Box<dyn SessionLink + 'l>>) -> &'a mut (dyn SessionLink + 'l) {
    link.as_deref_mut()
        .expect("the core opens the link before it uses it")
}
