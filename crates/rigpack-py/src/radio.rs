//! The radio operations of the binding: `ports`, `read`, `read_diagnostic`, `read_record`, `write` and `restore` (decision D1
//! of ADR 0024).
//!
//! Each one runs in-process as the product's own command line command with `--json`, through `rigpack_cli::run_with`. That
//! is the shell's path through the one public driver and its one session loop. Python gets the JSON result, and no
//! machine, no frame and no way to send bytes. The argument vector is built only from the typed parameters below and
//! from a fixed list of option names: no Python value becomes a free argument, a subcommand name or an option that is
//! not listed here.

use std::path::PathBuf;

use pyo3::prelude::*;
use rigpack_cli::{run_with, RadioIo};
use serde_json::Value;

use crate::api::{guard, product};
use crate::convert::to_py;
use crate::errors::{radio_error, request};

/// The exit codes of the shell (`rigpack_cli`): a usage error, a read-back that differs, a refusal.
const USAGE: u8 = 2;
const DIFFERENT: u8 = 3;
const REFUSAL: u8 = 4;

/// What a command returned: its exit code and the two streams as text.
struct Ran {
    code: u8,
    out: String,
    err: String,
}

/// The options of the commands, the only ones this module passes.
mod opt {
    pub const JSON: &str = "--json";
    pub const ALL: &str = "--all";
    pub const PORT: &str = "--port";
    pub const RADIO: &str = "--radio";
    pub const MODEL: &str = "--model";
    pub const OUT: &str = "--out";
    pub const BACKUP_DIR: &str = "--backup-dir";
    pub const FORCE: &str = "--force";
    pub const MODE: &str = "--mode";
    pub const LIVE: &str = "--live";
    pub const ALL_BLOCKS: &str = "--all-blocks";
    pub const CONFIRM_VARIANT: &str = "--confirm-variant";
    pub const ALLOW_UNVERIFIED: &str = "--allow-unverified";
    pub const CLONE: &str = "--clone";
    pub const ALLOW_SECRET_CHANGE: &str = "--allow-secret-change";
    pub const EXPECTED_PLAN: &str = "--expected-plan";
    pub const OPERATOR_VALUE: &str = "--operator-value";
    pub const HOST_NAME: &str = "--host-name";
    pub const ADAPTER_ADDRESS: &str = "--adapter-address";
    pub const SET: &str = "--set";
    pub const REGION: &str = "--region";
    pub const ID: &str = "--id";
    pub const SUB: &str = "--sub";
    pub const ENTRY: &str = "--entry";
    pub const OUT_DIR: &str = "--out-dir";
    pub const INCLUDE_PRIVATE: &str = "--include-private";
    pub const SECRET_ENV: &str = "--secret-env";
}

thread_local! {
    /// The KeyboardInterrupt that the signal check of the running call took, for the error's cause.
    static CAUGHT: std::cell::RefCell<Option<PyErr>> = const { std::cell::RefCell::new(None) };
}

/// Install the Ctrl-C check of `identify`, `read`, `write` and `restore` unless the caller (a test fake) set its own handle. At each progress
/// point it runs the interpreter's own signal check; a pending KeyboardInterrupt is kept as the cause and raises the
/// handle. The session holds the GIL throughout, so this is the only way an interrupt can arrive.
fn ctrl_c(io: &mut RadioIo) {
    CAUGHT.with(|c| *c.borrow_mut() = None);
    if io.interrupt.is_none() {
        io.set_interrupt(Box::new(signal_pending));
    }
}

/// Ask the interpreter for a pending signal: `true` when a KeyboardInterrupt was pending (kept as the error's cause).
pub fn signal_pending() -> bool {
    Python::attach(|py| match py.check_signals() {
        Ok(()) => false,
        Err(e) => {
            CAUGHT.with(|c| *c.borrow_mut() = Some(e));
            true
        }
    })
}

