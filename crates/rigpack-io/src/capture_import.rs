//! Import of a foreign capture: an offline analysis (SPEC R10, ADR 0032 WP4, capability P37).
//!
//! A capture of the two generic kinds of [`parse_foreign`] (a USB monitor capture and a plain-text wire log) is
//! cut into frames, the requests are paired with their answers, and the pack's read machine is driven offline with the
//! captured answers. The machine's `Send` bytes are only compared with the captured request frames; nothing is
//! sent. This is an analysis, not a radio session: it has no link to a radio, no gate and no gated frame, and it
//! does not run the session loop.
//!
//! * The data chunks of one direction that follow each other are one byte run. A host run is cut by the planned
//!   frames: when the bytes at the cursor start with the next planned request, those bytes are the request, else the
//!   rest of the run is one request. The answer is cut from the radio run that follows, byte by byte, by the
//!   machine's own framer of the step in force: the answer is complete at the byte after which the machine goes on.
//! * A request that is not the next planned frame, the radio bytes paired with it and radio bytes left over after a
//!   complete answer are listed as unexplained.
//! * The rebuilt image is the machine's `Done(Outcome::Image)`.

use std::collections::VecDeque;

use rigpack_proto::{Action, DriverPack, Identity, Machine, Outcome};
use serde_json::{json, Value};

use crate::error::{IoError, Result};
use crate::hex;

mod parse;
pub use parse::{
    parse_foreign, parse_foreign_with, parse_wire_log, wire_tokens, CaptureFormat, Chunk,
    ControlRequest, ForeignCapture, Side, WireTokens,
};

/// A frame cut from the chunks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    /// The bytes.
    pub bytes: Vec<u8>,
    /// The time of its first chunk (a request) or of the chunk that completes it (an answer).
    pub time: u64,
    /// The indexes (in the chunk list) of the chunks it was built from.
    pub chunks: Vec<usize>,
}

/// A request and the answer that follows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pair {
    /// The index of the request among all request frames of the capture.
    pub index: usize,
    /// The request.
    pub request: Frame,
    /// The answer, when there is one.
    pub answer: Option<Frame>,
    /// The step key of the planned request that matched, when one did.
    pub step: Option<String>,
}

/// A request without a complete answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissingAnswer {
    /// The index of the request.
    pub index: usize,
    /// Its time.
    pub time: u64,
}

/// Bytes that no step of the read plan explains.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unexplained {
    /// Who sent them.
    pub side: Side,
    /// The bytes, the time and the chunks.
    pub frame: Frame,
    /// `not_planned` or `extra_answer_bytes`.
    pub reason: &'static str,
}

/// The image the read machine rebuilt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebuiltImage {
    /// The image.
    pub bytes: Vec<u8>,
    /// Its SHA-256 in lowercase hex.
    pub sha256: String,
}

/// How a captured request compares with the planned frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The captured request is the planned frame.
    Equal,
    /// Another frame was sent where this one was planned.
    Differs,
    /// The planned frame was never sent.
    Missing,
    /// A captured request after the plan ended.
    Extra,
}

impl Verdict {
    /// The stable name.
    pub fn name(self) -> &'static str {
        match self {
            Verdict::Equal => "equal",
            Verdict::Differs => "differs",
            Verdict::Missing => "missing",
            Verdict::Extra => "extra",
        }
    }
}

/// One row of the compare with the planned frames.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The index of the row.
    pub index: usize,
    /// The planned frame (none for an extra request).
    pub planned: Option<Vec<u8>>,
    /// The captured request.
    pub captured: Option<Vec<u8>>,
    /// The verdict.
    pub verdict: Verdict,
}

/// The totals of the compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Summary {
    /// How many frames the machine planned.
    pub planned: usize,
    /// How many request frames the capture holds.
    pub captured: usize,
    /// How many rows are equal.
    pub equal: usize,
    /// The index of the first row that is not equal.
    pub first_non_equal: Option<usize>,
    /// Did the read machine finish with an image?
    pub plan_complete: bool,
}

