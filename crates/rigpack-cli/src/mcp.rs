//! The `mcp` subcommand: the MCP server over stdio (SPEC R14, ADR 0021, docs/SAFETY.md "Tiers").
//!
//! The default tier is **read-only**: file tools (by path; the ones that write a document write a NEW output file and
//! refuse to overwrite one unless `force`), the lookup group (`lookup_key`, `lookup_search`, `lookup_command`,
//! `lookup_version`, `lookup_link`), the ten document tools (`doc_channel_lists`, `doc_channels_get`, `doc_channels_set`,
//! `doc_channels_delete`, `doc_channels_add`, `doc_channels_duplicate`, `doc_channels_move`, `doc_channels_set_many`,
//! `doc_settings_get`, `doc_settings_set`), `radio_list_ports`, `radio_identify`, `radio_read`, `radio_read_diagnostic`, `radio_read_record`, `radio_files_list`, `radio_files_export` and `radio_device_info`.
//! The lookup tools run the lookup subcommands and the doc tools call the glue of `edit_cmd` (the one the `channels`
//! and `settings` subcommands use): they return values, write no file and open no port. The tool table is fixed when the
//! server starts and every input schema is closed. The write tier
//! (`--allow-write`, with `--backup-dir DIR` as an optional override of the default backup folder) adds `radio_write_plan` and `radio_write`, defined in `mcp_write.rs`. No
//! environment variable, no tool argument and no client message adds a tool or widens a gate.
//!
//! Every tool runs the command line in process ([`crate::run_with`] with `--json`) on the one [`RadioIo`] the caller
//! lends, so a tool and its command give the same answer, the same error text and pass the same gates. This module
//! reaches no transport, opener or driver itself, and reads no environment variable.
//!
//! The MCP protocol runs on a tokio current-thread runtime on its own thread. The tools run on the calling thread, one
//! at a time, because a [`RadioIo`] is not `Send`. No `rmcp` or `tokio` type is public.

use std::collections::BTreeSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use rigpack_proto::ReadMode;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation,
    ListToolsResult, PaginatedRequestParams, ProgressNotificationParam, ServerCapabilities,
    ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData as McpError, RoleServer, ServerHandler, ServiceExt};
use serde_json::{json, Map, Value};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::args::{ArgKind, ArgSpec, CommandSpec, ValueType, Values};
use crate::edit_cmd;
use crate::mcp_write::{self, WriteTier};
use crate::util::line;
use crate::{Extension, Product, RadioIo, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

pub(crate) type Args = Map<String, Value>;
type Handler = fn(&mut Ctx, &Args) -> Result<Value, String>;

/// Where an extension's tool sits: it may be listed in the read-only tier, or only in the write tier.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum McpTier {
    /// Listed in both tiers; runs the extension with `--json`.
    ReadOnly,
    /// Listed only on a write-tier server; a call is a dry run that issues a plan token, `radio_write` runs it live.
    Write,
}

/// The fixed value of an argument that an extension's MCP tool leaves out (see `Extension::mcp_fixed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpFixed {
    /// The value of a flag.
    Flag(bool),
    /// One text, for an option or positional that is not repeatable.
    Text(&'static str),
    /// A list of texts, for a repeatable option or positional.
    Texts(&'static [&'static str]),
}

impl McpFixed {
    fn value(&self) -> Value {
        match self {
            Self::Flag(b) => Value::Bool(*b),
            Self::Text(t) => Value::String((*t).to_owned()),
            Self::Texts(ts) => {
                Value::Array(ts.iter().map(|t| Value::String((*t).to_owned())).collect())
            }
        }
    }
}

/// The byte streams of a session: what the MCP protocol reads and writes.
pub(crate) type Streams = (Box<dyn Read + Send>, Box<dyn Write + Send>);

// ---- the tool table --------------------------------------------------------------------------------------------------

/// Tier text of a tool that only reads files.
const FILE: &str = "read-only, file";
/// Tier text of a tool that reads files and writes a new output file (never a radio).
const FILE_OUT: &str = "read-only, file; writes a new output file";
/// Tier text of a tool of the lookup group: it calls the command line's own lookup function and opens nothing.
const LOOKUP: &str = "read-only, lookup";
/// Tier text of a doc tool: it reads a file at most, calls the command line's own edit glue, writes no file and opens
/// no port.
const DOC: &str = "read-only, document; returns values, writes no file";
/// Tier text of a tool that talks to a radio with read-path frames only.
const RADIO: &str = "read-only, radio";
/// Tier text of an extension tool of the read-only tier.
const EXT: &str = "read-only, extension";
/// Tier text of an extension tool of the write tier.
const EXT_WRITE: &str = "write, extension";

/// How a tool runs.
#[derive(Clone, Copy)]
pub(crate) enum Run {
    /// A built-in handler.
    Builtin(Handler),
    /// The extension of the product at this index, read-only tier.
    Ext(usize),
    /// The extension of the product at this index, write tier (dry run and plan token).
    ExtWrite(usize),
}

pub(crate) struct ToolDef {
    pub name: String,
    pub tier: &'static str,
    pub about: String,
    pub schema: Value,
    pub run: Run,
}

pub(crate) fn st(desc: &str) -> Value {
    json!({"type": "string", "description": desc})
}
/// The optional `mode` argument of `radio_read`: how the read runs (the names are the kit's `ReadMode`).
fn mode_prop() -> Value {
    json!({
        "type": "string",
        "enum": ReadMode::NAMES,
        "description": "How the read runs: plan (default, the host asks for every block), radio-started (the person at the radio starts the send; the call reports a progress notice first when the request carries a progress token) grown (the total size comes from the first block, within the pack's limits) prepared (the total size comes from the answer to a prepare request, and the image must have the size of the expected identity) or prepared-announced (the same read, but the expected size is the size that the prepare answer announces, within the pack's limits; the expected size of the identity is not used).",
    })
}

/// The optional `options` argument of `file_export` and `file_import` (ADR 0047).
fn options_prop() -> Value {
    json!({
        "type": "object",
        "additionalProperties": {"type": "string"},
        "description": "Options of the pack that owns the file or document: option name to string value.",
    })
}

