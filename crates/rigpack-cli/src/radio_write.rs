//! The `write` subcommand (SPEC R13, R10, G3): a dry run by default; a live write needs `--live`.
//! Its backup goes into `--backup-dir` or, without one, the product's default backup folder (ADR 0022).
//! Every rule of the write (the backup, the identity checks, the image policy, the gate, the read-back) is the
//! driver's; this module only parses, refuses what is missing before anything is opened, and prints the report.

use rigpack_io::report::{event_lines_with, report_json_with};
use rigpack_io::{DriverError, DriverOptions, Report};

use crate::backup_dir;
use crate::radio::{
    driver_failed, openers, overwrite_ok, pick, run_failed, RadioEntry, RadioIo, Watch,
};
use crate::util::{line, read};
use crate::{Call, FAILED, NOT_IMPLEMENTED, OK, REFUSED};

const WRITE_PHASES: &[&str] = &["backup", "write", "read-back"];

/// `write`.
pub(crate) fn write(call: &mut Call, io: &mut RadioIo, name: &str, radios: &[RadioEntry]) -> u8 {
    match write_run(call, io, name, radios) {
        Ok(code) | Err(code) => code,
    }
}

fn write_run(
    call: &mut Call,
    io: &mut RadioIo,
    name: &str,
    radios: &[RadioEntry],
) -> Result<u8, u8> {
    let v = call.values;
    // the confirmed plan (ADR 0044 S2): its form is checked before anything is read or opened
    let expected_plan = v.one("expected-plan");
    if expected_plan.is_some_and(|d| !is_plan_digest(d)) {
        line(
            call.err,
            "usage: --expected-plan needs the plan_digest of a dry run: 64 lower-case hex characters",
        );
        return Err(NOT_IMPLEMENTED);
    }
    let file = v.one("file").unwrap_or_default();
    let image = read(call, file).ok_or(FAILED)?;
    let entry = pick(call, radios, v.one("radio"), Some(&image))?;
    // the run's secret from the one source the caller named, before anything is opened or written
    let hint = entry
        .image_identity(&image)
        .and_then(|i| entry.unlock_slot(&i, true))
        .map(|(k, _)| k);
    let secret = crate::secret::take(call, io, hint.as_deref())?;
    // the operator values of this run (schema 0.3.27, P52): only the explicit option, checked before anything is opened
    let operator_values = operator_values(call, v.many("operator-value"))?;
    let (live, dir) = (v.flag("live"), v.one("backup-dir"));
    if dir.is_some() && !live {
        line(
            call.err,
            "refused: --backup-dir only applies to a live write; add --live",
        );
        return Err(REFUSED);
    }
    // a live write needs a folder that accepts files, before anything is opened; a dry run only names it
    let folder = if live {
        let d = backup_dir::prepare(io, name, dir).map_err(|m| {
            line(call.err, &format!("refused: {m}"));
            REFUSED
        })?;
        Ok(d)
    } else {
        backup_dir::resolve(io, name, dir)
    };
    if let Some(c) = v.one("capture") {
        overwrite_ok(call, c, v.flag("force-capture"), "--force-capture")?;
    }
    if let Some(c) = v.one("wire-log") {
        overwrite_ok(call, c, v.flag("force-capture"), "--force-capture")?;
    }
    // the sources of this run (schema 0.3.14, P33): a dry run uses the fixed ones and needs no host value; a live write
    // takes the real ones with the caller's host name and adapter address as values only
    let sources = if live {
        let host = v.one("host-name").map(|s| s.as_bytes().to_vec());
        let adapter = match v.one("adapter-address").map(parse_hex).transpose() {
            Ok(a) => a,
            Err(message) => {
                let e = DriverError::GeneratedSourceMissing(rigpack_proto::SourceError {
                    key: "adapter-address".to_string(),
                    message,
                });
                return Ok(driver_failed(call, &e));
            }
        };
        (io.sources)(host, adapter)
    } else {
        rigpack_io::sources::fixed()
    };
    let size = entry.image_identity(&image).map_or(image.len(), |i| i.size);
    let hosts = entry
        .image_identity(&image)
        .map(|i| entry.hosts(&i, &sources))
        .unwrap_or_default();
    let watch = Watch::new(
        io,
        v.one("capture"),
        v.flag("progress").then_some((WRITE_PHASES, size)),
    )
    .redacting(hosts)
    .wire_log(call, v.one("wire-log"))?;
    let mut opened = openers(call, io, entry, v.one("port"), &watch, !live)?;
    let options = DriverOptions {
        live,
        backup_dir: folder.as_ref().ok().cloned(),
        all_blocks: v.flag("all-blocks"),
        allow_unverified: v.flag("allow-unverified"),
        clone: v.flag("clone"),
        allow_secret_change: v.flag("allow-secret-change"),
        operator_values,
        expected_plan: expected_plan.map(str::to_owned),
        sources: Some(sources),
        ..DriverOptions::default()
    };
    let mut events = Vec::new();
    let result = opened.write(
        entry,
        options,
        secret,
        v.flag("confirm-variant"),
        image,
        &mut *io.clock,
        io.interrupt
            .as_mut()
            .map(|b| &mut **b as &mut dyn rigpack_io::Interrupt),
        &mut events,
    );
    let saved = watch.finish(call.err);
    let report = match result {
        Ok(r) => r,
        Err(e) => return Ok(run_failed(call, &e, &events, &entry.event_defs())),
    };
    if call.json {
        line(
            call.out,
            &report_json_with(&report, &events, &entry.event_defs()).to_string(),
        );
    } else {
        print_report(call, &report, &folder);
        for l in event_lines_with(&events, &entry.event_defs()) {
            line(call.out, &l);
        }
    }
    Ok(if saved { OK } else { FAILED })
}

