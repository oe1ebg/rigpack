//! The live-memory machine: one command per item, each sent only after the answer to the previous one.
//!
//! The command texts, the answer prefix and the form of a set answer come from the `items` of the pack's
//! `protocol.json`; the value codec is the pack's [`ItemHooks`]. The framing's terminator (when the step's framing
//! is a terminator framing) is appended to every command. The steps are `live_get` and `live_set` (the sequences of
//! the same name by convention: the caller names the sequence).
//!
//! A machine made [`LiveMemory::tolerant`] is for a model with live-set options (schema 0.3.16, P30). The radio's
//! refusal of an item does not end the run: the item is `Refused` and the next one is sent. An answer that is neither
//! the current item's answer form nor the refusal is a stray (a late answer of an earlier item, say): it is skipped
//! while the machine waits for the current item's answer, and a value is never assigned to another item. An item that
//! gets no right answer within its timeout is `Unanswered` and the next one is sent. The run ends with
//! [`Outcome::Items`], the result of every item in request order. Without `tolerant` nothing changes.

use serde_json::Value;

use crate::action::{Action, ItemResult, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{FramingKind, ItemDef, Protocol, SequenceKind};
use crate::purge::PurgeDecl;

/// What the pack supplies in code: the value codec of an item.
pub trait ItemHooks {
    /// The text of `value` for the `{value}` of the item's set command.
    fn encode(&self, item: &ItemDef, value: &Value) -> std::result::Result<String, String>;
    /// The value in the payload of a get answer (the text after the answer prefix).
    fn decode(&self, item: &ItemDef, payload: &[u8]) -> std::result::Result<Value, AnswerError>;
}

struct Command {
    item: ItemDef,
    frame: Vec<u8>,
    /// The body of the answer a set command expects (`None` for a get).
    expect: Option<Vec<u8>>,
}

/// The live-memory machine.
pub struct LiveMemory<H: ItemHooks> {
    core: Core,
    hooks: H,
    step: Resolved,
    terminator: Vec<u8>,
    nak: Option<Vec<u8>>,
    commands: Vec<Command>,
    index: usize,
    values: Vec<(String, Value)>,
    setting: bool,
    purge: Option<PurgeDecl>,
    /// The pause between two sets (schema 0.3.9).
    between_sets: Millis,
    /// Whether the machine is tolerant (schema 0.3.16).
    tolerant: bool,
    results: Vec<(String, ItemResult)>,
}

impl<H: ItemHooks> LiveMemory<H> {
    /// A get run for `keys`: the values come back in this order. A key that the spec does not list is refused.
    pub fn get(
        protocol: &Protocol,
        sequence: &str,
        hooks: H,
        keys: &[&str],
    ) -> Result<LiveMemory<H>> {
        let reqs: Vec<(&str, Option<&Value>)> = keys.iter().map(|k| (*k, None)).collect();
        LiveMemory::build(protocol, sequence, hooks, &reqs)
    }

    /// A set run for key and value pairs. A key that the spec does not list, or a value the hook cannot encode, is
    /// refused.
    pub fn set(
        protocol: &Protocol,
        sequence: &str,
        hooks: H,
        pairs: &[(&str, Value)],
    ) -> Result<LiveMemory<H>> {
        let reqs: Vec<(&str, Option<&Value>)> = pairs.iter().map(|(k, v)| (*k, Some(v))).collect();
        LiveMemory::build(protocol, sequence, hooks, &reqs)
    }

    fn build(
        protocol: &Protocol,
        sequence: &str,
        hooks: H,
        reqs: &[(&str, Option<&Value>)],
    ) -> Result<LiveMemory<H>> {
        let seq = protocol.sequence(sequence, SequenceKind::LiveMemory)?;
        let step_key = seq.steps.first().ok_or_else(|| ProtoError::Spec {
            step: sequence.to_string(),
            message: "the sequence has no step".to_string(),
        })?;
        let step = protocol.resolve(step_key)?;
        let terminator = match &step.framing.kind {
            FramingKind::Terminator { terminator, .. } => terminator.clone(),
            _ => Vec::new(),
        };
        let setting = reqs.first().is_some_and(|r| r.1.is_some());
        let mut commands = Vec::new();
        for (key, value) in reqs {
            let item = protocol
                .item(key)
                .ok_or_else(|| ProtoError::UnknownItem {
                    step: sequence.to_string(),
                    key: key.to_string(),
                })?
                .clone();
            let (text, expect) = match value {
                None => (item.get.clone(), None),
                Some(v) => {
                    let enc = hooks
                        .encode(&item, v)
                        .map_err(|message| ProtoError::Value {
                            step: sequence.to_string(),
                            key: key.to_string(),
                            message,
                        })?;
                    let text = item.set.replace("{value}", &enc);
                    let exp = if item.set_answer == "echo" {
                        text.clone()
                    } else {
                        item.set_answer.clone()
                    };
                    (text, Some(exp.into_bytes()))
                }
            };
            let mut frame = text.into_bytes();
            frame.extend_from_slice(&terminator);
            commands.push(Command {
                item,
                frame,
                expect,
            });
        }
        let mut core = Core::new(protocol.clone());
        core.set_timing(seq.timing);
        Ok(LiveMemory {
            core,
            between_sets: seq.timing.and_then(|t| t.between_sets_ms).unwrap_or(0),
            hooks,
            step,
            terminator,
            nak: seq.nak.as_ref().map(|s| s.clone().into_bytes()),
            commands,
            index: 0,
            values: Vec::new(),
            setting,
            purge: seq.purge,
            tolerant: false,
            results: Vec::new(),
        })
    }

    /// Make the machine tolerant (schema 0.3.16, P30): refused items, stray answers and unanswered items are results of
    /// the run, not its end. The pack asks for it only for a model with live-set options.
    pub fn tolerant(mut self) -> LiveMemory<H> {
        self.tolerant = true;
        self
    }

    fn next(&mut self, now: Millis, out: &mut Vec<Action>) {
        let Some(c) = self.commands.get(self.index) else {
            let outcome = if self.tolerant {
                Outcome::Items(std::mem::take(&mut self.results))
            } else if self.setting {
                Outcome::Completed
            } else {
                Outcome::Values(std::mem::take(&mut self.values))
            };
            self.core.finish(out, outcome);
            return;
        };
        let (frame, key) = (c.frame.clone(), c.item.key.clone());
        let pause = if self.setting && self.index > 0 {
            self.between_sets
        } else {
            0
        };
        self.core
            .send_delayed(out, now, &self.step, frame, (None, Some(&key)), pause, None);
    }
}

impl<H: ItemHooks> Flow for LiveMemory<H> {
    fn purge_decl(&self) -> Option<PurgeDecl> {
        self.purge
    }

    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        self.next(now, out);
    }

    fn all_frames(&self) -> bool {
        self.tolerant
    }

    fn retry_failure(&mut self, reason: Reason, now: Millis, out: &mut Vec<Action>) -> bool {
        if !self.tolerant || !matches!(reason, Reason::Timeout | Reason::ShortAnswer) {
            return false;
        }
        let Some(c) = self.commands.get(self.index) else {
            return false;
        };
        self.results
            .push((c.item.key.clone(), ItemResult::Unanswered));
        self.index += 1;
        Self::progress(out, &self.step.key, self.index, self.commands.len());
        self.next(now, out);
        true
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        let body = frame
            .strip_suffix(self.terminator.as_slice())
            .unwrap_or(&frame);
        let c = &self.commands[self.index];
        if self.tolerant {
            let result = if self.nak.as_deref().is_some_and(|n| body.starts_with(n)) {
                Some(ItemResult::Refused)
            } else if let Some(expect) = &c.expect {
                (body == expect.as_slice()).then_some(ItemResult::Set)
            } else {
                body.strip_prefix(c.item.answer_prefix.as_bytes())
                    .and_then(|payload| self.hooks.decode(&c.item, payload).ok())
                    .map(ItemResult::Value)
            };
            // a stray answer is skipped: the deadline of the current item stays in force
            let Some(result) = result else { return };
            self.results.push((c.item.key.clone(), result));
            self.index += 1;
            Self::progress(out, &self.step.key, self.index, self.commands.len());
            self.next(now, out);
            return;
        }
        let verdict = if self.nak.as_deref().is_some_and(|n| body.starts_with(n)) {
            Err(AnswerError::Nak)
        } else if let Some(expect) = &c.expect {
            if body == expect.as_slice() {
                Ok(None)
            } else {
                Err(AnswerError::Unexpected)
            }
        } else {
            match body.strip_prefix(c.item.answer_prefix.as_bytes()) {
                Some(payload) => self.hooks.decode(&c.item, payload).map(Some),
                None => Err(AnswerError::Unexpected),
            }
        };
        match verdict {
            Err(e) => self.core.fail(out, Reason::from(e)),
            Ok(value) => {
                if let Some(v) = value {
                    self.values.push((c.item.key.clone(), v));
                }
                self.index += 1;
                Self::progress(out, &self.step.key, self.index, self.commands.len());
                self.next(now, out);
            }
        }
    }
}

impl<H: ItemHooks> LiveMemory<H> {
    fn progress(out: &mut Vec<Action>, step: &str, done: usize, total: usize) {
        out.push(Action::Progress {
            step: step.to_string(),
            done,
            total,
        });
    }
}
