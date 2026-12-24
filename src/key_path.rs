//! Paths such as `clients."example.com".id`, written like TOML dotted keys.

use std::fmt;

use crate::Error;

/// The location of a value: table keys and array indexes, outermost first.
///
/// A key made of ASCII letters, digits, `-` and `_` is written bare. Any other key is quoted, as in
/// `clients."example.com".id`. There are no escapes, so a key that has both kinds of quotes in it
/// cannot be written.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct KeyPath(Vec<String>);

impl KeyPath {
    /// The keys and indexes along the path.
    #[must_use]
    pub fn segments(&self) -> &[String] {
        &self.0
    }

    pub(crate) fn join(&self, segment: impl Into<String>) -> Self {
        let mut segments = self.0.clone();
        segments.push(segment.into());
        Self(segments)
    }

    /// The path without `rest`, which is its end.
    pub(crate) fn without(&self, rest: &[String]) -> Self {
        Self(self.0[..self.0.len() - rest.len()].to_vec())
    }

    /// Reads a whole path.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        match Self::parse_prefix(text)? {
            (path, "") => Some(path),
            _ => None,
        }
    }

    /// Reads a whole path that the program gives.
    pub(crate) fn from_program(text: &str) -> Result<Self, Error> {
        Self::parse(text).ok_or_else(|| Error::InvalidKey {
            text: text.to_owned(),
        })
    }

    /// Reads a path from the start of `text` and returns what follows it.
    pub(crate) fn parse_prefix(text: &str) -> Option<(Self, &str)> {
        let mut segments = Vec::new();
        let mut rest = text;
        loop {
            let (segment, tail) = parse_segment(rest)?;
            segments.push(segment.to_owned());
            match tail.strip_prefix('.') {
                Some(tail) => rest = tail,
                None => return Some((Self(segments), tail)),
            }
        }
    }
}

fn parse_segment(text: &str) -> Option<(&str, &str)> {
    for quote in ['"', '\''] {
        if let Some(quoted) = text.strip_prefix(quote) {
            return quoted.split_once(quote);
        }
    }
    let end = text.find(|c| !is_bare_char(c)).unwrap_or(text.len());
    (end > 0).then(|| text.split_at(end))
}

/// Whether `text` is a key that needs no quotes.
pub fn is_bare(text: &str) -> bool {
    !text.is_empty() && text.chars().all(is_bare_char)
}

const fn is_bare_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_')
}

impl FromIterator<String> for KeyPath {
    fn from_iter<I: IntoIterator<Item = String>>(segments: I) -> Self {
        Self(segments.into_iter().collect())
    }
}

impl fmt::Display for KeyPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, segment) in self.0.iter().enumerate() {
            if index > 0 {
                f.write_str(".")?;
            }
            if is_bare(segment) {
                f.write_str(segment)?;
            } else {
                let quote = if segment.contains('"') { '\'' } else { '"' };
                write!(f, "{quote}{segment}{quote}")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_round_trip() {
        for text in [
            "host",
            "a.b-c.d_e",
            "servers.0.host",
            "clients.\"example.com\".id",
            "paths.\"/api\".\"\"",
        ] {
            assert_eq!(KeyPath::parse(text).unwrap().to_string(), text);
        }
        assert_eq!(KeyPath::parse("a.'b.c'").unwrap().segments(), ["a", "b.c"]);
    }

    #[test]
    fn malformed_paths_are_rejected() {
        for text in ["", ".", "a.", ".a", "a..b", " a", "a b", "\"open", "a}"] {
            assert_eq!(KeyPath::parse(text), None, "{text:?}");
        }
    }
}
