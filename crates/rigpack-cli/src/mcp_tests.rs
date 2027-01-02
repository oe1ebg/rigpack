//! Unit tests of the MCP shell (SPEC R14, R16): the flags, the tool tables, the schemas, the arguments, the command
//! lines the tools build and the extension tools. Nothing here opens a radio (one test reads one synthetic fixture of `conformance/`): the
//! `RadioIo` counts what is asked of it.

use std::cell::Cell;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use rigpack_codec::Kit;
use rigpack_io::{Clock, FakeOpener};
use rigpack_pack_toyclone::TOYCLONE;

use super::*;
use crate::{
    mcp_with, ArgSpec, Call, CommandSpec, Extension, McpFixed, McpTier, Product, ValueType,
};

static KIT: Kit = Kit::new(&[&TOYCLONE]);

pub(crate) static WSPEC: CommandSpec = CommandSpec {
    name: "wtool",
    help: "A write tool.",
    args: &[
        ArgSpec::positional("file", ValueType::Path, "input file"),
        ArgSpec::option("count", ValueType::Integer, "a number"),
        ArgSpec::option("tag", ValueType::Text, "tags").repeatable(),
        ArgSpec::flag("loud", "a switch"),
        ArgSpec::flag("live", "live"),
        ArgSpec::option("backup-dir", ValueType::Path, "backups"),
    ],
    rest: false,
};
static RSPEC: CommandSpec = CommandSpec {
    name: "rtool",
    help: "A read-only tool.",
    args: &[ArgSpec::positional("word", ValueType::Text, "a word").required()],
    rest: false,
};
static HIDDEN: CommandSpec = CommandSpec {
    name: "hidden",
    help: "Not offered.",
    args: &[],
    rest: false,
};
static CLASH: CommandSpec = CommandSpec {
    name: "file_info",
    help: "Clashes.",
    args: &[],
    rest: false,
};
static BADNAME: CommandSpec = CommandSpec {
    name: "bad.name",
    help: "Bad.",
    args: &[],
    rest: false,
};
static NOLIVE: CommandSpec = CommandSpec {
    name: "nolive",
    help: "No live.",
    args: &[ArgSpec::flag("live", "live")],
    rest: false,
};
static ROLIVE: CommandSpec = CommandSpec {
    name: "rolive",
    help: "Read-only with live.",
    args: &[
        ArgSpec::flag("live", "live"),
        ArgSpec::option("backup-dir", ValueType::Path, "d"),
    ],
    rest: false,
};

/// An extension that counts its runs and prints what it was given.
pub(crate) struct Ext {
    pub spec: &'static CommandSpec,
    pub tier: Option<McpTier>,
    pub fixed: &'static [(&'static str, McpFixed)],
    pub runs: AtomicUsize,
    pub live_runs: AtomicUsize,
}

impl Ext {
    pub(crate) const fn new(spec: &'static CommandSpec, tier: Option<McpTier>) -> Ext {
        Ext::fixing(spec, tier, &[])
    }
    pub(crate) const fn fixing(
        spec: &'static CommandSpec,
        tier: Option<McpTier>,
        fixed: &'static [(&'static str, McpFixed)],
    ) -> Ext {
        Ext {
            spec,
            tier,
            fixed,
            runs: AtomicUsize::new(0),
            live_runs: AtomicUsize::new(0),
        }
    }
}

impl Extension for Ext {
    fn command(&self) -> &CommandSpec {
        self.spec
    }
    fn run(&self, call: &mut Call) -> u8 {
        self.runs.fetch_add(1, Ordering::SeqCst);
        let live = call.values.flag("live");
        if live {
            self.live_runs.fetch_add(1, Ordering::SeqCst);
        }
        let _ = writeln!(
            call.out,
            "{}",
            json!({
                "live": live,
                "backup_dir": call.values.one("backup-dir"),
                "file": call.values.one("file"),
                "count": call.values.one("count"),
                "tags": call.values.many("tag"),
                "loud": call.values.flag("loud"),
            })
        );
        if call.values.one("count") == Some("99") {
            let _ = writeln!(call.err, "the tool refused");
            return 4;
        }
        0
    }
    fn mcp_tier(&self) -> Option<McpTier> {
        self.tier
    }
    fn mcp_fixed(&self) -> Vec<(&'static str, McpFixed)> {
        self.fixed.to_vec()
    }
}

/// The tests that count the runs of `W_EXT` hold this lock.
pub(crate) static EXT_LOCK: Mutex<()> = Mutex::new(());
pub(crate) static W_EXT: Ext = Ext::new(&WSPEC, Some(McpTier::Write));
static R_EXT: Ext = Ext::new(&RSPEC, Some(McpTier::ReadOnly));
static H_EXT: Ext = Ext::new(&HIDDEN, None);
static CLASH_EXT: Ext = Ext::new(&CLASH, Some(McpTier::ReadOnly));
static BAD_EXT: Ext = Ext::new(&BADNAME, Some(McpTier::ReadOnly));
static NOLIVE_EXT: Ext = Ext::new(&NOLIVE, Some(McpTier::Write));
static ROLIVE_EXT: Ext = Ext::new(&ROLIVE, Some(McpTier::ReadOnly));

const BASE: Product = Product {
    name: "toykit",
    version: "1.2.3",
    about: "A test product",
    kit: &KIT,
    extensions: &[],
    radios: &[],
};
pub(crate) static PLAIN: Product = BASE;
pub(crate) static WITH_EXT: Product = Product {
    extensions: &[&W_EXT, &R_EXT, &H_EXT],
    ..BASE
};
static P_CLASH: Product = Product {
    extensions: &[&CLASH_EXT],
    ..BASE
};
static P_BAD: Product = Product {
    extensions: &[&BAD_EXT],
    ..BASE
};
static P_NOLIVE: Product = Product {
    extensions: &[&NOLIVE_EXT],
    ..BASE
};
static P_ROLIVE: Product = Product {
    extensions: &[&ROLIVE_EXT],
    ..BASE
};

static FSPEC: CommandSpec = CommandSpec {
    name: "ftool",
    help: "A read-only tool with fixed arguments.",
    args: &[
        ArgSpec::positional("file", ValueType::Text, "input"),
        ArgSpec::option("count", ValueType::Integer, "a number").required(),
        ArgSpec::option("tag", ValueType::Text, "tags").repeatable(),
        ArgSpec::flag("loud", "a switch"),
    ],
    rest: false,
};
static FWSPEC: CommandSpec = CommandSpec {
    name: "fwtool",
    help: "A write tool with fixed arguments.",
    args: &[
        ArgSpec::positional("file", ValueType::Path, "input file"),
        ArgSpec::option("count", ValueType::Integer, "a number"),
        ArgSpec::flag("loud", "a switch"),
        ArgSpec::flag("live", "live"),
        ArgSpec::option("backup-dir", ValueType::Path, "backups"),
    ],
    rest: false,
};
pub(crate) static F_EXT: Ext = Ext::fixing(
    &FSPEC,
    Some(McpTier::ReadOnly),
    &[
        ("loud", McpFixed::Flag(true)),
        ("count", McpFixed::Text("7")),
        ("tag", McpFixed::Texts(&["x", "y"])),
    ],
);
pub(crate) static FW_EXT: Ext = Ext::fixing(
    &FWSPEC,
    Some(McpTier::Write),
    &[
        ("loud", McpFixed::Flag(true)),
        ("count", McpFixed::Text("7")),
    ],
);
pub(crate) static P_FIXED: Product = Product {
    extensions: &[&F_EXT, &FW_EXT],
    ..BASE
};

