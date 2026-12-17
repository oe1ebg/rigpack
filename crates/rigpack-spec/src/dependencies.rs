//! Field dependency rules (schema 0.1.12, ADR 0033 WP4): a rule makes a field editable only while a condition on
//! another field of the same record holds, and lists side effects of a change of the field. Every semantic check is made
//! here, once, and every error names the rule key and the field key. No error quotes a value of a document.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::spec::{Field, Spec};

/// A comparison of a value with one value or a set of values.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Comparison {
    /// `eq`, `ne`, `in` or `not_in`.
    pub op: String,
    /// The value of `eq` and `ne`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    /// The values of `in` and `not_in`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<Value>>,
}

/// Whether two document values are the same value (numbers compare by value).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
        _ => a == b,
    }
}

impl Comparison {
    /// Whether the comparison holds for `v`.
    pub fn holds(&self, v: &Value) -> bool {
        let one = self.value.as_ref().is_some_and(|x| same(x, v));
        let any = self
            .values
            .as_ref()
            .is_some_and(|xs| xs.iter().any(|x| same(x, v)));
        match self.op.as_str() {
            "eq" => one,
            "ne" => !one,
            "in" => any,
            "not_in" => !any,
            _ => false,
        }
    }

    /// Every value the comparison names.
    pub(crate) fn named(&self) -> impl Iterator<Item = &Value> {
        self.value.iter().chain(self.values.iter().flatten())
    }

    pub(crate) fn check_shape(&self) -> std::result::Result<(), String> {
        match self.op.as_str() {
            "eq" | "ne" if self.value.is_some() && self.values.is_none() => Ok(()),
            "in" | "not_in" if self.values.is_some() && self.value.is_none() => Ok(()),
            "eq" | "ne" => Err(format!("the comparison {} takes `value`", self.op)),
            "in" | "not_in" => Err(format!("the comparison {} takes `values`", self.op)),
            other => Err(format!("unknown comparison {other}")),
        }
    }
}

/// The editability condition of a rule: a comparison on a field of the same record.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct Condition {
    /// The key of the field that is compared.
    pub field: String,
    #[serde(flatten)]
    pub comparison: Comparison,
}

/// A side effect of a change of the governed field.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct EffectDef {
    /// The key of the field that changes.
    pub target: String,
    /// The value the target gets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub set: Option<Value>,
    /// True: the target gets its dictionary default.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reset: bool,
    /// A comparison on the new value of the governed field; absent: on every change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<Comparison>,
}

/// A field dependency rule.
#[derive(Debug, Clone, Deserialize)]
pub struct DependencyDef {
    pub key: String,
    /// The record the rule belongs to.
    pub record: String,
    /// The key of the governed field.
    pub field: String,
    #[serde(default)]
    pub condition: Option<Condition>,
    #[serde(default)]
    pub effects: Vec<EffectDef>,
}