pub(crate) fn bo(desc: &str) -> Value {
    json!({"type": "boolean", "description": desc})
}
fn list_of(item: &str, desc: &str) -> Value {
    json!({"type": "array", "items": {"type": item}, "description": desc})
}
pub(crate) fn props(list: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let properties: Map<String, Value> = list.into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

const FORCE: &str =
    "Overwrite the output file if it exists (without it an existing file is refused).";
const IGNORE: &str =
    "Write the file although the check of the result reports errors (they are returned).";
const PARAM: &str = "Parameters of the defaults, each `KEY=VALUE`.";

fn path_arg() -> Value {
    st("Path of the file (format detected by content).")
}
fn output_arg() -> Value {
    st("Path of the NEW file to write.")
}

fn doc_arg() -> Value {
    json!({"type": "object", "description": "A document (an object), as a lossless export gives it."})
}

/// The input schema of a doc tool: exactly one of `document` and `path`, the optional `template` path, and `extra`.
fn doc_props(extra: Vec<(&str, Value)>, required: &[&str]) -> Value {
    let mut list = vec![
        ("document", doc_arg()),
        (
            "path",
            st("Path of a file to read: a radio file (found by content, its own template) or a document file (JSON or YAML)."),
        ),
        (
            "template",
            st("Path of the original file that holds the redacted secrets of a document."),
        ),
    ];
    list.extend(extra);
    props(list, required)
}

fn def(name: &str, tier: &'static str, about: &str, schema: Value, run: Handler) -> ToolDef {
    ToolDef {
        name: name.to_owned(),
        tier,
        about: about.to_owned(),
        schema,
        run: Run::Builtin(run),
    }
}

/// The built-in read-only tools.
pub(crate) fn builtin_tools() -> Vec<ToolDef> {
    vec![
        def(
            "file_detect",
            FILE,
            "Identify the format of a file by content (never by extension).",
            props(vec![("path", st("Path of the file."))], &["path"]),
            file_detect,
        ),
        def(
            "file_check",
            FILE,
            "Check a file against the rules of its pack. The result lists the findings; `ok` is false when there is an error finding (or any finding with strict).",
            props(
                vec![("path", path_arg()), ("strict", bo("Treat warnings as errors."))],
                &["path"],
            ),
            file_check,
        ),
        def(
            "file_info",
            FILE,
            "The facts of a file (radio, format, layout, sizes, versions).",
            props(vec![("path", path_arg())], &["path"]),
            file_info,
        ),
        def(
            "file_export",
            FILE_OUT,
            "Export a file as a document. Without `output` the document is returned as YAML text ({format, text}); with it a new file is written in the chosen format (`json` by default).",
            props(
                vec![
                    ("path", path_arg()),
                    ("output", output_arg()),
                    ("format", st("Text format of a written document: `json` (default) or `yaml`.")),
                    ("lossless", bo("Lossless export: keep everything the document can express.")),
                    ("secrets", st("Path of a NEW file for the secret values of a lossless export (without it they stay redacted).")),
                    ("force", bo(FORCE)),
                    ("options", options_prop()),
                ],
                &["path"],
            ),
            file_export,
        ),
        def(
            "file_import",
            FILE_OUT,
            "Build a file from a document into a new file; the result is checked first.",
            props(
                vec![
                    ("document", st("Path of the document (JSON or YAML).")),
                    ("output", output_arg()),
                    ("to", st("Format key to build (default: the source format of the document).")),
                    ("pack", st("The pack id.")),
                    ("template", st("Path of an existing file that supplies what the document lacks.")),
                    ("model", st("Build from the defaults of this model.")),
                    ("param", list_of("string", PARAM)),
                    ("secrets", st("Path of the secrets document of a lossless export.")),
                    ("secrets_from", st("Path of an original file whose secrets are used.")),
                    ("force", bo(FORCE)),
                    ("ignore_check_errors", bo(IGNORE)),
                    ("options", options_prop()),
                ],
                &["document", "output"],
            ),
            file_import,
        ),
        def(
            "file_diff",
            FILE,
            "Compare two files: named differences first, byte ranges for the rest.",
            props(vec![("old", path_arg()), ("new", path_arg())], &["old", "new"]),
            file_diff,
        ),
        def(
            "file_dump",
            FILE,
            "Dump one region of a file: hex with offsets, or the decoded fields.",
            props(
                vec![
                    ("path", path_arg()),
                    ("region", st("A region key of the pack (an unknown name lists the keys).")),
                    ("decoded", bo("Return the decoded fields of the region instead of the bytes.")),
                ],
                &["path", "region"],
            ),
            file_dump,
        ),
        def(
            "file_schema",
            FILE,
            "The generated JSON Schema (draft 2020-12) of the documents that a format exports, built from the dictionaries of its pack. Without `layout` it merges every layout of the format.",
            props(
                vec![
                    ("format", st("The format key.")),
                    ("lossless", bo("The schema of a lossless export (default plain).")),
                    ("pack", st("The pack that owns the format (needed when two packs have a format of that key).")),
                    ("layout", st("The exact schema of one layout.")),
                ],
                &["format"],
            ),
            file_schema,
        ),
        def(
            "file_validate",
            FILE,
            "Check a document file (JSON or YAML) against the generated schema of its format. The result lists each violation with a JSON Pointer path and the schema keyword; no message repeats a value of the document.",
            props(
                vec![
                    ("path", st("Path of the document (JSON or YAML).")),
                    ("lossless", bo("Validate as a lossless export (default plain).")),
                    ("pack", st("The pack (default: the document's own).")),
                    ("format", st("The format key (default: `source.format`).")),
                ],
                &["path"],
            ),
            file_validate,
        ),
        def(
            "convert",
            FILE_OUT,
            "Convert a file or document into a new file of another format or pack.",
            props(
                vec![
                    ("input", st("Path of a file or a document.")),
                    ("to_pack", st("The target pack id.")),
                    ("to", st("The target format key.")),
                    ("output", output_arg()),
                    ("template", st("Path of a file of the target format to build over.")),
                    ("model", st("Build over the defaults of this model.")),
                    ("param", list_of("string", PARAM)),
                    ("force", bo(FORCE)),
                    ("ignore_check_errors", bo(IGNORE)),
                    ("options", options_prop()),
                ],
                &["input", "to_pack", "to", "output"],
            ),
            convert,
        ),
        def(
            "capture_export",
            FILE_OUT,
            "Write a transcript (JSON), a debug capture (text) or a pcapng wire log as a NEW pcapng file. Opens no port and sends nothing. A wire log that ends inside a block is exported up to its last complete block, and the result says where it was cut off.",
            props(
                vec![
                    ("path", st("Path of the transcript, the debug capture or the wire log.")),
                    ("output", output_arg()),
                    ("force", bo(FORCE)),
                ],
                &["path", "output"],
            ),
            capture_export,
        ),
        def(
            "capture_import",
            FILE_OUT,
            "Turn a pcapng file or a wire log (found by content) into a transcript. A log cut off by a crash reads up to its last complete block and the result gives `cut_off` and the byte offset `cut_offset`. Without `output` the transcript is in the result; with it a NEW file is written. Opens no port and sends nothing.",
            props(
                vec![
                    ("path", st("Path of the pcapng file or wire log.")),
                    ("output", output_arg()),
                    ("force", bo(FORCE)),
                ],
                &["path"],
            ),
            capture_import,
        ),
        def(
            "lookup_key",
            LOOKUP,
            "Find the dictionary entries of the packs whose key, or identifier field, is `key` (case-insensitive).",
            props(
                vec![
                    ("key", st("The key or identifier.")),
                    ("limit", json!({"type": "integer", "description": "The most entries to return (1 to 200, default 50)."})),
                    ("pack", st("Only this pack.")),
                ],
                &["key"],
            ),
            lookup_key,
        ),
        def(
            "lookup_search",
            LOOKUP,
            "Find the dictionary entries that match every word of `query`.",
            props(
                vec![
                    ("query", st("The words, separated by spaces.")),
                    ("limit", json!({"type": "integer", "description": "The most hits to return (1 to 200, default 50)."})),
                    ("pack", st("Only this pack.")),
                ],
                &["query"],
            ),
            lookup_search,
        ),
        def(
            "lookup_command",
            LOOKUP,
            "Say what a command key or a hex frame means in a pack, with the verdicts of the read and the write gate under an empty session. Builds no frame and opens nothing.",
            props(
                vec![
                    ("pack", st("The pack id.")),
                    ("frame", st("A command key of the pack, or a frame as hex.")),
                ],
                &["pack", "frame"],
            ),
            lookup_command,
        ),
        def(
            "lookup_version",
            LOOKUP,
            "The versions of the kit, its schemas and the packs.",
            props(vec![], &[]),
            lookup_version,
        ),
        def(
            "lookup_link",
            LOOKUP,
            "The serial settings of a pack (an error for a pack without a serial transport).",
            props(vec![("pack", st("The pack id."))], &["pack"]),
            lookup_link,
        ),
        def(
            "doc_channel_lists",
            DOC,
            "The editable lists of a pack. Give exactly one of `pack`, `document` and `path`.",
            props(
                vec![
                    ("pack", st("The pack id.")),
                    ("document", doc_arg()),
                    ("path", path_arg()),
                ],
                &[],
            ),
            doc_channel_lists,
        ),
        def(
            "doc_channels_get",
            DOC,
            "The live entries of a list of a document and its columns.",
            doc_props(vec![("list", st("The list name."))], &["list"]),
            doc_channels_get,
        ),
        def(
            "doc_channels_set",
            DOC,
            "Set fields of an entry of a list, or create it. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("list", st("The list name.")),
                    ("slot", json!({"type": "integer", "description": "The slot or index."})),
                    ("values", json!({"type": "object", "description": "The values to set."})),
                ],
                &["list", "slot", "values"],
            ),
            doc_channels_set,
        ),
        def(
            "doc_channels_delete",
            DOC,
            "Delete entries of a list. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("list", st("The list name.")),
                    ("slots", json!({"type": "array", "items": {"type": "integer"}, "description": "The slots."})),
                ],
                &["list", "slots"],
            ),
            doc_channels_delete,
        ),
        def(
            "doc_channels_add",
            DOC,
            "Add one entry to a list from the given values and the dictionary defaults, at the next free place or at `at`. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("list", st("The list name.")),
                    ("values", json!({"type": "object", "description": "The values of the new entry."})),
                    ("at", json!({"type": "integer", "description": "The place of the new entry (a slot, a position or an id)."})),
                ],
                &["list", "values"],
            ),
            doc_channels_add,
        ),
        def(
            "doc_channels_duplicate",
            DOC,
            "Add a copy of a live entry of a list, at the next free place or at `at`. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("list", st("The list name.")),
                    ("slot", json!({"type": "integer", "description": "The entry to copy."})),
                    ("at", json!({"type": "integer", "description": "The place of the copy (a slot, a position or an id)."})),
                ],
                &["list", "slot"],
            ),
            doc_channels_duplicate,
        ),
        def(
            "doc_channels_move",
            DOC,
            "Move a live entry of a list to another place. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("list", st("The list name.")),
                    ("slot", json!({"type": "integer", "description": "The entry to move."})),
                    ("to", json!({"type": "integer", "description": "The new place."})),
                ],
                &["list", "slot", "to"],
            ),
            doc_channels_move,
        ),
        def(
            "doc_channels_set_many",
            DOC,
            "Set fields of several live entries of a list in one atomic step: all items are applied, or none. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("list", st("The list name.")),
                    ("items", json!({"type": "array", "minItems": 1, "items": {"type": "object", "additionalProperties": false, "required": ["slot", "values"], "properties": {"slot": {"type": "integer"}, "values": {"type": "object"}}}, "description": "The items: a slot and the values to set."})),
                ],
                &["list", "items"],
            ),
            doc_channels_set_many,
        ),
        def(
            "doc_settings_get",
            DOC,
            "The settings of a document, or one setting.",
            doc_props(vec![("setting", st("One setting."))], &[]),
            doc_settings_get,
        ),
        def(
            "doc_settings_set",
            DOC,
            "Set a setting. Returns the edited document as a value; no file is written.",
            doc_props(
                vec![
                    ("setting", st("The setting.")),
                    ("value", json!({"description": "The new value (any JSON value)."})),
                ],
                &["setting", "value"],
            ),
            doc_settings_set,
        ),
        def(
            "radio_list_ports",
            RADIO,
            "List every serial port with its class (programming, candidate, excluded or unclassified), whether it is offered, why, and the packs whose rules matched. Shows no USB id. Opens nothing.",
            props(vec![], &[]),
            radio_list_ports,
        ),
        def(
            "radio_identify",
            RADIO,
            "Ask the radio of the product who it is (read allowlist only, no backup, nothing written). The firmware is empty and the size 0 where the pack cannot tell them.",
            props(
                vec![
                    ("radio", st("The radio id of the product (optional when the product has one radio).")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                ],
                &[],
            ),
            radio_identify,
        ),
        def(
            "radio_read",
            RADIO,
            "Read the image of a radio of the product (read allowlist only) and save it to a new file.",
            props(
                vec![
                    ("radio", st("The radio id of the product.")),
                    ("model", st("The model code the radio is expected to be.")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                    ("output", st("Path of the NEW file for the image.")),
                    ("force", bo("Overwrite an existing output file.")),
                    ("mode", mode_prop()),
                ],
                &["radio", "model", "output"],
            ),
            radio_read,
        ),
        def(
            "radio_read_diagnostic",
            RADIO,
            "Read a numbered diagnostic region of a radio of the product (read allowlist only) and save the blob in the backup folder (never as an image backup). The blob bytes are not in the result; the file, its sidecar and the SHA-256 are.",
            props(
                vec![
                    ("radio", st("The radio id of the product.")),
                    ("model", st("The model code the radio is expected to be.")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                    ("region", json!({"type": "integer", "minimum": 0, "description": "The diagnostic region number the pack declares."})),
                ],
                &["radio", "model", "region"],
            ),
            radio_read_diagnostic,
        ),
        def(
            "radio_read_record",
            RADIO,
            "Read one binary record of a radio of the product (read allowlist only) by id and sub-selector. Nothing is saved; the bytes are returned as hex.",
            props(
                vec![
                    ("radio", st("The radio id of the product.")),
                    ("model", st("The model code the radio is expected to be.")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                    ("id", json!({"type": "integer", "minimum": 0, "description": "The record id the pack declares."})),
                    ("sub", json!({"type": "integer", "minimum": 0, "description": "The sub-selector (default 0)."})),
                ],
                &["radio", "model", "id"],
            ),
            radio_read_record,
        ),
        def(
            "radio_files_list",
            RADIO,
            "List the files of a radio of the product (read-only file session, read allowlist only): index, name and size. Nothing is saved. There is no tool that deletes or writes a file of a radio.",
            props(
                vec![
                    ("radio", st("The radio id of the product.")),
                    ("model", st("The model code the radio is expected to be.")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                ],
                &["radio", "model"],
            ),
            radio_files_list,
        ),
        def(
            "radio_files_export",
            RADIO,
            "Export one file of a radio of the product by its index in the list (read-only file session, read allowlist only) into an existing output folder, under the file's name. A different existing file is never overwritten; an identical one is reported as already present. The bytes are not in the result; the path and the SHA-256 are.",
            props(
                vec![
                    ("radio", st("The radio id of the product.")),
                    ("model", st("The model code the radio is expected to be.")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                    ("entry", json!({"type": "integer", "minimum": 0, "description": "The index of the file in the list (radio_files_list)."})),
                    ("out_dir", st("The existing folder the file is stored in.")),
                ],
                &["radio", "model", "entry", "out_dir"],
            ),
            radio_files_export,
        ),
        def(
            "radio_device_info",
            RADIO,
            "Read the declared device-info entries of a radio of the product (read allowlist only). Private entries are left out and listed by name unless include_private is true. Nothing is saved.",
            props(
                vec![
                    ("radio", st("The radio id of the product.")),
                    ("model", st("The model code the radio is expected to be.")),
                    ("port", st("Serial port of the radio. Absent, the one port that the radio's pack classes as programming is used (radio_list_ports shows the classes); with none or several the call is refused. Packet radios need none.")),
                    ("include_private", json!({"type": "boolean", "description": "Also return the private entries, each marked private (default false)."})),
                ],
                &["radio", "model"],
            ),
            radio_device_info,
        ),
    ]
}

/// The extension tools of a product, or the reason the product cannot serve.
fn extension_tools(product: &Product) -> Result<Vec<ToolDef>, String> {
    let mut names: BTreeSet<String> = mcp_write::all_builtin_names()
        .into_iter()
        .chain(builtin_tools().into_iter().map(|t| t.name))
        .collect();
    let mut out = Vec::new();
    for (idx, e) in product.extensions.iter().enumerate() {
        let Some(tier) = e.mcp_tier() else { continue };
        let c = e.command();
        let valid = !c.name.is_empty()
            && c.name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-');
        if !valid {
            return Err(format!(
                "the extension tool name {:?} must use only A-Z, a-z, 0-9, `_` and `-`",
                c.name
            ));
        }
        if !names.insert(c.name.to_owned()) {
            return Err(format!(
                "the extension tool {:?} clashes with another tool of the same name",
                c.name
            ));
        }
        let live = c
            .args
            .iter()
            .any(|a| a.name == "live" && a.kind == ArgKind::Flag);
        let dir = c
            .args
            .iter()
            .any(|a| a.name == "backup-dir" && a.kind == ArgKind::Option);
        let declares = c
            .args
            .iter()
            .any(|a| a.name == "live" || a.name == "backup-dir");
        match tier {
            McpTier::Write if !(live && dir) => {
                return Err(format!(
                    "the write-tier extension tool {:?} must declare the flag `live` and the option `backup-dir`",
                    c.name
                ))
            }
            McpTier::ReadOnly if declares => {
                return Err(format!(
                    "the read-only extension tool {:?} must not declare `live` or `backup-dir`",
                    c.name
                ))
            }
            _ => {}
        }
        let write = tier == McpTier::Write;
        let fixed = e.mcp_fixed();
        check_fixed(c, write, &fixed)?;
        out.push(ToolDef {
            name: c.name.to_owned(),
            tier: if write { EXT_WRITE } else { EXT },
            about: if write {
                format!("{} A dry run: it returns a single-use plan token; radio_write with that token runs it live.", c.help)
            } else {
                c.help.to_owned()
            },
            schema: ext_schema(c, write, &fixed),
            run: if write { Run::ExtWrite(idx) } else { Run::Ext(idx) },
        });
    }
    Ok(out)
}

/// The serve-time rules for the fixed arguments of one extension tool (ADR 0060).
fn check_fixed(c: &CommandSpec, write: bool, fixed: &[(&str, McpFixed)]) -> Result<(), String> {
    let mut seen = BTreeSet::new();
    for (name, value) in fixed {
        let tool = c.name;
        if write && (*name == "live" || *name == "backup-dir") {
            return Err(format!(
                "the write-tier extension tool {tool:?} must not fix `{name}`: the tool must not leave out `live` or `backup-dir`"
            ));
        }
        let Some(spec) = c.args.iter().find(|a| a.name == *name) else {
            return Err(format!(
                "the extension tool {tool:?} fixes `{name}`, which is not an argument of its command"
            ));
        };
        if !seen.insert(*name) {
            return Err(format!(
                "the extension tool {tool:?} fixes `{name}` more than once"
            ));
        }
        let ok = match value {
            McpFixed::Flag(_) => spec.kind == ArgKind::Flag,
            McpFixed::Text(_) => spec.kind != ArgKind::Flag && !spec.repeatable,
            McpFixed::Texts(_) => spec.kind != ArgKind::Flag && spec.repeatable,
        };
        if !ok {
            return Err(format!(
                "the extension tool {tool:?} fixes `{name}` with a value of the wrong form: a flag takes a flag value, a repeatable argument a list of texts, any other argument one text"
            ));
        }
    }
    Ok(())
}

/// `a` with the fixed values of the extension at `idx` added.
pub(crate) fn with_fixed(c: &Ctx, idx: usize, a: &Args) -> Args {
    let mut merged = a.clone();
    for (name, value) in c.product.extensions[idx].mcp_fixed() {
        merged.insert(name.to_owned(), value.value());
    }
    merged
}

/// The tools a server registers: the read-only table with its extensions, and with the write tier the write tools and
/// the write-tier extensions.
pub(crate) fn table(product: &Product, write: bool) -> Result<Vec<ToolDef>, String> {
    let mut all = builtin_tools();
    let ext = extension_tools(product)?;
    if write {
        all.extend(mcp_write::tools());
    }
    all.extend(
        ext.into_iter()
            .filter(|t| write || !matches!(t.run, Run::ExtWrite(_))),
    );
    Ok(all)
}

/// The closed input schema of an extension tool, one property per argument.
fn ext_schema(c: &CommandSpec, write: bool, fixed: &[(&str, McpFixed)]) -> Value {
    let mut properties = Map::new();
    let mut required = Vec::new();
    for a in c.args {
        if write && (a.name == "live" || a.name == "backup-dir") {
            continue;
        }
        if fixed.iter().any(|(n, _)| *n == a.name) {
            continue;
        }
        let kind = match a.value {
            ValueType::Integer => "integer",
            _ => "string",
        };
        let v = match (a.kind, a.repeatable) {
            (ArgKind::Flag, _) => bo(a.help),
            (_, true) => list_of(kind, a.help),
            _ => json!({"type": kind, "description": a.help}),
        };
        properties.insert(a.name.to_owned(), v);
        if a.required && a.kind != ArgKind::Flag {
            required.push(a.name);
        }
    }
    json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false})
}

/// The command line an extension tool call stands for: options as `--name=value`, positionals after `--`, in the order
/// of the command's description.
pub(crate) fn ext_argv(c: &CommandSpec, a: &Args) -> Vec<String> {
    let mut head = Vec::new();
    let mut tail = Vec::new();
    for spec in c.args {
        let Some(v) = a.get(spec.name) else { continue };
        let texts: Vec<String> = match v {
            Value::Array(items) => items.iter().map(value_text).collect(),
            other => vec![value_text(other)],
        };
        match spec.kind {
            ArgKind::Flag => {
                if v.as_bool() == Some(true) {
                    head.push(format!("--{}", spec.name));
                }
            }
            ArgKind::Option => {
                head.extend(texts.into_iter().map(|t| format!("--{}={t}", spec.name)))
            }
            ArgKind::Positional => tail.extend(texts),
        }
    }
    if !tail.is_empty() {
        head.push("--".to_owned());
        head.extend(tail);
    }
    head
}

fn value_text(v: &Value) -> String {
    v.as_str().map_or_else(|| v.to_string(), str::to_owned)
}

/// The path values of an extension call that name an existing file, with the sha256 of each.
pub(crate) fn path_hashes(c: &CommandSpec, a: &Args) -> Result<Vec<(String, String)>, String> {
    let mut out = Vec::new();
    for spec in c
        .args
        .iter()
        .filter(|s: &&ArgSpec| s.value == ValueType::Path)
    {
        let Some(v) = a.get(spec.name) else { continue };
        let paths: Vec<String> = match v {
            Value::Array(items) => items.iter().map(value_text).collect(),
            Value::Bool(_) => continue,
            other => vec![value_text(other)],
        };
        for p in paths {
            if Path::new(&p).is_file() {
                let bytes = std::fs::read(&p).map_err(|e| format!("{p}: {e}"))?;
                out.push((p, mcp_write::sha256_hex(&bytes)));
            }
        }
    }
    Ok(out)
}

/// The name, the tier-prefixed description and the input schema of every tool, as MCP lists them.
fn listed(tools: &[ToolDef]) -> Vec<Tool> {
    tools
        .iter()
        .map(|t| {
            let schema = match &t.schema {
                Value::Object(m) => m.clone(),
                _ => Map::new(),
            };
            Tool::new(t.name.clone(), format!("[{}] {}", t.tier, t.about), schema)
        })
        .collect()
}

// ---- argument validation ---------------------------------------------------------------------------------------------

fn type_ok(v: &Value, ty: &str) -> bool {
    match ty {
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "integer" => v.is_i64() || v.is_u64(),
        "object" => v.is_object(),
        "array" => v.is_array(),
        _ => true,
    }
}

/// Check `args` against the input schema of a tool: no unknown argument, every required one present, each of the
/// declared type (and list item type).
pub(crate) fn validate(schema: &Value, args: &Args) -> Result<(), String> {
    let empty = Map::new();
    let properties = schema
        .get("properties")
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    for key in args.keys() {
        if !properties.contains_key(key) {
            let known: Vec<&str> = properties.keys().map(String::as_str).collect();
            return Err(format!(
                "unknown argument `{key}`; the arguments are: {}",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            ));
        }
    }
    for required in schema
        .get("required")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
    {
        if !args.contains_key(required) {
            return Err(format!("missing argument `{required}`"));
        }
    }
    for (key, value) in args {
        let spec = &properties[key];
        let Some(ty) = spec.get("type").and_then(Value::as_str) else {
            continue;
        };
        if !type_ok(value, ty) {
            return Err(format!("argument `{key}` must be of type {ty}"));
        }
        if let (Some(item), Some(items)) = (
            spec.pointer("/items/type").and_then(Value::as_str),
            value.as_array(),
        ) {
            if !items.iter().all(|i| type_ok(i, item)) {
                return Err(format!("argument `{key}` must be a list of {item}"));
            }
        }
    }
    Ok(())
}

pub(crate) fn opt_s<'a>(a: &'a Args, k: &str) -> Option<&'a str> {
    a.get(k).and_then(Value::as_str)
}
pub(crate) fn req_s<'a>(a: &'a Args, k: &str) -> Result<&'a str, String> {
    opt_s(a, k).ok_or_else(|| format!("missing argument `{k}`"))
}
pub(crate) fn flag(a: &Args, k: &str) -> bool {
    a.get(k).and_then(Value::as_bool).unwrap_or(false)
}
fn strings(a: &Args, k: &str) -> Vec<String> {
    a.get(k)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}

