//! A test extension through the entry point, and the usage refusals of the radio subcommands.

use rigpack_cli::{ArgSpec, Call, CommandSpec, Extension, RadioIo, ValueType, NOT_IMPLEMENTED};

use crate::common::{cli, files, s, Dir};

static HELLO_SPEC: CommandSpec = CommandSpec {
    name: "hello",
    help: "Say hello",
    args: &[ArgSpec::positional("name", ValueType::Text, "Who")],
    rest: false,
};

pub struct Hello;
pub static HELLO: Hello = Hello;

impl Extension for Hello {
    fn command(&self) -> &CommandSpec {
        &HELLO_SPEC
    }
    fn run(&self, call: &mut Call) -> u8 {
        let n = call.values.one("name").unwrap_or_default();
        let _ = writeln!(call.out, "hello {n} {}", call.json);
        5
    }
}

static HELLO_READ_SPEC: CommandSpec = CommandSpec {
    name: "hello-read",
    help: "Read the toypacket radio through the built-in read",
    args: &[
        ArgSpec::positional("model", ValueType::Text, "Model"),
        ArgSpec::positional("out", ValueType::Text, "Image file"),
        ArgSpec::positional("backup-dir", ValueType::Text, "Backup folder"),
    ],
    rest: false,
};

/// An extension that opens a radio (SPEC R13.14): `run_radio` hands the `RadioIo` of the run, with its interrupt
/// handle, to the built-in read, an interruptible driver entry.
pub struct HelloRead;
pub static HELLO_READ: HelloRead = HelloRead;

impl Extension for HelloRead {
    fn command(&self) -> &CommandSpec {
        &HELLO_READ_SPEC
    }
    fn run(&self, call: &mut Call) -> u8 {
        let _ = writeln!(call.err, "hello-read needs a radio");
        NOT_IMPLEMENTED
    }
    fn opens_radio(&self) -> bool {
        true
    }
    fn run_radio(&self, call: &mut Call, io: &mut RadioIo) -> u8 {
        let v = call.values;
        let args: Vec<String> = [
            "toykit",
            "read",
            "--json",
            "--radio",
            "toypacket",
            "--model",
            v.one("model").unwrap_or_default(),
            "-o",
            v.one("out").unwrap_or_default(),
            "--backup-dir",
            v.one("backup-dir").unwrap_or_default(),
        ]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
        rigpack_cli::run_with(&crate::common::PRODUCT, &args, io, call.out, call.err)
    }
}

#[test]
fn run_dispatches_to_an_extension_with_its_argument_and_the_json_flag() {
    let o = cli(&["hello", "world", "--json"]);
    assert_eq!((o.code, o.out.as_str()), (5, "hello world true\n"));
    assert_eq!(cli(&["hello", "world"]).out, "hello world false\n");
    assert_eq!(cli(&["hello"]).code, NOT_IMPLEMENTED);
}

#[test]
fn a_bad_mcp_flag_set_and_a_serial_write_without_a_port_return_2_and_touch_nothing() {
    let d = Dir::new("stubs");
    let backups = d.path("backups");
    std::fs::create_dir(&backups).unwrap();
    let fixture = &files("toyclone", &["tcimg"])[0].1;
    let out = d.path("read.bin");
    let fixture = s(fixture);
    let cases: Vec<Vec<&str>> = vec![
        vec!["read", "--port", "X", "-o", &out],
        vec!["write", &fixture, "--live", "--backup-dir", &backups],
        vec!["capture", "--port", "X"],
        vec!["mcp", "--backup-dir", &backups],
    ];
    for args in cases {
        let o = cli(&args);
        assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
        assert!(o.out.is_empty(), "{args:?}");
        assert!(!o.err.is_empty(), "{args:?}");
    }
    assert!(!d.has("read.bin"));
    assert_eq!(std::fs::read_dir(&backups).unwrap().count(), 0);
}