/// Deliver a Ctrl-C to the interpreter as a real SIGINT would (the trip that the next signal check takes).
#[allow(unsafe_code)]
pub fn simulate_ctrl_c() {
    // SAFETY: PyErr_SetInterrupt only sets the interpreter's interrupt flag; it is documented as callable at any time.
    unsafe { pyo3::ffi::PyErr_SetInterrupt() }
}

/// The error of a failed `identify`, `read`, `write` or `restore`, with the KeyboardInterrupt as its cause when the run was interrupted.
fn run_failure(py: Python<'_>, ran: &Ran) -> PyErr {
    let err = failure(py, ran);
    if let Some(cause) = CAUGHT.with(|c| c.borrow_mut().take()) {
        err.set_cause(py, Some(cause));
    }
    err
}

fn execute(py: Python<'_>, tail: Vec<String>, io: &mut RadioIo) -> PyResult<Ran> {
    let product = product(py)?;
    let mut args = vec![product.name.to_owned()];
    args.extend(tail);
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = run_with(product, &args, io, &mut out, &mut err);
    Ok(Ran {
        code,
        out: String::from_utf8_lossy(&out).into_owned(),
        err: String::from_utf8_lossy(&err).into_owned(),
    })
}

/// The JSON values of the lines of stdout.
fn lines(ran: &Ran) -> Vec<Value> {
    ran.out
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// The error of a command that did not end with 0.
fn failure(py: Python<'_>, ran: &Ran) -> PyErr {
    let json = lines(ran).into_iter().next();
    let code = json
        .as_ref()
        .and_then(|v| v.get("code"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let text = json
        .as_ref()
        .and_then(|v| v.get("message"))
        .and_then(Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| ran.err.trim().to_owned());
    let text = if text.is_empty() {
        format!("the command ended with exit code {}", ran.code)
    } else {
        text
    };
    let events = json.as_ref().and_then(|v| v.get("events")).cloned();
    let step = json.as_ref().and_then(|v| v.get("step")).cloned();
    let err = match ran.code {
        // exit 2 is a refused request, except the driver's `generated-source-missing` (a host value the caller
        // did not supply or that does not fit) and its `operator-value-*` refusals (a missing, invalid or unknown
        // operator value) and its `secret-missing` and `secret-invalid` refusals (the run's secret, ADR 0040 WP-A4): those are driver errors with their code and exit code 2
        USAGE
            if !matches!(
                code.as_deref(),
                Some(
                    "generated-source-missing"
                        | "operator-value-missing"
                        | "operator-value-invalid"
                        | "operator-value-unknown"
                        | "secret-missing"
                        | "secret-invalid"
                )
            ) =>
        {
            request(py, text)
        }
        DIFFERENT | REFUSAL => radio_error(py, "driver", text, code, ran.code),
        // exit 1: nothing was opened or the open failed (no driver code, or an I/O code), else the driver ended it
        _ => match code.as_deref() {
            None | Some("io") => radio_error(py, "transport", text, code, ran.code),
            Some(_) => radio_error(py, "driver", text, code, ran.code),
        },
    };
    // the error of an identify, read, write or restore run carries the events collected before the failure; the error
    // of a restore run also names the step that failed, when one did
    for (name, value) in [("events", events), ("step", step)] {
        if let Some(value) = value {
            if let Err(e) = to_py(py, &value).and_then(|v| err.value(py).setattr(name, v)) {
                return e;
            }
        }
    }
    err
}

/// The one JSON result of a command, or its error.
fn one<'py>(py: Python<'py>, ran: Ran) -> PyResult<Bound<'py, PyAny>> {
    if ran.code != 0 {
        return Err(failure(py, &ran));
    }
    let mut all = lines(&ran);
    if all.len() != 1 {
        return Err(crate::errors::internal(
            py,
            format!("expected one result, got {}", all.len()),
        ));
    }
    to_py(py, &all.remove(0))
}

/// The serial ports of the machine with their class: the offered ones, or with `include_all` every port.
pub fn ports_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    include_all: bool,
) -> PyResult<Bound<'py, PyAny>> {
    let mut argv: Vec<String> = vec!["ports".into(), opt::JSON.into()];
    if include_all {
        argv.push(opt::ALL.into());
    }
    let ran = execute(py, argv, io)?;
    if ran.code != 0 {
        return Err(failure(py, &ran));
    }
    let rows = Value::Array(lines(&ran));
    to_py(py, &rows)
}

