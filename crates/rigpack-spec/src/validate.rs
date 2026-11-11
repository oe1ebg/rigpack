//! A small JSON Schema validator for the kit schemas (`spec/schema/`): the subset of draft 2020-12 that they use.
//!
//! Supported keywords: `type`, `enum`, `const`, `properties`, `required`, `additionalProperties`,
//! `unevaluatedProperties`, `propertyNames`, `dependentRequired`, `items`, `minItems`, `uniqueItems`, `pattern`,
//! `minLength`, `maxLength`, `minimum`, `maximum`, `allOf`, `anyOf`, `oneOf` and `$ref` (to `#`, `#/...`, and
//! `<schema file>#/...` in the set of kit schemas). Annotation keywords (`$schema`, `$id`, `$defs`, `title`,
//! `description`, `default`, `format`, `x-*`) are ignored. A unit test fails when a kit schema uses another keyword,
//! so the subset cannot drift unnoticed.
//!
//! This replaces a general validator crate on purpose: the schemas are the kit's own and small, the subset is
//! enough, and the kit needs no dependency (and no licence decision) for it.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use regex::Regex;
use serde_json::Value;

/// Keywords the validator evaluates.
pub const EVALUATED_KEYWORDS: &[&str] = &[
    "type",
    "enum",
    "const",
    "properties",
    "required",
    "additionalProperties",
    "unevaluatedProperties",
    "propertyNames",
    "dependentRequired",
    "items",
    "minItems",
    "uniqueItems",
    "pattern",
    "minLength",
    "maxLength",
    "minimum",
    "maximum",
    "allOf",
    "anyOf",
    "oneOf",
    "$ref",
];

/// Keywords that carry no validation (annotations and containers of definitions).
pub const IGNORED_KEYWORDS: &[&str] = &[
    "$schema",
    "$id",
    "$defs",
    "title",
    "description",
    "default",
    "format",
];

/// What a schema evaluated of an object instance (for `unevaluatedProperties`).
#[derive(Default)]
struct Seen {
    names: HashSet<String>,
    all: bool,
}

impl Seen {
    fn merge(&mut self, other: Seen) {
        self.names.extend(other.names);
        self.all |= other.all;
    }
}

/// Validates instances against a set of named schemas.
pub struct Schemas<'a> {
    set: &'a HashMap<&'static str, Value>,
    patterns: RefCell<HashMap<String, Option<Regex>>>,
}

struct Scope<'a> {
    /// The name of the schema file the current schema belongs to.
    file: &'a str,
    depth: usize,
}

const MAX_DEPTH: usize = 64;

impl<'a> Schemas<'a> {
    pub fn new(set: &'a HashMap<&'static str, Value>) -> Self {
        Schemas {
            set,
            patterns: RefCell::new(HashMap::new()),
        }
    }

    /// Validate `instance` against the schema file `name`. Returns up to `limit` messages `at <path>: <what>`.
    pub fn validate(&self, name: &str, instance: &Value, limit: usize) -> Vec<String> {
        let Some(root) = self.set.get(name) else {
            return vec![format!("no schema {name}")];
        };
        let mut errs = Vec::new();
        let scope = Scope {
            file: name,
            depth: 0,
        };
        self.eval(root, root, instance, "", &scope, &mut errs);
        errs.truncate(limit);
        errs
    }

    /// Resolve a `$ref` seen in file `file` to (schema, the file it lives in).
    fn resolve(&self, reference: &str, file: &'a str) -> Option<(&'a Value, &'a str)> {
        let (target, pointer) = reference.split_once('#').unwrap_or((reference, ""));
        let (name, root): (&str, &Value) = if target.is_empty() {
            (file, self.set.get(file)?)
        } else {
            let (k, v) = self.set.get_key_value(target)?;
            (k, v)
        };
        let mut cur = root;
        for part in pointer.split('/').filter(|p| !p.is_empty()) {
            let key = part.replace("~1", "/").replace("~0", "~");
            cur = cur.get(&key)?;
        }
        Some((cur, name))
    }

