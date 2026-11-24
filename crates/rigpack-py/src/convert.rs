//! Type conversion between Python data and `serde_json::Value`: documents are plain data (a dict, list, str, int,
//! float, bool or None), with no JSON text in between. Anything else is refused with a `request` error, so a caller
//! cannot smuggle a value the document schema has no place for.

use std::borrow::Cow;

use pyo3::prelude::*;
use pyo3::types::{
    PyBool, PyBytes, PyDict, PyFloat, PyInt, PyList, PyMemoryView, PyString, PyTuple,
};
use serde_json::{Map, Number, Value};

use crate::errors::request;

/// A JSON value as the Python object it stands for.
pub fn to_py<'py>(py: Python<'py>, v: &Value) -> PyResult<Bound<'py, PyAny>> {
    Ok(match v {
        Value::Null => py.None().into_bound(py),
        Value::Bool(b) => PyBool::new(py, *b).to_owned().into_any(),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.into_pyobject(py)?.into_any()
            } else if let Some(u) = n.as_u64() {
                u.into_pyobject(py)?.into_any()
            } else {
                // (a finite f64 is the only other kind of number serde_json holds)
                n.as_f64().unwrap_or(f64::NAN).into_pyobject(py)?.into_any()
            }
        }
        Value::String(s) => PyString::new(py, s).into_any(),
        Value::Array(a) => {
            let list = PyList::empty(py);
            for item in a {
                list.append(to_py(py, item)?)?;
            }
            list.into_any()
        }
        Value::Object(m) => {
            let dict = PyDict::new(py);
            for (k, item) in m {
                dict.set_item(k, to_py(py, item)?)?;
            }
            dict.into_any()
        }
    })
}

/// A Python object as a JSON value; `what` names the argument in error messages.
pub fn from_py(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Value> {
    let py = obj.py();
    if obj.is_none() {
        return Ok(Value::Null);
    }
    // bool before int: a Python bool is an int
    if let Ok(b) = obj.cast::<PyBool>() {
        return Ok(Value::Bool(b.is_true()));
    }
    if obj.is_instance_of::<PyInt>() {
        if let Ok(i) = obj.extract::<i64>() {
            return Ok(Value::from(i));
        }
        if let Ok(u) = obj.extract::<u64>() {
            return Ok(Value::from(u));
        }
        return Err(request(
            py,
            format!("{what}: the integer does not fit 64 bits"),
        ));
    }
    if obj.is_instance_of::<PyFloat>() {
        let f = obj.extract::<f64>()?;
        return Number::from_f64(f).map(Value::Number).ok_or_else(|| {
            request(
                py,
                format!("{what}: NaN and infinity are not document values"),
            )
        });
    }
    if let Ok(s) = obj.cast::<PyString>() {
        return Ok(Value::String(s.to_cow()?.into_owned()));
    }
    if let Ok(d) = obj.cast::<PyDict>() {
        let mut m = Map::new();
        for (k, v) in d.iter() {
            let key = k
                .cast::<PyString>()
                .map_err(|_| request(py, format!("{what}: object keys must be strings")))?
                .to_cow()?
                .into_owned();
            let value = from_py(&v, what)?;
            m.insert(key, value);
        }
        return Ok(Value::Object(m));
    }
    if let Ok(l) = obj.cast::<PyList>() {
        return l.iter().map(|i| from_py(&i, what)).collect();
    }
    if let Ok(t) = obj.cast::<PyTuple>() {
        return t.iter().map(|i| from_py(&i, what)).collect();
    }
    let kind = obj.get_type().name()?.to_string();
    Err(request(
        py,
        format!("{what}: a {kind} is not a document value"),
    ))
}

/// The bytes of a `bytes`, `bytearray` or `memoryview` argument. Anything else is a `TypeError`.
pub fn bytes_of(obj: &Bound<'_, PyAny>, what: &str) -> PyResult<Vec<u8>> {
    if let Ok(b) = obj.extract::<Cow<'_, [u8]>>() {
        return Ok(b.into_owned());
    }
    if obj.is_instance_of::<PyMemoryView>() {
        return obj.call_method0("tobytes")?.extract::<Vec<u8>>();
    }
    let kind = obj.get_type().name()?.to_string();
    Err(pyo3::exceptions::PyTypeError::new_err(format!(
        "{what}: expected bytes, bytearray or memoryview, got {kind}"
    )))
}

/// Is `obj` a bytes-like value (so that `bytes_of` serves it)?
pub fn is_bytes_like(obj: &Bound<'_, PyAny>) -> bool {
    obj.is_instance_of::<PyBytes>()
        || obj.is_instance_of::<pyo3::types::PyByteArray>()
        || obj.is_instance_of::<PyMemoryView>()
}