// ---- running the command line in process -----------------------------------------------------------------------------

/// What one run of a command printed.
pub(crate) struct Ran {
    pub code: u8,
    pub out: String,
    pub err: String,
}

/// What a tool runs on: the product, the one radio I/O, and the write tier if the server has it.
pub(crate) struct Ctx<'a> {
    pub product: &'a Product,
    pub io: &'a mut RadioIo,
    pub write: Option<&'a WriteTier>,
}

impl Ctx<'_> {
    /// Run `args` (the words after the program name) as a command line with the global `--json`.
    pub(crate) fn cli(&mut self, args: &[String]) -> Ran {
        let mut argv = vec![self.product.name.to_owned(), "--json".to_owned()];
        argv.extend(args.iter().cloned());
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::run_with(self.product, &argv, self.io, &mut out, &mut err);
        Ran {
            code,
            out: String::from_utf8_lossy(&out).into_owned(),
            err: String::from_utf8_lossy(&err).into_owned(),
        }
    }
}

pub(crate) fn argv(parts: &[&str]) -> Vec<String> {
    parts.iter().map(|p| (*p).to_owned()).collect()
}

/// stdout of a command as JSON: one value, several lines as a list, else the text.
pub(crate) fn parse_out(out: &str) -> Value {
    let text = out.trim();
    if text.is_empty() {
        return Value::Null;
    }
    if let Ok(v) = serde_json::from_str(text) {
        return v;
    }
    let lines: Result<Vec<Value>, _> = text.lines().map(serde_json::from_str).collect();
    lines.map_or_else(|_| Value::String(text.to_owned()), Value::Array)
}

