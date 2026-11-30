//! The document schema runner (ADR 0033 WP6, capability F38): the plain and the lossless export of every fixture of
//! `conformance/<pack>/` must validate against the generated schema of its format, and every invalid case of
//! `conformance/<pack>/schema/` must be refused with exactly its expected violations. A failure panics with the name of
//! the fixture or case and the path of the violation.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::doc_schema::ValidateOptions;
use rigpack_codec::{ExportMode, Kit};

use crate::files::{export, fixtures, json_file};

/// What [`run`] checked.
#[derive(Debug, Default, Clone, Copy)]
pub struct SchemaSummary {
    /// Exports (plain and lossless) that validated.
    pub exports: usize,
    /// Invalid cases that were refused with their expected violations.
    pub cases: usize,
}

/// The (path, keyword) pairs of a validation result, sorted.
pub fn violations_of(result: &Value) -> Vec<(String, String)> {
    result["violations"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|v| {
                    (
                        v["path"].as_str().unwrap_or_default().to_owned(),
                        v["keyword"].as_str().unwrap_or_default().to_owned(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Validate every fixture export and every invalid case of the pack tree at `root` through `kit`.
pub fn run(kit: &Kit, root: &Path, exts: &[&str]) -> SchemaSummary {
    let mut s = SchemaSummary::default();
    for (name, path) in fixtures(&root.join("files"), exts) {
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        let parsed = kit.parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        for (mode, lossless) in [(ExportMode::Plain, false), (ExportMode::Lossless, true)] {
            let doc = export(&parsed, mode);
            let opts = ValidateOptions {
                lossless,
                ..ValidateOptions::default()
            };
            let r = kit
                .validate_document(&doc, &opts)
                .unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(
                r["valid"] == true,
                "{name} ({}): the export does not validate: {:?}",
                if lossless { "lossless" } else { "plain" },
                r["violations"]
            );
            s.exports += 1;
        }
    }
    let dir = root.join("schema");
    let mut files: Vec<_> = match fs::read_dir(&dir) {
        Ok(rd) => rd.map(|e| e.unwrap().path()).collect(),
        Err(_) => Vec::new(),
    };
    files.retain(|p| p.extension().is_some_and(|e| e == "json"));
    files.sort();
    for p in files {
        let name = p.file_stem().unwrap().to_string_lossy().into_owned();
        let case = json_file(&p);
        rigpack_spec::schema::validate("schema_case.schema.json", &case, &name)
            .unwrap_or_else(|e| panic!("{e}"));
        let opts = ValidateOptions {
            format: Some(case["format"].as_str().unwrap().to_owned()),
            lossless: case["lossless"] == true,
            ..ValidateOptions::default()
        };
        let r = kit
            .validate_document(&case["document"], &opts)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        let want: BTreeSet<(String, String)> = case["violations"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                (
                    v["path"].as_str().unwrap().to_owned(),
                    v["keyword"].as_str().unwrap().to_owned(),
                )
            })
            .collect();
        let got = violations_of(&r);
        assert_eq!(
            got.iter().cloned().collect::<BTreeSet<_>>(),
            want,
            "{name}: the violations differ from the expected ones"
        );
        assert_eq!(
            got.len(),
            want.len(),
            "{name}: a violation is reported twice"
        );
        if let Some(m) = case["mutated"].as_str().filter(|m| !m.is_empty()) {
            assert!(
                !r.to_string().contains(m),
                "{name}: the result repeats the mutated value"
            );
        }
        s.cases += 1;
    }
    s
}
