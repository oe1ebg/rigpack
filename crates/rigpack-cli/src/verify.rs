//! The check-before-write rule of `import` and `convert` (the binding API's `build` rule): the built bytes are
//! checked first, and nothing is written when the check finds an error, unless `--force` is given.

use rigpack_codec::notes;
use rigpack_codec::Note;

use crate::util::{failed, line, write};
use crate::{Call, FAILED, OK};

/// Check `bytes`, write them to `out_path` and report. `result` is the `--json` value of the command.
pub(crate) fn finish(
    call: &mut Call,
    bytes: &[u8],
    note_list: &[Note],
    out_path: &str,
    force: bool,
    result: serde_json::Value,
) -> u8 {
    for n in notes::summary(note_list) {
        line(call.err, &format!("note: {n}"));
    }
    match call.kit.check(bytes) {
        Ok(report) => {
            if report.errors() > 0 {
                for f in &report.findings {
                    line(
                        call.err,
                        &format!("{:?} {}: {}", f.severity, f.code, f.message),
                    );
                }
                if !force {
                    line(
                        call.err,
                        &format!("the built file has errors; nothing was written (use --force): {out_path}"),
                    );
                    return FAILED;
                }
            }
        }
        Err(e) => {
            if !force {
                return failed(
                    call,
                    "the built file does not check; nothing was written",
                    &e,
                );
            }
            line(call.err, &format!("the built file does not check: {e}"));
        }
    }
    if !write(call, out_path, bytes) {
        return FAILED;
    }
    if call.json {
        line(call.out, &result.to_string());
    } else {
        line(call.out, &format!("{out_path}: {} bytes", bytes.len()));
    }
    OK
}
