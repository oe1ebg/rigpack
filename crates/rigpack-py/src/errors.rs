//! The exception classes (the `error_kinds` of `spec/dictionary/binding_api.json`): one base class `RigpackError` and
//! one subclass per kind, each with a class attribute `kind`. The classes are made at module init under the module's
//! own name, so that they pickle and print as `<module>.ParseError`.

use pyo3::prelude::*;
use pyo3::sync::PyOnceLock;
use pyo3::types::PyType;
use rigpack_spec::Error;

/// (kind, class name) of every subclass.
pub const KINDS: [(&str, &str); 12] = [
    ("parse", "ParseError"),
    ("unknown_format", "UnknownFormatError"),
    ("spec", "SpecError"),
    ("document", "DocumentError"),
    ("field_type", "FieldTypeError"),
    ("unsupported", "UnsupportedError"),
    ("request", "RequestError"),
    ("json", "JsonError"),
    ("transport", "TransportError"),
    ("driver", "DriverError"),
    ("refused", "RefusedError"),
    ("internal", "InternalError"),
];

struct Classes {
    base: Py<PyType>,
    kinds: Vec<(&'static str, Py<PyType>)>,
}

static CLASSES: PyOnceLock<Classes> = PyOnceLock::new();

fn make(py: Python<'_>, module: &str) -> PyResult<Classes> {
    let exception = py.get_type::<pyo3::exceptions::PyException>();
    let name = std::ffi::CString::new(format!("{module}.RigpackError"))
        .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
    let base = PyErr::new_type(py, &name, None, Some(&exception), None)?;
    let mut kinds = Vec::new();
    for (kind, class) in KINDS {
        let name = std::ffi::CString::new(format!("{module}.{class}"))
            .map_err(|e| pyo3::exceptions::PyValueError::new_err(e.to_string()))?;
        let t = PyErr::new_type(py, &name, None, Some(base.bind(py)), None)?;
        t.bind(py).setattr("kind", kind)?;
        kinds.push((kind, t));
    }
    Ok(Classes { base, kinds })
}

/// Make the classes (once) and add them to the module.
pub fn register(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let py = m.py();
    let module = m.name()?.to_string();
    let classes = CLASSES.get_or_try_init(py, || make(py, &module))?;
    m.add("RigpackError", classes.base.bind(py))?;
    for ((_, class), (_, t)) in KINDS.iter().zip(&classes.kinds) {
        m.add(*class, t.bind(py))?;
    }
    Ok(())
}

/// An exception of `kind` with `message`. Falls back to a `RuntimeError` when the module was not initialised.
pub fn raise(py: Python<'_>, kind: &str, message: String) -> PyErr {
    let found = CLASSES
        .get(py)
        .and_then(|c| c.kinds.iter().find(|(k, _)| *k == kind));
    match found {
        Some((_, t)) => match t.bind(py).call1((message.as_str(),)) {
            Ok(instance) => PyErr::from_value(instance),
            Err(e) => e,
        },
        None => pyo3::exceptions::PyRuntimeError::new_err(format!("{kind}: {message}")),
    }
}

/// A caller error: the arguments cannot be served as given.
pub fn request(py: Python<'_>, message: impl Into<String>) -> PyErr {
    raise(py, "request", message.into())
}

/// A bug of the binding itself (a panic, say).
pub fn internal(py: Python<'_>, message: impl Into<String>) -> PyErr {
    raise(py, "internal", message.into())
}

/// A `refused` error: a gate said no.
pub fn refused(py: Python<'_>, message: impl Into<String>) -> PyErr {
    raise(py, "refused", message.into())
}

/// Set the attribute `name` of the exception instance (`None` when the value is absent).
fn attach<'py>(
    err: &PyErr,
    py: Python<'py>,
    name: &str,
    value: impl IntoPyObject<'py>,
) -> PyResult<()> {
    err.value(py).setattr(name, value)
}

/// A radio error: kind `driver` (with `code` and `exit_code`) or `transport`.
pub fn radio_error(
    py: Python<'_>,
    kind: &str,
    message: String,
    code: Option<String>,
    exit_code: u8,
) -> PyErr {
    let err = raise(py, kind, message);
    // (the attributes are best effort: the class exists, so setting an attribute on its instance cannot fail)
    let _ = attach(&err, py, "code", code);
    let _ = attach(&err, py, "exit_code", exit_code);
    err
}

/// The exception for an error of the codec.
pub fn from_core(py: Python<'_>, e: &Error) -> PyErr {
    let (kind, offset, region) = match e {
        Error::Parse { location, .. } => (
            "parse",
            Some(location.offset),
            Some(location.region.clone()),
        ),
        Error::UnknownFormat(_) => ("unknown_format", None, None),
        Error::Spec(_) => ("spec", None, None),
        Error::Document(_) => ("document", None, None),
        Error::FieldType(_) => ("field_type", None, None),
        Error::Unsupported(_) => ("unsupported", None, None),
        Error::Request(_) => ("request", None, None),
        Error::Json(_) => ("json", None, None),
    };
    let err = raise(py, kind, e.to_string());
    if kind == "parse" {
        let _ = attach(&err, py, "offset", offset);
        let _ = attach(&err, py, "region", region);
    }
    err
}

/// `rigpack_spec::Result` to `PyResult`.
pub fn run<T>(py: Python<'_>, r: rigpack_spec::Result<T>) -> PyResult<T> {
    r.map_err(|e| from_core(py, &e))
}
