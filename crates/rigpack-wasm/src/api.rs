//! The file functions of the binding (SPEC R12) as plain data: bytes, `serde_json::Value` and a binding error. This
//! module knows nothing about WebAssembly; `lib.rs` converts the values and nothing else. Each function calls the
//! operation of the kit that the product compiled in and shapes the result. There is no second implementation of any
//! operation here, and nothing is loaded at run time: the kit is the product's static (SAFETY invariant 8). The contract
//! is `spec/dictionary/binding_api.json`.

use std::sync::OnceLock;

use rigpack_codec::defaults::Params;
use rigpack_codec::diff::DiffOptions;
use rigpack_codec::dump::{self as kit_dump, dump_json, find_region, regions_json};
use rigpack_codec::edit_api;
use rigpack_codec::lookup;
use rigpack_codec::notes::{build_json, convert_json};
use rigpack_codec::yaml::{document_from_yaml, document_to_yaml};
use rigpack_codec::{
    ConvertBase, Document, ExportMode, ExportOptions, ImportOptions, Kit, Note, PackOptions, Parsed,
};
use rigpack_spec::Error;
use serde_json::{json, Value};

/// An error of the binding: a kind of the dictionary's `error_kinds`, a message, and for a parse error the place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindError {
    pub kind: &'static str,
    pub message: String,
    pub offset: Option<usize>,
    pub region: Option<String>,
}

impl BindError {
    fn new(kind: &'static str, message: impl Into<String>) -> Self {
        BindError {
            kind,
            message: message.into(),
            offset: None,
            region: None,
        }
    }

    /// A caller error: the arguments cannot be served as given.
    pub fn request(message: impl Into<String>) -> Self {
        Self::new("request", message)
    }

    /// A bug of the binding itself (a call before `init`, say).
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("internal", message)
    }

    fn refused(message: impl Into<String>) -> Self {
        Self::new("refused", message)
    }
}

impl From<Error> for BindError {
    fn from(e: Error) -> Self {
        let (kind, offset, region) = match &e {
            Error::Parse { location, .. } => (
                "parse",
                Some(location.offset),
                Some(location.region.clone()),
            ),
            Error::UnknownFormat(_) => ("unknown_format", None, None),
            Error::Spec(_) => ("spec", None, None),
            Error::Document(_) => ("document", None, None),
            Error::FieldType(_) => ("field_type", None, None),
            Error::Unsupported(_) => ("unsupported", None, None),
            Error::Request(_) => ("request", None, None),
            Error::Json(_) => ("json", None, None),
        };
        BindError {
            kind,
            message: e.to_string(),
            offset,
            region,
        }
    }
}

/// The result of the binding's functions.
pub type Result<T> = std::result::Result<T, BindError>;

/// A built file: the facts of its build and check (a JSON object) and the bytes.
#[derive(Debug, Clone, PartialEq)]
pub struct Built {
    pub facts: Value,
    pub data: Vec<u8>,
}

/// A file given as bytes, or as a document that is built into a file first.
#[derive(Debug, Clone, PartialEq)]
pub enum Source {
    Bytes(Vec<u8>),
    Document(Value),
}

/// The optional arguments of `convert` (ADR 0024): exactly one of `template` and `model`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ConvertOptions {
    pub template: Option<Source>,
    pub model: Option<String>,
    pub params: Option<Value>,
    pub force: bool,
    /// The pack options of the target pack (ADR 0047).
    pub options: PackOptions,
    /// The key of the conversion rule to run (none: the first rule between the two formats).
    pub rule: Option<String>,
}

static KIT: OnceLock<&'static Kit> = OnceLock::new();
/// The kit that the functions use: the product's kit with the host's Web Crypto as the seed source of a kit that has none
/// (ADR 0033 WP5).
static SEEDED: OnceLock<Kit> = OnceLock::new();

/// Give the binding its kit, once. A second, different kit is refused.
pub fn set_kit(kit: &'static Kit) -> std::result::Result<(), String> {
    set_in(&KIT, kit)?;
    SEEDED.get_or_init(|| kit.with_default_seed_source(&crate::seed::WEB_CRYPTO_SEEDS));
    Ok(())
}

pub(crate) fn set_in(
    cell: &OnceLock<&'static Kit>,
    kit: &'static Kit,
) -> std::result::Result<(), String> {
    let set = cell.get_or_init(|| kit);
    if std::ptr::eq(*set, kit) {
        Ok(())
    } else {
        Err("the binding already serves another kit".into())
    }
}

