//! The read-only file-management session (schema 0.3.23, capability P42): list the files of a radio and read one.
//!
//! * [`FileDecl`] is the `file_session` object of `protocol.json`: the open, count, entry, optional select, chunk and
//!   close steps, the chunk size and addressing, and the limits of the radio's answers. It has no field for a write,
//!   a delete or an upload.
//! * [`FileSession`] is the machine. The list form opens the session, reads the count, asks for entries 0 to count-1
//!   and closes; it ends with `Done(Values(..))`, one item per entry in list order (key: the index, value: the name and
//!   the size). The export form reads one entry by index in chunks and ends with `Done(Image(bytes))`.
//!
//! The pack supplies the frames and the parsing of the answers ([`FileHooks`]). The machine never emits `SaveBackup`.
//! After a failure it does not send the close frame (leaving after a failure is a later work package).

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex};

use serde::Deserialize;
use serde_json::{json, Value};

use crate::action::{Action, Millis, Outcome, Reason};
use crate::error::{ProtoError, Result};
use crate::machine::{AnswerError, Core, Flow, Resolved};
use crate::plan::{Protocol, StepDef};

/// The schema version that introduced `file_session`.
const SINCE: (u64, u64, u64) = (0, 3, 23);

/// The region name of every refusal of the declaration.
pub const REGION: &str = "file_session";

/// How a chunk is addressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ChunkAddress {
    /// By the number of the chunk: 0, 1, 2, ...
    Index,
    /// By the byte offset of the chunk: 0, chunk size, 2 * chunk size, ...
    Offset,
}

/// The name of the entry an export reads: the machine sets it when the entry answer is accepted. The outcome of an export
/// is only the bytes, so the driver reads the name here to store them.
pub type FileName = Arc<Mutex<Option<String>>>;

/// The `file_session` object.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct FileDecl {
    /// The step that opens the session in the read mode.
    pub open_step: String,
    /// The step that asks for the number of entries.
    pub count_step: String,
    /// The step that asks for one entry's name and size.
    pub entry_step: String,
    /// The step that selects an entry by name, when the radio needs it.
    #[serde(default)]
    pub select_step: Option<String>,
    /// The step that reads one chunk.
    pub chunk_step: String,
    /// The step that closes the session.
    pub close_step: String,
    /// The most bytes of one chunk.
    pub chunk_size: usize,
    /// How a chunk is addressed.
    pub chunk_address: ChunkAddress,
    /// The most entries a radio may report.
    pub max_entries: usize,
    /// The longest entry name, in bytes.
    pub max_name_length: usize,
    /// The largest file, in bytes.
    pub max_file_size: usize,
}

fn bad(message: String) -> ProtoError {
    ProtoError::Spec {
        step: REGION.to_string(),
        message,
    }
}

/// The semantic checks of `file_session`, once.
pub(crate) fn check(v: &Value, steps: &[StepDef]) -> Result<Option<FileDecl>> {
    let Some(raw) = v.get("file_session") else {
        return Ok(None);
    };
    if crate::link::version_of(v).is_some_and(|x| x < SINCE) {
        return Err(bad(
            "file_session needs a schema_version of 0.3.23 or above".to_string(),
        ));
    }
    let d: FileDecl = serde_json::from_value(raw.clone()).map_err(|e| bad(e.to_string()))?;
    let mut named = vec![
        ("open_step", &d.open_step),
        ("count_step", &d.count_step),
        ("entry_step", &d.entry_step),
        ("chunk_step", &d.chunk_step),
        ("close_step", &d.close_step),
    ];
    if let Some(s) = &d.select_step {
        named.push(("select_step", s));
    }
    let mut seen = BTreeSet::new();
    for (field, step) in named {
        if !steps.iter().any(|s| &s.key == step) {
            return Err(bad(format!("{field} {step:?} names no step")));
        }
        if !seen.insert(step) {
            return Err(bad(format!("{field} {step:?} is used by another field")));
        }
    }
    for (field, n) in [
        ("chunk_size", d.chunk_size),
        ("max_entries", d.max_entries),
        ("max_name_length", d.max_name_length),
        ("max_file_size", d.max_file_size),
    ] {
        if n == 0 {
            return Err(bad(format!("{field} is 0")));
        }
    }
    Ok(Some(d))
}

/// One entry of the radio's file list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    /// The index of the entry in the list.
    pub index: usize,
    /// The name.
    pub name: String,
    /// The size in bytes.
    pub size: usize,
}

impl FileEntry {
    /// The JSON value of an entry in the `Values` outcome of a list: its name and size.
    pub fn value(&self) -> Value {
        json!({"name": self.name, "size": self.size})
    }
}