/// What `read` needs, as typed values.
pub struct ReadArgs<'a> {
    pub radio: &'a str,
    pub model: &'a str,
    pub port: Option<&'a str>,
    pub out: Option<&'a std::path::Path>,
    pub backup_dir: Option<&'a std::path::Path>,
    pub force: bool,
    /// How the read runs: `plan` (the default), `radio-started`, `grown`, `prepared` or `prepared-announced`. The CLI refuses another text as a usage
    /// error, which this binding raises as its request error.
    pub mode: Option<&'a str>,
    /// The secret of this run only (ADR 0040 WP-A4), handed over in process, never through the arguments.
    pub secret: Option<&'a str>,
    /// The name of the variable that holds the secret of this run (`--secret-env NAME`).
    pub secret_env: Option<&'a str>,
}

/// The `secret` and `secret_env` arguments of Python as text: each a `str` or none, and not both. Anything else is the
/// binding's request error before anything runs; the message never carries a given value.
pub fn secret_pair<'a>(
    py: Python<'_>,
    secret: Option<&'a Bound<'_, PyAny>>,
    secret_env: Option<&'a Bound<'_, PyAny>>,
) -> PyResult<(Option<String>, Option<String>)> {
    use pyo3::types::PyString;
    let text = |v: Option<&Bound<'_, PyAny>>, name: &str| -> PyResult<Option<String>> {
        match v {
            None => Ok(None),
            Some(v) if v.is_none() => Ok(None),
            Some(v) => match v.cast::<PyString>() {
                Ok(s) => s.extract::<String>().map(Some),
                Err(_) => Err(request(py, format!("{name} must be a str"))),
            },
        }
    };
    let (secret, env) = (text(secret, "secret")?, text(secret_env, "secret_env")?);
    if secret.is_some() && env.is_some() {
        return Err(request(
            py,
            "give secret or secret_env, not both".to_owned(),
        ));
    }
    Ok((secret, env))
}

/// Put the secret source of a run into the run: the secret into `io` (never into the arguments), the variable name as
/// `--secret-env NAME`.
fn secret_source(
    py: Python<'_>,
    io: &mut RadioIo,
    tail: &mut Vec<String>,
    secret: Option<&str>,
    secret_env: Option<&str>,
) -> PyResult<()> {
    if secret.is_some() && secret_env.is_some() {
        return Err(request(
            py,
            "give secret or secret_env, not both".to_owned(),
        ));
    }
    io.secrets.preset = secret.map(str::to_owned);
    if let Some(name) = secret_env {
        tail.push(format!("{}={name}", opt::SECRET_ENV));
    }
    Ok(())
}

fn text<'a>(py: Python<'_>, p: &'a std::path::Path, what: &str) -> PyResult<&'a str> {
    p.to_str()
        .ok_or_else(|| request(py, format!("{what}: the path is not valid text")))
}

/// Read the radio into the file `out`.
pub fn read_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &ReadArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let Some(out) = a.out else {
        return Err(request(
            py,
            "read needs out: the file to write the image to",
        ));
    };
    let mut tail: Vec<String> = vec![
        "read".into(),
        opt::JSON.into(),
        opt::RADIO.into(),
        a.radio.into(),
        format!("{}={}", opt::MODEL, a.model),
        opt::OUT.into(),
        text(py, out, "out")?.into(),
    ];
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    if let Some(d) = a.backup_dir {
        tail.extend([opt::BACKUP_DIR.into(), text(py, d, "backup_dir")?.into()]);
    }
    if a.force {
        tail.push(opt::FORCE.into());
    }
    if let Some(m) = a.mode {
        tail.push(format!("{}={m}", opt::MODE));
    }
    secret_source(py, io, &mut tail, a.secret, a.secret_env)?;
    ctrl_c(io);
    let ran = execute(py, tail, io)?;
    if ran.code != 0 {
        return Err(run_failure(py, &ran));
    }
    one(py, ran)
}