impl Spec {
    /// The rules of the record `record` that govern the field `field`.
    pub fn dependencies_of<'a>(
        &'a self,
        record: &'a str,
        field: &'a str,
    ) -> impl Iterator<Item = &'a DependencyDef> + 'a {
        self.dependencies
            .iter()
            .filter(move |d| d.record == record && d.field == field)
    }

    /// The keys of the fields that an edit recomputes (derived by the dictionary).
    pub fn derived_field_keys(&self) -> BTreeSet<&str> {
        let mut out = BTreeSet::new();
        for d in &self.derived {
            out.insert(d.field.as_str());
            for c in &d.classes {
                out.insert(c.field.as_str());
            }
            if let Some(a) = &d.any {
                out.insert(a.field.as_str());
            }
        }
        out
    }

    /// Whether an edit cannot set the field (derived by the dictionary or by its own declaration).
    pub fn field_is_read_only(&self, f: &Field) -> bool {
        f.derived || self.derived_field_keys().contains(f.key.as_str())
    }

    /// The semantic checks of `dependencies` (run after the attributes are checked).
    pub(crate) fn check_dependencies(&self) -> Result<()> {
        let derived = self.derived_field_keys();
        // edges of the graph: (from field, to field, rule key)
        let mut edges: Vec<(&str, &str, &str)> = Vec::new();
        for (i, d) in self.dependencies.iter().enumerate() {
            let bad = |m: String| Err(Error::Spec(format!("dependency {}: {m}", d.key)));
            if self.dependencies[..i].iter().any(|o| o.key == d.key) {
                return bad("defined twice".into());
            }
            if self.record(&d.record).is_none() {
                return bad(format!("unknown record {}", d.record));
            }
            let find = |key: &str, what: &str| -> std::result::Result<&Field, String> {
                let Some(f) = self.field(key) else {
                    return Err(if self.attribute(key).is_some() {
                        format!(
                            "{what} {key} is a file-only attribute, which takes no part in rules"
                        )
                    } else {
                        format!("{what} {key} is not a field of the dictionary")
                    });
                };
                if f.record != d.record {
                    return Err(format!(
                        "{what} {key} is a field of the record {}, not of {}",
                        f.record, d.record
                    ));
                }
                if f.doc_key.is_none() {
                    return Err(format!("{what} {key} has no document key"));
                }
                Ok(f)
            };
            let writable = |key: &str, what: &str| -> std::result::Result<&Field, String> {
                let f = find(key, what)?;
                if f.derived || derived.contains(key) {
                    return Err(format!("{what} {key} is read-only (derived)"));
                }
                Ok(f)
            };
            let governed = match writable(&d.field, "governed field") {
                Ok(f) => f,
                Err(m) => return bad(m),
            };
            if let Some(c) = &d.condition {
                let f = match find(&c.field, "condition field") {
                    Ok(f) => f,
                    Err(m) => return bad(m),
                };
                if let Err(m) = c.comparison.check_shape() {
                    return bad(format!("field {}: {m}", c.field));
                }
                for v in c.comparison.named() {
                    if let Err(m) = self.check_rule_value(f, v) {
                        return bad(format!("condition field {}: {m}", c.field));
                    }
                }
                edges.push((&c.field, &d.field, &d.key));
            }
            for e in &d.effects {
                let t = match writable(&e.target, "target") {
                    Ok(f) => f,
                    Err(m) => return bad(m),
                };
                match (&e.set, e.reset) {
                    (Some(v), false) => {
                        if let Err(m) = self.check_rule_value(t, v) {
                            return bad(format!("target {}: {m}", e.target));
                        }
                    }
                    (None, true) => {
                        if t.default.is_none() {
                            return bad(format!(
                                "target {} is reset but has no dictionary default",
                                e.target
                            ));
                        }
                    }
                    _ => {
                        return bad(format!(
                            "target {}: an effect either sets a value or resets",
                            e.target
                        ))
                    }
                }
                if let Some(w) = &e.when {
                    if let Err(m) = w.check_shape() {
                        return bad(format!("target {}: {m}", e.target));
                    }
                    for v in w.named() {
                        if let Err(m) = self.check_rule_value(governed, v) {
                            return bad(format!("governed field {}: {m}", d.field));
                        }
                    }
                }
                edges.push((&d.field, &e.target, &d.key));
            }
        }
        if let Some((from, to, rule)) = find_cycle(&edges) {
            return Err(Error::Spec(format!(
                "dependency {rule}: the rules form a cycle through the field {from} (edge to {to})"
            )));
        }
        Ok(())
    }

    /// A value of a rule against the field it is compared with or set into: the kind of the field's document value,
    /// the choices of its enum and its range.
    pub(crate) fn check_rule_value(&self, f: &Field, v: &Value) -> std::result::Result<(), String> {
        if let Some(en) = f.enum_key.as_deref().and_then(|k| self.enumeration(k)) {
            return match v {
                Value::String(s) if en.values.iter().any(|x| &x.name == s) => Ok(()),
                Value::String(_) => Err("a value is not a name of the enum of the field".into()),
                _ => Err("a value is not an enum name (a string)".into()),
            };
        }
        match f.ty.as_str() {
            "flag" => match v {
                Value::Bool(_) => Ok(()),
                _ => Err("a value is not a boolean".into()),
            },
            "ascii" | "utf16le" => match v {
                Value::String(_) => Ok(()),
                _ => Err("a value is not a string".into()),
            },
            "u8" | "s8" | "u16le" | "u16be" | "u32le" | "u32be" | "bcd_be" => {
                let Some(n) = v.as_f64() else {
                    return Err("a value is not a number".into());
                };
                if let Some(r) = &f.range {
                    let lo = r.get("min").and_then(Value::as_f64);
                    let hi = r.get("max").and_then(Value::as_f64);
                    if lo.is_some_and(|m| n < m) || hi.is_some_and(|m| n > m) {
                        return Err("a value is outside the range of the field".into());
                    }
                }
                Ok(())
            }
            other => Err(format!("the field type {other} is not supported in rules")),
        }
    }
}

/// An edge `(from, to, rule)` that lies on a cycle, or `None`.
fn find_cycle<'a>(edges: &[(&'a str, &'a str, &'a str)]) -> Option<(&'a str, &'a str, &'a str)> {
    // an edge (a, b) is on a cycle when b reaches a
    for &(a, b, rule) in edges {
        let mut seen: BTreeSet<&str> = BTreeSet::new();
        let mut stack = vec![b];
        while let Some(n) = stack.pop() {
            if n == a {
                return Some((a, b, rule));
            }
            if !seen.insert(n) {
                continue;
            }
            stack.extend(edges.iter().filter(|e| e.0 == n).map(|e| e.1));
        }
    }
    None
}
