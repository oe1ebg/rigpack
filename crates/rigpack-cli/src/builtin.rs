//! The built-in subcommands, the parser and the dispatch.

use std::io::Write;

use clap::error::ErrorKind;
use clap::{Arg, ArgAction, Command};

use crate::args::{check_spec, command, values, ArgSpec, CommandSpec, ValueType};
use crate::radio::RadioIo;
use crate::util::line;
use crate::{
    capture_cmd, convert_cmd, edit_cmd, export_cmd, import_cmd, inspect, lookup_cmd, mcp, radio,
    radio_files, radio_read, radio_restore, radio_write, report, schema_cmd, Call, Extension,
    Product, NOT_IMPLEMENTED,
};

const FILE: ValueType = ValueType::Path;

static DETECT: CommandSpec = CommandSpec {
    name: "detect",
    help: "Name the format of files by their content",
    args: &[ArgSpec::positional("file", FILE, "A file").repeatable()],
    rest: false,
};

static CHECK: CommandSpec = CommandSpec {
    name: "check",
    help: "Check files against the rules of their pack",
    args: &[
        ArgSpec::positional("file", FILE, "A file or a document").repeatable(),
        ArgSpec::flag("strict", "Fail on any finding, not only on an error"),
    ],
    rest: false,
};

static INFO: CommandSpec = CommandSpec {
    name: "info",
    help: "Show the facts of a file",
    args: &[ArgSpec::positional("file", FILE, "The file")],
    rest: false,
};

static DUMP: CommandSpec = CommandSpec {
    name: "dump",
    help: "Show the bytes or the decoded fields of a region of a file",
    args: &[
        ArgSpec::positional("file", FILE, "The file"),
        ArgSpec::positional("region", ValueType::Text, "The region key or name"),
        ArgSpec::flag("decoded", "Show the decoded fields, not the bytes"),
    ],
    rest: false,
};

static DIFF: CommandSpec = CommandSpec {
    name: "diff",
    help: "Compare two files by meaning, then by bytes",
    args: &[
        ArgSpec::positional("old", FILE, "The first file"),
        ArgSpec::positional("new", FILE, "The second file"),
    ],
    rest: false,
};

static EXPORT: CommandSpec = CommandSpec {
    name: "export",
    help: "Write the document of a file",
    args: &[
        ArgSpec::positional("file", FILE, "The file"),
        ArgSpec::option("out", FILE, "Write here, not to stdout").short('o'),
        ArgSpec::option("format", ValueType::Text, "json (default) or yaml"),
        ArgSpec::flag("lossless", "Keep everything the document can express"),
        ArgSpec::option(
            "secrets",
            FILE,
            "Write the secret values of a lossless export here",
        ),
        ArgSpec::option(
            "option",
            ValueType::Text,
            "An option of the pack, NAME=VALUE",
        )
        .repeatable(),
    ],
    rest: false,
};

static IMPORT: CommandSpec = CommandSpec {
    name: "import",
    help: "Build a file from a document",
    args: &[
        ArgSpec::positional("document", FILE, "A JSON or YAML document"),
        ArgSpec::option("out", FILE, "Write the file here")
            .short('o')
            .required(),
        ArgSpec::option("to", ValueType::Text, "The format key to build"),
        ArgSpec::option("pack", ValueType::Text, "The pack id"),
        ArgSpec::option("template", FILE, "Merge the document into this file"),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "Build from the defaults of this model",
        ),
        ArgSpec::option(
            "param",
            ValueType::Text,
            "A parameter of the defaults, KEY=VALUE",
        )
        .repeatable(),
        ArgSpec::option("secrets", FILE, "The secrets document of a lossless export"),
        ArgSpec::option(
            "secrets-from",
            FILE,
            "An original file whose secrets are used",
        ),
        ArgSpec::option(
            "option",
            ValueType::Text,
            "An option of the pack, NAME=VALUE",
        )
        .repeatable(),
        ArgSpec::flag("force", "Write even when the check finds an error"),
    ],
    rest: false,
};