/// What `read_diagnostic` needs, as typed values.
pub struct DiagnosticArgs<'a> {
    pub radio: &'a str,
    pub model: &'a str,
    pub region: u32,
    pub port: Option<&'a str>,
    /// The existing folder that takes the diagnostic blob; without it the product's default backup folder.
    pub backup_dir: Option<&'a std::path::Path>,
}

/// Read the diagnostic region `region` of the radio: the product's `read-diagnostic --json`. The blob is saved in the
/// backup folder as a diagnostic blob; its bytes are not in the result.
pub fn read_diagnostic_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &DiagnosticArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec![
        "read-diagnostic".into(),
        opt::JSON.into(),
        opt::RADIO.into(),
        a.radio.into(),
        format!("{}={}", opt::MODEL, a.model),
        format!("{}={}", opt::REGION, a.region),
    ];
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    if let Some(d) = a.backup_dir {
        tail.extend([opt::BACKUP_DIR.into(), text(py, d, "backup_dir")?.into()]);
    }
    let ran = execute(py, tail, io)?;
    one(py, ran)
}

/// What `read_record` needs, as typed values.
pub struct RecordArgs<'a> {
    pub radio: &'a str,
    pub model: &'a str,
    pub id: u32,
    pub sub: u32,
    pub port: Option<&'a str>,
}

/// Read the record `id` with the sub-selector `sub` of the radio: the product's `read-record --json`. Nothing is saved.
pub fn read_record_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &RecordArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec![
        "read-record".into(),
        opt::JSON.into(),
        opt::RADIO.into(),
        a.radio.into(),
        format!("{}={}", opt::MODEL, a.model),
        format!("{}={}", opt::ID, a.id),
        format!("{}={}", opt::SUB, a.sub),
    ];
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    let ran = execute(py, tail, io)?;
    one(py, ran)
}

/// What `files_list` and `files_export` need, as typed values. `export` is the entry index and the output folder of an
/// export; `None` lists the files.
pub struct FilesArgs<'a> {
    pub radio: &'a str,
    pub model: &'a str,
    pub port: Option<&'a str>,
    pub export: Option<(u32, &'a std::path::Path)>,
}

/// The file session of the radio, read-only: the product's `files list --json` or `files export --json`.
pub fn files_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &FilesArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec![
        "files".into(),
        if a.export.is_some() { "export" } else { "list" }.into(),
        opt::JSON.into(),
        opt::RADIO.into(),
        a.radio.into(),
        format!("{}={}", opt::MODEL, a.model),
    ];
    if let Some((entry, dir)) = a.export {
        tail.push(format!("{}={}", opt::ENTRY, entry));
        tail.push(format!("{}={}", opt::OUT_DIR, dir.display()));
    }
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    let ran = execute(py, tail, io)?;
    one(py, ran)
}

/// What `device_info` needs, as typed values.
pub struct DeviceInfoArgs<'a> {
    pub radio: &'a str,
    pub model: &'a str,
    pub port: Option<&'a str>,
    pub include_private: bool,
}

/// Read the declared device-info entries of the radio: the product's `device-info --json`. Private entries are left
/// out (and listed by name) unless `include_private`.
pub fn device_info_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &DeviceInfoArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec![
        "device-info".into(),
        opt::JSON.into(),
        opt::RADIO.into(),
        a.radio.into(),
        format!("{}={}", opt::MODEL, a.model),
    ];
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    if a.include_private {
        tail.push(opt::INCLUDE_PRIVATE.into());
    }
    let ran = execute(py, tail, io)?;
    one(py, ran)
}

