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
        "binding_api.schema.json",
        include_str!("../../../spec/schema/binding_api.schema.json"),
    ),
    (
        "build_result.schema.json",
        include_str!("../../../spec/schema/build_result.schema.json"),
    ),
    (
        "capture_import.schema.json",
        include_str!("../../../spec/schema/capture_import.schema.json"),
    ),
    (
        "cli_results.schema.json",
        include_str!("../../../spec/schema/cli_results.schema.json"),
    ),
    (
        "convert.schema.json",
        include_str!("../../../spec/schema/convert.schema.json"),
    ),
    (
        "diff.schema.json",
        include_str!("../../../spec/schema/diff.schema.json"),
    ),
    (
        "dump.schema.json",
        include_str!("../../../spec/schema/dump.schema.json"),
    ),
    (
        "info.schema.json",
        include_str!("../../../spec/schema/info.schema.json"),
    ),
    (
        "machine_results.schema.json",
        include_str!("../../../spec/schema/machine_results.schema.json"),
    ),
    (
        "mcp_results.schema.json",
        include_str!("../../../spec/schema/mcp_results.schema.json"),
    ),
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
        "document_validation.schema.json",
        include_str!("../../../spec/schema/document_validation.schema.json"),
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
        "api_edit_case.schema.json",
        include_str!("../../../spec/schema/api_edit_case.schema.json"),
    ),
    (
        "lookup_case.schema.json",
        include_str!("../../../spec/schema/lookup_case.schema.json"),
    ),
    (
        "port_case.schema.json",
        include_str!("../../../spec/schema/port_case.schema.json"),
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
        "support_report.schema.json",
        include_str!("../../../spec/schema/support_report.schema.json"),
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
        "schema_case.schema.json",
        include_str!("../../../spec/schema/schema_case.schema.json"),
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

/// Validate `instance` against one definition (`$defs/<def>`) of the kit schema `name`: the way to check a result
/// whose schema file holds several forms. `what` names the instance in the error message.
pub fn validate_def(name: &str, def: &str, instance: &Value, what: &str) -> Result<()> {
    let mut set = loaded()?.clone();
    if !set.get(name).is_some_and(|s| s["$defs"].get(def).is_some()) {
        return Err(Error::Request(format!("no definition {def:?} in {name}")));
    }
    const PROBE: &str = "$probe.schema.json";
    set.insert(
        PROBE,
        serde_json::json!({"$ref": format!("{name}#/$defs/{def}")}),
    );
    let errors = Schemas::new(&set).validate(PROBE, instance, 6);
    if errors.is_empty() {
        Ok(())
    } else {
        Err(Error::Spec(format!(
            "{what} does not follow {name} {def}: {}",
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
    let d = parse_semver(declared).ok_or_else(|| bad("schema_version is not x.y.z".to_string()))?;
    let k = parse_semver(kit)
        .ok_or_else(|| Error::Spec(format!("{schema_name}: bad x-schema-version {kit:?}")))?;
    if compatible(d, k) {
        Ok(())
    } else {
        Err(bad(format!(
            "the declared schema_version is not supported by {schema_name} {kit}"
        )))
    }
}

/// A property that needs at least schema `needed`: a dictionary that declares an older `schema_version` and uses it
/// (`used_at` names where) is refused with the property and the version that it needs.
pub(crate) fn check_property_version(
    what: &str,
    declared: &str,
    needed: (u64, u64, u64),
    property: &str,
    used_at: Option<&str>,
) -> Result<()> {
    let Some(at) = used_at else { return Ok(()) };
    match parse_semver(declared) {
        Some(d) if d < needed => Err(Error::Spec(format!(
            "{what}: {at} uses {property}, which needs schema_version {}.{}.{} (the file declares {declared})",
            needed.0, needed.1, needed.2
        ))),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::validate::{EVALUATED_KEYWORDS, IGNORED_KEYWORDS};
    use serde_json::json;

    #[test]
    fn every_kit_schema_is_at_major_1_and_the_after_1_0_rule_applies() {
        for (name, _) in SCHEMAS {
            // owner-approved changes after the freeze: the transcript editorial patch 1.0.1 (issue 328), the additive
            // minor 1.1.0 of the two result schemas (ADR 0044 S2, issue 377) and the minors for the edit API additions
            // and the presentation data (ADR 0043 decisions 3 and 5, issue 385), the minor 1.2.0 for the list limits and
            // reference targets (ADR 0046), the minor 1.3.0 for the table name and the delete effects (ADR 0048), and the
            // minor 1.4.0 of the fields schema for the value that means not set (ADR 0052), and the minor 1.1.0 of the
            // protocol schema for the mode and the block retry of the prepared read (issue 474), its minor 1.2.0 for two more
            // checksum kinds of a binary frame layout (issue 473) and its minor 1.3.0 for the connect step and the discard
            // window of the prepared read (issue 492), and the minor 1.1.0 of the conversion schema for the rules between
            // different channel lists (issue 516), and the minor 1.5.0 of the fields schema for a list whose numbers the
            // format gives (issue 526)
            let kit = match *name {
                "transcript.schema.json" => "1.0.1",
                "machine_results.schema.json"
                | "api_edit_case.schema.json"
                | "conversion.schema.json" => "1.1.0",
                "mcp_results.schema.json" => "1.2.0",
                "binding_api.schema.json" | "cli_results.schema.json" | "protocol.schema.json" => {
                    "1.3.0"
                }
                "fields.schema.json" => "1.5.0",
                _ => "1.0.0",
            };
            assert_eq!(schema_version(name).unwrap(), kit, "{name}");
            let (_, minor, _) = parse_semver(kit).unwrap();
            for m in 0..=minor {
                for v in [format!("1.{m}.0"), format!("1.{m}.7")] {
                    check_schema_version(&v, name, "d").unwrap();
                }
            }
            let next_minor = format!("1.{}.0", minor + 1);
            for v in ["0.3.33", "0.1.16", next_minor.as_str(), "2.0.0"] {
                let e = check_schema_version(v, name, "d").unwrap_err().to_string();
                assert!(
                    e.contains(&format!(
                        "the declared schema_version is not supported by {name} {kit}"
                    )) && !e.contains(v),
                    "{e}"
                );
            }
        }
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
                        // the children of `properties`, `$defs` and `propertyNames`-free maps are names, and so
                        // are the children of an `x-*` entry: it is data, not a schema
                        walk(
                            file,
                            x,
                            matches!(k.as_str(), "properties" | "$defs" | "dependentRequired")
                                || k.starts_with("x-"),
                        );
                    }
                }
                Value::Array(a) => a.iter().for_each(|x| walk(file, x, false)),
                _ => {}
            }
        }
        walk(file, v, false);
    }

    /// The binding API dictionary, static data embedded for the tests (SPEC R12).
    const BINDING_API: &str = include_str!("../../../spec/dictionary/binding_api.json");

    fn binding_api() -> Value {
        serde_json::from_str(BINDING_API).unwrap()
    }

    #[test]
    fn the_binding_api_dictionary_follows_its_schema_and_version() {
        let d = binding_api();
        validate("binding_api.schema.json", &d, "binding_api.json").unwrap();
        check_schema_version(
            d["schema_version"].as_str().unwrap(),
            "binding_api.schema.json",
            "binding_api.json",
        )
        .unwrap();
        let mut bad = d.clone();
        bad["extra"] = json!(1);
        assert!(validate("binding_api.schema.json", &bad, "x").is_err());
        let mut bad = d.clone();
        bad["functions"]["detect"]["status"] = json!("soon");
        assert!(validate("binding_api.schema.json", &bad, "x").is_err());
        let mut bad = d.clone();
        bad["functions"]["detect"]["shells"] = json!(["fortran"]);
        assert!(validate("binding_api.schema.json", &bad, "x").is_err());
    }

    #[test]
    fn the_binding_api_functions_have_the_stated_status() {
        let d = binding_api();
        let f = &d["functions"];
        for n in [
            "detect",
            "check",
            "info",
            "export",
            "build",
            "convert",
            "diff",
            "dump",
            "regions",
            "document_to_yaml",
            "document_from_yaml",
            "spec_version",
            "dict_lookup",
            "dict_search",
            "command_describe",
            "classify_ports",
            "link_settings",
            "channel_lists",
            "channels_get",
            "channels_set",
            "channels_delete",
            "settings_get",
            "settings_set",
            "document_schema",
            "validate_document",
        ] {
            assert_eq!(f[n]["status"], "available", "{n}");
        }
        // no function is restricted to some shells (ADR 0031): every shell exports every available function
        for (n, v) in f.as_object().unwrap() {
            assert!(v.get("shells").is_none(), "{n}");
            assert_ne!(v["status"], "planned", "{n}");
        }
        assert_eq!(
            f["link_settings"]["errors"],
            json!(["request", "unsupported"])
        );
        let status = |s: &str| {
            f.as_object()
                .unwrap()
                .values()
                .filter(|x| x["status"] == s)
                .count()
        };
        assert_eq!(status("available"), 29);
        assert_eq!(status("planned"), 0);
        assert_eq!(f.as_object().unwrap().len(), 29);
    }

    /// Every `$Name` of a type names a shape, every error of a function is an error kind and every `schema` of a
    /// result names a kit schema.
    #[test]
    fn the_binding_api_references_resolve() {
        let d = binding_api();
        let shapes = d["shapes"].as_object().unwrap();
        let kinds: Vec<&str> = d["error_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["name"].as_str().unwrap())
            .collect();
        let check_type = |t: &str| {
            if let Some(rest) = t.strip_prefix('$') {
                let name = rest
                    .trim_end_matches('?')
                    .trim_end_matches("[]")
                    .trim_end_matches('?');
                assert!(shapes.contains_key(name), "type {t}: no shape {name}");
            }
        };
        for (name, s) in shapes {
            for k in ["keys", "optional_keys"] {
                for (_, t) in s.get(k).and_then(Value::as_object).into_iter().flatten() {
                    check_type(t.as_str().unwrap());
                }
            }
            assert!(!name.is_empty());
        }
        for (name, f) in d["functions"].as_object().unwrap() {
            for a in f["args"].as_array().unwrap() {
                check_type(a["type"].as_str().unwrap());
            }
            if let Some(t) = f["result"]["type"].as_str() {
                check_type(t);
            }
            if let Some(s) = f["result"]["schema"].as_str() {
                let file = s.split('#').next().unwrap();
                assert!(SCHEMAS.iter().any(|(n, _)| *n == file), "{name}: {s}");
            }
            for e in f["errors"].as_array().unwrap() {
                assert!(kinds.contains(&e.as_str().unwrap()), "{name}: error {e}");
            }
        }
        let members = d["machines"]["members"].as_array().unwrap();
        let names: Vec<&str> = members
            .iter()
            .map(|m| m["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["start", "step"]);
    }

    /// The error kind of each `Error` variant. An exhaustive match: a new variant fails to compile until it is mapped.
    fn kind_of(e: &Error) -> &'static str {
        match e {
            Error::Parse { .. } => "parse",
            Error::UnknownFormat(_) => "unknown_format",
            Error::Spec(_) => "spec",
            Error::Document(_) => "document",
            Error::FieldType(_) => "field_type",
            Error::Unsupported(_) => "unsupported",
            Error::Request(_) => "request",
            Error::Json(_) => "json",
        }
    }

    #[test]
    fn every_error_variant_maps_to_a_kind_of_the_binding_api() {
        let d = binding_api();
        let kinds: Vec<&str> = d["error_kinds"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| k["name"].as_str().unwrap())
            .collect();
        let all = [
            Error::parse(0, "r", "m"),
            Error::UnknownFormat("x".into()),
            Error::Spec("x".into()),
            Error::Document("x".into()),
            Error::field_type("x"),
            Error::Unsupported("x"),
            Error::Request("x".into()),
            Error::Json(serde_json::from_str::<u8>("x").unwrap_err()),
        ];
        for e in &all {
            assert!(kinds.contains(&kind_of(e)), "{e}");
        }
        for k in ["transport", "driver", "refused", "internal"] {
            assert!(kinds.contains(&k), "{k}");
        }
        assert_eq!(kinds.len(), 12);
    }

    #[test]
    fn every_mcp_tool_result_has_a_group_and_a_tier() {
        let s = schema("mcp_results.schema.json").unwrap();
        let defs = s["$defs"].as_object().unwrap();
        for (name, def) in defs {
            if name == "error_result" {
                assert!(def.get("x-group").is_none());
                continue;
            }
            let group = def["x-group"]
                .as_str()
                .unwrap_or_else(|| panic!("{name}: x-group"));
            assert!(
                ["files", "lookup", "doc", "radio-read", "radio-write"].contains(&group),
                "{name}"
            );
            let tier = def["x-tier"]
                .as_str()
                .unwrap_or_else(|| panic!("{name}: x-tier"));
            assert!(["read-only", "write"].contains(&tier), "{name}");
            if group == "radio-write" {
                assert_eq!(tier, "write", "{name}");
            } else {
                assert_eq!(tier, "read-only", "{name}");
            }
        }
        assert_eq!(defs.len(), 52);
    }

    #[test]
    fn synthetic_mcp_results_follow_their_definitions() {
        let check =
            |def: &str, v: Value| match validate_def("mcp_results.schema.json", def, &v, def) {
                Ok(()) => Vec::new(),
                Err(e) => vec![e.to_string()],
            };
        let err = json!({"content": [{"type": "text", "text": "no"}], "isError": true});
        assert!(check("error_result", err).is_empty());
        let not_err = json!({"content": [{"type": "text", "text": "no"}], "isError": false});
        assert!(!check("error_result", not_err).is_empty());
        let import =
            json!({"bytes": 3, "sha256": "0".repeat(64), "notes": [], "output": "out.bin"});
        assert!(check("file_import", import.clone()).is_empty());
        let mut with_data = import;
        with_data["data"] = json!("000102");
        assert!(!check("file_import", with_data).is_empty());
        let plan = json!({
            "kind": "dry-run",
            "events": [],
            "identity": {"model": "m", "firmware": "f", "size": 4},
            "image_size": 4,
            "sessions": [{"name": "backup", "path": "read", "read_blocks": 1, "write_blocks": 0}],
            "missing": ["live flag"],
            "partial_write": false,
            "variants": [],
            "variant_confirmed": false,
            "model_status": "verified",
            "allow_unverified": false,
            "compatibility": [],
            "preserve": {"kind": null, "sets": [], "kind_parts": null},
            "secret_views": [{"key": "k", "ranges": [{"offset": 0, "size": 2}]}],
            "allow_secret_change": false,
            "operator_values": [{"key": "u", "type": "uint", "min": 1, "max": 9, "required": true, "default": null, "step": "s", "rule": "r", "field": "f", "value": null}],
            "plan_token": "abc",
            "token_valid_seconds": 300,
            "file_sha256": "1".repeat(64),
        });
        assert!(check("radio_write_plan", plan.clone()).is_empty());
        let mut no_token = plan;
        no_token.as_object_mut().unwrap().remove("plan_token");
        assert!(!check("radio_write_plan", no_token).is_empty());
    }

    #[test]
    fn an_event_may_carry_decoded_fields() {
        let check = |v: Value| validate_def("machine_results.schema.json", "event", &v, "event");
        let plain = json!({"session": "read", "id": "e", "at_ms": 1, "hex": "0102"});
        check(plain.clone()).unwrap();
        let with = |decoded: Value| {
            let mut v = plain.clone();
            v["decoded"] = decoded;
            v
        };
        check(with(json!([
            {"field": "a.on", "bits": [3], "value": true},
            {"field": "a.mode", "bits": [0, 1], "value": 2}
        ])))
        .unwrap();
        for bad in [
            json!([]),
            json!([{"field": "a", "bits": [1], "value": true, "extra": 1}]),
            json!([{"field": "a", "bits": [1]}]),
            json!([{"field": "a", "bits": [1], "value": "x"}]),
            json!([{"field": "a", "bits": [1], "value": -1}]),
        ] {
            assert!(check(with(bad.clone())).is_err(), "{bad}");
        }
    }

    #[test]
    fn the_capture_tool_results_follow_their_definitions() {
        let check = |def: &str, v: Value| validate_def("mcp_results.schema.json", def, &v, def);
        let export = json!({"kind": "stream", "events": 3, "output": "o.pcapng", "cut_off": false, "cut_offset": null});
        check("capture_export", export.clone()).unwrap();
        let mut bad = export;
        bad["surplus"] = json!(1);
        assert!(check("capture_export", bad).is_err());
        let analysis_free = json!({"format": "pcapng", "kind": "packet", "events": 2, "cut_off": true, "cut_offset": 40, "output": null, "transcript": {}});
        check("capture_import", analysis_free.clone()).unwrap();
        validate_def(
            "cli_results.schema.json",
            "capture_import_result",
            &analysis_free,
            "capture_import_result",
        )
        .unwrap();
        let mut missing = analysis_free;
        missing.as_object_mut().unwrap().remove("events");
        assert!(check("capture_import", missing).is_err());
    }

    #[test]
    fn sample_results_of_the_lookup_and_edit_subcommands_and_tools_follow_their_definitions() {
        let finding =
            json!({"code": "dangling-reference", "severity": "error", "offset": 5, "region": "r"});
        let samples: Vec<(&str, &str, Value)> = vec![
            (
                "lookup",
                "lookup_key",
                json!({"count": 1, "entries": [{"dictionary": "p/d", "section": "s", "entry": {}}]}),
            ),
            (
                "search",
                "lookup_search",
                json!({"total": 1, "shown": 1, "hits": [{"dictionary": "p/d", "section": "s", "key": "k", "doc": "d"}]}),
            ),
            (
                "describe",
                "lookup_command",
                json!({"pack": "p", "code": "c", "command": null, "read_path": {}, "write_path": {}}),
            ),
            (
                "version",
                "lookup_version",
                json!({"kit_version": "0.1.0", "binding_api_version": "1.0.0", "schemas": {}, "packs": [{"id": "p"}]}),
            ),
            (
                "link",
                "lookup_link",
                json!({"pack": "p", "default_baud": 19200, "allowed_bauds": [19200], "data_bits": 8, "parity": "none", "stop_bits": 1, "flow_control": "none", "details": {}}),
            ),
            (
                "channel_lists",
                "doc_channel_lists",
                json!({"pack": "p", "lists": [{"list": "l", "path": "p", "address": "slot", "fixed_size": null, "create": true, "delete": true}]}),
            ),
            (
                "channels_get",
                "doc_channels_get",
                json!({"pack": "p", "list": "l", "count": 0, "columns": [], "entries": [], "locked": [{"slot": 1, "key": "k", "blocked_by": "m"}]}),
            ),
            (
                "channels_set",
                "doc_channels_set",
                json!({"list": "l", "slot": 1, "created": false, "changed": ["name"], "effects": [{"target": "t", "action": "set", "old": 1, "new": 2, "cause": "name"}], "applied": true, "findings": [], "document": {}}),
            ),
            (
                "channels_delete",
                "doc_channels_delete",
                json!({"list": "l", "removed": 1, "slots": [1], "applied": true, "findings": [], "document": {}}),
            ),
            (
                "channels_add",
                "doc_channels_add",
                json!({"list": "l", "slot": null, "changed": [], "effects": [], "applied": false, "findings": [finding.clone()], "document": null}),
            ),
            (
                "channels_duplicate",
                "doc_channels_duplicate",
                json!({"list": "l", "from": 1, "slot": 2, "applied": true, "findings": [], "document": {}}),
            ),
            (
                "channels_move",
                "doc_channels_move",
                json!({"list": "l", "from": 1, "to": 2, "applied": true, "findings": [], "document": {}}),
            ),
            (
                "channels_set_many",
                "doc_channels_set_many",
                json!({"list": "l", "entries": [{"slot": 1, "changed": ["name"], "effects": []}], "applied": true, "findings": [], "document": {}}),
            ),
            (
                "settings_get",
                "doc_settings_get",
                json!({"pack": "p", "setting": null, "settings": []}),
            ),
            (
                "settings_set",
                "doc_settings_set",
                json!({"setting": "s", "old": 1, "new": 2, "effects": [], "applied": false, "findings": [finding], "document": null}),
            ),
        ];
        for (cli, tool, v) in samples {
            validate_def("cli_results.schema.json", cli, &v, cli).unwrap();
            validate_def("mcp_results.schema.json", tool, &v, tool).unwrap();
            let mut bad = v.clone();
            bad.as_object_mut()
                .unwrap()
                .insert("surplus".into(), json!(1));
            if cli != "describe" {
                assert!(
                    validate_def("cli_results.schema.json", cli, &bad, cli).is_err(),
                    "{cli}"
                );
                assert!(
                    validate_def("mcp_results.schema.json", tool, &bad, tool).is_err(),
                    "{tool}"
                );
            }
            let mut missing = v;
            let first = missing.as_object().unwrap().keys().next().unwrap().clone();
            missing.as_object_mut().unwrap().remove(&first);
            assert!(
                validate_def("cli_results.schema.json", cli, &missing, cli).is_err(),
                "{cli}"
            );
        }
    }

    #[test]
    fn a_field_may_carry_presentation_data() {
        let check = |k: &str, v: Value| {
            let mut f = json!({"key": "r.f", "record": "r", "offset": 0, "size": 1, "type": "u8", "kind": "decoded",
                "evidence": "E", "source": ["capture"], "doc": "d"});
            if !k.is_empty() {
                f[k] = v;
            }
            validate_def("fields.schema.json", "field", &f, "field")
        };
        check("", Value::Null).unwrap();
        for (k, good, bad) in [
            ("label", json!("Name"), json!("")),
            ("display_unit", json!("MHz"), json!("")),
            ("group", json!("Audio"), json!(["Audio", "Tone"])),
            ("order", json!(-1), json!(1.5)),
            (
                "display_format",
                json!({"divisor": 1, "decimals": 9}),
                json!({"divisor": 0, "decimals": 0}),
            ),
            (
                "display_format",
                json!({"divisor": 1000, "decimals": 0}),
                json!({"divisor": 1, "decimals": 10}),
            ),
            (
                "display_format",
                json!({"divisor": 10, "decimals": 1}),
                json!({"divisor": 10}),
            ),
        ] {
            check(k, good).unwrap();
            assert!(check(k, bad.clone()).is_err(), "{k}: {bad}");
        }
    }

    #[test]
    fn a_table_a_member_list_and_a_reference_may_carry_limits_and_target_rules() {
        let marked = |mut v: Value, k: &str, x: &Value| {
            v["evidence"] = json!("E");
            v["source"] = json!(["capture"]);
            if !k.is_empty() {
                v[k] = x.clone();
            }
            v
        };
        let check = |def: &str, k: &str, x: &Value| {
            let base = match def {
                "table" => {
                    json!({"key": "t", "path": "l", "record": "r", "identity": "id", "id_field": "r.id"})
                }
                "field" => {
                    json!({"key": "r.members", "record": "r", "offset": 0, "size": 6, "type": "u8",
                    "kind": "decoded", "count": 6, "count_from": "r.n"})
                }
                _ => {
                    json!({"key": "m", "field": "m.target", "path": "l.*.members.*.target", "table": "t",
                    "on_delete": "drop"})
                }
            };
            validate_def("fields.schema.json", def, &marked(base, k, x), def)
        };
        for def in ["table", "field", "reference"] {
            check(def, "", &Value::Null).unwrap();
        }
        let eq = json!({"field": "c.mode", "op": "eq", "value": "FM"});
        for (def, k, good) in [
            ("table", "capacity", json!(1)),
            (
                "table",
                "capacity",
                json!([{"models": ["A"], "capacity": 64}]),
            ),
            (
                "table",
                "capacity",
                json!([{"models": ["A", "C"], "capacity": 64}, {"models": ["B"], "capacity": 128}]),
            ),
            (
                "table",
                "id_key",
                json!({"key": "slot", "min": 0, "max": 98}),
            ),
            (
                "field",
                "min_members",
                json!({"count": 2, "below": "refuse"}),
            ),
            (
                "field",
                "min_members",
                json!({"count": 1, "below": "fallback", "fallback": {"target": 1}}),
            ),
            (
                "field",
                "min_members",
                json!({"count": 1, "below": "fallback", "fallback": {"target": 0, "tag": 2}}),
            ),
            ("reference", "tag", json!({"field": "m.kind", "value": 0})),
            ("reference", "eligible", json!([eq.clone()])),
            (
                "reference",
                "eligible",
                json!([eq.clone(), {"field": "c.power", "op": "not_in", "values": [0, 1]}]),
            ),
        ] {
            check(def, k, &good).unwrap();
        }
        for (def, k, bad) in [
            ("table", "capacity", json!(0)),
            ("table", "capacity", json!("8")),
            ("table", "capacity", json!([])),
            ("table", "capacity", json!([64])),
            (
                "table",
                "capacity",
                json!({"models": ["A"], "capacity": 64}),
            ),
            ("table", "capacity", json!([{"capacity": 64}])),
            ("table", "capacity", json!([{"models": ["A"]}])),
            ("table", "capacity", json!([{"models": [], "capacity": 64}])),
            (
                "table",
                "capacity",
                json!([{"models": [""], "capacity": 64}]),
            ),
            (
                "table",
                "capacity",
                json!([{"models": ["A", "A"], "capacity": 64}]),
            ),
            (
                "table",
                "capacity",
                json!([{"models": ["A"], "capacity": 0}]),
            ),
            (
                "table",
                "capacity",
                json!([{"models": ["A"], "capacity": 64, "layouts": ["l"]}]),
            ),
            ("table", "id_key", json!("slot")),
            ("table", "id_key", json!({"min": 0, "max": 98})),
            ("table", "id_key", json!({"key": "slot", "max": 98})),
            ("table", "id_key", json!({"key": "slot", "min": 0})),
            (
                "table",
                "id_key",
                json!({"key": "slot", "min": "0", "max": 98}),
            ),
            (
                "table",
                "id_key",
                json!({"key": "slot", "min": 0, "max": 98, "step": 2}),
            ),
            ("field", "min_members", json!(1)),
            ("field", "min_members", json!({"count": 1})),
            (
                "field",
                "min_members",
                json!({"count": 0, "below": "refuse"}),
            ),
            ("field", "min_members", json!({"count": 1, "below": "drop"})),
            (
                "field",
                "min_members",
                json!({"count": 1, "below": "fallback"}),
            ),
            (
                "field",
                "min_members",
                json!({"count": 2, "below": "fallback", "fallback": {"target": 1}}),
            ),
            (
                "field",
                "min_members",
                json!({"count": 1, "below": "refuse", "fallback": {"target": 1}}),
            ),
            (
                "field",
                "min_members",
                json!({"count": 1, "below": "fallback", "fallback": {"tag": 1}}),
            ),
            ("reference", "tag", json!({"field": "m.kind"})),
            ("reference", "tag", json!({"field": "m.kind", "value": "a"})),
            ("reference", "eligible", json!([])),
            ("reference", "eligible", eq),
            (
                "reference",
                "eligible",
                json!([{"field": "c.mode", "op": "gt", "value": 1}]),
            ),
            (
                "reference",
                "eligible",
                json!([{"field": "c.mode", "op": "eq", "values": [1]}]),
            ),
            (
                "reference",
                "eligible",
                json!([{"field": "c.mode", "op": "in", "value": 1, "values": [1]}]),
            ),
        ] {
            assert!(check(def, k, &bad).is_err(), "{def} {k}: {bad}");
        }
        // the minimum needs the count of the field
        let scalar = json!({"key": "r.f", "record": "r", "offset": 0, "size": 1, "type": "u8", "kind": "decoded"});
        let minimum = json!({"count": 1, "below": "refuse"});
        let no_count = marked(scalar, "min_members", &minimum);
        assert!(validate_def("fields.schema.json", "field", &no_count, "field").is_err());
    }

    #[test]
    fn the_list_results_take_limits_and_the_targets_of_a_reference() {
        let lists = |limits: &Value| {
            let v = json!({"pack": "p", "lists": [{"list": "l", "path": "p", "address": "id", "fixed_size": null,
                "create": true, "delete": true, "limits": limits}]});
            validate_def("cli_results.schema.json", "channel_lists", &v, "cli")?;
            validate_def("mcp_results.schema.json", "doc_channel_lists", &v, "mcp")
        };
        for good in [
            json!({"capacity": 8}),
            json!({"minimum": 1}),
            json!({"capacity": 8, "minimum": 1}),
        ] {
            lists(&good).unwrap();
        }
        for bad in [
            json!({}),
            json!({"capacity": 0}),
            json!({"capacity": 8, "used": 1}),
        ] {
            assert!(lists(&bad).is_err(), "{bad}");
        }
        let reference = |v: &Value| {
            validate_def(
                "cli_results.schema.json",
                "column_reference",
                v,
                "reference",
            )
        };
        reference(&json!({"list": "l", "base": 1, "none": [0]})).unwrap();
        reference(&json!({"list": "l", "base": 1, "none": [], "keep": [255],
            "tag": {"key": "is_group", "value": true}}))
        .unwrap();
        let full = json!({"list": "l", "base": 0, "none": [], "target_key": "target",
            "tag": {"key": "kind", "value": "group"}, "name_key": "name",
            "eligible": [{"field": "mode", "op": "eq", "value": "FM", "values": null}]});
        reference(&full).unwrap();
        for (k, bad) in [
            ("list", Value::Null),
            ("base", json!(2)),
            ("tag", json!({"key": "kind"})),
            ("tag", json!({"key": "kind", "value": null})),
            ("keep", json!([])),
            ("eligible", json!([])),
            (
                "eligible",
                json!([{"field": "mode", "op": "eq", "value": "FM"}]),
            ),
            ("surplus", json!(1)),
        ] {
            let mut v = full.clone();
            v[k] = bad;
            assert!(reference(&v).is_err(), "{k}");
        }
        // the limits of the opened file, and the two keys of a column and of a setting
        let get = |limits: &Value, column: &Value| {
            let v = json!({"pack": "p", "list": "l", "count": 0, "columns": [column], "entries": [], "locked": [],
                "limits": limits});
            validate_def("cli_results.schema.json", "channels_get", &v, "cli")?;
            validate_def("mcp_results.schema.json", "doc_channels_get", &v, "mcp")
        };
        let settings = |setting: &Value| {
            let v = json!({"pack": "p", "setting": null, "settings": [setting]});
            validate_def("cli_results.schema.json", "settings_get", &v, "cli")?;
            validate_def("mcp_results.schema.json", "doc_settings_get", &v, "mcp")
        };
        let file = json!({"capacity": 128, "minimum": 1});
        get(&file, &json!({"key": "name"})).unwrap();
        assert!(get(&json!({"capacity": 0}), &json!({"key": "name"})).is_err());
        let members = json!({"key": "members", "references": [full], "limits": {"capacity": 6}});
        get(&file, &members).unwrap();
        settings(&members).unwrap();
        for (k, bad) in [
            ("references", json!(5)),
            ("references", json!([])),
            ("references", json!([{"list": "l"}])),
            ("limits", json!({})),
        ] {
            let mut v = members.clone();
            v[k] = bad;
            assert!(get(&file, &v).is_err(), "{k}");
            assert!(settings(&v).is_err(), "{k}");
        }
    }

    #[test]
    fn an_api_edit_case_takes_the_four_list_edits_and_a_request_error() {
        let check = |call: Value, outcome: Value| {
            let case = json!({"name": "n", "description": "d", "base": "b", "call": call, "outcome": outcome,
                "covers": ["add"], "schema_version": "1.1.0"});
            validate("api_edit_case.schema.json", &case, "case")
        };
        let bytes = json!({"kind": "bytes", "file": "f"});
        for good in [
            json!({"fn": "channels_add", "list": "l", "values": {}}),
            json!({"fn": "channels_add", "list": "l", "values": {}, "at": 0}),
            json!({"fn": "channels_duplicate", "list": "l", "slot": 1}),
            json!({"fn": "channels_duplicate", "list": "l", "slot": 1, "at": 2}),
            json!({"fn": "channels_move", "list": "l", "slot": 1, "to": 2}),
            json!({"fn": "channels_set_many", "list": "l", "items": [{"slot": 1, "values": {}}]}),
        ] {
            check(good.clone(), bytes.clone()).unwrap();
            check(good, json!({"kind": "error", "error": "request"})).unwrap();
        }
        for bad in [
            json!({"fn": "channels_add", "list": "l"}),
            json!({"fn": "channels_duplicate", "list": "l", "slot": 1, "to": 2}),
            json!({"fn": "channels_move", "list": "l", "slot": 1}),
            json!({"fn": "channels_set_many", "list": "l", "items": []}),
            json!({"fn": "channels_set_many", "list": "l", "items": [{"slot": 1}]}),
        ] {
            assert!(check(bad.clone(), bytes.clone()).is_err(), "{bad}");
        }
        let move_call = json!({"fn": "channels_move", "list": "l", "slot": 1, "to": 2});
        assert!(check(move_call, json!({"kind": "error"})).is_err());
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
    fn validate_def_checks_one_definition() {
        let ok = json!({"offset": 1, "length": 2, "region": "r"});
        validate_def("diff.schema.json", "byte_range", &ok, "range").unwrap();
        let zero = json!({"offset": 1, "length": 0, "region": "r"});
        let e = validate_def("diff.schema.json", "byte_range", &zero, "range").unwrap_err();
        assert!(e
            .to_string()
            .contains("range does not follow diff.schema.json byte_range"));
        assert!(validate_def("diff.schema.json", "nope", &ok, "x").is_err());
        assert!(validate_def("nope.schema.json", "x", &ok, "x").is_err());
    }

    #[test]
    fn validate_accepts_and_refuses() {
        let ok = json!({"id": "demo", "display_name": "Demo", "schema_version": "1.0.0", "formats": [], "field_types": []});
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

    #[test]
    fn the_rule_before_one_point_zero_needs_the_same_minor() {
        assert!(!compatible((0, 3, 0), (0, 4, 0)));
        assert!(compatible((0, 3, 27), (0, 3, 28)));
        assert!(compatible((0, 3, 28), (0, 3, 29)));
        assert!(compatible((0, 3, 29), (0, 3, 30)));
        assert!(!compatible((0, 5, 0), (0, 4, 0)));
    }

    #[test]
    fn the_protocol_schema_at_1_3_0_refuses_every_0_x_and_names_itself_in_a_refusal() {
        assert_eq!(schema_version("protocol.schema.json").unwrap(), "1.3.0");
        for v in ["1.0.0", "1.0.3", "1.1.0", "1.2.0", "1.3.0"] {
            check_schema_version(v, "protocol.schema.json", "protocol.json").unwrap();
        }
        for v in ["0.3.0", "0.3.33", "0.4.0", "1.4.0", "2.0.0"] {
            let e = check_schema_version(v, "protocol.schema.json", "protocol.json")
                .unwrap_err()
                .to_string();
            assert!(
                e.contains(
                    "the declared schema_version is not supported by protocol.schema.json 1.3.0"
                ) && !e.contains(v),
                "{e}"
            );
        }
    }

    #[test]
    fn a_schema_keeps_the_major_and_minor_rule() {
        assert!(check_schema_version("1.0.0", "version.schema.json", "v").is_ok());
        assert!(check_schema_version("0.1.0", "version.schema.json", "v").is_err());
    }

    #[test]
    fn a_support_report_follows_its_schema_and_holds_no_bytes_and_no_private_value() {
        let check = |v: &Value| validate("support_report.schema.json", v, "report");
        let file = json!({
            "schema_version": "1.0.0", "kit_version": "1.0.0",
            "pack": {"id": "toy", "spec_version": "1.0.0"}, "source": "file", "failure": null,
            "identity": {"model": "TOY1", "firmware": null, "size": 16}, "model_status": "unknown",
            "device_info": null,
            "findings": [{"code": "value", "severity": "error", "region": "toy", "offset": 3}],
            "unseen_values": [
                {"key": "toy.tail", "region": "toy.tail", "offset": 8, "size": 2, "content": "0a0b"},
                {"key": "toy.rec", "field": "toy.rec.raw", "region": "toy.recs", "offset": 12, "size": 1, "withheld": true}
            ],
            "unexplained_frames": [], "exchange": []
        });
        check(&file).unwrap();
        let mut radio = file.clone();
        radio["source"] = json!("radio");
        radio["device_info"] = json!([
            {"name": "boots", "type": "uint", "value": 3},
            {"name": "unit.serial", "redacted": true}
        ]);
        radio["unexplained_frames"] =
            json!([{"side": "radio", "reason": "not_planned", "at_ms": 5, "length": 4}]);
        radio["exchange"] = json!([
            {"at_ms": 1, "direction": "send", "length": 5, "gate": {"path": "read", "entry": "rd_ident"}},
            {"at_ms": 5, "direction": "recv", "length": 4, "step": null},
            {"at_ms": 9, "direction": "timeout", "length": 0}
        ]);
        check(&radio).unwrap();
        let mut session_in_file = radio.clone();
        session_in_file["source"] = json!("file");
        assert!(check(&session_in_file).is_err());
        for (at, key, value) in [
            ("/findings/0", "message", json!("m")),
            ("/unseen_values/1", "content", json!("00")),
            ("/device_info/1", "value", json!("x")),
            ("/unexplained_frames/0", "hex", json!("00")),
            ("/exchange/0", "hex", json!("00")),
            ("/exchange/1", "hex", json!("00")),
            ("/exchange/2", "hex", json!("00")),
        ] {
            let mut bad = radio.clone();
            bad.pointer_mut(at).unwrap()[key] = value;
            assert!(check(&bad).is_err(), "{at}/{key}");
        }
        // a failed session: a part that was not obtained is null, and only then
        let mut failed = radio.clone();
        failed["findings"] = Value::Null;
        failed["unseen_values"] = Value::Null;
        failed["identity"]["size"] = Value::Null;
        assert!(check(&failed).is_err());
        failed["failure"] = json!({
            "code": "machine-failed", "reason": "timeout", "step": "read_block",
            "missing": ["findings", "unseen_values"]
        });
        check(&failed).unwrap();
        let mut failed_file = file.clone();
        failed_file["failure"] = failed["failure"].clone();
        assert!(check(&failed_file).is_err());
        failed["failure"]["message"] = json!("m");
        assert!(check(&failed).is_err());
        let summary = json!({"source": "file", "output": "report.json"});
        validate_def("support_report.schema.json", "summary", &summary, "s").unwrap();
    }
}