static CONVERT: CommandSpec = CommandSpec {
    name: "convert",
    help: "Convert a file into a file of another format or pack",
    args: &[
        ArgSpec::positional("input", FILE, "A file, or a JSON or YAML document"),
        ArgSpec::option("to-pack", ValueType::Text, "The target pack id").required(),
        ArgSpec::option("to", ValueType::Text, "The target format key").required(),
        ArgSpec::option("out", FILE, "Write the file here")
            .short('o')
            .required(),
        ArgSpec::option(
            "template",
            FILE,
            "Build over this file of the target format",
        ),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "Build over the defaults of this model",
        ),
        ArgSpec::option(
            "param",
            ValueType::Text,
            "A parameter of the defaults, KEY=VALUE",
        )
        .repeatable(),
        ArgSpec::option(
            "option",
            ValueType::Text,
            "An option of the pack, NAME=VALUE",
        )
        .repeatable(),
        ArgSpec::option(
            "rule",
            ValueType::Text,
            "The key of the conversion rule to run",
        ),
        ArgSpec::flag("force", "Write even when the check finds an error"),
    ],
    rest: false,
};

static LOOKUP: CommandSpec = CommandSpec {
    name: "lookup",
    help: "Find the dictionary entries whose key is KEY (case-insensitive)",
    args: &[
        ArgSpec::positional("key", ValueType::Text, "The key or identifier"),
        ArgSpec::option(
            "limit",
            ValueType::Integer,
            "The most entries to show (1 to 200, default 50)",
        ),
        ArgSpec::option("pack", ValueType::Text, "Only this pack"),
    ],
    rest: false,
};

static SEARCH: CommandSpec = CommandSpec {
    name: "search",
    help: "Find the dictionary entries that match every word of QUERY",
    args: &[
        ArgSpec::positional("query", ValueType::Text, "The words").repeatable(),
        ArgSpec::option(
            "limit",
            ValueType::Integer,
            "The most hits to show (1 to 200, default 50)",
        ),
        ArgSpec::option("pack", ValueType::Text, "Only this pack"),
    ],
    rest: false,
};

static DESCRIBE: CommandSpec = CommandSpec {
    name: "describe",
    help: "Say what a command key or a hex frame means in a pack, with the gate verdicts",
    args: &[
        ArgSpec::positional("pack", ValueType::Text, "The pack id"),
        ArgSpec::positional("frame", ValueType::Text, "A command key or a hex frame"),
    ],
    rest: false,
};

static SCHEMA: CommandSpec = CommandSpec {
    name: "schema",
    help: "Print the generated JSON Schema of the documents a format exports",
    args: &[
        ArgSpec::positional("format", ValueType::Text, "The format key"),
        ArgSpec::flag(
            "lossless",
            "The schema of a lossless export (default plain)",
        ),
        ArgSpec::option("pack", ValueType::Text, "The pack that owns the format"),
        ArgSpec::option("layout", ValueType::Text, "The exact schema of one layout"),
    ],
    rest: false,
};

static VALIDATE: CommandSpec = CommandSpec {
    name: "validate",
    help: "Check a JSON or YAML document against the generated schema of its format",
    args: &[
        ArgSpec::positional("file", FILE, "A JSON or YAML document"),
        ArgSpec::flag("lossless", "Validate as a lossless export (default plain)"),
        ArgSpec::option(
            "pack",
            ValueType::Text,
            "The pack (default: the document's)",
        ),
        ArgSpec::option(
            "format",
            ValueType::Text,
            "The format key (default: source.format)",
        ),
    ],
    rest: false,
};

static VERSION: CommandSpec = CommandSpec {
    name: "version",
    help: "Show the versions of the kit, its schemas and the packs",
    args: &[],
    rest: false,
};

static LINK: CommandSpec = CommandSpec {
    name: "link",
    help: "Show the serial settings of a pack",
    args: &[ArgSpec::positional("pack", ValueType::Text, "The pack id")],
    rest: false,
};

