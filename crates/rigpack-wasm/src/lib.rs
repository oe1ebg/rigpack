//! `rigpack-wasm`: the WebAssembly binding of rigpack (SPEC R12, ADR 0025), as a library over a product's static
//! [`rigpack_codec::Kit`].
//!
//! The binding converts types and nothing else: documents between `serde_json::Value` and JavaScript objects, bytes in
//! and out as `Uint8Array`, errors to plain `{kind, message, offset?, region?}` objects that the package maps to its one
//! error class. Every decision (what a file is, what a check finds) is taken in the kit's crates, from the specs the
//! product compiled in. The plain-data core is [`api`].
//!
//! Radio access is the session core of rigpack-io for identify, read and write ([`radio`], ADR 0028): `radios()` lists
//! the registered radios, `identify`, `read` and `write` make a `Session` with `start` and `step`. A send step carries
//! only the bytes of a gated frame that the core made; no export takes bytes to send (a write takes the image, as the
//! core's input file), a pack, a spec, a rule or a transport, and there is no live get or set, rate search or other
//! session constructor. Nothing is loaded at run time: no function,
//! environment variable, file or JavaScript argument supplies a pack, a spec, a dictionary or a rule.
//!
//! A product crate (a `cdylib`) calls [`init`] with its static kit and [`register_radios`] with its product name and its
//! static radio list from a `#[wasm_bindgen(start)]` function.

// wasm-bindgen's macros expand to unsafe code; none is written by hand
#![allow(unsafe_code)]

pub mod api;
#[cfg(feature = "fake-radios")]
mod fake;
pub mod radio;
mod seed;
#[cfg(test)]
mod tests;

pub use radio::RadioEntry;

use api::{BindError, ConvertOptions, Source};
use js_sys::{Object, Reflect, Uint8Array};
use rigpack_codec::{Kit, PackOptions};
use serde::Serialize;
use serde_json::Value;
use wasm_bindgen::prelude::*;

/// Give the binding its kit, once. A second, different kit is refused.
pub fn init(kit: &'static Kit) -> Result<(), String> {
    api::set_kit(kit)
}

/// Give the binding the product's name and its radios, once (see [`radio::register`]).
pub fn register_radios(product: &'static str, radios: &'static [RadioEntry]) -> Result<(), String> {
    radio::register(product, radios)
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

/// The `options` argument: an object of pack option names and string values, or undefined (ADR 0047).
fn pack_options(v: JsValue) -> Result<PackOptions, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(PackOptions::new());
    }
    let refuse = |why: String| thrown(BindError::request(why));
    let Value::Object(map) = value_of(v, "options")? else {
        return Err(refuse("options: expected an object".into()));
    };
    map.into_iter()
        .map(|(name, value)| match value {
            Value::String(s) => Ok((name, s)),
            _ => Err(refuse(format!(
                "options: the value of {name:?} is not a string"
            ))),
        })
        .collect()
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
pub fn export_document(data: &[u8], lossless: bool, options: JsValue) -> Result<JsValue, JsValue> {
    let options = pack_options(options)?;
    plain(&run(api::export(data, lossless, &options))?)
}

/// `template` is a `Uint8Array`, a document, or undefined; `to` is a format key or undefined.
#[wasm_bindgen]
pub fn build(
    document: JsValue,
    template: JsValue,
    to: Option<String>,
    force: bool,
    options: JsValue,
) -> Result<JsValue, JsValue> {
    let options = pack_options(options)?;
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
        &options,
    ))?)
}

/// `document` is a document or a `Uint8Array` (a file); `template` is a `Uint8Array`, a document, or undefined; `params`
/// an object or undefined.
#[allow(clippy::too_many_arguments)]
#[wasm_bindgen]
pub fn convert(
    document: JsValue,
    to_pack: &str,
    to: &str,
    template: JsValue,
    model: Option<String>,
    params: JsValue,
    force: bool,
    options: JsValue,
    conversion_key: Option<String>,
) -> Result<JsValue, JsValue> {
    let options = pack_options(options)?;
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
    let convert_options = ConvertOptions {
        template,
        model,
        params,
        force,
        options,
        rule: conversion_key,
    };
    built(run(api::convert(&document, to_pack, to, &convert_options))?)
}

