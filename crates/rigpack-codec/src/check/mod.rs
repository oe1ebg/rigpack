//! `check` (SPEC R6, capability F17): the check framework. Generic finding codes, the finding type, the context a
//! rule runs in, the engine that runs a pack's rules in order and the generic round-trip rule. The rules themselves
//! (what is a structural error in a pack's format) are the packs'.
//!
//! The rule table of the pack's `check.json` gives each rule its code, severity and `fatal` flag, so that a
//! severity change needs no code change: a rule builds a finding with [`Ctx::finding`] and names its key.
//! A rule that has no entry in `check.json` builds a [`Finding`] itself.
//!
//! Secret values never appear in a finding (SPEC R20): a rule must not put a secret value into a message. The
//! built-in round-trip rule names the first differing offset only.

pub mod accounting;
pub mod view;

use serde::Serialize;
use serde_json::Value;

use rigpack_spec::{Error, Result, Spec};

use crate::detect::Detected;
use crate::format::walker::Codec;
use crate::format::Format;

/// The generic finding codes of the kit. A pack adds its own codes in `check.json`.
pub mod codes {
    /// The file or document is malformed (size, header, checksum, container).
    pub const STRUCTURE: &str = "structure";
    /// Bytes that must be zero or must not occur, are not.
    pub const UNKNOWN_BYTES: &str = "unknown-bytes";
    /// Bytes the spec lists as known but undecoded hold unseen content.
    pub const KNOWN_UNDECODED: &str = "known-undecoded";
    /// A value is outside its enum or its range.
    pub const VALUE: &str = "value";
    /// A version that the spec does not know.
    pub const UNKNOWN_VERSION: &str = "unknown-version";
    /// Parsing and building the file does not give the file back: a gap in the spec, not a damaged file.
    pub const ROUND_TRIP: &str = "round-trip";
    /// The model code is listed in the pack's model list but not verified (capability F22).
    pub const UNVERIFIED_MODEL: &str = "unverified-model";
    /// The model code is not in the pack's model list.
    pub const UNKNOWN_MODEL: &str = "unknown-model";
    /// A table edit would leave a value that names an entry that is gone (default severity: error).
    pub const DANGLING_REFERENCE: &str = "dangling-reference";
    /// An edit would leave a reference on a target that does not meet its `eligible` conditions.
    pub const INELIGIBLE_TARGET: &str = "ineligible-target";
    /// A table edit needs a free slot and the table has none (default severity: error).
    pub const TABLE_FULL: &str = "table-full";
    /// A table edit would leave fewer live entries than the table's `min_live` (default severity: error).
    pub const MIN_LIVE: &str = "min-live";
    /// A table edit would leave a member list below the field's `min_members` (default severity: error).
    pub const MIN_MEMBERS: &str = "min-members";
    /// An edit changes a field whose editability condition does not hold (schema 0.1.12, default severity: error). It
    /// is a finding of the edit API, never of a check rule, so it is not in [`ALL`].
    pub const FIELD_NOT_EDITABLE: &str = "field-not-editable";
    /// All generic codes.
    pub const ALL: &[&str] = &[
        STRUCTURE,
        UNKNOWN_BYTES,
        KNOWN_UNDECODED,
        VALUE,
        UNKNOWN_VERSION,
        ROUND_TRIP,
        UNVERIFIED_MODEL,
        UNKNOWN_MODEL,
        DANGLING_REFERENCE,
        INELIGIBLE_TARGET,
        TABLE_FULL,
        MIN_LIVE,
        MIN_MEMBERS,
    ];
}

/// The key of the built-in round-trip rule.
pub const ROUND_TRIP_RULE: &str = "round_trip";

/// Severity of a finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

/// One finding (`findings.schema.json`): code, severity, rule, offset, region and message. Conformance compares code,
/// severity, rule, offset, region and path, not the message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Finding {
    pub code: String,
    pub severity: Severity,
    pub rule: String,
    /// Absolute offset in the checked file; `None` for a finding about a document.
    pub offset: Option<usize>,
    pub region: String,
    pub message: String,
    /// JSON path in the document, for a finding about a value of the document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
}