static CHANNELS: CommandSpec = CommandSpec {
    name: "channels",
    help: "Work with the channel lists of a document: `channels list|get|set|delete|add|duplicate|move|set-many`",
    args: &[
        ArgSpec::positional("action", ValueType::Text, "list, get, set, delete, add, duplicate, move or set-many"),
        ArgSpec::positional("input", FILE, "A radio file or a JSON or YAML document").optional(),
        ArgSpec::option(
            "pack",
            ValueType::Text,
            "The pack id (list, instead of INPUT)",
        ),
        ArgSpec::option(
            "template",
            FILE,
            "The original file that holds the redacted secrets of a document",
        ),
        ArgSpec::option("list", ValueType::Text, "The list name"),
        ArgSpec::option(
            "slot",
            ValueType::Text,
            "The slot (set once, delete repeatable)",
        )
        .repeatable(),
        ArgSpec::option(
            "values",
            ValueType::Text,
            "The values to set, a JSON object",
        ),
        ArgSpec::option(
            "at",
            ValueType::Text,
            "The place of the new entry (add, duplicate)",
        ),
        ArgSpec::option("to", ValueType::Text, "The new place of the entry (move)"),
        ArgSpec::option(
            "items",
            ValueType::Text,
            "The items, a JSON list of {slot, values} (set-many)",
        ),
        ArgSpec::option("out", FILE, "Write the edited document here, not to stdout").short('o'),
        ArgSpec::option("format", ValueType::Text, "json (default) or yaml"),
    ],
    rest: false,
};

static SETTINGS: CommandSpec = CommandSpec {
    name: "settings",
    help: "Work with the settings of a document: `settings get|set`",
    args: &[
        ArgSpec::positional("action", ValueType::Text, "get or set"),
        ArgSpec::positional("input", FILE, "A radio file or a JSON or YAML document"),
        ArgSpec::option(
            "template",
            FILE,
            "The original file that holds the redacted secrets of a document",
        ),
        ArgSpec::option("setting", ValueType::Text, "The setting"),
        ArgSpec::option("value", ValueType::Text, "The new value, JSON"),
        ArgSpec::option("out", FILE, "Write the edited document here, not to stdout").short('o'),
        ArgSpec::option("format", ValueType::Text, "json (default) or yaml"),
    ],
    rest: false,
};

static PORTS: CommandSpec = CommandSpec {
    name: "ports",
    help: "List the serial ports",
    args: &[ArgSpec::flag(
        "all",
        "Also list the ports that no pack offers (excluded and unclassified)",
    )],
    rest: false,
};
static IDENTIFY: CommandSpec = CommandSpec {
    name: "identify",
    help: "Ask the radio who it is (read-only: no backup, no write)",
    args: &[
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product"),
        ArgSpec::option("capture", FILE, "Record the session's frames in this file"),
        ArgSpec::option(
            "wire-log",
            FILE,
            "Write the session as a pcapng wire log, one flushed block per event (kept up to a crash)",
        ),
        ArgSpec::flag("force", "Overwrite an existing capture file"),
    ],
    rest: false,
};

static READ: CommandSpec = CommandSpec {
    name: "read",
    help: "Read the radio into a file",
    args: &[
        ArgSpec::flag(
            "secret-prompt",
            "Take this run's secret from one line typed at the terminal, not shown (needs a terminal). One secret source per run: --secret-prompt, --secret-stdin or --secret-env; there is no value option, no default variable and no file",
        ),
        ArgSpec::flag(
            "secret-stdin",
            "Take this run's secret from standard input up to its end (one trailing line end is removed)",
        ),
        ArgSpec::option(
            "secret-env",
            ValueType::Text,
            "Take this run's secret from the environment variable NAME (only that variable is read)",
        ),
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product").required(),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "The model code the radio is expected to be",
        )
        .required(),
        ArgSpec::option("out", FILE, "Write the image here")
            .short('o')
            .required(),
        ArgSpec::option(
            "backup-dir",
            FILE,
            "Save the radio's backup here (default: the product's backup folder in the user's data folder)",
        ),
        ArgSpec::option(
            "mode",
            ValueType::Text,
            "How the read runs: plan (default), radio-started, grown, prepared or prepared-announced",
        ),
        ArgSpec::flag("force", "Overwrite an existing image or capture file"),
        ArgSpec::option("capture", FILE, "Record the session's frames in this file"),
        ArgSpec::option(
            "wire-log",
            FILE,
            "Write the session as a pcapng wire log, one flushed block per event (kept up to a crash)",
        ),
        ArgSpec::flag("progress", "Show the progress on stderr"),
    ],
    rest: false,
};

