//! Regression: `rigpack_cli::main` holds no stdout lock across `run`, so the MCP protocol thread can
//! write (SPEC R13, R14). The real binary runs as a child process over pipes. Every wait has a
//! timeout of 30 s and kills the child (SPEC R16).

use std::io::{BufRead, BufReader, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use serde_json::{json, Value};

const TIMEOUT: Duration = Duration::from_secs(30);

struct Server {
    child: Child,
    lines: Receiver<String>,
}

impl Server {
    fn fail(&mut self, what: &str) -> ! {
        let _ = self.child.kill();
        let _ = self.child.wait();
        panic!("timeout of {TIMEOUT:?} or end of output while waiting for {what}");
    }
}

#[test]
fn initialize_is_answered_and_the_child_exits_zero() {
    let home = std::env::temp_dir().join(format!("rigpack-testkit-lock-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_rigpack-testkit"))
        .arg("mcp")
        .env("HOME", &home)
        .env("XDG_DATA_HOME", home.join("xdg"))
        .env("APPDATA", home.join("appdata"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let (tx, lines) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if tx.send(line).is_err() {
                break;
            }
        }
    });
    let mut server = Server { child, lines };

    let req = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                   "clientInfo": {"name": "t", "version": "0"}}});
    writeln!(stdin, "{req}").unwrap();
    stdin.flush().unwrap();

    let deadline = Instant::now() + TIMEOUT;
    let answer: Value = loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match server.lines.recv_timeout(left) {
            Ok(line) => {
                let v: Value = serde_json::from_str(&line).unwrap();
                if v["id"] == 1 {
                    break v;
                }
            }
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => {
                server.fail("the answer to initialize")
            }
        }
    };
    assert_eq!(answer["result"]["serverInfo"]["name"], "rigpack-testkit");

    drop(stdin);
    let deadline = Instant::now() + TIMEOUT;
    let status = loop {
        if let Some(s) = server.child.try_wait().unwrap() {
            break s;
        }
        if Instant::now() >= deadline {
            server.fail("the exit after stdin closed");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
    let _ = std::fs::remove_dir_all(&home);
}
