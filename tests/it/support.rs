//! A temporary configuration directory that ignores the real environment.

use std::{ffi::OsString, fmt::Write as _, fs, path::Path, sync::mpsc, thread, time::Duration};

use grafton_config::{Config, Error, Loader};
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

/// What is said about text that should have been an array or a table.
pub const NOT_TOML: &str = r#"expected a TOML array such as ["a", "b"] or table such as { a = 1 }"#;

/// Loads `default` as the only file.
pub fn load(default: &str) -> Result<Config, Error> {
    files(&[("default.toml", default)]).loader().load()
}

/// Loads `default` as the only file, and variables with the prefix `APP`.
pub fn load_with<K: Into<OsString>, V: Into<OsString>>(
    default: &str,
    variables: impl IntoIterator<Item = (K, V)>,
) -> Result<Config, Error> {
    files(&[("default.toml", default)])
        .loader()
        .env_prefix("APP")
        .env(variables)
        .load()
}

pub fn extract<T: DeserializeOwned>(default: &str) -> Result<T, Error> {
    load(default)?.extract()
}

/// A file with a chain of `links` values and then `last`. Each of them is written as `link`, in
/// which `NEXT` is the key of the next one. The keys are in the order of the chain or `backwards`.
pub fn chain(link: &str, links: usize, last: &str, backwards: bool) -> String {
    let key = |i: usize| format!("k{:03}", if backwards { links - i } else { i });
    let mut config = format!("{} = {last}\n", key(links));
    for i in 0..links {
        let link = link.replace("NEXT", &key(i + 1));
        writeln!(config, "{} = {link}", key(i)).unwrap();
    }
    config
}

/// Runs `test`, and fails if that takes too long, so that a mistake cannot make it run forever.
pub fn in_time(test: impl FnOnce() + Send + 'static) {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        test();
        sender.send(())
    });
    let done = receiver.recv_timeout(Duration::from_secs(5));
    done.expect("the test passes in time");
}

/// The error as text, with the temporary directory removed.
pub fn message<T>(result: Result<T, Error>) -> String {
    short(&result.err().expect("an error").to_string())
}

/// `text` without the temporary directory in front of the name of a file.
pub fn short(text: &str) -> String {
    match text.split_once(".toml:") {
        Some((path, rest)) => format!("{}.toml:{rest}", path.rsplit(['/', '\\']).next().unwrap()),
        None => text.to_owned(),
    }
}
