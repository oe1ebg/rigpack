//! The steps of a live set after the backup for a model with live-set options (schema 0.3.16, capability P30, SPEC
//! G3, R10), in the rule order of [`super::live`]: the old values, the live record, the set item by item, the restore of
//! the temporary items this session changed, the read-back, and the link items last.
//!
//! Which items are temporary and which change the link comes only from the pack's compiled-in
//! [`rigpack_proto::DriverPack::live_set_options`]. A restore frame is built only by the pack's live-set machine for
//! the pairs of a temporary item and its old value read before the set, and is gated on the write path like every
//! other live-set frame. The caller's interrupt reaches the core only as [`Event::Interrupted`], at the points
//! [`interrupted`] asks for it: before each set item and before the link session. Each session opens its own line
//! once; nothing is retried, reconnected or sent again.

use std::collections::VecDeque;
use std::path::PathBuf;

use rigpack_proto::{Failure, Identity, ItemResult, LiveSetOptions, Machine, Reason};
use serde_json::Value;

use super::exchange::Held;
use super::flow::{
    and, ask, done, failed, key_refs, open, pair_refs, preflight, session_on, store, FlowExt,
};
use super::live::{LiveOutcome, LiveReport, LiveSet};
use super::rules::{items_of, live_record, SavedBackup};
use super::served::Serving;
use super::step::{BoxFlow, Event, Flow, Poll, Progress, Step};
use super::PackFns;
use crate::error::DriverError;
use crate::report::{LiveDetail, LiveItemStatus};

/// Why a live set stopped before its end.
enum Stop {
    /// A rule or the radio ended the set.
    Error(DriverError),
    /// The caller interrupted.
    Interrupt,
}

impl Stop {
    fn code(&self) -> String {
        match self {
            Stop::Error(e) => e.code().to_string(),
            Stop::Interrupt => "live-interrupted".to_string(),
        }
    }
}

/// A live set of a declared model as it goes.
struct Run {
    pack: PackFns,
    identity: Identity,
    options: LiveSetOptions,
    saved: SavedBackup,
    record: PathBuf,
    /// The request, in order.
    pairs: Vec<(String, Value)>,
    /// The old values the radio answered, in request order.
    old: Vec<(String, Value)>,
    /// What became of each requested item; `None` while it is not decided.
    status: Vec<Option<LiveItemStatus>>,
    /// The item whose set an error ended: its frame may have reached the radio.
    hit: Option<usize>,
    /// The temporary items put back, with their old values.
    restored: Vec<(String, Value)>,
    /// The values read back.
    read_back: Vec<(String, Value)>,
    /// The link items set, which are never read back.
    not_read_back: Vec<String>,
    stop: Option<Stop>,
}

impl Run {
    fn digest(&self) -> String {
        self.saved.sha256().to_string()
    }

    fn old_of(&self, key: &str) -> Option<&Value> {
        self.old.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    /// The code the run had ended with before a restore failed for `cause`.
    fn original(&self, cause: &str) -> String {
        self.stop
            .as_ref()
            .map_or_else(|| cause.to_string(), Stop::code)
    }

    /// `error`, with the items put back when there are any.
    fn with_restored(&self, error: DriverError) -> DriverError {
        match self.restored.is_empty() {
            true => error,
            false => DriverError::LiveRestored {
                error: Box::new(error),
                restored: self.restored.clone(),
            },
        }
    }
}

/// A flow whose error is its result: what follows runs after an error too.
struct Settle<'a, T>(BoxFlow<'a, T>);

impl<T> Flow<Result<T, DriverError>> for Settle<'_, T> {
    fn resume(&mut self, event: Option<Event>) -> Poll<Result<T, DriverError>> {
        match self.0.resume(event) {
            Poll::Emit(step) => Poll::Emit(step),
            Poll::Ready(result) => Poll::Ready(Ok(result)),
        }
    }
}

pub(super) fn settle<'a, T: 'a>(flow: BoxFlow<'a, T>) -> BoxFlow<'a, Result<T, DriverError>> {
    Box::new(Settle(flow))
}

/// An interrupt point: a progress step of `session`, which the native pump answers with [`Event::Interrupted`] while
/// the caller's handle is raised.
pub(super) fn interrupted<'a>(
    session: &'static str,
    done_items: usize,
    total: usize,
) -> BoxFlow<'a, bool> {
    let step = Step::Progress(Progress {
        session,
        step: "items".to_string(),
        done: done_items,
        total,
    });
    ask(step, |event| match event {
        Event::Noted => Ok(Ok(false)),
        Event::Interrupted => Ok(Ok(true)),
        event => Err(event),
    })
}

