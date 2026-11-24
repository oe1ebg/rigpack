//! Small helpers of the subcommands: output, files, parameters, pack ids.

use std::io::Write;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::defaults::Params;
use rigpack_codec::Kit;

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
