//! Integration tier of rigpack-cli (SPEC R16): every file subcommand through the library entry point
//! `rigpack_cli::run`, with a test product of both synthetic packs, over `conformance/toyclone/` and
//! `conformance/toypacket/`. Every `--json` value is validated against its kit schema. The fixture lists, the
//! sidecars, the document comparison and the finding rows are the helpers of `rigpack-conformance`.
//!
//! Run with `cargo test -p rigpack-cli --features integration`.
#![cfg(feature = "integration")]

mod capture_import;
mod capture_pcapng;
mod common;
mod convert;
mod device_info;
mod docs;
mod events;
mod extension;
mod interrupt;
mod lost_enter;
mod mcp;
mod options;
mod quoted_content;
mod radio;
mod read;
mod report;
mod schema;
mod secret;
mod secret_outputs;
pub(crate) mod shells;