/// `machine-failed` for an item the radio left without an answer in `session`.
fn unanswered(session: &'static str, key: &str) -> DriverError {
    DriverError::MachineFailed {
        session,
        failure: Failure {
            reason: Reason::Timeout,
            step: session.to_string(),
            address: None,
            key: Some(key.to_string()),
        },
    }
}

/// A tolerant live session `name` of `machine` on a freshly opened line, on the write path when `digest` is given:
/// the per-item results of `keys`. A machine that could not be built is the flow's error.
fn items_session<'a>(
    pack: PackFns,
    identity: Identity,
    keys: Vec<String>,
    name: &'static str,
    digest: Option<String>,
    machine: Result<Box<dyn Machine>, DriverError>,
) -> BoxFlow<'a, Vec<(String, ItemResult)>> {
    and(machine, move |m| {
        open(None)
            .then(move |()| session_on(pack, name, digest, identity, Held::Owned(m), Serving::Off))
            .then(move |end| done(failed(name, end).and_then(|o| items_of(o, &keys))))
    })
}

/// A read-path live get `name` of `keys` with the pack's tolerant machine.
fn get_items<'a>(
    pack: PackFns,
    identity: Identity,
    keys: Vec<String>,
    name: &'static str,
) -> BoxFlow<'a, Vec<(String, ItemResult)>> {
    let machine = (pack.live_get)(&identity, &key_refs(&keys)).map_err(DriverError::Pack);
    items_session(pack, identity, keys, name, None, machine)
}

/// A write-path live set `name` of `pairs` with the pack's tolerant machine and the saved backup's digest.
fn set_items<'a>(
    pack: PackFns,
    identity: Identity,
    pairs: &[(String, Value)],
    name: &'static str,
    digest: String,
) -> BoxFlow<'a, Vec<(String, ItemResult)>> {
    let keys = pairs.iter().map(|(k, _)| k.clone()).collect();
    let machine = (pack.live_set)(&identity, &pair_refs(pairs)).map_err(DriverError::Pack);
    items_session(pack, identity, keys, name, Some(digest), machine)
}

/// Rules 8 to 11 of a live set of a model with live-set options, after the backup was saved.
pub(super) fn run<'a>(
    pack: PackFns,
    dir: PathBuf,
    identity: Identity,
    pairs: Vec<(String, Value)>,
    options: LiveSetOptions,
    saved: SavedBackup,
) -> BoxFlow<'a, LiveOutcome> {
    let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
    get_items(pack, identity.clone(), keys, "live-get").then(move |items| {
        let old: Vec<(String, Value)> = items
            .into_iter()
            .filter_map(|(k, r)| match r {
                ItemResult::Value(v) => Some((k, v)),
                _ => None,
            })
            .collect();
        let (record, text) = live_record(&dir, pack.id, &identity, saved.sha256(), &old, &pairs);
        let status = pairs
            .iter()
            .map(|(k, v)| match old.iter().find(|(o, _)| o == k) {
                None => Some(LiveItemStatus::UnansweredInBackup),
                Some((_, o)) if o == v => Some(LiveItemStatus::Unchanged),
                Some(_) => None,
            })
            .collect();
        let run = Run {
            pack,
            identity,
            options,
            saved,
            record: record.clone(),
            pairs,
            old,
            status,
            hit: None,
            restored: Vec::new(),
            read_back: Vec::new(),
            not_read_back: Vec::new(),
            stop: None,
        };
        store(record, text).then(move |()| {
            let queue: VecDeque<usize> = (0..run.pairs.len())
                .filter(|&i| {
                    run.status[i].is_none() && run.options.link_item(&run.pairs[i].0).is_none()
                })
                .collect();
            let total = queue.len();
            set_each(run, queue, total, false).then(restore)
        })
    })
}

