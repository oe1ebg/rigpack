//! The MCP server of the built binary over stdio (SPEC R14, R16): `rigpack-testkit mcp` as a child process.

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

use crate::common::{command, files, s, Dir};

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

const WRITE: [&str; 4] = [
    "radio_write_plan",
    "radio_write",
    "radio_restore_plan",
    "radio_restore",
];

/// The read timeout of every response and of the exit (SPEC R16).
const TIMEOUT: Duration = Duration::from_secs(30);

struct Session {
    child: Child,
    stdin: Option<ChildStdin>,
    lines: Receiver<String>,
    id: u64,
}

impl Session {
    fn start(home: &Dir, flags: &[&str]) -> Session {
        let mut child = command(home)
            .arg("mcp")
            .args(flags)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take();
        let stdout = child.stdout.take().unwrap();
        let (tx, lines) = channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                if tx.send(line).is_err() {
                    break;
                }
            }
        });
        Session {
            child,
            stdin,
            lines,
            id: 0,
        }
    }

    fn send(&mut self, v: &Value) {
        let stdin = self.stdin.as_mut().unwrap();
        writeln!(stdin, "{v}").unwrap();
        stdin.flush().unwrap();
    }

    fn request(&mut self, method: &str, params: Value) -> Value {
        self.id += 1;
        let id = self.id;
        self.send(&json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params}));
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
                Ok(line) => {
                    let v: Value = serde_json::from_str(&line).unwrap();
                    if v["id"] == id {
                        return v;
                    }
                }
                Err(_) => self.kill(method),
            }
        }
    }

    /// `initialize` and the `initialized` notification; the server's name.
    fn initialize(&mut self) -> String {
        let init = self.request(
            "initialize",
            json!({"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}),
        );
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        init["result"]["serverInfo"]["name"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    fn tools(&mut self) -> Vec<String> {
        let r = self.request("tools/list", json!({}));
        let mut names: Vec<String> = r["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    }

    /// Close stdin and wait for the exit: the exit code. Kills the child after the timeout.
    fn finish(mut self) -> i32 {
        drop(self.stdin.take());
        let deadline = Instant::now() + TIMEOUT;
        loop {
            if let Some(s) = self.child.try_wait().unwrap() {
                return s.code().unwrap();
            }
            if Instant::now() >= deadline {
                self.kill("the exit after stdin closed");
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn kill(&mut self, pending: &str) -> ! {
        let _ = self.child.kill();
        let _ = self.child.wait();
        panic!("timeout of {TIMEOUT:?} or end of output while waiting for {pending}");
    }
}

fn sorted(lists: &[&[&str]]) -> Vec<String> {
    let mut v: Vec<String> = lists
        .iter()
        .flat_map(|l| l.iter())
        .map(|x| (*x).to_owned())
        .collect();
    v.sort();
    v
}

#[test]
fn the_tools_by_flags() {
    let d = Dir::new("mcp-tools");
    let backups = d.path("b");
    let cases: [(&[&str], Vec<String>); 3] = [
        (&[], sorted(&[&READ_ONLY])),
        (&["--read-only"], sorted(&[&READ_ONLY])),
        (
            &["--allow-write", "--backup-dir", &backups],
            sorted(&[&READ_ONLY, &WRITE]),
        ),
    ];
    for (flags, want) in cases {
        let mut c = Session::start(&d, flags);
        assert_eq!(c.initialize(), "rigpack-testkit", "{flags:?}");
        assert_eq!(c.tools(), want, "{flags:?}");
        assert_eq!(c.finish(), 0, "{flags:?}");
    }
}

#[test]
fn allow_write_alone_makes_the_default_backup_folder() {
    let d = Dir::new("mcp-default");
    assert!(!d.default_backups().exists());
    let mut c = Session::start(&d, &["--allow-write"]);
    c.initialize();
    assert_eq!(c.tools(), sorted(&[&READ_ONLY, &WRITE]));
    assert_eq!(c.finish(), 0);
    assert!(d.default_backups().is_dir(), "{:?}", d.default_backups());
}

#[test]
fn a_backup_folder_that_is_a_file_is_refused_before_serving() {
    let d = Dir::new("mcp-refused");
    std::fs::write(d.0.join("file"), b"x").unwrap();
    let o = command(&d)
        .args(["mcp", "--allow-write", "--backup-dir", &d.path("file")])
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(i32::from(rigpack_cli::REFUSED)));
    assert!(o.stdout.is_empty());
    assert!(String::from_utf8(o.stderr)
        .unwrap()
        .contains("--backup-dir"));
}

#[test]
fn a_detect_call_on_a_toyclone_fixture_is_not_an_error() {
    let d = Dir::new("mcp-detect");
    let (_, path) = files("toyclone", &["tcimg", "tcx"]).remove(0);
    let mut c = Session::start(&d, &[]);
    c.initialize();
    let r = c.request(
        "tools/call",
        json!({"name": "file_detect", "arguments": {"path": s(&path)}}),
    );
    assert!(r["error"].is_null(), "{r}");
    assert_eq!(r["result"]["isError"], false, "{r}");
    assert_eq!(c.finish(), 0);
}