/// The generated JSON Schema of the documents that `format` exports (ADR 0033 WP6). `pack` and `layout` are optional
/// (undefined or null).
#[wasm_bindgen(js_name = documentSchema)]
pub fn document_schema(
    format: &str,
    lossless: bool,
    id: Option<String>,
    layout: Option<String>,
) -> Result<JsValue, JsValue> {
    plain(&run(api::document_schema(
        format,
        lossless,
        id.as_deref(),
        layout.as_deref(),
    ))?)
}

/// Check a document against the generated schema of its pack and format. `id` (the pack) and `format` are optional.
#[wasm_bindgen(js_name = validateDocument)]
pub fn validate_document(
    document: JsValue,
    lossless: bool,
    id: Option<String>,
    format: Option<String>,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    plain(&run(api::validate_document(
        &document,
        lossless,
        id.as_deref(),
        format.as_deref(),
    ))?)
}

/// `limit` and `id` are optional (undefined or null). The id only selects one of the packs compiled in.
#[wasm_bindgen(js_name = dictLookup)]
pub fn dict_lookup(key: &str, limit: Option<f64>, id: Option<String>) -> Result<JsValue, JsValue> {
    plain(&run(api::dict_lookup(
        key,
        limit.map(|n| n as i64),
        id.as_deref(),
    ))?)
}

/// `limit` and `id` are optional (undefined or null). The id only selects one of the packs compiled in.
#[wasm_bindgen(js_name = dictSearch)]
pub fn dict_search(
    query: &str,
    limit: Option<f64>,
    id: Option<String>,
) -> Result<JsValue, JsValue> {
    plain(&run(api::dict_search(
        query,
        limit.map(|n| n as i64),
        id.as_deref(),
    ))?)
}

#[wasm_bindgen(js_name = specVersion)]
pub fn spec_version() -> Result<JsValue, JsValue> {
    plain(&run(api::spec_version())?)
}

/// `id` only selects one of the packs compiled in; it supplies nothing.
#[wasm_bindgen(js_name = commandDescribe)]
pub fn command_describe(id: &str, frame: &str) -> Result<JsValue, JsValue> {
    plain(&run(api::command_describe(id, frame))?)
}

/// `ports` is a list of plain objects (`name` and the optional `kind`, `usb_vendor`, `usb_product`, `description`).
#[wasm_bindgen(js_name = classifyPorts)]
pub fn classify_ports(ports: JsValue) -> Result<JsValue, JsValue> {
    let ports = value_of(ports, "ports")?;
    plain(&run(api::classify_ports(&ports))?)
}

/// `id` only selects one of the packs compiled in; the settings are the pack's own.
#[wasm_bindgen(js_name = linkSettings)]
pub fn link_settings(id: &str) -> Result<JsValue, JsValue> {
    plain(&run(api::link_settings(id))?)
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

/// The optional `template` argument of an edit function: a `Uint8Array`, or undefined.
fn template_of(v: &JsValue) -> Result<Option<Vec<u8>>, JsValue> {
    if v.is_undefined() || v.is_null() {
        Ok(None)
    } else if v.is_instance_of::<Uint8Array>() {
        Ok(Some(Uint8Array::new(v).to_vec()))
    } else {
        Err(thrown(BindError::request(
            "template: expected a Uint8Array",
        )))
    }
}

/// An edit result as a plain object, the edited file (when there is one) as a `Uint8Array` under `data`.
fn edited(e: api::Edited) -> Result<JsValue, JsValue> {
    let out = plain(&e.facts)?;
    if let Some(bytes) = e.data {
        Reflect::set(
            &out,
            &JsValue::from_str("data"),
            &Uint8Array::from(bytes.as_slice()),
        )
        .map_err(|_| thrown(BindError::internal("the result is not an object")))?;
    }
    Ok(out)
}

/// The `slots` argument: a list of integers.
fn slots_of(v: Value) -> Result<Vec<i64>, JsValue> {
    let bad = || thrown(BindError::request("slots: expected a list of integers"));
    v.as_array()
        .ok_or_else(bad)?
        .iter()
        .map(|s| s.as_i64().ok_or_else(bad))
        .collect()
}

/// An optional integer argument: undefined or null is none.
fn opt_int_arg(v: &JsValue, what: &str) -> Result<Option<i64>, JsValue> {
    if v.is_undefined() || v.is_null() {
        return Ok(None);
    }
    let n = v
        .as_f64()
        .ok_or_else(|| thrown(BindError::request(format!("{what}: expected an integer"))))?;
    int_arg(n, what).map(Some)
}

fn int_arg(v: f64, what: &str) -> Result<i64, JsValue> {
    if v.fract() == 0.0 && v.abs() < 9_007_199_254_740_992.0 {
        Ok(v as i64)
    } else {
        Err(thrown(BindError::request(format!(
            "{what}: expected an integer"
        ))))
    }
}

/// The lists of the pack of the kit that has this id (the id selects among the packs compiled in; it supplies nothing).
#[wasm_bindgen(js_name = channelLists)]
pub fn channel_lists(id: &str) -> Result<JsValue, JsValue> {
    plain(&run(api::channel_lists(id))?)
}

/// `document` is a lossless document; `template` the original file (a `Uint8Array`) or undefined.
#[wasm_bindgen(js_name = channelsGet)]
pub fn channels_get(document: JsValue, template: JsValue, list: &str) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    plain(&run(api::channels_get(
        &document,
        template.as_deref(),
        list,
    ))?)
}