/// Rule 10: the next queued item on the set session's line (opened before the first one), after an interrupt point.
/// A refused item goes on to the next; an error or an interrupt stops the set and is kept for the end of the run.
fn set_each<'a>(
    mut run: Run,
    mut queue: VecDeque<usize>,
    total: usize,
    opened: bool,
) -> BoxFlow<'a, Run> {
    let Some(i) = queue.pop_front() else {
        return done(Ok(run));
    };
    interrupted("live-set", total - queue.len() - 1, total).then(move |hit| {
        if hit {
            run.stop = Some(Stop::Interrupt);
            return done(Ok(run));
        }
        let (pack, identity) = (run.pack, run.identity.clone());
        let pair = [run.pairs[i].clone()];
        let machine = (pack.live_set)(&identity, &pair_refs(&pair)).map_err(DriverError::Pack);
        let line = match opened {
            true => done(Ok(())),
            false => open(None),
        };
        // nothing of this item was sent when its machine cannot be built or its line does not open
        settle(and(machine, move |m| line.then(move |()| done(Ok(m))))).then(move |ready| {
            let m = match ready {
                Ok(m) => m,
                Err(e) => {
                    run.stop = Some(Stop::Error(e));
                    return done(Ok(run));
                }
            };
            let [(key, _)] = pair;
            let digest = run.digest();
            let session = session_on(
                pack,
                "live-set",
                Some(digest),
                identity,
                Held::Owned(m),
                Serving::Off,
            );
            let keys = vec![key.clone()];
            settle(
                session.then(move |end| {
                    done(failed("live-set", end).and_then(|o| items_of(o, &keys)))
                }),
            )
            .then(move |result| {
                let status = match result.map(|mut items| items.remove(0).1) {
                    Ok(ItemResult::Set) => LiveItemStatus::Set,
                    Ok(ItemResult::Refused) => LiveItemStatus::Refused,
                    Ok(_) => {
                        run.hit = Some(i);
                        run.stop = Some(Stop::Error(unanswered("live-set", &key)));
                        return done(Ok(run));
                    }
                    Err(e) => {
                        run.hit = Some(i);
                        run.stop = Some(Stop::Error(e));
                        return done(Ok(run));
                    }
                };
                run.status[i] = Some(status);
                set_each(run, queue, total, true)
            })
        })
    })
}

/// The restore, on success, error or interrupt: every temporary item this session set (and the one an error hit) back
/// to its old value, on a write-path session of its own line. Every restore frame is gated before the line opens.
fn restore<'a>(mut run: Run) -> BoxFlow<'a, LiveOutcome> {
    let pairs: Vec<(String, Value)> = (0..run.pairs.len())
        .filter(|&i| run.status[i] == Some(LiveItemStatus::Set) || run.hit == Some(i))
        .map(|i| run.pairs[i].0.clone())
        .filter(|k| run.options.is_temporary(k))
        .filter_map(|k| run.old_of(&k).cloned().map(|v| (k, v)))
        .collect();
    if pairs.is_empty() {
        return read_back(run);
    }
    let keys: Vec<String> = pairs.iter().map(|(k, _)| k.clone()).collect();
    if let Err(e) = preflight(run.pack, &run.identity, &pairs) {
        return done(Err(DriverError::LiveRestoreFailed {
            not_restored: keys,
            original: run.original(e.code()),
        }));
    }
    let session = set_items(
        run.pack,
        run.identity.clone(),
        &pairs,
        "live-restore",
        run.digest(),
    );
    settle(session).then(move |result| {
        let items = match result {
            Ok(items) => items,
            Err(e) => {
                return done(Err(DriverError::LiveRestoreFailed {
                    not_restored: keys,
                    original: run.original(e.code()),
                }))
            }
        };
        let not_restored: Vec<String> = items
            .iter()
            .filter(|(_, r)| *r != ItemResult::Set)
            .map(|(k, _)| k.clone())
            .collect();
        if !not_restored.is_empty() {
            return done(Err(DriverError::LiveRestoreFailed {
                not_restored,
                original: run.original("machine-failed"),
            }));
        }
        run.restored = pairs;
        read_back(run)
    })
}

