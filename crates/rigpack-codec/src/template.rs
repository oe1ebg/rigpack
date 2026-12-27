//! Merge a document into a template (ADR 0018): the template is a parsed file, the document wins over its bytes.
//!
//! The merge is made on documents: the lossless export of the template is the base, the values of the document are
//! laid over it and the format's own `import` writes the bytes, so the structure bytes and the checksums are
//! recomputed by the format. A value that the document holds is never replaced by one of the template; a value it
//! lacks keeps the template's. Lists of objects are merged entry by entry (by position), lists of plain values are
//! replaced, and an entry of `unknown_hex` replaces every template entry whose bytes it overlaps.
//!
//! Nothing here is used on a write path to a radio (docs/SAFETY.md): a write sends a changed block of a full backup,
//! never a built default.

use serde_json::Value;

use rigpack_spec::{Error, Result, Spec};

use crate::document::{Document, ExportMode, ExportOptions, ImportOptions, Parsed};
use crate::names;
use crate::notes::Note;
use crate::options::{self, PackOptions};
use crate::pack::Kit;
use crate::secrets::{self, SecretsSource};

/// Lay `over` on `base`: objects key by key, lists of objects entry by entry, anything else replaced. `unknown_hex`
/// merges by byte range.
pub(crate) fn merge_value(base: &mut Value, over: &Value) {
    match (base, over) {
        (Value::Object(b), Value::Object(o)) => {
            for (k, v) in o {
                match b.get_mut(k) {
                    Some(Value::Array(bl)) if k == "unknown_hex" => {
                        if let Value::Array(ol) = v {
                            merge_unknown(bl, ol);
                        } else {
                            b.insert(k.clone(), v.clone());
                        }
                    }
                    Some(slot) => merge_value(slot, v),
                    None => {
                        b.insert(k.clone(), v.clone());
                    }
                }
            }
        }
        (Value::Array(b), Value::Array(o)) if is_object_list(b) && is_object_list(o) => {
            for (i, v) in o.iter().enumerate() {
                match b.get_mut(i) {
                    Some(slot) => merge_value(slot, v),
                    None => b.push(v.clone()),
                }
            }
        }
        (slot, v) => *slot = v.clone(),
    }
}

fn is_object_list(a: &[Value]) -> bool {
    !a.is_empty() && a.iter().all(Value::is_object)
}

fn range_of(e: &Value) -> Option<(u64, u64)> {
    let off = e.get("offset")?.as_u64()?;
    Some((off, off + e.get("length")?.as_u64()?))
}

/// The entries of `over` win; the entries of `base` that none of them overlaps stay. The result is ordered by offset.
fn merge_unknown(base: &mut Vec<Value>, over: &[Value]) {
    let ranges: Vec<(u64, u64)> = over.iter().filter_map(range_of).collect();
    base.retain(|e| match range_of(e) {
        Some((a, b)) => !ranges.iter().any(|&(x, y)| a < y && x < b),
        None => true,
    });
    base.extend(over.iter().cloned());
    base.sort_by_key(|e| e.get("offset").and_then(Value::as_u64).unwrap_or(0));
}

/// The model code of a document: the `model_code` of the first section that has one.
fn document_model(doc: &Value) -> Option<&str> {
    doc.as_object()?
        .values()
        .find_map(|s| s.get("model_code")?.as_str())
}

fn mismatch(what: &str, doc: impl std::fmt::Display, template: impl std::fmt::Display) -> Error {
    Error::Request(format!(
        "the document and the template differ in {what}: the document has {doc}, the template {template}"
    ))
}

/// Refuse a document that is not for the template's model, image size or layout variant.
fn check_same(template: &Parsed, doc: &Value) -> Result<()> {
    let d = template.detected();
    if let Some(l) = doc.get("layout").and_then(Value::as_str) {
        if l != d.layout {
            return Err(mismatch("layout variant", l, &d.layout));
        }
    }
    if let (Some(m), Some(t)) = (document_model(doc), d.model.as_deref()) {
        if m != t {
            return Err(mismatch("model", m, t));
        }
    }
    if let Some(n) = doc.pointer("/source/file/size").and_then(Value::as_u64) {
        if n != template.bytes().len() as u64 {
            return Err(mismatch("image size", n, template.bytes().len()));
        }
    }
    Ok(())
}

/// The merged document of a template and a document, with the secrets of the template put back.
pub(crate) fn merged_document(spec: &Spec, template: &Parsed, doc: &Document) -> Result<Value> {
    check_same(template, doc)?;
    let mut merged = template.export(ExportOptions {
        mode: ExportMode::Lossless,
    })?;
    // a reference by name is a stored value in the base, so that the document's form (an index, a name or both) wins
    names::resolve(spec, &mut merged)?;
    merge_value(&mut merged, doc);
    // a file-only attribute table of the document replaces the template's: its entries are not merged by position
    for a in spec
        .attributes
        .iter()
        .filter(|a| a.format == template.detected().format)
    {
        if let (Some(v), Some(m)) = (doc.get(&a.doc_key), merged.as_object_mut()) {
            m.insert(a.doc_key.clone(), v.clone());
        }
    }
    secrets::fill(&mut merged, &SecretsSource::Original(template.secrets()))?;
    Ok(merged)
}

impl Kit {
    /// Merge `doc` into `template`: the document's values win over the template's bytes, a key that the document
    /// lacks keeps the template's. The format's `import` recomputes the structure bytes and the checksums. A
    /// document of another model, image size or layout variant is refused (an error naming both values, no bytes).
    /// Returns the built bytes and the notes of the format (none for a format without notes, ADR 0050).
    pub fn merge_into_template(
        &self,
        template: &Parsed,
        doc: &Document,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        self.merge_into_template_with(template, doc, &PackOptions::new())
    }

    /// [`Kit::merge_into_template`] with pack options (ADR 0047).
    pub fn merge_into_template_with(
        &self,
        template: &Parsed,
        doc: &Document,
        given: &PackOptions,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        let (p, f) = self.format_of(template)?;
        let import = ImportOptions {
            options: options::resolve(p.id(), p.options(), given)?,
            ..ImportOptions::default()
        };
        // a short slot table whose entries carry their slot cannot be laid over a template by position (R5.11)
        if let Some((table, true)) = crate::apply::short_slot_table(p.spec(), doc) {
            return Err(crate::apply::short_table_error(&table));
        }
        let merged = merged_document(p.spec(), template, doc)?;
        let (bytes, notes) = f.import_with_notes(&merged, &import, None)?;
        Ok((bytes, notes))
    }
}

#[cfg(test)]
#[path = "template_tests.rs"]
mod tests;
