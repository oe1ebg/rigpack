//! `convert INPUT --to-pack PACK --to FORMAT -o OUT (--template FILE | --model MODEL [--param KEY=VALUE]...)
//! [--option NAME=VALUE]... [--rule KEY] [--force]`.

use rigpack_codec::notes::convert_json;
use rigpack_codec::yaml::sniff_document;
use rigpack_codec::{ConvertBase, ImportOptions, PackOptions, Parsed};

use crate::util::{failed, known_pack, line, pack_options, params, read};
use crate::verify::finish;
use crate::{Call, FAILED, NOT_IMPLEMENTED};

/// The input as a parsed file: a file by content, else a JSON or YAML document built first.
fn input(call: &mut Call, path: &str, options: &PackOptions) -> Result<Parsed, u8> {
    let bytes = read(call, path).ok_or(FAILED)?;
    let first = match call.kit.parse(&bytes) {
        Ok(p) => return Ok(p),
        Err(e) => e,
    };
    let Some(Ok(doc)) = sniff_document(&bytes) else {
        return Err(failed(call, path, &first));
    };
    let built = call
        .kit
        .import(
            &doc,
            &ImportOptions {
                options: options.clone(),
                ..ImportOptions::default()
            },
        )
        .map_err(|e| failed(call, path, &e))?;
    call.kit.parse(&built).map_err(|e| failed(call, path, &e))
}

pub(crate) fn convert(call: &mut Call) -> u8 {
    let path = call.values.one("input").unwrap_or_default().to_owned();
    let pack = call.values.one("to-pack").unwrap_or_default().to_owned();
    let format = call.values.one("to").unwrap_or_default().to_owned();
    let out_path = call.values.one("out").unwrap_or_default().to_owned();
    let force = call.values.flag("force");
    if !known_pack(call, &pack) {
        return NOT_IMPLEMENTED;
    }
    let rule = call.values.one("rule").map(str::to_owned);
    let template = call.values.one("template").map(str::to_owned);
    let model = call.values.one("model").map(str::to_owned);
    let params = match params(call) {
        Ok(p) => p,
        Err(c) => return c,
    };
    let options = match pack_options(call) {
        Ok(o) => o,
        Err(c) => return c,
    };
    let source = match input(call, &path, &options) {
        Ok(p) => p,
        Err(c) => return c,
    };
    let result = match (template, model) {
        (Some(t), None) => {
            let Some(bytes) = read(call, &t) else {
                return FAILED;
            };
            let template = match call.kit.parse(&bytes) {
                Ok(p) => p,
                Err(e) => return failed(call, &t, &e),
            };
            call.kit.convert_with_options(
                &source,
                &pack,
                &format,
                rule.as_deref(),
                &ConvertBase::Template(&template, &params),
                &options,
            )
        }
        (None, Some(model)) => call.kit.convert_with_options(
            &source,
            &pack,
            &format,
            rule.as_deref(),
            &ConvertBase::Defaults {
                model: &model,
                params: &params,
            },
            &options,
        ),
        _ => {
            line(
                call.err,
                "convert needs exactly one of --template and --model",
            );
            return NOT_IMPLEMENTED;
        }
    };
    match result {
        Ok((bytes, notes)) => {
            let value = convert_json(&pack, &format, &bytes, &notes);
            finish(call, &bytes, &notes, &out_path, force, value)
        }
        Err(e) => failed(call, &path, &e),
    }
}