/// What `write` needs, as typed values.
pub struct WriteArgs<'a> {
    pub path: &'a std::path::Path,
    pub radio: Option<&'a str>,
    pub port: Option<&'a str>,
    pub live: bool,
    pub backup_dir: Option<&'a std::path::Path>,
    pub all_blocks: bool,
    /// The per-write confirmation of a variant difference (`--confirm-variant`).
    pub confirm_variant: bool,
    /// The per-write permission to write a model that is listed but not verified (`--allow-unverified`).
    pub allow_unverified: bool,
    /// The explicit write kind `clone` of this write (`--clone`, P44).
    pub clone: bool,
    /// The per-write permission to write an image whose secret bytes differ from the radio's (`--allow-secret-change`,
    /// P48).
    pub allow_secret_change: bool,
    /// The host name a live write lays into the image where the pack declares one (a value only).
    pub host_name: Option<&'a str>,
    /// The adapter address as hex digits, for a pack that declares one (a value only).
    pub adapter_address: Option<&'a str>,
    /// The operator values of this write (`--operator-value KEY=VALUE`, P52), key to decimal text. Nothing is
    /// remembered for a later call.
    pub operator_values: Vec<(String, String)>,
    /// The `plan_digest` of the confirmed dry run (`--expected-plan`, ADR 0044 S2): a live write whose own plan differs
    /// ends with `plan-differs` before any line opens.
    pub expected_plan: Option<&'a str>,
    /// The secret of this run only (ADR 0040 WP-A4), handed over in process, never through the arguments.
    pub secret: Option<&'a str>,
    /// The name of the variable that holds the secret of this run (`--secret-env NAME`).
    pub secret_env: Option<&'a str>,
}

/// The operator values of a Python dict: key (str) to a non-negative int or a decimal str, as decimal text in key
/// order. Anything else is a `TypeError` (a `bool` is not an int here) before anything runs.
pub fn operator_pairs(
    values: Option<&Bound<'_, pyo3::types::PyDict>>,
) -> PyResult<Vec<(String, String)>> {
    use pyo3::types::{PyBool, PyInt, PyString};
    let Some(d) = values else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for (k, v) in d.iter() {
        let key: String = k
            .cast::<PyString>()
            .map_err(|_| {
                pyo3::exceptions::PyTypeError::new_err("operator_values keys must be str")
            })?
            .extract()?;
        let text = if v.is_instance_of::<PyBool>() {
            None
        } else if v.is_instance_of::<PyInt>() {
            v.extract::<u64>().ok().map(|n| n.to_string())
        } else {
            v.cast::<PyString>()
                .ok()
                .and_then(|s| s.extract::<String>().ok())
        };
        let Some(text) = text else {
            return Err(pyo3::exceptions::PyTypeError::new_err(format!(
                "operator_values[{key:?}] must be a non-negative int or a decimal str"
            )));
        };
        out.push((key, text));
    }
    out.sort();
    Ok(out)
}

