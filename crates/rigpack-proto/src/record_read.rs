//! The record read (schema 0.3.20, capability P46): one binary record by id and sub-selector.
//!
//! * [`RecordDecl`] is the `record_read` object of `protocol.json`: the step and the declared records, each with its
//!   allowed sub-selectors and its largest record length.
//! * [`RecordRead`] is the machine: one request, one answer, `Done(Image(record bytes))`. An answer over the maximum
//!   length, or one that does not belong to the requested id, ends the run with `unexpected-answer` at the record step.
//!   It never emits `SaveBackup`.

use std::collections::BTreeSet;

use serde::Deserialize;
use serde_json::Value;

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{Protocol, StepDef};

/// The schema version that introduced `record_read`.
const SINCE: (u64, u64, u64) = (0, 3, 20);

/// The region name of every refusal of the declaration.
pub const REGION: &str = "record_read";

/// One declared record id.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RecordDef {
    /// The record id.
    pub id: u32,
    /// The allowed sub-selectors.
    pub sub_selectors: Vec<u32>,
    /// The largest record length, in bytes.
    pub max_length: usize,
}

/// The `record_read` object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RecordDecl {
    /// The step of a record read.
    pub step: String,
    /// The declared records.
    pub records: Vec<RecordDef>,
}

impl RecordDecl {
    /// The record with this id, when declared.
    pub fn record(&self, id: u32) -> Option<&RecordDef> {
        self.records.iter().find(|r| r.id == id)
    }

    /// Whether the id and the sub-selector are declared.
    pub fn declares(&self, id: u32, sub: u32) -> bool {
        self.record(id)
            .is_some_and(|r| r.sub_selectors.contains(&sub))
    }
}

fn bad(message: String) -> ProtoError {
    ProtoError::Spec {
        step: REGION.to_string(),
        message,
    }
}

/// The semantic checks of `record_read`, once.
pub(crate) fn check(v: &Value, steps: &[StepDef]) -> Result<Option<RecordDecl>> {
    let Some(raw) = v.get("record_read") else {
        return Ok(None);
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(bad(
            "record_read needs a schema_version of 0.3.20 or above".to_string()
        ));
    }
    let d: RecordDecl = serde_json::from_value(raw.clone()).map_err(|e| bad(e.to_string()))?;
    if !steps.iter().any(|s| s.key == d.step) {
        return Err(bad(format!("step {:?} names no step", d.step)));
    }
    let mut seen = BTreeSet::new();
    for r in &d.records {
        if !seen.insert(r.id) {
            return Err(bad(format!("record id {} is declared twice", r.id)));
        }
        if r.sub_selectors.is_empty() {
            return Err(bad(format!("record {} has no sub-selectors", r.id)));
        }
        if r.max_length == 0 {
            return Err(bad(format!("record {} has a max_length of 0", r.id)));
        }
    }
    Ok(Some(d))
}

/// What the pack supplies in code.
pub trait RecordHooks {
    /// The request of a record.
    fn request_frame(&self, id: u32, sub: u32) -> Vec<u8>;
    /// The record bytes of an answer, or why it is refused. An answer for another id is `Unexpected`.
    fn record_answer(
        &self,
        id: u32,
        sub: u32,
        frame: &[u8],
    ) -> std::result::Result<Vec<u8>, AnswerError>;
}

/// The record read machine.
pub struct RecordRead<H: RecordHooks> {
    core: Core,
    hooks: H,
    id: u32,
    sub: u32,
    max: usize,
    step: Resolved,
}

impl<H: RecordHooks> RecordRead<H> {
    /// A read of the record `id` and `sub`. An undeclared id or sub-selector is a spec error.
    pub fn read(protocol: &Protocol, id: u32, sub: u32, hooks: H) -> Result<RecordRead<H>> {
        let decl = protocol
            .record_read()
            .ok_or_else(|| bad("the protocol declares no record read".to_string()))?;
        let rec = decl
            .record(id)
            .filter(|r| r.sub_selectors.contains(&sub))
            .ok_or_else(|| bad(format!("record {id} sub-selector {sub} is not declared")))?;
        Ok(RecordRead {
            core: Core::new(protocol.clone()),
            hooks,
            id,
            sub,
            max: rec.max_length,
            step: protocol.resolve(&decl.step)?,
        })
    }
}

impl<H: RecordHooks> Flow for RecordRead<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        let f = self.hooks.request_frame(self.id, self.sub);
        let key = format!("{}/{}", self.id, self.sub);
        self.core.send(out, now, &self.step, f, (None, Some(&key)));
    }

    fn answer(&mut self, frame: Vec<u8>, _now: Millis, out: &mut Vec<Action>) {
        match self.hooks.record_answer(self.id, self.sub, &frame) {
            Ok(d) if d.len() <= self.max => self.core.finish(out, Outcome::Image(d)),
            Ok(_) => self.core.fail(out, Reason::UnexpectedAnswer),
            Err(e) => self.core.fail(out, Reason::from(e)),
        }
    }
}
