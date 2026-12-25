//! The part of the Python package `grafton_config` that is written in Rust.
//!
//! It loads configurations and reads from them. What a program sees of the package is written in
//! Python, which also turns type hints into a [`Schema`] and what was read into objects.

mod convert;
mod schema;

use std::{ffi::OsString, path::PathBuf};

use grafton_config::Loader;
use pyo3::{prelude::*, types::PyString};

use convert::{origin, raise};
use schema::{Schema, Value};

#[pymodule]
mod _native {
    #[pymodule_export]
    use super::{Config, Schema, load};

    #[pymodule_export]
    const VERSION: &str = env!("CARGO_PKG_VERSION");

    /// The compiler and the platform.
    #[pymodule_export]
    const BUILD: &str = env!("BUILD");
}

/// Loads `directory`. Other threads can run meanwhile, so nothing in the loader belongs to Python.
#[pyfunction]
fn load(
    py: Python<'_>,
    directory: PathBuf,
    env_prefix: Option<String>,
    env_vars: Vec<(String, String)>,
    env: Vec<(OsString, OsString)>,
    overrides: Vec<(String, Bound<'_, PyString>, String)>,
) -> PyResult<Config> {
    let mut loader = Loader::new(directory).env(env);
    if let Some(prefix) = env_prefix {
        loader = loader.env_prefix(prefix);
    }
    for (name, key) in env_vars {
        loader = loader.env_var(name, key);
    }
    for (key, text, source) in overrides {
        let text = match text.to_str() {
            Ok(text) => text.into(),
            // The command line had other bytes than text. The crate says which flag that was.
            Err(_) => text.extract::<OsString>()?,
        };
        loader = loader.set(key, text, source);
    }
    let config = py.detach(|| loader.load());
    config.map(Config).map_err(|error| raise(py, error))
}

#[pyclass(frozen, module = "grafton_config._native")]
struct Config(grafton_config::Config);

#[pymethods]
impl Config {
    /// Reads the value at `key`, or everything if that is `None`.
    fn read(&self, py: Python<'_>, key: Option<&str>, schema: &Schema) -> PyResult<Value> {
        let value = key.map_or_else(
            || self.0.extract_seed(schema),
            |key| self.0.extract_at_seed(key, schema),
        );
        value.map_err(|error| raise(py, error))
    }

    /// Where the key and its value come from.
    fn origin_at<'py>(
        &self,
        py: Python<'py>,
        key: &str,
    ) -> PyResult<(Bound<'py, PyAny>, Bound<'py, PyAny>)> {
        let provenance = self.0.origin_at(key).map_err(|error| raise(py, error))?;
        Ok((
            origin(py, provenance.key_origin())?,
            origin(py, provenance.value_origin())?,
        ))
    }

    fn deny_unused(&self, py: Python<'_>) -> PyResult<()> {
        self.0.deny_unused().map_err(|error| raise(py, error))
    }

    fn __repr__(&self) -> String {
        format!("{:?}", self.0)
    }
}