/// What the pack supplies in code: the request frames and the parsing of each answer. An answer of the wrong form is
/// `Unexpected`.
pub trait FileHooks {
    /// The request that opens the session in the read mode.
    fn open_frame(&self) -> Vec<u8>;
    /// Whether the open answer accepts.
    fn open_answer(&self, frame: &[u8]) -> std::result::Result<(), AnswerError>;
    /// The request for the number of entries.
    fn count_frame(&self) -> Vec<u8>;
    /// The number of entries of an answer.
    fn count_answer(&self, frame: &[u8]) -> std::result::Result<usize, AnswerError>;
    /// The request for the entry `index`.
    fn entry_frame(&self, index: usize) -> Vec<u8>;
    /// The entry of an answer.
    fn entry_answer(&self, frame: &[u8]) -> std::result::Result<FileEntry, AnswerError>;
    /// The request that selects the entry `name`.
    fn select_frame(&self, name: &str) -> Vec<u8>;
    /// The size of the selected entry in an answer.
    fn select_answer(&self, frame: &[u8]) -> std::result::Result<usize, AnswerError>;
    /// The request for the chunk at `address` (a chunk number or a byte offset) of at most `length` bytes.
    fn chunk_frame(&self, address: usize, length: usize) -> Vec<u8>;
    /// The address and the bytes of a chunk answer.
    fn chunk_answer(&self, frame: &[u8]) -> std::result::Result<(usize, Vec<u8>), AnswerError>;
    /// The request that closes the session.
    fn close_frame(&self) -> Vec<u8>;
    /// Whether the close answer accepts.
    fn close_answer(&self, frame: &[u8]) -> std::result::Result<(), AnswerError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Count,
    Entry(usize),
    Select,
    Chunk(usize),
    Close,
}

struct Steps {
    open: Resolved,
    count: Resolved,
    entry: Resolved,
    select: Option<Resolved>,
    chunk: Resolved,
    close: Resolved,
}

/// The file-management machine, in its list form or its export form.
pub struct FileSession<H: FileHooks> {
    core: Core,
    hooks: H,
    decl: FileDecl,
    steps: Steps,
    /// `Some(index)` for an export.
    export: Option<usize>,
    state: State,
    count: usize,
    listed: Vec<FileEntry>,
    size: usize,
    data: Vec<u8>,
    name: FileName,
}

impl<H: FileHooks> FileSession<H> {
    fn new(protocol: &Protocol, export: Option<usize>, hooks: H) -> Result<FileSession<H>> {
        let decl = protocol
            .file_session()
            .ok_or_else(|| bad("the protocol declares no file session".to_string()))?
            .clone();
        let steps = Steps {
            open: protocol.resolve(&decl.open_step)?,
            count: protocol.resolve(&decl.count_step)?,
            entry: protocol.resolve(&decl.entry_step)?,
            select: decl
                .select_step
                .as_deref()
                .map(|s| protocol.resolve(s))
                .transpose()?,
            chunk: protocol.resolve(&decl.chunk_step)?,
            close: protocol.resolve(&decl.close_step)?,
        };
        Ok(FileSession {
            core: Core::new(protocol.clone()),
            hooks,
            decl,
            steps,
            export,
            state: State::Open,
            count: 0,
            listed: Vec::new(),
            size: 0,
            data: Vec::new(),
            name: FileName::default(),
        })
    }

    /// The list of the radio's files.
    pub fn list(protocol: &Protocol, hooks: H) -> Result<FileSession<H>> {
        FileSession::new(protocol, None, hooks)
    }

    /// The export of the entry `index` of the list.
    pub fn export(protocol: &Protocol, index: usize, hooks: H) -> Result<FileSession<H>> {
        FileSession::new(protocol, Some(index), hooks)
    }

    /// The handle of the name of the exported entry; empty until the entry answer is accepted.
    pub fn name(&self) -> FileName {
        Arc::clone(&self.name)
    }

    fn send_close(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.state = State::Close;
        let f = self.hooks.close_frame();
        self.core.send(out, now, &self.steps.close, f, (None, None));
    }

    fn send_entry(&mut self, index: usize, now: Millis, out: &mut Vec<Action>) {
        self.state = State::Entry(index);
        let f = self.hooks.entry_frame(index);
        let key = index.to_string();
        self.core
            .send(out, now, &self.steps.entry, f, (None, Some(&key)));
    }

