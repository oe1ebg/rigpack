//! The progress renderer in both modes (SPEC R13).

use std::time::Duration;

use crate::progress::{Progress, ProgressLine};

const CLEAR: &str = "\r\x1b[K";

fn p(phase: &'static str, done: usize, total: usize) -> Progress {
    Progress {
        phase,
        unit: "bytes",
        done,
        total,
    }
}

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

#[test]
fn a_terminal_gets_one_updating_line_that_is_cleared_at_the_end() {
    let mut line = ProgressLine::new(true);
    let mut out = Vec::new();
    line.update(&mut out, &p("read", 1, 4), secs(2));
    line.update(&mut out, &p("read", 2, 4), secs(75));
    let text = String::from_utf8(out.clone()).unwrap();
    assert_eq!(text.matches('\r').count(), 2);
    assert!(!text.contains('\n'));
    assert!(text.contains("read: 1/4 bytes (25%)  2.0s"), "{text:?}");
    assert!(text.ends_with("read: 2/4 bytes (50%)  1m15s"), "{text:?}");
    line.finish(&mut out);
    assert!(String::from_utf8(out.clone()).unwrap().ends_with(CLEAR));
    let len = out.len();
    line.finish(&mut out);
    assert_eq!(out.len(), len, "a second finish writes nothing more");
}

#[test]
fn a_terminal_that_never_drew_writes_nothing_at_the_end() {
    let mut out = Vec::new();
    ProgressLine::new(true).finish(&mut out);
    assert!(out.is_empty());
}

#[test]
fn a_plain_stream_gets_a_line_per_phase_and_per_ten_percent() {
    let mut line = ProgressLine::new(false);
    let mut out = Vec::new();
    for done in 1..=126 {
        line.update(&mut out, &p("read", done, 126), secs(1));
    }
    line.update(&mut out, &p("write", 1, 2), secs(2));
    line.update(&mut out, &p("write", 2, 2), secs(2));
    // the same phase again with another total starts a new run
    line.update(&mut out, &p("write", 1, 22), secs(3));
    let text = String::from_utf8(out.clone()).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(!text.contains('\r') && !text.contains('\x1b'));
    assert_eq!(lines[0], "read: 1/126 bytes (0%)");
    assert_eq!(lines.iter().filter(|l| l.starts_with("read:")).count(), 11);
    assert_eq!(lines[10], "read: 126/126 bytes (100%)");
    assert_eq!(lines[11], "write: 1/2 bytes (50%)");
    assert_eq!(lines[12], "write: 2/2 bytes (100%)");
    assert_eq!(lines[13], "write: 1/22 bytes (4%)");
    let len = out.len();
    line.finish(&mut out);
    assert_eq!(out.len(), len, "finish writes nothing in plain mode");
}

#[test]
fn an_empty_total_counts_as_complete() {
    let mut out = Vec::new();
    ProgressLine::new(false).update(&mut out, &p("write", 0, 0), secs(0));
    assert_eq!(String::from_utf8(out).unwrap(), "write: 0/0 bytes (100%)\n");
}
