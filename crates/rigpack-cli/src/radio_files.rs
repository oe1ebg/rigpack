//! The `files` subcommand (schema 0.3.22, P42): the read-only file session of one radio, on the read path.
//!
//! * `files list` prints the files of the radio: index, name and size.
//! * `files export --entry N --out-dir DIR` stores file N of the list in the existing folder DIR under its name. A
//!   different existing file of that name is never overwritten; an identical one is reported as already present.
//! * `files delete` and `files write` are refused with `file-change-refused` (exit 4) before any port is opened: the
//!   session is read-only.
//!
//! The port rule is the one of `read-record` ([`resolve_port`]): without `--port` the one programming port of the radio's
//! own pack is used, with none or several the run is refused. Nothing is saved except the exported file.

use std::path::PathBuf;

use rigpack_io::report::{file_export_json, files_json};
use rigpack_io::{refuse_file_change, FileRequest, FileResult};

use crate::radio::{driver_failed, openers, pick, resolve_port, RadioIo, Watch};
use crate::util::line;
use crate::{Call, RadioEntry, NOT_IMPLEMENTED};

type Result<T> = std::result::Result<T, u8>;

fn usage(call: &mut Call, message: &str) -> u8 {
    line(call.err, message);
    NOT_IMPLEMENTED
}

/// The request of the action, or the exit code of a refusal or a usage error. Nothing is opened before it is known.
fn request_of(call: &mut Call) -> Result<FileRequest> {
    let action = call.values.one("action").unwrap_or_default().to_string();
    let request = match action.as_str() {
        "list" => FileRequest::List,
        "export" => {
            let entry = call.values.one("entry").map(str::to_string);
            let Some(index) = entry.as_deref().and_then(|t| t.parse::<usize>().ok()) else {
                return Err(usage(
                    call,
                    "files export needs --entry N (a whole number from 0)",
                ));
            };
            let Some(dir) = call.values.one("out-dir").map(PathBuf::from) else {
                return Err(usage(call, "files export needs --out-dir DIR"));
            };
            FileRequest::Export {
                index,
                out_dir: dir,
            }
        }
        "delete" => FileRequest::Delete,
        "write" => FileRequest::Write,
        other => {
            return Err(usage(
                call,
                &format!(
                "files: unknown action {other:?}; use list or export (the session is read-only)"
            ),
            ))
        }
    };
    match refuse_file_change(&request) {
        Ok(()) => Ok(request),
        Err(e) => Err(driver_failed(call, &e)),
    }
}

/// `files`.
pub(crate) fn files(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> u8 {
    match files_run(call, io, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn files_run(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> Result<u8> {
    let request = request_of(call)?;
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
    let port = resolve_port(call, io, entry, NOT_IMPLEMENTED)?;
    let watch = Watch::new(io, None, None);
    let mut opened = openers(call, io, entry, port.as_deref(), &watch, false)?;
    let result = opened.files(entry, &expected, &request, &mut *io.clock);
    watch.finish(call.err);
    match result {
        Err(e) => Ok(driver_failed(call, &e)),
        Ok(FileResult::List(list)) => {
            if call.json {
                line(call.out, &files_json(&list).to_string());
            } else {
                line(
                    call.out,
                    &format!(
                        "files of model {}: {}",
                        list.identity.model,
                        list.entries.len()
                    ),
                );
                for e in &list.entries {
                    line(call.out, &format!("{}\t{}\t{}", e.index, e.name, e.size));
                }
            }
            Ok(crate::OK)
        }
        Ok(FileResult::Export(x)) => {
            if call.json {
                line(call.out, &file_export_json(&x).to_string());
            } else {
                let state = if x.already_present {
                    "already present"
                } else {
                    "stored"
                };
                line(
                    call.out,
                    &format!(
                        "file {} {} of model {}: {} bytes {state} in {}; sha256 {}",
                        x.index,
                        x.name,
                        x.identity.model,
                        x.size,
                        x.path.display(),
                        x.sha256
                    ),
                );
            }
            Ok(crate::OK)
        }
    }
}