/// Rule 11: a fresh read-path get of every item put back (against its old value) and every other item set (against
/// its requested value), in request order. Link items are not set yet and are never read back.
fn read_back<'a>(mut run: Run) -> BoxFlow<'a, LiveOutcome> {
    let expected: Vec<(String, Value)> = run
        .pairs
        .iter()
        .zip(&run.status)
        .filter_map(
            |((k, v), status)| match run.restored.iter().find(|(r, _)| r == k) {
                Some(put_back) => Some(put_back.clone()),
                None => (*status == Some(LiveItemStatus::Set)).then(|| (k.clone(), v.clone())),
            },
        )
        .collect();
    if expected.is_empty() {
        return after_read_back(run);
    }
    let keys: Vec<String> = expected.iter().map(|(k, _)| k.clone()).collect();
    let session = get_items(run.pack, run.identity.clone(), keys, "live-read-back");
    settle(session).then(move |result| {
        let items = match (result, run.stop.is_some()) {
            (Ok(items), _) => items,
            (Err(e), false) => return done(Err(run.with_restored(e))),
            (Err(_), true) => return after_read_back(run),
        };
        let read: Vec<(String, Value)> = items
            .into_iter()
            .map(|(k, r)| match r {
                ItemResult::Value(v) => (k, v),
                _ => (k, Value::Null),
            })
            .collect();
        let differ: Vec<(String, Value, Value)> = expected
            .into_iter()
            .zip(&read)
            .filter(|((_, want), (_, got))| want != got)
            .map(|((k, want), (_, got))| (k, want, got.clone()))
            .collect();
        run.read_back = read;
        if run.stop.is_none() {
            if let Some((key, expected, read)) = differ.into_iter().next() {
                let e = DriverError::LiveReadbackMismatch {
                    key,
                    expected,
                    read,
                };
                return done(Err(run.with_restored(e)));
            }
            return after_read_back(run);
        }
        // after an error or an interrupt only the restore counts: a put-back item that differs was not put back
        let not_restored: Vec<String> = differ
            .into_iter()
            .map(|(k, _, _)| k)
            .filter(|k| run.restored.iter().any(|(r, _)| r == k))
            .collect();
        match not_restored.is_empty() {
            true => after_read_back(run),
            false => done(Err(DriverError::LiveRestoreFailed {
                not_restored,
                original: run.original("live-readback-mismatch"),
            })),
        }
    })
}

/// The end of a run that stopped, or the link items of one that did not.
fn after_read_back<'a>(mut run: Run) -> BoxFlow<'a, LiveOutcome> {
    match run.stop.take() {
        Some(Stop::Interrupt) => done(Err(DriverError::LiveInterrupted {
            restored: run.restored,
        })),
        Some(Stop::Error(e)) => done(Err(run.with_restored(e))),
        None => link(run),
    }
}

/// The opted-in link items, last: after an interrupt point, on a write-path session of their own line, with no
/// read-back. They are listed under `not_read_back`.
fn link<'a>(run: Run) -> BoxFlow<'a, LiveOutcome> {
    let pairs: Vec<(String, Value)> = run
        .pairs
        .iter()
        .zip(&run.status)
        .filter(|((k, _), s)| s.is_none() && run.options.link_item(k).is_some())
        .map(|(p, _)| p.clone())
        .collect();
    if pairs.is_empty() {
        return finish(run);
    }
    let total = pairs.len();
    interrupted("live-link", 0, total).then(move |hit| {
        if hit {
            return done(Err(DriverError::LiveInterrupted {
                restored: run.restored,
            }));
        }
        let session = set_items(
            run.pack,
            run.identity.clone(),
            &pairs,
            "live-link",
            run.digest(),
        );
        settle(session).then(move |result| {
            let mut run = run;
            let items = match result {
                Ok(items) => items,
                Err(e) => return done(Err(run.with_restored(e))),
            };
            for (key, r) in items {
                let i = run
                    .pairs
                    .iter()
                    .position(|(k, _)| *k == key)
                    .expect("a link item is a requested key");
                run.status[i] = Some(match r {
                    ItemResult::Set => {
                        run.not_read_back.push(key);
                        LiveItemStatus::Set
                    }
                    ItemResult::Refused => LiveItemStatus::Refused,
                    _ => return done(Err(run.with_restored(unanswered("live-link", &key)))),
                });
            }
            finish(run)
        })
    })
}

/// The result of a run that did not stop.
fn finish<'a>(run: Run) -> BoxFlow<'a, LiveOutcome> {
    let items = run
        .pairs
        .iter()
        .zip(run.status)
        .map(|((k, _), s)| {
            (
                k.clone(),
                s.expect("every item of a finished run is decided"),
            )
        })
        .collect();
    let (backup, sidecar, sha256) = run.saved.into_parts();
    done(Ok(LiveOutcome {
        report: LiveReport::Set(LiveSet {
            identity: run.identity,
            backup,
            sidecar,
            sha256,
            record: run.record,
            old: run.old,
            read_back: run.read_back,
        }),
        detail: LiveDetail {
            items,
            restored: run.restored,
            not_read_back: run.not_read_back,
        },
    }))
}
