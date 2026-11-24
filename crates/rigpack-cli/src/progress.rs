//! `--progress`: how far a radio session is, rendered on stderr (never on stdout, so neither a result nor `--json`
//! is touched).
//!
//! * A terminal gets one updating line (`\r`, cleared at the end): phase, done/total with the unit, percent and the
//!   elapsed time.
//! * Anything else (a pipe, a file, CI) gets one plain line per phase change and one per 10 % step, so a log stays
//!   short.
//!
//! The renderer holds no clock and no stream: the caller passes the elapsed time and the writer, which keeps it
//! testable in both modes.

use std::io::Write;
use std::time::Duration;

/// Clear from the cursor to the end of the line (ANSI).
const CLEAR_LINE: &str = "\r\x1b[K";

/// How far a phase of a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Progress {
    /// The phase (`read`, `backup`, `write`, `read-back`).
    pub phase: &'static str,
    /// What is counted.
    pub unit: &'static str,
    pub done: usize,
    pub total: usize,
}

/// The renderer.
pub(crate) struct ProgressLine {
    terminal: bool,
    /// The run being shown: phase and total.
    key: Option<(&'static str, usize)>,
    /// The last 10 % step printed in plain mode (10 = complete).
    decile: Option<usize>,
    drawn: bool,
}

fn percent(p: &Progress) -> usize {
    (p.done * 100).checked_div(p.total).unwrap_or(100)
}

/// `1m05s` or `7.3s`.
fn elapsed_text(d: Duration) -> String {
    let s = d.as_secs_f64();
    if s >= 60.0 {
        format!("{}m{:02}s", d.as_secs() / 60, d.as_secs() % 60)
    } else {
        format!("{s:.1}s")
    }
}

impl ProgressLine {
    pub(crate) fn new(terminal: bool) -> ProgressLine {
        ProgressLine {
            terminal,
            key: None,
            decile: None,
            drawn: false,
        }
    }

    /// Show one report. `elapsed` is the time since the session started.
    pub(crate) fn update(&mut self, out: &mut dyn Write, p: &Progress, elapsed: Duration) {
        let pct = percent(p);
        let line = format!("{}: {}/{} {} ({pct}%)", p.phase, p.done, p.total, p.unit);
        if self.terminal {
            let _ = write!(out, "{CLEAR_LINE}{line}  {}", elapsed_text(elapsed));
            let _ = out.flush();
            self.drawn = true;
            return;
        }
        let key = (p.phase, p.total);
        let new_run = self.key != Some(key);
        let decile = pct / 10;
        if new_run || self.decile.is_none_or(|d| decile > d) {
            let _ = writeln!(out, "{line}");
            self.decile = Some(decile);
        }
        self.key = Some(key);
    }

    /// The session ended: a terminal line is cleared, so the messages that follow start on a clean line.
    pub(crate) fn finish(&mut self, out: &mut dyn Write) {
        if self.terminal && self.drawn {
            let _ = write!(out, "{CLEAR_LINE}");
            let _ = out.flush();
            self.drawn = false;
        }
    }
}

#[cfg(test)]
#[path = "progress_tests.rs"]
mod tests;