/// Write the image `path` to the radio: a dry run unless `live`.
pub fn write_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &WriteArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec!["write".into(), opt::JSON.into()];
    if let Some(r) = a.radio {
        tail.extend([opt::RADIO.into(), r.into()]);
    }
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    if a.live {
        tail.push(opt::LIVE.into());
    }
    if let Some(d) = a.backup_dir {
        tail.extend([opt::BACKUP_DIR.into(), text(py, d, "backup_dir")?.into()]);
    }
    if a.all_blocks {
        tail.push(opt::ALL_BLOCKS.into());
    }
    if a.confirm_variant {
        tail.push(opt::CONFIRM_VARIANT.into());
    }
    if a.allow_unverified {
        tail.push(opt::ALLOW_UNVERIFIED.into());
    }
    if a.clone {
        tail.push(opt::CLONE.into());
    }
    if a.allow_secret_change {
        tail.push(opt::ALLOW_SECRET_CHANGE.into());
    }
    // the host values: values only, they select nothing; the driver refuses one that does not fit
    if let Some(h) = a.host_name {
        tail.push(format!("{}={h}", opt::HOST_NAME));
    }
    if let Some(d) = a.adapter_address {
        tail.push(format!("{}={d}", opt::ADAPTER_ADDRESS));
    }
    for (k, v) in &a.operator_values {
        tail.push(format!("{}={k}={v}", opt::OPERATOR_VALUE));
    }
    if let Some(d) = a.expected_plan {
        tail.push(format!("{}={d}", opt::EXPECTED_PLAN));
    }
    secret_source(py, io, &mut tail, a.secret, a.secret_env)?;
    // the image comes last, after a `--`: a path that starts with a dash is still a path
    tail.push("--".into());
    tail.push(text(py, a.path, "path")?.into());
    ctrl_c(io);
    let ran = execute(py, tail, io)?;
    if ran.code != 0 {
        return Err(run_failure(py, &ran));
    }
    one(py, ran)
}

/// What `restore` needs, as typed values.
pub struct RestoreArgs<'a> {
    pub path: &'a std::path::Path,
    pub radio: Option<&'a str>,
    pub port: Option<&'a str>,
    /// The live items to set after the restart, key and JSON value (`--set KEY=VALUE`).
    pub items: Vec<(String, Value)>,
    pub live: bool,
    pub backup_dir: Option<&'a std::path::Path>,
    /// The per-run permission to restore a model that is listed but not verified (`--allow-unverified`).
    pub allow_unverified: bool,
    /// The operator values of this run, key and decimal text (`--operator-value KEY=VALUE`, P52).
    pub operator_values: Vec<(String, String)>,
}

/// Restore the backup file `path` to the radio: a dry run unless `live`. The three-step run is the driver's.
pub fn restore_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &RestoreArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec!["restore".into(), opt::JSON.into()];
    if let Some(r) = a.radio {
        tail.extend([opt::RADIO.into(), r.into()]);
    }
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    for (k, v) in &a.items {
        tail.push(format!("{}={k}={v}", opt::SET));
    }
    if a.live {
        tail.push(opt::LIVE.into());
    }
    if let Some(d) = a.backup_dir {
        tail.extend([opt::BACKUP_DIR.into(), text(py, d, "backup_dir")?.into()]);
    }
    if a.allow_unverified {
        tail.push(opt::ALLOW_UNVERIFIED.into());
    }
    for (k, v) in &a.operator_values {
        tail.push(format!("{}={k}={v}", opt::OPERATOR_VALUE));
    }
    tail.push("--".into());
    tail.push(text(py, a.path, "file")?.into());
    ctrl_c(io);
    let ran = execute(py, tail, io)?;
    if ran.code != 0 {
        return Err(run_failure(py, &ran));
    }
    one(py, ran)
}

/// The items of a Python mapping, each value as JSON.
pub fn items_of(items: Option<&Bound<'_, pyo3::types::PyDict>>) -> PyResult<Vec<(String, Value)>> {
    let Some(d) = items else {
        return Ok(Vec::new());
    };
    d.iter()
        .map(|(k, v)| {
            let key: String = k.extract()?;
            Ok((key, crate::convert::from_py(&v, "items")?))
        })
        .collect()
}

