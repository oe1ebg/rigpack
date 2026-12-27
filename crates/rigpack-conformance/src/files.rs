//! The conformance file runner: every fixture of `conformance/<pack>/files/` and `conformance/<pack>/check/` through
//! a kit, the normalisation cases of `conformance/<pack>/normalisation/` (when the pack has them) and the manifest
//! entries of the pack. A failure panics with the fixture's name and, for documents, the path of the first difference.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Value};

use rigpack_codec::format::walker::{b64z_decode, hex};
use rigpack_codec::normalise;
use rigpack_codec::secrets::SecretsSource;
use rigpack_codec::yaml;
use rigpack_codec::{ExportMode, ExportOptions, ImportOptions, Kit, Parsed, Report, Severity};

/// A JSON file, parsed; panics with the path when it cannot be read or parsed.
pub fn json_file(p: &Path) -> Value {
    let bytes = fs::read(p).unwrap_or_else(|e| panic!("{}: {e}", p.display()));
    serde_json::from_slice(&bytes).unwrap_or_else(|e| panic!("{}: {e}", p.display()))
}

/// (name, bytes file) of every fixture of a directory, by extension, sorted by name. Panics when there is none.
pub fn fixtures(dir: &Path, exts: &[&str]) -> Vec<(String, PathBuf)> {
    let mut v: Vec<(String, PathBuf)> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| exts.contains(&p.extension().and_then(|e| e.to_str()).unwrap_or_default()))
        .map(|p| (p.file_stem().unwrap().to_string_lossy().into_owned(), p))
        .collect();
    v.sort();
    assert!(!v.is_empty(), "no fixtures in {}", dir.display());
    v
}

/// The sidecar of a bytes file: the file with its extension replaced by `ext` (for example `plain.json`).
pub fn sidecar(bytes_path: &Path, ext: &str) -> Value {
    json_file(&bytes_path.with_extension(ext))
}

/// A document with every `b64z` entry replaced by its decoded bytes (`decoded_hex`): the zlib stream is not compared
/// as text, because two encoders make different streams of the same bytes.
pub fn b64z_normalised(v: &Value) -> Value {
    match v {
        Value::Object(m) => {
            let mut out = serde_json::Map::new();
            for (k, x) in m {
                match (k.as_str(), x.as_str()) {
                    ("b64z", Some(text)) => {
                        let raw = b64z_decode(text).unwrap_or_else(|e| panic!("b64z: {e}"));
                        out.insert("decoded_hex".into(), hex(&raw).into());
                    }
                    _ => {
                        out.insert(k.clone(), b64z_normalised(x));
                    }
                }
            }
            Value::Object(out)
        }
        Value::Array(a) => Value::Array(a.iter().map(b64z_normalised).collect()),
        other => other.clone(),
    }
}

/// The first path where two documents differ (`.key` and `[index]` steps from the root), or `None`.
pub fn first_diff(a: &Value, b: &Value, path: &str) -> Option<String> {
    match (a, b) {
        (Value::Object(x), Value::Object(y)) => {
            for k in x.keys().chain(y.keys()) {
                let p = format!("{path}.{k}");
                match (x.get(k), y.get(k)) {
                    (Some(l), Some(r)) => {
                        if let Some(d) = first_diff(l, r, &p) {
                            return Some(d);
                        }
                    }
                    (l, r) => return Some(format!("{p}: {l:?} against {r:?}")),
                }
            }
            None
        }
        (Value::Array(x), Value::Array(y)) if x.len() == y.len() => x
            .iter()
            .zip(y)
            .enumerate()
            .find_map(|(i, (l, r))| first_diff(l, r, &format!("{path}[{i}]"))),
        _ if a == b => None,
        _ => Some(format!("{path}: {a} against {b}")),
    }
}

/// `Ok` when the documents are equal, else `what` and the path of the first difference.
pub fn same(got: &Value, want: &Value, what: &str) -> Result<(), String> {
    match first_diff(got, want, "") {
        Some(d) => Err(format!("{what}: {d}")),
        None => Ok(()),
    }
}