/// Whether `text` has the form of a plan digest: 64 lower-case hex characters.
fn is_plan_digest(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The operator values of the `--operator-value KEY=VALUE` options: an entry without `=` or with an empty key, and a key
/// given twice, are refused before anything is opened. The value is checked by the driver against the slots.
pub(crate) fn operator_values(
    call: &mut Call,
    entries: &[String],
) -> Result<std::collections::BTreeMap<String, String>, u8> {
    let mut out = std::collections::BTreeMap::new();
    for e in entries {
        let Some((key, value)) = e.split_once('=').filter(|(k, _)| !k.is_empty()) else {
            line(
                call.err,
                &format!("refused: --operator-value {e:?} is not KEY=VALUE"),
            );
            return Err(REFUSED);
        };
        if out.insert(key.to_string(), value.to_string()).is_some() {
            line(
                call.err,
                &format!("refused: --operator-value {key:?} is given twice"),
            );
            return Err(REFUSED);
        }
    }
    Ok(out)
}

/// The operator value slots of a dry-run plan, one line each (P52).
pub(crate) fn print_operator_plan(
    call: &mut Call,
    list: &[rigpack_io::operator::PlannedOperatorValue],
) {
    for s in list {
        line(
            call.out,
            &format!(
                "  operator value {}: {} {}..={}, {}, field {} of the step {} (rule {}); supplied: {}",
                s.key,
                s.kind,
                s.min,
                s.max,
                if s.required { "required" } else { "optional" },
                s.field,
                s.step,
                s.rule,
                s.supplied.map_or("none".to_string(), |v| v.to_string())
            ),
        );
    }
}

/// The operator values a run used, one line each (P52).
pub(crate) fn print_operator_used(
    call: &mut Call,
    list: &[rigpack_io::operator::UsedOperatorValue],
) {
    for u in list {
        line(
            call.out,
            &format!("  operator value {}: {}", u.key, u.value),
        );
    }
}

/// The bytes of hex digits (an optional `:` or `-` between bytes is ignored), or why the text is not hex.
fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<char> = text.chars().filter(|c| !matches!(c, ':' | '-')).collect();
    if !digits.len().is_multiple_of(2) || !digits.iter().all(char::is_ascii_hexdigit) {
        return Err("the adapter address is not hex digits".to_string());
    }
    Ok(digits
        .chunks(2)
        .map(|p| u8::from_str_radix(&p.iter().collect::<String>(), 16).unwrap_or_default())
        .collect())
}

