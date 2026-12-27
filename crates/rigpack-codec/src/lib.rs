//! `rigpack-codec`: the sans-IO codec of rigpack (SPEC R4 to R7, R20). No sockets, no serial port, no async, no
//! `unsafe`. Everything is driven by a pack's spec (`rigpack-spec`); there is no global spec.
//!
//! * [`pack`]: the pack interface ([`Pack`], [`Kit`]).
//! * [`format`]: the [`Format`] trait and the generic [`format::walker`] (field codec).
//! * [`field_type`]: the extra field types a pack registers.
//! * [`detect`]: the detection result.
//! * [`document`]: the radio document, export and import options, parsed files.
//! * [`apply`]: a configuration applied over a base image (`Kit::apply`, ADR 0053).
//! * [`edit`]: table edits with renumbering of references and derived values (R21).
//! * [`edit_api`]: the six edit functions of the shells (channel lists, channels, settings) over a parsed file.
//! * [`doc_schema`]: the generated JSON Schema of a pack's documents and the validation of an export (ADR 0033 WP6).
//! * [`lookup`]: dictionary lookup and search, versions and command description (ADR 0031).
//! * [`secrets`]: secret fields (R20).
//! * [`mask`]: keyed masking of fields and the injectable seed source (ADR 0033 WP5).
//! * [`check`], [`normalise`]: the check framework and the generic normalisation rules.
//! * [`volatile`]: volatile byte ranges as file spans (F23).
//! * [`notes`], [`template`], [`defaults`], [`convert`]: notes, merging a document into a template, building from the
//!   defaults of the spec and converting between formats (ADR 0018). Never used on a write path to a radio.
//! * [`diff`], [`dump`], [`yaml`]: diff by meaning, region dumps, the YAML form of a document.
//! * [`testkit`] (tests only): a small synthetic pack for tests.

pub mod apply;
pub mod attributes;
pub mod check;
pub mod convert;
pub mod defaults;
pub mod dependencies;
pub mod detect;
pub mod diff;
pub mod doc_schema;
pub mod document;
pub mod dump;
pub mod edit;
pub mod edit_api;
mod edit_limits;
mod eligible;
pub mod field_type;
pub mod format;
pub mod lookup;
pub mod mask;
pub mod names;
pub mod normalise;
pub mod notes;
pub mod options;
pub mod pack;
pub mod secrets;
mod tag;
pub mod template;
pub mod volatile;
pub mod yaml;

#[cfg(test)]
mod doc_schema_tests;
#[cfg(test)]
mod lookup_tests;
#[cfg(test)]
mod mask_tests;
#[cfg(test)]
pub mod testkit;

pub use apply::{ApplyOptions, ApplyOutcome};
pub use check::{CanonicalRange, CheckInput, CheckRule, Ctx, Finding, Report, Severity};
pub use convert::ConvertBase;
pub use detect::Detected;
pub use document::{Decoded, Document, ExportMode, ExportOptions, ImportOptions, Parsed};
pub use edit::{Applied, Edit, EditOutcome};
pub use field_type::{FieldType, FieldTypes};
pub use format::walker::{Codec, EncodeOptions, Missing};
pub use format::Format;
pub use mask::{DeterministicSeeds, SeedSource};
pub use notes::Note;
pub use options::{PackOption, PackOptions};
pub use pack::{Kit, Pack};
pub use rigpack_spec::{embed_spec, Error, Location, Result, Spec};
pub use secrets::{Secrets, SecretsSource};
pub use volatile::{volatile_spans, VolatileSpan};
