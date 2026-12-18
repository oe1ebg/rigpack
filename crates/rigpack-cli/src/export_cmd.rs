//! `export FILE [-o OUT] [--format json|yaml] [--lossless] [--secrets SECRETS_OUT]
//! [--option NAME=VALUE]...`.

use serde_json::Value;

use rigpack_codec::yaml::document_to_yaml;
use rigpack_codec::{Error, ExportMode, ExportOptions};

use crate::util::{line, pack_options, read, write};
use crate::{Call, FAILED, NOT_IMPLEMENTED, OK};

fn render(doc: &Value, yaml: bool) -> String {
    if yaml {
        document_to_yaml(doc)
    } else {
        let mut s = serde_json::to_string_pretty(doc).unwrap_or_default();
        s.push('\n');
        s
    }
}

pub(crate) fn export(call: &mut Call) -> u8 {
    let file = call.values.one("file").unwrap_or_default().to_owned();
    let yaml = match call.values.one("format").unwrap_or("json") {
        "json" => false,
        "yaml" => true,
        other => {
            line(
                call.err,
                &format!("--format {other:?}: expected json or yaml"),
            );
            return NOT_IMPLEMENTED;
        }
    };
    let lossless = call.values.flag("lossless");
    let secrets_out = call.values.one("secrets").map(str::to_owned);
    if secrets_out.is_some() && !lossless {
        line(call.err, "--secrets needs --lossless");
        return NOT_IMPLEMENTED;
    }
    let options = match pack_options(call) {
        Ok(o) => o,
        Err(c) => return c,
    };
    let Some(bytes) = read(call, &file) else {
        return FAILED;
    };
    let parsed = match call.kit.parse(&bytes) {
        Ok(p) => p,
        Err(e) => {
            line(call.err, &format!("{file}: {e}"));
            return FAILED;
        }
    };
    let mode = if lossless {
        ExportMode::Lossless
    } else {
        ExportMode::Plain
    };
    let doc = match call.kit.export(&parsed, ExportOptions { mode }, &options) {
        Ok(d) => d,
        Err(e) => {
            line(call.err, &format!("{file}: {e}"));
            return if matches!(e, Error::Unsupported(_)) {
                NOT_IMPLEMENTED
            } else {
                FAILED
            };
        }
    };
    if lossless {
        if let Some(secrets) = parsed.secrets_document() {
            match &secrets_out {
                Some(path) => {
                    if !write(call, path, render(&secrets, yaml).as_bytes()) {
                        return FAILED;
                    }
                }
                None => line(
                    call.err,
                    "the file has secret values: they were not written (name a file with --secrets)",
                ),
            }
        }
    }
    let text = render(&doc, yaml);
    match call.values.one("out").map(str::to_owned) {
        Some(path) => {
            if !write(call, &path, text.as_bytes()) {
                return FAILED;
            }
        }
        None => {
            let _ = call.out.write_all(text.as_bytes());
        }
    }
    OK
}