fn print_report(call: &mut Call, report: &Report, folder: &Result<std::path::PathBuf, String>) {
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
            match folder {
                Ok(d) => line(
                    call.out,
                    &format!("  a live write would store the backup in {}", d.display()),
                ),
                Err(m) => line(call.out, &format!("  no backup folder: {m}")),
            }
            line(
                call.out,
                &format!(
                    "  model {} status: {}; --allow-unverified: {}",
                    p.identity.model,
                    serde_json::to_value(p.model_status)
                        .ok()
                        .and_then(|s| s.as_str().map(str::to_string))
                        .unwrap_or_default(),
                    p.allow_unverified
                ),
            );
            line(
                call.out,
                &format!(
                    "  plan digest (--expected-plan): {}",
                    rigpack_io::plan_digest(p)
                ),
            );
            print_preserve_plan(call, &p.preserve);
            print_operator_plan(call, &p.operator_values);
            for v in &p.secret_views {
                let ranges: Vec<String> = v
                    .ranges
                    .iter()
                    .map(|r| format!("{} bytes at {}", r.size, r.offset))
                    .collect();
                line(
                    call.out,
                    &format!(
                        "  secret view {}: {}; --allow-secret-change: {}",
                        v.key,
                        ranges.join(", "),
                        p.allow_secret_change
                    ),
                );
            }
            // the default folder is created by a live write, so it is not a missing precondition
            if !p.variants.is_empty() {
                let list: Vec<String> = p
                    .variants
                    .iter()
                    .map(|v| format!("{} ({})", v.model, v.fields.join(", ")))
                    .collect();
                line(
                    call.out,
                    &format!(
                        "  variants of model {}: {}; variant confirmed: {}",
                        p.identity.model,
                        list.join("; "),
                        p.variant_confirmed
                    ),
                );
            }
            if !p.compatibility.is_empty() {
                let list: Vec<String> = p
                    .compatibility
                    .iter()
                    .map(|c| match &c.conversion {
                        Some(k) => format!("{} ({}, {})", c.radio, c.kind.name(), k),
                        None => format!("{} ({})", c.radio, c.kind.name()),
                    })
                    .collect();
                line(
                    call.out,
                    &format!(
                        "  model {} is compatible with radio models: {}",
                        p.identity.model,
                        list.join("; ")
                    ),
                );
            }
            let missing: Vec<&str> = p
                .missing
                .iter()
                .copied()
                .filter(|m| folder.is_err() || *m != "backup directory")
                .collect();
            line(
                call.out,
                &format!("  a live write also needs: {}", missing.join(", ")),
            );
        }
        Report::Written(w) => {
            line(
                call.out,
                &format!(
                    "written and read back equal: model {}, {} blocks; backup {}",
                    w.identity.model,
                    w.blocks_written,
                    w.backup.display()
                ),
            );
            // P45: how the model difference was settled
            line(
                call.out,
                &format!(
                    "  model compatibility: {} (image {}, radio {})",
                    w.compatibility.kind.name(),
                    w.compatibility.image_model,
                    w.compatibility.radio_model
                ),
            );
            print_preserve(call, &w.preserve);
            print_stored(call, &w.stored_payload);
            print_operator_used(call, &w.operator_values);
            // P48: the views whose secret bytes differed (never a byte value)
            for d in &w.secret_guard.differing {
                line(
                    call.out,
                    &format!(
                        "  secret view {} differed (offset {}, {} bytes, region {}); --allow-secret-change was set",
                        d.key, d.offset, d.size, d.region
                    ),
                );
            }
            // P32: every declared mask and commit-rewritten range of the pack, with its count (0 included)
            for t in &w.readback_tolerance {
                line(
                    call.out,
                    &format!(
                        "  read-back {} {} (offset {}, {} bytes): {} tolerated",
                        t.kind.name(),
                        t.key,
                        t.offset,
                        t.size,
                        t.count
                    ),
                );
            }
            // P33: every generated value of the pack: key, kind, position and count, never the value
            for g in &w.generated {
                line(
                    call.out,
                    &format!(
                        "  generated {} {} (offset {}, {} bytes): {} changed",
                        g.kind.name(),
                        g.key,
                        g.offset,
                        g.size,
                        g.count
                    ),
                );
            }
        }
        Report::Unchanged(u) => {
            line(
                call.out,
                &format!(
                    "unchanged: the radio holds this image already; backup {}",
                    u.backup.display()
                ),
            );
            print_preserve(call, &u.preserve);
            print_stored(call, &u.stored_payload);
        }
    }
}

