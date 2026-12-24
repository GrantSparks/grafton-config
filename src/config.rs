use std::fmt;

use serde::de::DeserializeOwned;

use crate::{Error, KeyPath, de::Failure, layer::text::EXPECTED, tree::Node};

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
    /// Returns [`Error::MissingKey`] if nothing is defined there. Also fails if `key` is not
    /// written like one, or if the value does not fit `T`.
    pub fn extract_at<T: DeserializeOwned>(&self, key: &str) -> Result<T, Error> {
        let key = KeyPath::parse(key).ok_or_else(|| Error::InvalidKey {
            text: key.to_owned(),
        })?;
        match self.0.follow(key.segments()) {
            (node, []) => read(node, &key),
            (node, rest) if node.plain_text().is_some() => Err(Error::Mismatch {
                key: key.without(rest),
                origin: node.place.origin.clone(),
                message: EXPECTED.to_owned(),
            }),
            _ => Err(Error::MissingKey { key }),
        }
    }

    /// Checks that every value has been read, either into a type or by a reference.
    ///
    /// Call it after the last `extract` to catch misspelled keys and variables. What a clone has
    /// read counts too. Some types [read every key](crate#types-that-hide-what-they-want), so it
    /// cannot see inside them.
    ///
    /// A reference also counts when a later layer has replaced it. Overriding a derived value then
    /// does not make the values it was built from look unused.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Unused`] for the first value that nothing has read.
    pub fn deny_unused(&self) -> Result<(), Error> {
        // The whole configuration is not a key.
        self.0.read();
        self.0.first_unused().map_or(Ok(()), |unused| {
            Err(Error::Unused {
                key: unused.path.into_iter().rev().collect(),
                origin: unused.origin.clone(),
            })
        })
    }
}

fn read<T: DeserializeOwned>(node: &Node<String>, key: &KeyPath) -> Result<T, Error> {
    T::deserialize(node).map_err(|failure: Failure| failure.into_error(key, &node.place.origin))
}

/// Lists keys and where they were written. Values are left out because they may be secret.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn collect(node: &Node<String>, path: &KeyPath, keys: &mut Vec<(String, String)>) {
            let children = node.children();
            if children.is_empty() {
                keys.push((path.to_string(), node.key_place().origin.to_string()));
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
