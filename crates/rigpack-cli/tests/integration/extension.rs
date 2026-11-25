//! A test extension through the entry point, and the radio stubs.

use rigpack_cli::{ArgSpec, Call, CommandSpec, Extension, ValueType, NOT_IMPLEMENTED};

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

#[test]
fn run_dispatches_to_an_extension_with_its_argument_and_the_json_flag() {
    let o = cli(&["hello", "world", "--json"]);
    assert_eq!((o.code, o.out.as_str()), (5, "hello world true\n"));
    assert_eq!(cli(&["hello", "world"]).out, "hello world false\n");
    assert_eq!(cli(&["hello"]).code, NOT_IMPLEMENTED);
}

#[test]
fn identify_a_bad_mcp_flag_set_and_a_serial_write_without_a_port_return_2_and_touch_nothing() {
    let d = Dir::new("stubs");
    let backups = d.path("backups");
    std::fs::create_dir(&backups).unwrap();
    let fixture = &files("toyclone", &["tcimg"])[0].1;
    let out = d.path("read.bin");
    let fixture = s(fixture);
    let cases: Vec<Vec<&str>> = vec![
        vec!["identify", "--port", "X"],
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
