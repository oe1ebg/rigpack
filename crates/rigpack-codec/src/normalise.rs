//! Normalisation (SPEC R5, capability F16): bring a document value to what a program or a radio accepts. The rules are
//! data in the pack's `normalisation.json` (a key, a kind and `params`); this module evaluates the generic kinds.
//! A pack evaluates its own kinds in its own code.
//!
//! Generic kinds (`params` in brackets):
//!
//! * `nearest_value` (`path`, and `values`: the allowed numbers, or `min`, `max`, `step`): the nearest allowed
//!   number; on a tie the smaller one;
//! * `clamp` (`path`, `min`, `max`);
//! * `truncate` (`path`, `max_chars`): cut a string to a number of characters.
//!
//! A path is dotted, and `[]` stands for every element of a list: `channels[].tone_hz`. Every change is reported as
//! a note `path: old -> new`, in document order.

use serde_json::Value;

use rigpack_spec::{Error, Result, Spec};

/// The allowed number nearest to `x` (the smaller one on a tie). `None` for an empty list.
pub fn nearest_value(allowed: &[i64], x: i64) -> Option<i64> {
    allowed
        .iter()
        .copied()
        .min_by_key(|&a| ((i128::from(a) - i128::from(x)).abs(), a))
}

/// The nearest number of the grid `min, min + step, ... max` (`max` is the last grid point at or below it).
pub fn nearest_on_grid(min: i64, max: i64, step: i64, x: i64) -> Option<i64> {
    if step <= 0 || max < min {
        return None;
    }
    let last = min + (max - min) / step * step;
    let clamped = x.clamp(min, last);
    let below = min + (clamped - min) / step * step;
    let above = (below + step).min(last);
    nearest_value(&[below, above], clamped)
}

fn int_param(rule: &str, params: &Value, key: &str) -> Result<i64> {
    params.get(key).and_then(Value::as_i64).ok_or_else(|| {
        Error::Spec(format!(
            "normalisation rule {rule}: params.{key} is not an integer"
        ))
    })
}

fn path_param<'a>(rule: &str, params: &'a Value) -> Result<&'a str> {
    params
        .get("path")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Spec(format!("normalisation rule {rule}: params.path is missing")))
}

/// Call `f(path, value)` for every value the rule path selects, with the concrete path (`channels[2].tone_hz`).
fn visit(v: &mut Value, path: &str, here: &str, f: &mut dyn FnMut(&str, &mut Value)) {
    let (head, rest) = match path.split_once('.') {
        Some((h, r)) => (h, Some(r)),
        None => (path, None),
    };
    let (key, each) = match head.strip_suffix("[]") {
        Some(k) => (k, true),
        None => (head, false),
    };
    let here = if here.is_empty() {
        key.to_owned()
    } else {
        format!("{here}.{key}")
    };
    let Some(child) = v.get_mut(key) else { return };
    let mut go = |c: &mut Value, p: &str| match rest {
        Some(r) => visit(c, r, p, f),
        None => f(p, c),
    };
    if each {
        if let Value::Array(items) = child {
            for (i, item) in items.iter_mut().enumerate() {
                go(item, &format!("{here}[{i}]"));
            }
        }
    } else {
        go(child, &here);
    }
}