/// Restore the backup file `file` to the radio: the image write, the wait for the radio's restart and the live sets of
/// `items`, in the order the pack declares. A dry run (the three-step plan) unless `live`.
#[allow(clippy::too_many_arguments)]
#[pyfunction]
#[pyo3(signature = (file, port=None, radio=None, items=None, live=false, backup_dir=None, allow_unverified=false, operator_values=None))]
pub fn restore<'py>(
    py: Python<'py>,
    file: PathBuf,
    port: Option<&str>,
    radio: Option<&str>,
    items: Option<&Bound<'py, pyo3::types::PyDict>>,
    live: bool,
    backup_dir: Option<PathBuf>,
    allow_unverified: bool,
    operator_values: Option<&Bound<'py, pyo3::types::PyDict>>,
) -> PyResult<Bound<'py, PyAny>> {
    let items = items_of(items)?;
    let operator_values = operator_pairs(operator_values)?;
    guard(py, || {
        let args = RestoreArgs {
            path: &file,
            radio,
            port,
            items,
            live,
            backup_dir: backup_dir.as_deref(),
            allow_unverified,
            operator_values,
        };
        restore_with(py, &mut RadioIo::system(), &args)
    })
}

/// What `identify` needs, as typed values.
pub struct IdentifyArgs<'a> {
    pub radio: Option<&'a str>,
    pub port: Option<&'a str>,
}

/// Ask the radio who it is: the product's `identify --json`.
pub fn identify_with<'py>(
    py: Python<'py>,
    io: &mut RadioIo,
    a: &IdentifyArgs<'_>,
) -> PyResult<Bound<'py, PyAny>> {
    let mut tail: Vec<String> = vec!["identify".into(), opt::JSON.into()];
    if let Some(r) = a.radio {
        tail.extend([opt::RADIO.into(), r.into()]);
    }
    if let Some(p) = a.port {
        tail.extend([opt::PORT.into(), p.into()]);
    }
    ctrl_c(io);
    let ran = execute(py, tail, io)?;
    if ran.code != 0 {
        return Err(run_failure(py, &ran));
    }
    one(py, ran)
}

/// Identify the radio: its model, firmware and image size, read through the driver's read path.
#[pyfunction]
#[pyo3(signature = (radio=None, *, port=None))]
pub fn identify<'py>(
    py: Python<'py>,
    radio: Option<&str>,
    port: Option<&str>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        identify_with(py, &mut RadioIo::system(), &IdentifyArgs { radio, port })
    })
}

/// The serial ports of the machine (the system's transports) with their class; `include_all` lists every port,
/// not only the offered ones.
#[pyfunction]
#[pyo3(signature = (*, include_all=false))]
pub fn ports(py: Python<'_>, include_all: bool) -> PyResult<Bound<'_, PyAny>> {
    guard(py, || ports_with(py, &mut RadioIo::system(), include_all))
}

/// Read the radio `radio` (model `model`) into the file `out`; its backup goes to `backup_dir` or the product's
/// default folder.
#[pyfunction]
#[pyo3(signature = (radio, model, *, port=None, out=None, backup_dir=None, force=false, mode=None, secret=None, secret_env=None))]
#[allow(clippy::too_many_arguments)]
pub fn read<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    port: Option<&str>,
    out: Option<PathBuf>,
    backup_dir: Option<PathBuf>,
    force: bool,
    mode: Option<&str>,
    secret: Option<&Bound<'py, PyAny>>,
    secret_env: Option<&Bound<'py, PyAny>>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let (secret, secret_env) = secret_pair(py, secret, secret_env)?;
        let args = ReadArgs {
            secret: secret.as_deref(),
            secret_env: secret_env.as_deref(),
            radio,
            model,
            port,
            out: out.as_deref(),
            backup_dir: backup_dir.as_deref(),
            force,
            mode,
        };
        read_with(py, &mut RadioIo::system(), &args)
    })
}

/// Read the diagnostic region `region` of the radio `radio` (model `model`). The blob is saved in `backup_dir`, an
/// existing folder, or the product's default folder; the result names the file, its size and its hash.
#[pyfunction]
#[pyo3(signature = (radio, model, region, *, port=None, backup_dir=None))]
pub fn read_diagnostic<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    region: u32,
    port: Option<&str>,
    backup_dir: Option<PathBuf>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let args = DiagnosticArgs {
            radio,
            model,
            region,
            port,
            backup_dir: backup_dir.as_deref(),
        };
        read_diagnostic_with(py, &mut RadioIo::system(), &args)
    })
}

