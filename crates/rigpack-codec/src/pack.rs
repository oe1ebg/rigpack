//! The pack interface (ADR 0008): a [`Pack`] is a Rust crate's static description of one radio family, and a
//! [`Kit`] is a static list of packs that a product builds its binaries from.
//!
//! No function here takes a spec, a pack or an allowlist at run time: a `Pack` returns a `&'static Spec` that it
//! built from files embedded with `include_str!`, and a `Kit` is built from `&'static [&'static dyn Pack]`.

use rigpack_spec::schema;
use rigpack_spec::{Error, Result, Spec};
use serde_json::{json, Value};

use crate::check::{self, CheckInput, CheckRule, Ctx, Report};
use crate::detect::{decide, Detected};
use crate::diff::{self, DiffOptions, DiffReport};
use crate::document::{Document, ExportOptions, ImportOptions, Parsed};
use crate::dump::View;
use crate::edit::{Applied, Edit, EditOutcome, Engine, Locator};
use crate::field_type::{FieldType, FieldTypes};
use crate::format::walker::Codec;
use crate::format::Format;
use crate::mask::{self, SeedSource};
use crate::notes::Note;
use crate::options::{self, PackOption, PackOptions};
use crate::secrets;
use crate::yaml;

/// The note of a document check whose pack has no document rule.
pub const NO_DOCUMENT_CHECKS: &str = "no document checks for this pack";

/// One radio family: its spec and its radio-specific code.
pub trait Pack: Send + Sync {
    /// The id of the pack: a dotted lower-case key.
    fn id(&self) -> &'static str;

    /// The name shown to users.
    fn display_name(&self) -> &'static str;

    /// The pack's spec, built once from embedded files (keep it in a `OnceLock`).
    fn spec(&self) -> &'static Spec;

    /// The file formats of the pack, in the order detection asks them.
    fn formats(&self) -> &'static [&'static dyn Format];

    /// The extra field types of the pack. Default: none.
    fn field_types(&self) -> &'static [&'static dyn FieldType] {
        &[]
    }

    /// The check rules of the pack, in the order they run. Default: none.
    fn check_rules(&self) -> &'static [&'static dyn CheckRule] {
        &[]
    }

    /// The options of export and import that the pack declares (ADR 0047). Default: none.
    fn options(&self) -> &'static [PackOption] {
        &[]
    }

    /// The codec of the pack: its spec and its field types.
    fn codec(&self) -> Codec<'static> {
        Codec::new(self.spec(), FieldTypes::new(self.field_types()))
    }

    /// The pack descriptor (`pack.schema.json`).
    fn descriptor(&self) -> Value {
        let spec = self.spec();
        json!({
            "id": self.id(),
            "display_name": self.display_name(),
            "schema_version": spec.schema_version,
            "spec_version": spec.info.spec_version,
            "radios": spec.info.radios,
            "formats": self.formats().iter().map(|f| {
                let def = spec.format(f.key());
                json!({
                    "key": f.key(),
                    "name": def.map(|d| d.name.as_str()).unwrap_or_default(),
                    "layouts": def.map(|d| d.layouts.iter().map(|l| l.name.clone()).collect::<Vec<_>>()).unwrap_or_default(),
                })
            }).collect::<Vec<_>>(),
            "field_types": self.field_types().iter().map(|t| t.name()).collect::<Vec<_>>(),
            "check_rules": self.check_rules().iter().map(|r| r.key()).collect::<Vec<_>>(),
        })
    }
}

impl std::fmt::Debug for dyn Pack + '_ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Pack({})", self.id())
    }
}

/// A static list of packs.
#[derive(Clone, Copy)]
pub struct Kit {
    packs: &'static [&'static dyn Pack],
    seeds: Option<&'static dyn SeedSource>,
}

impl std::fmt::Debug for Kit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.packs.iter().map(|p| p.id()))
            .finish()
    }
}

