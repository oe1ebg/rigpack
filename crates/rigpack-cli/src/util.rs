//! Small helpers of the subcommands: output, files, parameters, pack ids.

use rigpack_codec::PackOptions;
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::defaults::Params;
use rigpack_codec::{Error, Kit};

use crate::{Call, FAILED, NOT_IMPLEMENTED};

/// A line on `w`. A failed write (a closed pipe) is not an error of the command.
pub(crate) fn line(w: &mut dyn Write, text: &str) {
    let _ = writeln!(w, "{text}");
}

/// The bytes of a file, or a message on stderr.
pub(crate) fn read(call: &mut Call, path: &str) -> Option<Vec<u8>> {
    match std::fs::read(path) {
        Ok(b) => Some(b),
        Err(e) => {
            line(call.err, &format!("{path}: {e}"));
            None
        }
    }
}

/// Write a file. A failure is a message on stderr and `false`.
pub(crate) fn write(call: &mut Call, path: &str, bytes: &[u8]) -> bool {
    match std::fs::write(Path::new(path), bytes) {
        Ok(()) => true,
        Err(e) => {
            line(call.err, &format!("{path}: {e}"));
            false
        }
    }
}

/// The ids of the packs of the kit, comma separated.
pub(crate) fn pack_ids(kit: &Kit) -> String {
    let ids: Vec<&str> = kit.packs().iter().map(|p| p.id()).collect();
    ids.join(", ")
}

/// True when `id` is the id of a compiled pack. Otherwise a usage error that lists the compiled ids is printed.
pub(crate) fn known_pack(call: &mut Call, id: &str) -> bool {
    if call.kit.pack(id).is_some() {
        return true;
    }
    let msg = format!(
        "unknown pack {id:?}; the compiled packs are: {}",
        pack_ids(call.kit)
    );
    line(call.err, &msg);
    false
}

/// The pack options of the call, each `--option NAME=VALUE` (ADR 0047). The kit checks names and values.
pub(crate) fn pack_options(call: &mut Call) -> Result<PackOptions, u8> {
    let mut out = PackOptions::new();
    for kv in call.values.many("option") {
        let Some((name, value)) = kv.split_once('=') else {
            line(call.err, &format!("--option {kv}: expected NAME=VALUE"));
            return Err(NOT_IMPLEMENTED);
        };
        if out.insert(name.to_owned(), value.to_owned()).is_some() {
            line(call.err, &format!("--option {name}: given twice"));
            return Err(NOT_IMPLEMENTED);
        }
    }
    Ok(out)
}

/// The `--param KEY=VALUE` values: a value that is valid JSON is that value, anything else is a string.
pub(crate) fn params(call: &mut Call) -> Result<Params, u8> {
    let mut p = Params::new();
    for kv in call.values.many("param") {
        let Some((k, v)) = kv.split_once('=') else {
            line(call.err, &format!("--param {kv:?} is not KEY=VALUE"));
            return Err(NOT_IMPLEMENTED);
        };
        let value =
            serde_json::from_str::<Value>(v).unwrap_or_else(|_| Value::String(v.to_owned()));
        p.insert(k.to_owned(), value);
    }
    Ok(p)
}

/// A message for an error of the kit: the exit code is 1 and the text goes to stderr.
pub(crate) fn failed(call: &mut Call, what: &str, e: &dyn std::fmt::Display) -> u8 {
    line(call.err, &format!("{what}: {e}"));
    FAILED
}

/// The binding API's error kind of an error of the kit (`error_kinds` of `spec/dictionary/binding_api.json`).
pub(crate) fn kind_of(e: &Error) -> &'static str {
    match e {
        Error::Parse { .. } => "parse",
        Error::UnknownFormat(_) => "unknown_format",
        Error::Spec(_) => "spec",
        Error::Document(_) => "document",
        Error::FieldType(_) => "field_type",
        Error::Unsupported(_) => "unsupported",
        Error::Request(_) => "request",
        Error::Json(_) => "json",
    }
}

/// An error of a lookup or edit function: `kind: message` on stderr. A request or an unsupported function is a usage
/// error ([`NOT_IMPLEMENTED`]), the rest [`FAILED`].
pub(crate) fn error_exit(call: &mut Call, e: &Error) -> u8 {
    line(call.err, &format!("{}: {e}", kind_of(e)));
    match e {
        Error::Request(_) | Error::Unsupported(_) => NOT_IMPLEMENTED,
        _ => FAILED,
    }
}