/// Panics with `what` and the path of the first difference when the documents differ.
pub fn assert_same(got: &Value, want: &Value, what: &str) {
    if let Err(e) = same(got, want, what) {
        panic!("{e}");
    }
}

/// A document of a parsed file in the given mode, with default options otherwise.
pub fn export(parsed: &Parsed, mode: ExportMode) -> Value {
    parsed.export(ExportOptions { mode }).unwrap()
}

/// The plain document of a parsed file as the kit exports it: the configuration form (R5.3). [`export`] gives the full
/// plain form that the kit reads inside.
pub fn kit_export(kit: &Kit, parsed: &Parsed) -> Value {
    kit.export(
        parsed,
        ExportOptions {
            mode: ExportMode::Plain,
        },
        &Default::default(),
    )
    .unwrap()
}

/// An import of `doc` through `kit` with the secrets from `secrets` and default options otherwise.
pub fn import_with(
    kit: &Kit,
    doc: &Value,
    secrets: SecretsSource,
) -> rigpack_codec::Result<Vec<u8>> {
    kit.import(
        doc,
        &ImportOptions {
            secrets,
            ..ImportOptions::default()
        },
    )
}

/// One finding as the fixtures list it: code, severity, rule, offset, region.
pub type Row = (String, String, String, Option<usize>, String);

/// The findings of a report as rows.
pub fn rows(r: &Report) -> Vec<Row> {
    r.findings
        .iter()
        .map(|f| {
            (
                f.code.clone(),
                format!("{:?}", f.severity).to_lowercase(),
                f.rule.clone(),
                f.offset,
                f.region.clone(),
            )
        })
        .collect()
}

/// The findings of a `findings.json` sidecar as rows.
pub fn expected_rows(v: &Value) -> Vec<Row> {
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["code"].as_str().unwrap().to_owned(),
                f["severity"].as_str().unwrap().to_owned(),
                f["rule"].as_str().unwrap().to_owned(),
                f["offset"].as_u64().map(|n| n as usize),
                f["region"].as_str().unwrap().to_owned(),
            )
        })
        .collect()
}

/// The document path of each finding of a report, in the order of [`rows`] (`None` when a finding has none).
pub fn paths(r: &Report) -> Vec<Option<String>> {
    r.findings.iter().map(|f| f.path.clone()).collect()
}

/// The document path of each finding of a `findings.json` sidecar, in the order of [`expected_rows`].
pub fn expected_paths(v: &Value) -> Vec<Option<String>> {
    v["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["path"].as_str().map(str::to_owned))
        .collect()
}

/// The number of files under `dir`, in every subdirectory.
pub fn count_files(dir: &Path) -> usize {
    fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .map(|p| if p.is_dir() { count_files(&p) } else { 1 })
        .sum()
}

/// What a run covered, for the pack to assert on.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FilesSummary {
    /// Fixtures of `files/`.
    pub files: usize,
    /// Mutants of `check/`.
    pub mutants: usize,
    /// Radio documents (`*.plain.json` of `files/`) that were checked.
    pub documents: usize,
    /// Normalisation cases (0 when the pack has no `normalisation/`).
    pub normalisation: usize,
    /// Manifest entries of the pack (equal to the files under `conformance/<pack>/`).
    pub manifest: usize,
    /// Files of `edits/` (table edit cases and their expected bytes; 0 when the pack has none).
    pub edit_files: usize,
    /// The findings over every fixture and mutant, by code.
    pub findings: BTreeMap<String, usize>,
}

/// The file runner of one pack.
struct Runner<'a> {
    kit: &'a Kit,
    root: &'a Path,
}

