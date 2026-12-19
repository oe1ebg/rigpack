//! The file functions of the binding (SPEC R12): bytes in, documents and results as plain data out.
//!
//! Each function converts its arguments, calls the operation of the kit that the product compiled (`Kit`) and converts the
//! result. There is no second implementation of any operation here, and nothing is loaded at run time: the kit comes
//! from the product's static `Product` (SAFETY invariant 8). The contract is `spec/dictionary/binding_api.json`.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::OnceLock;

use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyDict};
use rigpack_cli::Product;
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
use serde_json::{json, Value};

use crate::convert::{bytes_of, from_py, is_bytes_like, to_py};
use crate::errors::{internal, refused, request, run};

type Obj<'py> = Bound<'py, PyAny>;

static PRODUCT: OnceLock<&'static Product> = OnceLock::new();
/// The product's kit with `os.urandom` as the seed source of a kit that has none (ADR 0033 WP5).
static KIT: OnceLock<Kit> = OnceLock::new();

/// Give the binding its product, once. A second, different product is refused.
pub fn set_product(product: &'static Product) -> Result<(), String> {
    let set = PRODUCT.get_or_init(|| product);
    KIT.get_or_init(|| {
        product
            .kit
            .with_default_seed_source(&crate::seed::URANDOM_SEEDS)
    });
    if std::ptr::eq(*set, product) {
        Ok(())
    } else {
        Err("the binding already serves another product".into())
    }
}

/// The product of the binding.
pub fn product(py: Python<'_>) -> PyResult<&'static Product> {
    PRODUCT
        .get()
        .copied()
        .ok_or_else(|| internal(py, "the module was not initialised with a product"))
}

fn kit(py: Python<'_>) -> PyResult<&'static Kit> {
    product(py)?;
    KIT.get()
        .ok_or_else(|| internal(py, "the module was not initialised with a product"))
}

/// Run `f`; a panic of the binding or of the code below it becomes an `internal` error and does not abort the
/// interpreter.
pub fn guard<T>(py: Python<'_>, f: impl FnOnce() -> PyResult<T>) -> PyResult<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(payload) => {
            let text = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "a panic".into());
            Err(internal(py, format!("the binding failed: {text}")))
        }
    }
}

fn plain<'py>(py: Python<'py>, v: &Value) -> PyResult<Obj<'py>> {
    to_py(py, v)
}

fn json_of<T: serde::Serialize>(py: Python<'_>, v: &T) -> PyResult<Value> {
    serde_json::to_value(v).map_err(|e| crate::errors::from_core(py, &e.into()))
}

fn parse(py: Python<'_>, kit: &Kit, data: &Obj<'_>) -> PyResult<Parsed> {
    let bytes = bytes_of(data, "data")?;
    run(py, kit.parse(&bytes))
}

/// The format of `data` (by content).
#[pyfunction]
#[pyo3(signature = (data))]
pub fn detect<'py>(py: Python<'py>, data: &Obj<'py>) -> PyResult<Obj<'py>> {
    guard(py, || {
        let bytes = bytes_of(data, "data")?;
        let (_, _, d) = run(py, kit(py)?.detect(&bytes))?;
        plain(py, &json_of(py, &d)?)
    })
}

/// The findings of the check rules for `data`. With `strict` every finding counts as an error: `ok` is then true only
/// when there is no finding at all.
#[pyfunction]
#[pyo3(signature = (data, *, strict=false))]
pub fn check<'py>(py: Python<'py>, data: &Obj<'py>, strict: bool) -> PyResult<Obj<'py>> {
    guard(py, || {
        let bytes = bytes_of(data, "data")?;
        let report = run(py, kit(py)?.check(&bytes))?;
        let mut v = json_of(py, &report)?;
        if strict {
            v["ok"] = json!(report.findings.is_empty());
        }
        plain(py, &v)
    })
}