#[wasm_bindgen(js_name = channelsSet)]
pub fn channels_set(
    document: JsValue,
    template: JsValue,
    list: &str,
    slot: f64,
    values: JsValue,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let slot = int_arg(slot, "slot")?;
    let values = value_of(values, "values")?;
    edited(run(api::channels_set(
        &document,
        template.as_deref(),
        list,
        slot,
        &values,
    ))?)
}

#[wasm_bindgen(js_name = channelsDelete)]
pub fn channels_delete(
    document: JsValue,
    template: JsValue,
    list: &str,
    slots: JsValue,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let slots = slots_of(value_of(slots, "slots")?)?;
    edited(run(api::channels_delete(
        &document,
        template.as_deref(),
        list,
        &slots,
    ))?)
}

#[wasm_bindgen(js_name = channelsAdd)]
pub fn channels_add(
    document: JsValue,
    template: JsValue,
    list: &str,
    values: JsValue,
    at: JsValue,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let values = value_of(values, "values")?;
    let at = opt_int_arg(&at, "at")?;
    edited(run(api::channels_add(
        &document,
        template.as_deref(),
        list,
        &values,
        at,
    ))?)
}

#[wasm_bindgen(js_name = channelsDuplicate)]
pub fn channels_duplicate(
    document: JsValue,
    template: JsValue,
    list: &str,
    slot: f64,
    at: JsValue,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let slot = int_arg(slot, "slot")?;
    let at = opt_int_arg(&at, "at")?;
    edited(run(api::channels_duplicate(
        &document,
        template.as_deref(),
        list,
        slot,
        at,
    ))?)
}

#[wasm_bindgen(js_name = channelsMove)]
pub fn channels_move(
    document: JsValue,
    template: JsValue,
    list: &str,
    slot: f64,
    to: f64,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let slot = int_arg(slot, "slot")?;
    let to = int_arg(to, "to")?;
    edited(run(api::channels_move(
        &document,
        template.as_deref(),
        list,
        slot,
        to,
    ))?)
}

#[wasm_bindgen(js_name = channelsSetMany)]
pub fn channels_set_many(
    document: JsValue,
    template: JsValue,
    list: &str,
    items: JsValue,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let items = value_of(items, "items")?;
    edited(run(api::channels_set_many(
        &document,
        template.as_deref(),
        list,
        &items,
    ))?)
}

#[wasm_bindgen(js_name = settingsGet)]
pub fn settings_get(
    document: JsValue,
    template: JsValue,
    setting: Option<String>,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    plain(&run(api::settings_get(
        &document,
        template.as_deref(),
        setting.as_deref(),
    ))?)
}

#[wasm_bindgen(js_name = settingsSet)]
pub fn settings_set(
    document: JsValue,
    template: JsValue,
    setting: &str,
    value: JsValue,
) -> Result<JsValue, JsValue> {
    let document = value_of(document, "document")?;
    let template = template_of(&template)?;
    let value = value_of(value, "value")?;
    edited(run(api::settings_set(
        &document,
        template.as_deref(),
        setting,
        &value,
    ))?)
}

/// The registered radios: `{product, radios: [{id, link}]}`.
#[wasm_bindgen]
pub fn radios() -> Result<JsValue, JsValue> {
    plain(&run(radio::radios())?)
}

