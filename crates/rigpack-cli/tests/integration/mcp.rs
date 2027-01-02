//! The MCP shell over full stdio sessions (SPEC R14, R16, G3): `rigpack_cli::mcp_with` on in-process pipes with the
//! fake radios of `conformance/` behind the one `RadioIo`. Every successful result is validated against
//! `spec/schema/mcp_results.schema.json`. No test opens a real port.

use std::io::{Read, Write};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use rigpack_cli::RadioIo;
use rigpack_conformance::assert_result;
use rigpack_pack_toypacket::driver::identity as tp_identity;

use crate::common::{
    cli, conformance, excluded_port, files, plain_port, programming_port, s, scenario, transcripts,
    Dir, Rig, PACKS, PRODUCT,
};
use crate::events::ble_rig;

const MCP_SCHEMA: &str = "mcp_results.schema.json";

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

// ---- the session driver ------------------------------------------------------------------------------------------------

#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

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

struct Client {
    tx: Sender<Vec<u8>>,
    out: Shared,
    seen: usize,
    id: u64,
    opens: Arc<AtomicUsize>,
}

impl Client {
    fn send(&mut self, v: &Value) {
        let mut b = v.to_string().into_bytes();
        b.push(b'\n');
        self.tx.send(b).unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let end = Instant::now() + Duration::from_secs(60);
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
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// The raw `result` of a tool call.
    fn raw(&mut self, name: &str, args: Value) -> Value {
        let r = self.request("tools/call", json!({"name": name, "arguments": args}));
        assert!(r["error"].is_null(), "{name}: {r}");
        r["result"].clone()
    }

    /// A tool call that must succeed: the JSON of its one text content.
    fn ok(&mut self, name: &str, args: Value) -> Value {
        let r = self.raw(name, args);
        assert_eq!(r["isError"], false, "{name}: {r}");
        let text = r["content"][0]["text"].as_str().unwrap();
        serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {text}: {e}"))
    }

    /// A tool call that must fail: its text, after the error shape is validated.
    fn err(&mut self, name: &str, args: Value) -> String {
        let r = self.raw(name, args);
        assert_result(MCP_SCHEMA, Some("error_result"), &r, name);
        r["content"][0]["text"].as_str().unwrap().to_owned()
    }

    fn names(&mut self) -> Vec<String> {
        let r = self.request("tools/list", json!({}));
        r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect()
    }

    fn opened(&self) -> usize {
        self.opens.load(Ordering::SeqCst)
    }
}

/// The rig's `RadioIo` with a counter of every opener it hands out.
fn counted(rig: &Rig) -> (RadioIo, Arc<AtomicUsize>) {
    let n = Arc::new(AtomicUsize::new(0));
    let mut io = rig.io();
    let mut stream = std::mem::replace(&mut io.stream, Box::new(|_, _, _| unreachable!()));
    let k = n.clone();
    io.stream = Box::new(move |p, set, flow| {
        k.fetch_add(1, Ordering::SeqCst);
        stream(p, set, flow)
    });
    if let Some(mut packet) = io.packet.take() {
        let k = n.clone();
        io.packet = Some(Box::new(move |set| {
            k.fetch_add(1, Ordering::SeqCst);
            packet(set)
        }));
    }
    (io, n)
}

/// What a session ended with.
struct Ended<T> {
    code: u8,
    err: String,
    value: T,
}

/// Serve `mcp` with `flags` on the calling thread, with the rig behind it, while `script` drives the client.
fn session<T: Send + 'static>(
    rig: &Rig,
    flags: &[&str],
    script: impl FnOnce(&mut Client) -> T + Send + 'static,
) -> Ended<T> {
    session_of(&PRODUCT, rig, flags, script)
}

/// [`session`] over another product.
fn session_of<T: Send + 'static>(
    product: &rigpack_cli::Product,
    rig: &Rig,
    flags: &[&str],
    script: impl FnOnce(&mut Client) -> T + Send + 'static,
) -> Ended<T> {
    let (tx, rx) = channel();
    let out = Shared::default();
    let (mut io, opens) = counted(rig);
    let mut client = Client {
        tx,
        out: out.clone(),
        seen: 0,
        id: 0,
        opens,
    };
    let thread = std::thread::spawn(move || {
        let init = client.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}),
        );
        client.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        assert_eq!(init["result"]["serverInfo"]["name"], "toykit", "{init}");
        script(&mut client)
    });
    let mut argv = vec!["toykit".to_owned(), "mcp".to_owned()];
    argv.extend(flags.iter().map(|x| (*x).to_owned()));
    let mut err = Vec::new();
    let code = rigpack_cli::mcp_with(
        product,
        &argv,
        &mut io,
        Box::new(ChanRead {
            rx,
            cur: Vec::new(),
            pos: 0,
        }),
        Box::new(out),
        &mut err,
    );
    let value = thread.join().unwrap();
    Ended {
        code,
        err: String::from_utf8(err).unwrap(),
        value,
    }
}

fn sha(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn image_of(pack: &str, name: &str) -> String {
    let doc = &scenario(pack, name)[0].0;
    s(&conformance(doc["driver"]["image"].as_str().unwrap()))
}

fn dir_len(d: &Dir, name: &str) -> usize {
    std::fs::read_dir(d.0.join(name)).unwrap().count()
}

/// The shape of a CLI result without the keys a tool adds.
fn without(v: &Value, keys: &[&str]) -> Value {
    let mut v = v.clone();
    for k in keys {
        v.as_object_mut().unwrap().remove(*k);
    }
    v
}

// ---- the tool tables ---------------------------------------------------------------------------------------------------

/// ADR 0033 WP6: `file_schema` and `file_validate` over a toy fixture's export and an invalid case, against the results schema.
#[test]
fn file_schema_and_file_validate_answer_like_the_commands() {
    let work = Dir::new("mcp-schema");
    let image = s(&files("toyclone", &["tcimg"])[0].1);
    let doc = work.path("export.json");
    assert_eq!(cli(&["export", &image, "-o", &doc]).code, 0);
    let case = conformance("toyclone/schema/wrong_type.json");
    let case_doc = work.path("case.json");
    let c: Value = serde_json::from_slice(&std::fs::read(&case).unwrap()).unwrap();
    std::fs::write(&case_doc, serde_json::to_vec(&c["document"]).unwrap()).unwrap();
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        let v = c.ok(
            "file_schema",
            json!({"format": "tc_image", "lossless": true}),
        );
        assert_result(MCP_SCHEMA, Some("file_schema"), &v, "schema");
        assert_eq!(
            v,
            cli(&["schema", "tc_image", "--lossless"]).json_lines_pretty()
        );
        let v = c.ok("file_validate", json!({"path": doc}));
        assert_result(MCP_SCHEMA, Some("file_validate"), &v, "validate");
        assert_eq!(v["valid"], true);
        let v = c.ok(
            "file_validate",
            json!({"path": case_doc, "format": "tc_image"}),
        );
        assert_result(MCP_SCHEMA, Some("file_validate"), &v, "invalid");
        assert_eq!(v["valid"], false);
        assert_eq!(v["violations"][0]["path"], "/settings/squelch");
        c.err("file_schema", json!({"format": "no_such_format"}));
        c.err("file_validate", json!({"path": "/nonexistent/doc.json"}));
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn lists_the_tools_per_flag_set() {
    let backup = Dir::new("mcp-list");
    let b = backup.path("");
    for flags in [vec![], vec!["--read-only"]] {
        let rig = Rig::none();
        let e = session(&rig, &flags, |c| {
            let before = c.names();
            c.err("file_detect", json!({"path": "/nonexistent/f"}));
            let again = c.names();
            assert_eq!(before, again);
            before
        });
        assert_eq!(e.code, 0, "{}", e.err);
        let mut want: Vec<String> = READ_ONLY.iter().map(|n| (*n).to_owned()).collect();
        let mut got = e.value;
        want.sort();
        got.sort();
        assert_eq!(got, want, "{flags:?}");
    }
    let rig = Rig::none();
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], |c| c.names());
    assert_eq!(e.code, 0, "{}", e.err);
    let mut want: Vec<String> = READ_ONLY.iter().map(|n| (*n).to_owned()).collect();
    want.extend([
        "radio_write_plan".to_owned(),
        "radio_write".to_owned(),
        "radio_restore_plan".to_owned(),
        "radio_restore".to_owned(),
    ]);
    let mut got = e.value;
    want.sort();
    got.sort();
    assert_eq!(got, want);
}

#[test]
fn the_unregistered_tools_are_unknown_in_both_tiers() {
    let backup = Dir::new("mcp-unknown");
    let b = backup.path("");
    for flags in [vec![], vec!["--allow-write", "--backup-dir", &b]] {
        let rig = Rig::none();
        let e = session(&rig, &flags, |c| {
            for name in [
                "spec_version",
                "dict_lookup",
                "channels_get",
                "settings_set",
                "radio_get_setting",
                "radio_set_setting",
            ] {
                let r = c.request("tools/call", json!({"name": name, "arguments": {}}));
                assert!(r["error"].is_object(), "{name}: {r}");
            }
            c.opened()
        });
        assert_eq!((e.code, e.value), (0, 0), "{}", e.err);
    }
}

#[test]
fn the_server_names_the_product_and_the_tier() {
    let rig = Rig::none();
    let e = session(&rig, &[], |c| {
        c.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}),
        )["result"]
            .clone()
    });
    let info = e.value;
    assert_eq!(info["serverInfo"]["name"], "toykit");
    assert_eq!(info["serverInfo"]["version"], "0.0.1");
    let text = info["instructions"].as_str().unwrap();
    assert!(text.contains("read-only") && !text.to_lowercase().contains("yaesu"));
}

// ---- the file tools ----------------------------------------------------------------------------------------------------

fn region_keys(path: &str) -> Vec<String> {
    let o = cli(&["dump", path, "no_such_region"]);
    let list = o.err.split("are: ").nth(1).expect("the keys are listed");
    list.trim().split(", ").map(str::to_owned).collect()
}