/// Used only by the test that counts runs: no other test runs this instance, so the count cannot race.
static COUNT_EXT: Ext = Ext::fixing(
    &FSPEC,
    Some(McpTier::ReadOnly),
    &[
        ("loud", McpFixed::Flag(true)),
        ("count", McpFixed::Text("7")),
        ("tag", McpFixed::Texts(&["x", "y"])),
    ],
);
static P_COUNT: Product = Product {
    extensions: &[&COUNT_EXT],
    ..BASE
};

static GSPEC: CommandSpec = CommandSpec {
    name: "gtool",
    help: "A tool whose flag is fixed to false.",
    args: &[
        ArgSpec::positional("file", ValueType::Text, "input"),
        ArgSpec::flag("loud", "a switch"),
    ],
    rest: false,
};
static PSPEC: CommandSpec = CommandSpec {
    name: "ptool",
    help: "A tool whose positional argument is fixed.",
    args: &[
        ArgSpec::positional("file", ValueType::Text, "input").required(),
        ArgSpec::flag("loud", "a switch"),
    ],
    rest: false,
};
static FALSE_EXT: Ext = Ext::fixing(
    &GSPEC,
    Some(McpTier::ReadOnly),
    &[("loud", McpFixed::Flag(false))],
);
static POS_EXT: Ext = Ext::fixing(
    &PSPEC,
    Some(McpTier::ReadOnly),
    &[("file", McpFixed::Text("fixed.txt"))],
);
static P_FALSE: Product = Product {
    extensions: &[&FALSE_EXT],
    ..BASE
};
static P_POS: Product = Product {
    extensions: &[&POS_EXT],
    ..BASE
};

const LIVE_FIXED: &[(&str, McpFixed)] = &[("live", McpFixed::Flag(true))];
const DIR_FIXED: &[(&str, McpFixed)] = &[("backup-dir", McpFixed::Text("d"))];
const UNKNOWN_FIXED: &[(&str, McpFixed)] = &[("nope", McpFixed::Flag(true))];
const TWICE_FIXED: &[(&str, McpFixed)] = &[
    ("loud", McpFixed::Flag(true)),
    ("loud", McpFixed::Flag(false)),
];
const FLAG_TEXT: &[(&str, McpFixed)] = &[("loud", McpFixed::Text("yes"))];
const LIST_ON_SINGLE: &[(&str, McpFixed)] = &[("count", McpFixed::Texts(&["1"]))];
const TEXT_ON_LIST: &[(&str, McpFixed)] = &[("tag", McpFixed::Text("a"))];

static BAD_LIVE: Ext = Ext::fixing(&FWSPEC, Some(McpTier::Write), LIVE_FIXED);
static BAD_DIR: Ext = Ext::fixing(&FWSPEC, Some(McpTier::Write), DIR_FIXED);
static BAD_UNKNOWN: Ext = Ext::fixing(&FSPEC, Some(McpTier::ReadOnly), UNKNOWN_FIXED);
static BAD_TWICE: Ext = Ext::fixing(&FSPEC, Some(McpTier::ReadOnly), TWICE_FIXED);
static BAD_FLAG_TEXT: Ext = Ext::fixing(&FSPEC, Some(McpTier::ReadOnly), FLAG_TEXT);
static BAD_LIST: Ext = Ext::fixing(&FSPEC, Some(McpTier::ReadOnly), LIST_ON_SINGLE);
static BAD_TEXT: Ext = Ext::fixing(&FSPEC, Some(McpTier::ReadOnly), TEXT_ON_LIST);
static P_BAD_LIVE: Product = Product {
    extensions: &[&BAD_LIVE],
    ..BASE
};
static P_BAD_DIR: Product = Product {
    extensions: &[&BAD_DIR],
    ..BASE
};
static P_BAD_UNKNOWN: Product = Product {
    extensions: &[&BAD_UNKNOWN],
    ..BASE
};
static P_BAD_TWICE: Product = Product {
    extensions: &[&BAD_TWICE],
    ..BASE
};
static P_BAD_FLAG_TEXT: Product = Product {
    extensions: &[&BAD_FLAG_TEXT],
    ..BASE
};
static P_BAD_LIST: Product = Product {
    extensions: &[&BAD_LIST],
    ..BASE
};
static P_BAD_TEXT: Product = Product {
    extensions: &[&BAD_TEXT],
    ..BASE
};

#[test]
fn a_fixed_argument_is_left_out_of_the_schema_and_its_value_reaches_the_extension() {
    let ro = table(&P_COUNT, false).unwrap();
    let t = ro.iter().find(|t| t.name == "ftool").unwrap();
    let p = t.schema["properties"].as_object().unwrap();
    assert_eq!(p.keys().map(String::as_str).collect::<Vec<_>>(), ["file"]);
    assert_eq!(t.schema["required"], json!(["file"]));
    assert_eq!(t.schema["additionalProperties"], false);
    let (c, mut io) = Counted::new();
    let mut ctx = Ctx {
        product: &P_COUNT,
        io: &mut io,
        write: None,
    };
    let runs0 = COUNT_EXT.runs.load(Ordering::SeqCst);
    let v = call(&mut ctx, &ro, "ftool", &args(json!({"file": "f"}))).unwrap();
    assert_eq!(v["loud"], true);
    assert_eq!(v["count"], "7");
    assert_eq!(v["tags"], json!(["x", "y"]));
    assert_eq!(v["file"], "f");
    assert_eq!(COUNT_EXT.runs.load(Ordering::SeqCst), runs0 + 1);
    // a call that names a fixed argument is refused before the extension runs
    for name in ["loud", "count", "tag"] {
        let e = call(&mut ctx, &ro, "ftool", &args(json!({ (name): true }))).unwrap_err();
        assert!(e.contains("unknown argument"), "{e}");
    }
    assert_eq!(COUNT_EXT.runs.load(Ordering::SeqCst), runs0 + 1);
    assert_eq!(c.opens.get(), 0);
}

#[test]
fn a_flag_fixed_to_false_is_left_out_of_the_schema_and_reaches_the_extension_as_false() {
    let ro = table(&P_FALSE, false).unwrap();
    let t = ro.iter().find(|t| t.name == "gtool").unwrap();
    let p = t.schema["properties"].as_object().unwrap();
    assert_eq!(p.keys().map(String::as_str).collect::<Vec<_>>(), ["file"]);
    assert_eq!(t.schema["additionalProperties"], false);
    let (_c, mut io) = Counted::new();
    let mut ctx = Ctx {
        product: &P_FALSE,
        io: &mut io,
        write: None,
    };
    let v = call(&mut ctx, &ro, "gtool", &args(json!({"file": "f"}))).unwrap();
    assert_eq!(v["loud"], false);
    assert_eq!(v["file"], "f");
    let e = call(&mut ctx, &ro, "gtool", &args(json!({"loud": false}))).unwrap_err();
    assert!(e.contains("unknown argument"), "{e}");
}

