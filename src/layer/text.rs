//! Reads what a variable or the program gives for a key.

use std::ffi::OsStr;

use toml::de::DeValue;

use super::{MAX_DEPTH, Source};
use crate::{
    Error, KeyPath, Origin,
    reference::{InvalidReference, Template},
    tree::{Node, Value},
};

/// What text has to be when an array or a table is wanted.
pub const EXPECTED: &str = r#"expected a TOML array such as ["a", "b"] or table such as { a = 1 }"#;

/// A value from a variable or from the program, and the key it is for.
pub struct Override {
    pub key: KeyPath,
    pub node: Node<Template>,
}

impl Override {
    /// Text that is written as a TOML array or table becomes one. Any other text is a string.
    pub fn new(key: KeyPath, text: &OsStr, origin: Origin) -> Result<Self, Error> {
        let depth = key.segments().len();
        if depth > MAX_DEPTH {
            return Err(invalid(&key, &origin, "is inside too many tables"));
        }
        let Some(text) = text.to_str() else {
            return Err(invalid(&key, &origin, "is not valid UTF-8"));
        };
        let value = collection(text, &origin, depth);
        let value = value.unwrap_or_else(|| Value::String(text.to_owned().into()));
        let mut node = Node::new(value, origin);
        node.text = Some(text.to_owned());
        Ok(Self { key, node })
    }

    /// Gives plain text the kind of value that it replaces in `files`, if it can be read as one.
    pub fn imitate(&mut self, files: &Node<Template>) {
        if let Some(text) = self.node.plain_text()
            && let Some(replaced) = files.look_up(&self.key)
            && let Some(value) = replaced.parse_like(text)
        {
            self.node.value = value;
        }
    }

    /// The error if this value cannot be set.
    pub fn error(&self, message: impl Into<String>) -> Error {
        invalid(&self.key, &self.node.place.origin, message)
    }
}

fn invalid(key: &KeyPath, origin: &Origin, message: impl Into<String>) -> Error {
    Error::InvalidOverride {
        key: key.clone(),
        origin: origin.clone(),
        message: message.into(),
    }
}

fn collection(text: &str, origin: &Origin, depth: usize) -> Option<Value<Template>> {
    let value = DeValue::parse(text.trim()).ok()?;
    let node = Inline(origin).node(value, depth).ok()?;
    matches!(node.value, Value::Array(_) | Value::Table(_)).then_some(node.value)
}

/// TOML inside the text. Its strings are taken as they are.
struct Inline<'a>(&'a Origin);

impl Source for Inline<'_> {
    fn origin(&self, _: usize) -> Origin {
        self.0.clone()
    }

    fn string(&self, text: &str) -> Result<Template, InvalidReference> {
        Ok(text.to_owned().into())
    }
}
