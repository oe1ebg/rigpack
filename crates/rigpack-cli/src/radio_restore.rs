//! The `restore` subcommand (SPEC R13, R10, G3; schema 0.3.17, capability P31): the image write, the wait for the
//! radio's restart and the live sets, as one run of the driver. A dry run by default; a live restore needs `--live`,
//! and on a serial radio an explicit `--port` (a packet radio needs none). Every rule (the backup file's state marker, the declared order, the three steps, the gate
//! of each session) is the driver's; this module parses, refuses what is missing before anything is opened and
//! prints the result.

use rigpack_io::report::{event_lines_with, restore_error_json_with, restore_json_with};
use rigpack_io::{DriverOptions, RestoreReport};
use serde_json::Value;

use crate::backup_dir;
use crate::radio::{openers, overwrite_ok, pick, Link, RadioEntry, RadioIo, Watch};
use crate::util::{line, read};
use crate::{Call, FAILED, OK, REFUSED};

const RESTORE_PHASES: &[&str] = &["backup", "write", "read-back"];

/// `restore`.
pub(crate) fn restore(call: &mut Call, io: &mut RadioIo, name: &str, radios: &[RadioEntry]) -> u8 {
    match restore_run(call, io, name, radios) {
        Ok(code) | Err(code) => code,
    }
}

/// The items of the repeatable `--set KEY=VALUE`: the value is JSON when it parses as such, else the text itself.
pub(crate) fn parse_items(sets: &[String]) -> Result<Vec<(String, Value)>, String> {
    sets.iter()
        .map(|s| {
            let (k, v) = s
                .split_once('=')
                .filter(|(k, _)| !k.is_empty())
                .ok_or_else(|| format!("--set {s:?}: expected KEY=VALUE"))?;
            let value = serde_json::from_str(v).unwrap_or_else(|_| Value::String(v.to_string()));
            Ok((k.to_string(), value))
        })
        .collect()
}

