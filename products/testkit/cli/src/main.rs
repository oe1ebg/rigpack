//! `rigpack-testkit`: the command line and MCP server of the test product (SPEC R7, R13, R14). The two synthetic packs
//! toyclone and toypacket behind `rigpack-cli`, with their radios. Never released.
//!
//! The binary holds one static product and hands it to the shell. Nothing here supplies a pack, a spec or a rule at
//! run time.

use std::process::ExitCode;

use rigpack_cli::{Product, RadioEntry};
use rigpack_codec::Kit;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::{TpGate, TOYPACKET};

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

static RADIOS: [RadioEntry; 2] = [
    RadioEntry::of::<TcGate>(rigpack_pack_toyclone::driver::expected_identity),
    RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity),
];

static PRODUCT: Product = Product {
    name: "rigpack-testkit",
    version: env!("CARGO_PKG_VERSION"),
    about: "The test product of rigpack: the synthetic packs toyclone and toypacket",
    kit: &KIT,
    extensions: &[],
    radios: &RADIOS,
};

fn main() -> ExitCode {
    rigpack_cli::main(&PRODUCT)
}

#[cfg(test)]
mod tests;
