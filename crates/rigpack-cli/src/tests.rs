//! Unit tests: no fixture of `conformance/` is read. The inputs are made in memory (the build from defaults of the
//! synthetic packs) and written to a temporary directory.

use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_codec::defaults::Params;
use rigpack_codec::Kit;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::TOYPACKET;

use crate::{
    run, ArgKind, ArgSpec, Call, CommandSpec, Extension, Product, ValueType, FAILED,
    NOT_IMPLEMENTED, OK, REFUSED, WRITTEN_DIFFERENT,
};

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

static HELLO: CommandSpec = CommandSpec {
    name: "hello",
    help: "Say hello",
    args: &[
        ArgSpec::positional("name", ValueType::Text, "Who"),
        ArgSpec::option("times", ValueType::Integer, "How often").short('n'),
        ArgSpec::option("tag", ValueType::Text, "Tags").repeatable(),
        ArgSpec::flag("loud", "Loud"),
    ],
    rest: false,
};

struct Hello;

impl Extension for Hello {
    fn command(&self) -> &CommandSpec {
        &HELLO
    }
    fn run(&self, call: &mut Call) -> u8 {
        let name = call.values.one("name").unwrap_or_default();
        let times = call.values.one("times").unwrap_or("1");
        let tags = call.values.many("tag").join("+");
        let loud = call.values.flag("loud");
        let _ = writeln!(
            call.out,
            "hello {name} times={times} tags={tags} loud={loud} json={}",
            call.json
        );
        7
    }
}

