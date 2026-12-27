//! Build a file from the defaults of the spec (ADR 0018), without a template.
//!
//! 1. The template is made from the spec: every region's `fill` byte (a `zero` region stays 0x00), then the constants
//!    of the format's own detect rules (`bytes_at`, and the model code at its `model_code` offset), then the `default`
//!    of every field, or the caller parameter named by its `default_param`, encoded through the walker at every
//!    record instance.
//! 2. The template is parsed, and the document is merged into it exactly as into a real template
//!    ([`Kit::merge_into_template`]). The format's `import` writes the structure bytes and the checksums.
//!
//! Every defaulted field and every filled range is a `defaulted` note. A format builds from defaults only when its
//! spec says `build_from_defaults`. Nothing here is used on a write path to a radio.

use std::collections::BTreeMap;

use serde_json::{Map, Value};

use rigpack_spec::{Error, Region, Result, Spec};

use crate::document::{Document, ExportMode, ExportOptions, ImportOptions};
use crate::format::walker::{from_hex, get_path, set_path, EncodeOptions};
use crate::notes::{code, Note};
use crate::options::{self, PackOptions};
use crate::pack::Kit;
use crate::template::merged_document;

/// The caller parameters of a build from defaults (`default_param` of a field names one).
pub type Params = BTreeMap<String, Value>;

/// A field without a default: the document has to supply it.
struct Need {
    field: String,
    doc_key: String,
    record: String,
    count: Option<usize>,
}

struct Gather<'a> {
    spec: &'a Spec,
    params: &'a Params,
    notes: BTreeMap<String, Note>,
    needs: Vec<Need>,
}

impl Gather<'_> {
    /// The defaults of `record` as a document entry. `count` is the count of the region (for the needs).
    fn entry(
        &mut self,
        record: &str,
        count: Option<usize>,
        out: &mut Map<String, Value>,
    ) -> Result<()> {
        let spec = self.spec;
        for f in spec.record_fields(record) {
            if f.ty == "record" {
                let Some(el) = f.element.as_deref() else {
                    continue;
                };
                let mut m = Map::new();
                self.entry(el, count, &mut m)?;
                match (&f.doc_key, f.count) {
                    (None, None) => out.extend(m),
                    (Some(k), None) if !m.is_empty() => set_path(out, k, Value::Object(m)),
                    (Some(k), Some(n)) if !m.is_empty() => {
                        set_path(out, k, Value::Array(vec![Value::Object(m); n]))
                    }
                    _ => {}
                }
                continue;
            }
            let Some(k) = &f.doc_key else { continue };
            if f.doc_part.is_some() || f.ty == "union" {
                continue;
            }
            let (value, text) = match (&f.default, &f.default_param) {
                (Some(v), _) => (
                    Some(v.clone()),
                    format!("{}: the default of the spec is used", f.key),
                ),
                (None, Some(p)) => {
                    let v = self.params.get(p).ok_or_else(|| {
                        Error::Request(format!(
                            "the parameter {p:?} is not given (default_param of field {})",
                            f.key
                        ))
                    })?;
                    (
                        Some(v.clone()),
                        format!("{}: the parameter {p} is used", f.key),
                    )
                }
                (None, None) => (None, String::new()),
            };
            match value {
                Some(v) => {
                    let note = if f.secret {
                        Note::secret(code::DEFAULTED, &f.key, text)
                    } else {
                        Note::new(code::DEFAULTED, &f.key, Value::Null, v.clone(), text)
                    };
                    self.notes.insert(f.key.clone(), note);
                    set_path(out, k, v);
                }
                None => self.needs.push(Need {
                    field: f.key.clone(),
                    doc_key: k.clone(),
                    record: record.to_owned(),
                    count,
                }),
            }
        }
        Ok(())
    }
}

/// The first key of every field (and sub-record) of `record`, as a document entry of the record has it.
pub(crate) fn record_keys(spec: &Spec, record: &str, out: &mut Vec<String>) {
    for f in spec.record_fields(record) {
        match (&f.element, &f.doc_key) {
            (Some(el), None) if f.ty == "record" => record_keys(spec, el, out),
            (_, Some(k)) => out.push(k.split('.').next().unwrap_or(k).to_owned()),
            _ => {}
        }
    }
}