impl Finding {
    pub fn new(
        code: impl Into<String>,
        severity: Severity,
        rule: impl Into<String>,
        offset: Option<usize>,
        region: impl Into<String>,
        message: impl Into<String>,
    ) -> Self {
        Finding {
            code: code.into(),
            severity,
            rule: rule.into(),
            offset,
            region: region.into(),
            message: message.into(),
            path: None,
        }
    }

    pub fn with_path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }
}

/// The result of a check: the findings, ordered, and the notes (rules that were not evaluated, with the reason).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Report {
    /// The format key the input was identified as (`None` for a document).
    pub format: Option<String>,
    pub findings: Vec<Finding>,
    pub notes: Vec<String>,
}

/// The JSON form (`check_report.schema.json`): `ok` is computed from the findings, so it cannot disagree with them.
impl Serialize for Report {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeStruct;
        let mut st = s.serialize_struct("Report", 4)?;
        st.serialize_field("format", &self.format)?;
        st.serialize_field("findings", &self.findings)?;
        st.serialize_field("notes", &self.notes)?;
        st.serialize_field("ok", &self.ok())?;
        st.end()
    }
}

impl Report {
    /// True when no finding has severity error (there is no strict mode in the kit yet).
    pub fn ok(&self) -> bool {
        self.errors() == 0
    }

    /// Number of findings of severity error.
    pub fn errors(&self) -> usize {
        self.findings
            .iter()
            .filter(|f| f.severity == Severity::Error)
            .count()
    }

    /// Number of findings of severity warning.
    pub fn warnings(&self) -> usize {
        self.findings.len() - self.errors()
    }
}

/// What a rule checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckInput {
    /// The bytes of a file.
    File,
    /// A radio document.
    Document,
}

/// A check rule of a pack. A rule sees a [`Ctx`] and returns its findings.
pub trait CheckRule: Send + Sync {
    /// The rule key (the `key` of its entry in `check.json`, if it has one).
    fn key(&self) -> &'static str;

    /// The main finding code of the rule (a generic code or a code of `check.json`).
    fn code(&self) -> &'static str;

    /// Does the rule check a file or a document? Default: a file.
    fn input(&self) -> CheckInput {
        CheckInput::File
    }

    /// The format keys the rule applies to. Default: every format.
    fn formats(&self) -> &'static [&'static str] {
        &[]
    }

    /// Run the rule.
    fn run(&self, ctx: &Ctx) -> Vec<Finding>;
}

/// What a rule runs in.
pub struct Ctx<'a> {
    pub spec: &'a Spec,
    pub codec: Codec<'a>,
    /// The bytes of the checked file (empty for a document).
    pub bytes: &'a [u8],
    /// The detection result (`None` for a document).
    pub detected: Option<&'a Detected>,
    /// The checked document (`None` for a file).
    pub document: Option<&'a Value>,
    /// The detected format (`None` for a document and where there is none): the source of the run-time regions.
    pub format: Option<&'a dyn Format>,
}

fn severity_of(s: &str) -> Severity {
    if s == "warning" {
        Severity::Warning
    } else {
        Severity::Error
    }
}

impl Ctx<'_> {
    /// A finding of the rule `rule` of `check.json`: code and severity come from the table. `None` when the table
    /// has no such rule.
    pub fn finding(
        &self,
        rule: &str,
        offset: Option<usize>,
        region: &str,
        message: impl Into<String>,
    ) -> Option<Finding> {
        let r = self.spec.check_rule(rule)?;
        Some(Finding::new(
            &r.code,
            severity_of(&r.severity),
            rule,
            offset,
            region,
            message,
        ))
    }

    /// A parameter of a rule of `check.json`, raw.
    pub fn param(&self, rule: &str, key: &str) -> Result<&Value> {
        self.spec
            .check_rule(rule)
            .and_then(|r| r.params.get(key))
            .ok_or_else(|| Error::Spec(format!("check rule {rule}: params.{key} missing")))
    }

    /// A string parameter of a rule.
    pub fn param_str(&self, rule: &str, key: &str) -> Result<&str> {
        self.param(rule, key)?
            .as_str()
            .ok_or_else(|| Error::Spec(format!("check rule {rule}: params.{key} is not a string")))
    }

    /// Is the rule `fatal` in `check.json`? A fatal finding ends the check.
    pub fn is_fatal(&self, rule: &str) -> bool {
        self.spec.check_rule(rule).is_some_and(|r| r.fatal)
    }
}

