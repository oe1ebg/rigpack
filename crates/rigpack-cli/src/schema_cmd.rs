//! `schema FORMAT [--lossless] [--pack ID] [--layout NAME]` and `validate FILE [--lossless] [--pack ID] [--format KEY]`
//! (ADR 0033 WP6, capability F38): the generated JSON Schema of the documents a format exports, and the check of a
//! document (JSON or YAML) against it. Both call the core functions of `rigpack-codec`; the CLI holds no schema. The
//! output is always JSON. `validate` exits 0 for a valid document and 1 ([`FAILED`]) when there are violations; no
//! message repeats a value of the document.

use rigpack_codec::doc_schema::ValidateOptions;

use crate::import_cmd::document;
use crate::util::{error_exit, known_pack, line};
use crate::{Call, FAILED, NOT_IMPLEMENTED, OK};

fn print(call: &mut Call, v: &serde_json::Value) {
    line(
        call.out,
        &serde_json::to_string_pretty(v).unwrap_or_default(),
    );
}

/// `schema FORMAT [--lossless] [--pack ID] [--layout NAME]`.
pub(crate) fn schema(call: &mut Call) -> u8 {
    let format = call.values.one("format").unwrap_or_default().to_owned();
    let pack = call.values.one("pack").map(str::to_owned);
    let layout = call.values.one("layout").map(str::to_owned);
    let lossless = call.values.flag("lossless");
    if let Some(id) = &pack {
        if !known_pack(call, id) {
            return NOT_IMPLEMENTED;
        }
    }
    match call
        .kit
        .document_schema(pack.as_deref(), &format, lossless, layout.as_deref())
    {
        Ok(s) => {
            print(call, &s);
            OK
        }
        Err(e) => error_exit(call, &e),
    }
}

/// `validate FILE [--lossless] [--pack ID] [--format KEY]`.
pub(crate) fn validate(call: &mut Call) -> u8 {
    let path = call.values.one("file").unwrap_or_default().to_owned();
    let pack = call.values.one("pack").map(str::to_owned);
    let format = call.values.one("format").map(str::to_owned);
    let lossless = call.values.flag("lossless");
    if let Some(id) = &pack {
        if !known_pack(call, id) {
            return NOT_IMPLEMENTED;
        }
    }
    let doc = match document(call, &path) {
        Ok(d) => d,
        Err(code) => return code,
    };
    let options = ValidateOptions {
        pack,
        format,
        lossless,
    };
    match call.kit.validate_document(&doc, &options) {
        Ok(r) => {
            print(call, &r);
            if r["valid"] == true {
                OK
            } else {
                FAILED
            }
        }
        Err(e) => error_exit(call, &e),
    }
}
