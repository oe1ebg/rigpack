//! The MCP server ends a session without a panic when the client closes the input (SPEC R14.10).
//! The real binary runs as a child process over pipes. Every wait has a timeout of 30 s and kills
//! the child (SPEC R16).

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const TIMEOUT: Duration = Duration::from_secs(30);

/// Run `mcp` with `input` on stdin, close stdin, and return (stdout, stderr, exit code).
fn run(input: &str) -> (String, String, Option<i32>) {
    let home = std::env::temp_dir().join(format!(
        "rigpack-testkit-close-{}-{}",
        std::process::id(),
        input.len()
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut child: Child = Command::new(env!("CARGO_BIN_EXE_rigpack-testkit"))
        .arg("mcp")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .env("APPDATA", home.join("appdata"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let (otx, orx) = channel();
    let (etx, erx) = channel();
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stdout.read_to_string(&mut s);
        let _ = otx.send(s);
    });
    std::thread::spawn(move || {
        let mut s = String::new();
        let _ = stderr.read_to_string(&mut s);
        let _ = etx.send(s);
    });
    let _ = stdin.write_all(input.as_bytes());
    let _ = stdin.flush();
    drop(stdin);

    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(s) = child.try_wait().unwrap() {
            break s;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("timeout of {TIMEOUT:?} while waiting for the exit after stdin closed");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let out = orx.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    let err = erx.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
    let _ = std::fs::remove_dir_all(&home);
    (out, err, status.code())
}

#[test]
fn input_closed_after_the_requests_still_answers_tools_list() {
    let init = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}});
    let initialized = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    let list = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
    let (out, err, code) = run(&format!("{init}\n{initialized}\n{list}\n"));
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(code, Some(0), "{err}");
    let answer = out
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(l).ok())
        .find(|v| v["id"] == 2)
        .unwrap_or_else(|| panic!("no answer with id 2: {out}"));
    assert!(answer["result"]["tools"].is_array(), "{answer}");
}

#[test]
fn input_closed_before_anything_is_written_exits_zero() {
    let (_, err, code) = run("");
    assert!(!err.contains("panicked"), "{err}");
    assert_eq!(code, Some(0), "{err}");
}
