//! Field types that a pack registers (ADR 0008, SPEC R4). The codec knows a fixed set of built-in types; any other
//! `type` name of a pack's `fields.json` is looked up by name in the list the pack gives. A name that nobody
//! registers is an error, at the latest when [`crate::Kit::validate`] runs.

use rigpack_spec::{Error, Field, Result};
use serde_json::Value;

/// A field type implemented in a pack's code. `decode` and `encode` see exactly the bytes of one element of the
/// field (a counted field is split by the codec; a `bytes` slice has the length of the element).
pub trait FieldType: Send + Sync {
    /// The name used as `type` in `fields.json`: lower case letters, digits and `_`, not a built-in name.
    fn name(&self) -> &'static str;

    /// The document value of the bytes. Return [`Error::field_type`] for bytes that cannot be decoded; the codec adds
    /// offset and region.
    fn decode(&self, field: &Field, bytes: &[u8]) -> Result<Value>;

    /// Write the bytes of `value` into `out`, which has the length of one element. Return [`Error::Document`] (or
    /// [`Error::field_type`]) for a value that does not fit.
    fn encode(&self, field: &Field, value: &Value, out: &mut [u8]) -> Result<()>;

    /// The JSON Schema of the document value of one element of `field` (ADR 0033 WP6, capability F38). Default: any
    /// value. A type that wants its exports checked describes its value form here.
    fn value_schema(&self, _field: &Field) -> Value {
        serde_json::json!({})
    }
}

/// The field types of one pack, looked up by name.
#[derive(Clone, Copy)]
pub struct FieldTypes<'a>(&'a [&'a dyn FieldType]);

impl<'a> FieldTypes<'a> {
    /// No extra types.
    pub const NONE: FieldTypes<'static> = FieldTypes(&[]);

    pub const fn new(types: &'a [&'a dyn FieldType]) -> Self {
        FieldTypes(types)
    }

    /// The registered type of that name.
    pub fn get(&self, name: &str) -> Option<&'a dyn FieldType> {
        self.0.iter().copied().find(|t| t.name() == name)
    }

    /// The registered names, in the order of registration.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        self.0.iter().map(|t| t.name())
    }

    /// Is `name` built in or registered?
    pub fn knows(&self, name: &str) -> bool {
        crate::format::walker::is_builtin_type(name) || self.get(name).is_some()
    }

    /// Check the registrations themselves: a name must be well formed, must not shadow a built-in type and must
    /// not be registered twice.
    pub fn validate(&self) -> Result<()> {
        let mut seen: Vec<&str> = Vec::new();
        for n in self.names() {
            let well_formed = n.chars().next().is_some_and(|c| c.is_ascii_lowercase())
                && n.chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_');
            if !well_formed {
                return Err(Error::Spec(format!(
                    "field type name {n:?} is not well formed"
                )));
            }
            if crate::format::walker::is_builtin_type(n) {
                return Err(Error::Spec(format!("field type {n:?} is a built-in type")));
            }
            if seen.contains(&n) {
                return Err(Error::Spec(format!("field type {n:?} is registered twice")));
            }
            seen.push(n);
        }
        Ok(())
    }
}

impl std::fmt::Debug for FieldTypes<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}
