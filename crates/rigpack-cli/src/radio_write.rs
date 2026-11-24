//! The `write` subcommand (SPEC R13, R10, G3): a dry run by default; a live write needs `--live` and `--backup-dir`.
//! Every rule of the write (the backup, the identity checks, the image policy, the gate, the read-back) is the
//! driver's; this module only parses, refuses what is missing before anything is opened, and prints the report.

use std::path::PathBuf;

use rigpack_io::report::report_json;
use rigpack_io::{DriverOptions, Report};

use crate::radio::{driver_failed, openers, overwrite_ok, pick, RadioEntry, RadioIo, Watch};
use crate::util::{line, read};
use crate::{Call, FAILED, OK, REFUSED};

const WRITE_PHASES: &[&str] = &["backup", "write", "read-back"];

/// `write`.
pub(crate) fn write(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> u8 {
    match write_run(call, io, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn write_run(call: &mut Call, io: &mut RadioIo, radios: &[RadioEntry]) -> Result<u8, u8> {
    let v = call.values;
    let file = v.one("file").unwrap_or_default();
    let image = read(call, file).ok_or(FAILED)?;
    let entry = pick(call, radios, v.one("radio"), Some(&image))?;
    let (live, dir) = (v.flag("live"), v.one("backup-dir"));
    if live != dir.is_some() {
        line(
            call.err,
            "refused: a live write needs both --live and --backup-dir, and neither alone is accepted",
        );
        return Err(REFUSED);
    }
    if let Some(c) = v.one("capture") {
        overwrite_ok(call, c, v.flag("force-capture"), "--force-capture")?;
    }
    let size = entry.image_identity(&image).map_or(image.len(), |i| i.size);
    let watch = Watch::new(
        io,
        v.one("capture"),
        v.flag("progress").then_some((WRITE_PHASES, size)),
    );
    let mut opened = openers(call, io, entry, v.one("port"), &watch, !live)?;
    let options = DriverOptions {
        live,
        backup_dir: dir.map(PathBuf::from),
        all_blocks: v.flag("all-blocks"),
        ..DriverOptions::default()
    };
    let result = opened.write(entry, options, image, &mut *io.clock);
    let saved = watch.finish(call.err);
    let report = match result {
        Ok(r) => r,
        Err(e) => return Ok(driver_failed(call, &e)),
    };
    if call.json {
        line(call.out, &report_json(&report).to_string());
    } else {
        print_report(call, &report);
    }
    Ok(if saved { OK } else { FAILED })
}

fn print_report(call: &mut Call, report: &Report) {
    match report {
        Report::DryRun(p) => {
            line(
                call.out,
                &format!(
                    "dry run: model {} firmware {}, image of {} bytes; nothing was opened or sent",
                    p.identity.model, p.identity.firmware, p.image_size
                ),
            );
            for s in &p.sessions {
                line(
                    call.out,
                    &format!(
                        "  {}: {} path, {} blocks read, {} blocks written",
                        s.name, s.path, s.read_blocks, s.write_blocks
                    ),
                );
            }
            line(
                call.out,
                &format!("  a live write also needs: {}", p.missing.join(", ")),
            );
        }
        Report::Written(w) => line(
            call.out,
            &format!(
                "written and read back equal: model {}, {} blocks; backup {}",
                w.identity.model,
                w.blocks_written,
                w.backup.display()
            ),
        ),
        Report::Unchanged(u) => line(
            call.out,
            &format!(
                "unchanged: the radio holds this image already; backup {}",
                u.backup.display()
            ),
        ),
    }
}