/// One identify or read session of the session core. The pump calls `start()`, then `step(event)` with the answer to each
/// step it got, until an end object. The class has no constructor: `identify` and `read` make one.
#[wasm_bindgen]
pub struct Session {
    inner: radio::RadioSession,
}

/// A step or an end as a plain object, its bytes (when it has some) as a `Uint8Array`.
fn out_js(out: radio::Out) -> Result<JsValue, JsValue> {
    let v = plain(&out.value)?;
    if let Some((key, bytes)) = out.bytes {
        Reflect::set(
            &v,
            &JsValue::from_str(key),
            &Uint8Array::from(bytes.as_slice()),
        )
        .map_err(|_| thrown(BindError::internal("the result is not an object")))?;
    }
    Ok(v)
}

#[wasm_bindgen]
impl Session {
    /// The first step, or the end.
    pub fn start(&mut self) -> Result<JsValue, JsValue> {
        out_js(self.inner.start())
    }

    /// The next step, or the end, after `event` answered the last step. A `received` event carries its bytes as a
    /// `Uint8Array` under `bytes`.
    pub fn step(&mut self, event: JsValue) -> Result<JsValue, JsValue> {
        if !event.is_object() {
            return Err(thrown(BindError::request("event: expected an object")));
        }
        let (event, bytes) = split_bytes(&event);
        let event = value_of(event, "event")?;
        out_js(run(self.inner.step(&event, bytes))?)
    }
}

/// An event object without its `bytes` property, and the bytes when that property is a `Uint8Array`.
fn split_bytes(event: &JsValue) -> (JsValue, Option<Vec<u8>>) {
    let key = JsValue::from_str("bytes");
    let bytes = Reflect::get(event, &key)
        .ok()
        .filter(|b| b.is_instance_of::<Uint8Array>())
        .map(|b| Uint8Array::new(&b).to_vec());
    let copy = Object::assign(&Object::new(), &Object::from(event.clone()));
    // (deleting a property of a fresh plain object cannot fail)
    let _ = Reflect::delete_property(&copy, &key);
    (copy.into(), bytes)
}

/// An identify of the registered radio.
#[wasm_bindgen]
pub fn identify(radio: &str) -> Result<Session, JsValue> {
    Ok(Session {
        inner: run(radio::RadioSession::identify(radio))?,
    })
}

/// A read of the registered radio of this model code; `backup_dir` is the folder the pump named. `mode` is `plan` (the
/// default), `radio-started`, `grown`, `prepared` or `prepared-announced`; another text is a request error.
#[wasm_bindgen]
pub fn read(
    radio: &str,
    model: &str,
    backup_dir: Option<String>,
    mode: Option<String>,
    secret: JsValue,
) -> Result<Session, JsValue> {
    let secret = secret_value(&secret)?;
    let session = run(radio::RadioSession::read_mode(
        radio,
        model,
        backup_dir.as_deref(),
        mode.as_deref(),
    ))?;
    Ok(Session {
        inner: with_secret(session, secret),
    })
}

/// The per-run secret of a read or a write (ADR 0040 WP-A4): `undefined` or `null` is none, a string is the secret, any
/// other value is a request error before any session starts. The message never carries the value.
fn secret_value(value: &JsValue) -> Result<Option<String>, JsValue> {
    if value.is_undefined() || value.is_null() {
        return Ok(None);
    }
    value
        .as_string()
        .map(Some)
        .ok_or_else(|| thrown(BindError::request("secret: expected a string")))
}

/// The session with the run's secret, when one was given. The secret goes to the session core and nowhere else.
fn with_secret(session: radio::RadioSession, secret: Option<String>) -> radio::RadioSession {
    match secret {
        Some(s) => session.with_secret(&s),
        None => session,
    }
}

/// The write options `{live, backupDir, allBlocks}` of a JavaScript object: `live` and `allBlocks` are true only for the
/// boolean true, `backupDir` is a string (empty or any other value leaves the folder to the core). A value that is not
/// an object (or no value) gives the defaults: a dry run. The host values `hostName` (text) and `adapterAddress` (hex
/// digits, `:` and `-` ignored) are values only: they reach a live write of a pack that declares them and nothing else.
fn write_options(options: &JsValue) -> (bool, Option<String>, bool, bool, bool, Hosts) {
    if !options.is_object() {
        return (false, None, false, false, false, Hosts::default());
    }
    let get = |k: &str| Reflect::get(options, &JsValue::from_str(k)).unwrap_or(JsValue::UNDEFINED);
    (
        get("live").as_bool() == Some(true),
        get("backupDir").as_string(),
        get("allBlocks").as_bool() == Some(true),
        get("confirmVariant").as_bool() == Some(true),
        get("allowUnverified").as_bool() == Some(true),
        Hosts {
            name: get("hostName").as_string().map(String::into_bytes),
            // a text that is not hex digits gives an empty value, which does not fit any declared size
            adapter: get("adapterAddress")
                .as_string()
                .map(|t| hex_digits(&t).unwrap_or_default()),
        },
    )
}