pub(crate) fn kit() -> Result<&'static Kit> {
    kit_in(&KIT)?;
    SEEDED
        .get()
        .ok_or_else(|| BindError::internal("the module was not initialised with a kit"))
}

pub(crate) fn kit_in(cell: &OnceLock<&'static Kit>) -> Result<&'static Kit> {
    cell.get()
        .copied()
        .ok_or_else(|| BindError::internal("the module was not initialised with a kit"))
}

fn json_of<T: serde::Serialize>(v: &T) -> Result<Value> {
    serde_json::to_value(v).map_err(|e| Error::from(e).into())
}

fn parse(kit: &Kit, data: &[u8]) -> Result<Parsed> {
    Ok(kit.parse(data)?)
}

/// The format of `data` (by content).
pub fn detect(data: &[u8]) -> Result<Value> {
    let (_, _, d) = kit()?.detect(data)?;
    json_of(&d)
}

/// The findings of the check rules for `data`. With `strict` every finding counts as an error: `ok` is then true only
/// when there is no finding at all.
pub fn check(data: &[u8], strict: bool) -> Result<Value> {
    let report = kit()?.check(data)?;
    let mut v = json_of(&report)?;
    if strict {
        v["ok"] = json!(report.findings.is_empty());
    }
    Ok(v)
}

/// The facts of a file.
pub fn info(data: &[u8]) -> Result<Value> {
    let parsed = parse(kit()?, data)?;
    Ok(parsed.info()?)
}

/// The radio document of a file; `lossless` keeps every byte the document can express.
pub fn export(data: &[u8], lossless: bool, options: &PackOptions) -> Result<Value> {
    let kit = kit()?;
    let parsed = parse(kit, data)?;
    let mode = if lossless {
        ExportMode::Lossless
    } else {
        ExportMode::Plain
    };
    Ok(kit.export(&parsed, ExportOptions { mode }, options)?)
}

/// A file as a parsed value: bytes, or a document built first.
fn parsed_of(kit: &Kit, source: &Source, to: Option<&str>, given: &PackOptions) -> Result<Parsed> {
    match source {
        Source::Bytes(b) => parse(kit, b),
        Source::Document(doc) => {
            let options = ImportOptions {
                to: to.map(str::to_owned),
                options: given.clone(),
                ..ImportOptions::default()
            };
            let built = kit.import(doc, &options)?;
            parse(kit, &built)
        }
    }
}

/// The built file: the facts of its check, the facts of the build and the bytes. The result is checked first and refused
/// on errors unless `force`.
fn finish(kit: &Kit, bytes: Vec<u8>, mut facts: Value, force: bool) -> Result<Built> {
    match kit.check(&bytes) {
        Ok(report) => {
            if report.errors() > 0 && !force {
                let first = report
                    .findings
                    .iter()
                    .map(|f| format!("{}: {}", f.code, f.message))
                    .next()
                    .unwrap_or_default();
                return Err(BindError::refused(format!(
                    "the built file has {} error(s) and was not returned (use force): {first}",
                    report.errors()
                )));
            }
            facts["errors"] = json!(report.errors());
            facts["warnings"] = json!(report.warnings());
            facts["findings"] = json_of(&report.findings)?;
        }
        Err(e) => {
            if !force {
                return Err(BindError::refused(format!(
                    "the built file does not check and was not returned: {e}"
                )));
            }
            facts["check_failed"] = json!(e.to_string());
        }
    }
    Ok(Built { facts, data: bytes })
}

/// Build the bytes of a file from a document; the result is checked and refused on errors unless `force`.
pub fn build(
    document: &Document,
    template: Option<&Source>,
    to: Option<&str>,
    force: bool,
    options: &PackOptions,
) -> Result<Built> {
    let kit = kit()?;
    let (bytes, notes): (Vec<u8>, Vec<Note>) = match template {
        Some(t) => {
            let parsed = parsed_of(kit, t, to, options)?;
            kit.merge_into_template_with(&parsed, document, options)?
        }
        None => {
            let options = ImportOptions {
                to: to.map(str::to_owned),
                options: options.clone(),
                ..ImportOptions::default()
            };
            kit.import_with_notes(document, &options)?
        }
    };
    finish(kit, bytes.clone(), build_json(&bytes, &notes), force)
}

/// Convert a file, or a document that is built into a file first, to another pack and format. The target is built over a `template` (a file or a document of the
/// target format) or over the defaults of a `model` (with `params`).
pub fn convert(
    document: &Source,
    to_pack: &str,
    to: &str,
    options: &ConvertOptions,
) -> Result<Built> {
    let kit = kit()?;
    let source = parsed_of(kit, document, None, &PackOptions::new())?;
    let params: Params = match options.params.as_ref().filter(|p| !p.is_null()) {
        Some(Value::Object(m)) => m.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        Some(_) => return Err(BindError::request("params must be an object")),
        None => Params::default(),
    };
    let template = match &options.template {
        Some(t) => Some(parsed_of(kit, t, Some(to), &options.options)?),
        None => None,
    };
    let base = match (&template, options.model.as_deref()) {
        (Some(t), None) => ConvertBase::Template(t, &params),
        (None, Some(m)) => ConvertBase::Defaults {
            model: m,
            params: &params,
        },
        _ => {
            return Err(BindError::request(
                "convert needs exactly one of template and model",
            ))
        }
    };
    let (bytes, notes) = kit.convert_with_options(
        &source,
        to_pack,
        to,
        options.rule.as_deref(),
        &base,
        &options.options,
    )?;
    let facts = convert_json(to_pack, to, &bytes, &notes);
    finish(kit, bytes, facts, options.force)
}

/// The generated JSON Schema (draft 2020-12) of the documents that `format` exports, in plain or lossless mode
/// (ADR 0033 WP6). Without `layout` it merges every layout of the format.
pub fn document_schema(
    format: &str,
    lossless: bool,
    pack: Option<&str>,
    layout: Option<&str>,
) -> Result<Value> {
    Ok(kit()?.document_schema(pack, format, lossless, layout)?)
}

/// Check a document against the generated schema of its pack and format (`{valid, pack, format, mode, layout,
/// violations, truncated}`). No message repeats a value of the document.
pub fn validate_document(
    document: &Value,
    lossless: bool,
    pack: Option<&str>,
    format: Option<&str>,
) -> Result<Value> {
    let options = rigpack_codec::doc_schema::ValidateOptions {
        pack: pack.map(str::to_owned),
        format: format.map(str::to_owned),
        lossless,
    };
    Ok(kit()?.validate_document(document, &options)?)
}

/// The dictionary entries of the packs whose key, or identifier field, is `key` (`limit` clamped to 1 to 200,
/// default 50; `pack` restricts to one pack).
pub fn dict_lookup(key: &str, limit: Option<i64>, pack: Option<&str>) -> Result<Value> {
    Ok(lookup::dict_lookup(kit()?, key, limit, pack)?)
}

/// The dictionary entries that match every word of `query`.
pub fn dict_search(query: &str, limit: Option<i64>, pack: Option<&str>) -> Result<Value> {
    Ok(lookup::dict_search(kit()?, query, limit, pack)?)
}

/// The versions of the kit, its schemas and the packs.
pub fn spec_version() -> Result<Value> {
    Ok(lookup::spec_version(kit()?)?)
}

/// What a command key or a hex frame means in `pack`, with the gate verdicts of the product's registered radios.
pub fn command_describe(pack: &str, frame: &str) -> Result<Value> {
    Ok(lookup::command_describe(
        kit()?,
        pack,
        frame,
        &crate::radio::explain_registered,
    )?)
}

fn link_packs() -> Result<Vec<rigpack_proto::LinkPack<'static>>> {
    Ok(kit()?
        .packs()
        .iter()
        .map(|p| rigpack_proto::LinkPack {
            id: p.id(),
            spec: p.spec(),
        })
        .collect())
}

