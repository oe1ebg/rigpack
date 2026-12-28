//! The restore run (SPEC G3, R10; schema 0.3.17, capability P31, F25): a backup file written to the radio, a bounded
//! wait for the radio's restart, then the live set of the caller's items in the pack's declared order, on the session
//! core. [`run`] carries it out over stream transports, [`run_packets`] over packet transports, with one rule order.
//!
//! Before anything is opened, also in a dry run, in this order (a refusal names no step):
//!
//! 1. The backup file: the pack's [`rigpack_proto::DriverPack::backup_state`]. A container whose state marker is not
//!    radio-read (a new-file state or a stored value outside the enum) is `backup-not-radio-read`; a radio-read
//!    container gives its embedded image; a file without a marker is taken as a raw image. The plain write never asks.
//! 2. The identity of the image (`image-unknown`, step `write`) and the pack's restore declaration of its model: none,
//!    or a requested key outside the declared items, is `restore-not-declared` and names the model or the item.
//! 3. The live-set pre-checks of [`super::live`], unchanged: an empty request or a key twice is `live-keys`, a link
//!    item without its opt-in `live-link-not-opted-in`, a key or value the pack's live machines cannot build `pack`;
//!    over packets, a pack without USB settings is `pack` too (a receive takes at most their `in_buffer_size`); in a
//!    live run, every set frame passes the pre-flight write-path gate (`gate-refused`).
//!
//! The caller's items are sorted into the declared order. Then three steps, each on the gated sessions it uses today:
//!
//! * `write`: the write of [`super::flow::write_variant`] with every rule of [`super::Driver::write`] (backup, identity
//!   checks, image policy, gated write, the reconnect of rule 9, read-back), except the secret guard of step 5 (P48):
//!   a restore puts back the radio's own backup, so its written report has the guard unchecked. Over packets it is the
//!   packet write, with its reconnect through the packet opener. Without the live flag it returns its own dry-run
//!   plan, and the run returns the plan of the three steps without opening anything.
//! * `restart`: the run's own bounded reopen. Each probe opens one line and runs the pack's identify machine on one
//!   read-path session behind the read-path gate of the empty session (no write-path gate, no write factory). The
//!   wait time is the link time of each probe plus the `poll_ms` pause before the next probe, slept on the injected
//!   clock; no probe starts once `limit_ms` has passed since the wait began, and no pause is slept for a probe that
//!   would start after it (`restore-restart-timeout`, naming the
//!   limit and the probes). An unanswered probe (its session ended without an identity) is waited out; an answer of
//!   another model than the written image's is `model-mismatch`; any other error of a probe ends the step. Over
//!   packets only, a probe whose device open fails is unanswered too, with a link time of 0, and counts in the probes:
//!   a packet radio may drop off the bus while it restarts. Over streams a failed open still ends the step (`io`).
//! * `live-set`: the caller's interrupt is asked first (a raised one ends the run with `live-interrupted` and nothing
//!   put back, before any live-set frame), then the live set of [`super::flow::live_set`] (over packets
//!   [`super::flow::live_set_packets`]) with its full rule order.
//!
//! A failed step ends the run with its own error, code unchanged, and names the step; no later step runs.
//!
//! The interrupt (ADR 0033 WP14). [`super::Driver::restore`] and [`super::Driver::restore_packets`] ask the caller's
//! handle only at the start of the `live-set` step. [`super::Driver::restore_interruptible`] and
//! [`super::Driver::restore_packets_interruptible`] ask it at every step; the checks before any line opens and a dry
//! run take none and open nothing:
//!
//! * `write`: at the progress points of the backup read, the drift check and the write session up to its last write
//!   frame, as an interruptible write. A raised handle ends the run with `interrupted`, step `write`; the leave frame is
//!   sent once when the radio's mode was entered, and no later step runs. The backup and payload files stored before
//!   stay. Once the last write frame is out, the reconnect, the read-back and the compare run to their end without it;
//!   a failed read-back or compare keeps its own code.
//! * `restart`: before each probe and at each progress point of a probe's session. A raised handle ends the run with
//!   `interrupted`, step `restart` (after a sent write, before any probe); no further probe starts.
//! * `live-set`: as in the plain entry, with the rules of [`super::Driver::live_set_interruptible`].

