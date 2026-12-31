//! Field dependency rules (schema 0.1.12, ADR 0033 WP4) evaluated on the values of one record: a table entry or the
//! settings section. The module decides whether a field is editable, which field blocks it, and which side effects a
//! change fires. It names no radio and holds no value in any message: everything comes from the pack's compiled spec.
//! Keys in this module's results are document keys (`doc_key`), as in the rest of the edit API.

use serde::Serialize;
use serde_json::{Map, Value};

use rigpack_spec::{Comparison, DependencyDef, Field, Spec};

use crate::edit_api::{held, name_of};

/// A declared comparison, as the edit API shows it: both value slots always present.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ComparisonInfo {
    pub op: String,
    pub value: Option<Value>,
    pub values: Option<Vec<Value>>,
}

impl From<&Comparison> for ComparisonInfo {
    fn from(c: &Comparison) -> Self {
        ComparisonInfo {
            op: c.op.clone(),
            value: c.value.clone(),
            values: c.values.clone(),
        }
    }
}

/// The declared editability condition of a field.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConditionInfo {
    /// The document key of the field that is compared.
    pub field: String,
    #[serde(flatten)]
    pub comparison: ComparisonInfo,
}

/// A declared side effect of a change of a field.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EffectInfo {
    /// The document key of the field that changes.
    pub target: String,
    /// `set` or `reset`.
    pub action: String,
    /// The value of a `set`; `None` for a `reset`.
    pub value: Option<Value>,
    /// A comparison on the new value of the governing field; `None`: on every change.
    pub when: Option<ComparisonInfo>,
}

/// A side effect that an edit applied.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AppliedEffect {
    pub target: String,
    pub action: String,
    pub old: Value,
    pub new: Value,
    /// The document key of the field whose change caused it.
    pub cause: String,
}

/// A field whose condition does not hold.
#[derive(Debug, Clone, PartialEq)]
pub struct Blocked {
    /// The key of the rule.
    pub rule: String,
    /// The document key of the condition field.
    pub by: String,
}

/// The key of a field in this module's results: its doc_key, and for a setting its path below `settings`.
fn doc_key<'a>(spec: &'a Spec, key: &str) -> Option<&'a str> {
    name_of(spec, spec.field(key)?)
}

/// The rules of `record` that govern the field with the document key `key`.
fn rules_of<'a>(
    spec: &'a Spec,
    record: &'a str,
    key: &'a str,
) -> impl Iterator<Item = &'a DependencyDef> + 'a {
    spec.dependencies
        .iter()
        .filter(move |d| d.record == record && doc_key(spec, &d.field) == Some(key))
}

/// Whether the field `key` of `record` is editable on the values `values`, and when it is not, the first rule that
/// blocks it. A field without a rule is always editable.
pub fn blocked_by(
    spec: &Spec,
    record: &str,
    key: &str,
    values: &Map<String, Value>,
) -> Option<Blocked> {
    for d in rules_of(spec, record, key) {
        let Some(c) = &d.condition else { continue };
        let Some(ck) = doc_key(spec, &c.field) else {
            continue;
        };
        let holds = held(values, ck).is_some_and(|v| c.comparison.holds(v));
        if !holds {
            return Some(Blocked {
                rule: d.key.clone(),
                by: ck.to_owned(),
            });
        }
    }
    None
}

/// The declared condition of a field (the first rule that has one).
pub fn condition_info(spec: &Spec, f: &Field) -> Option<ConditionInfo> {
    let key = name_of(spec, f)?;
    rules_of(spec, &f.record, key).find_map(|d| {
        let c = d.condition.as_ref()?;
        Some(ConditionInfo {
            field: doc_key(spec, &c.field)?.to_owned(),
            comparison: (&c.comparison).into(),
        })
    })
}

/// The declared side effects of a field.
pub fn effect_infos(spec: &Spec, f: &Field) -> Vec<EffectInfo> {
    let Some(key) = name_of(spec, f) else {
        return Vec::new();
    };
    rules_of(spec, &f.record, key)
        .flat_map(|d| d.effects.iter())
        .filter_map(|e| {
            Some(EffectInfo {
                target: doc_key(spec, &e.target)?.to_owned(),
                action: if e.reset { "reset" } else { "set" }.into(),
                value: e.set.clone(),
                when: e.when.as_ref().map(ComparisonInfo::from),
            })
        })
        .collect()
}

/// The side effects that the changes `changed` (document key, new value) fire on a record that holds `current`.
/// A target that `requested` sets is left out (the requested value wins); a target is changed once; a target whose
/// value would not change is not reported. Effects do not cascade.
pub fn side_effects(
    spec: &Spec,
    record: &str,
    changed: &[(String, Value)],
    requested: &Map<String, Value>,
    current: &Map<String, Value>,
) -> Vec<AppliedEffect> {
    let mut out: Vec<AppliedEffect> = Vec::new();
    for (key, new) in changed {
        for d in rules_of(spec, record, key) {
            for e in &d.effects {
                if e.when.as_ref().is_some_and(|w| !w.holds(new)) {
                    continue;
                }
                let Some(t) = spec.field(&e.target) else {
                    continue;
                };
                let Some(tk) = name_of(spec, t) else {
                    continue;
                };
                if requested.contains_key(tk) || out.iter().any(|a| a.target == tk) {
                    continue;
                }
                let value = if e.reset {
                    t.default.clone()
                } else {
                    e.set.clone()
                };
                let Some(value) = value else { continue };
                let old = held(current, tk).cloned().unwrap_or(Value::Null);
                if old == value {
                    continue;
                }
                out.push(AppliedEffect {
                    target: tk.to_owned(),
                    action: if e.reset { "reset" } else { "set" }.into(),
                    old,
                    new: value,
                    cause: key.clone(),
                });
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "dependency_tests.rs"]
mod tests;