impl Ctx<'_> {
    /// A finding of the rule `rule`: code and severity come from the rule's entry in `check.json` when it has one,
    /// else from `default` (the generic code and severity of the framework).
    pub fn emit(
        &self,
        rule: &str,
        default: (&str, Severity),
        offset: Option<usize>,
        region: &str,
        message: impl Into<String>,
    ) -> Finding {
        let (code, severity) = match self.spec.check_rule(rule) {
            Some(r) => (r.code.as_str(), severity_of(&r.severity)),
            None => default,
        };
        Finding::new(code, severity, rule, offset, region, message)
    }
}

/// The key of the built-in rule for a detected model that is listed but not verified (`unverified-model`).
pub const MODEL_STATUS_RULE: &str = "model_status";
/// The key of the built-in rule for a detected model that is not listed (`unknown-model`).
pub const MODEL_UNKNOWN_RULE: &str = "model_unknown";

/// The finding for a detected model that the pack lists but has not verified (`unverified-model`, warning) or does
/// not list (`unknown-model`, warning). Empty for a verified model and for a format without a model code.
pub fn model_findings(ctx: &Ctx) -> Vec<Finding> {
    use rigpack_spec::ModelStatus;
    let Some(d) = ctx.detected else {
        return Vec::new();
    };
    let code = d.model.as_deref().unwrap_or_default();
    let (rule, c, what) = match d.model_status {
        Some(ModelStatus::Unverified) => (
            MODEL_STATUS_RULE,
            codes::UNVERIFIED_MODEL,
            "is known but not verified",
        ),
        Some(ModelStatus::Unknown) => (
            MODEL_UNKNOWN_RULE,
            codes::UNKNOWN_MODEL,
            "is not a known model",
        ),
        _ => return Vec::new(),
    };
    vec![ctx.emit(
        rule,
        (c, Severity::Warning),
        d.model_offset,
        &d.format,
        format!("model code {code:?} {what}"),
    )]
}

/// Sort (offset, `None` last, then code), drop repeats and package.
pub fn finish(mut findings: Vec<Finding>, notes: Vec<String>, format: Option<String>) -> Report {
    findings.sort_by(|a, b| {
        (a.offset.is_none(), a.offset, &a.code, &a.rule, &a.region).cmp(&(
            b.offset.is_none(),
            b.offset,
            &b.code,
            &b.rule,
            &b.region,
        ))
    });
    findings.dedup_by(|b, a| {
        a.rule == b.rule && a.offset == b.offset && a.region == b.region && a.path == b.path
    });
    Report {
        format,
        findings,
        notes,
    }
}

/// A byte range that a format writes in a canonical form (ADR 0050): a difference between a file and its rebuild
/// that lies inside it is a note of the report, not a round-trip finding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalRange {
    /// The first byte of the range.
    pub start: usize,
    /// The first byte after the range.
    pub end: usize,
    /// The text of the note when the rebuild differs inside the range.
    pub text: String,
}

impl CanonicalRange {
    pub fn new(start: usize, end: usize, text: impl Into<String>) -> Self {
        CanonicalRange {
            start,
            end,
            text: text.into(),
        }
    }
}

/// The rebuild of a file: the bytes and the ranges the format names as canonical.
pub type Rebuilt = (Vec<u8>, Vec<CanonicalRange>);

/// Run `rules` of one pack over a file. `rebuild` parses and builds the file with the pack's format: it is the
/// generic round-trip rule. The engine stops after a fatal finding and skips the round trip when there is an error
/// finding.
pub fn run_file_rules(
    ctx: &Ctx,
    rules: &[&dyn CheckRule],
    rebuild: &dyn Fn(&[u8]) -> Result<Vec<u8>>,
) -> Report {
    run_file_rules_canonical(ctx, rules, &|b| rebuild(b).map(|v| (v, Vec::new())))
}