/// The words of a command that did not end well: its message on stderr, or its JSON.
pub(crate) fn failure(ran: &Ran) -> String {
    let out = parse_out(&ran.out);
    let err = ran.err.trim();
    let message = out
        .get("message")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let text = match message {
        Some(m) => match (out.get("reason").and_then(Value::as_str), err.is_empty()) {
            (Some(r), _) => format!("{m} (reason: {r})"),
            (None, _) => m,
        },
        None if !err.is_empty() => err.to_owned(),
        None if !ran.out.trim().is_empty() => ran.out.trim().to_owned(),
        None => format!("the command failed (exit code {})", ran.code),
    };
    // the events of a failed identify, read, write or restore run, one line each (ADR 0037); information only
    let events = out.get("events").and_then(Value::as_array);
    events.into_iter().flatten().fold(text, |text, e| {
        let s = |k: &str| e[k].as_str().unwrap_or_default().to_owned();
        format!(
            "{text}\nevent: session {} id {} at {} ms: {}",
            s("session"),
            s("id"),
            e["at_ms"],
            s("hex")
        )
    })
}

/// The result of a command whose exit code is one of `ok`: its JSON (with `stderr` added when it said something); any
/// other exit code is a tool error carrying the text of the command.
fn finish(ran: &Ran, ok: &[u8]) -> Result<Value, String> {
    if !ok.contains(&ran.code) {
        return Err(failure(ran));
    }
    let mut v = parse_out(&ran.out);
    if v.is_null() && !ran.err.trim().is_empty() {
        return Err(ran.err.trim().to_owned());
    }
    if let (Some(m), false) = (v.as_object_mut(), ran.err.trim().is_empty()) {
        m.insert("stderr".into(), ran.err.trim().into());
    }
    Ok(v)
}

