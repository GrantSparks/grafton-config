use std::fmt;

use serde::de::DeserializeOwned;

use crate::{Error, KeyPath, de::Failure, tree::Node};

/// A loaded configuration: every layer merged and every reference resolved.
///
/// Read it into as many types as you like. Each part of a program can declare a struct with only
/// the keys it needs and extract that.
#[derive(Clone)]
pub struct Config(pub(crate) Node<String>);

impl Config {
    /// Reads the whole configuration into `T`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Mismatch`] if the values do not fit `T`.
    pub fn extract<T: DeserializeOwned>(&self) -> Result<T, Error> {
        read(&self.0, &KeyPath::default())
    }

    /// Reads the value at `key`, such as `server` or `server.tls`, into `T`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::MissingKey`] if nothing is defined there, or [`Error::Mismatch`] if the
    /// value does not fit `T`.
    pub fn extract_at<T: DeserializeOwned>(&self, key: &str) -> Result<T, Error> {
        let key = KeyPath::parse(key).ok_or_else(|| Error::InvalidKey {
            text: key.to_owned(),
        })?;
        match self.0.find(key.segments())? {
            Some(node) => read(&node, &key),
            None => Err(Error::MissingKey { key }),
        }
    }

    /// Checks that every value has been read, either into a type or by a reference.
    ///
    /// Call it after the last `extract` to catch misspelled keys and variables. It cannot see
    /// inside a struct that uses `#[serde(flatten)]`, which reads every key.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unused`] for the first value that nothing has read.
    pub fn deny_unused(&self) -> Result<(), Error> {
        self.0
            .first_unused(&KeyPath::default())
            .map_or(Ok(()), |(key, origin)| {
                Err(Error::Unused {
                    key,
                    origin: origin.clone(),
                })
            })
    }
}

fn read<T: DeserializeOwned>(node: &Node<String>, key: &KeyPath) -> Result<T, Error> {
    T::deserialize(node).map_err(|failure: Failure| failure.into_error(key, &node.origin))
}

/// Lists keys and where they were written. Values are left out because they may be secret.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn collect(node: &Node<String>, path: &KeyPath, keys: &mut Vec<(String, String)>) {
            let children = node.children();
            if children.is_empty() {
                keys.push((path.to_string(), node.origin.to_string()));
            }
            for (key, node) in children {
                collect(node, &path.join(key), keys);
            }
        }
        let mut keys = Vec::new();
        collect(&self.0, &KeyPath::default(), &mut keys);
        f.debug_map().entries(keys).finish()
    }
}