/// What the import found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    /// The kind of the capture.
    pub format: CaptureFormat,
    /// Host chunks.
    pub host_chunks: usize,
    /// Radio chunks.
    pub radio_chunks: usize,
    /// Zero-length bulk records that were dropped.
    pub dropped_zero_length: usize,
    /// The bridge control requests.
    pub controls: Vec<ControlRequest>,
    /// The requests with their answers.
    pub pairs: Vec<Pair>,
    /// The requests without an answer.
    pub missing_answers: Vec<MissingAnswer>,
    /// The frames that no step explains.
    pub unexplained: Vec<Unexplained>,
    /// The rebuilt image, when the machine finished.
    pub image: Option<RebuiltImage>,
    /// Why there is no image: the machine's failure code or `capture_ended`.
    pub image_failure: Option<String>,
    /// The compare rows.
    pub rows: Vec<Row>,
    /// The totals of the compare.
    pub summary: Summary,
}

/// Parse `text` as a foreign capture and analyse it for the radio of pack `P` with `identity`. A text that is not a
/// foreign capture is an error.
pub fn import_text<P: DriverPack>(text: &str, identity: &Identity) -> Result<ImportReport> {
    let capture = parse_foreign(text)?.ok_or_else(|| {
        IoError::capture(
            "document",
            "not a foreign capture (a USB monitor capture or a wire log)",
        )
    })?;
    import_capture::<P>(&capture, identity)
}

struct Planned {
    bytes: Vec<u8>,
    step: Option<String>,
    matched: Option<usize>,
    stray: Option<Vec<u8>>,
}

struct Req {
    frame: Frame,
    plan: Option<usize>,
    answer: Option<Frame>,
}

struct Run {
    side: Side,
    bytes: Vec<u8>,
    ids: Vec<usize>,
}

/// The offline replay of the read machine.
struct Replay {
    machine: Box<dyn Machine>,
    plan: Vec<Planned>,
    queue: VecDeque<usize>,
    answered: usize,
    step: Option<String>,
    deadline: Option<u64>,
    image: Option<Vec<u8>>,
    failure: Option<String>,
    finished: bool,
}

impl Replay {
    /// Take the machine's actions; `true` when there is more than a wait (the answer in force was complete).
    fn apply(&mut self, actions: Vec<Action>) -> bool {
        let mut moved = false;
        for a in actions {
            match a {
                Action::Wait(d) => {
                    self.deadline = Some(d);
                    continue;
                }
                Action::Send(bytes) => {
                    self.queue.push_back(self.plan.len());
                    self.plan.push(Planned {
                        bytes,
                        step: self.step.clone(),
                        matched: None,
                        stray: None,
                    });
                }
                Action::Progress { step, .. } => self.step = Some(step),
                Action::Done(Outcome::Image(image)) => {
                    self.finished = true;
                    self.image = Some(image);
                }
                Action::Done(_) => {
                    self.finished = true;
                    self.failure = Some("no_image".to_string());
                }
                Action::Failed(f) => {
                    self.finished = true;
                    self.failure = Some(f.reason.code().to_string());
                }
                Action::Serve(_) => {
                    // a capture import replays read machines only: a served frame is no read frame
                    self.finished = true;
                    self.failure = Some("serve_in_import".to_string());
                }
                Action::Configure(_) | Action::SaveBackup(_) => {}
            }
            moved = true;
        }
        moved
    }
}

fn runs(chunks: &[Chunk]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for (i, c) in chunks.iter().enumerate() {
        match out.last_mut() {
            Some(r) if r.side == c.side => {
                r.bytes.extend_from_slice(&c.bytes);
                r.ids.extend(std::iter::repeat_n(i, c.bytes.len()));
            }
            _ => out.push(Run {
                side: c.side,
                bytes: c.bytes.clone(),
                ids: vec![i; c.bytes.len()],
            }),
        }
    }
    out
}

fn distinct(ids: &[usize]) -> Vec<usize> {
    let mut out: Vec<usize> = Vec::new();
    for &i in ids {
        if out.last() != Some(&i) {
            out.push(i);
        }
    }
    out
}

fn frame(chunks: &[Chunk], run: &Run, from: usize, to: usize, time_at: usize) -> Frame {
    Frame {
        bytes: run.bytes[from..to].to_vec(),
        time: chunks[run.ids[time_at]].time,
        chunks: distinct(&run.ids[from..to]),
    }
}