/// An output path that may be written: not a directory, and not an existing file unless `force`.
fn new_output(path: &str, force: bool) -> Result<PathBuf, String> {
    let p = PathBuf::from(path);
    if p.is_dir() {
        return Err(format!("{path}: is a directory"));
    }
    if p.exists() && !force {
        return Err(format!(
            "{path}: exists already; pass force: true to overwrite it"
        ));
    }
    Ok(p)
}

/// The builder of a scratch directory: mode 0o700 on unix.
#[cfg(unix)]
fn scratch_builder() -> std::fs::DirBuilder {
    let mut builder = std::fs::DirBuilder::new();
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

/// The builder of a scratch directory: a plain one where there is no mode.
#[cfg(not(unix))]
fn scratch_builder() -> std::fs::DirBuilder {
    std::fs::DirBuilder::new()
}

/// A scratch directory that is removed when it goes out of scope.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// A new, empty directory that only this user can enter (a name that exists already is never reused).
    pub(crate) fn new() -> Result<Scratch, String> {
        static N: AtomicUsize = AtomicUsize::new(0);
        let builder = scratch_builder();
        for _ in 0..100 {
            let dir = std::env::temp_dir().join(format!(
                "rigpack-mcp-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            match builder.create(&dir) {
                Ok(()) => return Ok(Scratch(dir)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("{}: {e}", dir.display())),
            }
        }
        Err("no free scratch directory name".to_owned())
    }

    pub(crate) fn file(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ---- lookup tools ----------------------------------------------------------------------------------------------------

/// Run a lookup subcommand and return its JSON.
fn lookup_run(c: &mut Ctx, words: Vec<String>) -> Result<Value, String> {
    finish(&c.cli(&words), &[OK])
}

/// The arguments `--limit` and `--pack` of a lookup tool.
fn lookup_options(a: &Args) -> Result<Vec<String>, String> {
    let mut v = Vec::new();
    if let Some(n) = a.get("limit") {
        v.extend(["--limit".to_owned(), n.to_string()]);
    }
    if let Some(p) = opt_s(a, "pack") {
        v.extend(["--pack".to_owned(), p.to_owned()]);
    }
    Ok(v)
}

fn lookup_key(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut words = argv(&["lookup"]);
    words.extend(lookup_options(a)?);
    words.extend(["--".to_owned(), req_s(a, "key")?.to_owned()]);
    lookup_run(c, words)
}

fn lookup_search(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut words = argv(&["search"]);
    words.extend(lookup_options(a)?);
    words.push("--".to_owned());
    words.extend(req_s(a, "query")?.split_whitespace().map(str::to_owned));
    lookup_run(c, words)
}

fn lookup_command(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let words = vec![
        "describe".to_owned(),
        "--".to_owned(),
        req_s(a, "pack")?.to_owned(),
        req_s(a, "frame")?.to_owned(),
    ];
    lookup_run(c, words)
}

fn lookup_version(c: &mut Ctx, _: &Args) -> Result<Value, String> {
    lookup_run(c, argv(&["version"]))
}

fn capture_export(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let (path, output) = (req_s(a, "path")?, req_s(a, "output")?);
    new_output(output, flag(a, "force"))?;
    let mut words = argv(&["capture", "export"]);
    words.push(format!("--out={output}"));
    if flag(a, "force") {
        words.push("--force".into());
    }
    words.extend(["--".into(), path.to_owned()]);
    finish(&c.cli(&words), &[OK])
}

fn capture_import(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let path = req_s(a, "path")?;
    let mut words = argv(&["capture", "import"]);
    if let Some(output) = opt_s(a, "output") {
        new_output(output, flag(a, "force"))?;
        words.push(format!("--out={output}"));
        if flag(a, "force") {
            words.push("--force".into());
        }
    }
    words.extend(["--".into(), path.to_owned()]);
    finish(&c.cli(&words), &[OK])
}

fn lookup_link(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let words = vec![
        "link".to_owned(),
        "--".to_owned(),
        req_s(a, "pack")?.to_owned(),
    ];
    lookup_run(c, words)
}

// ---- doc tools -------------------------------------------------------------------------------------------------------

fn edit_error(e: &rigpack_codec::Error) -> String {
    format!("{}: {e}", crate::util::kind_of(e))
}

fn file_bytes(path: &str) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| format!("{path}: {e}"))
}

/// The document of a doc tool: the `document` value, or the file `path` (a radio file is its own template).
fn doc_loaded(c: &Ctx, a: &Args) -> Result<edit_cmd::Loaded, String> {
    let template = match opt_s(a, "template") {
        Some(t) => Some(file_bytes(t)?),
        None => None,
    };
    match (a.get("document"), opt_s(a, "path")) {
        (Some(document), None) if document.is_object() => Ok(edit_cmd::Loaded {
            document: document.clone(),
            template,
        }),
        (Some(_), None) => Err("`document` must be an object".to_owned()),
        (None, Some(path)) => {
            edit_cmd::load(c.product.kit, &file_bytes(path)?, template.as_deref())
                .map_err(|e| format!("{path}: {}", edit_error(&e)))
        }
        _ => Err("give exactly one of `document` and `path`".to_owned()),
    }
}

fn doc_run(c: &mut Ctx, a: &Args, call: &edit_cmd::EditCall) -> Result<Value, String> {
    let loaded = doc_loaded(c, a)?;
    edit_cmd::run_edit(c.product.kit, &loaded, call).map_err(|e| edit_error(&e))
}

fn doc_channel_lists(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let given = [
        a.contains_key("pack"),
        a.contains_key("document"),
        a.contains_key("path"),
    ];
    if given.iter().filter(|g| **g).count() != 1 {
        return Err("give exactly one of `pack`, `document` and `path`".to_owned());
    }
    let pack = match opt_s(a, "pack") {
        Some(p) => p.to_owned(),
        None => {
            let loaded = doc_loaded(c, a)?;
            edit_cmd::pack_of(&loaded.document)
                .ok_or("the document names no pack")?
                .to_owned()
        }
    };
    edit_cmd::lists(c.product.kit, &pack).map_err(|e| edit_error(&e))
}

fn doc_channels_get(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let call = edit_cmd::EditCall::ChannelsGet {
        list: req_s(a, "list")?,
    };
    doc_run(c, a, &call)
}

fn whole_number(a: &Args, k: &str) -> Result<i64, String> {
    a.get(k)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("argument `{k}` must be a whole number"))
}

fn doc_channels_set(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let values = a.get("values").ok_or("missing argument `values`")?;
    let call = edit_cmd::EditCall::ChannelsSet {
        list: req_s(a, "list")?,
        slot: whole_number(a, "slot")?,
        values,
    };
    doc_run(c, a, &call)
}

fn optional_number(a: &Args, k: &str) -> Result<Option<i64>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(_) => whole_number(a, k).map(Some),
    }
}

fn doc_channels_add(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let values = a.get("values").ok_or("missing argument `values`")?;
    let call = edit_cmd::EditCall::ChannelsAdd {
        list: req_s(a, "list")?,
        values,
        at: optional_number(a, "at")?,
    };
    doc_run(c, a, &call)
}

fn doc_channels_duplicate(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let call = edit_cmd::EditCall::ChannelsDuplicate {
        list: req_s(a, "list")?,
        slot: whole_number(a, "slot")?,
        at: optional_number(a, "at")?,
    };
    doc_run(c, a, &call)
}

fn doc_channels_move(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let call = edit_cmd::EditCall::ChannelsMove {
        list: req_s(a, "list")?,
        slot: whole_number(a, "slot")?,
        to: whole_number(a, "to")?,
    };
    doc_run(c, a, &call)
}

