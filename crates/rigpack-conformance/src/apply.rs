//! The harness of the apply cases (SPEC R5.10, ADR 0053): every case directory of `conformance/<pack>/apply/` through
//! `Kit::apply`. A case has a `case.json` that names its base file (`base`), its configuration document (`config`) and
//! either the expected bytes and notes (`expect`, `notes`) or the words that the refusal must name (`refused`, no
//! bytes). A case may name pack options in `options`. The cases are made by `tools/make_fixtures.py` and
//! `tools/make_fixtures_toypacket.py`, from their own facts and not through the code under test.

use std::fs;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::notes::{build_json, notes_json};
use rigpack_codec::{ApplyOptions, ApplyOutcome, Kit, PackOptions};
use rigpack_spec::schema::validate_def;

use crate::files::{first_diff, json_file};

/// What a run replayed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApplySummary {
    pub cases: usize,
    pub applied: usize,
    pub refused: usize,
    /// The names of the cases, in order.
    pub names: Vec<String>,
}

fn text<'a>(spec: &'a Value, key: &str) -> Result<&'a str, String> {
    spec.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("case.json has no {key}"))
}

/// Run one case directory. `Ok(true)` when it expected bytes, `Ok(false)` when it expected a refusal.
pub fn run_case(kit: &Kit, dir: &Path) -> Result<bool, String> {
    let name = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    run_inner(kit, dir).map_err(|e| format!("apply case {name}: {e}"))
}

fn run_inner(kit: &Kit, dir: &Path) -> Result<bool, String> {
    let spec = json_file(&dir.join("case.json"));
    let base = fs::read(dir.join(text(&spec, "base")?)).map_err(|e| e.to_string())?;
    let base = kit.parse(&base).map_err(|e| e.to_string())?;
    let config = json_file(&dir.join(text(&spec, "config")?));
    let mut options = ApplyOptions::default();
    if let Some(o) = spec.get("options").and_then(Value::as_object) {
        let mut given = PackOptions::new();
        for (k, v) in o {
            given.insert(k.clone(), v.as_str().unwrap_or_default().to_owned());
        }
        options.options = given;
    }
    let result = kit.apply(&base, &config, &options);
    if let Some(words) = spec.get("refused").and_then(Value::as_array) {
        let msg = match result {
            Err(e) => e.to_string(),
            Ok(ApplyOutcome::Refused(f)) => f
                .iter()
                .map(|f| format!("{} {} {}", f.code, f.rule, f.message))
                .collect::<Vec<_>>()
                .join("; "),
            Ok(ApplyOutcome::Applied { .. }) => {
                return Err("expected a refusal, got bytes".into());
            }
        };
        for w in words.iter().filter_map(Value::as_str) {
            if !msg.contains(w) {
                return Err(format!("the refusal {msg:?} does not name {w:?}"));
            }
        }
        return Ok(false);
    }
    let (bytes, notes) = match result.map_err(|e| e.to_string())? {
        ApplyOutcome::Applied { bytes, notes } => (bytes, notes),
        ApplyOutcome::Refused(f) => {
            return Err(format!(
                "refused: {}",
                f.iter()
                    .map(|f| format!("{} {}", f.code, f.message))
                    .collect::<Vec<_>>()
                    .join("; ")
            ))
        }
    };
    let want = fs::read(dir.join(text(&spec, "expect")?)).map_err(|e| e.to_string())?;
    if bytes != want {
        let at = bytes.iter().zip(&want).position(|(a, b)| a != b);
        return Err(format!(
            "the bytes differ (sizes {} and {}, first difference at {at:?})",
            bytes.len(),
            want.len()
        ));
    }
    let expected = json_file(&dir.join(text(&spec, "notes")?));
    if let Some(d) = first_diff(&expected, &notes_json(&notes), "") {
        return Err(format!("the notes differ: {d}"));
    }
    validate_def(
        "build_result.schema.json",
        "build_facts",
        &build_json(&bytes, &notes),
        "the build result",
    )
    .map_err(|e| e.to_string())?;
    Ok(true)
}

/// Replay every case of `conformance/<pack>/apply/` (`root` is the pack's directory). Panics with the name of every
/// failing case.
pub fn run(kit: &Kit, root: &Path) -> ApplySummary {
    let mut s = ApplySummary::default();
    let mut failed = Vec::new();
    let rd = fs::read_dir(root.join("apply"))
        .unwrap_or_else(|e| panic!("no apply cases in {}: {e}", root.display()));
    let mut dirs: Vec<_> = rd
        .map(|e| e.unwrap().path())
        .filter(|p| p.is_dir())
        .collect();
    dirs.sort();
    for d in dirs {
        s.cases += 1;
        s.names
            .push(d.file_name().unwrap().to_string_lossy().into_owned());
        match run_case(kit, &d) {
            Ok(true) => s.applied += 1,
            Ok(false) => s.refused += 1,
            Err(e) => failed.push(e),
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(s.cases > 0, "no apply cases in {}", root.display());
    s
}