/// Analyse a parsed capture for the radio of pack `P` with `identity`.
pub fn import_capture<P: DriverPack>(
    capture: &ForeignCapture,
    identity: &Identity,
) -> Result<ImportReport> {
    let chunks = &capture.chunks;
    let machine = P::read_machine(identity)
        .map_err(|e| IoError::capture("identity", format!("no read machine: {e}")))?;
    let mut replay = Replay {
        machine,
        plan: Vec::new(),
        queue: VecDeque::new(),
        answered: 0,
        step: None,
        deadline: None,
        image: None,
        failure: None,
        finished: false,
    };
    let first = chunks.first().map_or(0, |c| c.time);
    let started = replay.machine.start(first);
    replay.apply(started);

    let mut requests: Vec<Req> = Vec::new();
    let mut unexplained: Vec<Unexplained> = Vec::new();
    let mut extras: Vec<Vec<u8>> = Vec::new();

    for run in runs(chunks) {
        match run.side {
            Side::Host => {
                let mut cursor = 0;
                while cursor < run.bytes.len() {
                    let rest = &run.bytes[cursor..];
                    let front = replay.queue.front().copied();
                    let hit = front.filter(|&p| rest.starts_with(&replay.plan[p].bytes));
                    if let Some(p) = hit {
                        replay.queue.pop_front();
                        let end = cursor + replay.plan[p].bytes.len();
                        replay.plan[p].matched = Some(requests.len());
                        requests.push(Req {
                            frame: frame(chunks, &run, cursor, end, cursor),
                            plan: Some(p),
                            answer: None,
                        });
                        cursor = end;
                    } else {
                        let f = frame(chunks, &run, cursor, run.bytes.len(), cursor);
                        if replay.finished {
                            extras.push(f.bytes.clone());
                        } else if let Some(p) = front {
                            replay.plan[p].stray.get_or_insert(f.bytes.clone());
                        }
                        unexplained.push(Unexplained {
                            side: Side::Host,
                            frame: f.clone(),
                            reason: "not_planned",
                        });
                        requests.push(Req {
                            frame: f,
                            plan: None,
                            answer: None,
                        });
                        cursor = run.bytes.len();
                    }
                }
            }
            Side::Radio => {
                let whole = |reason| Unexplained {
                    side: Side::Radio,
                    frame: frame(chunks, &run, 0, run.bytes.len(), run.bytes.len() - 1),
                    reason,
                };
                let Some(req) = requests.last_mut() else {
                    unexplained.push(whole("extra_answer_bytes"));
                    continue;
                };
                let answerable = req.plan.is_some_and(|k| k == replay.answered) && !replay.finished;
                if !answerable {
                    req.answer = Some(whole("not_planned").frame);
                    unexplained.push(whole("not_planned"));
                    continue;
                }
                let mut complete = None;
                for (i, &b) in run.bytes.iter().enumerate() {
                    let now = chunks[run.ids[i]].time;
                    let actions = replay.machine.feed(&[b], now);
                    if replay.apply(actions) {
                        complete = Some(i);
                        break;
                    }
                }
                if let Some(i) = complete {
                    replay.answered += 1;
                    req.answer = Some(frame(chunks, &run, 0, i + 1, i));
                    if i + 1 < run.bytes.len() {
                        unexplained.push(Unexplained {
                            side: Side::Radio,
                            frame: frame(chunks, &run, i + 1, run.bytes.len(), i + 1),
                            reason: "extra_answer_bytes",
                        });
                    }
                }
            }
        }
    }

    let missing_answers: Vec<MissingAnswer> = requests
        .iter()
        .enumerate()
        .filter(|(_, r)| r.answer.is_none())
        .map(|(index, r)| MissingAnswer {
            index,
            time: r.frame.time,
        })
        .collect();

    if !replay.finished {
        let outstanding = replay
            .plan
            .get(replay.answered)
            .is_some_and(|p| p.matched.is_some());
        if outstanding {
            let at = replay
                .deadline
                .unwrap_or_else(|| chunks.last().map_or(0, |c| c.time));
            let actions = replay.machine.tick(at);
            replay.apply(actions);
        }
        if !replay.finished {
            replay.failure = Some("capture_ended".to_string());
        }
    }

    let mut rows: Vec<Row> = replay
        .plan
        .iter()
        .enumerate()
        .map(|(index, p)| {
            let (captured, verdict) = match (&p.matched, &p.stray) {
                (Some(_), _) => (Some(p.bytes.clone()), Verdict::Equal),
                (None, Some(s)) => (Some(s.clone()), Verdict::Differs),
                (None, None) => (None, Verdict::Missing),
            };
            Row {
                index,
                planned: Some(p.bytes.clone()),
                captured,
                verdict,
            }
        })
        .collect();
    for bytes in extras {
        rows.push(Row {
            index: rows.len(),
            planned: None,
            captured: Some(bytes),
            verdict: Verdict::Extra,
        });
    }
    let summary = Summary {
        planned: replay.plan.len(),
        captured: requests.len(),
        equal: rows.iter().filter(|r| r.verdict == Verdict::Equal).count(),
        first_non_equal: rows.iter().position(|r| r.verdict != Verdict::Equal),
        plan_complete: replay.image.is_some(),
    };
    let pairs = requests
        .into_iter()
        .enumerate()
        .map(|(index, r)| Pair {
            index,
            step: r.plan.and_then(|p| replay.plan[p].step.clone()),
            request: r.frame,
            answer: r.answer,
        })
        .collect();
    let image = replay.image.take().map(|bytes| RebuiltImage {
        sha256: rigpack_codec::format::walker::sha256_hex(&bytes),
        bytes,
    });
    let image_failure = match (&image, replay.failure) {
        (Some(_), _) => None,
        (None, f) => Some(f.unwrap_or_else(|| "no_image".to_string())),
    };
    let count = |side| chunks.iter().filter(|c| c.side == side).count();
    Ok(ImportReport {
        format: capture.format,
        host_chunks: count(Side::Host),
        radio_chunks: count(Side::Radio),
        dropped_zero_length: capture.dropped_zero_length,
        controls: capture.controls.clone(),
        pairs,
        missing_answers,
        unexplained,
        image,
        image_failure,
        rows,
        summary,
    })
}

