//! Finds the environment variables that set values, and reads TOML inside them.

use std::ffi::{OsStr, OsString};

use toml::de::DeValue;

use super::Source;
use crate::{Error, KeyPath, Origin, tree::Node};

/// A snapshot of environment variables.
pub type Variables = Vec<(OsString, OsString)>;

/// A variable that sets the value at `key`.
pub struct Variable {
    pub key: KeyPath,
    pub text: String,
    pub origin: Origin,
}

impl Variable {
    fn new(name: &OsStr, value: &OsStr, key: impl FnOnce(&str) -> KeyPath) -> Result<Self, Error> {
        let origin = Origin::Variable(name.to_string_lossy().into());
        match (name.to_str(), value.to_str()) {
            (Some(name), Some(text)) => Ok(Self {
                key: key(name),
                text: text.to_owned(),
                origin,
            }),
            _ => Err(Error::Syntax {
                origin,
                message: "is not valid UTF-8".to_owned(),
            }),
        }
    }
}

/// Finds the variables that are in `names`, and then every other one that starts with `prefix`.
pub fn read(
    names: &[(String, KeyPath)],
    prefix: Option<&str>,
    variables: &Variables,
) -> Result<Vec<Variable>, Error> {
    let mut found = named(names, variables)?;
    if let Some(prefix) = prefix {
        let others = variables
            .iter()
            .filter(|(name, _)| names.iter().all(|(named, _)| name != named.as_str()));
        found.extend(prefixed(prefix, others)?);
    }
    Ok(found)
}

/// Finds the variables with exactly these names. When several are for one key, the first that is
/// set counts.
fn named(names: &[(String, KeyPath)], variables: &Variables) -> Result<Vec<Variable>, Error> {
    let mut found: Vec<Variable> = Vec::new();
    for (name, key) in names {
        let set = variables.iter().find(|(other, _)| other == name.as_str());
        if let Some((name, value)) = set
            && found.iter().all(|earlier| earlier.key != *key)
        {
            found.push(Variable::new(name, value, |_| key.clone())?);
        }
    }
    Ok(found)
}

/// Finds every variable that starts with `prefix` and an underscore. Two underscores separate
/// keys, so with the prefix `APP`, `APP_SERVER__PORT` sets `server.port`.
fn prefixed<'v>(
    prefix: &str,
    variables: impl Iterator<Item = &'v (OsString, OsString)>,
) -> Result<Vec<Variable>, Error> {
    let prefix = format!("{}_", prefix.trim_end_matches('_'));
    let mut ours: Vec<_> = variables
        .filter(|(name, _)| name.as_encoded_bytes().starts_with(prefix.as_bytes()))
        .collect();
    // When two variables conflict, the error is then always about the same one.
    ours.sort();
    ours.into_iter()
        .map(|(name, value)| {
            let variable = Variable::new(name, value, |name| {
                let keys = name[prefix.len()..].split("__");
                keys.map(str::to_ascii_lowercase).collect()
            })?;
            if variable.key.segments().iter().any(String::is_empty) {
                return Err(Error::Syntax {
                    origin: variable.origin,
                    message: "has an empty key; separate keys with exactly two underscores"
                        .to_owned(),
                });
            }
            Ok(variable)
        })
        .collect()
}

/// What a variable needs when a list or a table is wanted.
pub const EXPECTED: &str = r#"expected a TOML array such as ["a", "b"] or table such as { a = 1 }"#;

/// Reads the text of a variable as a TOML value. Strings inside it are taken as they are.
pub fn parse<S: From<String>>(text: &str, origin: &Origin) -> Option<Node<S>> {
    Inline(origin).node(DeValue::parse(text).ok()?).ok()
}

/// TOML inside a variable.
struct Inline<'a>(&'a Origin);

impl<S: From<String>> Source<S> for Inline<'_> {
    fn origin(&self, _: usize) -> Origin {
        self.0.clone()
    }

    fn key(&self, text: &str, _: &Origin) -> Result<String, Error> {
        Ok(text.to_owned())
    }

    fn text(&self, text: &str, _: &Origin) -> Result<S, Error> {
        Ok(text.to_owned().into())
    }
}
