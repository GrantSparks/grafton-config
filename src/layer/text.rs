//! Reads what a variable or the program gives for a key.

use std::{ffi::OsStr, sync::Arc};

use toml::de::DeValue;

use super::{MAX_DEPTH, Source};
use crate::{
    Error, KeyPath, Origin,
    reference::{InvalidReference, Template},
    tree::{Node, Place, Raw, Value},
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
        let raw = Arc::new(Raw::new(text));
        let inline = Inline { raw, origin };
        let value = inline.collection(text, depth);
        let value = value.unwrap_or_else(|| Value::String(text.to_owned().into()));
        let mut node = Node::new(value, inline.place(0));
        node.raw = Some(inline.raw);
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

/// TOML inside the text. Its strings are taken as they are.
struct Inline {
    raw: Arc<Raw>,
    origin: Origin,
}

impl Inline {
    /// The array or table that `text` is written as, if it is one.
    fn collection(&self, text: &str, depth: usize) -> Option<Value<Template>> {
        let value = DeValue::parse(text.trim()).ok()?;
        let node = self.node(value, depth).ok()?;
        matches!(node.value, Value::Array(_) | Value::Table(_)).then_some(node.value)
    }
}

impl Source for Inline {
    fn place(&self, _: usize) -> Place {
        Place::new(self.origin.clone(), Some(Arc::clone(&self.raw)))
    }

    fn string(&self, text: &str) -> Result<Template, InvalidReference> {
        Ok(text.to_owned().into())
    }
}
