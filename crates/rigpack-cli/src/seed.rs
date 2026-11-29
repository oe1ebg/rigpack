//! The seed source of the command line and the MCP server (ADR 0033 WP5): the operating system's secure random source,
//! through `getrandom`. A kit that has a source of its own keeps it; there is no fallback to a weak value.

use rigpack_codec::SeedSource;

/// The operating system's secure random source.
#[derive(Debug)]
pub struct OsSeeds;

impl SeedSource for OsSeeds {
    fn fill(&self, out: &mut [u8]) -> Result<(), String> {
        getrandom::fill(out).map_err(|_| "the operating system's random source failed".to_owned())
    }
}

/// The source that [`crate::Product::seeded_kit`] gives a kit without one.
pub static OS_SEEDS: OsSeeds = OsSeeds;
