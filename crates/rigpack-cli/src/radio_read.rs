//! The `read-diagnostic` and `read-record` subcommands (schema 0.3.20, P40 and P46): side reads on the read path of
//! one radio. Both go through the public driver, with the port rule of `read` ([`resolve_port`]): without `--port`
//! the one programming port of the radio's own pack is used, with none or several the run is refused.
//!
//! * `read-diagnostic` saves the region blob in the backup folder (`--backup-dir` or the product's default folder,
//!   which must accept files) and never as an image backup.
//! * `read-record` saves nothing and needs no backup folder.

use rigpack_io::device_info::DeviceInfoError;
use rigpack_io::report::{diagnostic_json, record_json};
use rigpack_io::DriverOptions;

use crate::backup_dir;
use crate::radio::{
    driver_failed, openers, pick, resolve_port, run_failed, warn_lines, RadioIo, Watch,
};
use crate::util::line;
use crate::{Call, RadioEntry, NOT_IMPLEMENTED, REFUSED};

type Result<T> = std::result::Result<T, u8>;

/// The value of a numeric option as a `u32`: a missing value is `None`; anything that is not one is a usage error,
/// before any port is opened.
fn number(call: &mut Call, name: &str) -> Result<Option<u32>> {
    let Some(text) = call.values.one(name) else {
        return Ok(None);
    };
    text.parse::<u32>().map(Some).map_err(|_| {
        line(
            call.err,
            &format!(
                "--{name}: {text:?} is not a whole number from 0 to {}",
                u32::MAX
            ),
        );
        NOT_IMPLEMENTED
    })
}

fn required(call: &mut Call, name: &str) -> Result<u32> {
    number(call, name)?.ok_or_else(|| {
        line(call.err, &format!("--{name} is required"));
        NOT_IMPLEMENTED
    })
}

/// `read-diagnostic`.
pub(crate) fn read_diagnostic(
    call: &mut Call,
    io: &mut RadioIo,
    name: &str,
    radios: &[RadioEntry],
) -> u8 {
    match diagnostic_run(call, io, name, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn diagnostic_run(
    call: &mut Call,
    io: &mut RadioIo,
    name: &str,
    radios: &[RadioEntry],
) -> Result<u8> {
    let v = call.values;
    let region = required(call, "region")?;
    let entry = pick(call, radios, v.one("radio"), None)?;
    let model = v.one("model").unwrap_or_default();
    let Some(expected) = entry.expected(model) else {
        line(
            call.err,
            &format!("{}: unknown model code {model:?}", entry.id()),
        );
        return Err(NOT_IMPLEMENTED);
    };
    let port = resolve_port(call, io, entry, NOT_IMPLEMENTED)?;
    let dir = backup_dir::prepare(io, name, v.one("backup-dir")).map_err(|m| {
        line(call.err, &format!("refused: {m}"));
        REFUSED
    })?;
    let watch = Watch::new(io, None, None);
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;
    let options = DriverOptions {
        backup_dir: Some(dir),
        ..DriverOptions::default()
    };
    let mut events = Vec::new();
    let result = opened.read_diagnostic(
        entry,
        options,
        &expected,
        region,
        &mut *io.clock,
        &mut events,
    );
    watch.finish(call.err);
    let blob = match result {
        Ok(b) => b,
        Err(e) => return Ok(run_failed(call, &e, &events, &[])),
    };
    warn_lines(call, &events);
    if call.json {
        line(call.out, &diagnostic_json(&blob).to_string());
    } else {
        line(
            call.out,
            &format!(
                "read diagnostic region {} of model {}: {} bytes into {}; sha256 {}",
                blob.region,
                blob.identity.model,
                blob.data.len(),
                blob.file.display(),
                blob.sha256
            ),
        );
    }
    Ok(crate::OK)
}

/// `read-record`.
pub(crate) fn read_record(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> u8 {
    match record_run(call, io, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn record_run(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> Result<u8> {
    let v = call.values;
    let id = required(call, "id")?;
    let sub = number(call, "sub")?.unwrap_or(0);
    let entry = pick(call, radios, v.one("radio"), None)?;
    let model = v.one("model").unwrap_or_default();
    let Some(expected) = entry.expected(model) else {
        line(
            call.err,
            &format!("{}: unknown model code {model:?}", entry.id()),
        );
        return Err(NOT_IMPLEMENTED);
    };
    if entry.holds_private(id, sub) {
        line(
            call.err,
            &format!(
                "{}: refused: record {id} sub {sub} holds a private device-info entry; use device-info",
                entry.id()
            ),
        );
        return Err(REFUSED);
    }
    let port = resolve_port(call, io, entry, NOT_IMPLEMENTED)?;
    let watch = Watch::new(io, None, None);
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;
    let mut events = Vec::new();
    let result = opened.read_record(entry, &expected, id, sub, &mut *io.clock, &mut events);
    watch.finish(call.err);
    let record = match result {
        Ok(r) => r,
        Err(e) => return Ok(run_failed(call, &e, &events, &[])),
    };
    warn_lines(call, &events);
    if call.json {
        line(call.out, &record_json(&record).to_string());
    } else {
        line(
            call.out,
            &format!(
                "read record {} sub {} of model {}: {} bytes; sha256 {}; hex {}",
                record.id,
                record.sub,
                record.identity.model,
                record.data.len(),
                record.sha256,
                record
                    .data
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
            ),
        );
    }
    Ok(crate::OK)
}

/// `device-info` (schema 0.3.21, P47): the declared device-info entries of one radio. Private entries are left out
/// unless `--include-private`; the bytes of private entries are placeholder bytes in every capture and wire log.
pub(crate) fn device_info(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> u8 {
    match device_info_run(call, io, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn device_info_run(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> Result<u8> {
    let v = call.values;
    let entry = pick(call, radios, v.one("radio"), None)?;
    let model = v.one("model").unwrap_or_default();
    let Some(expected) = entry.expected(model) else {
        line(
            call.err,
            &format!("{}: unknown model code {model:?}", entry.id()),
        );
        return Err(NOT_IMPLEMENTED);
    };
    if !entry.declares_device_info() {
        line(
            call.err,
            &format!(
                "{}: refused: the pack declares no device-info read",
                entry.id()
            ),
        );
        return Err(REFUSED);
    }
    if let Some(c) = v.one("wire-log") {
        crate::radio::overwrite_ok(call, c, v.flag("force"), "--force")?;
    }
    let port = resolve_port(call, io, entry, NOT_IMPLEMENTED)?;
    let watch = Watch::new(io, None, None)
        .wire_log(call, v.one("wire-log"))?
        .masking(entry.private_mask());
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;
    let result = opened.device_info(entry, &expected, v.flag("include-private"), &mut *io.clock);
    watch.finish(call.err);
    let info = match result {
        Ok(i) => i,
        Err(DeviceInfoError::Read(e)) => return Ok(driver_failed(call, &e)),
        Err(e) => {
            line(call.err, &format!("{}: {e}", entry.id()));
            return Ok(crate::FAILED);
        }
    };
    if call.json {
        line(call.out, &info.to_json().to_string());
    } else {
        for e in &info.entries {
            let mark = if e.private { " (private)" } else { "" };
            line(
                call.out,
                &format!("{}{mark} [{}]: {}", e.name, e.kind, e.value.display()),
            );
        }
        if !info.left_out.is_empty() {
            line(
                call.out,
                &format!(
                    "left out (private; --include-private shows them): {}",
                    info.left_out.join(", ")
                ),
            );
        }
    }
    Ok(crate::OK)
}