static READ_DIAGNOSTIC: CommandSpec = CommandSpec {
    name: "read-diagnostic",
    help: "Read a numbered diagnostic region of the radio and save the blob in the backup folder",
    args: &[
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product").required(),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "The model code the radio is expected to be",
        )
        .required(),
        ArgSpec::option(
            "region",
            ValueType::Text,
            "The diagnostic region number (a whole number from 0)",
        )
        .required(),
        ArgSpec::option(
            "backup-dir",
            FILE,
            "Save the blob here (default: the product's backup folder in the user's data folder)",
        ),
    ],
    rest: false,
};

static FILES: CommandSpec = CommandSpec {
    name: "files",
    help: "Read-only file management of the radio: `files list|export` (delete and write are refused; the session is read-only)",
    args: &[
        ArgSpec::positional("action", ValueType::Text, "list or export (delete and write are refused)"),
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product").required(),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "The model code the radio is expected to be",
        )
        .required(),
        ArgSpec::option(
            "entry",
            ValueType::Text,
            "The index of the file in the list (export; a whole number from 0)",
        ),
        ArgSpec::option(
            "out-dir",
            FILE,
            "The existing folder the exported file is stored in, under its name (export)",
        ),
    ],
    rest: false,
};

static READ_RECORD: CommandSpec = CommandSpec {
    name: "read-record",
    help: "Read one binary record of the radio by id and sub-selector (nothing is saved)",
    args: &[
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product").required(),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "The model code the radio is expected to be",
        )
        .required(),
        ArgSpec::option(
            "id",
            ValueType::Text,
            "The record id (a whole number from 0)",
        )
        .required(),
        ArgSpec::option(
            "sub",
            ValueType::Text,
            "The sub-selector (a whole number from 0, default 0)",
        ),
    ],
    rest: false,
};

static DEVICE_INFO: CommandSpec = CommandSpec {
    name: "device-info",
    help: "Read the device-info entries of the radio (private entries are left out unless --include-private)",
    args: &[
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product").required(),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "The model code the radio is expected to be",
        )
        .required(),
        ArgSpec::flag(
            "include-private",
            "Also show the private entries (they stay placeholder bytes in every capture and wire log)",
        ),
        ArgSpec::option(
            "wire-log",
            FILE,
            "Write the session as a pcapng wire log, one flushed block per event (private bytes are placeholders)",
        ),
        ArgSpec::flag("force", "Overwrite an existing wire log"),
    ],
    rest: false,
};