    /// The request of the chunk number `n`, or the close when the entry is read.
    fn send_chunk(&mut self, n: usize, now: Millis, out: &mut Vec<Action>) {
        let at = n * self.decl.chunk_size;
        if at >= self.size {
            return self.send_close(now, out);
        }
        self.state = State::Chunk(n);
        let length = self.decl.chunk_size.min(self.size - at);
        let address = match self.decl.chunk_address {
            ChunkAddress::Index => n,
            ChunkAddress::Offset => at,
        };
        let f = self.hooks.chunk_frame(address, length);
        self.core
            .send(out, now, &self.steps.chunk, f, (Some(address as u32), None));
    }

    fn entry_ok(&self, e: &FileEntry) -> bool {
        !e.name.is_empty()
            && e.name.len() <= self.decl.max_name_length
            && e.size <= self.decl.max_file_size
    }

    fn on_entry(&mut self, index: usize, frame: &[u8], now: Millis, out: &mut Vec<Action>) {
        let e = match self.hooks.entry_answer(frame) {
            Ok(e) if e.index == index && self.entry_ok(&e) => e,
            Ok(_) => return self.core.fail(out, Reason::UnexpectedAnswer),
            Err(e) => return self.core.fail(out, Reason::from(e)),
        };
        if self.export.is_none() {
            self.listed.push(e);
            return if index + 1 < self.count {
                self.send_entry(index + 1, now, out)
            } else {
                self.send_close(now, out)
            };
        }
        self.size = e.size;
        *self.name.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.name.clone());
        if let Some(select) = &self.steps.select {
            self.state = State::Select;
            let f = self.hooks.select_frame(&e.name);
            return self.core.send(out, now, select, f, (None, Some(&e.name)));
        }
        self.send_chunk(0, now, out);
    }

    fn on_chunk(&mut self, n: usize, frame: &[u8], now: Millis, out: &mut Vec<Action>) {
        let at = n * self.decl.chunk_size;
        let want = self.decl.chunk_size.min(self.size - at);
        let expected = match self.decl.chunk_address {
            ChunkAddress::Index => n,
            ChunkAddress::Offset => at,
        };
        match self.hooks.chunk_answer(frame) {
            Ok((a, d)) if a == expected && d.len() == want => {
                self.data.extend_from_slice(&d);
                self.send_chunk(n + 1, now, out);
            }
            Ok(_) => self.core.fail(out, Reason::UnexpectedAnswer),
            Err(e) => self.core.fail(out, Reason::from(e)),
        }
    }
}

impl<H: FileHooks> Flow for FileSession<H> {
    fn core(&mut self) -> &mut Core {
        &mut self.core
    }

    fn begin(&mut self, now: Millis, out: &mut Vec<Action>) {
        self.core.configure(out);
        let f = self.hooks.open_frame();
        self.core.send(out, now, &self.steps.open, f, (None, None));
    }

    fn answer(&mut self, frame: Vec<u8>, now: Millis, out: &mut Vec<Action>) {
        match self.state {
            State::Open => match self.hooks.open_answer(&frame) {
                Ok(()) => {
                    self.state = State::Count;
                    let f = self.hooks.count_frame();
                    self.core.send(out, now, &self.steps.count, f, (None, None));
                }
                Err(e) => self.core.fail(out, Reason::from(e)),
            },
            State::Count => match self.hooks.count_answer(&frame) {
                Ok(n) if n > self.decl.max_entries => self.core.fail(out, Reason::UnexpectedAnswer),
                Ok(n) => {
                    self.count = n;
                    match self.export {
                        Some(i) if i >= n => self.core.fail(out, Reason::UnexpectedAnswer),
                        Some(i) => self.send_entry(i, now, out),
                        None if n == 0 => self.send_close(now, out),
                        None => self.send_entry(0, now, out),
                    }
                }
                Err(e) => self.core.fail(out, Reason::from(e)),
            },
            State::Entry(i) => self.on_entry(i, &frame, now, out),
            State::Select => match self.hooks.select_answer(&frame) {
                Ok(s) if s == self.size && s <= self.decl.max_file_size => {
                    self.send_chunk(0, now, out)
                }
                Ok(_) => self.core.fail(out, Reason::UnexpectedAnswer),
                Err(e) => self.core.fail(out, Reason::from(e)),
            },
            State::Chunk(n) => self.on_chunk(n, &frame, now, out),
            State::Close => match self.hooks.close_answer(&frame) {
                Ok(()) if self.export.is_some() => {
                    let d = std::mem::take(&mut self.data);
                    self.core.finish(out, Outcome::Image(d))
                }
                Ok(()) => {
                    let items = self
                        .listed
                        .iter()
                        .map(|e| (e.index.to_string(), e.value()))
                        .collect();
                    self.core.finish(out, Outcome::Values(items))
                }
                Err(e) => self.core.fail(out, Reason::from(e)),
            },
        }
    }
}