fn doc_channels_set_many(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let items = edit_cmd::parse_items(a.get("items").ok_or("missing argument `items`")?)
        .map_err(|e| edit_error(&e))?;
    let call = edit_cmd::EditCall::ChannelsSetMany {
        list: req_s(a, "list")?,
        items: &items,
    };
    doc_run(c, a, &call)
}

fn doc_channels_delete(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let slots: Vec<i64> = a
        .get("slots")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_i64)
        .collect();
    let call = edit_cmd::EditCall::ChannelsDelete {
        list: req_s(a, "list")?,
        slots: &slots,
    };
    doc_run(c, a, &call)
}

fn doc_settings_get(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let call = edit_cmd::EditCall::SettingsGet {
        setting: opt_s(a, "setting"),
    };
    doc_run(c, a, &call)
}

fn doc_settings_set(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let call = edit_cmd::EditCall::SettingsSet {
        setting: req_s(a, "setting")?,
        value: a.get("value").ok_or("missing argument `value`")?,
    };
    doc_run(c, a, &call)
}

// ---- file tools ------------------------------------------------------------------------------------------------------

fn file_schema(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut v = argv(&["schema"]);
    if flag(a, "lossless") {
        v.push("--lossless".into());
    }
    for key in ["pack", "layout"] {
        if let Some(t) = opt_s(a, key) {
            v.push(format!("--{key}={t}"));
        }
    }
    v.extend(["--".into(), req_s(a, "format")?.to_owned()]);
    finish(&c.cli(&v), &[OK])
}

fn file_validate(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut v = argv(&["validate"]);
    if flag(a, "lossless") {
        v.push("--lossless".into());
    }
    for key in ["pack", "format"] {
        if let Some(t) = opt_s(a, key) {
            v.push(format!("--{key}={t}"));
        }
    }
    v.extend(["--".into(), req_s(a, "path")?.to_owned()]);
    finish(&c.cli(&v), &[OK, FAILED])
}

fn file_detect(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    finish(&c.cli(&detect_argv(req_s(a, "path")?)), &[OK])
}

pub(crate) fn detect_argv(path: &str) -> Vec<String> {
    vec!["detect".into(), "--".into(), path.to_owned()]
}

pub(crate) fn check_argv(path: &str, strict: bool) -> Vec<String> {
    let mut v = argv(&["check"]);
    if strict {
        v.push("--strict".into());
    }
    v.extend(["--".into(), path.to_owned()]);
    v
}

fn file_check(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let path = req_s(a, "path")?;
    let ran = c.cli(&check_argv(path, flag(a, "strict")));
    let mut v = finish(&ran, &[OK, FAILED])?;
    let Some(m) = v.as_object_mut() else {
        return Err(failure(&ran));
    };
    m.insert("ok".into(), (ran.code == OK).into());
    m.insert("file".into(), path.into());
    Ok(v)
}

fn file_info(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    finish(
        &c.cli(&["info".into(), "--".into(), req_s(a, "path")?.to_owned()]),
        &[OK],
    )
}

pub(crate) fn export_argv(a: &Args, output: Option<&str>) -> Result<Vec<String>, String> {
    let mut args = argv(&["export"]);
    let format = match (output, opt_s(a, "format")) {
        (None, _) => "yaml",
        (Some(_), None | Some("json")) => "json",
        (Some(_), Some("yaml")) => "yaml",
        (Some(_), Some(other)) => {
            return Err(format!("`format` must be json or yaml, not `{other}`"))
        }
    };
    args.push(format!("--format={format}"));
    if flag(a, "lossless") {
        args.push("--lossless".into());
    }
    if let Some(sec) = opt_s(a, "secrets") {
        args.push(format!("--secrets={sec}"));
    }
    if let Some(o) = output {
        args.push(format!("--out={o}"));
    }
    args.extend(option_argv(a)?);
    args.extend(["--".into(), req_s(a, "path")?.to_owned()]);
    Ok(args)
}

fn file_export(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let Some(output) = opt_s(a, "output") else {
        let ran = c.cli(&export_argv(a, None)?);
        finish(&ran, &[OK])?;
        return Ok(json!({"format": "yaml", "text": ran.out}));
    };
    new_output(output, flag(a, "force"))?;
    if let Some(sec) = opt_s(a, "secrets") {
        new_output(sec, flag(a, "force"))?;
    }
    finish(&c.cli(&export_argv(a, Some(output))?), &[OK])?;
    written(output)
}

fn written(output: &str) -> Result<Value, String> {
    let bytes = std::fs::metadata(output)
        .map_err(|e| format!("{output}: {e}"))?
        .len();
    Ok(json!({"output": output, "bytes": bytes}))
}

/// The `--option NAME=VALUE` words of the `options` argument. A name is one that the command line reads back as it
/// is (no `=`).
fn option_argv(a: &Args) -> Result<Vec<String>, String> {
    let Some(map) = a.get("options").and_then(Value::as_object) else {
        return Ok(Vec::new());
    };
    map.iter()
        .map(|(name, value)| match value.as_str() {
            Some(_) if name.contains('=') => Err(format!("unknown option `{name}`")),
            Some(v) => Ok(format!("--option={name}={v}")),
            None => Err(format!("option `{name}` must be a string")),
        })
        .collect()
}

/// The options both `import` and `convert` take, from the tool arguments.
fn build_options(a: &Args, keys: &[&str]) -> Vec<String> {
    let mut v = Vec::new();
    for key in keys {
        if let Some(t) = opt_s(a, key) {
            v.push(format!("--{}={t}", key.replace('_', "-")));
        }
    }
    for p in strings(a, "param") {
        v.push(format!("--param={p}"));
    }
    if flag(a, "ignore_check_errors") {
        v.push("--force".into());
    }
    v
}

pub(crate) fn import_argv(a: &Args, output: &str) -> Result<Vec<String>, String> {
    let mut v = argv(&["import"]);
    v.push(format!("--out={output}"));
    v.extend(build_options(
        a,
        &["to", "pack", "template", "model", "secrets", "secrets_from"],
    ));
    v.extend(option_argv(a)?);
    v.extend(["--".into(), req_s(a, "document")?.to_owned()]);
    Ok(v)
}

pub(crate) fn convert_argv(a: &Args, output: &str) -> Result<Vec<String>, String> {
    let mut v = argv(&["convert"]);
    v.push(format!("--out={output}"));
    v.extend(build_options(a, &["to_pack", "to", "template", "model"]));
    v.extend(option_argv(a)?);
    v.extend(["--".into(), req_s(a, "input")?.to_owned()]);
    Ok(v)
}

/// A command that builds a file: its JSON with the path written.
fn built(c: &mut Ctx, args: &[String], output: &str) -> Result<Value, String> {
    let mut v = finish(&c.cli(args), &[OK])?;
    match v.as_object_mut() {
        Some(m) => {
            m.insert("output".into(), output.into());
            Ok(v)
        }
        None => Err("the command gave no result".to_owned()),
    }
}

fn file_import(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let output = req_s(a, "output")?;
    new_output(output, flag(a, "force"))?;
    built(c, &import_argv(a, output)?, output)
}

fn convert(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let output = req_s(a, "output")?;
    new_output(output, flag(a, "force"))?;
    built(c, &convert_argv(a, output)?, output)
}

fn file_diff(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let (old, new) = (req_s(a, "old")?, req_s(a, "new")?);
    let ran = c.cli(&["diff".into(), "--".into(), old.to_owned(), new.to_owned()]);
    let mut v = finish(&ran, &[OK, FAILED])?;
    let Some(m) = v.as_object_mut() else {
        return Err(failure(&ran));
    };
    m.insert("old".into(), old.into());
    m.insert("new".into(), new.into());
    Ok(v)
}

fn file_dump(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut args = argv(&["dump"]);
    if flag(a, "decoded") {
        args.push("--decoded".into());
    }
    args.extend([
        "--".into(),
        req_s(a, "path")?.to_owned(),
        req_s(a, "region")?.to_owned(),
    ]);
    finish(&c.cli(&args), &[OK])
}

// ---- radio tools -----------------------------------------------------------------------------------------------------

fn radio_list_ports(c: &mut Ctx, _: &Args) -> Result<Value, String> {
    let ran = c.cli(&argv(&["ports", "--all"]));
    if ran.code != OK {
        return Err(failure(&ran));
    }
    let ports: Vec<Value> = ran
        .out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .map(|p| {
            json!({
                "name": p["port"],
                "class": p["class"],
                "offered": p["offered"],
                "reason": p["reason"],
                "packs": p["packs"],
            })
        })
        .collect();
    Ok(json!({ "ports": ports }))
}