#[test]
fn a_positional_argument_fixed_to_a_text_is_left_out_of_the_schema_and_reaches_the_extension() {
    let ro = table(&P_POS, false).unwrap();
    let t = ro.iter().find(|t| t.name == "ptool").unwrap();
    let p = t.schema["properties"].as_object().unwrap();
    assert_eq!(p.keys().map(String::as_str).collect::<Vec<_>>(), ["loud"]);
    assert!(!t.schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .any(|r| r == "file"));
    assert_eq!(t.schema["additionalProperties"], false);
    let (_c, mut io) = Counted::new();
    let mut ctx = Ctx {
        product: &P_POS,
        io: &mut io,
        write: None,
    };
    let v = call(&mut ctx, &ro, "ptool", &args(json!({}))).unwrap();
    assert_eq!(v["file"], "fixed.txt");
    let e = call(&mut ctx, &ro, "ptool", &args(json!({"file": "other"}))).unwrap_err();
    assert!(e.contains("unknown argument"), "{e}");
}

#[test]
fn the_fixed_arguments_do_not_change_the_command_line() {
    fn go(rest: &[&str]) -> (u8, String, String) {
        let mut full = vec!["toykit".to_owned()];
        full.extend(rest.iter().map(|s| (*s).to_owned()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::run(&P_FIXED, &full, &mut out, &mut err);
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }
    let (code, out, _) = go(&["ftool", "--count=3", "f"]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(
        (v["loud"].clone(), v["count"].clone()),
        (json!(false), json!("3"))
    );
    let (code, out, _) = go(&["ftool", "--count=3", "--loud", "f"]);
    assert_eq!(code, 0);
    let v: Value = serde_json::from_str(out.trim()).unwrap();
    assert_eq!(v["loud"], true);
    let (_, help, err) = go(&["ftool", "--help"]);
    let help = format!("{help}{err}");
    assert!(
        help.contains("--loud") && help.contains("--count") && help.contains("--tag"),
        "{help}"
    );
}

#[test]
fn an_extension_without_fixed_arguments_keeps_its_schema() {
    let rw = table(&WITH_EXT, true).unwrap();
    let w = rw.iter().find(|t| t.name == "wtool").unwrap();
    assert_eq!(
        w.schema,
        json!({
            "type": "object",
            "properties": {
                "file": {"type": "string", "description": "input file"},
                "count": {"type": "integer", "description": "a number"},
                "tag": {"type": "array", "items": {"type": "string"}, "description": "tags"},
                "loud": {"type": "boolean", "description": "a switch"},
            },
            "required": ["file"],
            "additionalProperties": false,
        })
    );
    assert!(W_EXT.mcp_fixed().is_empty());
}

#[test]
fn a_product_that_breaks_the_fixed_argument_rules_does_not_serve() {
    for (product, tool, what) in [
        (&P_BAD_LIVE, "fwtool", "live"),
        (&P_BAD_DIR, "fwtool", "backup-dir"),
        (&P_BAD_UNKNOWN, "ftool", "not an argument"),
        (&P_BAD_TWICE, "ftool", "more than once"),
        (&P_BAD_FLAG_TEXT, "ftool", "wrong form"),
        (&P_BAD_LIST, "ftool", "wrong form"),
        (&P_BAD_TEXT, "ftool", "wrong form"),
    ] {
        let (code, err, touched) = mcp(product, &[]);
        assert_eq!(code, 2, "{what}");
        assert!(err.contains(tool) && err.contains(what), "{what}: {err}");
        assert_eq!(touched, 0);
    }
}

struct NoClock;
impl Clock for NoClock {
    fn sleep(&mut self, _ms: u64) {}
}

/// A `RadioIo` that opens only fakes with no script, and counts every request made of it.
pub(crate) struct Counted {
    pub opens: Rc<Cell<usize>>,
    pub listed: Rc<Cell<usize>>,
}

impl Counted {
    pub(crate) fn new() -> (Counted, RadioIo) {
        let c = Counted {
            opens: Rc::default(),
            listed: Rc::default(),
        };
        let (opens, listed) = (c.opens.clone(), c.listed.clone());
        let io = RadioIo {
            list_ports: Box::new(move || {
                listed.set(listed.get() + 1);
                Ok(vec![
                    json!({"name": "PORT1", "usb_vendor": "f00d", "usb_product": "beef"}),
                    json!({"name": "PORT2", "usb_vendor": "F00D", "usb_product": "BEEF"}),
                    json!({"name": "PORT3"}),
                ])
            }),
            stream: Box::new(move |_, _, _| {
                opens.set(opens.get() + 1);
                Box::new(FakeOpener::new(Vec::new()))
            }),
            packet: None,
            clock: Box::new(NoClock),
            progress_out: None,
            progress_terminal: false,
            data_base: Box::new(|| {
                Err("no data folder in this test; name a folder with --backup-dir".to_owned())
            }),
            sources: Box::new(|h, a| rigpack_io::sources::fixed().with_host(h, a)),
            interrupt: None,
            secrets: crate::SecretIo::none(),
        };
        (c, io)
    }
}

/// A temporary directory, removed at the end.
pub(crate) struct Tmp(pub PathBuf);

impl Tmp {
    pub(crate) fn new(name: &str) -> Tmp {
        let p = std::env::temp_dir().join(format!("rigpack-mcp-ut-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
    pub(crate) fn path(&self, name: &str) -> String {
        self.0.join(name).display().to_string()
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn args(v: Value) -> Args {
    v.as_object().unwrap().clone()
}

fn names(tools: &[ToolDef]) -> Vec<&str> {
    tools.iter().map(|t| t.name.as_str()).collect()
}

// ---- the flags ---------------------------------------------------------------------------------------------------------

/// A writer two owners can see.
#[derive(Clone, Default)]
pub(crate) struct Shared(pub Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Run `mcp` with `flags` on an input that is closed at once. Returns the code, stderr and what was opened.
fn mcp(product: &Product, flags: &[&str]) -> (u8, String, usize) {
    let (counts, mut io) = Counted::new();
    let mut argv = vec!["toykit".to_owned(), "mcp".to_owned()];
    argv.extend(flags.iter().map(|s| (*s).to_owned()));
    let mut err = Vec::new();
    let code = mcp_with(
        product,
        &argv,
        &mut io,
        Box::new(std::io::empty()),
        Box::new(Shared::default()),
        &mut err,
    );
    (
        code,
        String::from_utf8(err).unwrap(),
        counts.opens.get() + counts.listed.get(),
    )
}

#[cfg(unix)]
#[test]
fn scratch_directory_is_0700_distinct_and_removed_on_drop() {
    use std::os::unix::fs::PermissionsExt;
    let a = Scratch::new().unwrap();
    let b = Scratch::new().unwrap();
    let (pa, pb) = (PathBuf::from(a.file("")), PathBuf::from(b.file("")));
    assert_ne!(pa, pb);
    assert!(pa.is_dir() && pb.is_dir());
    let mode = std::fs::metadata(&pa).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    drop(a);
    assert!(!pa.exists());
    assert!(pb.exists());
    drop(b);
    assert!(!pb.exists());
}

#[test]
fn bad_flag_sets_return_2_with_the_reason_and_serve_nothing() {
    let dir = Tmp::new("flags");
    let file = dir.path("a-file");
    std::fs::write(&file, b"x").unwrap();
    let d = dir.0.display().to_string();
    let cases: Vec<(Vec<&str>, &str)> = vec![
        (vec!["--backup-dir", &d], "--backup-dir needs --allow-write"),
        (
            vec!["--read-only", "--allow-write", "--backup-dir", &d],
            "conflicts",
        ),
        (vec!["--read-only", "--backup-dir", &d], "conflicts"),
        (vec!["--allow-operate"], "--allow-operate"),
    ];
    for (flags, why) in cases {
        let (code, err, touched) = mcp(&PLAIN, &flags);
        assert_eq!(code, 2, "{flags:?}");
        assert!(err.contains(why), "{flags:?}: {err}");
        assert_eq!(touched, 0, "{flags:?}");
    }
}

#[test]
fn a_write_tier_folder_that_cannot_be_used_exits_4_and_serves_nothing() {
    let dir = Tmp::new("folders");
    let file = dir.path("a-file");
    std::fs::write(&file, b"x").unwrap();
    // no data folder is known to this io, so the default folder fails; a file is no folder
    for flags in [
        vec!["--allow-write"],
        vec!["--allow-write", "--backup-dir", &file],
    ] {
        let (code, err, touched) = mcp(&PLAIN, &flags);
        assert_eq!(code, 4, "{flags:?}");
        assert!(err.contains("--backup-dir"), "{flags:?}: {err}");
        assert_eq!(touched, 0, "{flags:?}");
    }
    // a named folder that does not exist yet is created
    let new = dir.path("new");
    let (code, err, _) = mcp(&PLAIN, &["--allow-write", "--backup-dir", &new]);
    assert_eq!(code, 0, "{err}");
    assert!(std::path::Path::new(&new).is_dir());
}

#[test]
fn the_tiers_serve_and_end_with_the_input() {
    let dir = Tmp::new("serve");
    let d = dir.0.display().to_string();
    for flags in [
        vec![],
        vec!["--read-only"],
        vec!["--allow-write", "--backup-dir", &d],
    ] {
        let (code, err, touched) = mcp(&PLAIN, &flags);
        assert_eq!((code, touched), (0, 0), "{flags:?}: {err}");
    }
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 0);
}

#[test]
fn product_configurations_that_clash_or_break_the_declaration_are_refused() {
    for (product, why) in [
        (&P_CLASH, "clashes"),
        (&P_BAD, "must use only"),
        (&P_NOLIVE, "must declare the flag `live`"),
        (&P_ROLIVE, "must not declare"),
    ] {
        let (code, err, touched) = mcp(product, &[]);
        assert_eq!(code, 2, "{why}");
        assert!(err.contains(why), "{why}: {err}");
        assert_eq!(touched, 0);
    }
}

// ---- the tool tables ---------------------------------------------------------------------------------------------------

const READ_ONLY: [&str; 35] = [
    "file_detect",
    "file_check",
    "file_info",
    "file_export",
    "file_import",
    "file_diff",
    "file_dump",
    "file_schema",
    "file_validate",
    "convert",
    "capture_export",
    "capture_import",
    "lookup_key",
    "lookup_search",
    "lookup_command",
    "lookup_version",
    "lookup_link",
    "doc_channel_lists",
    "doc_channels_get",
    "doc_channels_set",
    "doc_channels_delete",
    "doc_channels_add",
    "doc_channels_duplicate",
    "doc_channels_move",
    "doc_channels_set_many",
    "doc_settings_get",
    "doc_settings_set",
    "radio_list_ports",
    "radio_identify",
    "radio_read",
    "radio_read_diagnostic",
    "radio_read_record",
    "radio_files_list",
    "radio_files_export",
    "radio_device_info",
];

#[test]
fn the_tables_hold_exactly_the_tools_of_their_tier() {
    let ro = table(&PLAIN, false).unwrap();
    assert_eq!(names(&ro), READ_ONLY);
    let rw = table(&PLAIN, true).unwrap();
    let mut want = READ_ONLY.to_vec();
    want.extend([
        "radio_write_plan",
        "radio_write",
        "radio_restore_plan",
        "radio_restore",
    ]);
    assert_eq!(names(&rw), want);
    for gone in [
        "spec_version",
        "dict_lookup",
        "dict_search",
        "command_describe",
        "channels_get",
        "settings_get",
        "channels_set",
        "channels_delete",
        "settings_set",
        "radio_get_setting",
        "radio_get_channel",
        "radio_set_setting",
    ] {
        assert!(!names(&rw).contains(&gone), "{gone}");
    }
}

#[test]
fn extension_tools_are_listed_by_their_tier() {
    let ro = table(&WITH_EXT, false).unwrap();
    assert!(names(&ro).contains(&"rtool"));
    assert!(!names(&ro).contains(&"wtool") && !names(&ro).contains(&"hidden"));
    let rw = table(&WITH_EXT, true).unwrap();
    assert!(names(&rw).contains(&"rtool") && names(&rw).contains(&"wtool"));
    assert!(!names(&rw).contains(&"hidden"));
}

#[test]
fn every_schema_is_closed_and_every_description_starts_with_its_tier() {
    for t in table(&WITH_EXT, true).unwrap() {
        assert_eq!(t.schema["type"], "object", "{}", t.name);
        assert_eq!(t.schema["additionalProperties"], false, "{}", t.name);
        let listed = listed(std::slice::from_ref(&t));
        let text = listed[0].description.as_deref().unwrap_or_default();
        assert!(
            text.starts_with(&format!("[{}] ", t.tier)),
            "{}: {text}",
            t.name
        );
        assert!(
            t.tier.starts_with("read-only") || t.tier.starts_with("write"),
            "{}",
            t.name
        );
    }
}

#[test]
fn an_extension_schema_has_one_property_per_argument_and_marks_the_required_ones() {
    let rw = table(&WITH_EXT, true).unwrap();
    let w = rw.iter().find(|t| t.name == "wtool").unwrap();
    let p = w.schema["properties"].as_object().unwrap();
    let mut keys: Vec<&str> = p.keys().map(String::as_str).collect();
    keys.sort_unstable();
    assert_eq!(keys, ["count", "file", "loud", "tag"]);
    assert_eq!(p["count"]["type"], "integer");
    assert_eq!(p["tag"]["type"], "array");
    assert_eq!(p["loud"]["type"], "boolean");
    assert_eq!(w.schema["required"], json!(["file"]));
    let r = rw.iter().find(|t| t.name == "rtool").unwrap();
    assert_eq!(r.schema["required"], json!(["word"]));
    // the read-only schema has every argument of its command
    let ro = ext_schema(&WSPEC, false, &[]);
    assert!(ro["properties"].get("live").is_some() && ro["properties"].get("backup-dir").is_some());
}

// ---- the arguments -----------------------------------------------------------------------------------------------------

#[test]
fn arguments_are_checked_against_the_schema_before_anything_runs() {
    let schema = props(
        vec![
            ("path", st("p")),
            ("flag", bo("f")),
            ("n", json!({"type": "integer"})),
            (
                "items",
                json!({"type": "array", "items": {"type": "string"}}),
            ),
            ("any", json!({"description": "no type"})),
        ],
        &["path"],
    );
    let ok = |v: Value| validate(&schema, &args(v));
    assert!(ok(json!({"path": "x", "flag": true, "n": 3, "items": ["a"], "any": 1})).is_ok());
    assert!(ok(json!({"path": "x", "extra": 1}))
        .unwrap_err()
        .contains("unknown argument `extra`"));
    assert!(ok(json!({}))
        .unwrap_err()
        .contains("missing argument `path`"));
    assert!(ok(json!({"path": 1})).unwrap_err().contains("type string"));
    assert!(ok(json!({"path": "x", "n": "3"}))
        .unwrap_err()
        .contains("type integer"));
    assert!(ok(json!({"path": "x", "items": [1]}))
        .unwrap_err()
        .contains("list of string"));
    let none = props(vec![], &[]);
    assert!(validate(&none, &args(json!({"a": 1})))
        .unwrap_err()
        .contains("none"));
    assert!(type_ok(&json!({}), "object") && type_ok(&json!(1), "unknown-type"));
}

#[test]
fn a_call_with_a_bad_argument_runs_no_command() {
    let (c, mut io) = Counted::new();
    let tools = table(&WITH_EXT, false).unwrap();
    let mut ctx = Ctx {
        product: &WITH_EXT,
        io: &mut io,
        write: None,
    };
    let e = call(
        &mut ctx,
        &tools,
        "file_detect",
        &args(json!({"path": "p", "x": 1})),
    );
    assert!(e.unwrap_err().contains("unknown argument"));
    let e = call(&mut ctx, &tools, "file_detect", &args(json!({})));
    assert!(e.unwrap_err().contains("missing argument"));
    let e = call(
        &mut ctx,
        &tools,
        "radio_write",
        &args(json!({"token": "t"})),
    );
    assert!(e.unwrap_err().contains("unknown tool"));
    assert_eq!(R_EXT.runs.load(Ordering::SeqCst), 0);
    assert_eq!(c.opens.get() + c.listed.get(), 0);
}

#[test]
fn the_helpers_read_their_arguments() {
    let a = args(json!({"s": "x", "b": true, "l": ["a", 1, "b"]}));
    assert_eq!(opt_s(&a, "s"), Some("x"));
    assert_eq!(opt_s(&a, "none"), None);
    assert_eq!(req_s(&a, "s"), Ok("x"));
    assert!(req_s(&a, "none").unwrap_err().contains("missing argument"));
    assert!(flag(&a, "b") && !flag(&a, "s") && !flag(&a, "none"));
    assert_eq!(strings(&a, "l"), ["a", "b"]);
    assert!(strings(&a, "none").is_empty());
}

// ---- the command lines -------------------------------------------------------------------------------------------------

#[test]
fn a_value_that_starts_with_a_dash_stays_a_value() {
    let dash = "--live";
    assert_eq!(detect_argv(dash), ["detect", "--", "--live"]);
    assert_eq!(
        check_argv(dash, true),
        ["check", "--strict", "--", "--live"]
    );
    let a = args(json!({"path": dash, "format": "yaml", "lossless": true}));
    assert_eq!(
        export_argv(&a, Some("--out2")).unwrap(),
        [
            "export",
            "--format=yaml",
            "--lossless",
            "--out=--out2",
            "--",
            "--live"
        ]
    );
    assert_eq!(
        export_argv(&a, None).unwrap(),
        ["export", "--format=yaml", "--lossless", "--", "--live"]
    );
    let bad = args(json!({"path": "p", "format": "toml"}));
    assert!(export_argv(&bad, Some("o"))
        .unwrap_err()
        .contains("json or yaml"));
    let i = args(
        json!({"document": dash, "to": "--x", "pack": "p", "template": "t", "model": "m",
        "param": ["a=1", "b=2"], "ignore_check_errors": true}),
    );
    assert_eq!(
        import_argv(&i, "o").unwrap(),
        [
            "import",
            "--out=o",
            "--to=--x",
            "--pack=p",
            "--template=t",
            "--model=m",
            "--param=a=1",
            "--param=b=2",
            "--force",
            "--",
            "--live"
        ]
    );
    let v = args(json!({"input": dash, "to_pack": "tp", "to": "tf"}));
    assert_eq!(
        convert_argv(&v, "o").unwrap(),
        [
            "convert",
            "--out=o",
            "--to-pack=tp",
            "--to=tf",
            "--",
            "--live"
        ]
    );
    let r = args(json!({"radio": "r", "model": "m", "port": "--p", "force": true}));
    assert_eq!(
        read_argv(&r, "o").unwrap(),
        [
            "read",
            "--radio=r",
            "--model=m",
            "--port=--p",
            "--force",
            "--out=o"
        ]
    );
    assert!(read_argv(&args(json!({"model": "m"})), "o").is_err());
}

#[test]
fn extension_arguments_become_options_and_positionals_after_the_dashes() {
    let a = args(json!({"file": "--f", "count": 3, "tag": ["a", "b"], "loud": true}));
    assert_eq!(
        ext_argv(&WSPEC, &a),
        ["--count=3", "--tag=a", "--tag=b", "--loud", "--", "--f"]
    );
    assert!(ext_argv(&WSPEC, &args(json!({"loud": false}))).is_empty());
    assert_eq!(value_text(&json!(5)), "5");
}

#[test]
fn only_existing_files_named_by_path_values_are_hashed() {
    let dir = Tmp::new("hash");
    let f = dir.path("in.bin");
    std::fs::write(&f, b"abc").unwrap();
    let a = args(json!({"file": f, "count": 1, "tag": ["x"], "loud": true}));
    let hashes = path_hashes(&WSPEC, &a).unwrap();
    assert_eq!(hashes.len(), 1);
    assert_eq!(hashes[0].1, crate::mcp_write::sha256_hex(b"abc"));
    assert_eq!(
        hashes[0].1,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let none = args(json!({"file": dir.path("missing")}));
    assert!(path_hashes(&WSPEC, &none).unwrap().is_empty());
    let list = ArgSpec::positional("f", ValueType::Path, "files").repeatable();
    static LIST: CommandSpec = CommandSpec {
        name: "l",
        help: "",
        args: &[ArgSpec::positional("f", ValueType::Path, "files").repeatable()],
        rest: false,
    };
    assert!(list.repeatable);
    let many = args(json!({"f": [f, dir.path("none")]}));
    assert_eq!(path_hashes(&LIST, &many).unwrap().len(), 1);
}

// ---- results and errors ------------------------------------------------------------------------------------------------

fn ran(code: u8, out: &str, err: &str) -> Ran {
    Ran {
        code,
        out: out.to_owned(),
        err: err.to_owned(),
    }
}

#[test]
fn a_failed_command_is_a_tool_error_with_its_own_words() {
    assert_eq!(
        failure(&ran(4, r#"{"message":"refused","reason":"gate"}"#, "")),
        "refused (reason: gate)"
    );
    assert_eq!(failure(&ran(4, r#"{"message":"refused"}"#, "")), "refused");
    assert_eq!(failure(&ran(1, "", "bad file\n")), "bad file");
    assert_eq!(failure(&ran(1, "plain", "")), "plain");
    assert!(failure(&ran(7, "", "")).contains("exit code 7"));
    assert_eq!(finish(&ran(1, "", "x"), &[0]).unwrap_err(), "x");
    assert_eq!(finish(&ran(0, "null", "boom"), &[0]).unwrap_err(), "boom");
    assert_eq!(finish(&ran(0, "", "boom"), &[0]).unwrap_err(), "boom");
    let v = finish(&ran(0, r#"{"a":1}"#, "warn"), &[0]).unwrap();
    assert_eq!(v["stderr"], "warn");
    assert_eq!(parse_out("{\"a\":1}\n{\"a\":2}")[1]["a"], 2);
    assert_eq!(parse_out("text"), json!("text"));
    assert_eq!(parse_out(" "), Value::Null);
}

#[test]
fn an_output_path_is_new_or_forced_and_never_a_directory() {
    let dir = Tmp::new("out");
    let f = dir.path("exists");
    std::fs::write(&f, b"old").unwrap();
    assert!(new_output(&f, false)
        .unwrap_err()
        .contains("exists already"));
    assert!(new_output(&f, true).is_ok());
    assert!(new_output(&dir.path("fresh"), false).is_ok());
    let d = dir.0.display().to_string();
    assert!(new_output(&d, true).unwrap_err().contains("is a directory"));
    let (_c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    for (tool, a) in [
        ("file_export", json!({"path": "p", "output": f})),
        ("file_import", json!({"document": "d", "output": f})),
        (
            "convert",
            json!({"input": "i", "to_pack": "a", "to": "b", "output": f}),
        ),
        (
            "radio_read",
            json!({"radio": "r", "model": "m", "output": f}),
        ),
    ] {
        let e = call(&mut ctx, &tools, tool, &args(a)).unwrap_err();
        assert!(e.contains("exists already"), "{tool}: {e}");
        assert_eq!(std::fs::read(&f).unwrap(), b"old");
    }
    let e = call(
        &mut ctx,
        &tools,
        "file_export",
        &args(json!({"path": "p", "output": d, "force": true})),
    );
    assert!(e.unwrap_err().contains("is a directory"));
}

#[test]
fn an_unreadable_file_is_the_commands_diagnostic() {
    let (_c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    for (tool, a) in [
        ("file_detect", json!({"path": "/nonexistent/file"})),
        ("file_check", json!({"path": "/nonexistent/file"})),
        ("file_info", json!({"path": "/nonexistent/file"})),
        (
            "file_dump",
            json!({"path": "/nonexistent/file", "region": "r"}),
        ),
        (
            "file_diff",
            json!({"old": "/nonexistent/a", "new": "/nonexistent/b"}),
        ),
        ("file_export", json!({"path": "/nonexistent/file"})),
    ] {
        let e = call(&mut ctx, &tools, tool, &args(a)).unwrap_err();
        assert!(e.contains("/nonexistent/"), "{tool}: {e}");
    }
}

#[test]
fn the_port_list_comes_from_the_lent_io() {
    let (c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    let v = call(&mut ctx, &tools, "radio_list_ports", &args(json!({}))).unwrap();
    let ports = v["ports"].as_array().unwrap();
    assert_eq!(ports.len(), 3);
    assert_eq!(ports[0]["name"], "PORT1");
    assert_eq!(ports[0]["class"], "programming");
    assert_eq!(ports[0]["offered"], true);
    assert_eq!(ports[0]["packs"], json!(["toyclone"]));
    assert_eq!(ports[2]["class"], "unclassified");
    assert_eq!(ports[2]["offered"], false);
    assert!(!v.to_string().contains("f00d") && !v.to_string().contains("beef"));
    assert_eq!(c.listed.get(), 1);
    assert_eq!(c.opens.get(), 0);
}

#[test]
fn radio_identify_with_an_unknown_radio_or_no_radio_is_a_tool_error_and_opens_nothing() {
    let (c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    for a in [json!({"radio": "nope"}), json!({}), json!({"port": "P"})] {
        assert!(call(&mut ctx, &tools, "radio_identify", &args(a)).is_err());
    }
    assert_eq!(c.opens.get(), 0);
}

#[test]
fn a_radio_the_product_does_not_declare_is_a_tool_error_and_opens_nothing() {
    let (c, mut io) = Counted::new();
    let dir = Tmp::new("read");
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    let a = args(json!({"radio": "nope", "model": "m", "output": dir.path("img")}));
    assert!(call(&mut ctx, &tools, "radio_read", &a).is_err());
    assert_eq!(c.opens.get(), 0);
    assert!(!dir.0.join("img").exists());
}

#[test]
fn the_read_tool_lists_an_optional_mode_enum_in_the_read_only_tier() {
    let tools = table(&PLAIN, false).unwrap();
    let t = tools.iter().find(|t| t.name == "radio_read").unwrap();
    assert!(t.tier.starts_with("read-only"));
    assert_eq!(
        t.schema["properties"]["mode"]["enum"],
        json!([
            "plan",
            "radio-started",
            "grown",
            "prepared",
            "prepared-announced"
        ])
    );
    let required: Vec<&str> = t.schema["required"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(!required.contains(&"mode"));
}

#[test]
fn the_side_read_tools_are_read_only_radio_tools_with_closed_numeric_inputs() {
    for allow_write in [false, true] {
        let tools = table(&PLAIN, allow_write).unwrap();
        for (name, number, extra) in [
            ("radio_read_diagnostic", "region", None),
            ("radio_read_record", "id", Some("sub")),
        ] {
            let t = tools.iter().find(|t| t.name == name).unwrap();
            assert!(t.tier.starts_with("read-only"), "{name}");
            assert_eq!(t.schema["properties"][number]["type"], "integer", "{name}");
            let required: Vec<&str> = t.schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            assert_eq!(required, ["radio", "model", number], "{name}");
            if let Some(e) = extra {
                assert_eq!(t.schema["properties"][e]["type"], "integer", "{name}");
            }
            // no backup folder and no live flag can be asked for
            assert!(t.schema["properties"]["backup_dir"].is_null(), "{name}");
            assert!(t.schema["properties"]["live"].is_null(), "{name}");
        }
    }
}

#[test]
fn the_files_tools_are_read_only_radio_tools_and_no_tool_changes_a_radio_file() {
    for allow_write in [false, true] {
        let tools = table(&PLAIN, allow_write).unwrap();
        for (name, required) in [
            ("radio_files_list", vec!["radio", "model"]),
            (
                "radio_files_export",
                vec!["radio", "model", "entry", "out_dir"],
            ),
        ] {
            let t = tools.iter().find(|t| t.name == name).unwrap();
            assert!(t.tier.starts_with("read-only"), "{name}");
            let want: Vec<&str> = t.schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(Value::as_str)
                .collect();
            assert_eq!(want, required, "{name}");
            assert!(t.schema["properties"]["live"].is_null(), "{name}");
            assert!(t.schema["properties"]["backup_dir"].is_null(), "{name}");
        }
        assert!(tools.iter().all(|t| !(t.name.contains("files")
            && (t.name.contains("delete") || t.name.contains("write")))));
    }
    let (c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    let a = args(json!({"radio": "r", "model": "m", "entry": "1", "out_dir": "d"}));
    assert!(call(&mut ctx, &tools, "radio_files_export", &a)
        .unwrap_err()
        .contains("entry"));
    let a = args(json!({"radio": "r", "model": "m", "out_dir": "d"}));
    assert!(call(&mut ctx, &tools, "radio_files_export", &a).is_err());
    assert_eq!(c.opens.get(), 0);
}

#[test]
fn a_bad_region_id_or_sub_is_a_tool_error_and_opens_nothing() {
    let (c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    for bad in [json!("1"), json!(-1), json!(1.5), json!(4_294_967_296_u64)] {
        let a = args(json!({"radio": "r", "model": "m", "region": bad}));
        let e = call(&mut ctx, &tools, "radio_read_diagnostic", &a).unwrap_err();
        assert!(e.contains("region"), "{e}");
        let a = args(json!({"radio": "r", "model": "m", "id": bad}));
        let e = call(&mut ctx, &tools, "radio_read_record", &a).unwrap_err();
        assert!(e.contains("id"), "{e}");
        let a = args(json!({"radio": "r", "model": "m", "id": 1, "sub": bad}));
        let e = call(&mut ctx, &tools, "radio_read_record", &a).unwrap_err();
        assert!(e.contains("sub"), "{e}");
    }
    let a = args(json!({"radio": "r", "model": "m"}));
    assert!(call(&mut ctx, &tools, "radio_read_diagnostic", &a).is_err());
    assert!(call(&mut ctx, &tools, "radio_read_record", &a).is_err());
    assert_eq!(c.opens.get(), 0);
}

#[test]
fn an_unknown_read_mode_is_a_tool_error_and_opens_nothing() {
    let (c, mut io) = Counted::new();
    let dir = Tmp::new("mode");
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    let a = args(json!({"radio": "r", "model": "m", "output": dir.path("img"), "mode": "other"}));
    let e = call(&mut ctx, &tools, "radio_read", &a).unwrap_err();
    assert!(e.contains("mode"), "{e}");
    assert_eq!(c.opens.get(), 0);
    assert!(!dir.0.join("img").exists());
}

#[test]
fn a_read_mode_becomes_the_mode_option_of_the_read_command() {
    let a = args(json!({"radio": "r", "model": "m", "mode": "radio-started"}));
    let v = read_argv(&a, "out").unwrap();
    assert!(v.contains(&"--mode=radio-started".to_string()));
    let a = args(json!({"radio": "r", "model": "m"}));
    assert!(!read_argv(&a, "out")
        .unwrap()
        .iter()
        .any(|x| x.starts_with("--mode=")));
}

#[test]
fn the_instructions_name_the_product_and_the_tier() {
    let ro = instructions(&PLAIN, false);
    let rw = instructions(&PLAIN, true);
    assert!(ro.contains("toykit 1.2.3") && ro.contains("read-only"));
    assert!(rw.contains("write tier") && rw.contains("plan token"));
}

// ---- a session over byte streams ---------------------------------------------------------------------------------------

struct ChanRead {
    rx: Receiver<Vec<u8>>,
    cur: Vec<u8>,
    pos: usize,
}

impl Read for ChanRead {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.pos < self.cur.len() {
                let n = buf.len().min(self.cur.len() - self.pos);
                buf[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
                self.pos += n;
                return Ok(n);
            }
            match self.rx.recv() {
                Ok(v) => {
                    self.cur = v;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
    }
}

/// The client side of a session: sends requests and waits for their answers.
pub(crate) struct Client {
    tx: Sender<Vec<u8>>,
    out: Shared,
    seen: usize,
    id: u64,
}

impl Client {
    fn send(&mut self, v: &Value) {
        let mut b = v.to_string().into_bytes();
        b.push(b'\n');
        self.tx.send(b).unwrap();
    }

    pub(crate) fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let end = Instant::now() + Duration::from_secs(30);
        loop {
            let text = String::from_utf8(self.out.0.lock().unwrap().clone()).unwrap();
            for l in text.lines().skip(self.seen) {
                self.seen += 1;
                let v: Value = serde_json::from_str(l).unwrap();
                if v["id"] == id {
                    return v;
                }
            }
            assert!(Instant::now() < end, "no answer to {method}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

/// Serve `mcp` with `flags` on the calling thread while `script` drives the client on another.
pub(crate) fn session(
    product: &Product,
    flags: &[&str],
    io: &mut RadioIo,
    script: impl FnOnce(&mut Client) + Send + 'static,
) -> u8 {
    let (tx, rx) = channel();
    let out = Shared::default();
    let mut client = Client {
        tx,
        out: out.clone(),
        seen: 0,
        id: 0,
    };
    let thread = std::thread::spawn(move || {
        client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}),
        );
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        script(&mut client);
    });
    let mut argv = vec!["toykit".to_owned(), "mcp".to_owned()];
    argv.extend(flags.iter().map(|s| (*s).to_owned()));
    let input = ChanRead {
        rx,
        cur: Vec::new(),
        pos: 0,
    };
    let code = mcp_with(
        product,
        &argv,
        io,
        Box::new(input),
        Box::new(out),
        &mut Vec::new(),
    );
    thread.join().unwrap();
    code
}

#[test]
fn a_session_lists_the_tools_and_ends_with_the_input() {
    let (_c, mut io) = Counted::new();
    let code = session(&WITH_EXT, &[], &mut io, |c| {
        let init = c.request("tools/list", json!({}));
        let tools = init["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "file_detect"));
        assert!(!tools.iter().any(|t| t["name"] == "radio_write"));
        let ports = c.request(
            "tools/call",
            json!({"name": "radio_list_ports", "arguments": {}}),
        );
        assert_eq!(ports["result"]["isError"], false);
        let bad = c.request(
            "tools/call",
            json!({"name": "radio_write", "arguments": {"token": "x"}}),
        );
        assert!(bad["error"].is_object(), "{bad}");
        let e = c.request(
            "tools/call",
            json!({"name": "file_detect", "arguments": {"path": "/nonexistent/f"}}),
        );
        assert_eq!(e["result"]["isError"], true);
    });
    assert_eq!(code, 0);
}

// ---- an extension that opens a radio gets no interrupt handle over MCP (SPEC R13.14) ------------------------------------

static MRADIO_SPEC: CommandSpec = CommandSpec {
    name: "mradio",
    help: "Opens a radio.",
    args: &[],
    rest: false,
};
/// 0: not run, 1: run through `run_radio` without a handle, 2: with a handle, 3: run through `run`.
static MRADIO_SEEN: AtomicUsize = AtomicUsize::new(0);

struct MRadio;
impl Extension for MRadio {
    fn command(&self) -> &CommandSpec {
        &MRADIO_SPEC
    }
    fn run(&self, _call: &mut Call) -> u8 {
        MRADIO_SEEN.store(3, Ordering::SeqCst);
        0
    }
    fn mcp_tier(&self) -> Option<McpTier> {
        Some(McpTier::ReadOnly)
    }
    fn opens_radio(&self) -> bool {
        true
    }
    fn run_radio(&self, _call: &mut Call, io: &mut RadioIo) -> u8 {
        MRADIO_SEEN.store(if io.interrupt.is_some() { 2 } else { 1 }, Ordering::SeqCst);
        0
    }
}
static MRADIO_EXT: MRadio = MRadio;
static P_MRADIO: Product = Product {
    extensions: &[&MRADIO_EXT],
    ..BASE
};

#[test]
fn an_extension_that_opens_a_radio_runs_through_run_radio_without_a_handle_over_mcp() {
    let _g = EXT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    MRADIO_SEEN.store(0, Ordering::SeqCst);
    let (_c, mut io) = Counted::new();
    let tools = table(&P_MRADIO, false).unwrap();
    let mut ctx = Ctx {
        product: &P_MRADIO,
        io: &mut io,
        write: None,
    };
    call(&mut ctx, &tools, "mradio", &args(json!({}))).unwrap();
    assert_eq!(MRADIO_SEEN.load(Ordering::SeqCst), 1);
    // the same through an in-process MCP session
    MRADIO_SEEN.store(0, Ordering::SeqCst);
    let (_c, mut io) = Counted::new();
    let code = session(&P_MRADIO, &[], &mut io, |c| {
        let r = c.request("tools/call", json!({"name": "mradio", "arguments": {}}));
        assert_eq!(r["result"]["isError"], false, "{r}");
    });
    assert_eq!(code, 0);
    assert_eq!(MRADIO_SEEN.load(Ordering::SeqCst), 1);
}

// ---- keyed masking (ADR 0033 WP5): the doc tools build with the operating system's seed source ----------------------

static MASKED_KIT: Kit = Kit::new(&[&TOYCLONE, &rigpack_pack_toypacket::TOYPACKET]);
static MASKED: Product = Product {
    kit: &MASKED_KIT,
    ..BASE
};

fn masked_tool(name: &str, a: Value) -> Result<Value, String> {
    let (_c, mut io) = Counted::new();
    // what `mcp_with` runs the tools on: the product with its kit seeded by the operating system's source
    let product = crate::seeded(&MASKED);
    let tools = table(&product, false).unwrap();
    let mut ctx = Ctx {
        product: &product,
        io: &mut io,
        write: None,
    };
    call(&mut ctx, &tools, name, &args(a))
}

#[test]
fn a_doc_tool_edit_of_a_masked_document_leaves_no_stored_seed_and_the_seed_is_no_setting() {
    let doc = json!({
        "radio": "TP-1", "pack": "toypacket", "layout": "main",
        "source": {"format": "tp_masked"},
        "header": {"magic": "TPMK", "model": "TP1A"},
        "settings": {"callsign": "OE1ABC", "passcode": "sesame", "gain": 7,
                     "callsign_seed": "01020304", "passcode_seed": "a5c3"},
    });
    let got = masked_tool("doc_settings_get", json!({"document": doc.clone()})).unwrap();
    let keys: Vec<&str> = got["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap())
        .collect();
    assert!(keys.contains(&"callsign"), "{keys:?}");
    assert!(!keys.iter().any(|k| k.ends_with("_seed")), "{keys:?}");
    let set = masked_tool(
        "doc_settings_set",
        json!({"document": doc, "setting": "gain", "value": 3}),
    )
    .unwrap();
    assert_eq!(set["applied"], true);
    let section = set["document"]["settings"].as_object().unwrap();
    assert_eq!(section["gain"], 3);
    assert!(!section.contains_key("callsign_seed") && !section.contains_key("passcode_seed"));
}

#[test]
fn radio_device_info_is_a_read_only_tool_with_a_boolean_include_private() {
    for allow_write in [false, true] {
        let tools = table(&PLAIN, allow_write).unwrap();
        let t = tools
            .iter()
            .find(|t| t.name == "radio_device_info")
            .unwrap();
        assert!(t.tier.starts_with("read-only"));
        assert_eq!(t.schema["properties"]["include_private"]["type"], "boolean");
        let required: Vec<&str> = t.schema["required"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(required, ["radio", "model"]);
        assert!(t.schema["properties"]["backup_dir"].is_null());
        assert!(t.schema["properties"]["live"].is_null());
    }
}

#[test]
fn a_non_boolean_include_private_is_a_tool_error_and_opens_nothing() {
    let (c, mut io) = Counted::new();
    let tools = table(&PLAIN, false).unwrap();
    let mut ctx = Ctx {
        product: &PLAIN,
        io: &mut io,
        write: None,
    };
    for bad in [json!("true"), json!(1), json!([]), json!({})] {
        let a = args(json!({"radio": "r", "model": "m", "include_private": bad}));
        let e = call(&mut ctx, &tools, "radio_device_info", &a).unwrap_err();
        assert!(e.contains("include_private"), "{e}");
    }
    assert_eq!(c.opens.get(), 0);
}

#[test]
fn the_options_argument_becomes_option_words() {
    let args = |options: serde_json::Value| {
        serde_json::from_value(json!({"path": "f", "document": "d", "options": options})).unwrap()
    };
    let a = args(json!({"region": "b"}));
    for words in [
        crate::mcp::export_argv(&a, None).unwrap(),
        crate::mcp::import_argv(&a, "o").unwrap(),
    ] {
        assert!(words.contains(&"--option=region=b".to_owned()), "{words:?}");
    }
    for bad in [json!({"region": 2}), json!({"region=b": "a"})] {
        let e = crate::mcp::export_argv(&args(bad), None).unwrap_err();
        assert!(e.contains("region"), "{e}");
    }
}

#[test]
fn the_convert_tool_passes_its_options_as_option_words() {
    let args = |options: serde_json::Value| {
        serde_json::from_value(
            json!({"input": "f", "to_pack": "tp", "to": "tf", "options": options}),
        )
        .unwrap()
    };
    let words = crate::mcp::convert_argv(&args(json!({"region": "b"})), "o").unwrap();
    assert!(words.contains(&"--option=region=b".to_owned()), "{words:?}");
    for bad in [json!({"region": 2}), json!({"region=b": "a"})] {
        let e = crate::mcp::convert_argv(&args(bad), "o").unwrap_err();
        assert!(e.contains("region"), "{e}");
    }
}

#[test]
fn a_panicked_protocol_task_is_a_failure() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let joined = runtime.block_on(async {
        tokio::spawn(async { panic!("protocol task") })
            .await
            .map(|()| 0u8)
    });
    let e = crate::mcp::end_of_session(joined).unwrap_err();
    assert!(e.contains("protocol task failed"), "{e}");
    assert_eq!(crate::mcp::end_of_session(Ok::<u8, _>(1)), Ok(()));
}

/// A JSON document of the toypacket image of the conformance case `numbered_defaults_region_b`.
fn toypacket_document(kit: &Kit) -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../conformance/toyclone/convert/numbered_defaults_region_b/source.tpimg");
    let mut doc = kit
        .parse(&std::fs::read(path).unwrap())
        .unwrap()
        .export(rigpack_codec::ExportOptions {
            mode: rigpack_codec::ExportMode::Lossless,
        })
        .unwrap();
    doc["settings"]["pin"] = json!(1234);
    doc
}

#[test]
fn the_convert_tool_reads_a_json_source_with_the_options_of_its_own_pack() {
    // the target pack declares the option `region`, the source pack does not: the source is read with the options of
    // its own pack, so the option of the target does not refuse it
    let dir = std::env::temp_dir().join(format!("rigpack-mcp-convert-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (source, out) = (dir.join("source.json"), dir.join("out.bin"));
    std::fs::write(&source, toypacket_document(&MASKED_KIT).to_string()).unwrap();
    let a = json!({"input": source.to_string_lossy(), "to_pack": "toyclone", "to": "tc_image",
        "model": "TC1B", "param": ["model=TC1B"], "options": {"region": "b"}, "output": out.to_string_lossy()});
    let v = masked_tool("convert", a);
    let bytes = std::fs::read(&out);
    std::fs::remove_dir_all(&dir).unwrap();
    let v = v.unwrap();
    assert_eq!(v["pack"], "toyclone");
    assert!(!bytes.unwrap().is_empty());
}