/// The facts of a file.
#[pyfunction]
#[pyo3(signature = (data))]
pub fn info<'py>(py: Python<'py>, data: &Obj<'py>) -> PyResult<Obj<'py>> {
    guard(py, || {
        let parsed = parse(py, kit(py)?, data)?;
        plain(py, &run(py, parsed.info())?)
    })
}

/// The radio document of a file; `lossless` keeps every byte the document can express.
#[pyfunction]
#[pyo3(signature = (data, *, lossless=false, options=None))]
pub fn export<'py>(
    py: Python<'py>,
    data: &Obj<'py>,
    lossless: bool,
    options: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let options = pack_options(options)?;
        let parsed = parse(py, kit, data)?;
        let mode = if lossless {
            ExportMode::Lossless
        } else {
            ExportMode::Plain
        };
        plain(
            py,
            &run(py, kit.export(&parsed, ExportOptions { mode }, &options))?,
        )
    })
}

/// The `options` argument: a mapping of pack option names to string values (ADR 0047).
fn pack_options(arg: Option<&Obj<'_>>) -> PyResult<PackOptions> {
    let Some(arg) = arg.filter(|a| !a.is_none()) else {
        return Ok(PackOptions::new());
    };
    let Value::Object(map) = from_py(arg, "options")? else {
        return Err(type_error(arg, "options", "a mapping of names to strings"));
    };
    map.into_iter()
        .map(|(name, value)| match value {
            Value::String(v) => Ok((name, v)),
            _ => Err(pyo3::exceptions::PyTypeError::new_err(format!(
                "options: the value of {name:?} is not a string"
            ))),
        })
        .collect()
}

/// The generated JSON Schema (draft 2020-12) of the documents that `format` exports, in plain or lossless mode
/// (ADR 0033 WP6). Without `layout` it merges every layout of the format.
#[pyfunction]
#[pyo3(signature = (format, *, lossless=false, pack=None, layout=None))]
pub fn document_schema<'py>(
    py: Python<'py>,
    format: &str,
    lossless: bool,
    pack: Option<&str>,
    layout: Option<&str>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let schema = run(py, kit(py)?.document_schema(pack, format, lossless, layout))?;
        plain(py, &schema)
    })
}

/// Check a document against the generated schema of its pack and format: `{valid, pack, format, mode, layout,
/// violations, truncated}`. No message repeats a value of the document.
#[pyfunction]
#[pyo3(signature = (document, *, lossless=false, pack=None, format=None))]
pub fn validate_document<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    lossless: bool,
    pack: Option<&str>,
    format: Option<&str>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let doc = self::document(document, "document")?;
        let options = rigpack_codec::doc_schema::ValidateOptions {
            pack: pack.map(str::to_owned),
            format: format.map(str::to_owned),
            lossless,
        };
        let r = run(py, kit(py)?.validate_document(&doc, &options))?;
        plain(py, &r)
    })
}

/// The document argument: a dict (any JSON value is accepted here; the kit refuses what is not a document).
fn document(arg: &Obj<'_>, what: &str) -> PyResult<Document> {
    from_py(arg, what)
}

/// A `TypeError` for an argument of the wrong type.
fn type_error(arg: &Obj<'_>, what: &str, want: &str) -> PyErr {
    let kind = arg
        .get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_default();
    pyo3::exceptions::PyTypeError::new_err(format!("{what}: expected {want}, got {kind}"))
}

/// A file as a parsed value: bytes, or a document built first.
fn parsed_of(
    py: Python<'_>,
    kit: &Kit,
    arg: &Obj<'_>,
    to: Option<&str>,
    given: &PackOptions,
) -> PyResult<Parsed> {
    if is_bytes_like(arg) {
        return run(py, kit.parse(&bytes_of(arg, "template")?));
    }
    if !arg.is_instance_of::<PyDict>() {
        return Err(type_error(arg, "template", "bytes or a document"));
    }
    let doc = document(arg, "template")?;
    let options = ImportOptions {
        to: to.map(str::to_owned),
        options: given.clone(),
        ..ImportOptions::default()
    };
    let built = run(py, kit.import(&doc, &options))?;
    run(py, kit.parse(&built))
}

