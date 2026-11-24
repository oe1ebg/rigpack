//! The edit runner (SPEC R16, R21): replays every case of `conformance/<pack>/edits/` through [`Kit::edit`]. A case
//! names a fixture of the pack, a list of table edits and the outcome: the expected bytes (made by the fixture
//! generator from its own facts) or the expected refusal findings (code, severity, offset, region).

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde_json::Value;

use rigpack_codec::edit::{Edit, EditOutcome};
use rigpack_codec::Kit;

use crate::files::json_file;

/// What a run covered, for the pack to assert on.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EditsSummary {
    /// Cases replayed.
    pub cases: usize,
    /// Cases whose outcome is bytes.
    pub applied: usize,
    /// Cases whose outcome is a refusal.
    pub refused: usize,
    /// How many cases name each `covers` tag.
    pub covers: BTreeMap<String, usize>,
}

/// Replay every case of `root/edits/` (`root` is `conformance/<pack>/`) through `kit`.
pub fn run(kit: &Kit, root: &Path) -> EditsSummary {
    let dir = root.join("edits");
    let mut cases: Vec<_> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    cases.sort();
    let mut s = EditsSummary::default();
    for path in cases {
        let case = json_file(&path);
        let name = case["name"].as_str().unwrap_or("?").to_owned();
        rigpack_spec::schema::validate("edit_case.schema.json", &case, &name)
            .unwrap_or_else(|e| panic!("edit case {name}: {e}"));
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

fn run_case(kit: &Kit, root: &Path, dir: &Path, name: &str, case: &Value) {
    let base = fs::read(root.join(case["base"].as_str().unwrap()))
        .unwrap_or_else(|e| panic!("edit case {name}: base: {e}"));
    let parsed = kit
        .parse(&base)
        .unwrap_or_else(|e| panic!("edit case {name}: parse: {e}"));
    let edits: Vec<Edit> = case["edits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| Edit::from_json(e).unwrap_or_else(|e| panic!("edit case {name}: {e}")))
        .collect();
    let out = kit
        .edit(&parsed, &edits)
        .unwrap_or_else(|e| panic!("edit case {name}: {e}"));
    assert_eq!(
        parsed.bytes(),
        base.as_slice(),
        "edit case {name}: the input changed"
    );
    let want = &case["outcome"];
    match (want["kind"].as_str().unwrap(), out) {
        ("bytes", EditOutcome::Applied(a)) => {
            let file = dir.join(want["file"].as_str().unwrap());
            let expected = fs::read(&file)
                .unwrap_or_else(|e| panic!("edit case {name}: {}: {e}", file.display()));
            if a.bytes != expected {
                let at = a.bytes.iter().zip(&expected).position(|(x, y)| x != y);
                panic!(
                    "edit case {name}: the edited bytes differ from {} (first difference at {at:?}, lengths {} and {})",
                    file.display(),
                    a.bytes.len(),
                    expected.len()
                );
            }
            // the result is a file of the pack: it parses and builds again byte for byte
            let again = kit
                .parse(&a.bytes)
                .unwrap_or_else(|e| panic!("edit case {name}: the result does not parse: {e}"));
            let rebuilt = kit
                .build(&again)
                .unwrap_or_else(|e| panic!("edit case {name}: the result does not build: {e}"));
            assert_eq!(
                rebuilt, a.bytes,
                "edit case {name}: the result does not round-trip"
            );
        }
        ("refused", EditOutcome::Refused(found)) => {
            let got: Vec<(String, String, usize, String)> = found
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
            assert_eq!(got, exp, "edit case {name}: the refusal findings differ");
        }
        (kind, EditOutcome::Applied(_)) => {
            panic!("edit case {name}: expected {kind}, the edit was applied")
        }
        (kind, EditOutcome::Refused(f)) => {
            panic!("edit case {name}: expected {kind}, the edit was refused: {f:?}")
        }
    }
}