/// Apply the rule `key` of the spec's `normalisation.json` to `doc`. Returns the notes. An unknown key, or a kind
/// that is not generic, is an error (the pack's code handles its own kinds).
pub fn apply_rule(spec: &Spec, key: &str, doc: &mut Value) -> Result<Vec<String>> {
    let rule = spec
        .normalisation_rule(key)
        .ok_or_else(|| Error::Spec(format!("no normalisation rule {key}")))?;
    let kind = rule["rule"].as_str().unwrap_or_default();
    let params = &rule["params"];
    let path = path_param(key, params)?;
    let mut notes = Vec::new();
    let mut err: Option<Error> = None;
    match kind {
        "nearest_value" => {
            let values: Option<Vec<i64>> = params
                .get("values")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_i64).collect());
            let grid = if values.is_none() {
                Some((
                    int_param(key, params, "min")?,
                    int_param(key, params, "max")?,
                    int_param(key, params, "step")?,
                ))
            } else {
                None
            };
            visit(doc, path, "", &mut |p, v| {
                let Some(x) = v.as_i64() else { return };
                let to = match (&values, grid) {
                    (Some(a), _) => nearest_value(a, x),
                    (None, Some((lo, hi, st))) => nearest_on_grid(lo, hi, st, x),
                    _ => None,
                };
                match to {
                    Some(n) if n != x => {
                        notes.push(format!("{p}: {x} -> {n}"));
                        *v = Value::from(n);
                    }
                    Some(_) => {}
                    None => err = Some(Error::Spec(format!("normalisation rule {key}: no allowed values"))),
                }
            });
        }
        "clamp" => {
            let (lo, hi) = (int_param(key, params, "min")?, int_param(key, params, "max")?);
            visit(doc, path, "", &mut |p, v| {
                let Some(x) = v.as_i64() else { return };
                let n = x.clamp(lo.min(hi), hi.max(lo));
                if n != x {
                    notes.push(format!("{p}: {x} -> {n}"));
                    *v = Value::from(n);
                }
            });
        }
        "truncate" => {
            let max = usize::try_from(int_param(key, params, "max_chars")?)
                .map_err(|_| Error::Spec(format!("normalisation rule {key}: max_chars is negative")))?;
            visit(doc, path, "", &mut |p, v| {
                let Some(s) = v.as_str() else { return };
                if s.chars().count() > max {
                    let cut: String = s.chars().take(max).collect();
                    notes.push(format!("{p}: {s:?} -> {cut:?}"));
                    *v = Value::String(cut);
                }
            });
        }
        other => {
            return Err(Error::Spec(format!(
                "normalisation rule {key}: the kind {other:?} is not a generic kind (the pack evaluates it)"
            )))
        }
    }
    match err {
        Some(e) => Err(e),
        None => Ok(notes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::demo_spec;
    use serde_json::json;

    #[test]
    fn nearest_value_prefers_the_smaller_on_a_tie() {
        assert_eq!(nearest_value(&[10, 20, 40], 26), Some(20));
        assert_eq!(nearest_value(&[10, 20, 40], 30), Some(20));
        assert_eq!(nearest_value(&[10, 20, 40], 31), Some(40));
        assert_eq!(nearest_value(&[], 1), None);
        assert_eq!(nearest_value(&[-4, 4], 0), Some(-4));
    }

    #[test]
    fn the_grid_includes_both_ends() {
        assert_eq!(nearest_on_grid(0, 100, 25, 60), Some(50));
        assert_eq!(nearest_on_grid(0, 100, 25, 64), Some(75));
        assert_eq!(nearest_on_grid(0, 100, 25, 500), Some(100));
        assert_eq!(nearest_on_grid(0, 100, 25, -9), Some(0));
        assert_eq!(nearest_on_grid(0, 90, 25, 90), Some(75));
        assert_eq!(nearest_on_grid(0, 100, 0, 5), None);
        assert_eq!(nearest_on_grid(5, 1, 1, 5), None);
    }

    #[test]
    fn rules_of_the_spec_change_values_and_report_notes() {
        let s = demo_spec();
        let mut doc = json!({"channels": [{"tone_hz": 1003, "name": "ABCDEFGHIJ"}, {"tone_hz": 1000, "name": "OK"}],
            "settings": {"level": 17, "limit": 999}});
        assert_eq!(
            apply_rule(s, "tone_values", &mut doc).unwrap(),
            ["channels[0].tone_hz: 1003 -> 1000"]
        );
        assert_eq!(
            apply_rule(s, "level_grid", &mut doc).unwrap(),
            ["settings.level: 17 -> 15"]
        );
        assert_eq!(
            apply_rule(s, "limit_clamp", &mut doc).unwrap(),
            ["settings.limit: 999 -> 100"]
        );
        assert_eq!(
            apply_rule(s, "name_cut", &mut doc).unwrap(),
            ["channels[0].name: \"ABCDEFGHIJ\" -> \"ABCDEF\""]
        );
        // a second run finds nothing to change
        for k in ["tone_values", "level_grid", "limit_clamp", "name_cut"] {
            assert!(apply_rule(s, k, &mut doc).unwrap().is_empty(), "{k}");
        }
        assert_eq!(doc["settings"], json!({"level": 15, "limit": 100}));
    }

    #[test]
    fn missing_paths_and_other_types_are_left_alone() {
        let s = demo_spec();
        let mut doc = json!({"channels": [{"tone_hz": "x"}], "settings": {}});
        assert!(apply_rule(s, "tone_values", &mut doc).unwrap().is_empty());
        let mut none = json!({});
        assert!(apply_rule(s, "tone_values", &mut none).unwrap().is_empty());
    }

    #[test]
    fn bad_rules_are_spec_errors() {
        let s = demo_spec();
        let mut doc = json!({});
        assert!(apply_rule(s, "no_such_rule", &mut doc).is_err());
        let e = apply_rule(s, "pack_kind", &mut doc)
            .unwrap_err()
            .to_string();
        assert!(e.contains("not a generic kind"), "{e}");
        assert!(apply_rule(s, "bad_no_path", &mut doc).is_err());
        assert!(apply_rule(s, "bad_no_min", &mut doc).is_err());
        assert!(apply_rule(s, "bad_max_chars", &mut doc).is_err());
        let mut d = json!({"x": 5});
        assert!(apply_rule(s, "bad_empty_values", &mut d).is_err());
    }
}