/// The built file: the facts of its check, the facts of the build and the bytes under `data`. The result is checked
/// first and refused on errors unless `force`.
fn finish<'py>(
    py: Python<'py>,
    kit: &Kit,
    bytes: Vec<u8>,
    mut facts: Value,
    force: bool,
) -> PyResult<Obj<'py>> {
    match kit.check(&bytes) {
        Ok(report) => {
            if report.errors() > 0 && !force {
                let first = report
                    .findings
                    .iter()
                    .map(|f| format!("{}: {}", f.code, f.message))
                    .next()
                    .unwrap_or_default();
                return Err(refused(
                    py,
                    format!(
                        "the built file has {} error(s) and was not returned (use force=True): {first}",
                        report.errors()
                    ),
                ));
            }
            facts["errors"] = json!(report.errors());
            facts["warnings"] = json!(report.warnings());
            facts["findings"] = json_of(py, &report.findings)?;
        }
        Err(e) => {
            if !force {
                return Err(refused(
                    py,
                    format!("the built file does not check and was not returned: {e}"),
                ));
            }
            facts["check_failed"] = json!(e.to_string());
        }
    }
    let out = to_py(py, &facts)?;
    out.cast::<PyDict>()?
        .set_item("data", PyBytes::new(py, &bytes))?;
    Ok(out)
}

/// Build the bytes of a file from a document; the result is checked and refused on errors unless `force`.
#[pyfunction]
#[pyo3(signature = (document, template=None, to=None, *, force=false, options=None))]
pub fn build<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    template: Option<&Obj<'py>>,
    to: Option<&str>,
    force: bool,
    options: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let given = pack_options(options)?;
        let doc = self::document(document, "document")?;
        let (bytes, notes): (Vec<u8>, Vec<Note>) = match template.filter(|t| !t.is_none()) {
            Some(t) => {
                let parsed = parsed_of(py, kit, t, to, &given)?;
                run(py, kit.merge_into_template_with(&parsed, &doc, &given))?
            }
            None => {
                let options = ImportOptions {
                    to: to.map(str::to_owned),
                    options: given.clone(),
                    ..ImportOptions::default()
                };
                (run(py, kit.import(&doc, &options))?, Vec::new())
            }
        };
        let facts = build_json(&bytes, &notes);
        finish(py, kit, bytes, facts, force)
    })
}

/// The source of a conversion: a file (bytes), or a document that is built into a file first.
fn source_of(py: Python<'_>, kit: &Kit, arg: &Obj<'_>) -> PyResult<Parsed> {
    if is_bytes_like(arg) {
        return run(py, kit.parse(&bytes_of(arg, "document")?));
    }
    if !arg.is_instance_of::<PyDict>() {
        return Err(type_error(arg, "document", "bytes or a document"));
    }
    let doc = document(arg, "document")?;
    let built = run(py, kit.import(&doc, &ImportOptions::default()))?;
    run(py, kit.parse(&built))
}

/// Convert a document (or a file) to another pack and format. The target is built over a `template` (a file or a
/// document of the target format) or over the defaults of a `model` (with `params`).
#[pyfunction]
#[pyo3(signature = (document, to_pack, to, *, template=None, model=None, params=None, force=false))]
#[allow(clippy::too_many_arguments)]
pub fn convert<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    to_pack: &str,
    to: &str,
    template: Option<&Obj<'py>>,
    model: Option<&str>,
    params: Option<&Obj<'py>>,
    force: bool,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let source = source_of(py, kit, document)?;
        let params: Params = match params.filter(|p| !p.is_none()) {
            Some(p) => match from_py(p, "params")? {
                Value::Object(m) => m.into_iter().collect(),
                _ => return Err(request(py, "params must be a dict")),
            },
            None => Params::default(),
        };
        let template = match template.filter(|t| !t.is_none()) {
            Some(t) => Some(parsed_of(py, kit, t, Some(to), &PackOptions::new())?),
            None => None,
        };
        let base = match (&template, model) {
            (Some(t), None) => ConvertBase::Template(t, &params),
            (None, Some(m)) => ConvertBase::Defaults {
                model: m,
                params: &params,
            },
            _ => {
                return Err(request(
                    py,
                    "convert needs exactly one of template and model",
                ))
            }
        };
        let (bytes, notes) = run(py, kit.convert(&source, to_pack, to, &base))?;
        let facts = convert_json(to_pack, to, &bytes, &notes);
        finish(py, kit, bytes, facts, force)
    })
}

