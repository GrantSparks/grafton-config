//! Turns errors and origins into the Python classes for them, which have the same fields.

use grafton_config::{Error, KeyPath, Origin};
use pyo3::{prelude::*, types::PyTuple};

/// The Python exception for `error`, or the one that keeps it from being made.
pub fn raise(py: Python<'_>, error: Error) -> PyErr {
    exception(py, error).unwrap_or_else(|error| error)
}

fn exception(py: Python<'_>, error: Error) -> PyResult<PyErr> {
    let errors = py.import("grafton_config.errors")?;
    let message = error.to_string();
    let segments = |key: &KeyPath| PyTuple::new(py, key.segments());
    let place = |place: &Origin| origin(py, place);
    let exception = match &error {
        Error::Read { path, .. } => errors.call_method1("ReadError", (message, path)),
        Error::MissingDefault { path } => {
            errors.call_method1("MissingDefaultError", (message, path))
        }
        Error::MissingRunMode { mode, origin, path } => {
            errors.call_method1("MissingRunModeError", (message, mode, place(origin)?, path))
        }
        Error::InvalidRunMode { origin } => {
            errors.call_method1("InvalidRunModeError", (message, place(origin)?))
        }
        Error::MisplacedRunMode { origin } => {
            errors.call_method1("MisplacedRunModeError", (message, place(origin)?))
        }
        Error::Syntax { origin, .. } => {
            errors.call_method1("ConfigSyntaxError", (message, place(origin)?))
        }
        Error::InvalidOverride { key, origin, .. } => errors.call_method1(
            "InvalidOverrideError",
            (message, segments(key)?, place(origin)?),
        ),
        Error::UndefinedReference {
            key,
            target,
            origin,
        } => errors.call_method1(
            "UndefinedReferenceError",
            (message, segments(key)?, segments(target)?, place(origin)?),
        ),
        Error::ReferenceCycle { chain, origin } => {
            let chain: PyResult<Vec<_>> = chain.iter().map(segments).collect();
            let chain = PyTuple::new(py, chain?)?;
            errors.call_method1("ReferenceCycleError", (message, chain, place(origin)?))
        }
        Error::TooDeep { key, origin } => {
            errors.call_method1("TooDeepError", (message, segments(key)?, place(origin)?))
        }
        Error::NotText {
            key,
            target,
            origin,
            ..
        } => errors.call_method1(
            "NotTextError",
            (message, segments(key)?, segments(target)?, place(origin)?),
        ),
        Error::Mismatch { key, origin, .. } => {
            errors.call_method1("MismatchError", (message, segments(key)?, place(origin)?))
        }
        Error::Unused { key, origin } => {
            errors.call_method1("UnusedError", (message, segments(key)?, place(origin)?))
        }
        Error::MissingKey { key } => {
            errors.call_method1("MissingKeyError", (message, segments(key)?))
        }
        Error::InvalidKey { text } => errors.call_method1("InvalidKeyError", (message, text)),
        // A later version of the crate can have other errors. Their messages have no values either.
        _ => errors.call_method1("ConfigError", (message,)),
    };
    let exception = PyErr::from_value(exception?);
    if let Error::Read { source, .. } = error {
        exception.set_cause(py, Some(source.into()));
    }
    Ok(exception)
}

pub fn origin<'py>(py: Python<'py>, origin: &Origin) -> PyResult<Bound<'py, PyAny>> {
    let origins = py.import("grafton_config.origins")?;
    match origin {
        Origin::File { path, line, column } => {
            origins.call_method1("FileOrigin", (path.as_os_str(), line, column))
        }
        Origin::Variable(name) => origins.call_method1("VariableOrigin", (&**name,)),
        Origin::Program(name) => origins.call_method1("ProgramOrigin", (&**name,)),
        // A later version of the crate can have other origins.
        _ => origins.call_method1("Origin", (origin.to_string(),)),
    }
}
