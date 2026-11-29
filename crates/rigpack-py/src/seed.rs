//! The seed source of the Python binding (ADR 0033 WP5): the standard library's `os.urandom`, the operating system's
//! secure source. A kit that has a source of its own keeps it; there is no fallback to a weak value.

use pyo3::prelude::*;
use rigpack_codec::SeedSource;

/// `os.urandom`.
#[derive(Debug)]
pub struct UrandomSeeds;

impl SeedSource for UrandomSeeds {
    fn fill(&self, out: &mut [u8]) -> Result<(), String> {
        let bytes: Vec<u8> = Python::attach(|py| {
            py.import("os")?
                .call_method1("urandom", (out.len(),))?
                .extract::<Vec<u8>>()
        })
        .map_err(|_| "os.urandom failed".to_owned())?;
        if bytes.len() != out.len() {
            return Err("os.urandom gave too few bytes".to_owned());
        }
        out.copy_from_slice(&bytes);
        Ok(())
    }
}

/// The source that the binding gives a kit without one.
pub static URANDOM_SEEDS: UrandomSeeds = UrandomSeeds;