/// The class of each described serial port under the port rules of the packs compiled in.
pub fn classify_ports(ports: &Value) -> Result<Value> {
    Ok(rigpack_proto::classify_ports(&link_packs()?, ports)?)
}

/// The serial settings of the pack `pack`.
pub fn link_settings(pack: &str) -> Result<Value> {
    Ok(rigpack_proto::link_settings(&link_packs()?, pack)?)
}

/// The differences of two files.
pub fn diff(old: &[u8], new: &[u8]) -> Result<Value> {
    let kit = kit()?;
    let (old, new) = (parse(kit, old)?, parse(kit, new)?);
    let report = kit.diff(&old, &new, &DiffOptions::default())?;
    Ok(report.to_json())
}

/// One region of a file: its bytes as hex, or with `decoded` its decoded fields.
pub fn dump(data: &[u8], region: &str, decoded: bool) -> Result<Value> {
    let kit = kit()?;
    let parsed = parse(kit, data)?;
    let views = kit.views(&parsed)?;
    let pack = kit
        .pack(&parsed.detected().pack)
        .ok_or_else(|| BindError::request("the pack of the file is not in this kit"))?;
    Ok(if decoded {
        kit_dump::decoded(&pack.codec(), &views, region)?
    } else {
        dump_json(&find_region(pack.spec(), &views, region)?)
    })
}