use rigpack_proto::{GatePath, Identity, Millis, Restore};
use serde_json::Value;

use super::exchange::Held;
use super::flow::{
    and, ask, done, exchange, interrupt_point, live_set, live_set_packets, nobody, preflight,
    sleep, uninterruptible, write_guarded, FlowExt,
};
use super::link::LinkOpener;
use super::live::LivePlan;
use super::live_declared::interrupted;
use super::rules::{
    check_declarations, check_id, check_keys, check_link_opt_in, check_model, identity_of,
    live_sessions, packet_size,
};
use super::session::{pump_interruptible, Lines, SizedPacketLines, StreamLines};
use super::step::{owned_pairs, BoxFlow, Core, Event, Flow, Poll, Step};
use super::{Clock, DriverOptions, Interrupt, PackFns, Report};
use crate::error::{DriverError, RestoreError, RestoreStep};
use crate::report::{RestartWait, RestoreDone, RestorePlan, RestoreReport};
use crate::transport::PacketOpener;

/// The session name of a restart probe.
const PROBE: &str = "restart-probe";

/// What a step ends with: its result, or its error with the step's name.
type Ended<T> = Result<T, RestoreError>;

/// The restore entry: the core's restore run over the lines of `opener`, with the caller's interrupt handle. `pack`
/// decides where it is taken: with the plain table only at the start of the live-set step, with the interruptible
/// table ([`super::Driver::restore_interruptible`]) at every step as the module documents.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run(
    pack: &PackFns,
    options: &DriverOptions,
    variant_confirmed: bool,
    file: &[u8],
    items: &[(&str, Value)],
    opener: &mut dyn LinkOpener,
    clock: &mut dyn Clock,
    interrupt: &mut dyn Interrupt,
) -> Result<RestoreReport, RestoreError> {
    let run = Run {
        pack,
        options,
        variant_confirmed,
        file,
        items,
        packets: false,
    };
    run.on(&mut StreamLines(opener), clock, interrupt)
}

/// [`run`] over the devices of a packet `opener`: a receive takes at most the `in_buffer_size` of the pack's USB
/// settings. A pack without them is refused (`pack`) with the checks before any line, so in a dry run too, and the
/// opener is never asked.
#[allow(clippy::too_many_arguments)]
pub(crate) fn run_packets(
    pack: &PackFns,
    options: &DriverOptions,
    variant_confirmed: bool,
    file: &[u8],
    items: &[(&str, Value)],
    opener: &mut dyn PacketOpener,
    clock: &mut dyn Clock,
    interrupt: &mut dyn Interrupt,
) -> Result<RestoreReport, RestoreError> {
    let mut lines = SizedPacketLines {
        opener,
        // a pack without USB settings gets size 0 here; the checks refuse it before any line opens
        receive: packet_size(pack.protocol).unwrap_or_default(),
    };
    let run = Run {
        pack,
        options,
        variant_confirmed,
        file,
        items,
        packets: true,
    };
    run.on(&mut lines, clock, interrupt)
}

/// The inputs of one restore run, and its transport kind.
struct Run<'r> {
    pack: &'r PackFns,
    options: &'r DriverOptions,
    variant_confirmed: bool,
    file: &'r [u8],
    items: &'r [(&'r str, Value)],
    packets: bool,
}

impl Run<'_> {
    /// The core's restore run over `lines`.
    fn on(
        self,
        lines: &mut dyn Lines,
        clock: &mut dyn Clock,
        interrupt: &mut dyn Interrupt,
    ) -> Result<RestoreReport, RestoreError> {
        let core = Core::new(restore(
            *self.pack,
            self.options.clone(),
            self.variant_confirmed,
            self.file.to_vec(),
            owned_pairs(self.items),
            self.packets,
        ));
        match pump_interruptible(core, lines, clock, interrupt) {
            Ok(ended) => ended,
            Err(error) => Err(RestoreError { step: None, error }),
        }
    }
}

