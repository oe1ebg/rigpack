//! The per-run secret of the `read` and `write` subcommands (SPEC R13, G3, ADR 0040 WP-A4).
//!
//! The caller names, in each run, exactly one source of the secret: `--secret-prompt` (one line from the terminal, not
//! echoed), `--secret-stdin` (standard input up to its end) or `--secret-env NAME` (only the variable `NAME`). There is no
//! value option, no default variable, no file and no configuration: a `--secret` argument is a usage error whose text
//! never contains the value. A run without a source reads neither stdin nor any variable and does not prompt.
//!
//! The in-process callers (the Python binding) hand the secret over through [`SecretIo::preset`], never through the
//! arguments. The secret goes to the driver as the per-run secret of that run only ([`rigpack_io::Driver::with_secret`]);
//! this module prints, logs and stores nothing of it, and every message names the option or the variable name only.

use std::io::{IsTerminal, Read};

use rigpack_proto::SecretValue;

use crate::radio::RadioIo;
use crate::util::line;
use crate::{Call, NOT_IMPLEMENTED};

/// Why a variable has no usable value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EnvError {
    /// The variable is not set.
    NotPresent,
    /// The variable is set to text that is not Unicode.
    NotUnicode,
}

/// The reader of the variable that a run names: its value, or why it has none.
pub type EnvReader = Box<dyn FnMut(&str) -> Result<String, EnvError>>;

/// The no-echo line reader of `--secret-prompt`.
pub type PromptReader = Box<dyn FnMut() -> std::io::Result<String>>;

/// The sources a run may take its secret from. [`SecretIo::system`] is the real one; a test supplies its own.
pub struct SecretIo {
    /// Standard input, read only for `--secret-stdin`.
    pub stdin: Box<dyn Read>,
    /// The value of the one variable that `--secret-env NAME` names, and of no other variable.
    pub env: EnvReader,
    /// The no-echo line reader for `--secret-prompt`; `None` without a terminal.
    pub prompt: Option<PromptReader>,
    /// The secret of the next run, handed over in process by a binding (never through the arguments). The run takes it
    /// and leaves `None`, so a later run has none unless one is given again.
    pub preset: Option<String>,
}

impl SecretIo {
    /// The system sources: the real standard input, the process environment and, with a terminal, the no-echo prompt.
    pub fn system() -> SecretIo {
        SecretIo {
            stdin: Box::new(std::io::stdin()),
            env: Box::new(|name| match std::env::var(name) {
                Ok(v) => Ok(v),
                Err(std::env::VarError::NotPresent) => Err(EnvError::NotPresent),
                Err(std::env::VarError::NotUnicode(_)) => Err(EnvError::NotUnicode),
            }),
            prompt: std::io::stdin()
                .is_terminal()
                .then(|| Box::new(rpassword::read_password) as Box<dyn FnMut() -> _>),
            preset: None,
        }
    }

    /// No source at all: an empty standard input, no variable and no terminal. What a test or a binding that gives no
    /// secret source uses.
    pub fn none() -> SecretIo {
        SecretIo {
            stdin: Box::new(std::io::empty()),
            env: Box::new(|_| Err(EnvError::NotPresent)),
            prompt: None,
            preset: None,
        }
    }
}

/// The text without one trailing line end (LF or CRLF).
pub(crate) fn without_line_end(text: &str) -> &str {
    text.strip_suffix("\r\n")
        .or_else(|| text.strip_suffix('\n'))
        .unwrap_or(text)
}

fn usage(call: &mut Call, message: &str) -> u8 {
    line(call.err, &format!("usage: {message}"));
    NOT_IMPLEMENTED
}

/// The secret of this run from the one source the caller named, or `None` when the run names none. A usage error (exit
/// code 2) is returned before anything is opened or written. `slot` names the unlock slot for the prompt when it is known.
pub(crate) fn take(
    call: &mut Call,
    io: &mut RadioIo,
    slot: Option<&str>,
) -> Result<Option<SecretValue>, u8> {
    let v = call.values;
    let prompt = v.flag("secret-prompt");
    let stdin = v.flag("secret-stdin");
    let env = v.one("secret-env");
    let preset = io.secrets.preset.take();
    let named = [prompt, stdin, env.is_some(), preset.is_some()]
        .iter()
        .filter(|b| **b)
        .count();
    if named > 1 {
        return Err(usage(
            call,
            "give one secret source only: --secret-prompt, --secret-stdin or --secret-env NAME",
        ));
    }
    let text = if let Some(text) = preset {
        text
    } else if prompt {
        let Some(read) = io.secrets.prompt.as_mut() else {
            return Err(usage(call, "--secret-prompt needs a terminal"));
        };
        let what = slot.map_or("the secret".to_string(), |s| format!("the secret {s:?}"));
        line(call.err, &format!("enter {what} (it is not shown):"));
        match read() {
            Ok(t) => without_line_end(&t).to_string(),
            Err(_) => return Err(usage(call, "--secret-prompt could not read the terminal")),
        }
    } else if stdin {
        let mut bytes = Vec::new();
        if io.secrets.stdin.read_to_end(&mut bytes).is_err() {
            return Err(usage(call, "--secret-stdin could not read standard input"));
        }
        match String::from_utf8(bytes) {
            Ok(t) => without_line_end(&t).to_string(),
            Err(_) => return Err(usage(call, "--secret-stdin is not valid UTF-8 text")),
        }
    } else if let Some(name) = env {
        if name.is_empty() {
            return Err(usage(call, "--secret-env needs the name of a variable"));
        }
        match (io.secrets.env)(name) {
            Ok(t) => t,
            Err(EnvError::NotPresent) => {
                return Err(usage(
                    call,
                    &format!("--secret-env {name}: the variable is not set"),
                ))
            }
            Err(EnvError::NotUnicode) => {
                return Err(usage(
                    call,
                    &format!("--secret-env {name}: the variable is not Unicode text"),
                ))
            }
        }
    } else {
        return Ok(None);
    };
    if text.is_empty() {
        let source = if prompt {
            "--secret-prompt"
        } else if stdin {
            "--secret-stdin"
        } else if let Some(name) = env {
            return Err(usage(
                call,
                &format!("--secret-env {name}: the variable is empty"),
            ));
        } else {
            "the secret"
        };
        return Err(usage(call, &format!("{source}: the secret is empty")));
    }
    Ok(Some(SecretValue::new(&text)))
}

/// A `--secret` or `--secret=...` argument: refused before the arguments are parsed, so that no parser message can carry
/// the value. Returns the refusal text, which names the option only.
pub(crate) fn value_option(args: &[String]) -> Option<&'static str> {
    // after a bare `--` every word is a value, not an option
    let end = args.iter().position(|a| a == "--").unwrap_or(args.len());
    args[..end]
        .iter()
        .any(|a| a == "--secret" || a.starts_with("--secret="))
        .then_some(
            "usage: there is no --secret option; name a source: --secret-prompt, --secret-stdin or --secret-env NAME",
        )
}
