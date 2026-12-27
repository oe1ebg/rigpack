//! The shared conformance harness of rigpack (SPEC R16, R11, R9): a dev-only crate (never a normal dependency, never
//! published) that every pack's integration tier calls.
//!
//! * [`files::run`] replays the fixtures of `conformance/<pack>/` (made by `tools/make_fixtures.py`, from its own
//!   facts and not through the code under test) through a [`rigpack_codec::Kit`]: detection, documents, rebuild, the
//!   lossless round trip through JSON and YAML, secrets, check findings and mutants, the result schemas,
//!   normalisation cases and the manifest.
//! * [`gate::replay`] replays a gate corpus (`conformance/<pack>/gate/corpus.json`, with the decisions of the
//!   reference twin) against the Rust gate of any [`rigpack_proto::GatePack`]; [`gate::replay_vendor`] replays a
//!   vendor corpus (`conformance/<pack>/gate/vendor_corpus.json`) against its vendor decision.
//!
//! * [`edits::run`] replays the table edit cases of `conformance/<pack>/edits/` through `Kit::edit`.
//! * [`lookup::run`] replays the lookup cases of `conformance/<pack>/lookup/` through the lookup module of rigpack-codec
//!   (ADR 0031); [`replay_explain`] proves that `Gate::explain` and `Gate::check` give the same verdict.
//! * [`ports::run`] replays the port cases of `conformance/<pack>/ports/` through `classify_ports` and `link_settings`
//!   of rigpack-proto (ADR 0031 step 2).
//! * [`api_edits::run`] replays the edit API cases of `conformance/<pack>/api_edits/` through the edit API of the
//!   codec (`channels_set`, `channels_delete`, `settings_set`), the way a shell calls it.
//! * [`convert::run`] replays the cases of `conformance/<pack>/convert/` and `conformance/<pack>/template/`: merge into
//!   a template, build from defaults and convert (ADR 0018), comparing bytes and notes by case name.
//! * [`apply::run`] replays the cases of `conformance/<pack>/apply/` through `Kit::apply` (ADR 0053), comparing bytes and
//!   notes by case name.
//! * [`results::run`] validates the results of every file fixture (detect, info, regions, dump, diff) against their kit
//!   schemas (SPEC R3).
//! * [`schema::run`] validates the plain and the lossless export of every fixture against the generated document schema
//!   of its format and replays the invalid cases of `conformance/<pack>/schema/` (ADR 0033 WP6).
//!
//! The helpers a pack's own tests need (the fixture list, sidecars, document comparison with the path of the first
//! difference, finding rows, exports and imports) are public, so no pack carries a copy of them.

pub mod api_edits;
pub mod apply;
pub mod convert;
pub mod edits;
pub mod files;
pub mod gate;
pub mod lookup;
pub mod ports;
pub mod results;
pub mod schema;

pub use convert::{run_case, ConvertSummary};
pub use files::{
    assert_same, b64z_normalised, count_files, expected_paths, expected_rows, export, first_diff,
    fixtures, import_with, json_file, kit_export, paths, rows, same, sidecar, FilesSummary, Row,
};
pub use gate::{
    decision, replay, replay_explain, replay_vendor, vendor_decision, ExplainCounts, ReplayCounts,
    VendorCounts,
};
pub use lookup::LookupSummary;
pub use ports::PortsSummary;
pub use results::{assert_result, ResultsSummary};
pub use schema::SchemaSummary;

#[cfg(test)]
mod tests;