/// A flow whose error is its result, so that the step's name can be put on it.
struct Settle<'a, T>(BoxFlow<'a, T>);

impl<T> Flow<Result<T, DriverError>> for Settle<'_, T> {
    fn resume(&mut self, event: Option<Event>) -> Poll<Result<T, DriverError>> {
        match self.0.resume(event) {
            Poll::Emit(step) => Poll::Emit(step),
            Poll::Ready(result) => Poll::Ready(Ok(result)),
        }
    }
}

fn settle<'a, T: 'a>(flow: BoxFlow<'a, T>) -> BoxFlow<'a, Result<T, DriverError>> {
    Box::new(Settle(flow))
}

/// `flow` as step `step`: its error becomes the result, with the step's name.
fn at<'a, T: 'a>(step: RestoreStep, flow: BoxFlow<'a, T>) -> BoxFlow<'a, Ended<T>> {
    settle(flow).then(move |r| {
        done(Ok(r.map_err(|error| RestoreError {
            step: Some(step),
            error,
        })))
    })
}

/// What the checks before any line found.
struct Checked {
    image: Vec<u8>,
    identity: Identity,
    declaration: Restore,
    /// The caller's items in the declared order.
    pairs: Vec<(String, Value)>,
    /// Over packets, the receive size of the pack's USB settings; `None` over streams.
    receive: Option<usize>,
}

/// Rule 1: the image of a backup file, or `backup-not-radio-read`.
fn backup_image(pack: &PackFns, file: Vec<u8>) -> Result<Vec<u8>, DriverError> {
    match (pack.backup_state)(&file) {
        None => Ok(file),
        Some((image, true)) => Ok(image),
        Some((_, false)) => Err(DriverError::BackupNotRadioRead {
            state: "other".to_string(),
        }),
    }
}

/// Rule 2: the restore declaration of the identity's model, and the caller's items in its order.
fn declared(
    pack: &PackFns,
    identity: &Identity,
    pairs: Vec<(String, Value)>,
) -> Result<(Restore, Vec<(String, Value)>), DriverError> {
    let declaration = (pack.restore)(identity).ok_or_else(|| {
        DriverError::RestoreNotDeclared(format!(
            "the model {} has no restore declaration",
            identity.model
        ))
    })?;
    if let Some((key, _)) = pairs.iter().find(|(k, _)| !declaration.items.contains(k)) {
        return Err(DriverError::RestoreNotDeclared(format!(
            "the item {key:?} is not in the restore order of the model {}",
            identity.model
        )));
    }
    let mut sorted = pairs;
    sorted.sort_by_key(|(k, _)| declaration.items.iter().position(|d| d == k));
    Ok((declaration, sorted))
}

/// Rules 1 to 3, before any line opens. Over packets (`packets`), a pack without USB settings is `pack` with the
/// live-set pre-checks, before the pre-flight gate.
fn check(
    pack: &PackFns,
    live: bool,
    file: Vec<u8>,
    pairs: Vec<(String, Value)>,
    packets: bool,
) -> Result<Ended<Checked>, DriverError> {
    check_id(pack.id)?;
    let image = backup_image(pack, file)?;
    let Some(identity) = (pack.identity)(&image) else {
        return Ok(Err(RestoreError {
            step: Some(RestoreStep::Write),
            error: DriverError::ImageUnknown,
        }));
    };
    // Every declaration hook matches the protocol dictionary before any hook of the restore is read (R10.16).
    if let Err(error) = check_declarations(pack, &identity) {
        return Ok(Err(RestoreError {
            step: Some(RestoreStep::Write),
            error,
        }));
    }
    let (declaration, pairs) = declared(pack, &identity, pairs)?;
    let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
    check_keys(keys.iter().map(String::as_str))?;
    check_link_opt_in(&(pack.live_set_options)(&identity), &keys)?;
    let refs: Vec<(&str, Value)> = pairs.iter().map(|(k, v)| (k.as_str(), v.clone())).collect();
    let key_refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    (pack.live_set)(&identity, &refs)
        .and_then(|_| (pack.live_get)(&identity, &key_refs))
        .map_err(DriverError::Pack)?;
    let receive = match packets {
        true => Some(packet_size(pack.protocol)?),
        false => None,
    };
    if live {
        preflight(*pack, &identity, &pairs)?;
    }
    Ok(Ok(Checked {
        image,
        identity,
        declaration,
        pairs,
        receive,
    }))
}

/// The restore run: the checks, then the steps.
fn restore<'a>(
    pack: PackFns,
    options: DriverOptions,
    variant_confirmed: bool,
    file: Vec<u8>,
    pairs: Vec<(String, Value)>,
    packets: bool,
) -> BoxFlow<'a, Ended<RestoreReport>> {
    and(
        check(&pack, options.live, file, pairs, packets),
        move |checked| {
            let Checked {
                image,
                identity,
                declaration,
                pairs,
                receive,
            } = match checked {
                Ok(checked) => checked,
                Err(e) => return done(Ok(Err(e))),
            };
            // a restore uses no write kind and runs no secret guard (P48): neither option reaches its write step.
            // P52: the run's explicit operator values reach its write step unchanged, which checks them as a write does;
            // the restart probes and the live-set sessions never use them.
            let write_options = DriverOptions {
                clone: false,
                allow_secret_change: false,
                // ADR 0044 S2: a restore takes no expected plan
                expected_plan: None,
                ..options.clone()
            };
            // the write step asks no interrupt after its compare: in an interruptible run the restart step asks it first.
            // Over packets it is the packet write: its sessions and its reconnect receive at most the USB settings' size.
            let write = write_guarded(
                pack,
                write_options,
                variant_confirmed,
                image,
                receive,
                false,
                false,
            );
            at(RestoreStep::Write, write).then(move |written| match written {
                Err(e) => done(Ok(Err(e))),
                Ok(Report::DryRun(write)) => {
                    let plan = dry_run(&pack, write, identity, declaration, pairs);
                    done(Ok(Ok(RestoreReport::DryRun(Box::new(plan)))))
                }
                Ok(report) => {
                    live_steps(pack, options, identity, declaration, pairs, report, receive)
                }
            })
        },
    )
}

