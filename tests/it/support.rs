//! A temporary configuration directory that ignores the real environment.

use std::{fs, path::Path};

use grafton_config::{Error, Loader};
use serde::de::DeserializeOwned;
use tempfile::TempDir;

pub struct Files(TempDir);

pub fn files(files: &[(&str, &str)]) -> Files {
    let dir = tempfile::tempdir().unwrap();
    for (name, text) in files {
        fs::write(dir.path().join(name), text).unwrap();
    }
    Files(dir)
}

impl Files {
    pub fn path(&self) -> &Path {
        self.0.path()
    }

    pub fn loader(&self) -> Loader {
        Loader::new(self.path()).env::<String, String>([])
    }
}

pub fn extract<T: DeserializeOwned>(default: &str) -> Result<T, Error> {
    files(&[("default.toml", default)])
        .loader()
        .load()?
        .extract()
}

/// The error as text, with the temporary directory removed.
pub fn message<T>(result: Result<T, Error>) -> String {
    let text = result.err().expect("an error").to_string();
    match text.split_once(".toml:") {
        Some((path, rest)) => format!("{}.toml:{rest}", path.rsplit(['/', '\\']).next().unwrap()),
        None => text,
    }
}