pub(crate) fn read_argv(a: &Args, output: &str) -> Result<Vec<String>, String> {
    let mut v = argv(&["read"]);
    v.push(format!("--radio={}", req_s(a, "radio")?));
    v.push(format!("--model={}", req_s(a, "model")?));
    if let Some(port) = opt_s(a, "port") {
        v.push(format!("--port={port}"));
    }
    if flag(a, "force") {
        v.push("--force".into());
    }
    if let Some(mode) = read_mode_arg(a)? {
        v.push(format!("--mode={}", mode.name()));
    }
    v.push(format!("--out={output}"));
    Ok(v)
}

fn radio_identify(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut args = argv(&["identify"]);
    if let Some(radio) = opt_s(a, "radio") {
        args.push(format!("--radio={radio}"));
    }
    if let Some(port) = opt_s(a, "port") {
        args.push(format!("--port={port}"));
    }
    let ran = c.cli(&args);
    if ran.code != OK {
        return Err(failure(&ran));
    }
    let out = parse_out(&ran.out);
    let identity = out["identity"].clone();
    let radio = match (opt_s(a, "radio"), c.product.radios) {
        (Some(id), _) => id.to_owned(),
        (None, [one]) => one.id().to_owned(),
        (None, _) => String::new(),
    };
    let mut details = json!({ "radio": radio });
    if let (Some(port), Some(m)) = (opt_s(a, "port"), details.as_object_mut()) {
        m.insert("port".into(), port.into());
    }
    Ok(json!({ "identity": identity, "details": details, "events": out["events"] }))
}

/// The refusal of a run whose known identity has a required unlock slot (ADR 0040 WP-A4, SPEC G3): the MCP server takes
/// no secret in 1.0, so it cannot run the unlock. `identity` is what the run knows before it opens (the given radio and
/// model of a read, the image's identity of a write or restore); `write` is true for a write or restore run (both
/// paths). It names the radio, the model and the slot, never a value. `None` when no required slot applies.
pub(crate) fn unlock_refusal(
    c: &Ctx,
    radio: &str,
    identity: Option<rigpack_proto::Identity>,
    write: bool,
) -> Option<String> {
    let entry = c.product.radios.iter().find(|r| r.id() == radio)?;
    let identity = identity?;
    let (slot, required) = entry.unlock_slot(&identity, write)?;
    required.then(|| {
        format!(
            "the MCP server takes no secret in 1.0, and the radio {radio} model {} needs the unlock slot {slot:?} for this run; run it with the CLI (--secret-prompt, --secret-stdin or --secret-env), Python or JavaScript instead. Nothing was opened or sent.",
            identity.model
        )
    })
}

/// The `mode` argument of a read call, or the tool error of an unknown one (no port is opened then).
fn read_mode_arg(a: &Args) -> Result<Option<ReadMode>, String> {
    match opt_s(a, "mode") {
        None => Ok(None),
        Some(m) => ReadMode::parse(m).map(Some).ok_or_else(|| {
            format!(
                "mode: unknown mode {m:?}; use {}",
                ReadMode::NAMES.join(", ")
            )
        }),
    }
}

fn radio_read(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    read_mode_arg(a)?;
    // a read whose radio and model need an unlock secret is refused before any port opens or any file is made
    let (radio, model) = (req_s(a, "radio")?, req_s(a, "model")?);
    let known = c
        .product
        .radios
        .iter()
        .find(|r| r.id() == radio)
        .and_then(|r| r.expected(model));
    if let Some(m) = unlock_refusal(c, radio, known, false) {
        return Err(m);
    }
    let output = req_s(a, "output")?;
    new_output(output, flag(a, "force"))?;
    finish(&c.cli(&read_argv(a, output)?), &[OK])
}

/// A whole-number argument of a call (a JSON integer from 0 to `u32::MAX`), or the tool error of any other value.
/// A missing optional one is `None`.
fn u32_arg(a: &Args, k: &str) -> Result<Option<u32>, String> {
    match a.get(k) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .map(Some)
            .ok_or_else(|| format!("{k}: {v} is not a whole number from 0 to {}", u32::MAX)),
    }
}

/// The words of a side read after the subcommand name: `--radio`, `--model`, `--port`.
fn side_read_argv(name: &str, a: &Args) -> Result<Vec<String>, String> {
    let mut v = argv(&[name]);
    v.push(format!("--radio={}", req_s(a, "radio")?));
    v.push(format!("--model={}", req_s(a, "model")?));
    if let Some(port) = opt_s(a, "port") {
        v.push(format!("--port={port}"));
    }
    Ok(v)
}

fn radio_read_diagnostic(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let region = u32_arg(a, "region")?.ok_or("missing argument `region`")?;
    let mut v = side_read_argv("read-diagnostic", a)?;
    v.push(format!("--region={region}"));
    finish(&c.cli(&v), &[OK])
}

fn radio_read_record(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let id = u32_arg(a, "id")?.ok_or("missing argument `id`")?;
    let sub = u32_arg(a, "sub")?;
    let mut v = side_read_argv("read-record", a)?;
    v.push(format!("--id={id}"));
    if let Some(sub) = sub {
        v.push(format!("--sub={sub}"));
    }
    finish(&c.cli(&v), &[OK])
}

fn radio_files_list(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let mut v = side_read_argv("files", a)?;
    v.insert(1, "list".to_string());
    finish(&c.cli(&v), &[OK])
}

fn radio_files_export(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    let entry = u32_arg(a, "entry")?.ok_or("missing argument `entry`")?;
    let out_dir = req_s(a, "out_dir")?;
    let mut v = side_read_argv("files", a)?;
    v.insert(1, "export".to_string());
    v.push(format!("--entry={entry}"));
    v.push(format!("--out-dir={out_dir}"));
    finish(&c.cli(&v), &[OK])
}

fn radio_device_info(c: &mut Ctx, a: &Args) -> Result<Value, String> {
    if !matches!(a.get("include_private"), None | Some(Value::Bool(_))) {
        return Err("include_private: not a boolean".to_string());
    }
    let mut v = side_read_argv("device-info", a)?;
    if flag(a, "include_private") {
        v.push("--include-private".to_string());
    }
    finish(&c.cli(&v), &[OK])
}

// ---- the server ------------------------------------------------------------------------------------------------------

/// One tool call, sent from the protocol thread to the calling thread.
struct Job {
    name: String,
    args: Args,
    reply: Sender<Result<Value, String>>,
}

/// What the protocol thread knows: the listed tools and where to send the calls. No radio I/O is reachable from it.
#[derive(Clone)]
struct Server {
    tools: Arc<Vec<Tool>>,
    instructions: Arc<String>,
    name: Arc<String>,
    version: Arc<String>,
    /// The operator notice of a radio-started read, per radio id of the product.
    notices: Arc<std::collections::BTreeMap<String, String>>,
    jobs: Sender<Job>,
}

impl Server {
    /// The operator notice of a radio-started read call, `None` for any other call.
    fn notice_of(&self, arguments: Option<&Args>) -> Option<String> {
        let a = arguments?;
        if opt_s(a, "mode") != Some(ReadMode::RadioStarted.name()) {
            return None;
        }
        match opt_s(a, "radio") {
            Some(radio) => self.notices.get(radio).cloned(),
            None => None,
        }
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                self.name.as_str().to_owned(),
                self.version.as_str().to_owned(),
            ))
            .with_instructions(self.instructions.as_str().to_owned())
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, McpError> {
        Ok(ListToolsResult::with_all_items(self.tools.as_ref().clone()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, McpError> {
        if !self.tools.iter().any(|t| t.name == request.name) {
            return Err(McpError::invalid_params(
                format!("unknown tool {:?}", request.name),
                None,
            ));
        }
        // a radio-started read tells the operator to start the send before the wait begins, when the caller asked for
        // progress notifications
        if let (true, Some(token), Some(notice)) = (
            request.name == "radio_read",
            context.meta.get_progress_token(),
            self.notice_of(request.arguments.as_ref()),
        ) {
            let _ = context
                .peer
                .notify_progress(ProgressNotificationParam::new(token, 0.0).with_message(notice))
                .await;
        }
        let (reply, answer) = channel();
        let job = Job {
            name: request.name.to_string(),
            args: request.arguments.unwrap_or_default(),
            reply,
        };
        let jobs = self.jobs.clone();
        let result = tokio::task::spawn_blocking(move || {
            jobs.send(job)
                .map_err(|_| "the server is stopping".to_owned())?;
            answer
                .recv()
                .map_err(|_| "the server is stopping".to_owned())?
        })
        .await
        .unwrap_or_else(|e| Err(format!("the tool stopped: {e}")));
        Ok(CallToolResponse::Complete(match result {
            Ok(v) => CallToolResult::success(vec![ContentBlock::text(v.to_string())]),
            Err(e) => CallToolResult::error(vec![ContentBlock::text(e)]),
        }))
    }
}

// ---- byte streams as async streams -----------------------------------------------------------------------------------

#[derive(Default)]
struct Pending {
    buf: std::collections::VecDeque<u8>,
    eof: bool,
    waker: Option<Waker>,
}

/// The async side of a blocking reader: a thread reads and the poll takes what arrived.
struct StreamReader(Arc<Mutex<Pending>>);

impl StreamReader {
    fn spawn(mut input: Box<dyn Read + Send>) -> StreamReader {
        let shared = Arc::new(Mutex::new(Pending::default()));
        let worker = shared.clone();
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            loop {
                let n = match input.read(&mut chunk) {
                    Ok(0) | Err(_) => 0,
                    Ok(n) => n,
                };
                let waker = {
                    let mut p = worker.lock().unwrap_or_else(|e| e.into_inner());
                    p.buf.extend(&chunk[..n]);
                    p.eof = n == 0;
                    p.waker.take()
                };
                if let Some(w) = waker {
                    w.wake();
                }
                if n == 0 {
                    break;
                }
            }
        });
        StreamReader(shared)
    }
}

