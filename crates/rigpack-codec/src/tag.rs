//! The tag of a tagged reference (ADR 0046 D4): a reference with a `tag` applies only where the field beside its value
//! holds that stored integer. The tag is compared as stored, whatever form the document shows it in.

use serde_json::Value;

use rigpack_spec::{RefDef, Spec};

use crate::edit::get;
use crate::field_type::FieldTypes;
use crate::format::walker::{get_path, At, Codec};

/// The stored integer of the field `tag_field` of the object `holder`.
pub(crate) fn stored(spec: &Spec, tag_field: &str, holder: Option<&Value>) -> Option<i64> {
    let f = spec.field(tag_field)?;
    let v = get_path(holder?, f.doc_key.as_deref()?)?;
    let raw = Codec::new(spec, FieldTypes::NONE).to_raw(f, v).ok()?;
    i64::try_from(raw).ok()
}

/// Whether `r` applies to the value that the object `holder` holds: always for an untagged reference.
pub(crate) fn applies(spec: &Spec, r: &RefDef, holder: Option<&Value>) -> bool {
    r.tag
        .as_ref()
        .is_none_or(|t| stored(spec, &t.field, holder) == Some(t.value))
}

/// Whether `r` applies to the value at the concrete path `path`: the tag is beside it.
pub(crate) fn applies_at(spec: &Spec, r: &RefDef, doc: &Value, path: &[String]) -> bool {
    applies(
        spec,
        r,
        path.split_last().and_then(|(_, parent)| get(doc, parent)),
    )
}

/// The document value of the stored integer `raw` of a tag field.
pub(crate) fn document_value(spec: &Spec, tag_field: &str, raw: i64) -> Option<Value> {
    let f = spec.field(tag_field)?;
    if f.ty == "flag" {
        return Some(Value::Bool(raw != 0));
    }
    Codec::new(spec, FieldTypes::NONE)
        .number_doc(f, i128::from(raw), At::new(0, &f.record))
        .ok()
}

#[cfg(test)]
#[path = "tag_tests.rs"]
mod tests;