/// Run every generic conformance check of one pack: `kit` holds the pack, `root` is its fixture directory
/// `conformance/<pack>/` (the directory name is the pack id), `exts` are the extensions of its byte files.
pub fn run(kit: &Kit, root: &Path, exts: &[&str]) -> FilesSummary {
    let r = Runner { kit, root };
    kit.validate().unwrap();
    let mut s = FilesSummary::default();
    for (name, path) in fixtures(&root.join("files"), exts) {
        let bytes = fs::read(&path).unwrap();
        r.detection(&name, &path, &bytes);
        r.documents(&name, &path, &bytes);
        r.secrets(&name, &path, &bytes);
        r.clean(&name, &bytes);
        s.files += 1;
    }
    for dir in ["files", "check"] {
        for (name, path) in fixtures(&root.join(dir), exts) {
            let bytes = fs::read(&path).unwrap();
            let report = r.check(dir, &name, &path, &bytes);
            for f in &report.findings {
                *s.findings.entry(f.code.clone()).or_default() += 1;
            }
            if dir == "check" {
                r.mutant(&name, &path, &bytes);
                s.mutants += 1;
            }
        }
    }
    s.documents = r.documents_checked();
    s.normalisation = r.normalisation();
    s.manifest = r.manifest();
    let edits = root.join("edits");
    s.edit_files = if edits.is_dir() {
        count_files(&edits)
    } else {
        0
    };
    s
}