/// The `expectedPlan` option of a write (ADR 0044 S2): the `plan_digest` of the confirmed dry run. Absent is none; a value
/// that is not a string, `null` included, is a `request` error before anything runs.
fn expected_plan_option(options: &JsValue) -> Result<Option<String>, JsValue> {
    if !options.is_object() {
        return Ok(None);
    }
    let value =
        Reflect::get(options, &JsValue::from_str("expectedPlan")).unwrap_or(JsValue::UNDEFINED);
    if value.is_undefined() {
        return Ok(None);
    }
    value
        .as_string()
        .map(Some)
        .ok_or_else(|| thrown(BindError::request("expectedPlan: expected a string")))
}

/// The explicit write kind `clone` of a write (P44): only the boolean `true` of the option `clone` asks for it.
fn clone_option(options: &JsValue) -> bool {
    options.is_object()
        && Reflect::get(options, &JsValue::from_str("clone"))
            .unwrap_or(JsValue::UNDEFINED)
            .as_bool()
            == Some(true)
}

/// The explicit per-write flag `allowSecretChange` (P48): only the boolean `true` lets an image whose secret bytes differ
/// from the radio's be written.
fn allow_secret_change_option(options: &JsValue) -> bool {
    options.is_object()
        && Reflect::get(options, &JsValue::from_str("allowSecretChange"))
            .unwrap_or(JsValue::UNDEFINED)
            .as_bool()
            == Some(true)
}

/// The operator values of a write (P52): the record `operatorValues` of slot key to a safe non-negative integer or a
/// decimal string, as decimal text. A value of another type becomes an empty text, which the driver refuses as
/// `operator-value-invalid` before anything is opened. Nothing is remembered.
fn operator_values_option(options: &JsValue) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    if !options.is_object() {
        return out;
    }
    let record =
        Reflect::get(options, &JsValue::from_str("operatorValues")).unwrap_or(JsValue::UNDEFINED);
    if !record.is_object() {
        return out;
    }
    let keys = Object::keys(&Object::from(record.clone()));
    for k in keys.iter() {
        let Some(key) = k.as_string() else { continue };
        let v = Reflect::get(&record, &k).unwrap_or(JsValue::UNDEFINED);
        let text = match (v.as_f64(), v.as_string()) {
            (Some(n), _) if n.fract() == 0.0 && (0.0..=9_007_199_254_740_991.0).contains(&n) => {
                format!("{}", n as u64)
            }
            (None, Some(s)) => s,
            _ => String::new(),
        };
        out.insert(key, text);
    }
    out
}

/// The caller's host values of a write.
#[derive(Default)]
struct Hosts {
    name: Option<Vec<u8>>,
    adapter: Option<Vec<u8>>,
}

/// The bytes of hex digits (`:` and `-` between bytes ignored), or `None` when the text is not hex.
fn hex_digits(text: &str) -> Option<Vec<u8>> {
    let digits: Vec<char> = text.chars().filter(|c| !matches!(c, ':' | '-')).collect();
    if !digits.len().is_multiple_of(2) || !digits.iter().all(char::is_ascii_hexdigit) {
        return None;
    }
    digits
        .chunks(2)
        .map(|p| u8::from_str_radix(&p.iter().collect::<String>(), 16).ok())
        .collect()
}

/// The sources of a live write (schema 0.3.14, P33), taken once before the session starts: `crypto.getRandomValues` for
/// the random value, `Date` for the clock and the local time (the local zone), and the caller's host values. A dry run
/// uses the fixed sources and no host value. The test module (feature `fake-radios`) uses the fixed sources with the
/// caller's host values, so that a recorded transcript replays; no release build has that path.
fn sources(live: bool, hosts: Hosts) -> rigpack_proto::Snapshot {
    if !live {
        return rigpack_io::sources::fixed();
    }
    #[cfg(feature = "fake-radios")]
    {
        rigpack_io::sources::fixed().with_host(hosts.name, hosts.adapter)
    }
    #[cfg(not(feature = "fake-radios"))]
    {
        real_sources(hosts)
    }
}