#[test]
fn every_file_tool_equals_its_command_on_every_fixture() {
    let mut fixtures: Vec<(String, String)> = Vec::new();
    for (pack, exts) in PACKS {
        for (name, path) in files(pack, exts) {
            fixtures.push((format!("{pack}/{name}"), s(&path)));
        }
    }
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        let work = Dir::new("mcp-files");
        for (name, p) in &fixtures {
            let o = cli(&["detect", "--json", p]);
            let v = c.ok("file_detect", json!({"path": p}));
            assert_result(MCP_SCHEMA, Some("file_detect"), &v, name);
            assert_eq!(v, o.json_lines()[0], "{name}");

            let o = cli(&["info", "--json", p]);
            let v = c.ok("file_info", json!({"path": p}));
            assert_result(MCP_SCHEMA, Some("file_info"), &v, name);
            assert_eq!(v, o.json_lines()[0], "{name}");

            let o = cli(&["check", "--json", p]);
            let v = c.ok("file_check", json!({"path": p}));
            assert_result(MCP_SCHEMA, Some("file_check"), &v, name);
            assert_eq!(
                without(&v, &["ok", "file"]),
                without(&o.json_lines()[0], &["ok"]),
                "{name}"
            );
            assert_eq!(v["ok"], o.code == 0, "{name}");
            let v = c.ok("file_check", json!({"path": p, "strict": true}));
            assert_result(MCP_SCHEMA, Some("file_check"), &v, name);

            let v = c.ok("file_diff", json!({"old": p, "new": p}));
            assert_result(MCP_SCHEMA, Some("file_diff"), &v, name);
            assert_eq!(v["differs"], false);

            for key in region_keys(p) {
                let o = cli(&["dump", "--json", p, &key]);
                let v = c.ok("file_dump", json!({"path": p, "region": key}));
                assert_result(MCP_SCHEMA, Some("file_dump"), &v, &format!("{name} {key}"));
                assert_eq!(v, o.json_lines()[0], "{name} {key}");
                let d = cli(&["dump", "--decoded", "--json", p, &key]);
                if d.code == 0 {
                    let v = c.ok(
                        "file_dump",
                        json!({"path": p, "region": key, "decoded": true}),
                    );
                    assert_eq!(v, d.json_lines()[0], "{name} {key} decoded");
                } else {
                    c.err(
                        "file_dump",
                        json!({"path": p, "region": key, "decoded": true}),
                    );
                }
            }

            // export: text without an output, a new file with one; both formats
            let v = c.ok("file_export", json!({"path": p}));
            assert_result(MCP_SCHEMA, Some("file_export"), &v, name);
            assert_eq!(v["format"], "yaml");
            let tag = name.replace('/', "-");
            let (doc, secrets) = (
                work.path(&format!("{tag}.json")),
                work.path(&format!("{tag}.sec")),
            );
            let v = c.ok(
                "file_export",
                json!({"path": p, "output": doc, "lossless": true, "secrets": secrets}),
            );
            assert_result(MCP_SCHEMA, Some("file_export"), &v, name);
            let want = cli(&[
                "export",
                p,
                "--lossless",
                "-o",
                &work.path(&format!("{tag}.cli.json")),
            ]);
            assert_eq!(want.code, 0);
            assert_eq!(v["bytes"], work.get(&format!("{tag}.json")).len());
            let yml = work.path(&format!("{tag}.yaml"));
            let v = c.ok(
                "file_export",
                json!({"path": p, "output": yml, "format": "yaml"}),
            );
            assert_result(MCP_SCHEMA, Some("file_export"), &v, name);

            // import of the lossless export gives the fixture bytes
            let built = work.path(&format!("{tag}.bin"));
            let mut a = json!({"document": doc, "output": built});
            if work.has(&format!("{tag}.sec")) {
                a["secrets"] = json!(secrets);
            }
            let v = c.ok("file_import", a);
            assert_result(MCP_SCHEMA, Some("file_import"), &v, name);
            assert_eq!(
                work.get(&format!("{tag}.bin")),
                std::fs::read(p).unwrap(),
                "{name}"
            );
            assert_eq!(v["output"], built);
        }
        // convert: a recorded case
        let case = conformance("toyclone/convert/container_to_image_defaults");
        let out = work.path("converted.bin");
        let v = c.ok(
            "convert",
            json!({"input": s(&case.join("source.tcx")), "to_pack": "toyclone", "to": "tc_image",
                   "model": "TC1A", "param": ["model=TC1A"], "output": out}),
        );
        assert_result(MCP_SCHEMA, Some("convert"), &v, "convert");
        assert_eq!(
            work.get("converted.bin"),
            std::fs::read(case.join("expected.bin")).unwrap()
        );
        fixtures.len()
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(e.value >= 10);
}

#[test]
fn a_file_that_is_not_recognised_gives_the_commands_diagnostic() {
    let d = Dir::new("mcp-unrecognised");
    std::fs::write(d.0.join("junk"), b"not a radio file").unwrap();
    let junk = d.path("junk");
    let diag = cli(&["detect", "--json", &junk]).err.trim().to_owned();
    assert!(!diag.is_empty());
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        let t = c.err("file_detect", json!({"path": junk}));
        assert_eq!(t, diag);
        // a value that starts with a dash is a value, not an option
        let t = c.err("file_detect", json!({"path": "--live"}));
        assert!(
            t.contains("--live") && !t.contains("unexpected argument"),
            "{t}"
        );
        // a bad argument runs nothing
        for bad in [
            json!({"path": 1}),
            json!({}),
            json!({"path": "p", "extra": true}),
        ] {
            let r = c.raw("file_detect", bad);
            assert_eq!(r["isError"], true);
        }
    });
    assert_eq!(e.code, 0);
}

#[test]
fn a_tool_that_writes_a_document_refuses_an_existing_output_without_force() {
    let d = Dir::new("mcp-force");
    let src = s(&files("toyclone", &["tcimg"])[0].1);
    std::fs::write(d.0.join("out.json"), b"keep").unwrap();
    std::fs::create_dir(d.0.join("dir")).unwrap();
    let (out, dir) = (d.path("out.json"), d.path("dir"));
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        let t = c.err("file_export", json!({"path": src, "output": out}));
        assert!(t.contains("exists already"), "{t}");
        assert_eq!(std::fs::read(&out).unwrap(), b"keep");
        let t = c.err(
            "file_export",
            json!({"path": src, "output": dir, "force": true}),
        );
        assert!(t.contains("is a directory"), "{t}");
        let v = c.ok(
            "file_export",
            json!({"path": src, "output": out, "force": true}),
        );
        assert_result(MCP_SCHEMA, Some("file_export"), &v, "export");
        assert_ne!(std::fs::read(&out).unwrap(), b"keep");
        let t = c.err("file_import", json!({"document": out, "output": out}));
        assert!(t.contains("exists already"), "{t}");
        let t = c.err(
            "convert",
            json!({"input": src, "to_pack": "toyclone", "to": "tc_image", "output": out}),
        );
        assert!(t.contains("exists already"), "{t}");
    });
    assert_eq!(e.code, 0);
}

