//! `detect`, `check`, `info`, `dump` and `diff`: the read-only views of files.

use serde_json::Value;

use rigpack_codec::diff::{show, DiffOptions};
use rigpack_codec::dump::{self, dump_header, dump_json, find_region, hex_dump};
use rigpack_codec::Parsed;

use crate::util::{failed, line, read};
use crate::{Call, FAILED, OK};

/// `detect FILE...`: one line per file, in argument order. With `--json` a file that fails gives `null`.
pub(crate) fn detect(call: &mut Call) -> u8 {
    let mut code = OK;
    for file in call.values.many("file") {
        let result = read(call, file).and_then(|bytes| match call.kit.detect(&bytes) {
            Ok((_, _, d)) => Some(d),
            Err(e) => {
                line(call.err, &format!("{file}: {e}"));
                None
            }
        });
        match result {
            Some(d) if call.json => line(call.out, &serde_json::to_string(&d).unwrap_or_default()),
            Some(d) => {
                let model = d.model.map(|m| format!(", model {m}")).unwrap_or_default();
                line(
                    call.out,
                    &format!(
                        "{file}: {} {} ({}), layout {}, {} bytes{model}",
                        d.radio, d.format, d.pack, d.layout, d.size
                    ),
                );
            }
            None => {
                code = FAILED;
                if call.json {
                    line(call.out, "null");
                }
            }
        }
    }
    code
}

/// `check FILE... [--strict]`: one line per file. Fails on an error finding, with `--strict` on any finding.
pub(crate) fn check(call: &mut Call) -> u8 {
    let strict = call.values.flag("strict");
    let mut code = OK;
    for file in call.values.many("file") {
        let report = read(call, file).and_then(|bytes| match call.kit.check(&bytes) {
            Ok(r) => Some(r),
            Err(e) => {
                line(call.err, &format!("{file}: {e}"));
                None
            }
        });
        let Some(report) = report else {
            code = FAILED;
            if call.json {
                line(call.out, "null");
            }
            continue;
        };
        if report.errors() > 0 || (strict && !report.findings.is_empty()) {
            code = FAILED;
        }
        if call.json {
            line(
                call.out,
                &serde_json::to_string(&report).unwrap_or_default(),
            );
            continue;
        }
        let verdict = if report.ok() { "ok" } else { "errors" };
        line(
            call.out,
            &format!(
                "{file}: {verdict}, {} error(s), {} warning(s)",
                report.errors(),
                report.warnings()
            ),
        );
        for f in &report.findings {
            let at = f.offset.map(|o| format!(" at {o}")).unwrap_or_default();
            line(
                call.out,
                &format!(
                    "  {:?} {} [{}]{at}: {}",
                    f.severity, f.code, f.region, f.message
                ),
            );
        }
        for n in &report.notes {
            line(call.out, &format!("  note: {n}"));
        }
    }
    code
}

fn parse(call: &mut Call, file: &str) -> Option<Parsed> {
    let bytes = read(call, file)?;
    match call.kit.parse(&bytes) {
        Ok(p) => Some(p),
        Err(e) => {
            line(call.err, &format!("{file}: {e}"));
            None
        }
    }
}

fn scalar(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// `info FILE`: the facts of the file, as key-value lines.
pub(crate) fn info(call: &mut Call) -> u8 {
    let file = call.values.one("file").unwrap_or_default().to_owned();
    let Some(parsed) = parse(call, &file) else {
        return FAILED;
    };
    let info = match parsed.info() {
        Ok(i) => i,
        Err(e) => return failed(call, &file, &e),
    };
    if call.json {
        line(call.out, &info.to_string());
        return OK;
    }
    match &info {
        Value::Object(m) => {
            for (k, v) in m {
                line(call.out, &format!("{k}: {}", scalar(v)));
            }
        }
        other => line(call.out, &scalar(other)),
    }
    OK
}

/// `dump FILE REGION [--decoded]`: the bytes of a region, or its decoded fields.
pub(crate) fn dump(call: &mut Call) -> u8 {
    let file = call.values.one("file").unwrap_or_default().to_owned();
    let region = call.values.one("region").unwrap_or_default().to_owned();
    let Some(parsed) = parse(call, &file) else {
        return FAILED;
    };
    let views = match call.kit.views(&parsed) {
        Ok(v) => v,
        Err(e) => return failed(call, &file, &e),
    };
    let Some(pack) = call.kit.pack(&parsed.detected().pack) else {
        line(
            call.err,
            &format!("{file}: the pack of the file is not in this kit"),
        );
        return FAILED;
    };
    if call.values.flag("decoded") {
        return match dump::decoded(&pack.codec(), &views, &region) {
            Ok(v) if call.json => {
                line(call.out, &v.to_string());
                OK
            }
            Ok(v) => {
                let text = serde_json::to_string_pretty(&v).unwrap_or_default();
                line(call.out, &text);
                OK
            }
            Err(e) => failed(call, &file, &e),
        };
    }
    match find_region(pack.spec(), &views, &region) {
        Ok(d) if call.json => {
            line(call.out, &dump_json(&d).to_string());
            OK
        }
        Ok(d) => {
            line(call.out, &dump_header(&d));
            let hex = hex_dump(&d.bytes, d.offset);
            let _ = write!(call.out, "{hex}");
            if !hex.is_empty() && !hex.ends_with('\n') {
                line(call.out, "");
            }
            OK
        }
        Err(e) => failed(call, &file, &e),
    }
}

/// `diff OLD NEW`: named differences, then byte ranges. Exit 0 when the files do not differ.
pub(crate) fn diff(call: &mut Call) -> u8 {
    let old_file = call.values.one("old").unwrap_or_default().to_owned();
    let new_file = call.values.one("new").unwrap_or_default().to_owned();
    let (Some(old), Some(new)) = (parse(call, &old_file), parse(call, &new_file)) else {
        return FAILED;
    };
    let report = match call.kit.diff(&old, &new, &DiffOptions::default()) {
        Ok(r) => r,
        Err(e) => return failed(call, "diff", &e),
    };
    if call.json {
        line(call.out, &report.to_json().to_string());
    } else if report.differs() {
        for d in &report.named {
            line(
                call.out,
                &format!("{}: {} -> {}", d.path, show(&d.old), show(&d.new)),
            );
        }
        for r in &report.ranges {
            line(
                call.out,
                &format!(
                    "bytes at {} (0x{:x}), length {}, region {}",
                    r.offset, r.offset, r.length, r.region
                ),
            );
        }
        if let Some(why) = &report.bytes_skipped {
            line(call.out, &format!("bytes not compared: {why}"));
        }
    } else {
        line(call.out, "no differences");
    }
    if report.differs() {
        FAILED
    } else {
        OK
    }
}