impl Runner<'_> {
    fn pack_id(&self) -> String {
        self.root
            .canonicalize()
            .unwrap_or_else(|e| panic!("{}: {e}", self.root.display()))
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn import(&self, doc: &Value, secrets: SecretsSource) -> rigpack_codec::Result<Vec<u8>> {
        import_with(self.kit, doc, secrets)
    }

    /// Detection by content against the `detect.json` sidecar; the result follows `detect.schema.json`.
    fn detection(&self, name: &str, path: &Path, bytes: &[u8]) {
        let want = sidecar(path, "detect.json");
        let (pack, format, d) = self
            .kit
            .detect(bytes)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(pack.id(), want["pack"], "{name}");
        assert_eq!(format.key(), want["format"], "{name}");
        assert_eq!(d.layout, want["layout"], "{name}");
        assert_eq!(d.radio, want["radio"], "{name}");
        assert_eq!(d.size, want["size"].as_u64().unwrap() as usize, "{name}");
        assert_eq!(d.model.as_deref(), want["model"].as_str(), "{name}");
        assert_eq!(
            serde_json::to_value(d.model_status).unwrap(),
            want["model_status"],
            "{name}"
        );
        // by content, never by file name: the bytes under another name are the same file
        assert_eq!(
            self.kit.parse(bytes).unwrap().detected().format,
            want["format"],
            "{name}"
        );
        let v = serde_json::to_value(&d).unwrap();
        assert_schema("detect.schema.json", &v, &format!("{name}: detect"));
    }

    /// The plain and lossless documents (after b64z normalisation), parse -> build and the secrets document.
    fn documents(&self, name: &str, path: &Path, bytes: &[u8]) {
        let parsed = self.kit.parse(bytes).unwrap();
        assert_same(
            &b64z_normalised(&kit_export(self.kit, &parsed)),
            &b64z_normalised(&sidecar(path, "plain.json")),
            &format!("{name}: plain document"),
        );
        assert_same(
            &b64z_normalised(&export(&parsed, ExportMode::Lossless)),
            &b64z_normalised(&sidecar(path, "lossless.json")),
            &format!("{name}: lossless document"),
        );
        assert_eq!(
            self.kit.build(&parsed).unwrap(),
            bytes,
            "{name}: parse -> build"
        );
        assert_eq!(
            parsed.secrets_document().unwrap(),
            sidecar(path, "secrets.json"),
            "{name}: secrets document"
        );
        // a plain export of a slot table applies over its own file to the same bytes (R5.10); another format keeps the
        // round trip: a plain export imports to a file with the same plain document
        let spec = self.kit.pack(&parsed.detected().pack).unwrap().spec();
        let plain = kit_export(self.kit, &parsed);
        let slots = spec
            .tables
            .iter()
            .any(|t| t.identity == rigpack_spec::Identity::Slot && plain.get(&t.path).is_some());
        if slots {
            match self.kit.apply(&parsed, &plain, &Default::default()) {
                Ok(rigpack_codec::ApplyOutcome::Applied { bytes: built, .. }) => {
                    assert_eq!(
                        built, bytes,
                        "{name}: apply of the plain export over its file"
                    );
                    return;
                }
                Ok(rigpack_codec::ApplyOutcome::Refused(f)) => {
                    panic!("{name}: apply refused: {f:?}")
                }
                // a format with a form that apply has no rule for keeps the round trip
                Err(e) if e.to_string().contains("attribute table") => {}
                Err(e) => panic!("{name}: apply: {e}"),
            }
        }
        let plain = export(&parsed, ExportMode::Plain);
        let rebuilt = self
            .import(&plain, SecretsSource::Original(parsed.secrets()))
            .unwrap_or_else(|e| panic!("{name}: plain import: {e}"));
        let again = self
            .kit
            .parse(&rebuilt)
            .unwrap_or_else(|e| panic!("{name}: plain import: {e}"));
        let (mut a, mut b) = (plain, export(&again, ExportMode::Plain));
        for d in [&mut a, &mut b] {
            d.as_object_mut().unwrap().remove("source");
        }
        assert_same(&a, &b, &format!("{name}: plain import"));
    }

    /// The lossless export imports back to the same bytes with secrets from the secrets document, from the original,
    /// through JSON text and through YAML; without secrets it is refused.
    fn secrets(&self, name: &str, path: &Path, bytes: &[u8]) {
        let parsed = self.kit.parse(bytes).unwrap();
        let doc = export(&parsed, ExportMode::Lossless);
        let secrets = sidecar(path, "secrets.json");
        let original = || SecretsSource::Original(parsed.secrets());
        let has_secrets = secrets["secrets"]
            .as_object()
            .is_some_and(|m| !m.is_empty());
        assert_eq!(
            self.import(&doc, SecretsSource::Document(secrets)).unwrap(),
            bytes,
            "{name}: secrets from the secrets document"
        );
        assert_eq!(
            self.import(&doc, original()).unwrap(),
            bytes,
            "{name}: secrets from the original"
        );
        let back: Value = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        assert_eq!(
            self.import(&back, original()).unwrap(),
            bytes,
            "{name}: through JSON text"
        );
        let from_yaml = yaml::document_from_yaml(&yaml::document_to_yaml(&doc))
            .unwrap_or_else(|e| panic!("{name}: YAML: {e}"));
        assert_eq!(
            self.import(&from_yaml, original()).unwrap(),
            bytes,
            "{name}: through YAML"
        );
        if has_secrets {
            let e = self
                .import(&doc, SecretsSource::Refuse)
                .expect_err("an import without secrets is refused")
                .to_string();
            assert!(e.contains("redacted"), "{name}: {e}");
            // a secrets document of another file does not fill the markers of this one
            let radio = parsed.detected().radio.clone();
            let wrong = json!({"radio": radio, "secrets": {"settings.other": 1}});
            assert!(
                self.import(&doc, SecretsSource::Document(wrong)).is_err(),
                "{name}: secrets of another file"
            );
        }
    }

    /// A clean fixture has no round-trip finding and no notes.
    fn clean(&self, name: &str, bytes: &[u8]) {
        let report = self.kit.check(bytes).unwrap();
        assert!(report.notes.is_empty(), "{name}: {:?}", report.notes);
        assert!(
            report.findings.iter().all(|f| f.code != "round-trip"),
            "{name}: round-trip finding"
        );
    }

    /// The findings equal `findings.json`, and the report follows `check_report.schema.json`.
    fn check(&self, dir: &str, name: &str, path: &Path, bytes: &[u8]) -> Report {
        let want = sidecar(path, "findings.json");
        let report = self
            .kit
            .check(bytes)
            .unwrap_or_else(|e| panic!("{dir}/{name}: {e}"));
        assert_eq!(rows(&report), expected_rows(&want), "{dir}/{name}");
        assert_eq!(paths(&report), expected_paths(&want), "{dir}/{name}: path");
        assert_eq!(want["case"], name, "{dir}/{name}");
        assert_report(&report, &format!("{dir}/{name}"));
        report
    }

    /// A mutant is made from a clean fixture (warnings only) and differs from it.
    fn mutant(&self, name: &str, path: &Path, bytes: &[u8]) {
        let want = sidecar(path, "findings.json");
        let base = want["base"].as_str().unwrap();
        let ext = path.extension().unwrap().to_str().unwrap();
        let base_path = self.root.join("files").join(format!("{base}.{ext}"));
        let clean = sidecar(&base_path, "findings.json");
        assert!(
            expected_rows(&clean).iter().all(|r| r.1 == "warning"),
            "{name}: base {base} is clean"
        );
        let base_bytes =
            fs::read(&base_path).unwrap_or_else(|e| panic!("{}: {e}", base_path.display()));
        assert_ne!(bytes, base_bytes, "{name}: a mutant differs from its base");
    }

    /// Every `*.plain.json` of `files/` is checked as a radio document. The number of documents.
    fn documents_checked(&self) -> usize {
        let mut docs = 0;
        for entry in fs::read_dir(self.root.join("files")).unwrap() {
            let path = entry.unwrap().path();
            if !path.to_string_lossy().ends_with(".plain.json") {
                continue;
            }
            let report = self.kit.check(&fs::read(&path).unwrap()).unwrap();
            assert!(report.format.is_none(), "{}", path.display());
            // a pack without a document rule says so, a pack with one does not
            let id = self.pack_id();
            let has_rules = self.kit.pack(&id).is_some_and(|p| {
                p.check_rules()
                    .iter()
                    .any(|r| r.input() == rigpack_codec::CheckInput::Document)
            });
            let note = "no document checks for this pack";
            assert_eq!(
                report.notes.iter().any(|n| n == note),
                !has_rules,
                "{}: {:?}",
                path.display(),
                report.notes
            );
            assert_report(&report, &path.display().to_string());
            docs += 1;
        }
        assert!(docs > 0, "no radio document in files/");
        docs
    }

    /// Every case of `normalisation/` gives its document and notes. The number of cases (0 without the directory).
    fn normalisation(&self) -> usize {
        let dir = self.root.join("normalisation");
        if !dir.is_dir() {
            return 0;
        }
        let id = self.pack_id();
        let pack = self
            .kit
            .pack(&id)
            .unwrap_or_else(|| panic!("the kit has no pack {id}"));
        let mut n = 0;
        for e in fs::read_dir(dir).unwrap() {
            let case = json_file(&e.unwrap().path());
            let what = case["description"].to_string();
            let mut doc = case["document"].clone();
            let notes =
                normalise::apply_rule(pack.spec(), case["rule"].as_str().unwrap(), &mut doc)
                    .unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(doc, case["expected"], "{what}");
            let want: Vec<String> = case["notes"]
                .as_array()
                .unwrap()
                .iter()
                .map(|s| s.as_str().unwrap().to_owned())
                .collect();
            assert_eq!(notes, want, "{what}");
            n += 1;
        }
        n
    }

    /// The manifest as a file list: every listed file of the pack exists, and every file under the pack's directory is
    /// listed. `tools/make_fixtures.py --check` owns the hashes and sizes.
    fn manifest(&self) -> usize {
        let id = self.pack_id();
        let conformance = self.root.join("..");
        let manifest = json_file(&conformance.join("MANIFEST.json"));
        let prefix = format!("{id}/");
        let mut seen = 0;
        for (rel, _) in manifest["files"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(k, _)| k.starts_with(&prefix))
        {
            assert!(
                conformance.join(rel).is_file(),
                "{rel} is listed but missing"
            );
            seen += 1;
        }
        assert_eq!(
            seen,
            count_files(self.root),
            "every file under conformance/{id} is in the manifest"
        );
        seen
    }
}

fn assert_schema(schema: &str, v: &Value, what: &str) {
    rigpack_spec::schema::validate(schema, v, what).unwrap_or_else(|e| panic!("{e}"));
}

/// The report follows `check_report.schema.json`, and `ok` is "no error finding".
fn assert_report(report: &Report, what: &str) {
    let v = serde_json::to_value(report).unwrap();
    assert_schema("check_report.schema.json", &v, what);
    let no_error = report
        .findings
        .iter()
        .all(|f| f.severity != Severity::Error);
    assert_eq!(v["ok"], no_error, "{what}");
    assert_eq!(report.ok(), report.errors() == 0, "{what}");
}