/// ADR 0050: the import of a document with a wrong load length returns one `rewritten` note, in the CLI and in the
/// tool, and no secret value shows in a note, a finding or the text output.
#[test]
fn an_import_with_a_wrong_load_length_returns_the_rewritten_note_in_the_cli_and_the_tool() {
    let bad = s(&conformance("toyclone/check/load_length_wrong.tcx"));
    let clean = s(&conformance("toyclone/files/container_a.tcx"));
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        let work = Dir::new("mcp-rewritten");
        let doc = work.path("doc.json");
        assert_eq!(cli(&["export", &bad, "--lossless", "-o", &doc]).code, 0);
        let want = json!([{
            "code": "rewritten", "path": "container.load_len", "from": 9999, "to": 1734,
        }]);
        let slim = |v: &Value| -> Value {
            Value::Array(
                v.as_array()
                    .unwrap()
                    .iter()
                    .map(|n| {
                        json!({"code": n["code"], "path": n["path"], "from": n["from"], "to": n["to"]})
                    })
                    .collect(),
            )
        };
        // the command, in JSON and in text
        let out = work.path("cli.tcx");
        let o = cli(&["import", &doc, "-o", &out, "--secrets-from", &bad, "--json"]);
        assert_eq!(o.code, 0, "{}", o.err);
        let facts = o.json_lines().remove(0);
        assert_eq!(slim(&facts["notes"]), want);
        assert_eq!(work.get("cli.tcx")[20..22], 1734u16.to_le_bytes());
        let text = work.path("text.tcx");
        let o = cli(&["import", &doc, "-o", &text, "--secrets-from", &bad]);
        assert_eq!(o.code, 0, "{}", o.err);
        let notes: Vec<&str> = o.err.lines().filter(|l| l.starts_with("note:")).collect();
        assert_eq!(notes.len(), 1, "{}", o.err);
        assert!(notes[0].contains("9999") && notes[0].contains("1734"));
        for t in [&o.out, &o.err, &facts.to_string()] {
            assert!(!t.contains("1234"), "{t}");
        }
        // the tool
        let built = work.path("tool.tcx");
        let v = c.ok(
            "file_import",
            json!({"document": doc, "output": built, "secrets_from": bad}),
        );
        assert_result(MCP_SCHEMA, Some("file_import"), &v, "rewritten");
        assert_eq!(slim(&v["notes"]), want);
        assert!(!v.to_string().contains("1234"));
        // a clean container has no note
        let cdoc = work.path("clean.json");
        assert_eq!(cli(&["export", &clean, "--lossless", "-o", &cdoc]).code, 0);
        let v = c.ok(
            "file_import",
            json!({"document": cdoc, "output": work.path("clean.tcx"), "secrets_from": clean}),
        );
        assert_eq!(v["notes"], json!([]));
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

/// R20.10: `file_import` refuses a document with a planted value and the result holds the key path and the reason, not
/// the value; a planted secret of a secrets document shows nowhere.
#[test]
fn file_import_refusals_hold_no_planted_value() {
    const MARK: &str = "ZQXMARK";
    let work = Dir::new("mcp-import-quote");
    let src = conformance("toyclone/files/image_a_basic.lossless.json");
    let base: Value = serde_json::from_slice(&std::fs::read(src).unwrap()).unwrap();
    let mut cases: Vec<(String, Value, &str)> = Vec::new();
    for (name, edit, place) in [
        (
            "name",
            json!({"channels": {"3": {"name": format!("{MARK}{MARK}")}}}),
            "channels[3]",
        ),
        (
            "mode",
            json!({"channels": {"2": {"mode": MARK}}}),
            "channels[2]",
        ),
        ("int", json!({"settings": {"squelch": MARK}}), "squelch"),
    ] {
        let mut doc = base.clone();
        for (section, change) in edit.as_object().unwrap() {
            for (k, v) in change.as_object().unwrap() {
                match k.parse::<usize>() {
                    Ok(i) => {
                        for (f, x) in v.as_object().unwrap() {
                            doc[section.as_str()][i][f.as_str()] = x.clone();
                        }
                    }
                    Err(_) => doc[section.as_str()][k.as_str()] = v.clone(),
                }
            }
        }
        cases.push((name.to_owned(), doc, place));
    }
    let secrets = work.path("secrets.json");
    std::fs::write(
        &secrets,
        json!({"radio": "TC-1", "secrets": {"settings.lock_code": 1234}}).to_string(),
    )
    .unwrap();
    let planted = work.path("planted-secret.json");
    std::fs::write(
        &planted,
        json!({"radio": "TC-1", "secrets": {"settings.lock_code": MARK}}).to_string(),
    )
    .unwrap();
    let mut files = Vec::new();
    for (name, doc, place) in &cases {
        let path = work.path(&format!("{name}.json"));
        std::fs::write(&path, doc.to_string()).unwrap();
        files.push((path, *place));
    }
    let clean = work.path("clean.json");
    std::fs::write(&clean, base.to_string()).unwrap();
    let rig = Rig::none();
    let out = work.path("never.bin");
    let e = session(&rig, &[], move |c| {
        for (path, place) in &files {
            let t = c.err(
                "file_import",
                json!({"document": path, "output": out, "secrets": secrets}),
            );
            assert!(!t.contains(MARK), "{t}");
            assert!(t.contains(place), "{t}");
        }
        let t = c.err(
            "file_import",
            json!({"document": clean, "output": out, "secrets": planted}),
        );
        assert!(!t.contains(MARK), "{t}");
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(!work.has("never.bin"));
}

// ---- the radio tools ---------------------------------------------------------------------------------------------------

#[test]
fn radio_identify_without_a_port_uses_the_one_programming_port_and_refuses_several() {
    let mut rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    rig.ports = vec![plain_port("/dev/x"), programming_port("/dev/pick")];
    let e = session(&rig, &[], |c| {
        let v = c.ok("radio_identify", json!({"radio": "toyclone"}));
        assert_result(MCP_SCHEMA, Some("radio_identify"), &v, "identify");
        assert_eq!(c.opened(), 1);
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(rig.asked.borrow().as_slice(), ["/dev/pick"]);
    let mut rig = Rig::new(transcripts("toyclone", "identify"), vec![]);
    rig.ports = vec![programming_port("/dev/a"), programming_port("/dev/b")];
    let e = session(&rig, &[], |c| {
        let t = c.err("radio_identify", json!({"radio": "toyclone"}));
        assert!(t.contains("2 programming"), "{t}");
        assert_eq!(c.opened(), 0);
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(rig.asked.borrow().is_empty());
}

#[test]
fn the_write_tools_need_an_explicit_port_even_with_one_programming_port() {
    let backup = Dir::new("mcp-write-noport");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let mut rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    rig.ports = vec![programming_port("/dev/only")];
    let image = path_of_image("toyclone");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let t = c.err("radio_write_plan", json!({"file": image}));
        assert!(t.contains("port"), "{t}");
        assert_eq!(c.opened(), 0);
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(rig.asked.borrow().is_empty());
    assert!(rig.sent().is_empty());
}

fn path_of_image(pack: &str) -> String {
    let doc = &scenario(pack, "success")[0].0;
    conformance(doc["driver"]["image"].as_str().unwrap())
        .to_string_lossy()
        .into_owned()
}

#[test]
fn radio_list_ports_and_radio_read_go_through_the_cli_on_the_fakes() {
    let d = Dir::new("mcp-read");
    let mut rig = Rig::new(
        transcripts("toyclone", "success")[..1].to_vec(),
        transcripts("toypacket", "success")[..1].to_vec(),
    );
    rig.ports = vec![
        programming_port("/dev/fake"),
        excluded_port("toy-modem1"),
        plain_port("/dev/c"),
    ];
    let tp_model =
        tp_identity(&std::fs::read(conformance("toypacket/proto/radio_normal.tpimg")).unwrap())
            .unwrap()
            .model;
    let (tc_out, tp_out) = (d.path("tc.img"), d.path("tp.img"));
    let e = session(&rig, &[], move |c| {
        let ports = c.ok("radio_list_ports", json!({}));
        assert_result(MCP_SCHEMA, Some("radio_list_ports"), &ports, "ports");
        assert_eq!(ports["ports"][0]["name"], "/dev/fake");
        assert_eq!(ports["ports"].as_array().unwrap().len(), 3);
        let classes: Vec<&str> = ports["ports"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p["class"].as_str().unwrap())
            .collect();
        assert_eq!(classes, ["programming", "excluded", "unclassified"]);
        for id in ["f00d", "beef", "0001", "0002", "Toy Modem"] {
            assert!(!ports.to_string().contains(id), "{id}");
        }
        let none = c.err(
            "radio_read",
            json!({"radio": "nope", "model": "m", "output": "/nonexistent/out"}),
        );
        assert!(!none.is_empty());
        assert_eq!(c.opened(), 0);
        let v = c.ok(
            "radio_read",
            json!({"radio": "toyclone", "model": "TC1A", "port": "/dev/fake", "output": tc_out}),
        );
        assert_result(MCP_SCHEMA, Some("radio_read"), &v, "read tc");
        let v = c.ok(
            "radio_read",
            json!({"radio": "toypacket", "model": tp_model, "output": tp_out}),
        );
        assert_result(MCP_SCHEMA, Some("radio_read"), &v, "read tp");
        // the output is new: a second read to the same path is refused
        let t = c.err(
            "radio_read",
            json!({"radio": "toypacket", "model": tp_model, "output": tp_out}),
        );
        assert!(t.contains("exists already"));
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(
        d.get("tc.img"),
        std::fs::read(conformance("toyclone/files/image_a_basic.tcimg")).unwrap()
    );
    assert_eq!(
        d.get("tp.img"),
        std::fs::read(conformance("toypacket/proto/radio_normal.tpimg")).unwrap()
    );
    assert!(rig
        .sent()
        .iter()
        .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
}

fn packet_session(rel: &str) -> rigpack_io::Transcript {
    let text = std::fs::read(conformance(rel)).unwrap();
    rigpack_io::Transcript::from_json(&serde_json::from_slice(&text).unwrap()).unwrap()
}

#[test]
fn radio_read_diagnostic_and_radio_read_record_go_through_the_cli_on_the_fakes() {
    let tp_model =
        tp_identity(&std::fs::read(conformance("toypacket/proto/radio_normal.tpimg")).unwrap())
            .unwrap()
            .model;
    for flags in [vec![], vec!["--allow-write"]] {
        let rig = Rig::new(
            vec![],
            vec![packet_session("toypacket/record/record_2_1/01-record.json")],
        );
        let m = tp_model.clone();
        let flags_text = format!("{flags:?}");
        let e = session(&rig, &flags, move |c| {
            let names = c.names();
            for n in ["radio_read_diagnostic", "radio_read_record"] {
                assert!(names.iter().any(|x| x == n), "{n}");
            }
            // a bad value is a tool error and nothing is opened
            let t = c.err(
                "radio_read_diagnostic",
                json!({"radio": "toypacket", "model": m, "region": -1}),
            );
            assert!(t.contains("region"), "{t}");
            let t = c.err(
                "radio_read_record",
                json!({"radio": "toypacket", "model": m, "id": "x"}),
            );
            assert!(t.contains("id"), "{t}");
            assert_eq!(c.opened(), 0);
            let v = c.ok(
                "radio_read_record",
                json!({"radio": "toypacket", "model": m, "id": 2, "sub": 1}),
            );
            assert_result(MCP_SCHEMA, Some("radio_read_record"), &v, "record");
            assert_eq!(v["hex"], "4600650072006e007a006f006e00650001030108");
            assert_eq!((v["id"].as_u64(), v["sub"].as_u64()), (Some(2), Some(1)));
        });
        assert_eq!(e.code, 0, "{flags_text}: {}", e.err);
        assert!(rig
            .sent()
            .iter()
            .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
    }
    // the diagnostic read saves its blob in the product's default backup folder of the rig
    let rig = Rig::new(
        vec![],
        vec![packet_session(
            "toypacket/diagnostic/region_1/01-diagnostic.json",
        )],
    );
    let default = rig.default_backups();
    let m = tp_model;
    let e = session(&rig, &[], move |c| {
        let v = c.ok(
            "radio_read_diagnostic",
            json!({"radio": "toypacket", "model": m, "region": 1}),
        );
        assert_result(MCP_SCHEMA, Some("radio_read_diagnostic"), &v, "diagnostic");
        assert_eq!(v["region"], 1);
        v["file"].as_str().unwrap().to_owned()
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(
        std::path::Path::new(&e.value).starts_with(&default),
        "{}",
        e.value
    );
    assert_eq!(
        std::fs::read(&e.value).unwrap(),
        std::fs::read(conformance("toypacket/diagnostic/region_1.bin")).unwrap()
    );
}

#[test]
fn radio_files_list_and_export_go_through_the_cli_on_the_fakes_and_no_delete_tool_exists() {
    let tp_model =
        tp_identity(&std::fs::read(conformance("toypacket/proto/radio_normal.tpimg")).unwrap())
            .unwrap()
            .model;
    let out = std::env::temp_dir().join(format!("rigpack-mcp-files-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&out);
    std::fs::create_dir_all(&out).unwrap();
    let dir = out.to_string_lossy().into_owned();
    for flags in [vec![], vec!["--allow-write"]] {
        let rig = Rig::new(
            vec![],
            vec![
                packet_session("toypacket/files/list/01-files.json"),
                packet_session("toypacket/files/export_0/01-files.json"),
            ],
        );
        let (m, d) = (tp_model.clone(), dir.clone());
        let e = session(&rig, &flags, move |c| {
            let names = c.names();
            for n in ["radio_files_list", "radio_files_export"] {
                assert!(names.iter().any(|x| x == n), "{n}");
            }
            assert!(!names
                .iter()
                .any(|x| x.contains("delete") && x.starts_with("radio_")));
            assert!(!names.iter().any(|x| x.starts_with("radio_files_")
                && x != "radio_files_list"
                && x != "radio_files_export"));
            let v = c.ok(
                "radio_files_list",
                json!({"radio": "toypacket", "model": m}),
            );
            assert_result(MCP_SCHEMA, Some("radio_files_list"), &v, "files");
            assert_eq!(v["entries"][1]["name"], "beta.dat");
            let v = c.ok(
                "radio_files_export",
                json!({"radio": "toypacket", "model": m, "entry": 0, "out_dir": d}),
            );
            assert_result(MCP_SCHEMA, Some("radio_files_export"), &v, "file-export");
            assert_eq!(
                std::fs::read(v["path"].as_str().unwrap()).unwrap(),
                std::fs::read(conformance("toypacket/files/entry_0.bin")).unwrap()
            );
            // a bad entry is a tool error; an unlisted delete tool is the server's unknown-tool error
            let t = c.err(
                "radio_files_export",
                json!({"radio": "toypacket", "model": m, "entry": -1, "out_dir": d}),
            );
            assert!(t.contains("entry"), "{t}");
            let opened = c.opened();
            let r = c.request(
                "tools/call",
                json!({"name": "radio_files_delete", "arguments": {"radio": "toypacket", "model": m}}),
            );
            assert_eq!(r["error"]["code"], -32602, "{r}");
            assert!(
                r["error"]["message"]
                    .as_str()
                    .unwrap()
                    .contains("unknown tool"),
                "{r}"
            );
            assert_eq!(c.opened(), opened);
        });
        assert_eq!(e.code, 0, "{flags:?}: {}", e.err);
        assert!(rig
            .sent()
            .iter()
            .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
        let _ = std::fs::remove_file(out.join("alpha.dat"));
    }
    let _ = std::fs::remove_dir_all(&out);
}

#[test]
fn radio_device_info_leaves_private_entries_out_unless_asked_and_validates() {
    let tp_model =
        tp_identity(&std::fs::read(conformance("toypacket/proto/radio_normal.tpimg")).unwrap())
            .unwrap()
            .model;
    let expected: serde_json::Value = serde_json::from_slice(
        &std::fs::read(conformance("toypacket/device_info/ok/expected.json")).unwrap(),
    )
    .unwrap();
    for flags in [vec![], vec!["--allow-write"]] {
        for (args_extra, key) in [
            (json!({}), "without_private"),
            (json!({"include_private": false}), "without_private"),
            (json!({"include_private": true}), "with_private"),
        ] {
            let rig = Rig::new(
                vec![],
                (1..=3)
                    .map(|n| {
                        packet_session(&format!("toypacket/device_info/ok/{n:02}-record.json"))
                    })
                    .collect(),
            );
            let (m, want, extra) = (tp_model.clone(), expected[key].clone(), args_extra.clone());
            let e = session(&rig, &flags, move |c| {
                assert!(c.names().iter().any(|x| x == "radio_device_info"));
                let t = c.err(
                    "radio_device_info",
                    json!({"radio": "toypacket", "model": m, "include_private": "yes"}),
                );
                assert!(t.contains("include_private"), "{t}");
                assert_eq!(c.opened(), 0);
                let mut a = json!({"radio": "toypacket", "model": m});
                for (k, v) in extra.as_object().unwrap() {
                    a[k] = v.clone();
                }
                let v = c.ok("radio_device_info", a);
                assert_result(MCP_SCHEMA, Some("radio_device_info"), &v, "device info");
                assert_eq!(v, want);
                let text = v.to_string();
                assert_eq!(text.contains("SN4711"), key == "with_private");
            });
            assert_eq!(e.code, 0, "{key}: {}", e.err);
            assert!(rig
                .sent()
                .iter()
                .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
        }
    }
}

#[test]
fn radio_identify_goes_through_the_cli_on_the_fakes_and_fails_like_it() {
    let rig = Rig::new(
        transcripts("toyclone", "identify"),
        transcripts("toypacket", "identify"),
    );
    let e = session(&rig, &[], |c| {
        // a serial radio without a port is a tool error and nothing is opened
        let t = c.err("radio_identify", json!({"radio": "toyclone"}));
        assert!(t.contains("--port"), "{t}");
        assert_eq!(c.opened(), 0);
        let v = c.ok(
            "radio_identify",
            json!({"radio": "toyclone", "port": "/dev/fake"}),
        );
        assert_result(MCP_SCHEMA, Some("radio_identify"), &v, "identify tc");
        assert_eq!(v["identity"]["model"], "TC1A");
        assert_eq!(
            v["details"],
            json!({"radio": "toyclone", "port": "/dev/fake"})
        );
        let v = c.ok("radio_identify", json!({"radio": "toypacket"}));
        assert_result(MCP_SCHEMA, Some("radio_identify"), &v, "identify tp");
        assert_eq!(v["details"], json!({"radio": "toypacket"}));
        // two radios and none named is a tool error
        assert!(!c.err("radio_identify", json!({})).is_empty());
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(rig
        .sent()
        .iter()
        .all(|(p, _)| *p == rigpack_proto::GatePath::Read));
}

#[test]
fn radio_identify_is_listed_in_both_tiers() {
    let backup = Dir::new("mcp-identify-tiers");
    let b = backup.path("");
    for flags in [vec![], vec!["--allow-write", "--backup-dir", &b]] {
        let rig = Rig::none();
        let e = session(&rig, &flags, |c| c.names());
        assert_eq!(e.code, 0, "{}", e.err);
        assert!(e.value.iter().any(|n| n == "radio_identify"), "{flags:?}");
    }
}

// ---- the write tier ----------------------------------------------------------------------------------------------------

fn write_session(pack: &str, rig: &Rig, backup: &Dir) -> Ended<()> {
    let image = image_of(pack, "success");
    let bytes = std::fs::read(&image).unwrap();
    let want_sha = sha(&bytes);
    let b = backup.path("bk");
    let port = if pack == "toyclone" {
        Some("/dev/fake")
    } else {
        None
    };
    let dir = backup.0.join("bk");
    session(rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let mut plan_args = json!({"file": image});
        if let Some(p) = port {
            plan_args["port"] = json!(p);
        }
        let plan = c.ok("radio_write_plan", plan_args);
        assert_result(MCP_SCHEMA, Some("radio_write_plan"), &plan, "plan");
        assert_eq!(plan["token_valid_seconds"], 600);
        assert_eq!(plan["file_sha256"], want_sha);
        assert_eq!(plan["plan_digest"].as_str().unwrap().len(), 64);
        assert_eq!(c.opened(), 0, "a plan opens nothing");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        assert!(token.len() >= 32 && token.chars().all(|ch| ch.is_ascii_hexdigit()));
        let done = c.ok("radio_write", json!({"token": token}));
        assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
        assert_eq!(done["kind"], "written");
        // P49: the exact payload and the plan are stored next to the backup and named in the result
        let stored = &done["stored_payload"];
        let payload = std::fs::read(stored["payload"].as_str().unwrap()).unwrap();
        assert_eq!(stored["sha256"], sha(&payload));
        assert!(std::path::Path::new(stored["plan"].as_str().unwrap()).starts_with(&dir));
        let opened = c.opened();
        assert!(opened > 0);
        assert!(
            std::fs::read_dir(&dir).unwrap().count() > 0,
            "a backup was kept"
        );
        // the token is single use: a second try opens nothing
        let again = c.err("radio_write", json!({"token": token}));
        assert!(again.contains("unknown plan token"), "{again}");
        assert_eq!(c.opened(), opened);
    })
}

#[test]
fn a_toyclone_plan_then_write_succeeds_on_the_fake_radio() {
    let backup = Dir::new("mcp-write-tc");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let e = write_session("toyclone", &rig, &backup);
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(!rig.sent().is_empty());
    assert!(!e.err.contains("token"));
}

#[test]
fn a_toypacket_plan_then_write_succeeds_on_the_fake_packet_radio() {
    let backup = Dir::new("mcp-write-tp");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let rig = Rig::new(vec![], transcripts("toypacket", "success"));
    let e = write_session("toypacket", &rig, &backup);
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(!rig.sent().is_empty());
}

#[test]
fn every_write_tool_is_refused_before_any_frame_reaches_the_transport() {
    let backup = Dir::new("mcp-refuse");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let work = Dir::new("mcp-refuse-work");
    let image = image_of("toyclone", "success");
    let copy = work.path("img.bin");
    std::fs::copy(&image, &copy).unwrap();
    let junk = work.path("junk");
    std::fs::write(&junk, b"not an image").unwrap();
    let rig = Rig::new(
        transcripts("toyclone", "success"),
        transcripts("toypacket", "success"),
    );
    let bk = backup.0.join("bk");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        // no plan: an unknown token
        let t = c.err(
            "radio_write",
            json!({"token": "0123456789abcdef0123456789abcdef"}),
        );
        assert!(t.contains("unknown plan token"));
        // a plan the dry run refuses issues no token
        for bad in [
            json!({"file": junk, "radio": "toyclone"}),
            json!({"file": junk}),
            json!({"file": "/nonexistent/img"}),
            json!({"file": image, "radio": "nope"}),
            json!({"file": image, "port": ""}),
        ] {
            let t = c.err("radio_write_plan", bad);
            assert!(t.contains("Nothing was opened or sent"), "{t}");
        }
        // a used token, and a token whose file changed
        let plan = c.ok(
            "radio_write_plan",
            json!({"file": copy, "port": "/dev/fake"}),
        );
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        let mut bytes = std::fs::read(&copy).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        std::fs::write(&copy, &bytes).unwrap();
        let t = c.err("radio_write", json!({"token": token}));
        assert!(t.contains("has changed since the plan"), "{t}");
        let t = c.err("radio_write", json!({"token": token}));
        assert!(t.contains("unknown plan token"), "{t}");
        assert_eq!(c.opened(), 0, "no opener was called");
        assert_eq!(
            std::fs::read_dir(&bk).unwrap().count(),
            0,
            "no backup was made"
        );
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(rig.opens(), 0);
    assert!(rig.sent().is_empty());
}

#[test]
fn on_a_read_only_server_the_write_tools_are_unknown_and_nothing_opens() {
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let image = image_of("toyclone", "success");
    let e = session(&rig, &[], move |c| {
        for (name, a) in [
            ("radio_write_plan", json!({"file": image})),
            ("radio_write", json!({"token": "x"})),
        ] {
            let r = c.request("tools/call", json!({"name": name, "arguments": a}));
            assert!(r["error"].is_object(), "{name}: {r}");
        }
    });
    assert_eq!(e.code, 0);
    assert_eq!((rig.opens(), rig.sent().len()), (0, 0));
}

#[test]
fn a_driver_refusal_in_the_live_write_is_a_tool_error_and_the_token_is_gone() {
    let backup = Dir::new("mcp-driver-refusal");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let rig = Rig::new(
        scenario("toyclone", "model_mismatch")
            .into_iter()
            .map(|(_, t)| t)
            .collect(),
        vec![],
    );
    let image = image_of("toyclone", "model_mismatch");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let plan = c.ok(
            "radio_write_plan",
            json!({"file": image, "port": "/dev/fake"}),
        );
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        let t = c.err("radio_write", json!({"token": token}));
        assert!(t.contains("exit code 4"), "{t}");
        let again = c.err("radio_write", json!({"token": token}));
        assert!(again.contains("unknown plan token"));
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

/// A live write over the scenario `name` of the pack, through the plan and its token: the call result of the write
/// (`Ok`) or the tool error text (`Err`).
fn mcp_write_of(pack: &str, name: &str, tag: &str) -> Result<serde_json::Value, String> {
    mcp_write_with(pack, name, tag, json!({}))
}

/// [`mcp_write_of`] with more plan arguments (the host values of a write).
fn mcp_write_with(
    pack: &str,
    name: &str,
    tag: &str,
    extra: serde_json::Value,
) -> Result<serde_json::Value, String> {
    let backup = Dir::new(tag);
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let sessions: Vec<_> = scenario(pack, name).into_iter().map(|(_, t)| t).collect();
    let rig = if pack == "toyclone" {
        Rig::new(sessions, vec![])
    } else {
        Rig::new(vec![], sessions)
    };
    let image = image_of(pack, name);
    let out = std::sync::Arc::new(std::sync::Mutex::new(None));
    let slot = out.clone();
    let port = (pack == "toyclone").then_some("/dev/fake");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let mut args = json!({"file": image});
        if let Some(p) = port {
            args["port"] = json!(p);
        }
        for (k, v) in extra.as_object().unwrap() {
            args[k] = v.clone();
        }
        let plan = c.ok("radio_write_plan", args);
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        let r = c.raw("radio_write", json!({"token": token}));
        // a refusal is a tool error; a written report is the result
        *slot.lock().unwrap() = Some(if r["isError"] == true {
            Err(r["content"][0]["text"].as_str().unwrap_or("").to_owned())
        } else {
            let text = r["content"][0]["text"].as_str().unwrap();
            Ok(serde_json::from_str(text).unwrap())
        });
    });
    assert_eq!(e.code, 0, "{}", e.err);
    let r = out.lock().unwrap().take().unwrap();
    r
}

#[test]
fn a_planted_different_payload_file_is_a_tool_error_with_its_code_and_no_write_frame() {
    let done = mcp_write_of("toyclone", "payload_stored", "mcp-payload-probe").unwrap();
    assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
    let name = std::path::Path::new(done["stored_payload"]["payload"].as_str().unwrap())
        .file_name()
        .unwrap()
        .to_owned();
    let backup = Dir::new("mcp-payload-planted");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let planted = backup.0.join("bk").join(name);
    std::fs::write(&planted, b"other").unwrap();
    let b = backup.path("bk");
    let sessions: Vec<_> = scenario("toyclone", "payload_stored")
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    let rig = Rig::new(sessions, vec![]);
    let image = image_of("toyclone", "payload_stored");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let plan = c.ok(
            "radio_write_plan",
            json!({"file": image, "port": "/dev/fake"}),
        );
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        let t = c.err("radio_write", json!({"token": token}));
        assert!(t.contains("payload-exists-different"), "{t}");
        assert_eq!(c.opened(), 1);
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(std::fs::read(&planted).unwrap(), b"other");
}

#[test]
fn the_mcp_write_returns_the_tolerance_list_the_scenario_records() {
    for pack in ["toyclone", "toypacket"] {
        let want = scenario(pack, "readback_tolerated")[0].0["driver"]["tolerance"].clone();
        let done = mcp_write_of(pack, "readback_tolerated", &format!("mcp-tol-{pack}")).unwrap();
        assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
        assert_eq!(done["kind"], "written", "{pack}");
        assert_eq!(done["readback_tolerance"], want, "{pack}");
    }
}

#[test]
fn the_mcp_write_returns_the_generated_list_and_refuses_a_missing_host_value() {
    let want = scenario("toypacket", "generated_write")[0].0["driver"]["generated"].clone();
    let host = json!({"host_name": "fixed-host", "adapter_address": "02005e000001"});
    let done = mcp_write_with("toypacket", "generated_write", "mcp-gen", host).unwrap();
    assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
    assert_eq!(done["generated"], want);
    assert!(!done.to_string().contains("fixed-host"));
    let t = mcp_write_with("toypacket", "generated_write", "mcp-gen-no", json!({})).unwrap_err();
    assert!(
        t.contains("generated-source-missing") && t.contains("exit code 2"),
        "{t}"
    );
    assert!(!t.contains("fixed-host"));
}

#[test]
fn a_drift_refusal_in_the_live_write_is_a_tool_error_with_exit_code_4() {
    let t = mcp_write_of("toyclone", "drift_refused", "mcp-drift").unwrap_err();
    assert!(
        t.contains("drift-detected") && t.contains("exit code 4"),
        "{t}"
    );
    assert!(t.contains("offset 66"), "{t}");
}

#[test]
fn at_most_16_plans_wait_and_the_17th_is_refused() {
    let backup = Dir::new("mcp-plans");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let image = image_of("toypacket", "success");
    let rig = Rig::new(vec![], transcripts("toypacket", "success"));
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let mut tokens = Vec::new();
        for _ in 0..16 {
            let p = c.ok("radio_write_plan", json!({"file": image}));
            tokens.push(p["plan_token"].as_str().unwrap().to_owned());
        }
        let distinct: std::collections::BTreeSet<_> = tokens.iter().collect();
        assert_eq!(distinct.len(), 16);
        let t = c.err("radio_write_plan", json!({"file": image}));
        assert!(t.contains("16 plans wait"), "{t}");
        assert_eq!(c.opened(), 0);
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(dir_len(&backup, "bk"), 0);
}

#[test]
fn the_flag_checks_refuse_with_2_and_open_nothing() {
    let d = Dir::new("mcp-flags");
    let dir = d.0.display().to_string();
    for flags in [
        vec!["--backup-dir", &dir],
        vec!["--read-only", "--allow-write", "--backup-dir", &dir],
        vec!["--read-only", "--allow-write"],
        vec!["--allow-operate"],
    ] {
        let rig = Rig::none();
        let mut argv = vec!["toykit".to_owned(), "mcp".to_owned()];
        argv.extend(flags.iter().map(|x| (*x).to_owned()));
        let mut err = Vec::new();
        let code = rigpack_cli::mcp_with(
            &PRODUCT,
            &argv,
            &mut rig.io(),
            Box::new(std::io::empty()),
            Box::new(Shared::default()),
            &mut err,
        );
        assert_eq!(code, 2, "{flags:?}");
        assert!(!err.is_empty());
        assert_eq!(rig.opens(), 0);
    }
}

/// Serve `mcp` with `flags` and the rig behind it; the exit code and the diagnostics, with nothing asked of the client.
fn start(rig: &Rig, flags: &[&str]) -> (u8, String) {
    let mut argv = vec!["toykit".to_owned(), "mcp".to_owned()];
    argv.extend(flags.iter().map(|x| (*x).to_owned()));
    let mut err = Vec::new();
    let code = rigpack_cli::mcp_with(
        &PRODUCT,
        &argv,
        &mut rig.io(),
        Box::new(std::io::empty()),
        Box::new(Shared::default()),
        &mut err,
    );
    (code, String::from_utf8(err).unwrap())
}

#[test]
fn a_write_tier_whose_backup_folder_is_unusable_exits_4_and_serves_nothing() {
    let d = Dir::new("mcp-folder");
    let file = d.path("a-file");
    std::fs::write(&file, b"x").unwrap();
    // a named folder that is a file; a data base that is a file; no data base at all
    let blocked = Rig::none();
    blocked.set_data_base(d.0.join("a-file"));
    let none = Rig::none();
    none.no_data_base("no data folder; name a folder with --backup-dir");
    let cases: Vec<(&Rig, Vec<&str>)> = vec![
        (&blocked, vec!["--allow-write", "--backup-dir", &file]),
        (&blocked, vec!["--allow-write"]),
        (&none, vec!["--allow-write"]),
    ];
    for (rig, flags) in cases {
        let (code, err) = start(rig, &flags);
        assert_eq!(code, 4, "{flags:?}: {err}");
        assert!(err.contains("--backup-dir"), "{flags:?}: {err}");
        assert_eq!(rig.opens(), 0);
    }
}

#[test]
fn allow_write_alone_lists_the_write_tools_and_backs_up_into_the_default_folder() {
    for pack in ["toyclone", "toypacket"] {
        let rig = if pack == "toyclone" {
            Rig::new(transcripts("toyclone", "success"), vec![])
        } else {
            Rig::new(vec![], transcripts("toypacket", "success"))
        };
        let image = image_of(pack, "success");
        let port = (pack == "toyclone").then_some("/dev/fake");
        let e = session(&rig, &["--allow-write"], move |c| {
            assert!(c.names().contains(&"radio_write".to_owned()));
            let mut plan_args = json!({"file": image});
            if let Some(p) = port {
                plan_args["port"] = json!(p);
            }
            let plan = c.ok("radio_write_plan", plan_args);
            let token = plan["plan_token"].as_str().unwrap().to_owned();
            let done = c.ok("radio_write", json!({"token": token}));
            assert_eq!(done["kind"], "written");
            done["backup"].as_str().unwrap().to_owned()
        });
        assert_eq!(e.code, 0, "{pack}: {}", e.err);
        let backup = std::path::PathBuf::from(&e.value);
        assert_eq!(backup.parent().unwrap(), rig.default_backups(), "{pack}");
        assert!(backup.exists());
    }
}

#[test]
fn a_named_backup_dir_overrides_the_default_folder_of_the_write_tier() {
    let d = Dir::new("mcp-override");
    let rig = Rig::new(transcripts("toyclone", "success"), vec![]);
    let image = image_of("toyclone", "success");
    let named = d.path("named");
    let e = session(&rig, &["--allow-write", "--backup-dir", &named], move |c| {
        let plan = c.ok(
            "radio_write_plan",
            json!({"file": image, "port": "/dev/fake"}),
        );
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        let done = c.ok("radio_write", json!({"token": token}));
        done["backup"].as_str().unwrap().to_owned()
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert!(std::path::Path::new(&e.value).starts_with(d.0.join("named")));
    assert!(!rig.default_backups().exists());
}

// ---- the lookup group and the doc tools ----------------------------------------------------------------------------------

#[test]
fn the_lookup_tools_return_what_the_subcommands_print_and_open_nothing() {
    let cases = crate::shells::lookup_tool_cases();
    assert!(cases.len() >= 20, "{}", cases.len());
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        for case in cases {
            match case.expected {
                Some(want) => {
                    let got = c.ok(case.tool, case.args.clone());
                    assert_result(MCP_SCHEMA, Some(case.def), &got, &case.name);
                    assert_eq!(got, want, "{}", case.name);
                }
                None => {
                    c.err(case.tool, case.args.clone());
                }
            }
        }
        // a closed schema: an unknown argument is refused, and so is an unknown pack
        c.err("lookup_key", json!({"key": "x", "bogus": 1}));
        c.err("lookup_link", json!({"pack": "nosuch"}));
        // the tools list closed schemas
        let listed = c.request("tools/list", json!({}));
        for t in listed["result"]["tools"].as_array().unwrap() {
            assert_eq!(
                t["inputSchema"]["additionalProperties"], false,
                "{}",
                t["name"]
            );
        }
        c.opened()
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(e.value, 0, "no opener call");
}

#[test]
fn the_doc_tools_give_the_documents_that_the_cli_turns_into_the_expected_bytes() {
    let cases = crate::shells::doc_cases();
    assert_eq!(cases.len(), 85);
    let d = Dir::new("mcp-doc");
    let work = d.path("");
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        for case in cases {
            if let Some(kind) = &case.error {
                let t = c.err(case.tool, case.args.clone());
                assert!(t.starts_with(&format!("{kind}:")), "{}: {t}", case.name);
                continue;
            }
            let got = c.ok(case.tool, case.args.clone());
            assert_result(MCP_SCHEMA, Some(case.tool), &got, &case.name);
            assert_eq!(got, case.cli, "{}", case.name);
            if case.tool == "doc_channels_delete" {
                // a delete always reports its effects: those of the case, or none
                assert_eq!(
                    got["effects"],
                    case.effects.clone().unwrap_or_else(|| json!([])),
                    "{}: the side effects",
                    case.name
                );
            } else if let Some(effects) = &case.effects {
                assert_eq!(
                    &crate::shells::effects_of(&got),
                    effects,
                    "{}: the side effects",
                    case.name
                );
            }
            let codes: Vec<String> = got["findings"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|f| f["code"].as_str().unwrap().to_owned())
                .collect();
            assert_eq!(codes, case.codes, "{}: the refusal codes", case.name);
            match &case.expected_bytes {
                Some(bytes) => {
                    let doc = format!("{work}/{}.json", case.name.replace('/', "-"));
                    std::fs::write(&doc, serde_json::to_vec(&got["document"]).unwrap()).unwrap();
                    let out = format!("{doc}.bin");
                    let b = cli(&["import", &doc, "-o", &out, "--secrets-from", &case.base]);
                    assert_eq!(b.code, 0, "{}: {}", case.name, b.err);
                    assert_eq!(
                        &std::fs::read(&out).unwrap(),
                        bytes,
                        "{} ({})",
                        case.name,
                        case.pack
                    );
                }
                None => {
                    assert_eq!(got["applied"], false, "{}", case.name);
                    assert!(got["document"].is_null());
                }
            }
        }
        c.opened()
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(e.value, 0, "no opener call");
}

#[test]
fn the_doc_tools_write_no_file_and_take_exactly_one_input() {
    let (pack, _) = PACKS[0];
    let cases = crate::shells::doc_cases();
    let case = cases.iter().find(|c| c.pack == pack).unwrap();
    let d = Dir::new("mcp-doc-nowrite");
    let base = d.path("base.bin");
    std::fs::copy(&case.base, &base).unwrap();
    let before = std::fs::read(&base).unwrap();
    let args = case.args.clone();
    let tool = case.tool;
    let rig = Rig::none();
    let dir = d.0.clone();
    let e = session(&rig, &[], move |c| {
        let mut a = args.clone();
        a["path"] = json!(base);
        let listing = |dir: &std::path::Path| {
            let mut v: Vec<_> = std::fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name())
                .collect();
            v.sort();
            v
        };
        let names = listing(&dir);
        c.ok(tool, a.clone());
        assert_eq!(listing(&dir), names);
        // both, or neither, of `document` and `path`
        let mut both = a.clone();
        both["document"] = json!({});
        c.err(tool, both);
        let mut neither = a;
        neither.as_object_mut().unwrap().remove("path");
        c.err(tool, neither);
        c.opened()
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(e.value, 0);
    assert_eq!(std::fs::read(d.path("base.bin")).unwrap(), before);
}

fn variant_rig() -> Rig {
    Rig::new(
        scenario("toyclone", "variant_unconfirmed")
            .into_iter()
            .map(|(_, t)| t)
            .collect(),
        vec![],
    )
}

#[test]
fn a_plan_with_confirm_variant_confirms_its_token_and_a_plan_without_it_never_does() {
    for confirm in [true, false] {
        let backup = Dir::new(&format!("mcp-variant-{confirm}"));
        std::fs::create_dir(backup.0.join("bk")).unwrap();
        let b = backup.path("bk");
        let rig = variant_rig();
        let image = image_of("toyclone", "variant_unconfirmed");
        let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
            let mut args = json!({"file": image, "port": "/dev/fake"});
            if confirm {
                args["confirm_variant"] = json!(true);
            }
            let plan = c.ok("radio_write_plan", args);
            assert_eq!(plan["variant_confirmed"], confirm);
            assert_eq!(plan["variants"][0]["model"], "TC1D");
            let token = plan["plan_token"].as_str().unwrap().to_owned();
            let t = c.err("radio_write", json!({"token": token}));
            assert!(t.contains("exit code 4"), "{t}");
            let want = if confirm {
                "policy-refused"
            } else {
                "variant-confirmation-required"
            };
            assert!(t.contains(want), "{confirm}: {t}");
        });
        assert_eq!(e.code, 0, "{}", e.err);
        assert_eq!(dir_len(&backup, "bk"), if confirm { 2 } else { 0 });
        assert!(rig
            .sent()
            .iter()
            .all(|f| f.0 == rigpack_proto::GatePath::Read));
    }
}

#[test]
fn radio_write_takes_no_confirmation_and_its_schema_stays_closed() {
    let backup = Dir::new("mcp-variant-closed");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let rig = variant_rig();
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let tools = c.request("tools/list", json!({}));
        let find = |n: &str| {
            tools["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == n)
                .unwrap()
                .clone()
        };
        let write = &find("radio_write")["inputSchema"];
        assert_eq!(write["additionalProperties"], false);
        assert_eq!(write["properties"].as_object().unwrap().len(), 1);
        let plan = &find("radio_write_plan")["inputSchema"];
        assert_eq!(plan["additionalProperties"], false);
        assert_eq!(plan["properties"]["confirm_variant"]["type"], "boolean");
        // a confirmation given to radio_write is an invalid argument, not a confirmation
        let r = c.request(
            "tools/call",
            json!({"name": "radio_write", "arguments": {"token": "x", "confirm_variant": true}}),
        );
        assert_eq!(r["result"]["isError"], true, "{r}");
        let text = r["result"]["content"][0]["text"].as_str().unwrap();
        assert!(
            text.contains("unknown argument `confirm_variant`"),
            "{text}"
        );
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

// ---- the restore tools (schema 0.3.17, P31, F25) -------------------------------------------------------------------------

fn restore_input(name: &str) -> String {
    crate::common::conformance(&format!("toyclone/restore/inputs/{name}"))
        .to_string_lossy()
        .into_owned()
}

fn restore_rig(scenario: &str) -> Rig {
    let dir = crate::common::conformance("toyclone/restore").join(scenario);
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().as_encoded_bytes()[0].is_ascii_digit())
        .collect();
    files.sort();
    let ts = files
        .iter()
        .map(|p| {
            let v: serde_json::Value = serde_json::from_slice(&std::fs::read(p).unwrap()).unwrap();
            rigpack_io::Transcript::from_json(&v).unwrap()
        })
        .collect();
    Rig::new(ts, vec![])
}

#[test]
fn a_restore_token_runs_the_whole_restore_once_and_is_not_a_write_token() {
    let backup = Dir::new("mcp-restore");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let file = restore_input("container_radio_read.tcx");
    let rig = restore_rig("full");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let args = json!({"file": file, "port": "/dev/fake", "items": {"backlight": "high", "squelch": 4}, "allow_unverified": true});
        let plan = c.ok("radio_restore_plan", args.clone());
        assert_result(MCP_SCHEMA, Some("radio_restore_plan"), &plan, "plan");
        assert_eq!(plan["kind"], "restore-dry-run");
        assert_eq!(c.opened(), 0, "a plan opens nothing");
        let token = plan["plan_token"].as_str().unwrap().to_owned();
        // a write token is not a restore token, and a restore token is not a write token
        let write_plan = c.ok(
            "radio_write_plan",
            json!({"file": image_of("toyclone", "success"), "port": "/dev/fake"}),
        );
        let wtoken = write_plan["plan_token"].as_str().unwrap().to_owned();
        let t = c.err("radio_restore", json!({"token": wtoken}));
        assert!(t.contains("not a restore plan token"), "{t}");
        let other = c.ok("radio_restore_plan", args);
        let t = c.err("radio_write", json!({"token": other["plan_token"]}));
        assert!(t.contains("restore plan token"), "{t}");
        assert_eq!(c.opened(), 0);
        let done = c.ok("radio_restore", json!({"token": token}));
        assert_result(MCP_SCHEMA, Some("radio_restore"), &done, "restore");
        assert_eq!(done["kind"], "restore");
        assert_eq!(done["events"], json!([]));
        let opened = c.opened();
        assert!(opened > 0);
        let again = c.err("radio_restore", json!({"token": token}));
        assert!(again.contains("unknown plan token"), "{again}");
        assert_eq!(c.opened(), opened);
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn a_restore_plan_of_the_new_file_container_is_refused_and_a_changed_file_voids_the_token() {
    let backup = Dir::new("mcp-restore-refused");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let new_file = restore_input("container_new_file.tcx");
    let copy = backup.path("copy.tcx");
    std::fs::copy(restore_input("container_radio_read.tcx"), &copy).unwrap();
    let rig = restore_rig("full");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let t = c.err(
            "radio_restore_plan",
            json!({"file": new_file, "port": "/dev/fake", "items": {"squelch": 4}}),
        );
        assert!(t.contains("backup-not-radio-read"), "{t}");
        let plan = c.ok(
            "radio_restore_plan",
            json!({"file": copy, "port": "/dev/fake", "items": {"squelch": 4}}),
        );
        let mut bytes = std::fs::read(&copy).unwrap();
        bytes[100] ^= 1;
        std::fs::write(&copy, bytes).unwrap();
        let t = c.err("radio_restore", json!({"token": plan["plan_token"]}));
        assert!(t.contains("has changed since the plan"), "{t}");
        assert_eq!(c.opened(), 0);
        let t = c.err("radio_restore_plan", json!({"file": copy}));
        assert!(t.contains("port"), "{t}");
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn a_packet_restore_is_planned_and_run_without_a_port() {
    let backup = Dir::new("mcp-packet-restore");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let file = crate::common::conformance("toypacket/restore/inputs/radio_edit.tpimg")
        .to_string_lossy()
        .into_owned();
    let serial_file = restore_input("container_radio_read.tcx");
    let rig = Rig::new(vec![], crate::common::packet_restore("full"));
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let t = c.err(
            "radio_restore_plan",
            json!({"file": serial_file, "items": {"squelch": 4}, "allow_unverified": true}),
        );
        assert!(t.contains("port"), "{t}");
        let plan = c.ok(
            "radio_restore_plan",
            json!({"file": file, "radio": "toypacket", "items": {"gain": 12, "tone": 5}}),
        );
        assert_result(MCP_SCHEMA, Some("radio_restore_plan"), &plan, "plan");
        assert_eq!(plan["kind"], "restore-dry-run");
        let t = c.err("radio_restore", json!({"token": "nonsense"}));
        assert!(t.contains("unknown plan token"), "{t}");
        assert_eq!(c.opened(), 0);
        let done = c.ok("radio_restore", json!({"token": plan["plan_token"]}));
        assert_result(MCP_SCHEMA, Some("radio_restore"), &done, "restore");
        assert_eq!(done["kind"], "restore");
        assert!(c.opened() > 0);
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

// ---- the capture tools (P50) -------------------------------------------------------------------------------------------

#[test]
fn the_capture_tools_export_and_import_the_fixtures_and_report_the_cut() {
    let fixture = |n: &str| {
        conformance(&format!("toyclone/capture_export/{n}"))
            .to_string_lossy()
            .into_owned()
    };
    let (transcript, pcap, cut) = (
        fixture("session.transcript.json"),
        fixture("session.pcapng"),
        fixture("session.cut.pcapng"),
    );
    let want: Value = serde_json::from_slice(
        &std::fs::read(conformance("toyclone/capture_export/expected.json")).unwrap(),
    )
    .unwrap();
    let d = Dir::new("mcp-capture");
    let (out, bad) = (d.path("out.pcapng"), d.path("bad.pcapng"));
    let mut broken = std::fs::read(&pcap).unwrap();
    broken[8] = 0;
    std::fs::write(&bad, broken).unwrap();
    let rig = Rig::none();
    let e = session(&rig, &[], move |c| {
        let v = c.ok("capture_export", json!({"path": transcript, "output": out}));
        assert_eq!(v["events"], want["event_count"]);
        assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(&pcap).unwrap());
        let t = c.err("capture_export", json!({"path": transcript, "output": out}));
        assert!(t.contains("exists already"), "{t}");
        let v = c.ok("capture_import", json!({"path": cut}));
        assert_eq!(v["cut_off"], true);
        assert_eq!(v["cut_offset"], want["cut_offset"]);
        assert_eq!(
            v["transcript"]["events"].as_array().unwrap().len() as u64,
            want["complete_events_of_cut"].as_u64().unwrap()
        );
        let t = c.err("capture_import", json!({"path": bad}));
        assert!(t.contains("byte 0"), "{t}");
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

fn unverified_rig(scenario_name: &str) -> Rig {
    Rig::new(
        scenario("toyclone", scenario_name)
            .into_iter()
            .map(|(_, t)| t)
            .collect(),
        vec![],
    )
}

#[test]
fn a_plan_with_allow_unverified_lets_its_token_write_an_unverified_model_and_a_plan_without_it_never_does(
) {
    for allow in [false, true] {
        let backup = Dir::new(&format!("mcp-unverified-{allow}"));
        std::fs::create_dir(backup.0.join("bk")).unwrap();
        let b = backup.path("bk");
        let name = if allow {
            "unverified_allowed"
        } else {
            "unverified_refused"
        };
        let rig = unverified_rig(name);
        let image = image_of("toyclone", name);
        let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
            let mut args = json!({"file": image, "port": "/dev/fake"});
            if allow {
                args["allow_unverified"] = json!(true);
            }
            let plan = c.ok("radio_write_plan", args);
            assert_result(MCP_SCHEMA, Some("radio_write_plan"), &plan, "plan");
            assert_eq!(plan["model_status"], "unverified");
            assert_eq!(plan["allow_unverified"], allow);
            if !allow {
                assert!(
                    plan["missing"].to_string().contains("allow-unverified"),
                    "{plan}"
                );
            }
            let token = plan["plan_token"].as_str().unwrap().to_owned();
            // radio_write takes only the token: the value of the plan is the one that counts
            let r = c.request(
                "tools/call",
                json!({"name": "radio_write", "arguments": {"token": "x", "allow_unverified": true}}),
            );
            assert_eq!(r["result"]["isError"], true, "{r}");
            if allow {
                let done = c.ok("radio_write", json!({"token": token}));
                assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
                assert_eq!(done["kind"], "written");
            } else {
                let t = c.err("radio_write", json!({"token": token}));
                assert!(
                    t.contains("exit code 4") && t.contains("model-unverified"),
                    "{t}"
                );
            }
        });
        assert_eq!(e.code, 0, "{}", e.err);
        let writes = rig
            .sent()
            .iter()
            .filter(|f| f.0 == rigpack_proto::GatePath::Write)
            .count();
        assert_eq!(writes > 0, allow);
    }
}

#[test]
fn allow_unverified_is_listed_on_the_write_tier_plan_tools_only() {
    let backup = Dir::new("mcp-unverified-schema");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let rig = unverified_rig("unverified_refused");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let tools = c.request("tools/list", json!({}));
        for t in tools["result"]["tools"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            let listed = t["inputSchema"]["properties"]
                .as_object()
                .is_some_and(|p| p.contains_key("allow_unverified"));
            assert_eq!(
                listed,
                matches!(name, "radio_write_plan" | "radio_restore_plan"),
                "{name}"
            );
        }
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn allow_secret_change_is_listed_on_the_write_plan_only() {
    let backup = Dir::new("mcp-secret-schema");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let rig = unverified_rig("secret_refused");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let tools = c.request("tools/list", json!({}));
        for t in tools["result"]["tools"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            let listed = t["inputSchema"]["properties"]
                .as_object()
                .is_some_and(|p| p.contains_key("allow_secret_change"));
            assert_eq!(listed, name == "radio_write_plan", "{name}");
        }
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn a_write_through_a_plan_without_the_secret_option_is_refused_and_with_it_is_written() {
    let t = mcp_write_of("toyclone", "secret_refused", "mcp-secret").unwrap_err();
    assert!(
        t.contains("secret-differs") && t.contains("exit code 4"),
        "{t}"
    );
    assert!(t.contains("tc_secret_keys"), "{t}");
    // the plan without the option: the token never opts in, even for the scenario that records the flag
    let t = mcp_write_of("toyclone", "secret_allowed", "mcp-secret-no").unwrap_err();
    assert!(t.contains("secret-differs"), "{t}");
    let done = mcp_write_with(
        "toyclone",
        "secret_allowed",
        "mcp-secret-yes",
        json!({"allow_secret_change": true}),
    )
    .unwrap();
    assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
    assert_eq!(done["kind"], "written");
    assert_eq!(done["secret_guard"]["allow_secret_change"], true);
    assert_eq!(
        done["secret_guard"]["differing"][0]["key"],
        "tc_secret_keys"
    );
}

#[test]
fn a_plan_lists_the_declared_pairs_and_the_tokens_of_the_compat_scenarios_write_or_are_refused() {
    for name in ["compat_refused", "compat_convert"] {
        let backup = Dir::new(&format!("mcp-compat-{name}"));
        std::fs::create_dir(backup.0.join("bk")).unwrap();
        let b = backup.path("bk");
        let rig = unverified_rig(name);
        let image = image_of("toyclone", name);
        let convert = name == "compat_convert";
        let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
            let mut args = json!({"file": image, "port": "/dev/fake"});
            if convert {
                args["allow_unverified"] = json!(true);
            }
            let plan = c.ok("radio_write_plan", args);
            assert_result(MCP_SCHEMA, Some("radio_write_plan"), &plan, "plan");
            let token = plan["plan_token"].as_str().unwrap().to_owned();
            if convert {
                // the image model TC1F declares one pair, to the radio model TC1A, by the rule image_scaled
                assert_eq!(
                    plan["compatibility"],
                    json!([{"radio": "TC1A", "outcome": "convert", "conversion": "image_scaled"}])
                );
                let done = c.ok("radio_write", json!({"token": token}));
                assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
                assert_eq!(done["kind"], "written");
                assert_eq!(done["compatibility"]["outcome"], "convert");
                assert_eq!(done["compatibility"]["conversion"], "image_scaled");
            } else {
                // the image model TC1A declares no pair; the radio holds a TC1F
                assert_eq!(plan["compatibility"], json!([]));
                let t = c.err("radio_write", json!({"token": token}));
                assert!(
                    t.contains("exit code 4") && t.contains("model-mismatch"),
                    "{t}"
                );
            }
        });
        assert_eq!(e.code, 0, "{}", e.err);
        let writes = rig
            .sent()
            .iter()
            .filter(|f| f.0 == rigpack_proto::GatePath::Write)
            .count();
        assert_eq!(writes > 0, convert, "{name}");
    }
}

#[test]
fn a_plan_lists_the_declared_radio_owned_parts_and_the_tokens_of_the_preserve_scenarios_write_them()
{
    for name in ["preserve_merge", "preserve_clone"] {
        let backup = Dir::new(&format!("mcp-preserve-{name}"));
        std::fs::create_dir(backup.0.join("bk")).unwrap();
        let b = backup.path("bk");
        let rig = unverified_rig(name);
        let image = image_of("toyclone", name);
        let clone = name == "preserve_clone";
        let want = scenario("toyclone", name)[0].0["driver"]["preserve"].clone();
        let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
            let mut args = json!({"file": image, "port": "/dev/fake"});
            if clone {
                args["clone"] = json!(true);
            }
            let plan = c.ok("radio_write_plan", args);
            assert_result(MCP_SCHEMA, Some("radio_write_plan"), &plan, "plan");
            assert_eq!(plan["preserve"]["sets"][0]["id"], "marked");
            assert_eq!(
                plan["preserve"]["kind"],
                if clone { json!("clone") } else { json!(null) }
            );
            assert_eq!(plan["preserve"]["kind_parts"].is_object(), clone);
            let token = plan["plan_token"].as_str().unwrap().to_owned();
            let done = c.ok("radio_write", json!({"token": token}));
            assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
            assert_eq!(done["kind"], "written");
            assert_eq!(done["preserve"], want);
        });
        assert_eq!(e.code, 0, "{}", e.err);
    }
}

#[test]
fn operator_values_are_listed_on_the_write_plan_and_the_restore_plan_only() {
    let backup = Dir::new("mcp-operator-schema");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let rig = unverified_rig("secret_refused");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let tools = c.request("tools/list", json!({}));
        for t in tools["result"]["tools"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            let listed = t["inputSchema"]["properties"]
                .as_object()
                .is_some_and(|p| p.contains_key("operator_values"));
            assert_eq!(
                listed,
                name == "radio_write_plan" || name == "radio_restore_plan",
                "{name}"
            );
        }
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn a_restore_plan_refuses_bad_or_undeclared_operator_values_and_issues_no_token() {
    let backup = Dir::new("mcp-restore-operator");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let file = restore_input("container_radio_read.tcx");
    let rig = restore_rig("full");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        for bad in [
            json!(5),
            json!({"k": -1}),
            json!({"k": 1.5}),
            json!({"k": true}),
        ] {
            let t = c.err(
                "radio_restore_plan",
                json!({"file": file, "port": "/dev/fake", "operator_values": bad}),
            );
            assert!(t.contains("operator_values"), "{t}");
            assert!(!t.contains("plan_token"), "{t}");
        }
        let t = c.err(
            "radio_restore_plan",
            json!({"file": file, "port": "/dev/fake", "allow_unverified": true, "items": {"squelch": 4}, "operator_values": {"nope": 1}}),
        );
        assert!(t.contains("operator-value-unknown"), "{t}");
        assert!(!t.contains("plan_token"), "{t}");
        assert_eq!(c.opened(), 0);
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn a_plan_with_operator_values_is_bound_to_them_and_the_fake_radio_receives_the_planned_value() {
    let done = mcp_write_with(
        "toypacket",
        "operator_value_write",
        "mcp-operator-ok",
        json!({"operator_values": {"tp_unit_id": 1234}}),
    )
    .unwrap();
    assert_result(MCP_SCHEMA, Some("radio_write"), &done, "write");
    assert_eq!(done["kind"], "written");
    assert_eq!(
        done["operator_values"],
        json!([{"key": "tp_unit_id", "value": 1234}])
    );
    // a decimal string is the same value
    let done = mcp_write_with(
        "toypacket",
        "operator_value_write",
        "mcp-operator-str",
        json!({"operator_values": {"tp_unit_id": "1234"}}),
    )
    .unwrap();
    assert_eq!(done["operator_values"][0]["value"], 1234);
}

#[test]
fn a_plan_without_a_required_value_or_with_a_value_out_of_range_is_refused_and_has_no_token() {
    for (values, code) in [
        (json!({}), "operator-value-missing"),
        (
            json!({"operator_values": {"tp_unit_id": 10000}}),
            "operator-value-invalid",
        ),
        (
            json!({"operator_values": {"nope": 1}}),
            "operator-value-unknown",
        ),
    ] {
        let backup = Dir::new(&format!("mcp-operator-{code}"));
        std::fs::create_dir(backup.0.join("bk")).unwrap();
        let b = backup.path("bk");
        let sessions: Vec<_> = scenario("toypacket", "operator_value_write")
            .into_iter()
            .map(|(_, t)| t)
            .collect();
        let rig = Rig::new(vec![], sessions);
        let image = image_of("toypacket", "operator_value_write");
        let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
            let mut args = json!({"file": image});
            for (k, v) in values.as_object().unwrap() {
                args[k] = v.clone();
            }
            let t = c.err("radio_write_plan", args);
            assert!(t.contains(code), "{t}");
            assert!(!t.contains("plan_token"), "{t}");
        });
        assert_eq!(e.code, 0, "{}", e.err);
        assert_eq!(rig.opens(), 0, "{code}");
    }
}

#[test]
fn the_second_plan_does_not_inherit_the_values_of_the_first() {
    let backup = Dir::new("mcp-operator-second");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let sessions: Vec<_> = scenario("toypacket", "operator_value_write")
        .into_iter()
        .map(|(_, t)| t)
        .collect();
    let rig = Rig::new(vec![], sessions);
    let image = image_of("toypacket", "operator_value_write");
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let first = c.ok(
            "radio_write_plan",
            json!({"file": image, "operator_values": {"tp_unit_id": 7}}),
        );
        assert_eq!(first["operator_values"][0]["value"], 7);
        let t = c.err("radio_write_plan", json!({"file": image}));
        assert!(t.contains("operator-value-missing"), "{t}");
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn identify_read_and_write_return_the_events_over_the_fake_gatt_peer() {
    let image = s(&conformance("toypacket/proto/radio_edit.tpimg"));
    for quiet in [false, true] {
        let d = Dir::new(&format!("mcp-events-{quiet}"));

        let (rig, want) = ble_rig("identify_events", quiet);
        session(&rig, &[], move |c| {
            let v = c.ok("radio_identify", json!({"radio": "toypacket"}));
            assert_result(MCP_SCHEMA, Some("radio_identify"), &v, "identify");
            assert_eq!(v["events"], json!(want));
        });

        let (rig, want) = ble_rig("read_events", quiet);
        let file = d.path("read.img");
        session(&rig, &[], move |c| {
            let v = c.ok(
                "radio_read",
                json!({"radio": "toypacket", "model": "TP1A", "output": file}),
            );
            assert_result(MCP_SCHEMA, Some("radio_read"), &v, "read");
            assert_eq!(v["events"], json!(want));
        });

        let (rig, want) = ble_rig("read_events_failed", quiet);
        let file = d.path("failed.img");
        session(&rig, &[], move |c| {
            let text = c.err(
                "radio_read",
                json!({"radio": "toypacket", "model": "TP1A", "output": file}),
            );
            let lines = text.lines().filter(|l| l.starts_with("event: ")).count();
            assert_eq!(lines, want.len(), "{text}");
        });

        let (rig, want) = ble_rig("write_events", quiet);
        let backups = d.path("backups");
        std::fs::create_dir(&backups).unwrap();
        let image = image.clone();
        session(
            &rig,
            &["--allow-write", "--backup-dir", &backups],
            move |c| {
                let plan = c.ok("radio_write_plan", json!({"file": image}));
                assert_result(MCP_SCHEMA, Some("radio_write_plan"), &plan, "plan");
                assert_eq!(plan["events"], json!([]));
                let v = c.ok("radio_write", json!({"token": plan["plan_token"]}));
                assert_result(MCP_SCHEMA, Some("radio_write"), &v, "write");
                assert_eq!(v["events"], json!(want));
            },
        );
    }
}

/// The locked toy image of the unlock folder (ADR 0040 WP-A4).
fn locked_image() -> String {
    s(&conformance("toypacket/unlock/radio_locked.tpimg"))
}

#[test]
fn the_mcp_server_refuses_a_plan_whose_image_needs_a_secret_before_anything_opens() {
    let backup = Dir::new("mcp-locked");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let image = locked_image();
    let rig = Rig::none();
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        for tool in ["radio_write_plan", "radio_restore_plan"] {
            let text = c.err(tool, json!({"file": image}));
            assert!(text.contains("takes no secret in 1.0"), "{tool}: {text}");
            assert!(
                text.contains("toypacket") && text.contains("TP1A"),
                "{text}"
            );
            assert!(
                text.contains("tp_secret") || text.contains("slot"),
                "{text}"
            );
            assert!(!text.contains("plan_token"), "{text}");
        }
        assert_eq!(c.opened(), 0);
        // an extra `secret` argument is invalid input, not a way to give one
        for (tool, args) in [
            ("radio_write_plan", json!({"file": image, "secret": "q7z9"})),
            (
                "radio_read",
                json!({"radio": "toypacket", "model": "TP1A", "output": "x.bin", "secret": "q7z9"}),
            ),
        ] {
            let text = c.err(tool, args);
            assert!(!text.contains("q7z9"), "{tool}: {text}");
        }
        assert_eq!(c.opened(), 0);
    });
    assert_eq!(e.code, 0, "{}", e.err);
    // no backup, no plan file
    assert_eq!(std::fs::read_dir(backup.0.join("bk")).unwrap().count(), 0);
}

#[test]
fn no_mcp_tool_has_a_secret_argument_but_the_write_plan_flag() {
    let backup = Dir::new("mcp-no-secret-arg");
    std::fs::create_dir(backup.0.join("bk")).unwrap();
    let b = backup.path("bk");
    let rig = Rig::none();
    let e = session(&rig, &["--allow-write", "--backup-dir", &b], move |c| {
        let tools = c.request("tools/list", json!({}));
        for t in tools["result"]["tools"].as_array().unwrap() {
            let name = t["name"].as_str().unwrap();
            if let Some(props) = t["inputSchema"]["properties"].as_object() {
                for key in props.keys().filter(|k| k.contains("secret")) {
                    // the file tools name a secrets document (a path), which is not a run's secret
                    let known = matches!(
                        (name, key.as_str()),
                        ("radio_write_plan", "allow_secret_change")
                            | ("file_export", "secrets")
                            | ("file_import", "secrets" | "secrets_from")
                    );
                    assert!(known, "{name} has the property {key}");
                }
            }
        }
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

#[test]
fn the_doc_get_tools_give_the_references_of_a_column_and_a_setting() {
    let rig = Rig::none();
    let e = session(&rig, &[], |c| {
        for (pack, name, list, key, want) in crate::shells::expected_references() {
            let file = crate::common::s(&crate::common::root(pack).join("files").join(name));
            let (tool, args, shape) = if list.is_empty() {
                (
                    "doc_settings_get",
                    json!({"path": file, "setting": key}),
                    "settings",
                )
            } else {
                (
                    "doc_channels_get",
                    json!({"path": file, "list": list}),
                    "columns",
                )
            };
            let got = c.ok(tool, args);
            assert_result(MCP_SCHEMA, Some(tool), &got, key);
            assert_eq!(
                crate::shells::named(&got, shape, key)["references"],
                want,
                "{key}"
            );
        }
        c.opened()
    });
    assert_eq!(e.code, 0, "{}", e.err);
}

/// ADR 0047: `file_export` and `file_import` take the pack options.
#[test]
fn the_file_tools_pass_the_pack_options() {
    let work = Dir::new("mcp-options");
    let (image, doc, out, bad) = (
        s(&crate::common::root("toyclone").join("files/banner_a.tcb")),
        work.path("b.json"),
        work.path("b.tcb"),
        work.path("bad.tcb"),
    );
    let want = std::fs::read(&image).unwrap();
    let secrets = work.path("b.secrets");
    let rig = Rig::none();
    let written = out.clone();
    let refused = bad.clone();
    let e = session(&rig, &[], move |c| {
        let tools = c.request("tools/list", json!({}));
        for name in ["file_export", "file_import"] {
            let tool = tools["result"]["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["name"] == name)
                .unwrap()
                .clone();
            assert!(
                tool["inputSchema"]["properties"]["options"].is_object(),
                "{name}"
            );
        }
        let b = json!({"region": "b"});
        for (options, shifted) in [
            (json!({}), false),
            (json!({"region": "a"}), false),
            (b.clone(), true),
        ] {
            let v = c.ok("file_export", json!({"path": image, "options": options}));
            assert_result(MCP_SCHEMA, Some("file_export"), &v, "yaml");
            assert_eq!(v["text"].as_str().unwrap().contains("tx_hz"), shifted);
        }
        let v = c.ok(
            "file_export",
            json!({"path": image, "output": doc, "lossless": true, "secrets": secrets, "options": b}),
        );
        assert_result(MCP_SCHEMA, Some("file_export"), &v, "file");
        // the banner fixture has secrets: they come from the original file
        let v = c.ok(
            "file_import",
            json!({"document": doc, "output": written, "secrets_from": image, "options": b}),
        );
        assert_result(MCP_SCHEMA, Some("file_import"), &v, "file");
        for (options, named) in [
            (json!({"colour": "red"}), "colour"),
            (json!({"region": "c"}), "region"),
            (json!({"region": 2}), "region"),
        ] {
            let e = c.err(
                "file_export",
                json!({"path": image, "output": refused, "options": options}),
            );
            assert!(e.contains(named), "{e}");
            let e = c.err(
                "file_import",
                json!({"document": doc, "output": refused, "secrets_from": image, "options": options}),
            );
            assert!(e.contains(named), "{e}");
        }
    });
    assert_eq!(e.code, 0, "{}", e.err);
    assert_eq!(std::fs::read(&out).unwrap(), want);
    assert!(!std::path::Path::new(&bad).exists());
}

// ---- fixed arguments of an extension tool (ADR 0060) ---------------------------------------------------------------------

static FIXED_SPEC: rigpack_cli::CommandSpec = rigpack_cli::CommandSpec {
    name: "fixed-echo",
    help: "Echo the arguments.",
    args: &[
        rigpack_cli::ArgSpec::positional("word", rigpack_cli::ValueType::Text, "a word").required(),
        rigpack_cli::ArgSpec::option("count", rigpack_cli::ValueType::Integer, "a number"),
        rigpack_cli::ArgSpec::flag("loud", "a switch"),
    ],
    rest: false,
};

struct FixedEcho;

impl rigpack_cli::Extension for FixedEcho {
    fn command(&self) -> &rigpack_cli::CommandSpec {
        &FIXED_SPEC
    }
    fn run(&self, call: &mut rigpack_cli::Call) -> u8 {
        let _ = writeln!(
            call.out,
            "{}",
            json!({
                "word": call.values.one("word"),
                "count": call.values.one("count"),
                "loud": call.values.flag("loud"),
            })
        );
        0
    }
    fn mcp_tier(&self) -> Option<rigpack_cli::McpTier> {
        Some(rigpack_cli::McpTier::ReadOnly)
    }
    fn mcp_fixed(&self) -> Vec<(&'static str, rigpack_cli::McpFixed)> {
        vec![
            ("loud", rigpack_cli::McpFixed::Flag(true)),
            ("count", rigpack_cli::McpFixed::Text("5")),
        ]
    }
}

static FIXED_ECHO: FixedEcho = FixedEcho;
static FIXED_PRODUCT: rigpack_cli::Product = rigpack_cli::Product {
    name: "toykit",
    version: "0.0.1",
    about: "A product whose extension tool fixes arguments",
    kit: &crate::common::KIT,
    extensions: &[&FIXED_ECHO],
    radios: &[],
};

#[test]
fn a_stdio_session_serves_an_extension_tool_with_its_fixed_arguments_and_the_command_line_is_unchanged(
) {
    let rig = Rig::none();
    let e = session_of(&FIXED_PRODUCT, &rig, &[], |c| {
        let tools = c.request("tools/list", json!({}));
        let tool = tools["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == "fixed-echo")
            .unwrap()
            .clone();
        let named = c.err("fixed-echo", json!({"word": "w", "loud": false}));
        let ran = c.ok("fixed-echo", json!({"word": "w"}));
        (tool, named, ran)
    });
    assert_eq!(e.code, 0, "{}", e.err);
    let (tool, named, ran) = e.value;
    let schema = &tool["inputSchema"];
    assert_eq!(schema["additionalProperties"], false);
    assert_eq!(schema["required"], json!(["word"]));
    let keys: Vec<&str> = schema["properties"]
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    assert_eq!(keys, ["word"]);
    assert!(named.contains("unknown argument"), "{named}");
    assert_eq!(ran, json!({"word": "w", "count": "5", "loud": true}));
    // the command line takes the arguments as before
    let mut out = Vec::new();
    let mut err = Vec::new();
    let argv: Vec<String> = ["toykit", "fixed-echo", "w"]
        .iter()
        .map(|s| (*s).to_owned())
        .collect();
    assert_eq!(
        rigpack_cli::run(&FIXED_PRODUCT, &argv, &mut out, &mut err),
        0
    );
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v, json!({"word": "w", "count": null, "loud": false}));
}