/// The plan of the three steps without the live flag: nothing is opened.
fn dry_run(
    pack: &PackFns,
    write: super::DryRunPlan,
    identity: Identity,
    declaration: Restore,
    pairs: Vec<(String, Value)>,
) -> RestorePlan {
    let options = (pack.live_set_options)(&identity);
    let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
    let temporary = keys
        .iter()
        .filter(|k| options.is_temporary(k))
        .cloned()
        .collect();
    let live_set = LivePlan {
        sessions: live_sessions(pack.protocol, &options, &keys),
        missing: write.missing.clone(),
        identity,
        pairs,
    };
    RestorePlan {
        write,
        limit_ms: declaration.limit_ms,
        poll_ms: declaration.poll_ms,
        live_set,
        temporary,
    }
}

/// The restart wait and the live set, after the write step `written`. `receive` is the packet receive size of a
/// run over packets, `None` over streams.
fn live_steps<'a>(
    pack: PackFns,
    options: DriverOptions,
    identity: Identity,
    declaration: Restore,
    pairs: Vec<(String, Value)>,
    written: Report,
    receive: Option<usize>,
) -> BoxFlow<'a, Ended<RestoreReport>> {
    let wait = Wait {
        pack,
        expected: identity.clone(),
        limit_ms: declaration.limit_ms,
        poll_ms: declaration.poll_ms,
        receive,
    };
    at(RestoreStep::Restart, wait.probe(1, 0)).then(move |restart| {
        let restart = match restart {
            Ok(restart) => restart,
            Err(e) => return done(Ok(Err(e))),
        };
        let total = pairs.len();
        let live = interrupted("live-set", 0, total).then(move |raised| match raised {
            true => done(Err(DriverError::LiveInterrupted {
                restored: Vec::new(),
            })),
            // the live set takes the interrupt only at its own points, between its sessions
            false => match receive {
                Some(_) => live_set_packets(uninterruptible(pack), options, identity, pairs),
                None => live_set(uninterruptible(pack), options, identity, pairs),
            },
        });
        at(RestoreStep::LiveSet, live).then(move |outcome| {
            done(Ok(outcome.map(|live_set| {
                RestoreReport::Done(Box::new(RestoreDone {
                    write: written,
                    restart,
                    live_set,
                }))
            })))
        })
    })
}

