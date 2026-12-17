//! Unit tests of the lookup and edit subcommands and of the MCP lookup and doc tools (SPEC R12 to R14, R16, ADR 0031).
//! No fixture of `conformance/` is read: the input is the build from defaults of the synthetic packs, written to a
//! temporary directory.

use std::path::PathBuf;

use serde_json::{json, Value};

use rigpack_codec::defaults::Params;
use rigpack_codec::Kit;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::TOYPACKET;

use crate::mcp::tests::{Counted, PLAIN};
use crate::mcp::{call, table, Args, Ctx};
use crate::{run, Product, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);
static PRODUCT: Product = Product {
    name: "toykit",
    version: "9.8.7",
    about: "A test product",
    kit: &KIT,
    extensions: &[],
    radios: &[],
};

struct Out {
    code: u8,
    out: String,
    err: String,
}

fn cli(args: &[&str]) -> Out {
    let mut full = vec!["toykit".to_owned()];
    full.extend(args.iter().map(|s| (*s).to_owned()));
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run(&PRODUCT, &full, &mut out, &mut err);
    Out {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn json_of(o: &Out) -> Value {
    serde_json::from_str(o.out.trim()).unwrap()
}

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let p = std::env::temp_dir().join(format!("rigpack-edit-ut-{}-{name}", std::process::id()));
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
    fn has(&self, name: &str) -> bool {
        self.0.join(name).exists()
    }
    fn get(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.0.join(name)).unwrap()
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn image(pack: &str, format: &str, model: &str) -> Vec<u8> {
    let params: Params = [("model".to_owned(), json!(model))].into_iter().collect();
    KIT.build_from_defaults(pack, format, model, &params, &json!({}))
        .unwrap()
        .0
}

fn toyclone_image() -> Vec<u8> {
    image("toyclone", "tc_image", "TC1A")
}

const LIST: &str = "tc.channels";
const NEW: &str = r#"{"name": "Relay 8", "rx_hz": 145700000}"#;

/// The default image, and a document of it with the slots 0 and 1 live (made through the subcommand itself).
fn populated(d: &Dir) -> (String, String) {
    let file = d.put("base.tcimg", &toyclone_image());
    let first = cli(&[
        "channels", "set", &file, "--list", LIST, "--slot", "0", "--values", NEW,
    ]);
    assert_eq!(first.code, OK, "{}", first.err);
    let doc0 = d.put("doc0.json", first.out.as_bytes());
    let second = cli(&[
        "channels",
        "set",
        &doc0,
        "--template",
        &file,
        "--list",
        LIST,
        "--slot",
        "1",
        "--values",
        NEW,
    ]);
    assert_eq!(second.code, OK, "{}", second.err);
    let doc = d.put("doc.json", second.out.as_bytes());
    (file, doc)
}

// ---- the lookup subcommands ---------------------------------------------------------------------------------------------

#[test]
fn the_lookup_subcommands_print_text_and_the_dictionary_result_with_json() {
    let o = cli(&["lookup", "rd_ident"]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(
        o.out.contains("entries") && o.out.contains("rd_ident"),
        "{}",
        o.out
    );
    let v = json_of(&cli(&[
        "--json", "lookup", "rd_ident", "--pack", "toyclone", "--limit", "1",
    ]));
    assert_eq!(v["count"], 1);
    assert_eq!(v["entries"][0]["section"], "read_allowlist");

    let o = cli(&["search", "ident", "line"]);
    assert_eq!(o.code, OK);
    assert!(o.out.contains("hits"), "{}", o.out);
    let v = json_of(&cli(&["--json", "search", "ident", "--limit", "1"]));
    assert_eq!(v["shown"], 1);

    let o = cli(&["version"]);
    assert!(
        o.out.contains("kit 0.2.0") && o.out.contains("pack "),
        "{}",
        o.out
    );
    assert!(json_of(&cli(&["--json", "version"]))["packs"].is_array());

    let o = cli(&["describe", "toyclone", "ident_line"]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(o.out.contains("\"pack\": \"toyclone\""), "{}", o.out);
    let v = json_of(&cli(&["--json", "describe", "toyclone", "54433f0d0a"]));
    assert_eq!(v["code"], "54433f0d0a");

    let o = cli(&["link", "toyclone"]);
    assert_eq!(o.code, OK);
    assert!(o.out.contains("default_baud"), "{}", o.out);
    assert_eq!(
        json_of(&cli(&["--json", "link", "toyclone"]))["pack"],
        "toyclone"
    );
}

#[test]
fn a_lookup_error_names_its_kind_and_is_a_usage_error() {
    for args in [
        vec!["lookup", "--pack", "nosuch", "x"],
        vec!["search", "--pack", "nosuch", "x"],
        vec!["describe", "nosuch", "x"],
        vec!["link", "nosuch"],
        vec!["link", "toypacket"],
    ] {
        let o = cli(&args);
        assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
        assert!(o.out.is_empty(), "{args:?}");
    }
    assert!(cli(&["link", "toypacket"]).err.starts_with("unsupported:"));
    assert!(cli(&["lookup", "--pack", "nosuch", "x"])
        .err
        .starts_with("request:"));
    assert_eq!(
        cli(&["lookup", "x", "--limit", "many"]).code,
        NOT_IMPLEMENTED
    );
}

// ---- the edit subcommands -----------------------------------------------------------------------------------------------

#[test]
fn channels_list_takes_exactly_one_of_pack_and_input() {
    let d = Dir::new("list");
    let file = d.put("a.tcimg", &toyclone_image());
    let by_pack = cli(&["channels", "list", "--pack", "toyclone"]);
    assert_eq!(by_pack.code, OK, "{}", by_pack.err);
    assert!(by_pack.out.contains(LIST), "{}", by_pack.out);
    let by_input = cli(&["--json", "channels", "list", &file]);
    assert_eq!(by_input.code, OK, "{}", by_input.err);
    assert_eq!(json_of(&by_input)["pack"], "toyclone");
    assert_eq!(
        cli(&["channels", "list", &file, "--pack", "toyclone"]).code,
        NOT_IMPLEMENTED
    );
    assert_eq!(cli(&["channels", "list"]).code, NOT_IMPLEMENTED);
    assert_eq!(
        cli(&["channels", "list", "--pack", "nosuch"]).code,
        NOT_IMPLEMENTED
    );
}

#[test]
fn channels_list_refuses_the_options_of_other_actions() {
    let d = Dir::new("list-options");
    let file = d.put("a.tcimg", &toyclone_image());
    for (opt, val) in [
        ("at", "5"),
        ("to", "5"),
        ("items", "[]"),
        ("values", "{}"),
        ("slot", "1"),
    ] {
        let flag = format!("--{opt}");
        for base in [vec!["--pack", "toyclone"], vec![file.as_str()]] {
            let mut args = vec!["channels", "list"];
            args.extend(base);
            args.extend([flag.as_str(), val]);
            let o = cli(&args);
            assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
            assert!(o.out.is_empty(), "{args:?}");
            assert!(
                o.err
                    .contains(&format!("{flag} is not an option of channels list")),
                "{}",
                o.err
            );
        }
    }
    // an unknown action still lists the actions
    let o = cli(&["channels", "nope", "--at", "5"]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(o.err.contains("set-many"), "{}", o.err);
}

#[test]
fn the_get_actions_print_the_entries_and_the_settings() {
    let d = Dir::new("get");
    let file = d.put("a.tcimg", &toyclone_image());
    let o = cli(&["channels", "get", &file, "--list", LIST]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(o.out.contains("entries in"), "{}", o.out);
    let v = json_of(&cli(&["--json", "channels", "get", &file, "--list", LIST]));
    assert_eq!(v["count"], v["entries"].as_array().unwrap().len());
    let o = cli(&["settings", "get", &file]);
    assert_eq!(o.code, OK, "{}", o.err);
    let all = json_of(&cli(&["--json", "settings", "get", &file]));
    let first = all["settings"][0]["key"].as_str().unwrap().to_owned();
    assert!(o.out.contains(&first));
    let one = json_of(&cli(&[
        "--json",
        "settings",
        "get",
        &file,
        "--setting",
        &first,
    ]));
    assert_eq!(one["settings"].as_array().unwrap().len(), 1);
    assert_eq!(cli(&["channels", "get", &file]).code, NOT_IMPLEMENTED);
    assert_eq!(
        cli(&["channels", "get", &file, "--list", "nope"]).code,
        NOT_IMPLEMENTED
    );
    assert_eq!(
        cli(&["settings", "get", &file, "--setting", "nope"]).code,
        NOT_IMPLEMENTED
    );
}

#[test]
fn set_and_delete_write_the_edited_document_and_never_the_input() {
    let d = Dir::new("set");
    let (file, doc_file) = populated(&d);
    let (file_bytes, doc_bytes) = (d.get("base.tcimg"), d.get("doc.json"));
    let out = d.path("out.json");
    let o = cli(&[
        "channels",
        "set",
        &doc_file,
        "--template",
        &file,
        "--list",
        LIST,
        "--slot",
        "1",
        "--values",
        r#"{"name": "Relay 9"}"#,
        "-o",
        &out,
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(o.out.contains("wrote"), "{}", o.out);
    let doc: Value = serde_json::from_slice(&d.get("out.json")).unwrap();
    assert_eq!(doc["pack"], "toyclone");
    assert_eq!(
        (d.get("base.tcimg"), d.get("doc.json")),
        (file_bytes, doc_bytes.clone()),
        "the inputs are not changed"
    );
    // the document goes to stdout without -o, and as YAML with --format
    let set = [
        "channels",
        "set",
        &doc_file,
        "--template",
        &file,
        "--list",
        LIST,
        "--slot",
        "1",
        "--values",
        r#"{"name": "Relay 9"}"#,
    ];
    let o = cli(&set);
    assert_eq!(o.code, OK);
    assert_eq!(serde_json::from_str::<Value>(&o.out).unwrap(), doc);
    let mut yaml = set.to_vec();
    yaml.extend(["--format", "yaml"]);
    let o = cli(&yaml);
    assert_eq!(o.code, OK);
    assert!(o.out.contains("pack: toyclone"), "{}", o.out);
    let mut xml = set.to_vec();
    xml.extend(["--format", "xml"]);
    assert_eq!(cli(&xml).code, NOT_IMPLEMENTED);
    // with --json stdout carries the result, document included, and -o still gets the document
    let out2 = d.path("out2.json");
    let v = json_of(&cli(&[
        "--json",
        "channels",
        "delete",
        &doc_file,
        "--template",
        &file,
        "--list",
        LIST,
        "--slot",
        "0",
        "--slot",
        "1",
        "-o",
        &out2,
    ]));
    assert_eq!(v["applied"], true);
    assert_eq!(v["removed"], 2);
    assert_eq!(
        v["document"],
        serde_json::from_slice::<Value>(&d.get("out2.json")).unwrap()
    );
    // settings: a get on the document file with its template, and a set of the current value
    let setting = cli(&["--json", "settings", "get", &doc_file, "--template", &file]);
    assert_eq!(setting.code, OK, "{}", setting.err);
    let key = json_of(&setting)["settings"][0]["key"]
        .as_str()
        .unwrap()
        .to_owned();
    let current = json_of(&setting)["settings"][0]["value"].to_string();
    let o = cli(&[
        "settings",
        "set",
        &doc_file,
        "--template",
        &file,
        "--setting",
        &key,
        "--value",
        &current,
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    assert_eq!(d.get("doc.json"), doc_bytes);
}

#[test]
fn a_refused_edit_exits_with_refused_and_writes_nothing() {
    let d = Dir::new("refused");
    let file = d.put("a.tcimg", &toyclone_image());
    let out = d.path("never.json");
    let o = cli(&[
        "--json",
        "settings",
        "set",
        &file,
        "--setting",
        "scan_list",
        "--value",
        "[0, 1, 99]",
        "-o",
        &out,
    ]);
    assert_eq!(o.code, REFUSED, "{}", o.err);
    assert!(o.err.contains("dangling-reference"), "{}", o.err);
    assert_eq!(json_of(&o)["applied"], false);
    assert!(!d.has("never.json"));
}

/// The default image with the squelch set to 0 (which locks the timeout): the document and the file that holds it.
fn quiet(d: &Dir) -> (String, String, Out) {
    let file = d.put("base.tcimg", &toyclone_image());
    let o = cli(&[
        "--json",
        "settings",
        "set",
        &file,
        "--setting",
        "squelch",
        "--value",
        "0",
    ]);
    assert_eq!(o.code, OK, "{}", o.err);
    let doc = d.put("quiet.json", json_of(&o)["document"].to_string().as_bytes());
    (file, doc, o)
}

#[test]
fn a_locked_field_is_refused_with_the_code_and_both_fields_and_exits_with_refused() {
    let d = Dir::new("locked");
    let (file, doc, _) = quiet(&d);
    let out = d.path("never.json");
    let o = cli(&[
        "--json",
        "settings",
        "set",
        &doc,
        "--template",
        &file,
        "--setting",
        "timeout_s",
        "--value",
        "100",
        "-o",
        &out,
    ]);
    assert_eq!(o.code, REFUSED, "{}", o.err);
    assert!(o.err.contains("field-not-editable"), "{}", o.err);
    assert!(
        o.err.contains("timeout_s") && o.err.contains("squelch"),
        "{}",
        o.err
    );
    assert!(!o.err.contains("100"), "{}", o.err);
    let v = json_of(&o);
    assert_eq!(v["applied"], false);
    assert_eq!(v["effects"], json!([]));
    assert!(!d.has("never.json"));
    // the get action says why
    let g = cli(&[
        "settings",
        "get",
        &doc,
        "--template",
        &file,
        "--setting",
        "timeout_s",
    ]);
    assert_eq!(g.code, OK, "{}", g.err);
    assert!(g.out.contains("locked by squelch"), "{}", g.out);
    let g = cli(&[
        "--json",
        "settings",
        "get",
        &doc,
        "--template",
        &file,
        "--setting",
        "timeout_s",
    ]);
    let s = &json_of(&g)["settings"][0];
    assert_eq!(
        (s["editable"].clone(), s["blocked_by"].clone()),
        (json!(false), json!("squelch"))
    );
    assert_eq!(s["condition"]["field"], "squelch");
}

#[test]
fn an_applied_edit_reports_and_prints_each_side_effect() {
    let d = Dir::new("effects");
    let (_, _, o) = quiet(&d);
    let v = json_of(&o);
    assert_eq!(
        v["effects"],
        json!([{"target": "title", "action": "set", "old": "", "new": "OFF", "cause": "squelch"}])
    );
    let file = d.put("a.tcimg", &toyclone_image());
    let out = d.path("o.json");
    let h = cli(&[
        "settings",
        "set",
        &file,
        "--setting",
        "squelch",
        "--value",
        "0",
        "-o",
        &out,
    ]);
    assert_eq!(h.code, OK, "{}", h.err);
    assert!(h.out.contains("side effect: set title"), "{}", h.out);
    assert!(h.out.contains("caused by squelch"), "{}", h.out);
    // the document goes to stdout: the effect goes to stderr
    let h = cli(&[
        "settings",
        "set",
        &file,
        "--setting",
        "squelch",
        "--value",
        "0",
    ]);
    assert!(h.err.contains("side effect: set title"), "{}", h.err);
}

#[test]
fn set_many_prints_the_side_effects_of_each_entry() {
    let d = Dir::new("many-effects");
    let fixture = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toypacket/proto/radio_edit.tpimg"),
    )
    .unwrap();
    let file = d.put("a.tpimg", &fixture);
    let g = json_of(&cli(&[
        "--json",
        "channels",
        "get",
        &file,
        "--list",
        "tp.channels",
    ]));
    let slot = g["entries"][0]["slot"].clone();
    let items = json!([{"slot": slot, "values": {"mode": "AM"}}]).to_string();
    let args = [
        "channels",
        "set-many",
        &file,
        "--list",
        "tp.channels",
        "--items",
        &items,
    ];
    let o = cli(&args);
    assert_eq!(o.code, OK, "{}", o.err);
    // the document goes to stdout: the effects of the nested entries go to stderr
    assert!(o.err.contains("side effect: set power"), "{}", o.err);
    assert!(o.err.contains("caused by mode"), "{}", o.err);
    let out = d.path("o.json");
    let mut with_out = args.to_vec();
    with_out.extend(["-o", &out]);
    let o = cli(&with_out);
    assert_eq!(o.code, OK, "{}", o.err);
    assert!(o.out.contains("side effect: set power"), "{}", o.out);
}

#[test]
fn an_output_that_is_the_input_or_the_template_is_refused_before_anything_is_written() {
    let d = Dir::new("same");
    let (file, doc_file) = populated(&d);
    let (file_bytes, doc_bytes) = (d.get("base.tcimg"), d.get("doc.json"));
    let edit = |out: &str| {
        cli(&[
            "channels",
            "delete",
            &doc_file,
            "--template",
            &file,
            "--list",
            LIST,
            "--slot",
            "1",
            "-o",
            out,
        ])
    };
    for out in [
        doc_file.clone(),
        file.clone(),
        format!("{}/./doc.json", d.0.display()),
    ] {
        assert_eq!(edit(&out).code, NOT_IMPLEMENTED, "{out}");
        assert_eq!(
            (d.get("base.tcimg"), d.get("doc.json")),
            (file_bytes.clone(), doc_bytes.clone())
        );
    }
    // an output in a directory that does not exist is a failure of the write, not of the edit
    assert_eq!(edit(&d.path("no/such/out.json")).code, FAILED);
    assert_eq!(edit(&d.path("fresh.json")).code, OK);
}

#[test]
fn bad_arguments_of_the_edit_actions_are_usage_errors() {
    let d = Dir::new("usage");
    let file = d.put("a.tcimg", &toyclone_image());
    let text = d.put("not.txt", b"plain words, not a document");
    for args in [
        vec!["channels", "frobnicate"],
        vec!["channels", "get"],
        vec!["channels", "set", &file, "--list", LIST],
        vec!["channels", "set", &file, "--list", LIST, "--slot", "1"],
        vec![
            "channels", "set", &file, "--list", LIST, "--slot", "1", "--slot", "2", "--values",
            "{}",
        ],
        vec![
            "channels", "set", &file, "--list", LIST, "--slot", "x", "--values", "{}",
        ],
        vec![
            "channels", "set", &file, "--list", LIST, "--slot", "1", "--values", "{",
        ],
        vec!["channels", "delete", &file, "--list", LIST],
        vec!["settings", "frobnicate", &file],
        vec!["settings", "set", &file],
        vec!["settings", "set", &file, "--setting", "scan_list"],
        vec![
            "settings",
            "set",
            &file,
            "--setting",
            "scan_list",
            "--value",
            "[",
        ],
        vec!["channels", "get", &text, "--list", LIST],
    ] {
        assert_ne!(cli(&args).code, OK, "{args:?}");
    }
    assert_eq!(
        cli(&["channels", "get", &d.path("missing"), "--list", LIST]).code,
        FAILED
    );
    assert_eq!(
        cli(&[
            "channels",
            "get",
            &file,
            "--list",
            LIST,
            "--template",
            &d.path("missing")
        ])
        .code,
        FAILED
    );
}

#[test]
fn the_new_actions_run_and_their_bad_arguments_name_the_option() {
    let d = Dir::new("new-actions");
    let (file, doc) = populated(&d);
    // add, duplicate, move and set-many on a radio file and on a document with a template
    let built = d.path("built.tcimg");
    let b = cli(&["import", &doc, "-o", &built, "--secrets-from", &file]);
    assert_eq!(b.code, OK, "{}", b.err);
    for input in [
        vec![built.clone()],
        vec![doc.clone(), "--template".into(), file.clone()],
    ] {
        let run = |words: &[&str]| {
            let mut w: Vec<&str> = words.to_vec();
            w.extend(input.iter().map(String::as_str));
            cli(&w)
        };
        for (words, key) in [
            (
                vec!["--json", "channels", "add", "--list", LIST, "--values", NEW],
                "changed",
            ),
            (
                vec![
                    "--json",
                    "channels",
                    "duplicate",
                    "--list",
                    LIST,
                    "--slot",
                    "1",
                ],
                "from",
            ),
            (
                vec![
                    "--json", "channels", "move", "--list", LIST, "--slot", "1", "--to", "9",
                ],
                "to",
            ),
            (
                vec![
                    "--json",
                    "channels",
                    "set-many",
                    "--list",
                    LIST,
                    "--items",
                    r#"[{"slot": 0, "values": {"name": "A"}}]"#,
                ],
                "entries",
            ),
        ] {
            let o = run(&words);
            assert_eq!(o.code, OK, "{words:?} {input:?}: {}", o.err);
            assert!(json_of(&o).get(key).is_some(), "{words:?}");
        }
    }
    let bad: [(Vec<&str>, &str); 9] = [
        (vec!["channels", "add", &file, "--list", LIST], "--values"),
        (
            vec![
                "channels", "add", &file, "--list", LIST, "--values", NEW, "--at", "x",
            ],
            "--at",
        ),
        (
            vec![
                "channels", "add", &file, "--list", LIST, "--values", NEW, "--to", "1",
            ],
            "--to",
        ),
        (
            vec!["channels", "duplicate", &file, "--list", LIST],
            "--slot",
        ),
        (
            vec!["channels", "move", &file, "--list", LIST, "--slot", "1"],
            "--to",
        ),
        (
            vec![
                "channels", "move", &file, "--list", LIST, "--slot", "1", "--to", "y",
            ],
            "--to",
        ),
        (
            vec!["channels", "set-many", &file, "--list", LIST],
            "--items",
        ),
        (
            vec![
                "channels", "set-many", &file, "--list", LIST, "--items", "[1]",
            ],
            "--items",
        ),
        (
            vec![
                "channels", "delete", &file, "--list", LIST, "--slot", "1", "--items", "[]",
            ],
            "--items",
        ),
    ];
    for (args, option) in bad {
        let o = cli(&args);
        assert_eq!(o.code, NOT_IMPLEMENTED, "{args:?}");
        assert!(o.err.contains(option), "{args:?}: {}", o.err);
    }
    // a request error has the exit code of a request error and writes nothing
    let out = d.path("never.json");
    let o = cli(&[
        "channels", "move", &file, "--list", LIST, "--slot", "1", "--to", "1", "-o", &out,
    ]);
    assert_eq!(o.code, NOT_IMPLEMENTED);
    assert!(!std::path::Path::new(&out).exists());
    // the help and the unknown-action message list all eight actions
    let o = cli(&["channels", "frobnicate"]);
    for a in [
        "list",
        "get",
        "set",
        "delete",
        "add",
        "duplicate",
        "move",
        "set-many",
    ] {
        assert!(o.err.contains(a), "{a}: {}", o.err);
    }
}

#[test]
fn the_presentation_data_of_a_field_is_in_its_column_and_setting_only_when_declared() {
    let d = Dir::new("presentation");
    let file = d.put("a.tcimg", &toyclone_image());
    let g = json_of(&cli(&["--json", "channels", "get", &file, "--list", LIST]));
    let col = |k: &str| {
        g["columns"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["key"] == k)
            .unwrap()
            .clone()
    };
    let rx = col("rx_hz");
    assert_eq!(rx["display_unit"], "MHz");
    assert_eq!(
        rx["display_format"],
        json!({"divisor": 1000000, "decimals": 4})
    );
    assert_eq!(
        (
            rx["label"].is_string(),
            rx["group"].is_string(),
            rx["order"].is_i64()
        ),
        (true, true, true)
    );
    let tone = col("tone");
    for k in ["label", "display_unit", "display_format", "group", "order"] {
        assert!(tone.get(k).is_none(), "{k}");
    }
    let all = json_of(&cli(&["--json", "settings", "get", &file]));
    let lock = all["settings"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["key"] == "lock_code")
        .unwrap()
        .clone();
    assert!(lock.get("label").is_none() && lock.get("group").is_none());
    let groups: Vec<&Value> = all["settings"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|s| s.get("group"))
        .collect();
    assert!(groups.len() >= 2 && groups.iter().all(|g| *g == groups[0]));
}

// ---- the MCP tools -------------------------------------------------------------------------------------------------------

fn args(v: Value) -> Args {
    v.as_object().unwrap().clone()
}

fn tool(name: &str, a: Value) -> Result<Value, String> {
    tool_of(&PLAIN, name, a)
}

fn tool_of(product: &'static Product, name: &str, a: Value) -> Result<Value, String> {
    let (c, mut io) = Counted::new();
    let tools = table(product, false).unwrap();
    let mut ctx = Ctx {
        product,
        io: &mut io,
        write: None,
    };
    let r = call(&mut ctx, &tools, name, &args(a));
    assert_eq!(
        (c.opens.get(), c.listed.get()),
        (0, 0),
        "{name} opens nothing"
    );
    r
}

#[test]
fn the_lookup_tools_return_what_the_subcommands_print() {
    let v = tool(
        "lookup_key",
        json!({"key": "rd_ident", "limit": 1, "pack": "toyclone"}),
    )
    .unwrap();
    assert_eq!(v["count"], 1);
    assert!(
        tool("lookup_search", json!({"query": "ident line"})).unwrap()["shown"]
            .as_i64()
            .unwrap()
            >= 1
    );
    let v = tool(
        "lookup_command",
        json!({"pack": "toyclone", "frame": "ident_line"}),
    )
    .unwrap();
    assert_eq!(v["pack"], "toyclone");
    assert_eq!(
        tool("lookup_version", json!({})).unwrap()["packs"][0]["id"],
        "toyclone"
    );
    assert_eq!(
        tool("lookup_link", json!({"pack": "toyclone"})).unwrap()["pack"],
        "toyclone"
    );
    for (name, a) in [
        ("lookup_key", json!({"key": "x", "pack": "nosuch"})),
        ("lookup_search", json!({"query": "x", "pack": "nosuch"})),
        ("lookup_command", json!({"pack": "nosuch", "frame": "x"})),
        ("lookup_link", json!({"pack": "nosuch"})),
        ("lookup_key", json!({"key": "x", "extra": 1})),
        ("lookup_version", json!({"pack": "toyclone"})),
    ] {
        assert!(tool(name, a).is_err(), "{name}");
    }
}

#[test]
fn the_doc_tools_return_values_and_leave_the_files_alone() {
    let d = Dir::new("doc");
    let bytes = toyclone_image();
    let file = d.put("a.tcimg", &bytes);
    let before: Vec<_> = std::fs::read_dir(&d.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    let lists = tool("doc_channel_lists", json!({"pack": "toyclone"})).unwrap();
    assert_eq!(lists["lists"][0]["list"], LIST);
    assert_eq!(
        tool("doc_channel_lists", json!({"path": file})).unwrap()["pack"],
        "toyclone"
    );
    let got = tool("doc_channels_get", json!({"path": file, "list": LIST})).unwrap();
    assert_eq!(got["count"], got["entries"].as_array().unwrap().len());
    let set = tool(
        "doc_channels_set",
        json!({"path": file, "list": LIST, "slot": 1, "values": {"name": "Relay 8", "rx_hz": 145700000}}),
    )
    .unwrap();
    assert_eq!(set["applied"], true);
    assert_eq!(set["document"]["pack"], "toyclone");
    // the returned document is a document: a call with it, and the file as template, gives the same answer
    let again = tool(
        "doc_channels_get",
        json!({"document": set["document"], "template": file, "list": LIST}),
    )
    .unwrap();
    assert!(again["entries"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["name"] == "Relay 8"));
    let del = tool(
        "doc_channels_delete",
        json!({"document": set["document"], "template": file, "list": LIST, "slots": [1]}),
    )
    .unwrap();
    assert_eq!(del["applied"], true);
    let all = tool("doc_settings_get", json!({"path": file})).unwrap();
    let key = all["settings"][0]["key"].as_str().unwrap().to_owned();
    assert_eq!(
        tool("doc_settings_get", json!({"path": file, "setting": key})).unwrap()["settings"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let value = all["settings"][0]["value"].clone();
    assert_eq!(
        tool(
            "doc_settings_set",
            json!({"path": file, "setting": key, "value": value})
        )
        .unwrap()["applied"],
        true
    );
    let refused = tool(
        "doc_settings_set",
        json!({"path": file, "setting": "scan_list", "value": [0, 1, 99]}),
    )
    .unwrap();
    assert_eq!(refused["applied"], false);
    assert!(refused["document"].is_null());
    let after: Vec<_> = std::fs::read_dir(&d.0)
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(before, after, "no file was written");
    assert_eq!(d.get("a.tcimg"), bytes);
}

#[test]
fn the_doc_tools_return_the_refusal_and_the_side_effects_of_the_dependency_rules() {
    let d = Dir::new("doc-rules");
    let file = d.put("a.tcimg", &toyclone_image());
    let set = tool(
        "doc_settings_set",
        json!({"path": file, "setting": "squelch", "value": 0}),
    )
    .unwrap();
    assert_eq!(set["applied"], true);
    assert_eq!(set["effects"][0]["target"], "title");
    assert_eq!(set["effects"][0]["cause"], "squelch");
    let refused = tool(
        "doc_settings_set",
        json!({"document": set["document"], "template": file, "setting": "timeout_s", "value": 100}),
    )
    .unwrap();
    assert_eq!(refused["applied"], false);
    assert_eq!(refused["findings"][0]["code"], "field-not-editable");
    assert_eq!(refused["effects"], json!([]));
    let got = tool(
        "doc_settings_get",
        json!({"document": set["document"], "template": file, "setting": "timeout_s"}),
    )
    .unwrap();
    assert_eq!(got["settings"][0]["editable"], false);
    assert_eq!(got["settings"][0]["blocked_by"], "squelch");
    let g = tool("doc_channels_get", json!({"path": file, "list": LIST})).unwrap();
    assert_eq!(g["locked"], json!([]));
}

#[test]
fn the_doc_tools_need_exactly_one_input_and_refuse_what_is_not_one() {
    let d = Dir::new("docerr");
    let file = d.put("a.tcimg", &toyclone_image());
    let doc = tool(
        "doc_channels_set",
        json!({"path": file, "list": LIST, "slot": 1, "values": {"name": "A", "rx_hz": 145700000}}),
    )
    .unwrap()["document"]
        .clone();
    let text = d.put("not.txt", b"plain words");
    for (name, a) in [
        ("doc_channels_get", json!({"list": LIST})),
        (
            "doc_channels_get",
            json!({"list": LIST, "path": file, "document": doc}),
        ),
        ("doc_channels_get", json!({"list": LIST, "path": text})),
        (
            "doc_channels_get",
            json!({"list": LIST, "path": d.path("missing")}),
        ),
        (
            "doc_channels_get",
            json!({"list": LIST, "document": doc, "template": d.path("missing")}),
        ),
        ("doc_channels_get", json!({"list": "nope", "path": file})),
        (
            "doc_channels_get",
            json!({"list": LIST, "document": "text"}),
        ),
        ("doc_channel_lists", json!({})),
        (
            "doc_channel_lists",
            json!({"pack": "toyclone", "path": file}),
        ),
        ("doc_channel_lists", json!({"pack": "nosuch"})),
        ("doc_channel_lists", json!({"document": {"pack": 1}})),
        (
            "doc_channels_set",
            json!({"path": file, "list": LIST, "slot": "x", "values": {}}),
        ),
        (
            "doc_channels_set",
            json!({"path": file, "list": LIST, "slot": 1}),
        ),
        (
            "doc_settings_set",
            json!({"path": file, "setting": "scan_list"}),
        ),
        (
            "doc_channels_get",
            json!({"list": LIST, "path": file, "extra": 1}),
        ),
    ] {
        assert!(tool(name, a.clone()).is_err(), "{name} {a}");
    }
}

#[test]
fn every_new_tool_is_read_only_with_a_closed_schema() {
    let ro = table(&PLAIN, false).unwrap();
    let rw = table(&PLAIN, true).unwrap();
    let new = [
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
    ];
    for n in new {
        let t = ro
            .iter()
            .find(|t| t.name == n)
            .unwrap_or_else(|| panic!("{n}"));
        assert!(t.tier.starts_with("read-only"), "{n}");
        assert_eq!(t.schema["additionalProperties"], false, "{n}");
        assert!(rw.iter().any(|t| t.name == n), "{n}");
    }
    let only_write: Vec<&str> = rw
        .iter()
        .filter(|t| !ro.iter().any(|r| r.name == t.name))
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(
        only_write,
        [
            "radio_write_plan",
            "radio_write",
            "radio_restore_plan",
            "radio_restore"
        ]
    );
}

#[test]
fn the_cli_and_the_doc_tools_give_the_limits_of_the_lists_and_member_columns() {
    let file = |name: &str| {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../conformance/toypacket/files")
            .join(name)
            .to_str()
            .unwrap()
            .to_owned()
    };
    let through = |args: &[&str]| -> Value { serde_json::from_str(cli(args).out.trim()).unwrap() };
    let lists = through(&["--json", "channels", "list", "--pack", "toypacket"]);
    assert_eq!(lists["lists"][0]["limits"], json!({"minimum": 1}));
    assert_eq!(lists["lists"][1]["limits"], json!({"capacity": 6}));
    assert_eq!(
        tool_of(&PRODUCT, "doc_channel_lists", json!({"pack": "toypacket"})).unwrap(),
        lists
    );
    for (name, limits) in [
        ("image_a_basic.tpimg", json!({"capacity": 8, "minimum": 1})),
        ("image_b_wide.tpimg", json!({"capacity": 3, "minimum": 1})),
        ("image_c_narrow.tpimg", json!({"minimum": 1})),
    ] {
        let path = file(name);
        let got = through(&["--json", "channels", "get", &path, "--list", "tp.channels"]);
        assert_eq!(got["limits"], limits, "{name}");
        let args = json!({"path": path, "list": "tp.channels"});
        assert_eq!(tool_of(&PRODUCT, "doc_channels_get", args).unwrap(), got);
    }
    let path = file("image_d_lists.tpimg");
    let got = through(&["--json", "channels", "get", &path, "--list", "tp.lists"]);
    let members = got["columns"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["key"] == "members")
        .unwrap();
    assert_eq!(members["limits"], json!({"capacity": 6, "minimum": 1}));
    assert!(got.get("references").is_none());
}