/// The one top-level section of `doc` whose entries hold every key of `record` (`None`: none, or more than one).
fn section_of<'a>(spec: &Spec, doc: &'a Value, record: &str) -> Option<&'a str> {
    let mut keys = Vec::new();
    record_keys(spec, record, &mut keys);
    if keys.is_empty() {
        return None;
    }
    let mut found = doc.as_object()?.iter().filter(|(_, v)| {
        let entry: Option<&Value> = match v {
            Value::Array(a) => a.first(),
            other => Some(*other),
        };
        entry
            .and_then(Value::as_object)
            .is_some_and(|o| keys.iter().all(|k| o.contains_key(k)))
    });
    let first = found.next()?;
    found.next().is_none().then_some(first.0.as_str())
}

/// Does `doc` give the value of `need` in every instance of its record?
fn supplied(spec: &Spec, template: &Value, doc: &Value, need: &Need) -> bool {
    let Some(sec) = section_of(spec, template, &need.record) else {
        return false;
    };
    let has = |e: &Value| get_path(e, &need.doc_key).is_some();
    match (doc.get(sec), need.count) {
        (Some(e @ Value::Object(_)), None) => has(e),
        (Some(Value::Array(a)), Some(n)) => a.len() >= n && a.iter().all(has),
        _ => false,
    }
}

/// Do the `unknown_hex` entries of `doc` cover the bytes `start..end`?
fn covered(doc: &Value, start: usize, end: usize) -> bool {
    let mut ranges: Vec<(usize, usize)> = doc
        .get("unknown_hex")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|e| {
                    let o = usize::try_from(e.get("offset")?.as_u64()?).ok()?;
                    Some((o, o + usize::try_from(e.get("length")?.as_u64()?).ok()?))
                })
                .collect()
        })
        .unwrap_or_default();
    ranges.sort_unstable();
    let mut at = start;
    for (a, b) in ranges {
        if a <= at && b > at {
            at = b;
        }
    }
    at >= end
}

/// The constants of the detect rules of `format`, written at `base`.
fn write_constants(
    spec: &Spec,
    format: &str,
    model: &str,
    buf: &mut [u8],
    base: usize,
) -> Result<()> {
    let rules = spec
        .format(format)
        .and_then(|d| d.detect.as_ref())
        .and_then(|d| d.get("rules"))
        .and_then(Value::as_array);
    for r in rules.into_iter().flatten() {
        let off = r.get("offset").and_then(Value::as_u64).unwrap_or(0) as usize;
        let bytes: Vec<u8> = match r.get("kind").and_then(Value::as_str) {
            Some("bytes_at") => r
                .get("hex")
                .and_then(Value::as_str)
                .and_then(from_hex)
                .unwrap_or_default(),
            Some("model_code") => {
                let size = r.get("size").and_then(Value::as_u64).unwrap_or(0) as usize;
                if model.len() != size {
                    return Err(Error::Request(format!(
                        "model {model:?} is not {size} bytes (the model code of {format})"
                    )));
                }
                model.as_bytes().to_vec()
            }
            _ => continue,
        };
        let at = if r.get("from_end").and_then(Value::as_bool) == Some(true) {
            buf.len().saturating_sub(base + off + bytes.len())
        } else {
            base + off
        };
        buf.get_mut(at..at + bytes.len())
            .ok_or_else(|| {
                Error::Spec(format!(
                    "{format}: detect rule {} lies outside the file",
                    r["key"]
                ))
            })?
            .copy_from_slice(&bytes);
    }
    Ok(())
}

/// The regions that make up the file: `(format, base)` of the format itself and of the format it embeds.
pub(crate) fn parts<'a>(
    spec: &'a Spec,
    format: &'a str,
    layout: &'a str,
) -> Vec<(&'a str, usize, Option<&'a Region>)> {
    let mut v = vec![(format, 0, None)];
    if let Some((e, r)) = spec.embedded_slot(format, layout) {
        v.push((e, r.offset, Some(r)));
    }
    v
}

impl Kit {
    /// Build a file of `format` of `pack` for `model` from the defaults of the spec, with `doc` merged over them (see
    /// the module docs). Refused, with no bytes and an error that names the cause: a format that does not declare
    /// `build_from_defaults`, a model without a layout, a `default_param` the caller did not give, a field without a
    /// default that the document does not supply, an unused or unknown region without a `fill` that nothing supplies.
    pub fn build_from_defaults(
        &self,
        pack: &str,
        format: &str,
        model: &str,
        params: &Params,
        doc: &Document,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        self.build_from_defaults_with(pack, format, model, params, doc, &PackOptions::new())
    }