#[cfg(all(not(feature = "fake-radios"), target_arch = "wasm32"))]
fn real_sources(hosts: Hosts) -> rigpack_proto::Snapshot {
    let mut nonce = [0u8; 8];
    let crypto =
        Reflect::get(&js_sys::global(), &JsValue::from_str("crypto")).unwrap_or(JsValue::UNDEFINED);
    if let Ok(f) = Reflect::get(&crypto, &JsValue::from_str("getRandomValues")) {
        let array = Uint8Array::new_with_length(8);
        if let Ok(f) = f.dyn_into::<js_sys::Function>() {
            let _ = f.call1(&crypto, &array);
        }
        array.copy_to(&mut nonce);
    }
    let now = js_sys::Date::new_0();
    rigpack_proto::Snapshot {
        random: u64::from_le_bytes(nonce),
        clock_secs: (now.get_time() / 1000.0).max(0.0) as u64,
        local: rigpack_proto::LocalTime {
            year: now.get_full_year() as u16,
            month: now.get_month() as u8 + 1,
            day: now.get_date() as u8,
            hour: now.get_hours() as u8,
            minute: now.get_minutes() as u8,
            second: now.get_seconds() as u8,
        },
        host_name: hosts.name,
        adapter_address: hosts.adapter,
    }
}

#[cfg(all(not(feature = "fake-radios"), not(target_arch = "wasm32")))]
fn real_sources(hosts: Hosts) -> rigpack_proto::Snapshot {
    rigpack_io::sources::system(hosts.name, hosts.adapter)
}

/// A write of `image` to the registered radio, through the session core. `options` is `{live, backupDir, allBlocks, confirmVariant, allowUnverified, clone, allowSecretChange, expectedPlan}`; `expectedPlan` is the `plan_digest` of the confirmed dry run (ADR 0044 S2): a live write whose own plan differs ends with the driver error `plan-differs` before anything opens. Only the boolean `true` of `allowSecretChange` lets an image whose secret bytes differ from the radio's privileged backup be written (P48; the driver's secret guard checks it, no gate sees it, and a refusal is the driver error `secret-differs`); only the boolean `true` of `clone` writes as a clone (P44: the pack's radio-owned parts of that write kind are taken from the radio's backup as well; a pack without them refuses it, also in a dry run); only the boolean `true` confirms a variant difference, and only the boolean `true` of `allowUnverified` lets a listed but unverified model be written (P43; an unknown model and a forbidden allowance stay refused).
/// The image is the core's input file; no argument is bytes to send, a pack or a rule.
#[wasm_bindgen]
pub fn write(radio: &str, image: &[u8], options: JsValue) -> Result<Session, JsValue> {
    let (live, backup_dir, all_blocks, confirm_variant, allow_unverified, hosts) =
        write_options(&options);
    let secret = if options.is_object() {
        secret_value(
            &Reflect::get(&options, &JsValue::from_str("secret")).unwrap_or(JsValue::UNDEFINED),
        )?
    } else {
        None
    };
    let session = run(radio::RadioSession::write_sourced(
        radio,
        image.to_vec(),
        live,
        backup_dir.as_deref(),
        all_blocks,
        confirm_variant,
        allow_unverified,
        clone_option(&options),
        allow_secret_change_option(&options),
        operator_values_option(&options),
        Some(sources(live, hosts)),
        expected_plan_option(&options)?,
    ))?;
    Ok(Session {
        inner: with_secret(session, secret),
    })
}

/// The default backup folder of the registered product on `platform` (a `process.platform` name), from the values of
/// `HOME`, `XDG_DATA_HOME` and `APPDATA` the caller read; the rules are rigpack-io's (ADR 0022).
#[wasm_bindgen(js_name = defaultBackupDir)]
pub fn default_backup_dir(
    platform: &str,
    home: Option<String>,
    xdg_data_home: Option<String>,
    app_data: Option<String>,
) -> Result<String, JsValue> {
    run(radio::default_backup_dir(
        platform,
        home.as_deref(),
        xdg_data_home.as_deref(),
        app_data.as_deref(),
    ))
}