fn restore_run(
    call: &mut Call,
    io: &mut RadioIo,
    name: &str,
    radios: &[RadioEntry],
) -> Result<u8, u8> {
    let v = call.values;
    let file = v.one("file").unwrap_or_default();
    let bytes = read(call, file).ok_or(FAILED)?;
    let items = parse_items(v.many("set")).map_err(|m| {
        line(call.err, &format!("refused: {m}"));
        REFUSED
    })?;
    let for_pick = radios
        .iter()
        .find_map(|r| r.backup_image(&bytes))
        .unwrap_or_else(|| bytes.clone());
    let entry = pick(call, radios, v.one("radio"), Some(&for_pick))?;
    // the operator values of this run (P52): only the explicit option, checked before anything is opened
    let operator_values = crate::radio_write::operator_values(call, v.many("operator-value"))?;
    let (live, dir) = (v.flag("live"), v.one("backup-dir"));
    if dir.is_some() && !live {
        line(
            call.err,
            "refused: --backup-dir only applies to a live restore; add --live",
        );
        return Err(REFUSED);
    }
    // a restore never picks a port: a serial radio needs it named; a packet radio (or a Bluetooth link, refused
    // below) has none to name
    let serial = matches!(entry.link(), Ok(Link::Stream(..)));
    if live && serial && v.one("port").is_none() {
        line(call.err, "refused: a live restore needs an explicit --port");
        return Err(REFUSED);
    }
    // a file the driver refuses before any line opens must not create the backup folder
    let refused_by_driver = entry.backup_not_radio_read(&bytes);
    let folder = if live && !refused_by_driver {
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
    let sources = if live {
        let host = v.one("host-name").map(|s| s.as_bytes().to_vec());
        let adapter = match v.one("adapter-address").map(parse_hex).transpose() {
            Ok(a) => a,
            Err(m) => {
                line(call.err, &format!("refused: {m}"));
                return Err(REFUSED);
            }
        };
        (io.sources)(host, adapter)
    } else {
        rigpack_io::sources::fixed()
    };
    let size = entry
        .image_identity(&for_pick)
        .map_or(for_pick.len(), |i| i.size);
    let watch = Watch::new(
        io,
        v.one("capture"),
        v.flag("progress").then_some((RESTORE_PHASES, size)),
    )
    .wire_log(call, v.one("wire-log"))?;
    let mut opened = openers(call, io, entry, v.one("port"), &watch, !live)?;
    let options = DriverOptions {
        live,
        backup_dir: folder.as_ref().ok().cloned(),
        allow_unverified: v.flag("allow-unverified"),
        operator_values,
        sources: Some(sources),
        ..DriverOptions::default()
    };
    let mut events = Vec::new();
    let result = opened.restore(
        entry,
        options,
        bytes,
        items,
        &mut *io.clock,
        io.interrupt
            .as_mut()
            .map(|b| &mut **b as &mut dyn rigpack_io::Interrupt),
        &mut events,
    );
    let saved = watch.finish(call.err);
    let report = match result {
        Ok(r) => r,
        Err(e) => {
            if call.json {
                line(
                    call.out,
                    &restore_error_json_with(&e, &events, &entry.event_defs()).to_string(),
                );
            } else {
                match e.step {
                    Some(step) => line(call.err, &format!("step {}: {e}", step.name())),
                    None => line(call.err, &e.to_string()),
                }
                for l in event_lines_with(&events, &entry.event_defs()) {
                    line(call.err, &l);
                }
            }
            return Ok(crate::radio::exit_of(&e.error));
        }
    };
    if call.json {
        line(
            call.out,
            &restore_json_with(&report, &events, &entry.event_defs()).to_string(),
        );
    } else {
        print_report(call, &report);
        for l in event_lines_with(&events, &entry.event_defs()) {
            line(call.out, &l);
        }
    }
    Ok(if saved { OK } else { FAILED })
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

fn print_report(call: &mut Call, report: &RestoreReport) {
    match report {
        RestoreReport::DryRun(p) => {
            line(
                call.out,
                &format!(
                    "dry run: model {}, image of {} bytes; nothing was opened or sent",
                    p.write.identity.model, p.write.image_size
                ),
            );
            line(call.out, "  step 1 write:");
            for s in &p.write.sessions {
                line(
                    call.out,
                    &format!(
                        "    {}: {} path, {} blocks read, {} blocks written",
                        s.name, s.path, s.read_blocks, s.write_blocks
                    ),
                );
            }
            crate::radio_write::print_operator_plan(call, &p.write.operator_values);
            line(
                call.out,
                &format!(
                    "  step 2 restart: probe every {} ms, for at most {} ms",
                    p.poll_ms, p.limit_ms
                ),
            );
            let items: Vec<String> = p
                .live_set
                .pairs
                .iter()
                .map(|(k, _)| {
                    if p.temporary.contains(k) {
                        format!("{k} (temporary)")
                    } else {
                        k.clone()
                    }
                })
                .collect();
            line(
                call.out,
                &format!("  step 3 live-set: {}", items.join(", ")),
            );
            let mut missing: Vec<&str> = p.write.missing.clone();
            for m in &p.live_set.missing {
                if !missing.contains(m) {
                    missing.push(m);
                }
            }
            line(
                call.out,
                &format!("  a live restore also needs: {}", missing.join(", ")),
            );
        }
        RestoreReport::Done(d) => {
            // the per-item part is empty for a model without live-set options: count the values read before the set
            let set = match d.live_set.detail.items.len() {
                0 => {
                    let old = &restore_json_with(report, &[], &[])["steps"][2]["result"]["old"];
                    old.as_array()
                        .map(Vec::len)
                        .or_else(|| old.as_object().map(serde_json::Map::len))
                        .unwrap_or_default()
                }
                n => n,
            };
            line(
                call.out,
                &format!(
                    "restored: write done, restart after {} probes ({} ms), {set} items set",
                    d.restart.probes, d.restart.waited_ms
                ),
            );
            match &d.write {
                rigpack_io::Report::Written(w) => {
                    crate::radio_write::print_preserve(call, &w.preserve);
                    crate::radio_write::print_operator_used(call, &w.operator_values);
                }
                rigpack_io::Report::Unchanged(u) => {
                    crate::radio_write::print_preserve(call, &u.preserve)
                }
                rigpack_io::Report::DryRun(_) => {}
            }
            for (k, s) in &d.live_set.detail.items {
                line(call.out, &format!("  {k}: {}", s.name()));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::parse_items;
    use serde_json::json;

    fn sets(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn a_value_is_json_when_it_parses_and_text_otherwise() {
        let items = parse_items(&sets(&[
            "squelch=4",
            "backlight=high",
            "flag=true",
            "t=\"x y\"",
        ]))
        .unwrap();
        assert_eq!(
            items,
            vec![
                ("squelch".to_owned(), json!(4)),
                ("backlight".to_owned(), json!("high")),
                ("flag".to_owned(), json!(true)),
                ("t".to_owned(), json!("x y")),
            ]
        );
        assert!(parse_items(&[]).unwrap().is_empty());
    }

    #[test]
    fn an_item_without_a_key_or_an_equals_sign_is_refused() {
        for bad in ["squelch", "=4", ""] {
            let e = parse_items(&sets(&[bad])).unwrap_err();
            assert!(e.contains("KEY=VALUE"), "{e}");
        }
    }

    #[test]
    fn a_value_may_hold_an_equals_sign() {
        let items = parse_items(&sets(&["k=a=b"])).unwrap();
        assert_eq!(items, vec![("k".to_owned(), json!("a=b"))]);
    }
}
