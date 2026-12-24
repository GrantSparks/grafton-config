//! Finds the environment variables that set values.

use std::ffi::OsString;

use super::text::Override;
use crate::{Error, KeyPath, Origin};

/// A snapshot of environment variables.
pub type Variables = Vec<(OsString, OsString)>;

/// Finds the variables that are in `names`, and every other one that starts with `prefix`.
///
/// A variable for a table comes before the ones for keys inside it.
pub fn read(
    names: &[(String, KeyPath)],
    prefix: Option<&str>,
    variables: &Variables,
) -> Result<Vec<Override>, Error> {
    let mut found = named(names, variables)?;
    if let Some(prefix) = prefix {
        let others = variables.iter().filter(|(other, _)| {
            let mut names = names.iter();
            names.all(|(name, _)| !same(name.as_bytes(), other.as_encoded_bytes()))
        });
        found.extend(prefixed(prefix, others)?);
    }
    found.sort_by(|one, other| one.key.cmp(&other.key));
    deny_rivals(&found)?;
    Ok(found)
}

/// Whether these are names of the same variable. Windows ignores their case.
fn same(one: &[u8], other: &[u8]) -> bool {
    if cfg!(windows) {
        one.eq_ignore_ascii_case(other)
    } else {
        one == other
    }
}

/// Finds the variables with exactly these names. When several are for one key, the first that is
/// set counts.
fn named(names: &[(String, KeyPath)], variables: &Variables) -> Result<Vec<Override>, Error> {
    let mut found: Vec<Override> = Vec::new();
    for (name, key) in names {
        let mut variables = variables.iter();
        let set = variables.find(|(other, _)| same(name.as_bytes(), other.as_encoded_bytes()));
        if let Some((_, text)) = set
            && found.iter().all(|earlier| earlier.key != *key)
        {
            let origin = Origin::Variable(name.as_str().into());
            found.push(Override::new(key.clone(), text, origin)?);
        }
    }
    Ok(found)
}

/// Finds every variable that starts with `prefix` and an underscore. Two underscores separate
/// keys, so with the prefix `APP`, `APP_SERVER__PORT` sets `server.port`.
fn prefixed<'v>(
    prefix: &str,
    variables: impl Iterator<Item = &'v (OsString, OsString)>,
) -> Result<Vec<Override>, Error> {
    let separator = if prefix.ends_with('_') { "" } else { "_" };
    let prefix = [prefix, separator].concat();
    let mut ours: Vec<_> = variables
        .filter(|(name, _)| {
            let start = name.as_encoded_bytes().get(..prefix.len());
            start.is_some_and(|start| same(start, prefix.as_bytes()))
        })
        .collect();
    // When two variables conflict, the error is then always about the same one.
    ours.sort();
    ours.into_iter()
        .map(|(name, text)| {
            let origin = Origin::Variable(name.to_string_lossy().into());
            let invalid = |message: &str| Error::Syntax {
                origin: origin.clone(),
                message: message.to_owned(),
            };
            let name = name.to_str();
            let name = name.ok_or_else(|| invalid("the name is not valid UTF-8"))?;
            let keys = name[prefix.len()..].split("__");
            let key: KeyPath = keys.map(str::to_lowercase).collect();
            if key.segments().iter().any(String::is_empty) {
                return Err(invalid(
                    "the name has an empty key; separate keys with exactly two underscores",
                ));
            }
            Override::new(key, text, origin)
        })
        .collect()
}

/// Variables have no order, so it is an error if two of them set the same value.
fn deny_rivals(overrides: &[Override]) -> Result<(), Error> {
    for (index, outer) in overrides.iter().enumerate() {
        for inner in &overrides[index + 1..] {
            let Some(path) = inner.key.segments().strip_prefix(outer.key.segments()) else {
                break;
            };
            if outer.node.find(path).is_some() {
                let rival = &outer.node.place.origin;
                return Err(inner.error(format!("is also set by {rival}")));
            }
        }
    }
    Ok(())
}
