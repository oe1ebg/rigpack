//! `rigpack-py`: the Python binding of rigpack (SPEC R12, ADR 0024), as a library over a product's static
//! [`rigpack_cli::Product`].
//!
//! The binding converts types and nothing else: documents between `serde_json::Value` and Python dicts and lists, bytes
//! in and out, errors to the exception classes of the dictionary's `error_kinds`. Every decision (what a file is, what
//! a check finds, which frames may be sent) is taken in the kit's crates, from the specs the product compiled in.
//!
//! * The file functions run the codec of the product's kit ([`api`]).
//! * `ports`, `read`, `read_diagnostic`, `read_record`, `device_info`, `write` and `restore` run as the product's command line commands, in process ([`radio`]). Python gets their
//!   JSON results. It gets no machine and no frame, and there is no second session loop.
//! * `capture_export` and `capture_import` convert a recorded session to and from pcapng ([`capture`]), like the radio
//!   functions outside the binding dictionary (P50).
//! * Nothing is loaded at run time: no function, environment variable, file or Python argument supplies a pack, a
//!   spec, a dictionary, an allowlist or a gate rule.
//!
//! A product crate (a `cdylib` with a `#[pymodule]`) calls [`init`] with its static product.

mod api;
mod capture;
mod convert;
mod errors;
pub mod radio;
mod seed;

use pyo3::prelude::*;
use rigpack_cli::Product;

pub use api::{guard, product};
pub use errors::{from_core, KINDS};

/// Fill the module `m` of a product: the file functions, the radio operations, the exception classes and
/// `__version__`.
pub fn init(m: &Bound<'_, PyModule>, product: &'static Product) -> PyResult<()> {
    api::set_product(product).map_err(pyo3::exceptions::PyRuntimeError::new_err)?;
    macro_rules! functions {
        ($($module:ident :: $f:ident),* $(,)?) => {
            $(m.add_function(wrap_pyfunction!($module::$f, m)?)?;)*
        };
    }
    functions!(
        api::detect,
        api::check,
        api::info,
        api::export,
        api::build,
        api::convert,
        api::diff,
        api::dump,
        api::regions,
        api::dict_lookup,
        api::dict_search,
        api::spec_version,
        api::command_describe,
        api::classify_ports,
        api::link_settings,
        api::channel_lists,
        api::channels_get,
        api::channels_set,
        api::channels_delete,
        api::channels_add,
        api::channels_duplicate,
        api::channels_move,
        api::channels_set_many,
        api::settings_get,
        api::settings_set,
        api::document_schema,
        api::validate_document,
        api::document_to_yaml_text,
        api::document_from_yaml_text,
        radio::ports,
        radio::read,
        radio::read_diagnostic,
        radio::read_record,
        radio::files_list,
        radio::files_export,
        radio::device_info,
        radio::write,
        radio::restore,
        radio::identify,
        capture::capture_export,
        capture::capture_import,
    );
    errors::register(m)?;
    m.add("__version__", product.version)?;
    Ok(())
}