struct Clash(&'static CommandSpec);

impl Extension for Clash {
    fn command(&self) -> &CommandSpec {
        self.0
    }
    fn run(&self, _call: &mut Call) -> u8 {
        OK
    }
}

static HELLO_EXT: Hello = Hello;
static CHECK_NAMED: CommandSpec = CommandSpec {
    name: "check",
    help: "Clashes",
    args: &[],
    rest: false,
};
static BAD_ARG: CommandSpec = CommandSpec {
    name: "bad",
    help: "Reserved argument name",
    args: &[ArgSpec::flag("json", "no")],
    rest: false,
};
static CLASH_BUILTIN: Clash = Clash(&CHECK_NAMED);
static CLASH_ARG: Clash = Clash(&BAD_ARG);
static CLASH_HELLO: Clash = Clash(&HELLO);

static PRODUCT: Product = Product {
    name: "toykit",
    version: "9.8.7",
    about: "A test product",
    kit: &KIT,
    extensions: &[&HELLO_EXT],
    radios: &[],
};
static P_BUILTIN: Product = Product {
    extensions: &[&CLASH_BUILTIN],
    ..Product { ..PRODUCT_BASE }
};
const PRODUCT_BASE: Product = Product {
    name: "toykit",
    version: "9.8.7",
    about: "A test product",
    kit: &KIT,
    extensions: &[],
    radios: &[],
};
static P_TWICE: Product = Product {
    extensions: &[&HELLO_EXT, &CLASH_HELLO],
    ..PRODUCT_BASE
};
static P_ARG: Product = Product {
    extensions: &[&CLASH_ARG],
    ..PRODUCT_BASE
};
static P_ONE: Product = Product {
    kit: &ONE_KIT,
    ..PRODUCT_BASE
};
static ONE_KIT: Kit = Kit::new(&[&TOYCLONE]);

struct Out {
    code: u8,
    out: String,
    err: String,
}

fn go(product: &Product, args: &[&str]) -> Out {
    let mut full = vec!["toykit".to_owned()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(product, &full, &mut out, &mut err);
    Out {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn cli(args: &[&str]) -> Out {
    go(&PRODUCT, args)
}

/// A temporary directory of the test, removed at the end.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("rigpack-cli-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Dir(p)
    }
    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
    fn put(&self, name: &str, bytes: &[u8]) -> String {
        std::fs::write(self.0.join(name), bytes).unwrap();
        self.path(name)
    }
    fn get(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }
    fn has(&self, name: &str) -> bool {
        Path::new(&self.path(name)).exists()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn image(model: &str) -> Vec<u8> {
    let params: Params = [("model".to_owned(), json!(model))].into_iter().collect();
    KIT.build_from_defaults("toyclone", "tc_image", model, &params, &json!({}))
        .unwrap()
        .0
}

fn lines(s: &str) -> Vec<Value> {
    s.lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn the_exit_codes_are_public_constants() {
    assert_eq!(
        [OK, FAILED, NOT_IMPLEMENTED, WRITTEN_DIFFERENT, REFUSED],
        [0, 1, 2, 3, 4]
    );
}

#[test]
fn version_and_help_name_the_product() {
    let v = cli(&["--version"]);
    assert_eq!(v.code, OK);
    assert!(
        v.out.contains("toykit") && v.out.contains("9.8.7"),
        "{}",
        v.out
    );
    let h = cli(&["--help"]);
    assert_eq!(h.code, OK);
    for name in [
        "detect", "check", "info", "dump", "diff", "export", "import", "convert", "lookup",
        "search", "describe", "version", "link", "channels", "settings", "ports", "identify",
        "read", "write", "restore", "capture", "mcp", "hello",
    ] {
        assert!(h.out.contains(name), "--help lacks {name}: {}", h.out);
    }
    assert!(
        h.out.contains("toykit") && !h.out.contains("rigpack "),
        "{}",
        h.out
    );
    let s = cli(&["detect", "--help"]);
    assert_eq!(s.code, OK);
    assert!(s.out.contains("toykit detect"), "{}", s.out);
}

#[test]
fn usage_errors_return_2_with_the_message_on_stderr() {
    for args in [
        &["nonsense"][..],
        &["detect", "--nope"],
        &["detect"],
        &[],
        &["hello", "x", "--times", "many"],
    ] {
        let o = cli(args);
        assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
        assert!(o.out.is_empty() && !o.err.is_empty(), "{args:?}");
    }
}

#[test]
fn an_extension_gets_its_parsed_values_and_the_json_flag() {
    let o = cli(&[
        "hello", "ann", "-n", "3", "--tag", "a", "--tag", "b", "--loud", "--json",
    ]);
    assert_eq!(o.code, 7);
    assert_eq!(o.out, "hello ann times=3 tags=a+b loud=true json=true\n");
    let o = cli(&["hello", "bob"]);
    assert_eq!(o.out, "hello bob times=1 tags= loud=false json=false\n");
}

#[test]
fn a_clashing_extension_is_refused_before_any_argument_is_parsed() {
    let o = go(&P_BUILTIN, &["--version"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.err.contains("check") && o.out.is_empty(), "{}", o.err);
    let o = go(&P_TWICE, &["--version"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.err.contains("hello"), "{}", o.err);
    let o = go(&P_ARG, &["--version"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.err.contains("json"), "{}", o.err);
}

#[test]
fn the_description_has_the_kinds_of_argument() {
    assert_eq!(HELLO.args[0].kind, ArgKind::Positional);
    assert_eq!(HELLO.args[1].short, Some('n'));
    assert!(HELLO.args[2].repeatable && !HELLO.args[2].required);
    assert_eq!(HELLO.args[3].kind, ArgKind::Flag);
    assert!(HELLO.args[0].required);
}

#[test]
fn mcp_refuses_an_unknown_flag_and_identify_without_radios_touches_nothing() {
    let o = cli(&["mcp", "--stdio"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.out.is_empty());
    for args in [vec!["identify"], vec!["identify", "--port", "X"]] {
        let o = cli(&args);
        assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
        assert!(o.out.is_empty(), "{args:?}");
        assert!(o.err.contains("0 radios match"), "{}", o.err);
    }
    let o = cli(&["identify", "--radio", "nobody"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.err.contains("unknown radio"), "{}", o.err);
}

#[test]
fn the_radio_subcommands_check_their_usage_before_anything_else() {
    for args in [
        vec!["read", "--port", "X", "-o", "o"],
        vec!["read", "--radio", "r", "--model", "m"],
        vec!["write"],
        vec!["capture"],
        vec![
            "read",
            "--test-transcript",
            "x",
            "--radio",
            "r",
            "--model",
            "m",
            "-o",
            "o",
        ],
        vec!["read", "--fake"],
    ] {
        let o = cli(&args);
        assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
        assert!(o.out.is_empty(), "{args:?}");
    }
    // a product without radios names none
    let o = cli(&["read", "--radio", "toyclone", "--model", "TC1A", "-o", "o"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.err.contains("unknown radio"), "{}", o.err);
}

#[test]
fn every_driver_error_code_has_its_exit_code() {
    use crate::radio::exit_of_code;
    let refused = [
        "gate-refused",
        "model-mismatch",
        "model-unverified",
        "model-unknown",
        "model-write-not-allowed",
        "model-read-not-allowed",
        "firmware-mismatch",
        "firmware-below-minimum",
        "size-mismatch",
        "policy-refused",
        "image-size-plan",
    ];
    let different = ["readback-mismatch", "live-readback-mismatch"];
    let other = [
        "image-unknown",
        "backup-dir-missing",
        "machine-failed",
        "backup-unknown",
        "backup-exists-different",
        "payload-exists-different",
        "payload-io",
        "backup-digest",
        "write-disconnected",
        "send-after-disconnect",
        "announced-bound",
        "reconnect-exhausted",
        "rate-not-found",
        "probe-configure",
        "configure-rate",
        "live-keys",
        "pack",
        "io",
        "backup-io",
    ];
    for c in refused {
        assert_eq!(exit_of_code(c), REFUSED, "{c}");
    }
    for c in different {
        assert_eq!(exit_of_code(c), WRITTEN_DIFFERENT, "{c}");
    }
    for c in other {
        assert_eq!(exit_of_code(c), FAILED, "{c}");
    }
}

/// An extension that opens a radio: it reports whether its `RadioIo` carries an interrupt handle.
struct Radioish;

static RADIOISH_SPEC: CommandSpec = CommandSpec {
    name: "radioish",
    help: "Opens a radio",
    args: &[],
    rest: false,
};

impl Extension for Radioish {
    fn command(&self) -> &CommandSpec {
        &RADIOISH_SPEC
    }
    fn run(&self, _call: &mut Call) -> u8 {
        11
    }
    fn opens_radio(&self) -> bool {
        true
    }
    fn run_radio(&self, call: &mut Call, io: &mut crate::RadioIo) -> u8 {
        let _ = writeln!(call.out, "handle={}", io.interrupt.is_some());
        12
    }
}

/// An extension that declares a radio and keeps the default `run_radio`.
struct RadioDefault;

static RADIODEFAULT_SPEC: CommandSpec = CommandSpec {
    name: "radiodefault",
    help: "Opens a radio, default run_radio",
    args: &[],
    rest: false,
};

impl Extension for RadioDefault {
    fn command(&self) -> &CommandSpec {
        &RADIODEFAULT_SPEC
    }
    fn run(&self, _call: &mut Call) -> u8 {
        13
    }
    fn opens_radio(&self) -> bool {
        true
    }
}

static RADIOISH_EXT: Radioish = Radioish;
static RADIODEFAULT_EXT: RadioDefault = RadioDefault;
static P_RADIO: Product = Product {
    extensions: &[&HELLO_EXT, &RADIOISH_EXT, &RADIODEFAULT_EXT],
    ..PRODUCT_BASE
};

#[test]
fn a_raised_ctrl_c_flag_reaches_the_handle_of_the_radio_commands_and_never_that_of_mcp() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    // the global --json may stand before or after the subcommand
    let shapes: [&[&str]; 2] = [&["prog", "CMD"], &["prog", "--json", "CMD"]];
    for cmd in [
        "identify",
        "read",
        "write",
        "restore",
        "report",
        "radioish",
        "radiodefault",
    ] {
        for shape in shapes {
            let args: Vec<String> = shape
                .iter()
                .map(|s| if *s == "CMD" { cmd } else { s }.to_string())
                .collect();
            let flag = Arc::new(AtomicBool::new(false));
            let mut io = dead_io(Ok(vec![]));
            assert!(
                crate::install_ctrl_c(&P_RADIO, &mut io, &args, flag.clone()),
                "{args:?}"
            );
            let handle = io.interrupt.as_mut().expect("a handle is installed");
            assert!(!handle.interrupted(), "{args:?}: not raised yet");
            flag.store(true, Ordering::SeqCst);
            assert!(
                handle.interrupted(),
                "{args:?}: the raised flag reaches the handle"
            );
        }
    }
    // no handle: mcp, file commands, the side-read commands, an undeclared extension, unknown, none
    let none: [&[&str]; 14] = [
        &["prog", "mcp"],
        &["prog", "--json", "mcp"],
        &["prog", "ports"],
        &["prog", "lookup"],
        &["prog", "channels"],
        &["prog", "check"],
        &["prog", "read-diagnostic"],
        &["prog", "read-record"],
        &["prog", "files"],
        &["prog", "device-info"],
        &["prog", "hello"],
        &["prog", "--json", "hello"],
        &["prog", "nonesuch"],
        &["prog"],
    ];
    for args in none {
        let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        let mut io = dead_io(Ok(vec![]));
        let flag = Arc::new(AtomicBool::new(true));
        assert!(
            !crate::install_ctrl_c(&P_RADIO, &mut io, &args, flag),
            "{args:?}"
        );
        assert!(io.interrupt.is_none(), "{args:?}: no handle");
    }
}

#[test]
fn a_declared_extension_runs_through_run_radio_with_the_handle_and_others_through_run() {
    let mut io = dead_io(Ok(vec![]));
    let mut a = vec!["toykit".to_owned(), "radioish".to_owned()];
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        crate::run_with(&P_RADIO, &a, &mut io, &mut out, &mut err),
        12
    );
    assert_eq!(String::from_utf8(out).unwrap(), "handle=false\n");
    io.set_interrupt(Box::new(|| false));
    let mut out = Vec::new();
    assert_eq!(
        crate::run_with(&P_RADIO, &a, &mut io, &mut out, &mut err),
        12
    );
    assert_eq!(String::from_utf8(out).unwrap(), "handle=true\n");
    // the default run_radio calls run
    a[1] = "radiodefault".to_owned();
    let mut out = Vec::new();
    assert_eq!(
        crate::run_with(&P_RADIO, &a, &mut io, &mut out, &mut err),
        13
    );
    // an extension without the declaration runs through run
    a[1] = "hello".to_owned();
    a.push("x".to_owned());
    let mut out = Vec::new();
    assert_eq!(
        crate::run_with(&P_RADIO, &a, &mut io, &mut out, &mut err),
        7
    );
}

/// A radio side with a port list and no transport: every opener would be a failure of the test.
fn dead_io(ports: Result<Vec<Value>, String>) -> crate::RadioIo {
    struct Never;
    impl rigpack_io::Clock for Never {
        fn sleep(&mut self, _ms: u64) {}
    }
    crate::RadioIo {
        list_ports: Box::new(move || ports.clone()),
        stream: Box::new(|_, _, _| panic!("a unit test opens no serial line")),
        packet: None,
        clock: Box::new(Never),
        progress_out: None,
        progress_terminal: false,
        data_base: Box::new(|| {
            Err("no data folder in this test; name a folder with --backup-dir".to_owned())
        }),
        sources: Box::new(|h, a| rigpack_io::sources::fixed().with_host(h, a)),
        interrupt: None,
        secrets: crate::SecretIo::none(),
    }
}

#[test]
fn ports_lists_the_offered_ports_and_with_all_every_port_without_a_usb_id() {
    let found = || {
        Ok(vec![
            json!({"name": "a", "usb_vendor": "f00d", "usb_product": "beef"}),
            json!({"name": "b", "description": "no rule"}),
            json!({"name": "c", "usb_vendor": "0001", "usb_product": "0002"}),
        ])
    };
    let run = |extra: &[&str]| {
        let mut args: Vec<String> = ["toykit", "ports"].iter().map(|s| s.to_string()).collect();
        args.extend(extra.iter().map(|s| s.to_string()));
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::run_with(&PRODUCT, &args, &mut dead_io(found()), &mut out, &mut err);
        assert_eq!(code, OK);
        String::from_utf8(out).unwrap()
    };
    let text = run(&["--json"]);
    assert_eq!(text.lines().count(), 1);
    let row: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    assert_eq!(row["port"], "a");
    assert_eq!(row["class"], "programming");
    assert_eq!(row["offered"], true);
    assert_eq!(row["packs"], json!(["toyclone"]));
    assert_eq!(row.as_object().unwrap().len(), 5);
    let all = run(&["--json", "--all"]);
    assert_eq!(all.lines().count(), 3);
    let second: Value = serde_json::from_str(all.lines().nth(1).unwrap()).unwrap();
    assert_eq!(second["class"], "unclassified");
    assert_eq!(second["offered"], false);
    let plain = run(&["--all"]);
    assert_eq!(plain.lines().count(), 3);
    assert!(plain
        .lines()
        .next()
        .unwrap()
        .starts_with("a\tprogramming\t"));
    for t in [&text, &all, &plain] {
        for id in ["f00d", "beef", "0001", "0002"] {
            assert!(!t.contains(id), "{t}");
        }
    }
}

#[test]
fn a_failing_lister_fails_ports() {
    let args: Vec<String> = ["toykit", "ports", "--json"]
        .iter()
        .map(|s| s.to_string())
        .collect();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = crate::run_with(
        &PRODUCT,
        &args,
        &mut dead_io(Err("denied".into())),
        &mut out,
        &mut err,
    );
    assert_eq!(code, FAILED);
    assert!(out.is_empty());
    assert!(String::from_utf8(err).unwrap().contains("denied"));
}

#[test]
fn detect_and_check_print_one_line_per_file_and_null_for_a_failure() {
    let d = Dir::new("detect");
    let a = d.put("a.tcimg", &image("TC1A"));
    let junk = d.put("junk.bin", b"not a radio file");
    let missing = d.path("missing.bin");
    let o = cli(&["detect", "--json", &a, &missing, &junk]);
    assert_eq!(o.code, FAILED);
    let l = lines(&o.out);
    assert_eq!(l.len(), 3);
    assert_eq!(l[0]["format"], "tc_image");
    assert_eq!((&l[1], &l[2]), (&Value::Null, &Value::Null));
    assert!(o.err.contains("missing.bin") && o.err.contains("junk.bin"));
    let o = cli(&["detect", &a]);
    assert_eq!(o.code, OK);
    assert!(
        o.out.starts_with(&a) && o.out.contains("tc_image"),
        "{}",
        o.out
    );
    let o = cli(&["detect", &missing]);
    assert_eq!((o.code, o.out.as_str()), (FAILED, ""));

    let o = cli(&["check", "--json", &a, &missing]);
    assert_eq!(o.code, FAILED);
    let l = lines(&o.out);
    assert_eq!(l[0]["ok"], true);
    assert_eq!(l[1], Value::Null);
    let o = cli(&["check", &a]);
    assert_eq!(o.code, OK);
    assert!(o.out.contains("ok, 0 error(s)"), "{}", o.out);
}

#[test]
fn check_fails_on_an_error_finding_and_strict_fails_on_a_warning() {
    let d = Dir::new("check");
    let mut bad = image("TC1A");
    bad.truncate(bad.len() - 3);
    let bad = d.put("bad.tcimg", &bad);
    let o = cli(&["check", &bad]);
    assert_eq!(o.code, FAILED);
    assert!(
        o.out.contains("errors") && o.out.contains("Error"),
        "{}",
        o.out
    );
    // a model the pack has not verified is a warning
    let mut unknown = image("TC1A");
    let model = KIT.detect(&unknown).unwrap().2.model_offset.unwrap();
    unknown[model..model + 4].copy_from_slice(b"TC9Z");
    let warn = d.put("b.tcimg", &unknown);
    let plain = cli(&["check", &warn]);
    let strict = cli(&["check", "--strict", &warn]);
    assert_eq!(plain.code, OK, "{}", plain.out);
    assert_eq!(strict.code, FAILED, "{}", strict.out);
    assert!(plain.out.contains("Warning"), "{}", plain.out);
}

#[test]
fn info_dump_and_diff_have_text_and_json_forms() {
    let d = Dir::new("inspect");
    let a = d.put("a.tcimg", &image("TC1A"));
    let b = d.put("b.tcimg", &image("TC1B"));
    let o = cli(&["info", &a]);
    assert_eq!(o.code, OK);
    assert!(o.out.contains(": "), "{}", o.out);
    let j = cli(&["info", "--json", &a]);
    assert!(serde_json::from_str::<Value>(&j.out).unwrap().is_object());
    assert_eq!(cli(&["info", &d.path("none")]).code, FAILED);

    let region = {
        let h = cli(&["dump", &a, "no_such_region"]);
        assert_eq!(h.code, FAILED);
        let keys = h.err.split("are: ").nth(1).expect("the keys are listed");
        keys.split(", ").next().unwrap().trim().to_owned()
    };
    let o = cli(&["dump", &a, &region]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(o.out.contains(&region), "{}", o.out);
    let j = cli(&["dump", "--json", &a, &region]);
    assert_eq!(
        serde_json::from_str::<Value>(&j.out).unwrap()["region"],
        region
    );
    let dec = cli(&["dump", "--decoded", &a, &region]);
    assert!(dec.code == OK || dec.code == FAILED);
    let dec = cli(&["dump", "--decoded", "--json", &a, &region]);
    assert!(dec.code == OK || dec.code == FAILED);
    assert_eq!(
        cli(&["dump", "--decoded", &a, "no_such_region"]).code,
        FAILED
    );

    let same = cli(&["diff", &a, &a]);
    assert_eq!((same.code, same.out.as_str()), (OK, "no differences\n"));
    let j = cli(&["diff", "--json", &a, &a]);
    assert_eq!(
        serde_json::from_str::<Value>(&j.out).unwrap()["differs"],
        false
    );
    let differs = cli(&["diff", &a, &b]);
    assert_eq!(differs.code, FAILED);
    assert!(!differs.out.is_empty() && differs.out != "no differences\n");
    let j = cli(&["diff", "--json", &a, &b]);
    assert_eq!(j.code, FAILED);
    assert_eq!(
        serde_json::from_str::<Value>(&j.out).unwrap()["differs"],
        true
    );
    assert_eq!(cli(&["diff", &a, &d.path("none")]).code, FAILED);
}

#[test]
fn export_and_import_round_trip_and_keep_secrets_out_of_the_streams() {
    let d = Dir::new("export");
    let bytes = image("TC1A");
    let a = d.put("a.tcimg", &bytes);
    let plain = cli(&["export", &a]);
    assert_eq!(plain.code, OK);
    assert!(serde_json::from_str::<Value>(&plain.out)
        .unwrap()
        .is_object());
    let o = cli(&[
        "export",
        &a,
        "--lossless",
        "-o",
        &d.path("l.json"),
        "--secrets",
        &d.path("s.json"),
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    let o = cli(&[
        "export",
        &a,
        "--lossless",
        "--format",
        "yaml",
        "-o",
        &d.path("l.yaml"),
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(d.has("l.yaml"));
    // import: the lossless document with its secrets gives the bytes back
    let back = d.path("back.tcimg");
    let o = cli(&[
        "import",
        &d.path("l.json"),
        "-o",
        &back,
        "--secrets",
        &d.path("s.json"),
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(d.get("back.tcimg"), bytes);
    let o = cli(&[
        "import",
        &d.path("l.json"),
        "-o",
        &d.path("b2.tcimg"),
        "--secrets-from",
        &a,
        "--json",
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    let facts: Value = serde_json::from_str(&o.out).unwrap();
    assert_eq!(facts["bytes"], bytes.len());
    assert_eq!(d.get("b2.tcimg"), bytes);
    // a redacted document without secrets is refused and writes nothing
    let o = cli(&["import", &d.path("l.json"), "-o", &d.path("b3.tcimg")]);
    assert_eq!(o.code, FAILED);
    assert!(!d.has("b3.tcimg"));
    // the YAML document builds the same bytes
    let o = cli(&[
        "import",
        &d.path("l.yaml"),
        "-o",
        &d.path("b4.tcimg"),
        "--secrets-from",
        &a,
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(d.get("b4.tcimg"), bytes);
}

#[test]
fn export_and_import_usage_errors() {
    let d = Dir::new("export-usage");
    let a = d.put("a.tcimg", &image("TC1A"));
    assert_eq!(
        cli(&["export", &a, "--format", "toml"]).code,
        NOT_IMPLEMENTED
    );
    assert_eq!(
        cli(&["export", &a, "--secrets", &d.path("s")]).code,
        NOT_IMPLEMENTED
    );
    assert_eq!(cli(&["export", &d.path("none")]).code, FAILED);
    assert_eq!(cli(&["export", &d.put("junk", b"xx")]).code, FAILED);
    let doc = d.put("doc.json", b"{}");
    let out = d.path("o.bin");
    for args in [
        vec!["import", &doc, "-o", &out, "--pack", "nope"],
        vec![
            "import",
            &doc,
            "-o",
            &out,
            "--template",
            &a,
            "--model",
            "TC1A",
        ],
        vec!["import", &doc, "-o", &out, "--param", "novalue"],
        vec![
            "import",
            &doc,
            "-o",
            &out,
            "--secrets",
            &doc,
            "--secrets-from",
            &a,
        ],
        vec!["import", &doc, "-o", &out, "--model", "TC1A"],
    ] {
        assert_eq!(cli(&args).code, NOT_IMPLEMENTED, "{args:?}");
    }
    let o = cli(&["import", &doc, "-o", &out, "--pack", "nope"]);
    assert!(
        o.err.contains("toyclone") && o.err.contains("toypacket"),
        "{}",
        o.err
    );
    assert_eq!(cli(&["import", &d.path("none"), "-o", &out]).code, FAILED);
    assert_eq!(
        cli(&["import", &d.put("bad.json", b"[1"), "-o", &out]).code,
        FAILED
    );
    assert_eq!(cli(&["import", &doc, "-o", &out]).code, FAILED);
    assert!(!d.has("o.bin"));
}

#[test]
fn import_builds_from_defaults_and_into_a_template() {
    let d = Dir::new("build");
    let a = d.put("a.tcimg", &image("TC1A"));
    let doc = d.put("doc.json", b"{}");
    let out = d.path("o.tcimg");
    let o = cli(&[
        "import",
        &doc,
        "-o",
        &out,
        "--pack",
        "toyclone",
        "--to",
        "tc_image",
        "--model",
        "TC1A",
        "--param",
        "model=TC1A",
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(d.get("o.tcimg"), image("TC1A"));
    // the format from the pack of a one-pack kit, and the missing format
    let o = go(
        &P_ONE,
        &[
            "import",
            &doc,
            "-o",
            &out,
            "--to",
            "tc_image",
            "--model",
            "TC1A",
            "--param",
            "model=\"TC1A\"",
        ],
    );
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(
        cli(&["import", &doc, "-o", &out, "--pack", "toyclone", "--model", "TC1A"]).code,
        NOT_IMPLEMENTED
    );
    // into a template
    let o = cli(&["import", &doc, "-o", &d.path("t.tcimg"), "--template", &a]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(d.get("t.tcimg"), image("TC1A"));
    assert_eq!(
        cli(&["import", &doc, "-o", &out, "--template", &d.path("none")]).code,
        FAILED
    );
    assert_eq!(
        cli(&[
            "import",
            &doc,
            "-o",
            &out,
            "--template",
            &d.put("junk", b"xx")
        ])
        .code,
        FAILED
    );
    assert_eq!(
        cli(&[
            "import",
            &doc,
            "-o",
            &out,
            "--secrets",
            &d.path("none"),
            "--template",
            &a
        ])
        .code,
        FAILED
    );
    assert_eq!(
        cli(&[
            "import",
            &doc,
            "-o",
            &out,
            "--secrets",
            &d.put("junk2", b"[1"),
            "--template",
            &a
        ])
        .code,
        FAILED
    );
    assert_eq!(
        cli(&[
            "import",
            &doc,
            "-o",
            &out,
            "--secrets-from",
            &d.put("junk3", b"xx"),
            "--template",
            &a
        ])
        .code,
        FAILED
    );
    // a refusal of the build
    assert_eq!(
        cli(&[
            "import", &doc, "-o", &out, "--pack", "toyclone", "--to", "tc_image", "--model", "NOPE"
        ])
        .code,
        FAILED
    );
}

/// An image with a non-zero byte in a reserved zero region: parseable, and `check` finds an error.
fn image_with_error() -> Vec<u8> {
    let mut bytes = image("TC1A");
    let parsed = KIT.parse(&bytes).unwrap();
    let views = KIT.views(&parsed).unwrap();
    let spec = TOYCLONE_SPEC();
    let at = rigpack_codec::dump::region_keys(spec, &views)
        .iter()
        .map(|k| rigpack_codec::dump::find_region(spec, &views, k).unwrap())
        .find(|d| d.kind == "zero" && d.size > 0)
        .expect("a zero region");
    bytes[at.offset] = 1;
    bytes
}

#[allow(non_snake_case)]
fn TOYCLONE_SPEC() -> &'static rigpack_codec::Spec {
    use rigpack_codec::Pack;
    TOYCLONE.spec()
}

#[test]
fn a_built_file_with_an_error_finding_is_written_only_with_force() {
    let d = Dir::new("force");
    let bad = image_with_error();
    assert!(KIT.check(&bad).unwrap().errors() > 0);
    let template = d.put("t.tcimg", &bad);
    let doc = d.put("d.json", b"{}");
    let out = d.path("o.tcimg");
    let o = cli(&["import", &doc, "-o", &out, "--template", &template]);
    assert_eq!(o.code, FAILED);
    assert!(!d.has("o.tcimg") && o.err.contains("--force"), "{}", o.err);
    let o = cli(&[
        "import",
        &doc,
        "-o",
        &out,
        "--template",
        &template,
        "--force",
        "--json",
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(d.get("o.tcimg"), bad);
    assert!(o.err.contains("Error"), "{}", o.err);
    assert!(serde_json::from_str::<Value>(&o.out).unwrap()["sha256"].is_string());
}

#[test]
fn convert_over_a_template_takes_the_rule_parameters_from_param() {
    let d = Dir::new("convert-template-param");
    let a = d.put("a.tcimg", &image("TC1A"));
    let out = d.path("o.bin");
    let base = [
        "convert",
        &a,
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--template",
        &a,
    ];
    // the rule from a toyclone image to a toyclone image declares the parameter offset_scale
    let o = cli(&base);
    assert_eq!(o.code, FAILED, "{}", o.err);
    assert!(o.err.contains("offset_scale"), "{}", o.err);
    assert!(!d.has("o.bin"));
    let mut with = base.to_vec();
    with.extend(["--param", "offset_scale=2"]);
    let o = cli(&with);
    assert_eq!(o.code, 0, "{}", o.err);
    assert!(d.has("o.bin"));
    let mut bad = base.to_vec();
    bad.extend(["--param", "offset_scale=9"]);
    assert_eq!(cli(&bad).code, FAILED);
}

#[test]
fn convert_checks_its_arguments_and_converts() {
    let d = Dir::new("convert");
    let a = d.put("a.tcimg", &image("TC1A"));
    let out = d.path("o.bin");
    let o = cli(&[
        "convert",
        &a,
        "--to-pack",
        "nope",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(
        o.err.contains("toyclone") && o.err.contains("toypacket"),
        "{}",
        o.err
    );
    for extra in [
        &[][..],
        &["--model", "TC1A", "--template", &a][..],
        &["--model", "TC1A", "--param", "x"][..],
    ] {
        let mut args = vec![
            "convert",
            &a,
            "--to-pack",
            "toyclone",
            "--to",
            "tc_image",
            "-o",
            &out,
        ];
        args.extend_from_slice(extra);
        assert_eq!(cli(&args).code, NOT_IMPLEMENTED, "{extra:?}");
    }
    // no rule from toyclone to toyclone: refused, nothing written
    let o = cli(&[
        "convert",
        &a,
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
        "--param",
        "model=TC1A",
    ]);
    assert_eq!(o.code, FAILED);
    assert!(!d.has("o.bin"));
    let o = cli(&[
        "convert",
        &d.path("none"),
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, FAILED);
    let o = cli(&[
        "convert",
        &d.put("junk", b"xx"),
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, FAILED);
    let o = cli(&[
        "convert",
        &a,
        "--to-pack",
        "toyclone",
        "--to",
        "tc_container",
        "-o",
        &out,
        "--template",
        &d.path("none"),
    ]);
    assert_eq!(o.code, FAILED);
    let o = cli(&[
        "convert",
        &a,
        "--to-pack",
        "toyclone",
        "--to",
        "tc_container",
        "-o",
        &out,
        "--template",
        &d.put("junk2", b"xx"),
    ]);
    assert_eq!(o.code, FAILED);
    // a document as the input is built first
    let doc = cli(&["export", &a, "--lossless", "-o", &d.path("l.json")]);
    assert_eq!(doc.code, OK);
    let o = cli(&[
        "convert",
        &d.path("l.json"),
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, FAILED, "a redacted document is refused: {}", o.err);
    let o = cli(&[
        "convert",
        &d.put("bad.json", b"{\"radio\": 1}"),
        "--to-pack",
        "toyclone",
        "--to",
        "tc_image",
        "-o",
        &out,
        "--model",
        "TC1A",
    ]);
    assert_eq!(o.code, FAILED);
}

#[test]
fn nothing_is_loaded_at_run_time() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let needles = [
        ["std::env", "::var"].concat(),
        ["env", "::var_os"].concat(),
        ["include", "_str!"].concat(),
    ];
    for entry in std::fs::read_dir(src).unwrap() {
        let p = entry.unwrap().path();
        if !p.is_file() || p.to_string_lossy().ends_with("tests.rs") {
            continue;
        }
        // the one file that locates the user's folder reads three standard variables (ADR 0022); tests/no_test_hook.rs
        // pins its exact variable set
        if p.ends_with("backup_dir.rs") {
            continue;
        }
        // the secret source reads the one variable that a run names with `--secret-env NAME` (ADR 0040 WP-A4): the name
        // comes from the caller's option in that run, never from a default; the integration tier pins this
        if p.ends_with("secret.rs") {
            continue;
        }
        let text = std::fs::read_to_string(&p).unwrap();
        for n in &needles {
            assert!(!text.contains(n.as_str()), "{} uses {n}", p.display());
        }
    }
}

#[test]
fn the_argument_constructors_build_what_they_say_at_run_time_too() {
    let flag = ArgSpec::flag("f", "help").short('f');
    assert_eq!(
        (flag.kind, flag.short, flag.required),
        (ArgKind::Flag, Some('f'), false)
    );
    let opt = ArgSpec::option("o", ValueType::Path, "help")
        .required()
        .repeatable();
    assert_eq!(
        (opt.kind, opt.value, opt.required, opt.repeatable),
        (ArgKind::Option, ValueType::Path, true, true)
    );
    let pos = ArgSpec::positional("p", ValueType::Integer, "help");
    assert_eq!(
        (pos.kind, pos.required, pos.repeatable),
        (ArgKind::Positional, true, false)
    );
}

#[test]
fn main_runs_the_process_arguments_without_exiting() {
    // the arguments of the test harness are not a command: a usage error, and the process goes on
    let _ = crate::main(&PRODUCT);
}

#[test]
fn capture_import_needs_an_identity_option_and_the_actions_are_listed() {
    let o = cli(&["capture", "import", "nowhere"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(
        o.err.contains("--model") && o.err.contains("--expect"),
        "{}",
        o.err
    );
    let o = cli(&["capture", "list", "nowhere"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(
        o.err.contains("decode") && o.err.contains("import") && o.err.contains("export"),
        "{}",
        o.err
    );
    // a product without radios has no radio to import for
    let o = cli(&["capture", "import", "nowhere", "--model", "X"]);
    assert_eq!(o.code, NOT_IMPLEMENTED, "{}", o.err);
    let h = cli(&["capture", "--help"]);
    assert_eq!(h.code, OK);
    assert!(
        h.out.contains("decode") && h.out.contains("import"),
        "{}",
        h.out
    );
}

/// A made-up capture text: a send, an answer, a timeout.
const CAPTURE_TEXT: &str = "0 send 54433f0d0a path=read entry=ident\n5 recv 54434f4b\n9 timeout\n";

#[test]
fn capture_export_and_import_round_trip_a_capture_and_report_a_cut() {
    let d = Dir::new("pcapng-unit");
    let text = d.put("cap.txt", CAPTURE_TEXT.as_bytes());
    let out = d.path("cap.pcapng");
    let o = cli(&["capture", "export", "--json", "--out", &out, &text]);
    assert_eq!(o.code, OK, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_eq!(
        (j["events"].as_u64(), j["cut_off"].as_bool()),
        (Some(3), Some(false))
    );
    // an existing output is refused and left alone; --force overwrites it
    let o = cli(&["capture", "export", "--out", &out, &text]);
    assert_ne!(o.code, OK);
    let o = cli(&["capture", "export", "--force", "--out", &out, &text]);
    assert_eq!(o.code, OK, "{}", o.err);
    // import needs no model for a pcapng
    let o = cli(&["capture", "import", "--json", &out]);
    assert_eq!(o.code, OK, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_eq!(j["events"], 3);
    assert_eq!(j["transcript"]["events"][1]["recv"], "54434f4b");
    // cut inside the last block
    let bytes = d.get("cap.pcapng");
    let cut = d.put("cut.pcapng", &bytes[..bytes.len() - 3]);
    let o = cli(&["capture", "import", "--json", &cut]);
    assert_eq!(o.code, OK, "{}", o.err);
    let j: Value = serde_json::from_str(o.out.trim()).unwrap();
    assert_eq!(
        (j["events"].as_u64(), j["cut_off"].as_bool()),
        (Some(2), Some(true))
    );
    // a text that is no capture fails naming the file
    let junk = d.put("junk.txt", b"hello\n");
    let o = cli(&["capture", "export", "--out", &d.path("x"), &junk]);
    assert_eq!(o.code, FAILED);
    assert!(o.err.contains("junk.txt"), "{}", o.err);
    assert!(!d.has("x"));
}

#[test]
fn the_radio_started_notice_tells_the_operator_to_start_the_send_and_lists_the_hints() {
    let text = crate::radio::radio_started_notice(&[
        "Connect the cable.".to_string(),
        "Press send.".to_string(),
    ]);
    let mut lines = text.lines();
    assert!(lines
        .next()
        .unwrap()
        .contains("Start the send on the radio"));
    assert_eq!(
        lines.collect::<Vec<_>>(),
        ["  - Connect the cable.", "  - Press send."]
    );
    assert!(!crate::radio::radio_started_notice(&[]).contains('\n'));
}

// ---- keyed masking (ADR 0033 WP5): the command line draws its seeds from the operating system's source -----------------

fn masked_doc() -> Value {
    json!({
        "radio": "TP-1", "pack": "toypacket", "layout": "main",
        "source": {"format": "tp_masked"},
        "header": {"magic": "TPMK", "model": "TP1A"},
        "settings": {"callsign": "OE1ABC", "passcode": "sesame", "gain": 7},
    })
}

/// The seeds of a masked file: the 4 bytes after the callsign and the 2 bytes after the passcode.
fn seeds_of(bytes: &[u8]) -> (Vec<u8>, Vec<u8>) {
    (bytes[16..20].to_vec(), bytes[26..28].to_vec())
}

#[test]
fn building_a_masked_document_twice_stores_different_seeds_and_the_same_plain_values() {
    let d = Dir::new("masked-import");
    let doc = d.put("doc.json", masked_doc().to_string().as_bytes());
    for out in ["a.tpk", "b.tpk"] {
        let o = cli(&["import", &doc, "-o", &d.path(out)]);
        assert_eq!(o.code, OK, "{}", o.err);
    }
    let (a, b) = (d.get("a.tpk"), d.get("b.tpk"));
    assert_eq!(a.len(), 29);
    assert_ne!(seeds_of(&a).0, seeds_of(&b).0);
    assert_ne!(a[8..16], b[8..16]);
    let plain = |f: &str| {
        let mut v = json_of(&cli(&["--json", "export", &d.path(f)]));
        v.as_object_mut().unwrap().remove("source");
        v
    };
    assert_eq!(plain("a.tpk"), plain("b.tpk"));
    assert_eq!(plain("a.tpk")["settings"]["callsign"], "OE1ABC");
}

fn json_of(o: &Out) -> Value {
    serde_json::from_str(o.out.trim()).unwrap()
}

#[test]
fn an_applied_settings_edit_of_a_masked_file_leaves_no_stored_seed_in_the_document() {
    let d = Dir::new("masked-edit");
    let doc = d.put("doc.json", masked_doc().to_string().as_bytes());
    assert_eq!(cli(&["import", &doc, "-o", &d.path("a.tpk")]).code, OK);
    let file = d.path("a.tpk");
    let o = cli(&[
        "--json",
        "settings",
        "set",
        &file,
        "--setting",
        "callsign",
        "--value",
        "\"N0CALL\"",
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    let v = json_of(&o);
    assert_eq!(v["applied"], true);
    let section = v["document"]["settings"].as_object().unwrap();
    assert_eq!(section["callsign"], "N0CALL");
    assert!(!section.contains_key("callsign_seed") && !section.contains_key("passcode_seed"));
    // the seed is no setting of its own
    let all = json_of(&cli(&["--json", "settings", "get", &file]));
    let keys: Vec<&str> = all["settings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["key"].as_str().unwrap())
        .collect();
    assert!(
        keys.contains(&"callsign") && !keys.iter().any(|k| k.ends_with("_seed")),
        "{keys:?}"
    );
}

/// The toypacket protocol without its USB settings: a pack that declares only `ble`.
fn ble_only_protocol() -> &'static str {
    use rigpack_proto::GatePack;
    let mut v: Value =
        serde_json::from_str(rigpack_pack_toypacket::gate::TpGate::PROTOCOL).unwrap();
    v.as_object_mut().unwrap().remove("usb");
    Box::leak(v.to_string().into_boxed_str())
}

fn toypacket_entry() -> crate::RadioEntry {
    crate::RadioEntry::of::<rigpack_pack_toypacket::gate::TpGate>(
        rigpack_pack_toypacket::driver::expected_identity,
    )
}

#[test]
fn the_link_of_a_pack_is_serial_then_usb_then_bluetooth() {
    use crate::radio::Link;
    assert!(matches!(toypacket_entry().link(), Ok(Link::Packet(_))));
    let ble = toypacket_entry().with_protocol(ble_only_protocol());
    assert!(matches!(ble.link(), Ok(Link::Bluetooth)));
}

#[test]
fn a_bluetooth_link_is_refused_before_a_port_lookup_or_an_opener() {
    let radios: &'static [crate::RadioEntry] = Box::leak(Box::new([
        toypacket_entry().with_protocol(ble_only_protocol())
    ]));
    let product = crate::Product {
        name: "bleonly",
        version: "0",
        about: "A product whose radio has a Bluetooth link only",
        kit: PRODUCT.kit,
        extensions: &[],
        radios,
    };
    let dir = std::env::temp_dir().join(format!("rigpack-cli-{}-bleonly", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let at = |n: &str| dir.join(n).to_str().unwrap().to_owned();
    std::fs::write(at("in"), [0u8; 4]).unwrap();
    let (folder, input, out_file) = (at(""), at("in"), at("img"));
    let runs: [&[&str]; 4] = [
        &["identify"],
        &[
            "read",
            "--model",
            "TP1A",
            "-o",
            &out_file,
            "--backup-dir",
            &folder,
        ],
        &["write", &input],
        &["write", &input, "--live", "--backup-dir", &folder],
    ];
    for words in runs {
        let mut io = dead_io(Ok(vec![]));
        io.list_ports = Box::new(|| panic!("a Bluetooth link looks up no port"));
        io.packet = Some(Box::new(|_| panic!("a Bluetooth link makes no opener")));
        let mut args = vec!["bleonly".to_owned()];
        args.extend(words.iter().map(|s| (*s).to_owned()));
        args.extend(["--radio".to_owned(), "toypacket".to_owned()]);
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = crate::run_with(&product, &args, &mut io, &mut out, &mut err);
        let err = String::from_utf8(err).unwrap();
        assert_eq!(code, 2, "{words:?}: {err}");
        assert!(err.contains("Bluetooth link"), "{words:?}: {err}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn import_prints_the_rewritten_note_of_a_wrong_load_length() {
    let d = Dir::new("import-rewritten");
    let params: Params = [("model".to_owned(), json!("TC1A"))].into_iter().collect();
    let (mut bytes, _) = KIT
        .build_from_defaults("toyclone", "tc_container", "TC1A", &params, &json!({}))
        .unwrap();
    bytes[20..22].copy_from_slice(&9999u16.to_le_bytes());
    let n = bytes.len() - 2;
    let sum = rigpack_pack_toyclone::container_sum(&bytes);
    bytes[n..].copy_from_slice(&sum.to_le_bytes());
    let src = d.put("bad.tcx", &bytes);
    let doc = d.path("bad.json");
    assert_eq!(cli(&["export", &src, "--lossless", "-o", &doc]).code, OK);
    let out = d.path("out.tcx");
    let o = cli(&["import", &doc, "-o", &out, "--secrets-from", &src, "--json"]);
    assert_eq!(o.code, OK, "{}", o.err);
    let facts: Value = serde_json::from_str(&o.out).unwrap();
    assert_eq!(facts["notes"][0]["code"], "rewritten");
    assert_eq!(facts["notes"][0]["from"], 9999);
    assert_eq!(facts["notes"][0]["to"], 1734);
    assert_eq!(d.get("out.tcx")[20..22], 1734u16.to_le_bytes());
    assert!(o.err.contains("note: "), "{}", o.err);
}
