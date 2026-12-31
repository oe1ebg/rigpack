//! The harness of the convert and template cases (SPEC R16, ADR 0018): every case directory of
//! `conformance/<pack>/convert/` and `conformance/<pack>/template/` through a [`Kit`]. A case has a `case.json` that
//! names its operation (`merge`, `defaults` or `convert`), its inputs and either the expected bytes and the expected
//! notes (`expect`, `notes`) or the words an error must name (`refused`, no bytes). A `convert` case may give the
//! options of the target pack (`options`, an object of text values, ADR 0047) and the summary of its notes
//! (`summary`, a list of texts that must equal `rigpack_codec::notes::summary`) and the key of the rule to run
//! (`rule`, when the pack has several rules between the same two formats). The cases are made by
//! `tools/make_fixtures.py`, from its own facts and not through the code under test.

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use rigpack_codec::defaults::Params;
use rigpack_codec::notes::{build_json, convert_json, notes_json, summary};
use rigpack_codec::{ConvertBase, Kit, PackOptions};

use crate::files::{first_diff, json_file};
use rigpack_spec::schema::{validate, validate_def};

/// What a run replayed.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ConvertSummary {
    pub cases: usize,
    pub merges: usize,
    pub defaults: usize,
    pub converts: usize,
    pub refused: usize,
}

fn text<'a>(spec: &'a Value, key: &str) -> Result<&'a str, String> {
    spec.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("case.json has no {key}"))
}

fn params(v: Option<&Value>) -> Params {
    v.and_then(Value::as_object)
        .map(|m: &Map<String, Value>| m.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}

/// The options of a case: an object of text values (none: the defaults of the pack).
fn options(v: Option<&Value>) -> Result<PackOptions, String> {
    let Some(v) = v else {
        return Ok(PackOptions::new());
    };
    let map = v.as_object().ok_or("options is not an object")?;
    map.iter()
        .map(|(k, v)| {
            let s = v
                .as_str()
                .ok_or_else(|| format!("option {k} is not text"))?;
            Ok((k.clone(), s.to_owned()))
        })
        .collect()
}

/// Run one case directory. `Ok` with the operation name, or `Err` with a message that names the case.
pub fn run_case(kit: &Kit, dir: &Path) -> Result<&'static str, String> {
    let name = dir
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    run_inner(kit, dir).map_err(|e| format!("case {name}: {e}"))
}

fn run_inner(kit: &Kit, dir: &Path) -> Result<&'static str, String> {
    let spec = json_file(&dir.join("case.json"));
    let read = |key: &str| -> Result<Vec<u8>, String> {
        let f = text(&spec, key)?;
        fs::read(dir.join(f)).map_err(|e| format!("{f}: {e}"))
    };
    let doc = |key: &str| -> Result<Value, String> { Ok(json_file(&dir.join(text(&spec, key)?))) };
    let (op, result) = match text(&spec, "op")? {
        "merge" => {
            let template = kit.parse(&read("template")?).map_err(|e| e.to_string())?;
            (
                "merge",
                kit.merge_into_template(&template, &doc("document")?),
            )
        }
        "defaults" => (
            "defaults",
            kit.build_from_defaults(
                text(&spec, "pack")?,
                text(&spec, "format")?,
                text(&spec, "model")?,
                &params(spec.get("params")),
                &doc("document")?,
            ),
        ),
        "convert" => {
            let source = kit.parse(&read("source")?).map_err(|e| e.to_string())?;
            let base = &spec["base"];
            let (pack, format) = (text(&spec, "target_pack")?, text(&spec, "target_format")?);
            let given = options(spec.get("options"))?;
            let rule = spec.get("rule").and_then(Value::as_str);
            let r = if let Some(d) = base.get("defaults") {
                let p = params(d.get("params"));
                let base = ConvertBase::Defaults {
                    model: text(d, "model")?,
                    params: &p,
                };
                kit.convert_with_options(&source, pack, format, rule, &base, &given)
            } else {
                let t = fs::read(dir.join(text(base, "template")?)).map_err(|e| e.to_string())?;
                let t = kit.parse(&t).map_err(|e| e.to_string())?;
                let p = params(base.get("params"));
                let base = ConvertBase::Template(&t, &p);
                kit.convert_with_options(&source, pack, format, rule, &base, &given)
            };
            ("convert", r)
        }
        other => return Err(format!("unknown operation {other:?}")),
    };
    if let Some(words) = spec.get("refused").and_then(Value::as_array) {
        let Err(e) = result else {
            return Err("expected a refusal, got bytes".into());
        };
        let msg = e.to_string();
        for w in words.iter().filter_map(Value::as_str) {
            if !msg.contains(w) {
                return Err(format!("the refusal {msg:?} does not name {w:?}"));
            }
        }
        return Ok(op);
    }
    let (bytes, notes) = result.map_err(|e| e.to_string())?;
    let want = read("expect")?;
    if bytes != want {
        let at = bytes.iter().zip(&want).position(|(a, b)| a != b);
        return Err(format!(
            "the bytes differ from {} (sizes {} and {}, first difference at {at:?})",
            text(&spec, "expect")?,
            bytes.len(),
            want.len()
        ));
    }
    let expected = doc("notes")?;
    let got = notes_json(&notes);
    if let Some(d) = first_diff(&expected, &got, "") {
        return Err(format!("the notes differ: {d}"));
    }
    if let Some(want) = spec.get("summary") {
        let got = Value::from(summary(&notes));
        if let Some(d) = first_diff(want, &got, "summary") {
            return Err(format!("the summary of the notes differs: {d}"));
        }
    }
    // the result as the bindings return it follows its kit schema
    if op == "convert" {
        let (pack, format) = (text(&spec, "target_pack")?, text(&spec, "target_format")?);
        validate(
            "convert.schema.json",
            &convert_json(pack, format, &bytes, &notes),
            "the convert result",
        )
    } else {
        validate_def(
            "build_result.schema.json",
            "build_facts",
            &build_json(&bytes, &notes),
            "the build result",
        )
    }
    .map_err(|e| e.to_string())?;
    Ok(op)
}

/// Replay every case of `conformance/<pack>/convert/` and `conformance/<pack>/template/` (`root` is the pack's
/// directory). Panics with the name of every failing case.
pub fn run(kit: &Kit, root: &Path) -> ConvertSummary {
    let mut s = ConvertSummary::default();
    let mut failed = Vec::new();
    for sub in ["template", "convert"] {
        let Ok(rd) = fs::read_dir(root.join(sub)) else {
            continue;
        };
        let mut dirs: Vec<_> = rd
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for d in dirs {
            s.cases += 1;
            match run_case(kit, &d) {
                Ok(op) => {
                    match op {
                        "merge" => s.merges += 1,
                        "defaults" => s.defaults += 1,
                        _ => s.converts += 1,
                    }
                    if json_file(&d.join("case.json")).get("refused").is_some() {
                        s.refused += 1;
                    }
                }
                Err(e) => failed.push(e),
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
    assert!(
        s.cases > 0,
        "no convert or template cases in {}",
        root.display()
    );
    s
}
