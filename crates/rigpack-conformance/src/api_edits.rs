//! The edit API runner (SPEC R16, R21; ADR 0030): replays every case of `conformance/<pack>/api_edits/` through the
//! edit API of rigpack-codec, the way a shell calls it: the document of the fixture (lossless export) is built and
//! parsed again with the fixture as the file that holds its secrets, then the call runs. A case names a fixture of the
//! pack, one call and the outcome: the expected bytes (made by the fixture generator from its own facts) or the
//! expected refusal findings (code, severity, offset, region), with `applied` false and no document.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::edit_api::{self, Outcome};
use rigpack_codec::{ExportMode, ExportOptions, Kit};

use crate::files::json_file;

/// What a run covered, for the pack to assert on.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ApiEditsSummary {
    /// Cases replayed.
    pub cases: usize,
    /// Cases whose outcome is bytes.
    pub applied: usize,
    /// Cases whose outcome is a refusal.
    pub refused: usize,
    /// How many cases name each `covers` tag.
    pub covers: BTreeMap<String, usize>,
}

/// Replay every case of `root/api_edits/` (`root` is `conformance/<pack>/`) through `kit`.
pub fn run(kit: &Kit, root: &Path) -> ApiEditsSummary {
    let dir = root.join("api_edits");
    let mut cases: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    cases.sort();
    let mut s = ApiEditsSummary::default();
    for path in cases {
        let case = json_file(&path);
        let name = case["name"].as_str().unwrap_or("?").to_owned();
        rigpack_spec::schema::validate("api_edit_case.schema.json", &case, &name)
            .unwrap_or_else(|e| panic!("api edit case {name}: {e}"));
        run_case(kit, root, &dir, &name, &case);
        s.cases += 1;
        for c in case["covers"].as_array().unwrap() {
            *s.covers.entry(c.as_str().unwrap().to_owned()).or_default() += 1;
        }
        if case["outcome"]["kind"] == "bytes" {
            s.applied += 1;
        } else {
            s.refused += 1;
        }
    }
    s
}

/// The call of a case on the document of `base`.
/// The outcome of the call and the side effects it reported (a JSON list; empty for a delete).
fn call(kit: &Kit, base: &[u8], c: &Value) -> Result<(Outcome, Value), rigpack_spec::Error> {
    let parsed = kit.parse(base)?;
    let doc = parsed.export(ExportOptions {
        mode: ExportMode::Lossless,
    })?;
    let parsed = edit_api::parsed_document(kit, &doc, Some(base))?;
    let list = c["list"].as_str().unwrap_or_default();
    match c["fn"].as_str().unwrap() {
        "channels_set" => edit_api::channels_set(
            kit,
            &parsed,
            list,
            c["slot"].as_i64().unwrap(),
            &c["values"],
        )
        .map(|r| (r.outcome, serde_json::to_value(r.effects).unwrap())),
        "channels_delete" => {
            let slots: Vec<i64> = c["slots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_i64().unwrap())
                .collect();
            edit_api::channels_delete(kit, &parsed, list, &slots)
                .map(|r| (r.outcome, Value::Array(Vec::new())))
        }
        "settings_set" => {
            edit_api::settings_set(kit, &parsed, c["setting"].as_str().unwrap(), &c["value"])
                .map(|r| (r.outcome, serde_json::to_value(r.effects).unwrap()))
        }
        other => panic!("unknown call {other}"),
    }
}

fn run_case(kit: &Kit, root: &Path, dir: &Path, name: &str, case: &Value) {
    let base = fs::read(root.join(case["base"].as_str().unwrap()))
        .unwrap_or_else(|e| panic!("api edit case {name}: base: {e}"));
    let (out, effects) =
        call(kit, &base, &case["call"]).unwrap_or_else(|e| panic!("api edit case {name}: {e}"));
    let want = &case["outcome"];
    match want["kind"].as_str().unwrap() {
        "bytes" => {
            assert!(
                out.applied,
                "api edit case {name}: refused: {:?}",
                out.findings
            );
            assert!(out.findings.is_empty() && out.document.is_some());
            if let Some(want_effects) = want.get("effects") {
                assert_eq!(
                    &effects, want_effects,
                    "api edit case {name}: the reported side effects differ"
                );
            }
            let got = out.bytes.expect("bytes");
            let file = dir.join(want["file"].as_str().unwrap());
            let expected = fs::read(&file)
                .unwrap_or_else(|e| panic!("api edit case {name}: {}: {e}", file.display()));
            if got != expected {
                let at = got.iter().zip(&expected).position(|(x, y)| x != y);
                panic!(
                    "api edit case {name}: the edited bytes differ from {} (first difference at {at:?}, lengths {} and {})",
                    file.display(),
                    got.len(),
                    expected.len()
                );
            }
            // the result is a file of the pack: it parses and builds again byte for byte
            let again = kit
                .parse(&got)
                .unwrap_or_else(|e| panic!("api edit case {name}: the result does not parse: {e}"));
            let rebuilt = kit
                .build(&again)
                .unwrap_or_else(|e| panic!("api edit case {name}: the result does not build: {e}"));
            assert_eq!(rebuilt, got, "api edit case {name}: no round trip");
        }
        _ => {
            assert!(
                !out.applied && out.document.is_none() && out.bytes.is_none(),
                "api edit case {name}: expected a refusal"
            );
            let got: Vec<(String, String, usize, String)> = out
                .findings
                .iter()
                .map(|f| {
                    (
                        f.code.clone(),
                        serde_json::to_value(f.severity)
                            .unwrap()
                            .as_str()
                            .unwrap()
                            .to_owned(),
                        f.offset.unwrap_or(usize::MAX),
                        f.region.clone(),
                    )
                })
                .collect();
            let exp: Vec<(String, String, usize, String)> = want["findings"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| {
                    (
                        f["code"].as_str().unwrap().to_owned(),
                        f["severity"].as_str().unwrap().to_owned(),
                        f["offset"].as_u64().unwrap() as usize,
                        f["region"].as_str().unwrap().to_owned(),
                    )
                })
                .collect();
            assert_eq!(
                got, exp,
                "api edit case {name}: the refusal findings differ"
            );
        }
    }
}
