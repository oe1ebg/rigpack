//! The result runner (SPEC R3, R5, R16): every result the kit returns for a fixture of a pack follows its kit schema
//! (`detect`, `info`, `regions`, `dump`, `diff`). A failure panics with the name of the fixture.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use rigpack_codec::diff::DiffOptions;
use rigpack_codec::dump::{dump_json, find_region, region_keys, regions_json};
use rigpack_codec::Kit;
use rigpack_spec::schema::{validate, validate_def};

/// What a run validated.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ResultsSummary {
    pub fixtures: usize,
    pub detects: usize,
    pub infos: usize,
    pub regions: usize,
    pub dumps: usize,
    /// Diff reports of a fixture against itself.
    pub same_diffs: usize,
    /// Diff reports of two fixtures of one format that differ.
    pub differing_diffs: usize,
}

/// Check `value` against the kit schema `schema` (the whole schema, or its definition `def`). Panics with `what` and
/// the reason when it does not follow.
pub fn assert_result(schema: &str, def: Option<&str>, value: &Value, what: &str) {
    let r = match def {
        Some(d) => validate_def(schema, d, value, what),
        None => validate(schema, value, what),
    };
    r.unwrap_or_else(|e| panic!("{e}"));
}

/// The byte files of `<root>/files/`: the files that have a `<name>.detect.json` sidecar, sorted by name.
fn byte_files(root: &Path) -> Vec<(String, PathBuf)> {
    let dir = root.join("files");
    let entries: Vec<PathBuf> = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .collect();
    let mut out: Vec<(String, PathBuf)> = Vec::new();
    for p in &entries {
        let file = p.file_name().unwrap().to_string_lossy().into_owned();
        let Some(stem) = file.strip_suffix(".detect.json") else {
            continue;
        };
        let bytes = entries
            .iter()
            .find(|q| {
                let n = q.file_name().unwrap().to_string_lossy();
                n.starts_with(&format!("{stem}.")) && !n.ends_with(".json")
            })
            .unwrap_or_else(|| panic!("{stem}: no byte file next to its detect.json"));
        out.push((stem.to_owned(), bytes.clone()));
    }
    out.sort();
    assert!(!out.is_empty(), "no fixtures in {}", dir.display());
    out
}

/// Validate the results of every file fixture of the pack in `root` (`conformance/<pack>/`): `detect`, `info`,
/// `regions`, `dump` of every region key, and `diff` of each fixture against itself and of two fixtures of one
/// format that differ. Panics with the fixture's name on a failure.
pub fn run(kit: &Kit, root: &Path) -> ResultsSummary {
    let mut s = ResultsSummary::default();
    let mut by_format: BTreeMap<String, Vec<(String, Vec<u8>)>> = BTreeMap::new();
    for (name, path) in byte_files(root) {
        let bytes = fs::read(&path).unwrap_or_else(|e| panic!("{name}: {e}"));
        s.fixtures += 1;
        let (pack, _, detected) = kit.detect(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_result(
            "detect.schema.json",
            None,
            &serde_json::to_value(&detected).unwrap(),
            &format!("{name}: detect"),
        );
        s.detects += 1;
        let parsed = kit.parse(&bytes).unwrap_or_else(|e| panic!("{name}: {e}"));
        let info = parsed
            .info()
            .unwrap_or_else(|e| panic!("{name}: info: {e}"));
        assert_result("info.schema.json", None, &info, &format!("{name}: info"));
        s.infos += 1;

        let views = kit
            .views(&parsed)
            .unwrap_or_else(|e| panic!("{name}: views: {e}"));
        let spec = pack.spec();
        let rows = regions_json(spec, &views).unwrap_or_else(|e| panic!("{name}: regions: {e}"));
        for row in rows.as_array().unwrap() {
            assert_result(
                "dump.schema.json",
                Some("region_info"),
                row,
                &format!("{name}: regions {}", row["key"]),
            );
        }
        s.regions += 1;
        for key in region_keys(spec, &views) {
            let dump = find_region(spec, &views, &key)
                .unwrap_or_else(|e| panic!("{name}: dump {key}: {e}"));
            assert_result(
                "dump.schema.json",
                Some("region_dump"),
                &dump_json(&dump),
                &format!("{name}: dump {key}"),
            );
            s.dumps += 1;
        }

        let same = kit
            .diff(&parsed, &parsed, &DiffOptions::default())
            .unwrap_or_else(|e| panic!("{name}: diff against itself: {e}"));
        assert!(!same.differs(), "{name}: a file differs from itself");
        assert_result(
            "diff.schema.json",
            None,
            &same.to_json(),
            &format!("{name}: diff against itself"),
        );
        s.same_diffs += 1;
        by_format
            .entry(parsed.detected().format.clone())
            .or_default()
            .push((name, bytes));
    }
    for (format, files) in &by_format {
        for pair in files.windows(2) {
            let ((a_name, a), (b_name, b)) = (&pair[0], &pair[1]);
            if a == b {
                continue;
            }
            let what = format!("{a_name} against {b_name} ({format})");
            let (old, new) = (kit.parse(a).unwrap(), kit.parse(b).unwrap());
            let report = kit
                .diff(&old, &new, &DiffOptions::default())
                .unwrap_or_else(|e| panic!("{what}: {e}"));
            let json = report.to_json();
            assert_eq!(json["differs"], Value::Bool(report.differs()), "{what}");
            assert_result("diff.schema.json", None, &json, &format!("{what}: diff"));
            s.differing_diffs += 1;
        }
    }
    assert!(
        s.differing_diffs > 0,
        "no two fixtures of one format differ in {}",
        root.display()
    );
    s
}
