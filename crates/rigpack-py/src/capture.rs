//! `capture_export` and `capture_import`: pcapng export and import of a recorded session (P50). Bytes in, bytes or a
//! dict out; the conversion is the product's command line code ([`rigpack_cli::capture_export_bytes`]). These are not
//! binding-dictionary functions, like the radio functions. They open no port and send nothing.

use pyo3::prelude::*;
use pyo3::types::PyBytes;
use rigpack_cli::CaptureFileError;

use crate::api::guard;
use crate::convert::{bytes_of, to_py};
use crate::errors::raise;

fn error(py: Python<'_>, e: CaptureFileError) -> PyErr {
    let err = raise(py, "parse", e.message);
    let _ = err.value(py).setattr("offset", e.offset);
    err
}

/// A transcript (JSON), a debug capture (text) or a pcapng wire log as pcapng bytes.
#[pyfunction]
pub fn capture_export<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyBytes>> {
    guard(py, || {
        let bytes = bytes_of(data, "data")?;
        let out = rigpack_cli::capture_export_bytes(&bytes).map_err(|e| error(py, e))?;
        Ok(PyBytes::new(py, &out))
    })
}

/// The transcript of a pcapng or wire log: a dict with `transcript`, `cut_off` and `cut_offset` (the byte offset of
/// the incomplete block of a log that was cut off, else `None`).
#[pyfunction]
pub fn capture_import<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyAny>,
) -> PyResult<Bound<'py, PyAny>> {
    guard(py, || {
        let bytes = bytes_of(data, "data")?;
        let (transcript, cut) =
            rigpack_cli::capture_import_bytes(&bytes).map_err(|e| error(py, e))?;
        let doc = serde_json::json!({
            "transcript": transcript,
            "cut_off": cut.is_some(),
            "cut_offset": cut,
        });
        to_py(py, &doc)
    })
}
