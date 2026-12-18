//! `import DOCUMENT -o OUT [--to FORMAT] [--pack ID] [--template FILE | --model MODEL [--param KEY=VALUE]...]
//! [--secrets SECRETS_DOC | --secrets-from ORIGINAL] [--force] [--option NAME=VALUE]...`.

use rigpack_codec::notes::build_json;
use rigpack_codec::secrets::{fill, SecretsSource};
use rigpack_codec::yaml::read_document;
use rigpack_codec::{Document, ImportOptions, Note};

use crate::util::{failed, known_pack, line, pack_ids, pack_options, params, read};
use crate::verify::finish;
use crate::{Call, FAILED, NOT_IMPLEMENTED};

/// The secrets of the call: from a secrets document, from an original file, or nowhere.
pub(crate) fn secrets_source(call: &mut Call) -> Result<SecretsSource, u8> {
    let doc = call.values.one("secrets").map(str::to_owned);
    let orig = call.values.one("secrets-from").map(str::to_owned);
    match (doc, orig) {
        (Some(_), Some(_)) => {
            line(call.err, "--secrets and --secrets-from exclude each other");
            Err(NOT_IMPLEMENTED)
        }
        (Some(path), None) => {
            let bytes = read(call, &path).ok_or(FAILED)?;
            match read_document(&bytes) {
                Ok(d) => Ok(SecretsSource::Document(d)),
                Err(e) => Err(failed(call, &path, &e)),
            }
        }
        (None, Some(path)) => {
            let bytes = read(call, &path).ok_or(FAILED)?;
            match call.kit.parse(&bytes) {
                Ok(p) => Ok(SecretsSource::Original(p.secrets())),
                Err(e) => Err(failed(call, &path, &e)),
            }
        }
        (None, None) => Ok(SecretsSource::Refuse),
    }
}

/// The document of `path` (JSON or YAML, by content).
pub(crate) fn document(call: &mut Call, path: &str) -> Result<Document, u8> {
    let bytes = read(call, path).ok_or(FAILED)?;
    read_document(&bytes).map_err(|e| failed(call, path, &e))
}

pub(crate) fn import(call: &mut Call) -> u8 {
    let path = call.values.one("document").unwrap_or_default().to_owned();
    let out_path = call.values.one("out").unwrap_or_default().to_owned();
    let force = call.values.flag("force");
    let pack = call.values.one("pack").map(str::to_owned);
    if let Some(id) = &pack {
        if !known_pack(call, id) {
            return NOT_IMPLEMENTED;
        }
    }
    let template = call.values.one("template").map(str::to_owned);
    let model = call.values.one("model").map(str::to_owned);
    if template.is_some() && model.is_some() {
        line(call.err, "--template and --model exclude each other");
        return NOT_IMPLEMENTED;
    }
    let params = match params(call) {
        Ok(p) => p,
        Err(c) => return c,
    };
    let options = match pack_options(call) {
        Ok(o) => o,
        Err(c) => return c,
    };
    let source = match secrets_source(call) {
        Ok(s) => s,
        Err(c) => return c,
    };
    let mut doc = match document(call, &path) {
        Ok(d) => d,
        Err(c) => return c,
    };
    let to = call.values.one("to").map(str::to_owned);
    let built: Result<(Vec<u8>, Vec<Note>), String> = if let Some(t) = template {
        let Some(bytes) = read(call, &t) else {
            return FAILED;
        };
        let parsed = match call.kit.parse(&bytes) {
            Ok(p) => p,
            Err(e) => return failed(call, &t, &e),
        };
        if !matches!(source, SecretsSource::Refuse) {
            if let Err(e) = fill(&mut doc, &source) {
                return failed(call, &path, &e);
            }
        }
        call.kit
            .merge_into_template_with(&parsed, &doc, &options)
            .map_err(|e| e.to_string())
    } else if let Some(model) = model {
        let pack = match pack.or_else(|| match call.kit.packs() {
            [one] => Some(one.id().to_owned()),
            _ => None,
        }) {
            Some(p) => p,
            None => {
                let msg = format!(
                    "--model needs --pack; the compiled packs are: {}",
                    pack_ids(call.kit)
                );
                line(call.err, &msg);
                return NOT_IMPLEMENTED;
            }
        };
        let format = to.or_else(|| {
            doc.pointer("/source/format")
                .and_then(serde_json::Value::as_str)
                .map(str::to_owned)
        });
        let Some(format) = format else {
            line(call.err, "--model needs --to FORMAT");
            return NOT_IMPLEMENTED;
        };
        if !matches!(source, SecretsSource::Refuse) {
            if let Err(e) = fill(&mut doc, &source) {
                return failed(call, &path, &e);
            }
        }
        call.kit
            .build_from_defaults_with(&pack, &format, &model, &params, &doc, &options)
            .map_err(|e| e.to_string())
    } else {
        let options = ImportOptions {
            pack,
            to,
            template: None,
            secrets: source,
            options,
        };
        call.kit
            .import(&doc, &options)
            .map(|b| (b, Vec::new()))
            .map_err(|e| e.to_string())
    };
    match built {
        Ok((bytes, notes)) => {
            let result = build_json(&bytes, &notes);
            finish(call, &bytes, &notes, &out_path, force, result)
        }
        Err(e) => failed(call, &path, &e),
    }
}