/// The restart wait of a written image.
#[derive(Clone)]
struct Wait {
    pack: PackFns,
    /// The written image's identity: the answering probe must name its model.
    expected: Identity,
    limit_ms: Millis,
    poll_ms: Millis,
    /// Over packets, the receive size of each probe's device; `None` over streams.
    receive: Option<usize>,
}

impl Wait {
    /// Probe `n` (from 1), `waited` milliseconds after the wait began. An interruptible run asks the caller's handle
    /// before it, and its session takes the interrupt at its progress points.
    fn probe<'a>(self, n: u32, waited: Millis) -> BoxFlow<'a, RestartWait> {
        interrupt_point(self.pack.interruptible, PROBE).then(move |()| self.probe_now(n, waited))
    }

    fn probe_now<'a>(self, n: u32, waited: Millis) -> BoxFlow<'a, RestartWait> {
        let built = (self.pack.identify)()
            .and_then(|m| (self.pack.probe_gate)().map(|g| (m, g)))
            .map_err(DriverError::Pack);
        let pack = self.pack;
        let receive = self.receive;
        and(built, move |(machine, gate)| {
            probe_open(receive).then(move |opened| {
                if !opened {
                    // over packets only: the radio is off the bus while it restarts, a probe with link time 0
                    return self.next(n, waited);
                }
                tick()
                    .then(move |start| {
                        exchange(
                            pack,
                            PROBE,
                            GatePath::Read,
                            String::new(),
                            nobody(),
                            Held::Owned(machine),
                            gate,
                            false,
                            None,
                        )
                        .then(move |end| {
                            tick().then(move |now| done(Ok((end, now.saturating_sub(start)))))
                        })
                    })
                    .then(move |(end, took)| {
                        let waited = waited + took;
                        match end.outcome {
                            Ok(outcome) => done(
                                identity_of(outcome, PROBE)
                                    .and_then(|radio| check_model(&self.expected, &radio))
                                    .map(|()| RestartWait {
                                        probes: n,
                                        waited_ms: waited,
                                    }),
                            ),
                            Err(_) => self.next(n, waited),
                        }
                    })
            })
        })
    }

    /// After the unanswered probe `n`: the pause, then the next probe, unless the limit has passed.
    fn next<'a>(self, n: u32, waited: Millis) -> BoxFlow<'a, RestartWait> {
        let waited = waited + self.poll_ms;
        if waited >= self.limit_ms {
            return done(Err(DriverError::RestoreRestartTimeout {
                limit_ms: self.limit_ms,
                probes: n,
            }));
        }
        sleep(self.poll_ms).then(move |()| self.probe(n + 1, waited))
    }
}

/// Open the line of a probe: `true` when it opened. Over packets (`receive` set) a failed device open is `false`, an
/// unanswered probe; over streams it is `io` and ends the step, as before.
pub(super) fn probe_open<'a>(receive: Option<usize>) -> BoxFlow<'a, bool> {
    ask(Step::Open { receive }, move |event| match event {
        Event::Opened => Ok(Ok(true)),
        Event::Failed(_) if receive.is_some() => Ok(Ok(false)),
        Event::Failed(error) => Ok(Err(DriverError::Io(error))),
        event => Err(event),
    })
}

/// The link's clock now.
pub(super) fn tick<'a>() -> BoxFlow<'a, Millis> {
    super::flow::ask(Step::Clock, |event| match event {
        Event::Tick { now } => Ok(Ok(now)),
        event => Err(event),
    })
}