/// The dictionary entries of the packs whose key, or identifier field, is `key` (case-insensitive).
#[pyfunction]
#[pyo3(signature = (key, *, limit=None, pack=None))]
pub fn dict_lookup<'py>(
    py: Python<'py>,
    key: &str,
    limit: Option<i64>,
    pack: Option<&str>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let r = run(py, lookup::dict_lookup(kit(py)?, key, limit, pack))?;
        plain(py, &r)
    })
}

/// The dictionary entries that match every word of `query`.
#[pyfunction]
#[pyo3(signature = (query, *, limit=None, pack=None))]
pub fn dict_search<'py>(
    py: Python<'py>,
    query: &str,
    limit: Option<i64>,
    pack: Option<&str>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let r = run(py, lookup::dict_search(kit(py)?, query, limit, pack))?;
        plain(py, &r)
    })
}

/// The versions of the kit, its schemas and the packs.
#[pyfunction]
#[pyo3(signature = ())]
pub fn spec_version(py: Python<'_>) -> PyResult<Obj<'_>> {
    guard(py, || plain(py, &run(py, lookup::spec_version(kit(py)?))?))
}

/// What a command key or a hex frame means in `pack`, with the verdicts of the read and the write gate of the
/// product's radio entry for the pack (the shared glue of rigpack-io, empty session).
#[pyfunction]
#[pyo3(signature = (pack, frame))]
pub fn command_describe<'py>(py: Python<'py>, pack: &str, frame: &str) -> PyResult<Obj<'py>> {
    guard(py, || {
        let radios = product(py)?.radios;
        let explain = |id: &str, bytes: &[u8]| {
            radios
                .iter()
                .find(|r| r.id() == id)
                .map(|r| r.describe(bytes))
        };
        let r = run(
            py,
            lookup::command_describe(kit(py)?, pack, frame, &explain),
        )?;
        plain(py, &r)
    })
}

/// The class of each described serial port (a list of dicts with `name` and the optional `kind`, `usb_vendor`,
/// `usb_product`, `description`) under the port rules of the packs.
#[pyfunction]
#[pyo3(signature = (ports))]
pub fn classify_ports<'py>(py: Python<'py>, ports: &Obj<'py>) -> PyResult<Obj<'py>> {
    guard(py, || {
        let ports = from_py(ports, "ports")?;
        let r = run(py, rigpack_cli::classify_ports(kit(py)?, &ports))?;
        plain(py, &r)
    })
}

/// The serial settings of the pack `pack`.
#[pyfunction]
#[pyo3(signature = (pack))]
pub fn link_settings<'py>(py: Python<'py>, pack: &str) -> PyResult<Obj<'py>> {
    guard(py, || {
        let r = run(py, rigpack_cli::link_settings(kit(py)?, pack))?;
        plain(py, &r)
    })
}

/// The differences of two files.
#[pyfunction]
#[pyo3(signature = (old, new))]
pub fn diff<'py>(py: Python<'py>, old: &Obj<'py>, new: &Obj<'py>) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let (old, new) = (parse(py, kit, old)?, parse(py, kit, new)?);
        let report = run(py, kit.diff(&old, &new, &DiffOptions::default()))?;
        plain(py, &report.to_json())
    })
}

