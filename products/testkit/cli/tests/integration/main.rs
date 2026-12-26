//! Integration tier of the test product's binary (SPEC R16): the built `rigpack-testkit` as a child process, over
//! `conformance/toyclone/` and `conformance/toypacket/`: the file subcommands, the radio subcommands without a port
//! and stdio MCP sessions. Every `--json` value is validated against its kit schema with `rigpack-conformance`. No
//! test opens a port or a device, and every child's data folder is a temporary folder.
//!
//! Run with `cargo test -p rigpack-testkit-cli --features integration`.
#![cfg(feature = "integration")]

mod common;
mod files;
mod mcp;
mod radio;
mod report;
