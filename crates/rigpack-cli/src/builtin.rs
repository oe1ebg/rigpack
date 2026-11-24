//! The built-in subcommands, the parser and the dispatch.

use std::io::Write;

use clap::error::ErrorKind;
use clap::{Arg, ArgAction, Command};

use crate::args::{check_spec, command, values, ArgSpec, CommandSpec, ValueType};
use crate::util::line;
use crate::{
    convert_cmd, export_cmd, import_cmd, inspect, Call, Extension, Product, NOT_IMPLEMENTED,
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
        ArgSpec::flag("force", "Write even when the check finds an error"),
    ],
    rest: false,
};

const fn stub(name: &'static str, help: &'static str) -> CommandSpec {
    CommandSpec {
        name,
        help,
        args: &[],
        rest: true,
    }
}

static PORTS: CommandSpec = stub("ports", "List the serial ports (not implemented yet)");
static IDENTIFY: CommandSpec = stub(
    "identify",
    "Identify the radio on a port (not implemented yet)",
);
static READ: CommandSpec = stub("read", "Read the radio into a file (not implemented yet)");
static WRITE: CommandSpec = stub("write", "Write a file to the radio (not implemented yet)");
static CAPTURE: CommandSpec = stub("capture", "Capture a debug session (not implemented yet)");
static MCP: CommandSpec = stub("mcp", "Serve the MCP shell (not implemented yet)");

/// The built-in subcommands, in the order of `--help`.
static BUILTINS: [&CommandSpec; 14] = [
    &DETECT, &CHECK, &INFO, &DUMP, &DIFF, &EXPORT, &IMPORT, &CONVERT, &PORTS, &IDENTIFY, &READ,
    &WRITE, &CAPTURE, &MCP,
];

const STUBS: [&str; 6] = ["ports", "identify", "read", "write", "capture", "mcp"];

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
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> u8 {
    if let Some(msg) = refuse(product) {
        line(err, &format!("{}: {msg}", product.name));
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
    if STUBS.contains(&name) {
        line(err, &format!("{name} is not implemented yet"));
        return NOT_IMPLEMENTED;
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
        return e.run(&mut call);
    }
    match name {
        "detect" => inspect::detect(&mut call),
        "check" => inspect::check(&mut call),
        "info" => inspect::info(&mut call),
        "dump" => inspect::dump(&mut call),
        "diff" => inspect::diff(&mut call),
        "export" => export_cmd::export(&mut call),
        "import" => import_cmd::import(&mut call),
        _ => convert_cmd::convert(&mut call),
    }
}
