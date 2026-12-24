use std::{fmt, io, path::PathBuf};

use crate::{
    KeyPath, Origin,
    layer::MAX_DEPTH,
    loader::{DEFAULT, LOCAL},
};

/// Why a configuration could not be loaded or read.
///
/// Messages name keys, positions and the run mode. This crate never puts any other value from the
/// configuration in them, because it may be secret. A type's own `Deserialize` implementation can,
/// and so can the seed given to [`Config::extract_seed`](crate::Config::extract_seed).
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A file exists but could not be read.
    #[error("cannot read {path}")]
    Read {
        /// The file.
        path: PathBuf,
        /// The cause.
        source: io::Error,
    },
    /// `default.toml` does not exist.
    #[error("{path} does not exist")]
    MissingDefault {
        /// Where the file should be.
        path: PathBuf,
    },
    /// The selected run mode has no file.
    #[error("run mode `{mode}`, set by {origin}, needs {path}, which does not exist")]
    MissingRunMode {
        /// The run mode.
        mode: String,
        /// What selected it.
        origin: Origin,
        /// Where the file should be.
        path: PathBuf,
    },
    /// The run mode cannot name a file.
    #[error(
        "{origin}: a run mode has only ASCII letters, digits, `-` and `_`, and is not `{DEFAULT}` or `{LOCAL}`"
    )]
    InvalidRunMode {
        /// What selected it.
        origin: Origin,
    },
    /// `local.toml` or the file of a run mode sets `run_mode`.
    #[error(
        "{origin}: `run_mode` belongs in {DEFAULT}.toml, because it decides which files are read"
    )]
    MisplacedRunMode {
        /// Where it is set.
        origin: Origin,
    },
    /// A file or the name of an environment variable is malformed.
    #[error("{origin}: {message}")]
    Syntax {
        /// The position of the problem.
        origin: Origin,
        /// What is wrong.
        message: String,
    },
    /// A value from an environment variable or the program cannot be set.
    #[error("{origin}: `{key}` {message}")]
    InvalidOverride {
        /// The value.
        key: KeyPath,
        /// What sets it.
        origin: Origin,
        /// What is wrong.
        message: String,
    },
    /// A reference points at nothing.
    #[error("{origin}: `{key}` refers to `{target}`, which is not defined")]
    UndefinedReference {
        /// The value holding the reference.
        key: KeyPath,
        /// What it refers to.
        target: KeyPath,
        /// Where the value is written.
        origin: Origin,
    },
    /// References form a loop.
    #[error("{origin}: references form a loop: {}", quoted(chain, " -> "))]
    ReferenceCycle {
        /// The keys in the loop, with the tables and arrays that it goes through. It starts with a
        /// reference, and ends with the same one again.
        chain: Vec<KeyPath>,
        /// Where the first key is written.
        origin: Origin,
    },
    /// Too many tables, arrays and references lead to a value.
    #[error(
        "{origin}: `{key}` is in a chain of more than {MAX_DEPTH} tables, arrays and references"
    )]
    TooDeep {
        /// The value that is past the limit, or one that leads past it.
        key: KeyPath,
        /// Where it is written.
        origin: Origin,
    },
    /// A table or an array is used inside text.
    #[error("{origin}: `{key}` puts `{target}` inside text, but it is {kind}")]
    NotText {
        /// The value holding the reference.
        key: KeyPath,
        /// What it refers to.
        target: KeyPath,
        /// What the target is.
        kind: &'static str,
        /// Where the value is written.
        origin: Origin,
    },
    /// A value does not fit the Rust type it is read into.
    #[error("{origin}: {}{message}", display_key(key))]
    Mismatch {
        /// The value. The path is empty for the whole configuration.
        key: KeyPath,
        /// Where it is written.
        origin: Origin,
        /// What is wrong.
        message: String,
    },
    /// Nothing has read a value, so its key may be misspelled.
    #[error("{origin}: `{key}` is set, but nothing reads it")]
    Unused {
        /// The value.
        key: KeyPath,
        /// Where it is written.
        origin: Origin,
    },
    /// The key passed to [`Config::extract_at`](crate::Config::extract_at) is not defined.
    #[error("`{key}` is not defined")]
    MissingKey {
        /// The key.
        key: KeyPath,
    },
    /// The program named a key that is not written like one.
    #[error("`{text}` is not a key such as `server.port`")]
    InvalidKey {
        /// The text.
        text: String,
    },
}

/// Lists `keys` in backticks.
pub fn quoted(keys: impl IntoIterator<Item: fmt::Display>, separator: &str) -> String {
    let keys: Vec<_> = keys.into_iter().map(|key| format!("`{key}`")).collect();
    keys.join(separator)
}

fn display_key(key: &KeyPath) -> String {
    if key.segments().is_empty() {
        String::new()
    } else {
        format!("`{key}`: ")
    }
}