static WRITE: CommandSpec = CommandSpec {
    name: "write",
    help: "Write a file to the radio (a dry run unless --live)",
    args: &[
        ArgSpec::flag(
            "secret-prompt",
            "Take this run's secret from one line typed at the terminal, not shown (needs a terminal). One secret source per run: --secret-prompt, --secret-stdin or --secret-env; there is no value option, no default variable and no file",
        ),
        ArgSpec::flag(
            "secret-stdin",
            "Take this run's secret from standard input up to its end (one trailing line end is removed)",
        ),
        ArgSpec::option(
            "secret-env",
            ValueType::Text,
            "Take this run's secret from the environment variable NAME (only that variable is read)",
        ),
        ArgSpec::positional("file", FILE, "The image to write"),
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product"),
        ArgSpec::flag("live", "Write to the radio (the backup goes into the default backup folder unless --backup-dir names one)"),
        ArgSpec::option(
            "backup-dir",
            FILE,
            "Save the radio's backup here instead of the default backup folder (needs --live)",
        ),
        ArgSpec::flag("all-blocks", "Write every block, not only the changed ones"),
        ArgSpec::flag(
            "confirm-variant",
            "Confirm, for this write only, that the radio is a declared variant of the image's model (the dry run lists them)",
        ),
        ArgSpec::flag(
            "allow-unverified",
            "Allow, for this run only, a model that is listed but not verified (a model the pack does not list, and a model whose declared allowance is false, stay refused)",
        ),
        ArgSpec::flag(
            "clone",
            "Write as a clone, for this run only: the pack's radio-owned parts of the write kind clone are taken from the radio as well (a pack without them refuses the flag)",
        ),
        ArgSpec::flag(
            "allow-secret-change",
            "Allow, for this run only, an image whose secret bytes differ from the radio's (without it such a write ends with secret-differs after the privileged backup read, before the backup is saved and before any write frame)",
        ),
        ArgSpec::option(
            "expected-plan",
            ValueType::Text,
            "The plan_digest of the dry run you confirmed (64 lower-case hex characters): a live write whose own plan has another digest ends with plan-differs before any line opens; a dry run ignores it",
        ),
        ArgSpec::option(
            "operator-value",
            ValueType::Text,
            "An operator value for this write only, KEY=VALUE (a decimal unsigned integer), for a pack that declares the slot; the dry run lists the slots. Nothing is remembered for a later run",
        )
        .repeatable(),
        ArgSpec::option(
            "host-name",
            ValueType::Text,
            "The host name a live write lays into the image where the pack declares one (a value only; never truncated)",
        ),
        ArgSpec::option(
            "adapter-address",
            ValueType::Text,
            "The adapter address as hex digits, for a live write of a pack that declares one (a value only)",
        ),
        ArgSpec::flag("progress", "Show the progress on stderr"),
        ArgSpec::option("capture", FILE, "Record the session's frames in this file"),
        ArgSpec::option(
            "wire-log",
            FILE,
            "Write the session as a pcapng wire log, one flushed block per event (kept up to a crash)",
        ),
        ArgSpec::flag("force-capture", "Overwrite an existing capture file"),
    ],
    rest: false,
};

static RESTORE: CommandSpec = CommandSpec {
    name: "restore",
    help: "Restore a backup file to the radio: the image write, the wait for the restart and the live sets (a dry run unless --live)",
    args: &[
        ArgSpec::positional("file", FILE, "The backup file: a radio-read container or a raw image"),
        ArgSpec::option("port", ValueType::Text, "The serial port (never picked for a restore)"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product"),
        ArgSpec::option(
            "set",
            ValueType::Text,
            "A live item to set after the restart, KEY=VALUE (VALUE as JSON, else text)",
        )
        .repeatable(),
        ArgSpec::flag("live", "Restore to the radio (the backup goes into the default backup folder unless --backup-dir names one)"),
        ArgSpec::option(
            "backup-dir",
            FILE,
            "Save the radio's backup here instead of the default backup folder (needs --live)",
        ),
        ArgSpec::flag(
            "allow-unverified",
            "Allow, for this run only, a model that is listed but not verified (a model the pack does not list, and a model whose declared allowance is false, stay refused)",
        ),
        ArgSpec::option(
            "operator-value",
            ValueType::Text,
            "An operator value for this restore only, KEY=VALUE (a decimal unsigned integer), for a pack that declares the slot; the dry run lists the slots. Nothing is remembered for a later run",
        )
        .repeatable(),
        ArgSpec::option(
            "host-name",
            ValueType::Text,
            "The host name a live restore lays into the image where the pack declares one (a value only; never truncated)",
        ),
        ArgSpec::option(
            "adapter-address",
            ValueType::Text,
            "The adapter address as hex digits, for a live restore of a pack that declares one (a value only)",
        ),
        ArgSpec::flag("progress", "Show the progress on stderr"),
        ArgSpec::option("capture", FILE, "Record the session's frames in this file"),
        ArgSpec::option(
            "wire-log",
            FILE,
            "Write the session as a pcapng wire log, one flushed block per event (kept up to a crash)",
        ),
        ArgSpec::flag("force-capture", "Overwrite an existing capture file"),
    ],
    rest: false,
};

static REPORT: CommandSpec = CommandSpec {
    name: "report",
    help: "Write one support report file for the developer of a pack, from a radio file or from one read-only session with a radio (no frame bytes, secrets, private device-info values, message texts or decoded values)",
    args: &[
        ArgSpec::flag(
            "secret-prompt",
            "Take this run's secret from one line typed at the terminal, not shown (needs a terminal). One secret source per run: --secret-prompt, --secret-stdin or --secret-env; there is no value option, no default variable and no file",
        ),
        ArgSpec::flag(
            "secret-stdin",
            "Take this run's secret from standard input up to its end (one trailing line end is removed)",
        ),
        ArgSpec::option(
            "secret-env",
            ValueType::Text,
            "Take this run's secret from the environment variable NAME (only that variable is read)",
        ),
        ArgSpec::positional("file", FILE, "A radio file to report on (instead of --radio)").optional(),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product: report on one read-only session with the radio"),
        ArgSpec::option("port", ValueType::Text, "The serial port (a serial radio)"),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "The model code the radio is expected to be (default: the radio is asked first)",
        ),
        ArgSpec::option(
            "backup-dir",
            FILE,
            "Save the radio's backup here (default: the product's backup folder in the user's data folder)",
        ),
        ArgSpec::option("out", FILE, "Write the report here")
            .short('o')
            .required(),
        ArgSpec::flag("force", "Overwrite an existing report file"),
    ],
    rest: false,
};

