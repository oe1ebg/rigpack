//! `rigpack-wasm`: the WebAssembly binding of rigpack (SPEC R12, ADR 0025), as a library over a product's static
//! [`rigpack_codec::Kit`].
//!
//! The binding converts types and nothing else: documents between `serde_json::Value` and JavaScript objects, bytes in
//! and out as `Uint8Array`, errors to plain `{kind, message, offset?, region?}` objects that the package maps to its one
//! error class. Every decision (what a file is, what a check finds) is taken in the kit's crates, from the specs the
//! product compiled in. The plain-data core is [`api`].
//!
//! There is no machine, no transport and no function that sends or receives frame bytes here (ADR 0013 stays the rule
//! for a later radio layer). Nothing is loaded at run time: no function, environment variable, file or JavaScript
//! argument supplies a pack, a spec, a dictionary or a rule.
//!
//! A product crate (a `cdylib`) calls [`init`] with its static kit from a `#[wasm_bindgen(start)]` function.

// wasm-bindgen's macros expand to unsafe code; none is written by hand
#![allow(unsafe_code)]

pub mod api;
#[cfg(test)]
mod tests;

use api::{BindError, ConvertOptions, Source};
use js_sys::{Object, Reflect, Uint8Array};
use rigpack_codec::Kit;
use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::prelude::*;

/// Give the binding its kit, once. A second, different kit is refused.
pub fn init(kit: &'static Kit) -> Result<(), String> {
    api::set_kit(kit)
}

/// The value a function throws: `{kind, message, offset?, region?}`.
fn thrown(e: BindError) -> JsValue {
    let out = Object::new();
    let set = |k: &str, v: JsValue| {
        // (setting a property on a fresh plain object cannot fail)
        let _ = Reflect::set(&out, &JsValue::from_str(k), &v);
    };
    set("kind", JsValue::from_str(e.kind));
    set("message", JsValue::from_str(&e.message));
    if let Some(o) = e.offset {
        set("offset", JsValue::from_f64(o as f64));
    }
    if let Some(r) = e.region {
        set("region", JsValue::from_str(&r));
    }
    out.into()
}

fn run<T>(r: api::Result<T>) -> Result<T, JsValue> {
    r.map_err(thrown)
}

/// A JSON value as a plain JavaScript object (maps become objects, not `Map`).
fn plain(v: &Value) -> Result<JsValue, JsValue> {
    v.serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| thrown(BindError::internal(e.to_string())))
}

/// A plain JavaScript value as a JSON value.
fn value_of(v: JsValue, what: &str) -> Result<Value, JsValue> {
    serde_wasm_bindgen::from_value(v)
        .map_err(|e| thrown(BindError::request(format!("{what}: {e}"))))
}

/// A file argument: a `Uint8Array`, or a document (a plain object) when `documents` is true.
fn source_of(v: &JsValue, what: &str) -> Result<Source, JsValue> {
    if v.is_instance_of::<Uint8Array>() {
        return Ok(Source::Bytes(Uint8Array::new(v).to_vec()));
    }
    if v.is_object() {
        return Ok(Source::Document(value_of(v.clone(), what)?));
    }
    Err(thrown(BindError::request(format!(
        "{what}: expected a Uint8Array or a document"
    ))))
}

fn built(b: api::Built) -> Result<JsValue, JsValue> {
    let out = plain(&b.facts)?;
    let data = Uint8Array::from(b.data.as_slice());
    Reflect::set(&out, &JsValue::from_str("data"), &data)
        .map_err(|_| thrown(BindError::internal("the result is not an object")))?;
    Ok(out)
}

#[wasm_bindgen]
pub fn detect(data: &[u8]) -> Result<JsValue, JsValue> {
    plain(&run(api::detect(data))?)
}

#[wasm_bindgen]
pub fn check(data: &[u8], strict: bool) -> Result<JsValue, JsValue> {
    plain(&run(api::check(data, strict))?)
}

#[wasm_bindgen]
pub fn info(data: &[u8]) -> Result<JsValue, JsValue> {
    plain(&run(api::info(data))?)
}

#[wasm_bindgen(js_name = exportDocument)]
pub fn export_document(data: &[u8], lossless: bool) -> Result<JsValue, JsValue> {
    plain(&run(api::export(data, lossless))?)
}

/// `template` is a `Uint8Array`, a document, or undefined; `to` is a format key or undefined.
#[wasm_bindgen]
pub fn build(
    document: JsValue,
    template: JsValue,
    to: Option<String>,
    force: bool,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = if template.is_undefined() || template.is_null() {
        None
    } else {
        Some(source_of(&template, "template")?)
    };
    built(run(api::build(
        &document,
        template.as_ref(),
        to.as_deref(),
        force,
    ))?)
}

/// `document` is a document or a `Uint8Array` (a file); `template` is a `Uint8Array`, a document, or undefined; `params`
/// an object or undefined.
#[wasm_bindgen]
pub fn convert(
    document: JsValue,
    to_pack: &str,
    to: &str,
    template: JsValue,
    model: Option<String>,
    params: JsValue,
    force: bool,
) -> Result<JsValue, JsValue> {
    let document = source_of(&document, "document")?;
    let template = if template.is_undefined() || template.is_null() {
        None
    } else {
        Some(source_of(&template, "template")?)
    };
    let params = if params.is_undefined() || params.is_null() {
        None
    } else {
        Some(value_of(params, "params")?)
    };
    let options = ConvertOptions {
        template,
        model,
        params,
        force,
    };
    built(run(api::convert(&document, to_pack, to, &options))?)
}

#[wasm_bindgen]
pub fn diff(old: &[u8], new: &[u8]) -> Result<JsValue, JsValue> {
    plain(&run(api::diff(old, new))?)
}

#[wasm_bindgen]
pub fn dump(data: &[u8], region: &str, decoded: bool) -> Result<JsValue, JsValue> {
    plain(&run(api::dump(data, region, decoded))?)
}

#[wasm_bindgen]
pub fn regions(data: &[u8]) -> Result<JsValue, JsValue> {
    plain(&run(api::regions(data))?)
}

#[wasm_bindgen(js_name = documentToYaml)]
pub fn document_to_yaml(document: JsValue) -> Result<String, JsValue> {
    Ok(api::to_yaml(&value_of(document, "document")?))
}

#[wasm_bindgen(js_name = documentFromYaml)]
pub fn document_from_yaml(text: &str) -> Result<JsValue, JsValue> {
    plain(&run(api::from_yaml(text))?)
}
