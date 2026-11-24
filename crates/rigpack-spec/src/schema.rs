//! The kit schemas (`spec/schema/`), embedded, versioned and ready to validate a pack's dictionaries (ADR 0005).
//!
//! Every schema carries `x-schema-version`. A dictionary names the version it follows in `schema_version`
//! ([`check_schema_version`]). Before 1.0 a dictionary must follow the kit's minor version exactly; after 1.0 the
//! same major version and a minor version not above the kit's.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde_json::Value;

use crate::error::{Error, Result};
use crate::validate::Schemas;

/// Every kit schema: file name and text.
pub const SCHEMAS: &[(&str, &str)] = &[
    (
        "check.schema.json",
        include_str!("../../../spec/schema/check.schema.json"),
    ),
    (
        "check_report.schema.json",
        include_str!("../../../spec/schema/check_report.schema.json"),
    ),
    (
        "common.schema.json",
        include_str!("../../../spec/schema/common.schema.json"),
    ),
    (
        "conversion.schema.json",
        include_str!("../../../spec/schema/conversion.schema.json"),
    ),
    (
        "detect.schema.json",
        include_str!("../../../spec/schema/detect.schema.json"),
    ),
    (
        "document.schema.json",
        include_str!("../../../spec/schema/document.schema.json"),
    ),
    (
        "enums.schema.json",
        include_str!("../../../spec/schema/enums.schema.json"),
    ),
    (
        "fields.schema.json",
        include_str!("../../../spec/schema/fields.schema.json"),
    ),
    (
        "edit_case.schema.json",
        include_str!("../../../spec/schema/edit_case.schema.json"),
    ),
    (
        "findings.schema.json",
        include_str!("../../../spec/schema/findings.schema.json"),
    ),
    (
        "normalisation.schema.json",
        include_str!("../../../spec/schema/normalisation.schema.json"),
    ),
    (
        "normalisation_case.schema.json",
        include_str!("../../../spec/schema/normalisation_case.schema.json"),
    ),
    (
        "pack.schema.json",
        include_str!("../../../spec/schema/pack.schema.json"),
    ),
    (
        "protocol.schema.json",
        include_str!("../../../spec/schema/protocol.schema.json"),
    ),
    (
        "transcript.schema.json",
        include_str!("../../../spec/schema/transcript.schema.json"),
    ),
    (
        "undecoded.schema.json",
        include_str!("../../../spec/schema/undecoded.schema.json"),
    ),
    (
        "version.schema.json",
        include_str!("../../../spec/schema/version.schema.json"),
    ),
];

/// Which schema a dictionary file of a pack follows, by file name. Other file names are the pack's own and are
/// not validated by the kit.
pub const DICTIONARY_SCHEMAS: &[(&str, &str)] = &[
    ("check.json", "check.schema.json"),
    ("conversion.json", "conversion.schema.json"),
    ("enums.json", "enums.schema.json"),
    ("fields.json", "fields.schema.json"),
    ("normalisation.json", "normalisation.schema.json"),
    ("protocol.json", "protocol.schema.json"),
    ("undecoded.json", "undecoded.schema.json"),
    ("version.json", "version.schema.json"),
];

fn loaded() -> Result<&'static HashMap<&'static str, Value>> {
    static LOADED: OnceLock<std::result::Result<HashMap<&'static str, Value>, String>> =
        OnceLock::new();
    LOADED
        .get_or_init(|| {
            SCHEMAS
                .iter()
                .map(|(name, text)| {
                    serde_json::from_str(text)
                        .map(|v| (*name, v))
                        .map_err(|e| format!("{name}: {e}"))
                })
                .collect()
        })
        .as_ref()
        .map_err(|e| Error::Spec(e.clone()))
}

/// A kit schema as JSON.
pub fn schema(name: &str) -> Result<&'static Value> {
    loaded()?
        .get(name)
        .ok_or_else(|| Error::Request(format!("no kit schema {name:?}")))
}

/// The `x-schema-version` of a kit schema.
pub fn schema_version(name: &str) -> Result<&'static str> {
    schema(name)?
        .get("x-schema-version")
        .and_then(Value::as_str)
        .ok_or_else(|| Error::Spec(format!("{name}: no x-schema-version")))
}

/// Validate `instance` against the kit schema `name`. `what` names the instance in the error message.
pub fn validate(name: &str, instance: &Value, what: &str) -> Result<()> {
    let set = loaded()?;
    if !set.contains_key(name) {
        return Err(Error::Request(format!("no kit schema {name:?}")));
    }
    let errors = Schemas::new(set).validate(name, instance, 6);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Spec(format!(
            "{what} does not follow {name}: {}",
            errors.join("; ")
        )))
    }
}

fn parse_semver(s: &str) -> Option<(u64, u64, u64)> {
    let mut it = s.split('.');
    let v = (
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
        it.next()?.parse().ok()?,
    );
    it.next().is_none().then_some(v)
}

/// The version rule of the module docs, on parsed versions: `declared` and the kit's `schema`.
fn compatible(declared: (u64, u64, u64), kit: (u64, u64, u64)) -> bool {
    if kit.0 == 0 {
        declared.0 == 0 && declared.1 == kit.1
    } else {
        declared.0 == kit.0 && declared.1 <= kit.1
    }
}