static CAPTURE: CommandSpec = CommandSpec {
    name: "capture",
    help: "Work with a capture: `capture decode FILE` lists the host frames of a debug capture with the gate verdicts; `capture import FILE` analyses a foreign capture offline, or turns a pcapng wire log into a recorded session; `capture export FILE --out OUT` writes a recorded session or a capture as pcapng",
    args: &[
        ArgSpec::positional("action", ValueType::Text, "decode, import or export"),
        ArgSpec::positional("file", FILE, "A debug capture file or a recorded session"),
        ArgSpec::option("radio", ValueType::Text, "The radio id of the product"),
        ArgSpec::option(
            "target",
            FILE,
            "An image: also show the write-path verdicts for its identity",
        ),
        ArgSpec::option(
            "model",
            ValueType::Text,
            "import: the model code the radio is expected to be (the identity of the replay)",
        ),
        ArgSpec::option(
            "expect",
            FILE,
            "import: the image the read should rebuild (its identity is the one of the replay)",
        ),
        ArgSpec::option(
            "out",
            FILE,
            "export: the pcapng file to write; import of a pcapng: the recorded session file (default: stdout)",
        )
        .short('o'),
        ArgSpec::flag("force", "Overwrite an existing --out file"),
    ],
    rest: false,
};
static MCP: CommandSpec = CommandSpec {
    name: "mcp",
    help: "Serve MCP on stdin and stdout: read-only by default, `--allow-write` adds the write tier",
    args: &[
        ArgSpec::flag("read-only", "Serve the read-only tier (the default)"),
        ArgSpec::flag("allow-write", "Add the write tier"),
        ArgSpec::option(
            "backup-dir",
            FILE,
            "Store the write tier's backups here instead of the default backup folder (needs --allow-write)",
        ),
    ],
    rest: false,
};

/// The built-in subcommands, in the order of `--help`.
static BUILTINS: [&CommandSpec; 29] = [
    &DETECT,
    &CHECK,
    &INFO,
    &DUMP,
    &DIFF,
    &EXPORT,
    &IMPORT,
    &CONVERT,
    &SCHEMA,
    &VALIDATE,
    &LOOKUP,
    &SEARCH,
    &DESCRIBE,
    &VERSION,
    &LINK,
    &CHANNELS,
    &SETTINGS,
    &PORTS,
    &IDENTIFY,
    &READ,
    &READ_DIAGNOSTIC,
    &READ_RECORD,
    &FILES,
    &DEVICE_INFO,
    &WRITE,
    &RESTORE,
    &REPORT,
    &CAPTURE,
    &MCP,
];

/// The reason the product's extensions cannot be used, if so.
fn refuse(product: &Product) -> Option<String> {
    let mut names: Vec<&str> = BUILTINS.iter().map(|c| c.name).collect();
    for e in product.extensions {
        let c = e.command();
        if names.contains(&c.name) {
            return Some(format!(
                "the extension {:?} clashes with a subcommand of the same name",
                c.name
            ));
        }
        if let Err(m) = check_spec(c) {
            return Some(m);
        }
        names.push(c.name);
    }
    None
}

