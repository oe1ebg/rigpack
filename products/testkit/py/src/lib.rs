//! `rigpack_testkit._testkit`: the test product of the Python binding (ADR 0024). The two synthetic packs toyclone and
//! toypacket behind `rigpack-py`, built into the wheel `rigpack-testkit` with maturin. Never released.
//!
//! The module holds one static product and hands it to the binding. No function, environment variable, file or Python
//! argument supplies a pack, a spec or a rule.

use pyo3::prelude::*;
use rigpack_cli::{Product, RadioEntry};
use rigpack_codec::Kit;
use rigpack_pack_toyclone::gate::TcGate;
use rigpack_pack_toyclone::TOYCLONE;
use rigpack_pack_toypacket::{TpGate, TOYPACKET};

// the fake radios of the Python tests: compiled only with the feature `fake-radios`
#[cfg(feature = "fake-radios")]
mod fake;

static KIT: Kit = Kit::new(&[&TOYCLONE, &TOYPACKET]);

static RADIOS: [RadioEntry; 2] = [
    RadioEntry::of::<TcGate>(rigpack_pack_toyclone::driver::expected_identity),
    RadioEntry::of::<TpGate>(rigpack_pack_toypacket::driver::expected_identity),
];

static PRODUCT: Product = Product {
    name: "rigpack-testkit",
    version: env!("CARGO_PKG_VERSION"),
    about: "The test product of the rigpack Python binding",
    kit: &KIT,
    extensions: &[],
    radios: &RADIOS,
};

/// The native module of the package `rigpack_testkit`; import the package, not this module.
#[pymodule]
fn _testkit(m: &Bound<'_, PyModule>) -> PyResult<()> {
    rigpack_py::init(m, &PRODUCT)?;
    #[cfg(feature = "fake-radios")]
    fake::register(m)?;
    Ok(())
}