/// Read the record `id` with the sub-selector `sub` of the radio `radio` (model `model`). Nothing is saved; the result
/// carries the record bytes as hex.
#[pyfunction]
#[pyo3(signature = (radio, model, id, sub, *, port=None))]
pub fn read_record<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    id: u32,
    sub: u32,
    port: Option<&str>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let args = RecordArgs {
            radio,
            model,
            id,
            sub,
            port,
        };
        read_record_with(py, &mut RadioIo::system(), &args)
    })
}

/// The files of the radio `radio` (model `model`), read-only: a list of index, name and size. Nothing is saved.
#[pyfunction]
#[pyo3(signature = (radio, model, *, port=None))]
pub fn files_list<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    port: Option<&str>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let args = FilesArgs {
            radio,
            model,
            port,
            export: None,
        };
        files_with(py, &mut RadioIo::system(), &args)
    })
}

/// Export the file `entry` of the list of the radio `radio` (model `model`) into the existing folder `out_dir`, under
/// the file's name. A different existing file is never overwritten (`export-exists-different`); an identical one is
/// reported as already present. There is no delete or write of a radio file.
#[pyfunction]
#[pyo3(signature = (radio, model, entry, out_dir, *, port=None))]
pub fn files_export<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    entry: u32,
    out_dir: std::path::PathBuf,
    port: Option<&str>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let args = FilesArgs {
            radio,
            model,
            port,
            export: Some((entry, out_dir.as_path())),
        };
        files_with(py, &mut RadioIo::system(), &args)
    })
}

/// Read the declared device-info entries of the radio `radio` (model `model`). Private entries are left out and
/// listed by name unless `include_private`.
#[pyfunction]
#[pyo3(signature = (radio, model, *, port=None, include_private=false))]
pub fn device_info<'py>(
    py: Python<'py>,
    radio: &str,
    model: &str,
    port: Option<&str>,
    include_private: bool,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let args = DeviceInfoArgs {
            radio,
            model,
            port,
            include_private,
        };
        device_info_with(py, &mut RadioIo::system(), &args)
    })
}

/// Write the image `path` to the radio. A dry run (the plan) unless `live`; a live write reads and stores a full
/// backup first and reads back after.
#[pyfunction]
#[pyo3(signature = (path, *, radio=None, port=None, live=false, backup_dir=None, all_blocks=false, confirm_variant=false, host_name=None, adapter_address=None, allow_unverified=false, clone=false, allow_secret_change=false, operator_values=None, secret=None, secret_env=None, expected_plan=None))]
#[allow(clippy::too_many_arguments)]
pub fn write<'py>(
    py: Python<'py>,
    path: PathBuf,
    radio: Option<&str>,
    port: Option<&str>,
    live: bool,
    backup_dir: Option<PathBuf>,
    all_blocks: bool,
    confirm_variant: bool,
    host_name: Option<&str>,
    adapter_address: Option<&str>,
    allow_unverified: bool,
    clone: bool,
    allow_secret_change: bool,
    operator_values: Option<&Bound<'py, pyo3::types::PyDict>>,
    secret: Option<&Bound<'py, PyAny>>,
    secret_env: Option<&Bound<'py, PyAny>>,
    expected_plan: Option<&str>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let (secret, secret_env) = secret_pair(py, secret, secret_env)?;
        let args = WriteArgs {
            secret: secret.as_deref(),
            secret_env: secret_env.as_deref(),
            operator_values: operator_pairs(operator_values)?,
            path: &path,
            radio,
            port,
            live,
            backup_dir: backup_dir.as_deref(),
            all_blocks,
            confirm_variant,
            allow_unverified,
            clone,
            allow_secret_change,
            host_name,
            adapter_address,
            expected_plan,
        };
        write_with(py, &mut RadioIo::system(), &args)
    })
}