impl AsyncRead for StreamReader {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        let mut p = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if p.buf.is_empty() {
            if p.eof {
                return Poll::Ready(Ok(()));
            }
            p.waker = Some(cx.waker().clone());
            return Poll::Pending;
        }
        let n = buf.remaining().min(p.buf.len());
        let bytes: Vec<u8> = p.buf.drain(..n).collect();
        buf.put_slice(&bytes);
        Poll::Ready(Ok(()))
    }
}

/// The async side of a blocking writer: each write goes straight through and is flushed.
struct StreamWriter(Box<dyn Write + Send>);

impl AsyncWrite for StreamWriter {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        let w = &mut self.0;
        Poll::Ready(w.write(buf).and_then(|n| w.flush().map(|()| n)))
    }

    fn poll_flush(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(self.0.flush())
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(self.0.flush())
    }
}

// ---- the subcommand --------------------------------------------------------------------------------------------------

/// The flags of `mcp`: `None` for the read-only tier, or `Some(override)` for the write tier, with the optional
/// `--backup-dir` value that replaces the default backup folder.
fn tier_of(v: &Values) -> Result<Option<Option<&str>>, String> {
    let (read_only, allow, dir) = (
        v.flag("read-only"),
        v.flag("allow-write"),
        v.one("backup-dir"),
    );
    if read_only && (allow || dir.is_some()) {
        return Err("--read-only conflicts with --allow-write and --backup-dir".to_owned());
    }
    match (allow, dir) {
        (false, None) => Ok(None),
        (false, Some(_)) => Err("--backup-dir needs --allow-write".to_owned()),
        (true, d) => Ok(Some(d)),
    }
}

fn instructions(product: &Product, write: bool) -> String {
    let tier = if write {
        "This server has the write tier: radio_write_plan is a dry run that returns a single-use plan token, and \
         radio_write needs that token; a live write takes a full backup read into the server's backup folder first."
    } else {
        "This server is read-only: it has file tools, radio_list_ports, radio_identify, radio_read, radio_read_diagnostic, radio_read_record, radio_files_list, radio_files_export and radio_device_info, and no tool that writes to a radio."
    };
    format!(
        "{} {}: files of the product's radios and the radios themselves. {tier} Tools that change a document \
         write a new file and refuse to overwrite one unless force is true. Every description starts with its tier.",
        product.name, product.version
    )
}

/// The `mcp` subcommand: check the flags and the product, then serve on `streams` (the process stdin and stdout when
/// `None`). Returns the exit code; a refusal is `NOT_IMPLEMENTED` (usage) before anything is served.
pub(crate) fn command(
    product: &Product,
    values: &Values,
    io: &mut RadioIo,
    streams: Option<Streams>,
    err: &mut dyn Write,
) -> u8 {
    let tier_flags = match tier_of(values) {
        Ok(b) => b,
        Err(m) => {
            line(err, &format!("mcp: {m}"));
            return NOT_IMPLEMENTED;
        }
    };
    let tools = match table(product, tier_flags.is_some()) {
        Ok(t) => t,
        Err(m) => {
            line(err, &format!("mcp: {m}"));
            return NOT_IMPLEMENTED;
        }
    };
    // the write tier's folder is made ready once, before anything is served
    let backup = match tier_flags {
        None => None,
        Some(over) => match crate::backup_dir::prepare(io, product.name, over) {
            Ok(d) => Some(d),
            Err(m) => {
                line(err, &format!("mcp: refused: {m}"));
                return REFUSED;
            }
        },
    };
    let (input, output) = streams.unwrap_or_else(|| {
        (
            Box::new(std::io::stdin()) as Box<dyn Read + Send>,
            Box::new(std::io::stdout()) as Box<dyn Write + Send>,
        )
    });
    let tier = backup.map(WriteTier::new);
    serve(product, &tools, tier.as_ref(), io, input, output, err)
}

fn serve(
    product: &Product,
    tools: &[ToolDef],
    write: Option<&WriteTier>,
    io: &mut RadioIo,
    input: Box<dyn Read + Send>,
    output: Box<dyn Write + Send>,
    err: &mut dyn Write,
) -> u8 {
    let (jobs, queue): (Sender<Job>, Receiver<Job>) = channel();
    let server = Server {
        tools: Arc::new(listed(tools)),
        instructions: Arc::new(instructions(product, write.is_some())),
        name: Arc::new(product.name.to_owned()),
        version: Arc::new(product.version.to_owned()),
        notices: Arc::new(
            product
                .radios
                .iter()
                .map(|r| {
                    (
                        r.id().to_owned(),
                        crate::radio::radio_started_notice(&r.radio_started_hints()),
                    )
                })
                .collect(),
        ),
        jobs,
    };
    let (done, finished) = channel::<Result<(), String>>();
    let thread = std::thread::spawn(move || {
        let result = serve_protocol(server, input, output);
        let _ = done.send(result);
    });
    let mut ctx = Ctx { product, io, write };
    while let Ok(job) = queue.recv() {
        let answer = call(&mut ctx, tools, &job.name, &job.args);
        let _ = job.reply.send(answer);
    }
    let _ = thread.join();
    match finished.recv() {
        Ok(Ok(())) => OK,
        Ok(Err(e)) => {
            line(err, &format!("mcp: {e}"));
            FAILED
        }
        Err(_) => {
            line(err, "mcp: the protocol thread stopped");
            FAILED
        }
    }
}

/// Run the MCP protocol on a current-thread runtime until the input closes.
fn serve_protocol(
    server: Server,
    input: Box<dyn Read + Send>,
    output: Box<dyn Write + Send>,
) -> Result<(), String> {
    // rmcp needs a timer when the input closes
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async move {
        let running = match server
            .serve((StreamReader::spawn(input), StreamWriter(output)))
            .await
        {
            Ok(r) => r,
            // the client closed the input before it said hello: a session that ended, not a failure
            Err(e) if e.to_string().contains("connection closed") => return Ok(()),
            Err(e) => return Err(e.to_string()),
        };
        end_of_session(running.waiting().await)
    })
}

/// Map the end of the running service to a result: a join error (a panicked protocol task) is a failure.
pub(crate) fn end_of_session<T>(waited: Result<T, tokio::task::JoinError>) -> Result<(), String> {
    match waited {
        Ok(_) => Ok(()),
        Err(e) => Err(format!("the protocol task failed: {e}")),
    }
}

/// Run one tool on the calling thread.
pub(crate) fn call(
    ctx: &mut Ctx,
    tools: &[ToolDef],
    name: &str,
    args: &Args,
) -> Result<Value, String> {
    let Some(tool) = tools.iter().find(|t| t.name == name) else {
        return Err(format!("unknown tool {name:?}"));
    };
    validate(&tool.schema, args)?;
    match tool.run {
        Run::Builtin(h) => h(ctx, args),
        Run::Ext(i) => ext_read(ctx, i, &with_fixed(ctx, i, args)),
        Run::ExtWrite(i) => mcp_write::ext_plan(ctx, i, &with_fixed(ctx, i, args)),
    }
}

fn ext_read(c: &mut Ctx, idx: usize, a: &Args) -> Result<Value, String> {
    let e: &dyn Extension = c.product.extensions[idx];
    let mut args = vec![e.command().name.to_owned()];
    args.extend(ext_argv(e.command(), a));
    finish(&c.cli(&args), &[OK])
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
pub(crate) mod tests;