/// P49: the stored payload and plan files of a written or unchanged result.
fn print_stored(call: &mut Call, s: &rigpack_io::driver::StoredPayload) {
    line(
        call.out,
        &format!(
            "  stored payload {} ({} bytes, SHA-256 {}); plan {} (SHA-256 {})",
            s.payload.display(),
            s.size,
            s.sha256,
            s.plan.display(),
            s.plan_sha256
        ),
    );
}

/// P44: the radio-owned parts a dry run lists: the write kind, the declared sets with their markers and the parts of
/// the kind.
fn print_preserve_plan(call: &mut Call, p: &rigpack_proto::PlannedPreserve) {
    if p.sets.is_empty() && p.kind_parts.is_none() {
        return;
    }
    line(
        call.out,
        &format!(
            "  radio-owned parts: write kind {}",
            p.kind.map_or("none", rigpack_proto::WriteKind::name)
        ),
    );
    for s in &p.sets {
        let markers: Vec<String> = s
            .markers
            .iter()
            .map(|m| {
                let hex: String = m.value().iter().map(|b| format!("{b:02x}")).collect();
                format!("{} {} = {hex}", m.source().name(), m.field())
            })
            .collect();
        let markers = if markers.is_empty() {
            "default set".to_string()
        } else {
            markers.join(", ")
        };
        line(
            call.out,
            &format!(
                "    set {}: {markers}; {} ranges, {} merges",
                s.id,
                s.ranges.len(),
                s.merges.len()
            ),
        );
    }
    if let Some(k) = &p.kind_parts {
        for r in &k.ranges {
            line(
                call.out,
                &format!(
                    "    {} range {} (start {}, length {})",
                    p.kind.map_or("kind", rigpack_proto::WriteKind::name),
                    r.id,
                    r.start,
                    r.length
                ),
            );
        }
        for m in &k.merges {
            line(
                call.out,
                &format!(
                    "    {} merge {} (start {}, length {})",
                    p.kind.map_or("kind", rigpack_proto::WriteKind::name),
                    m.id,
                    m.start,
                    m.length
                ),
            );
        }
    }
}

/// P44: the chosen set and each applied part of a written or unchanged result.
pub(crate) fn print_preserve(call: &mut Call, p: &rigpack_proto::PreserveRecord) {
    if p.set.is_none() && p.kind.is_none() && p.parts.is_empty() {
        return;
    }
    line(
        call.out,
        &format!(
            "  radio-owned parts: set {}, write kind {}",
            p.set.as_deref().unwrap_or("none"),
            p.kind.map_or("none", rigpack_proto::WriteKind::name)
        ),
    );
    for a in &p.parts {
        line(
            call.out,
            &format!(
                "    {} {} (start {}, length {}): {} bytes changed",
                a.kind.name(),
                a.id,
                a.start,
                a.length,
                a.changed
            ),
        );
    }
}