/// Does a dictionary that says `declared` follow the kit schema `schema_name`? See the module docs for the rule.
pub fn check_schema_version(declared: &str, schema_name: &str, what: &str) -> Result<()> {
    let kit = schema_version(schema_name)?;
    let bad = |why: String| Error::Spec(format!("{what}: {why}"));
    let d = parse_semver(declared)
        .ok_or_else(|| bad(format!("schema_version {declared:?} is not x.y.z")))?;
    let k = parse_semver(kit)
        .ok_or_else(|| Error::Spec(format!("{schema_name}: bad x-schema-version {kit:?}")))?;
    if compatible(d, k) {
        Ok(())
    } else {
        Err(bad(format!(
            "schema_version {declared} is not supported by {schema_name} {kit}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{EVALUATED_KEYWORDS, IGNORED_KEYWORDS};
    use serde_json::json;

    #[test]
    fn fields_dictionaries_from_0_1_0_to_0_1_5_load_and_0_2_0_does_not() {
        assert_eq!(schema_version("fields.schema.json").unwrap(), "0.1.5");
        for v in ["0.1.0", "0.1.1", "0.1.2", "0.1.3", "0.1.4", "0.1.5"] {
            check_schema_version(v, "fields.schema.json", "fields.json").unwrap();
        }
        assert!(check_schema_version("0.2.0", "fields.schema.json", "fields.json").is_err());
    }

    #[test]
    fn every_schema_parses_is_a_schema_and_has_a_version() {
        for (name, _) in SCHEMAS {
            let v = schema(name).unwrap();
            assert!(v.get("$schema").is_some(), "{name}");
            assert_eq!(
                v["$id"].as_str().unwrap(),
                format!("https://rigpack.invalid/spec/schema/{name}"),
                "{name}: $id"
            );
            assert!(
                parse_semver(schema_version(name).unwrap()).is_some(),
                "{name}"
            );
            check_keywords(name, v);
        }
    }

    /// Every keyword of every kit schema is evaluated or ignored on purpose, every pattern compiles and every
    /// `$ref` resolves: the validator's subset cannot drift from the schemas unnoticed.
    fn check_keywords(file: &str, v: &Value) {
        fn walk(file: &str, v: &Value, in_names: bool) {
            match v {
                Value::Object(m) => {
                    for (k, x) in m {
                        if !in_names && !k.starts_with("x-") {
                            assert!(
                                EVALUATED_KEYWORDS.contains(&k.as_str())
                                    || IGNORED_KEYWORDS.contains(&k.as_str()),
                                "{file}: keyword {k} is not supported by the validator"
                            );
                        }
                        if k == "pattern" {
                            let p = x.as_str().unwrap();
                            assert!(regex::Regex::new(p).is_ok(), "{file}: bad pattern {p}");
                        }
                        if k == "$ref" {
                            let set = loaded().unwrap();
                            let s = Schemas::new(set);
                            assert!(
                                s.validate(file, &Value::Null, 100)
                                    .iter()
                                    .all(|e| !e.contains("does not resolve")),
                                "{file}: unresolved $ref {x}"
                            );
                        }
                        // the children of `properties`, `$defs` and `propertyNames`-free maps are names
                        walk(
                            file,
                            x,
                            matches!(k.as_str(), "properties" | "$defs" | "dependentRequired"),
                        );
                    }
                }
                Value::Array(a) => a.iter().for_each(|x| walk(file, x, false)),
                _ => {}
            }
        }
        walk(file, v, false);
    }

    #[test]
    fn every_dictionary_file_has_a_schema() {
        for (file, schema_name) in DICTIONARY_SCHEMAS {
            assert!(file.ends_with(".json"));
            assert!(schema(schema_name).is_ok(), "{schema_name}");
        }
        assert!(schema("nope.schema.json").is_err());
        assert!(schema_version("nope.schema.json").is_err());
    }

    #[test]
    fn schema_text_is_listed_once() {
        let mut names: Vec<&str> = SCHEMAS.iter().map(|(n, _)| *n).collect();
        let n = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), n);
    }

    #[test]
    fn validate_accepts_and_refuses() {
        let ok = json!({"id": "demo", "display_name": "Demo", "schema_version": "0.1.0", "formats": [], "field_types": []});
        validate("pack.schema.json", &ok, "pack").unwrap();
        let bad = json!({"id": "Demo"});
        let e = validate("pack.schema.json", &bad, "the pack descriptor").unwrap_err();
        assert!(e
            .to_string()
            .contains("the pack descriptor does not follow pack.schema.json"));
        assert!(validate("nope.schema.json", &ok, "x").is_err());
    }

    #[test]
    fn schema_versions_are_compared_by_the_rule() {
        let kit = schema_version("fields.schema.json").unwrap();
        check_schema_version(kit, "fields.schema.json", "f").unwrap();
        assert!(check_schema_version("0.0.1", "fields.schema.json", "f").is_err());
        assert!(check_schema_version("9.0.0", "fields.schema.json", "f").is_err());
        assert!(check_schema_version("x", "fields.schema.json", "f").is_err());
        assert!(check_schema_version("1.2", "fields.schema.json", "f").is_err());
        assert!(check_schema_version("1.2.3.4", "fields.schema.json", "f").is_err());
    }

    #[test]
    fn the_rule_after_one_point_zero() {
        assert!(compatible((1, 0, 0), (1, 2, 5)));
        assert!(compatible((1, 2, 9), (1, 2, 5)));
        assert!(!compatible((1, 3, 0), (1, 2, 5)));
        assert!(!compatible((2, 0, 0), (1, 2, 5)));
        assert!(compatible((0, 1, 7), (0, 1, 0)));
        assert!(!compatible((0, 2, 0), (0, 1, 0)));
        assert!(!compatible((1, 1, 0), (0, 1, 0)));
    }
}