fn parser(product: &Product) -> Command {
    let mut cmd = Command::new(product.name)
        .bin_name(product.name)
        .version(product.version)
        .about(product.about)
        .subcommand_required(true)
        .arg_required_else_help(false)
        .arg(
            Arg::new("json")
                .long("json")
                .global(true)
                .action(ArgAction::SetTrue)
                .help("Print the result as JSON"),
        );
    for c in BUILTINS {
        cmd = cmd.subcommand(command(c));
    }
    for e in product.extensions {
        cmd = cmd.subcommand(command(e.command()));
    }
    cmd
}

pub(crate) fn run(
    product: &Product,
    args: &[String],
    io: &mut RadioIo,
    out: &mut dyn Write,
    err: &mut dyn Write,
    streams: Option<mcp::Streams>,
) -> u8 {
    if let Some(msg) = refuse(product) {
        line(err, &format!("{}: {msg}", product.name));
        return NOT_IMPLEMENTED;
    }
    if let Some(text) = crate::secret::value_option(args) {
        line(err, text);
        return NOT_IMPLEMENTED;
    }
    let matches = match parser(product).try_get_matches_from(args) {
        Ok(m) => m,
        Err(e) => {
            let text = e.render().to_string();
            return match e.kind() {
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion => {
                    let _ = write!(out, "{text}");
                    crate::OK
                }
                _ => {
                    let _ = write!(err, "{text}");
                    NOT_IMPLEMENTED
                }
            };
        }
    };
    let Some((name, sub)) = matches.subcommand() else {
        line(err, "no subcommand");
        return NOT_IMPLEMENTED;
    };
    if name == "mcp" {
        let vals = values(&MCP, sub);
        return mcp::command(product, &vals, io, streams, err);
    }
    let ext: Option<&dyn Extension> = product
        .extensions
        .iter()
        .copied()
        .find(|e| e.command().name == name);
    let spec: &CommandSpec = match ext {
        Some(e) => e.command(),
        None => BUILTINS
            .iter()
            .copied()
            .find(|c| c.name == name)
            .unwrap_or(&INFO),
    };
    let vals = values(spec, sub);
    let mut call = Call {
        kit: product.kit,
        json: sub.get_flag("json"),
        values: &vals,
        out,
        err,
    };
    if let Some(e) = ext {
        return if e.opens_radio() {
            e.run_radio(&mut call, io)
        } else {
            e.run(&mut call)
        };
    }
    match name {
        "detect" => inspect::detect(&mut call),
        "check" => inspect::check(&mut call),
        "info" => inspect::info(&mut call),
        "dump" => inspect::dump(&mut call),
        "diff" => inspect::diff(&mut call),
        "export" => export_cmd::export(&mut call),
        "import" => import_cmd::import(&mut call),
        "schema" => schema_cmd::schema(&mut call),
        "validate" => schema_cmd::validate(&mut call),
        "lookup" => lookup_cmd::lookup_key(&mut call, product),
        "search" => lookup_cmd::search(&mut call, product),
        "describe" => lookup_cmd::describe(&mut call, product),
        "version" => lookup_cmd::version(&mut call, product),
        "link" => lookup_cmd::link(&mut call, product),
        "channels" => edit_cmd::channels(&mut call),
        "settings" => edit_cmd::settings(&mut call),
        "ports" => radio::ports(&mut call, io),
        "identify" => radio::identify(&mut call, io, product.radios),
        "read" => radio::read(&mut call, io, product.name, product.radios),
        "read-diagnostic" => {
            radio_read::read_diagnostic(&mut call, io, product.name, product.radios)
        }
        "read-record" => radio_read::read_record(&mut call, io, product.radios),
        "files" => radio_files::files(&mut call, io, product.radios),
        "device-info" => radio_read::device_info(&mut call, io, product.radios),
        "write" => radio_write::write(&mut call, io, product.name, product.radios),
        "restore" => radio_restore::restore(&mut call, io, product.name, product.radios),
        "report" => report::report(&mut call, io, product.name, product.radios),
        "capture" => capture_cmd::capture(&mut call, product.radios),
        _ => convert_cmd::convert(&mut call),
    }
}