/// [`run_file_rules`] with a rebuild that also names the canonical ranges of the file (ADR 0050).
pub fn run_file_rules_canonical(
    ctx: &Ctx,
    rules: &[&dyn CheckRule],
    rebuild: &dyn Fn(&[u8]) -> Result<Rebuilt>,
) -> Report {
    let format = ctx.detected.map(|d| d.format.clone());
    let mut findings = Vec::new();
    let mut notes = Vec::new();
    let mut fatal = false;
    findings.extend(model_findings(ctx));
    for r in rules {
        if r.input() != CheckInput::File {
            continue;
        }
        if !r.formats().is_empty() && !format.as_deref().is_some_and(|f| r.formats().contains(&f)) {
            continue;
        }
        let found = r.run(ctx);
        if found.iter().any(|f| ctx.is_fatal(&f.rule)) {
            fatal = true;
        }
        findings.extend(found);
        if fatal {
            break;
        }
    }
    if !fatal {
        round_trip(ctx, &mut findings, &mut notes, rebuild);
    }
    finish(findings, notes, format)
}

/// Run `rules` of one pack over a document.
pub fn run_document_rules(ctx: &Ctx, rules: &[&dyn CheckRule]) -> Report {
    let mut findings = Vec::new();
    for r in rules {
        if r.input() == CheckInput::Document {
            findings.extend(r.run(ctx));
        }
    }
    finish(findings, Vec::new(), None)
}

/// The generic round-trip rule: parse, build, compare; the finding names the first differing offset. Skipped, with
/// a note, when the file has errors or does not parse or build.
fn round_trip(
    ctx: &Ctx,
    findings: &mut Vec<Finding>,
    notes: &mut Vec<String>,
    rebuild: &dyn Fn(&[u8]) -> Result<Rebuilt>,
) {
    if findings.iter().any(|f| f.severity == Severity::Error) {
        notes.push("round-trip skipped: the file has errors, it need not rebuild".into());
        return;
    }
    match rebuild(ctx.bytes) {
        Err(Error::Unsupported(what)) => {
            notes.push(format!("round-trip skipped: {what} is not implemented"))
        }
        Err(e) => notes.push(format!(
            "round-trip skipped: the file does not rebuild: {e}"
        )),
        Ok((built, _)) if built == ctx.bytes => {}
        Ok((built, ranges))
            if built.len() == ctx.bytes.len() && covered(&built, ctx.bytes, &ranges) =>
        {
            // every difference lies inside a canonical range: the text of each range with a difference is a note
            for r in &ranges {
                let inside = r.start < r.end
                    && r.end <= ctx.bytes.len()
                    && built[r.start..r.end] != ctx.bytes[r.start..r.end];
                if inside {
                    notes.push(r.text.clone());
                }
            }
        }
        Ok((built, _)) => {
            let at = built
                .iter()
                .zip(ctx.bytes)
                .position(|(a, b)| a != b)
                .unwrap_or(built.len().min(ctx.bytes.len()));
            let region = ctx.detected.map(|d| d.format.clone()).unwrap_or_default();
            let (code, severity) = ctx
                .spec
                .check_rule(ROUND_TRIP_RULE)
                .map_or((codes::ROUND_TRIP.to_owned(), Severity::Error), |r| {
                    (r.code.clone(), severity_of(&r.severity))
                });
            findings.push(Finding::new(
                code,
                severity,
                ROUND_TRIP_RULE,
                Some(at),
                region,
                "building the parsed file does not give the input: this points at a gap in the spec, not at a damaged file",
            ));
        }
    }
}

/// Does every differing byte of `built` and `file` (of equal length) lie inside a valid canonical range? A range that
/// is empty or does not lie wholly inside the file covers nothing.
fn covered(built: &[u8], file: &[u8], ranges: &[CanonicalRange]) -> bool {
    built.iter().zip(file).enumerate().all(|(i, (a, b))| {
        a == b
            || ranges
                .iter()
                .any(|r| r.start < r.end && r.end <= file.len() && (r.start..r.end).contains(&i))
    })
}

/// A hex string of the spec as bytes.
pub fn hex_bytes(s: &str) -> Result<Vec<u8>> {
    crate::format::walker::from_hex(s).ok_or_else(|| Error::Spec(format!("not hex: {s:?}")))
}

/// Sum of `bytes` modulo 256.
pub fn sum8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0u8, |a, &b| a.wrapping_add(b))
}

#[cfg(test)]
mod accounting_tests;
#[cfg(test)]
mod tests;