impl Kit {
    pub const fn new(packs: &'static [&'static dyn Pack]) -> Kit {
        Kit { packs, seeds: None }
    }

    /// The kit with a seed source for the fresh seeds of masked fields (ADR 0033 WP5). Every import and edit through
    /// the kit uses it. Without one, a build that needs a fresh seed is refused.
    pub const fn with_seed_source(mut self, seeds: &'static dyn SeedSource) -> Kit {
        self.seeds = Some(seeds);
        self
    }

    /// The kit with `seeds` when it has no seed source of its own (what a shell does with its secure source).
    pub const fn with_default_seed_source(self, seeds: &'static dyn SeedSource) -> Kit {
        if self.seeds.is_some() {
            self
        } else {
            self.with_seed_source(seeds)
        }
    }

    /// The kit's seed source.
    pub fn seed_source(&self) -> Option<&'static dyn SeedSource> {
        self.seeds
    }

    pub fn packs(&self) -> &'static [&'static dyn Pack] {
        self.packs
    }

    pub fn pack(&self, id: &str) -> Option<&'static dyn Pack> {
        self.packs.iter().copied().find(|p| p.id() == id)
    }

    /// The options that the pack `id` declares (ADR 0047).
    pub fn pack_options(&self, id: &str) -> Result<&'static [PackOption]> {
        self.pack(id)
            .map(|p| p.options())
            .ok_or_else(|| Error::Request(format!("no pack {id:?} in this kit")))
    }

    /// The document of a parsed file under `given` pack options. They are checked against the pack that owns the
    /// file, and the defaults fill what the caller left out.
    pub fn export(
        &self,
        parsed: &Parsed,
        export: ExportOptions,
        given: &PackOptions,
    ) -> Result<Document> {
        let (p, f) = self.format_of(parsed)?;
        let resolved = options::resolve(p.id(), p.options(), given)?;
        let mode = export.mode;
        let mut doc = f.export_with_options(parsed, export, &resolved)?;
        // the plain export is the configuration form (R5.3); the full plain form stays inside the kit
        if mode == crate::document::ExportMode::Plain {
            crate::apply::configuration_form(p.spec(), &mut doc);
        }
        Ok(doc)
    }

    /// Check the whole list: pack ids are unique, every pack's field types are registered once and well formed, every
    /// field type of every spec is built in or registered, every format of a pack is in its spec (and the other way
    /// round), the extra field types and check rules are consistent and every descriptor follows its schema.
    pub fn validate(&self) -> Result<()> {
        let mut seen: Vec<&str> = Vec::new();
        for p in self.packs {
            if seen.contains(&p.id()) {
                return Err(Error::Spec(format!("pack {:?} is listed twice", p.id())));
            }
            seen.push(p.id());
            let spec = p.spec();
            let types = FieldTypes::new(p.field_types());
            types.validate()?;
            let unknown = spec.unknown_field_types(|t| types.knows(t));
            if !unknown.is_empty() {
                return Err(Error::Spec(format!(
                    "pack {}: field types that nobody registers: {}",
                    p.id(),
                    unknown.join(", ")
                )));
            }
            let mut keys: Vec<&str> = p.formats().iter().map(|f| f.key()).collect();
            keys.sort_unstable();
            let n = keys.len();
            keys.dedup();
            if keys.len() != n {
                return Err(Error::Spec(format!(
                    "pack {}: a format is listed twice",
                    p.id()
                )));
            }
            for k in &keys {
                if spec.format(k).is_none() {
                    return Err(Error::Spec(format!(
                        "pack {}: format {k} is not in fields.json",
                        p.id()
                    )));
                }
            }
            for def in spec.formats.iter().filter(|d| d.file) {
                if !keys.contains(&def.key.as_str()) {
                    return Err(Error::Spec(format!(
                        "pack {}: file format {} of fields.json has no Format",
                        p.id(),
                        def.key
                    )));
                }
            }
            for r in &spec.check_rules {
                if !check::codes::ALL.contains(&r.code.as_str())
                    && !spec.check_codes.iter().any(|c| c.key == r.code)
                {
                    return Err(Error::Spec(format!(
                        "pack {}: check.json: rule {} uses the code {}, which is neither a generic code nor defined in check.json",
                        p.id(),
                        r.key,
                        r.code
                    )));
                }
            }
            for r in p.check_rules() {
                if !check::codes::ALL.contains(&r.code())
                    && !spec.check_codes.iter().any(|c| c.key == r.code())
                {
                    return Err(Error::Spec(format!(
                        "pack {}: check rule {} uses the code {}, which check.json does not define",
                        p.id(),
                        r.key(),
                        r.code()
                    )));
                }
            }
            options::check_declarations(p.id(), p.options())?;
            self.validate_defaults(*p)?;
            self.validate_conversions(*p)?;
            schema::validate(
                "pack.schema.json",
                &p.descriptor(),
                &format!("the descriptor of pack {}", p.id()),
            )?;
        }
        Ok(())
    }

    /// Every `default` of a field encodes through the field's type, lies inside its range and, for an enum, names a
    /// value of the enum.
    fn validate_defaults(&self, p: &dyn Pack) -> Result<()> {
        let codec = p.codec();
        for f in &p.spec().fields {
            let Some(v) = &f.default else { continue };
            let bad = |why: String| {
                Err(Error::Spec(format!(
                    "pack {}: field {}: default {why}",
                    p.id(),
                    f.key
                )))
            };
            if matches!(f.ty.as_str(), "record" | "union") {
                return bad(format!("is not supported for a field of type {}", f.ty));
            }
            if v.as_f64().is_some_and(|n| !f.in_range_or_unset(n, false)) {
                return bad(format!("{v} is outside the range of the field"));
            }
            let mut buf = vec![0u8; f.offset + f.size + 64];
            if let Err(e) = codec.encode_field(f, v, &mut buf, 0) {
                return bad(format!("{v} does not encode: {e}"));
            }
        }
        Ok(())
    }

    /// The source format of every conversion rule exists, and the source paths name fields of the source pack, when
    /// the source pack is in the kit.
    fn validate_conversions(&self, p: &dyn Pack) -> Result<()> {
        for r in &p.spec().conversions {
            let Some(src) = self.pack(&r.source.pack) else {
                continue;
            };
            let bad = |why: String| {
                Err(Error::Spec(format!(
                    "pack {}: conversion rule {}: {why}",
                    p.id(),
                    r.key
                )))
            };
            let sspec = src.spec();
            if sspec.format(&r.source.format).is_none() {
                return bad(format!(
                    "pack {} has no format {}",
                    r.source.pack, r.source.format
                ));
            }
            for m in &r.fields {
                let last = m.from.rsplit('.').next().unwrap_or(&m.from);
                if !sspec.fields.iter().any(|f| {
                    f.doc_key
                        .as_deref()
                        .is_some_and(|k| k.rsplit('.').next() == Some(last))
                }) {
                    return bad(format!(
                        "source path {} is no document key of pack {}",
                        m.from, r.source.pack
                    ));
                }
            }
        }
        Ok(())
    }

    /// The descriptors of all packs.
    pub fn descriptors(&self) -> Vec<Value> {
        self.packs.iter().map(|p| p.descriptor()).collect()
    }

    /// Detect the format of `bytes` by content across all packs: exactly one format may match.
    pub fn detect(
        &self,
        bytes: &[u8],
    ) -> Result<(&'static dyn Pack, &'static dyn Format, Detected)> {
        let mut hits = Vec::new();
        let mut found = Vec::new();
        for p in self.packs {
            for f in p.formats() {
                if let Some(mut d) = f.detect(bytes) {
                    d.pack = p.id().to_owned();
                    found.push((*p, *f));
                    hits.push(d);
                }
            }
        }
        let d = decide(bytes.len(), hits)?;
        let (p, f) = found
            .into_iter()
            .find(|(p, f)| p.id() == d.pack && f.key() == d.format)
            .ok_or_else(|| Error::UnknownFormat("detection named a format no pack lists".into()))?;
        Ok((p, f, d))
    }

    pub(crate) fn format_of(
        &self,
        parsed: &Parsed,
    ) -> Result<(&'static dyn Pack, &'static dyn Format)> {
        let d = parsed.detected();
        let p = self
            .pack(&d.pack)
            .ok_or_else(|| Error::Request(format!("no pack {:?} in this kit", d.pack)))?;
        let f = p
            .formats()
            .iter()
            .copied()
            .find(|f| f.key() == d.format)
            .ok_or_else(|| Error::Request(format!("pack {} has no format {}", p.id(), d.format)))?;
        Ok((p, f))
    }

    /// Detect and parse a file.
    pub fn parse(&self, bytes: &[u8]) -> Result<Parsed> {
        let (_, f, d) = self.detect(bytes)?;
        f.parse(d, bytes)
    }

    /// Build the bytes of a parsed file again.
    pub fn build(&self, parsed: &Parsed) -> Result<Vec<u8>> {
        let (_, f) = self.format_of(parsed)?;
        f.build(parsed)
    }

    /// Build the bytes of a file from a document. Redacted secrets are filled from `options.secrets` first (SPEC
    /// R20); a document with redacted values and no source is refused.
    pub fn import(&self, doc: &Document, options: &ImportOptions) -> Result<Vec<u8>> {
        self.import_with_notes(doc, options).map(|(bytes, _)| bytes)
    }

    /// [`Kit::import`] with the notes of the format (ADR 0050): the same bytes, or the same refusal.
    pub fn import_with_notes(
        &self,
        doc: &Document,
        options: &ImportOptions,
    ) -> Result<(Vec<u8>, Vec<Note>)> {
        let to = options
            .to
            .clone()
            .or_else(|| {
                doc.pointer("/source/format")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            })
            .ok_or_else(|| {
                Error::Document(
                    "import needs the target format (to) or a document with source.format".into(),
                )
            })?;
        let pack_id = options
            .pack
            .clone()
            .or_else(|| doc.get("pack").and_then(Value::as_str).map(str::to_owned));
        let mut candidates = Vec::new();
        for p in self.packs {
            if pack_id.as_deref().is_some_and(|id| id != p.id()) {
                continue;
            }
            for f in p.formats() {
                if f.key() == to {
                    candidates.push((*p, *f));
                }
            }
        }
        let (p, f) = match candidates.as_slice() {
            [one] => *one,
            [] => return Err(Error::Unsupported("import to this format")),
            _ => {
                return Err(Error::Request(format!(
                    "more than one pack has a format {to}; name the pack"
                )))
            }
        };
        let options = ImportOptions {
            options: options::resolve(p.id(), p.options(), &options.options)?,
            ..options.clone()
        };
        // a plain document of a slot table that lists fewer entries than the table holds cannot be built without a
        // base (R5.11)
        if options.template.is_none() {
            if let Some((table, _)) = crate::apply::short_slot_table(p.spec(), doc) {
                return Err(crate::apply::short_table_error(&table));
            }
        }
        let mut doc = doc.clone();
        secrets::fill(&mut doc, &options.secrets)?;
        crate::names::resolve(p.spec(), &mut doc)?;
        f.import_with_notes(&doc, &options, self.seeds)
    }

    /// The views of a parsed file for `dump` and `diff`.
    pub fn views<'a>(&self, parsed: &'a Parsed) -> Result<Vec<View<'a>>> {
        let (_, f) = self.format_of(parsed)?;
        f.views(parsed)
    }

    /// Where the records of a parsed file lie, for the offsets of findings.
    pub(crate) fn locator(&self, parsed: &Parsed) -> Result<Locator> {
        let (p, f) = self.format_of(parsed)?;
        let spec = p.spec();
        let mut views = self.views(parsed)?;
        // a format whose regions are known only at run time (a directory) names them itself
        if let Ok(regions) = f.regions(spec, parsed.bytes()) {
            for v in views
                .iter_mut()
                .filter(|v| v.regions.is_none() && v.format == f.key() && !v.derived && v.base == 0)
            {
                v.regions = Some(regions.clone());
            }
        }
        Ok(Locator::new(spec, &views))
    }

    /// Apply table edits (SPEC R21, ADR 0016) to a parsed file: the edits run in order on its lossless document as
    /// one atomic step, references are renumbered, derived values are recomputed, and the bytes are built from the
    /// edited document with the secrets of the original. The input is not changed. An invalid request is an error
    /// that names the table; an edit that the spec's rules refuse gives findings and no bytes.
    pub fn edit(&self, parsed: &Parsed, edits: &[Edit]) -> Result<EditOutcome> {
        let (p, _) = self.format_of(parsed)?;
        let spec = p.spec();
        let doc = parsed.export(crate::document::ExportOptions::default())?;
        // the engine works on stored values: a reference by name is resolved first and named again at the end
        let doc = crate::names::stripped(spec, &doc)?;
        let loc = self.locator(parsed)?;
        let mut engine = Engine::new(spec, doc, &loc);
        engine.capacity = crate::edit_limits::file_capacities(self, parsed, spec)?;
        for e in edits {
            engine.apply(e)?;
            if !engine.findings.is_empty() {
                return Ok(EditOutcome::Refused(engine.findings));
            }
        }
        let mut notes = Vec::new();
        if !edits.is_empty() {
            engine.recompute()?;
            notes.extend(crate::edit::note_derived(spec));
        }
        let table = engine.last_table.clone();
        crate::names::annotate(spec, &mut engine.doc)?;
        // an applied edit re-masks with a fresh seed (an empty list is no edit: the file comes back as it is)
        if !edits.is_empty() {
            mask::drop_seeds(spec, &mut engine.doc);
        }
        // a secret stays with its entry when the entries move
        let kept = parsed.secrets().follow(spec, engine.origins());
        let options = ImportOptions {
            secrets: secrets::SecretsSource::Original(kept.clone()),
            ..ImportOptions::default()
        };
        let bytes = self.import(&engine.doc, &options).map_err(|_| {
            Error::Request(format!("table {table}: the edited document does not build"))
        })?;
        notes.insert(0, format!("{} edit(s) applied", edits.len()));
        Ok(EditOutcome::Applied(Applied {
            document: engine.doc,
            bytes,
            notes,
            secrets: kept,
        }))
    }

    /// Compare two parsed files of one pack (see [`diff::diff`]).
    pub fn diff(&self, old: &Parsed, new: &Parsed, options: &DiffOptions) -> Result<DiffReport> {
        let (p, _) = self.format_of(old)?;
        if old.detected().pack != new.detected().pack {
            return Err(Error::Request(
                "cannot compare files of different packs".into(),
            ));
        }
        let (ov, nv) = (self.views(old)?, self.views(new)?);
        diff::diff(&p.codec(), (old, &ov), (new, &nv), options)
    }

    /// Check a file or a document (SPEC R6): the rules of the pack that owns it, then the round trip. Unrecognised
    /// input is an error: there is no format to apply rules of.
    pub fn check(&self, bytes: &[u8]) -> Result<Report> {
        // a radio document: JSON or YAML with a top-level `radio` key, by content
        if let Some(Ok(doc @ Value::Object(_))) = yaml::sniff_document(bytes) {
            return self.check_document(&doc);
        }
        let (p, f, d) = match self.detect(bytes) {
            Ok(x) => x,
            Err(first) => {
                let mut loose = Vec::new();
                for p in self.packs {
                    for f in p.formats() {
                        if f.identify_loose(bytes) {
                            loose.push((*p, *f));
                        }
                    }
                }
                match loose.as_slice() {
                    [(p, f)] => {
                        let mut d = Detected::new(
                            f.key(),
                            "",
                            p.spec()
                                .format(f.key())
                                .map(|d| d.radio.clone())
                                .unwrap_or_default(),
                            bytes.len(),
                        );
                        d.pack = p.id().to_owned();
                        d.notes
                            .push("identified loosely: the size conditions do not hold".into());
                        (*p, *f, d)
                    }
                    _ => return Err(first),
                }
            }
        };
        let ctx = Ctx {
            spec: p.spec(),
            codec: p.codec(),
            bytes,
            detected: Some(&d),
            document: None,
            format: Some(f),
        };
        let rules: Vec<&dyn CheckRule> = p.check_rules().to_vec();
        let rebuild = |b: &[u8]| -> Result<check::Rebuilt> {
            let d = f
                .detect(b)
                .ok_or_else(|| Error::UnknownFormat(format!("not a {} file any more", f.key())))?;
            let parsed = f.parse(d, b)?;
            let built = f.build(&parsed)?;
            Ok((built, f.canonical_ranges(&parsed)))
        };
        Ok(check::run_file_rules_canonical(&ctx, &rules, &rebuild))
    }

    fn check_document(&self, doc: &Value) -> Result<Report> {
        let radio = doc.get("radio").and_then(Value::as_str).unwrap_or_default();
        let id = doc.get("pack").and_then(Value::as_str);
        let owners: Vec<&'static dyn Pack> = self
            .packs
            .iter()
            .copied()
            .filter(|p| match id {
                Some(id) => p.id() == id,
                None => p.spec().info.radios.iter().any(|r| r == radio),
            })
            .collect();
        let [p] = owners.as_slice() else {
            return Err(Error::UnknownFormat(format!(
                "the document of radio {radio:?} belongs to no pack, or to more than one"
            )));
        };
        let ctx = Ctx {
            spec: p.spec(),
            codec: p.codec(),
            bytes: &[],
            detected: None,
            document: Some(doc),
            format: None,
        };
        let rules: Vec<&dyn CheckRule> = p
            .check_rules()
            .iter()
            .copied()
            .filter(|r| r.input() == CheckInput::Document)
            .collect();
        let mut report = check::run_document_rules(&ctx, &rules);
        if rules.is_empty() {
            report.notes.push(NO_DOCUMENT_CHECKS.into());
        }
        Ok(report)
    }
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