fn frame_hex(f: &Frame) -> String {
    hex::encode(&f.bytes)
}

impl ImportReport {
    /// The JSON form: the `capture_import` definition of `spec/schema/cli_results.schema.json`. `expected` is the
    /// image the rebuilt one is compared with, when there is one.
    pub fn to_json(&self, radio: &str, identity: &Identity, expected: Option<&[u8]>) -> Value {
        let side = |s: Side| if s == Side::Host { "host" } else { "radio" };
        let controls: Vec<Value> = self
            .controls
            .iter()
            .map(|c| {
                json!({
                    "time": c.time,
                    "direction": if c.out { "out" } else { "in" },
                    "request_type": c.request_type,
                    "request": c.request,
                    "value": c.value,
                    "index": c.index,
                    "length": c.length,
                    "data": hex::encode(&c.data),
                })
            })
            .collect();
        let pairs: Vec<Value> = self
            .pairs
            .iter()
            .map(|p| {
                json!({
                    "index": p.index,
                    "request_hex": frame_hex(&p.request),
                    "request_time": p.request.time,
                    "answer_hex": p.answer.as_ref().map(frame_hex),
                    "answer_time": p.answer.as_ref().map(|a| a.time),
                    "step": p.step,
                })
            })
            .collect();
        let missing: Vec<Value> = self
            .missing_answers
            .iter()
            .map(|m| json!({"index": m.index, "time": m.time}))
            .collect();
        let unexplained: Vec<Value> = self
            .unexplained
            .iter()
            .map(|u| {
                json!({
                    "direction": side(u.side),
                    "time": u.frame.time,
                    "hex": frame_hex(&u.frame),
                    "chunks": u.frame.chunks,
                    "reason": u.reason,
                })
            })
            .collect();
        let image = self.image.as_ref().map(|i| {
            json!({
                "size": i.bytes.len(),
                "sha256": i.sha256,
                "matches_expected": expected.map(|e| e == i.bytes.as_slice()),
            })
        });
        let rows: Vec<Value> = self
            .rows
            .iter()
            .map(|r| {
                json!({
                    "index": r.index,
                    "planned_hex": r.planned.as_deref().map(hex::encode),
                    "captured_hex": r.captured.as_deref().map(hex::encode),
                    "verdict": r.verdict.name(),
                })
            })
            .collect();
        json!({
            "radio": radio,
            "format": self.format.name(),
            "identity": {
                "model": identity.model,
                "firmware": identity.firmware,
                "size": identity.size,
            },
            "chunks": {
                "host": self.host_chunks,
                "radio": self.radio_chunks,
                "dropped_zero_length": self.dropped_zero_length,
            },
            "controls": controls,
            "pairs": pairs,
            "missing_answers": missing,
            "unexplained": unexplained,
            "image": image,
            "image_failure": self.image_failure,
            "compare": {
                "rows": rows,
                "summary": {
                    "planned": self.summary.planned,
                    "captured": self.summary.captured,
                    "equal": self.summary.equal,
                    "first_non_equal": self.summary.first_non_equal,
                    "plan_complete": self.summary.plan_complete,
                },
            },
        })
    }
}