/// One region of a file: its bytes as hex, or with `decoded` its decoded fields.
#[pyfunction]
#[pyo3(signature = (data, region, *, decoded=false))]
pub fn dump<'py>(
    py: Python<'py>,
    data: &Obj<'py>,
    region: &str,
    decoded: bool,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = parse(py, kit, data)?;
        let views = run(py, kit.views(&parsed))?;
        let pack = kit
            .pack(&parsed.detected().pack)
            .ok_or_else(|| request(py, "the pack of the file is not in this kit"))?;
        let v = if decoded {
            run(py, kit_dump::decoded(&pack.codec(), &views, region))?
        } else {
            dump_json(&run(py, find_region(pack.spec(), &views, region))?)
        };
        plain(py, &v)
    })
}

/// The regions of a file: key, name, kind, place, parent and offset space of each.
#[pyfunction]
#[pyo3(signature = (data))]
pub fn regions<'py>(py: Python<'py>, data: &Obj<'py>) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = parse(py, kit, data)?;
        let views = run(py, kit.views(&parsed))?;
        let pack = kit
            .pack(&parsed.detected().pack)
            .ok_or_else(|| request(py, "the pack of the file is not in this kit"))?;
        plain(py, &run(py, regions_json(pack.spec(), &views))?)
    })
}

/// The YAML text of a radio document.
#[pyfunction]
#[pyo3(name = "document_to_yaml", signature = (document))]
pub fn document_to_yaml_text(py: Python<'_>, document: &Obj<'_>) -> PyResult<String> {
    guard(py, || {
        Ok(document_to_yaml(&self::document(document, "document")?))
    })
}

/// The radio document of a YAML text (JSON is YAML).
#[pyfunction]
#[pyo3(name = "document_from_yaml", signature = (text))]
pub fn document_from_yaml_text<'py>(py: Python<'py>, text: &str) -> PyResult<Obj<'py>> {
    guard(py, || plain(py, &run(py, document_from_yaml(text))?))
}

// ---------------------------------------------------------------------------------------------- the edit functions

/// The parsed file of a lossless document; `template` is the original file (bytes) that holds its redacted secrets.
fn document_parsed(
    py: Python<'_>,
    kit: &Kit,
    document: &Obj<'_>,
    template: Option<&Obj<'_>>,
) -> PyResult<Parsed> {
    let doc = self::document(document, "document")?;
    let template = match template.filter(|t| !t.is_none()) {
        Some(t) => Some(bytes_of(t, "template")?),
        None => None,
    };
    run(
        py,
        edit_api::parsed_document(kit, &doc, template.as_deref()),
    )
}

/// The facts of an edit result as a dict; the edited file is added as bytes under `data` when the edit was applied.
fn edited<'py>(py: Python<'py>, facts: Value, bytes: Option<Vec<u8>>) -> PyResult<Obj<'py>> {
    let out = to_py(py, &facts)?;
    if let Some(b) = bytes {
        out.cast::<PyDict>()?
            .set_item("data", PyBytes::new(py, &b))?;
    }
    Ok(out)
}

/// The lists of a pack.
#[pyfunction]
#[pyo3(signature = (pack))]
pub fn channel_lists<'py>(py: Python<'py>, pack: &str) -> PyResult<Obj<'py>> {
    guard(py, || {
        let lists = run(py, edit_api::channel_lists(kit(py)?, pack))?;
        plain(py, &json!({"pack": pack, "lists": json_of(py, &lists)?}))
    })
}

/// The live entries of a list of a lossless document, and its columns.
#[pyfunction]
#[pyo3(signature = (document, list, *, template=None))]
pub fn channels_get<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let r = run(py, edit_api::channels_get(kit, &parsed, list))?;
        plain(py, &json_of(py, &r)?)
    })
}