/// The regions of a file: key, name, kind, place, parent and offset space of each.
pub fn regions(data: &[u8]) -> Result<Value> {
    let kit = kit()?;
    let parsed = parse(kit, data)?;
    let views = kit.views(&parsed)?;
    let pack = kit
        .pack(&parsed.detected().pack)
        .ok_or_else(|| BindError::request("the pack of the file is not in this kit"))?;
    Ok(regions_json(pack.spec(), &views)?)
}

/// The YAML text of a radio document.
pub fn to_yaml(document: &Document) -> String {
    document_to_yaml(document)
}

/// The radio document of a YAML text (JSON is YAML).
pub fn from_yaml(text: &str) -> Result<Value> {
    Ok(document_from_yaml(text)?)
}

// ---------------------------------------------------------------------------------------------- the edit functions

/// The result of an edit function: its facts (a JSON object; `document` is null when the rules refused the edit) and the
/// bytes of the edited file, which the glue hands over as `data`.
#[derive(Debug, Clone, PartialEq)]
pub struct Edited {
    pub facts: Value,
    pub data: Option<Vec<u8>>,
}

/// The parsed file of a lossless document; `template` is the original file that holds its redacted secrets.
fn document_parsed(kit: &Kit, document: &Document, template: Option<&[u8]>) -> Result<Parsed> {
    Ok(edit_api::parsed_document(kit, document, template)?)
}

fn edited(facts: Value, bytes: Option<Vec<u8>>) -> Edited {
    Edited { facts, data: bytes }
}

/// The lists of a pack.
pub fn channel_lists(pack: &str) -> Result<Value> {
    let lists = edit_api::channel_lists(kit()?, pack)?;
    Ok(json!({"pack": pack, "lists": json_of(&lists)?}))
}

/// The live entries of a list of a lossless document, and its columns.
pub fn channels_get(document: &Document, template: Option<&[u8]>, list: &str) -> Result<Value> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    json_of(&edit_api::channels_get(kit, &parsed, list)?)
}

/// Set fields of an entry of a list, or create it (the input is not changed).
pub fn channels_set(
    document: &Document,
    template: Option<&[u8]>,
    list: &str,
    slot: i64,
    values: &Value,
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let mut r = edit_api::channels_set(kit, &parsed, list, slot, values)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}

/// Delete entries of a list (the input is not changed).
pub fn channels_delete(
    document: &Document,
    template: Option<&[u8]>,
    list: &str,
    slots: &[i64],
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let mut r = edit_api::channels_delete(kit, &parsed, list, slots)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}

/// Add one entry to a list, at the next free place or at `at` (the input is not changed).
pub fn channels_add(
    document: &Document,
    template: Option<&[u8]>,
    list: &str,
    values: &Value,
    at: Option<i64>,
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let mut r = edit_api::channels_add(kit, &parsed, list, values, at)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}

/// Add a copy of a live entry of a list (the input is not changed).
pub fn channels_duplicate(
    document: &Document,
    template: Option<&[u8]>,
    list: &str,
    slot: i64,
    at: Option<i64>,
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let mut r = edit_api::channels_duplicate(kit, &parsed, list, slot, at)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}

/// Move a live entry of a list to another place (the input is not changed).
pub fn channels_move(
    document: &Document,
    template: Option<&[u8]>,
    list: &str,
    slot: i64,
    to: i64,
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let mut r = edit_api::channels_move(kit, &parsed, list, slot, to)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}

/// Change several live entries of a list in one atomic step (the input is not changed). `items` is a JSON list of
/// `{slot, values}`.
pub fn channels_set_many(
    document: &Document,
    template: Option<&[u8]>,
    list: &str,
    items: &Value,
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let items = edit_api::parse_items(items)?;
    let mut r = edit_api::channels_set_many(kit, &parsed, list, &items)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}

/// The settings of a lossless document, or one setting.
pub fn settings_get(
    document: &Document,
    template: Option<&[u8]>,
    setting: Option<&str>,
) -> Result<Value> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    json_of(&edit_api::settings_get(kit, &parsed, setting)?)
}

/// Set a setting (the input is not changed).
pub fn settings_set(
    document: &Document,
    template: Option<&[u8]>,
    setting: &str,
    value: &Value,
) -> Result<Edited> {
    let kit = kit()?;
    let parsed = document_parsed(kit, document, template)?;
    let mut r = edit_api::settings_set(kit, &parsed, setting, value)?;
    let bytes = r.outcome.bytes.take();
    Ok(edited(json_of(&r)?, bytes))
}