    fn pattern_matches(&self, pattern: &str, s: &str) -> bool {
        let mut cache = self.patterns.borrow_mut();
        let re = cache
            .entry(pattern.to_owned())
            .or_insert_with(|| Regex::new(pattern).ok());
        // an invalid pattern in a kit schema is caught by a unit test; here it matches nothing
        re.as_ref().is_some_and(|r| r.is_match(s))
    }

    fn eval(
        &self,
        root: &'a Value,
        schema: &'a Value,
        inst: &Value,
        path: &str,
        scope: &Scope<'a>,
        errs: &mut Vec<String>,
    ) -> Seen {
        let mut seen = Seen::default();
        let obj = match schema {
            Value::Bool(true) => return seen,
            Value::Bool(false) => {
                errs.push(format!("at {path}: no value is allowed here"));
                return seen;
            }
            Value::Object(o) => o,
            _ => return seen,
        };
        if scope.depth > MAX_DEPTH {
            errs.push(format!("at {path}: schema references nest too deeply"));
            return seen;
        }
        let next = Scope {
            file: scope.file,
            depth: scope.depth + 1,
        };
        let at = |p: &str, k: &str| {
            if p.is_empty() {
                format!("/{k}")
            } else {
                format!("{p}/{k}")
            }
        };

        if let Some(Value::String(r)) = obj.get("$ref") {
            match self.resolve(r, scope.file) {
                Some((target, file)) => {
                    let inner = Scope {
                        file,
                        depth: scope.depth + 1,
                    };
                    let root2 = self.set.get(file).unwrap_or(root);
                    seen.merge(self.eval(root2, target, inst, path, &inner, errs));
                }
                None => errs.push(format!("at {path}: the reference {r} does not resolve")),
            }
        }
        if let Some(t) = obj.get("type") {
            let names: Vec<&str> = match t {
                Value::String(s) => vec![s.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => Vec::new(),
            };
            if !names.iter().any(|n| type_matches(n, inst)) {
                errs.push(format!(
                    "at {path}: expected {}, found {}",
                    names.join(" or "),
                    type_name(inst)
                ));
            }
        }
        if let Some(Value::Array(e)) = obj.get("enum") {
            if !e.contains(inst) {
                errs.push(format!(
                    "at {path}: the value is not one of the allowed ones"
                ));
            }
        }
        if let Some(c) = obj.get("const") {
            if c != inst {
                errs.push(format!("at {path}: the value is not the constant {c}"));
            }
        }
        if let Value::String(s) = inst {
            if let Some(Value::String(p)) = obj.get("pattern") {
                if !self.pattern_matches(p, s) {
                    errs.push(format!("at {path}: {s:?} does not match {p}"));
                }
            }
            let n = s.chars().count() as u64;
            if obj
                .get("minLength")
                .and_then(Value::as_u64)
                .is_some_and(|m| n < m)
            {
                errs.push(format!(
                    "at {path}: the text is shorter than {}",
                    obj["minLength"]
                ));
            }
            if obj
                .get("maxLength")
                .and_then(Value::as_u64)
                .is_some_and(|m| n > m)
            {
                errs.push(format!(
                    "at {path}: the text is longer than {}",
                    obj["maxLength"]
                ));
            }
        }
        if let Value::Number(n) = inst {
            let x = n.as_f64().unwrap_or(0.0);
            if obj
                .get("minimum")
                .and_then(Value::as_f64)
                .is_some_and(|m| x < m)
            {
                errs.push(format!("at {path}: {n} is below {}", obj["minimum"]));
            }
            if obj
                .get("maximum")
                .and_then(Value::as_f64)
                .is_some_and(|m| x > m)
            {
                errs.push(format!("at {path}: {n} is above {}", obj["maximum"]));
            }
        }
        if let Value::Array(items) = inst {
            if obj
                .get("minItems")
                .and_then(Value::as_u64)
                .is_some_and(|m| (items.len() as u64) < m)
            {
                errs.push(format!("at {path}: fewer than {} items", obj["minItems"]));
            }
            if obj.get("uniqueItems") == Some(&Value::Bool(true)) {
                let dup = items
                    .iter()
                    .enumerate()
                    .any(|(i, x)| items[..i].contains(x));
                if dup {
                    errs.push(format!("at {path}: the items are not unique"));
                }
            }
            if let Some(s) = obj.get("items") {
                for (i, x) in items.iter().enumerate() {
                    self.eval(root, s, x, &format!("{path}/{i}"), &next, errs);
                }
            }
        }
        if let Value::Object(map) = inst {
            if let Some(Value::Array(req)) = obj.get("required") {
                for r in req.iter().filter_map(Value::as_str) {
                    if !map.contains_key(r) {
                        errs.push(format!("at {path}: {r:?} is a required property"));
                    }
                }
            }
            if let Some(Value::Object(dep)) = obj.get("dependentRequired") {
                for (k, needs) in dep {
                    if map.contains_key(k) {
                        for n in needs
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(Value::as_str)
                        {
                            if !map.contains_key(n) {
                                errs.push(format!("at {path}: {k:?} needs {n:?}"));
                            }
                        }
                    }
                }
            }
            if let Some(ps) = obj.get("propertyNames") {
                for k in map.keys() {
                    let mut sub = Vec::new();
                    self.eval(root, ps, &Value::String(k.clone()), path, &next, &mut sub);
                    errs.extend(
                        sub.into_iter()
                            .map(|e| format!("{e} (property name {k:?})")),
                    );
                }
            }
            let props = obj.get("properties").and_then(Value::as_object);
            if let Some(props) = props {
                for (k, s) in props {
                    if let Some(v) = map.get(k) {
                        seen.names.insert(k.clone());
                        self.eval(root, s, v, &at(path, k), &next, errs);
                    }
                }
            }
            if let Some(ap) = obj.get("additionalProperties") {
                for (k, v) in map {
                    if props.is_some_and(|p| p.contains_key(k)) {
                        continue;
                    }
                    seen.names.insert(k.clone());
                    self.eval(root, ap, v, &at(path, k), &next, errs);
                }
                seen.all = true;
            }
        }
        for (key, any) in [("allOf", false), ("anyOf", true), ("oneOf", true)] {
            let Some(Value::Array(list)) = obj.get(key) else {
                continue;
            };
            let mut ok = 0;
            let mut branch_errs: Vec<Vec<String>> = Vec::new();
            for s in list {
                let mut sub = Vec::new();
                let sn = self.eval(root, s, inst, path, &next, &mut sub);
                if sub.is_empty() {
                    ok += 1;
                    seen.merge(sn);
                } else if !any {
                    errs.extend(sub.clone());
                }
                branch_errs.push(sub);
            }
            match key {
                "anyOf" if ok == 0 => {
                    let first = branch_errs.into_iter().next().unwrap_or_default();
                    errs.push(format!(
                        "at {path}: no alternative of anyOf matches ({})",
                        first.join("; ")
                    ));
                }
                "oneOf" if ok != 1 => errs.push(format!(
                    "at {path}: {ok} alternatives of oneOf match, one is needed"
                )),
                _ => {}
            }
        }
        if let (Some(u), Value::Object(map)) = (obj.get("unevaluatedProperties"), inst) {
            for (k, v) in map {
                if seen.all || seen.names.contains(k) {
                    continue;
                }
                if u == &Value::Bool(false) {
                    errs.push(format!("at {path}: the property {k:?} is not allowed"));
                } else {
                    self.eval(root, u, v, &at(path, k), &next, errs);
                }
                seen.names.insert(k.clone());
            }
        }
        seen
    }
}

fn type_matches(name: &str, v: &Value) -> bool {
    match name {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        _ => false,
    }
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "a boolean",
        Value::Number(_) => "a number",
        Value::String(_) => "a string",
        Value::Array(_) => "an array",
        Value::Object(_) => "an object",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn check(schema: Value, inst: Value) -> Vec<String> {
        let set = HashMap::from([("t.schema.json", schema)]);
        Schemas::new(&set).validate("t.schema.json", &inst, 10)
    }

    #[test]
    fn types_enums_and_constants() {
        let s = json!({"type": "object", "properties": {
            "a": {"type": "integer"}, "b": {"enum": ["x", "y"]}, "c": {"const": 3}, "d": {"type": ["string", "null"]}}});
        assert!(check(s.clone(), json!({"a": 1, "b": "x", "c": 3, "d": null})).is_empty());
        assert!(
            check(s.clone(), json!({"a": 1.0})).is_empty(),
            "an integral float is an integer"
        );
        let e = check(s, json!({"a": "1", "b": "z", "c": 4, "d": 5}));
        assert_eq!(e.len(), 4, "{e:?}");
        assert!(
            e[0].starts_with("at /a: expected integer, found a string"),
            "{e:?}"
        );
        assert!(check(json!({"type": "number"}), json!(1.5)).is_empty());
        assert!(check(json!({"type": "boolean"}), json!(1)).len() == 1);
        assert!(check(json!({"type": "array"}), json!({})).len() == 1);
        assert!(check(json!({"type": "weird"}), json!(1)).len() == 1);
        assert!(check(json!({"type": "integer"}), json!(1.5)).len() == 1);
        for (v, n) in [
            (json!(null), "null"),
            (json!(true), "a boolean"),
            (json!(1), "a number"),
            (json!([]), "an array"),
            (json!({}), "an object"),
        ] {
            assert!(check(json!({"type": "string"}), v)[0].ends_with(n));
        }
    }

    #[test]
    fn strings_numbers_and_arrays() {
        assert!(check(
            json!({"pattern": "^a+$", "minLength": 2, "maxLength": 3}),
            json!("aa")
        )
        .is_empty());
        assert_eq!(check(json!({"pattern": "^a+$"}), json!("b")).len(), 1);
        assert_eq!(check(json!({"minLength": 2}), json!("a")).len(), 1);
        assert_eq!(check(json!({"maxLength": 1}), json!("ab")).len(), 1);
        assert_eq!(
            check(json!({"pattern": "("}), json!("a")).len(),
            1,
            "an invalid pattern matches nothing"
        );
        assert_eq!(
            check(json!({"minimum": 1, "maximum": 3}), json!(0)).len(),
            1
        );
        assert_eq!(
            check(json!({"minimum": 1, "maximum": 3}), json!(4)).len(),
            1
        );
        let a = json!({"type": "array", "minItems": 2, "uniqueItems": true, "items": {"type": "integer"}});
        assert!(check(a.clone(), json!([1, 2])).is_empty());
        assert_eq!(check(a.clone(), json!([1])).len(), 1);
        assert_eq!(check(a.clone(), json!([1, 1])).len(), 1);
        assert_eq!(check(a, json!([1, "x"])).len(), 1);
    }

    #[test]
    fn objects_required_additional_and_dependent() {
        let s = json!({"type": "object", "required": ["a"], "dependentRequired": {"b": ["c"]},
            "properties": {"a": true}, "additionalProperties": {"type": "integer"}, "propertyNames": {"pattern": "^[a-z]+$"}});
        assert!(check(s.clone(), json!({"a": "x", "b": 1, "c": 2})).is_empty());
        assert_eq!(check(s.clone(), json!({})).len(), 1);
        assert_eq!(check(s.clone(), json!({"a": 1, "b": 1})).len(), 1);
        assert_eq!(check(s.clone(), json!({"a": 1, "z": "x"})).len(), 1);
        assert_eq!(check(s, json!({"a": 1, "Z": 1})).len(), 1);
        let closed = json!({"properties": {"a": {}}, "additionalProperties": false});
        assert_eq!(check(closed, json!({"a": 1, "b": 2})).len(), 1);
        assert_eq!(check(json!(false), json!(1)).len(), 1);
        assert!(check(json!(true), json!(1)).is_empty());
    }

    #[test]
    fn combinators_and_unevaluated_properties() {
        let base = json!({"$defs": {"m": {"type": "object", "required": ["e"], "properties": {"e": {"type": "string"}, "d": true}}},
            "allOf": [{"$ref": "#/$defs/m"}], "type": "object", "unevaluatedProperties": false,
            "properties": {"k": {"type": "integer"}}});
        assert!(check(base.clone(), json!({"e": "x", "k": 1, "d": 0})).is_empty());
        let e = check(base.clone(), json!({"e": "x", "z": 1}));
        assert_eq!(e.len(), 1);
        assert!(e[0].contains("the property \"z\" is not allowed"), "{e:?}");
        assert_eq!(
            check(base, json!({"k": 1})).len(),
            1,
            "the allOf branch fails"
        );
        let any = json!({"anyOf": [{"type": "string"}, {"type": "integer"}]});
        assert!(check(any.clone(), json!("x")).is_empty());
        assert!(check(any.clone(), json!(1)).is_empty());
        assert!(check(any, json!(null))[0].contains("no alternative of anyOf matches"));
        let one = json!({"oneOf": [{"type": "integer"}, {"minimum": 0}]});
        assert!(
            check(one.clone(), json!("x")).is_empty() || check(one.clone(), json!("x")).len() == 1
        );
        assert_eq!(check(one.clone(), json!(5)).len(), 1, "both match");
        assert!(check(one, json!(-5)).is_empty());
        // unevaluatedProperties with a schema
        let typed =
            json!({"unevaluatedProperties": {"type": "integer"}, "properties": {"a": true}});
        assert!(check(typed.clone(), json!({"a": "s", "b": 2})).is_empty());
        assert_eq!(check(typed, json!({"b": "x"})).len(), 1);
        // anyOf branches that match contribute their properties
        let any_props = json!({"anyOf": [{"properties": {"a": true}}, {"properties": {"b": true}}], "unevaluatedProperties": false});
        assert!(check(any_props, json!({"a": 1, "b": 2})).is_empty());
    }

    #[test]
    fn references_resolve_across_files_and_report_when_they_do_not() {
        let set = HashMap::from([
            ("a.schema.json", json!({"$ref": "b.schema.json#/$defs/x/y"})),
            (
                "b.schema.json",
                json!({"$defs": {"x": {"y": {"type": "integer"}, "a/b": {"type": "null"}}}, "$ref": "#/$defs/x/y"}),
            ),
            ("c.schema.json", json!({"$ref": "nowhere.schema.json#/q"})),
            ("d.schema.json", json!({"$ref": "d.schema.json"})),
            (
                "e.schema.json",
                json!({"properties": {"v": {"$ref": "b.schema.json#/$defs/x/a~1b"}}}),
            ),
            (
                "f.schema.json",
                json!({"$ref": "b.schema.json#/$defs/x/missing"}),
            ),
        ]);
        let s = Schemas::new(&set);
        assert!(s.validate("a.schema.json", &json!(1), 5).is_empty());
        assert_eq!(s.validate("a.schema.json", &json!("x"), 5).len(), 1);
        assert!(s.validate("b.schema.json", &json!(1), 5).is_empty());
        assert!(s.validate("c.schema.json", &json!(1), 5)[0].contains("does not resolve"));
        assert!(s.validate("d.schema.json", &json!(1), 5)[0].contains("nest too deeply"));
        assert_eq!(
            s.validate("e.schema.json", &json!({"v": 1}), 5).len(),
            1,
            "~1 stands for a slash"
        );
        assert!(s
            .validate("e.schema.json", &json!({"v": null}), 5)
            .is_empty());
        assert!(s.validate("f.schema.json", &json!(1), 5)[0].contains("does not resolve"));
        assert_eq!(
            s.validate("none.schema.json", &json!(1), 5),
            ["no schema none.schema.json"]
        );
        assert_eq!(
            s.validate("a.schema.json", &json!("x"), 0).len(),
            0,
            "the limit cuts the list"
        );
    }
}