/// Set fields of an entry of a list, or create it (the input is not changed).
#[pyfunction]
#[pyo3(signature = (document, list, slot, values, *, template=None))]
pub fn channels_set<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    slot: i64,
    values: &Obj<'py>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let values = from_py(values, "values")?;
        let mut r = run(
            py,
            edit_api::channels_set(kit, &parsed, list, slot, &values),
        )?;
        let bytes = r.outcome.bytes.take();
        edited(py, json_of(py, &r)?, bytes)
    })
}

/// Delete entries of a list (the input is not changed).
#[pyfunction]
#[pyo3(signature = (document, list, slots, *, template=None))]
pub fn channels_delete<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    slots: Vec<i64>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let mut r = run(py, edit_api::channels_delete(kit, &parsed, list, &slots))?;
        let bytes = r.outcome.bytes.take();
        // the applied dependency effects of the referrers that the delete cleared (not in the CLI and MCP result)
        let mut facts = json_of(py, &r)?;
        facts["effects"] = json_of(py, &r.effects)?;
        edited(py, facts, bytes)
    })
}

/// Add one entry to a list, at the next free place or at `at` (the input is not changed).
#[pyfunction]
#[pyo3(signature = (document, list, values, *, at=None, template=None))]
pub fn channels_add<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    values: &Obj<'py>,
    at: Option<i64>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let values = from_py(values, "values")?;
        let mut r = run(py, edit_api::channels_add(kit, &parsed, list, &values, at))?;
        let bytes = r.outcome.bytes.take();
        edited(py, json_of(py, &r)?, bytes)
    })
}

/// Add a copy of a live entry of a list (the input is not changed).
#[pyfunction]
#[pyo3(signature = (document, list, slot, *, at=None, template=None))]
pub fn channels_duplicate<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    slot: i64,
    at: Option<i64>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let mut r = run(
            py,
            edit_api::channels_duplicate(kit, &parsed, list, slot, at),
        )?;
        let bytes = r.outcome.bytes.take();
        edited(py, json_of(py, &r)?, bytes)
    })
}

/// Move a live entry of a list to another place (the input is not changed).
#[pyfunction]
#[pyo3(signature = (document, list, slot, to, *, template=None))]
pub fn channels_move<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    slot: i64,
    to: i64,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let mut r = run(py, edit_api::channels_move(kit, &parsed, list, slot, to))?;
        let bytes = r.outcome.bytes.take();
        edited(py, json_of(py, &r)?, bytes)
    })
}

/// Change several live entries of a list in one atomic step (the input is not changed). `items` is a list of
/// `{"slot": int, "values": dict}`.
#[pyfunction]
#[pyo3(signature = (document, list, items, *, template=None))]
pub fn channels_set_many<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    list: &str,
    items: &Obj<'py>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let items = run(py, edit_api::parse_items(&from_py(items, "items")?))?;
        let mut r = run(py, edit_api::channels_set_many(kit, &parsed, list, &items))?;
        let bytes = r.outcome.bytes.take();
        edited(py, json_of(py, &r)?, bytes)
    })
}

/// The settings of a lossless document, or one setting.
#[pyfunction]
#[pyo3(signature = (document, setting=None, *, template=None))]
pub fn settings_get<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    setting: Option<&str>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let r = run(py, edit_api::settings_get(kit, &parsed, setting))?;
        plain(py, &json_of(py, &r)?)
    })
}

/// Set a setting (the input is not changed).
#[pyfunction]
#[pyo3(signature = (document, setting, value, *, template=None))]
pub fn settings_set<'py>(
    py: Python<'py>,
    document: &Obj<'py>,
    setting: &str,
    value: &Obj<'py>,
    template: Option<&Obj<'py>>,
) -> PyResult<Obj<'py>> {
    guard(py, || {
        let kit = kit(py)?;
        let parsed = document_parsed(py, kit, document, template)?;
        let value = from_py(value, "value")?;
        let mut r = run(py, edit_api::settings_set(kit, &parsed, setting, &value))?;
        let bytes = r.outcome.bytes.take();
        edited(py, json_of(py, &r)?, bytes)
    })
}