    /// [`Kit::build_from_defaults`] with pack options (ADR 0047).
    pub fn build_from_defaults_with(
        &self,
        pack: &str,
        format: &str,
        model: &str,
        params: &Params,
        doc: &Document,
        given: &PackOptions,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        let p = self
            .pack(pack)
            .ok_or_else(|| Error::Request(format!("no pack {pack:?} in this kit")))?;
        let import = ImportOptions {
            options: options::resolve(p.id(), p.options(), given)?,
            ..ImportOptions::default()
        };
        let spec = p.spec();
        let def = spec
            .format(format)
            .ok_or_else(|| Error::Request(format!("pack {pack} has no format {format}")))?;
        if !def.build_from_defaults {
            return Err(Error::Request(format!(
                "format {format} of pack {pack} does not declare build_from_defaults"
            )));
        }
        let f = p
            .formats()
            .iter()
            .copied()
            .find(|f| f.key() == format)
            .ok_or_else(|| Error::Request(format!("pack {pack} has no format {format}")))?;
        let layout = def
            .layouts
            .iter()
            .find(|l| l.models.iter().any(|m| m == model))
            .ok_or_else(|| {
                Error::Request(format!("model {model:?} has no layout in format {format}"))
            })?;
        let codec = p.codec();
        let mut buf = vec![0u8; layout.size];
        let mut gather = Gather {
            spec,
            params,
            notes: BTreeMap::new(),
            needs: Vec::new(),
        };
        let parts = parts(spec, format, &layout.name);
        // 1. the fill bytes
        for &(fmt, base, _) in &parts {
            for r in spec.regions_of(fmt, &layout.name) {
                if parts
                    .iter()
                    .any(|(_, _, s)| s.is_some_and(|s| s.key == r.key))
                {
                    continue;
                }
                let at = base + r.offset;
                if let Some((b, text)) = spec.region_fill(&r.key) {
                    buf[at..at + r.size].fill(b);
                    gather.notes.insert(
                        r.key.clone(),
                        Note::new(
                            code::DEFAULTED,
                            &r.key,
                            Value::Null,
                            Value::String(text.to_owned()),
                            format!("{}: filled with {text}", r.key),
                        ),
                    );
                } else if matches!(r.kind.as_str(), "unused" | "unknown")
                    && r.record.is_none()
                    && r.copy_of.is_none()
                    && !covered(doc, at, at + r.size)
                {
                    return Err(Error::Spec(format!(
                        "region {} ({}) has no fill and nothing supplies its bytes",
                        r.key, r.kind
                    )));
                }
            }
        }
        // 2. the constants of the detect rules
        for &(fmt, base, _) in &parts {
            write_constants(spec, fmt, model, &mut buf, base)?;
        }
        // 3. the defaults of the fields at every record instance
        for &(fmt, base, _) in &parts {
            for r in spec.regions_of(fmt, &layout.name) {
                let (Some(rec), None) = (r.record.as_deref(), r.copy_of.as_deref()) else {
                    continue;
                };
                let size = spec.record(rec).map_or(0, |x| x.size);
                let mut entry = Map::new();
                gather.entry(rec, r.count, &mut entry)?;
                let entry = Value::Object(entry);
                for i in 0..r.count.unwrap_or(1) {
                    codec.encode_record(
                        rec,
                        &entry,
                        &mut buf,
                        base + r.offset + i * size,
                        EncodeOptions::KEEP,
                    )?;
                }
            }
        }
        // 4. the template, and the document merged into it
        let d = f.detect(&buf).ok_or_else(|| {
            Error::Spec(format!(
                "the template built from the defaults is not a {format} file"
            ))
        })?;
        let template = f.parse(d, &buf)?;
        let tdoc = template.export(ExportOptions {
            mode: ExportMode::Lossless,
        })?;
        let mut seen = Vec::new();
        for n in &gather.needs {
            if !seen.contains(&n.field) && !supplied(spec, &tdoc, doc, n) {
                return Err(Error::Request(format!(
                    "field {} has no default and the document does not supply it",
                    n.field
                )));
            }
            seen.push(n.field.clone());
        }
        let merged = merged_document(spec, &template, doc)?;
        let (bytes, built) = f.import_with_notes(&merged, &import, None)?;
        let mut notes: Vec<Note> = gather.notes.into_values().collect();
        // a value that the defaults put into the template is not a value of the caller's document: a `rewritten` note
        // is kept only for a path that the document holds
        notes.extend(built.into_iter().filter(|n| {
            n.code != code::REWRITTEN || n.path.split('.').try_fold(doc, |v, k| v.get(k)).is_some()
        }));
        Ok((bytes, notes))
    }
}

#[cfg(test)]
#[path = "defaults_tests.rs"]
mod tests;
