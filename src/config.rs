use std::{fmt, marker::PhantomData};

use serde::de::{DeserializeOwned, DeserializeSeed};

use crate::{Error, KeyPath, Provenance, de::Failure, tree::Node};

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
        self.extract_seed(PhantomData::<T>)
    }

    /// Reads the value at `key`, such as `server` or `server.tls`, into `T`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::MissingKey`] if nothing is defined there. Also fails if `key` is not
    /// written like one, or if the value does not fit `T`.
    pub fn extract_at<T: DeserializeOwned>(&self, key: &str) -> Result<T, Error> {
        self.extract_at_seed(key, PhantomData::<T>)
    }

    /// Reads the whole configuration with `seed`, for a program that learns only when it runs what
    /// to read.
    ///
    /// The seed asks for each value as the type that it wants, so the text of a variable is read as
    /// [that type](crate#environment-variables). It takes a value that it does not want as an
    /// [`IgnoredAny`](serde::de::IgnoredAny), which does not count as reading it. The example
    /// `fields` in the repository has such a seed.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Mismatch`] if the values do not fit. The message of an error that the seed
    /// makes itself is shown as it is, so it should not have a value in it that may be secret.
    pub fn extract_seed<'de, S: DeserializeSeed<'de>>(&self, seed: S) -> Result<S::Value, Error> {
        read(&self.0, &KeyPath::default(), seed)
    }

    /// Reads the value at `key` with `seed`, as [`extract_seed`](Self::extract_seed) does with the
    /// whole configuration.
    ///
    /// # Errors
    ///
    /// Fails like [`extract_at`](Self::extract_at) and [`extract_seed`](Self::extract_seed).
    pub fn extract_at_seed<'de, S: DeserializeSeed<'de>>(
        &self,
        key: &str,
        seed: S,
    ) -> Result<S::Value, Error> {
        let key = KeyPath::from_program(key)?;
        let (node, rest) = self.0.follow(key.segments());
        check_end(node, &key, rest)?;
        read(node, &key, seed)
    }

    /// Says where `key` and its value come from. It does not show the value, and does not count as
    /// reading it.
    ///
    /// ```
    /// # use grafton_config::Loader;
    /// let loader = Loader::new("examples/config").env_prefix("APP");
    /// let config = loader.env([("APP_SERVER__PORT", "6432")]).load()?;
    /// let port = config.origin_at("server.port")?;
    /// assert_eq!(port.value_origin().to_string(), "environment variable APP_SERVER__PORT");
    /// # Ok::<(), grafton_config::Error>(())
    /// ```
    ///
    /// The two origins differ only if a reference like `"${defaults}"` is involved, which copies
    /// its target:
    ///
    /// | Written as | Key | Origin of the key | Origin of the value |
    /// | --- | --- | --- | --- |
    /// | `port = 5432` | `port` | `5432` | `5432` |
    /// | `url = "http://${host}"` | `url` | the text | the text, and not what is put into it |
    /// | `client = "${defaults}"` | `client` | the reference | the value of `defaults` |
    /// | | `client.name` | the same reference | the value of `defaults.name` |
    ///
    /// If the target is a reference too, the value is the one at the end of the chain. A table that
    /// several layers write comes from the first of them.
    ///
    /// # Errors
    ///
    /// Returns [`Error::MissingKey`] if nothing is defined there. Also fails if `key` is not
    /// written like one.
    pub fn origin_at(&self, key: &str) -> Result<Provenance, Error> {
        let key = KeyPath::from_program(key)?;
        let (node, provenance, rest) = self.0.trace(key.segments());
        check_end(node, &key, rest)?;
        Ok(provenance)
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
    /// Reading a variable such as `{ port = 1 }` as a string reads every key in that text, but not
    /// the other keys that the table has from the files.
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

/// Fails if `key` leads no further than to `node`, with `rest` left over.
fn check_end(node: &Node<String>, key: &KeyPath, rest: &[String]) -> Result<(), Error> {
    if rest.is_empty() {
        return Ok(());
    }
    let error = node.not_a_collection(key, rest);
    Err(error.unwrap_or_else(|| Error::MissingKey { key: key.clone() }))
}

fn read<'de, S: DeserializeSeed<'de>>(
    node: &Node<String>,
    key: &KeyPath,
    seed: S,
) -> Result<S::Value, Error> {
    seed.deserialize(node)
        .map_err(|failure: Failure| failure.into_error(key, &node.place.origin))
}

/// Lists keys and where they were written. Values are left out because they may be secret. A copy
/// of a table or an array is one entry.
impl fmt::Debug for Config {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fn collect(node: &Node<String>, path: &KeyPath, keys: &mut Vec<(String, String)>) {
            let children = node.own_children();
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
