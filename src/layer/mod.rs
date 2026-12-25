//! The sources a configuration is built from.

pub mod environment;
pub mod file;
pub mod text;

use std::{borrow::Cow, sync::Arc};

use toml::{Spanned, de::DeValue};

use crate::{
    Error,
    reference::{InvalidReference, Template},
    tree::{Node, Place, Value},
};

/// How many tables, arrays and references can lead to a value. Each one takes some of the stack,
/// and the limits of `toml` allow thousands.
pub const MAX_DEPTH: usize = 100;

/// Text that TOML is parsed from.
trait Source {
    /// The place of what is at byte `offset`.
    fn place(&self, offset: usize) -> Place;

    /// What the text of a string stands for.
    fn string(&self, text: &str) -> Result<Template, InvalidReference>;

    fn error(&self, offset: usize, message: impl Into<String>) -> Error {
        Error::Syntax {
            origin: self.place(offset).origin,
            message: message.into(),
        }
    }

    /// Reads the string or key at byte `offset`.
    fn template(&self, offset: usize, text: &str) -> Result<Template, Error> {
        self.string(text)
            .map_err(|invalid| self.error(offset, invalid.to_string()))
    }

    /// Reads a value that is inside `depth` tables and arrays.
    fn node(&self, value: Spanned<DeValue<'_>>, depth: usize) -> Result<Node<Template>, Error> {
        let offset = value.span().start;
        if depth > MAX_DEPTH {
            return Err(self.error(offset, "too many tables and arrays inside each other"));
        }
        let out_of_range = || self.error(offset, "number is out of range");
        let value = match value.into_inner() {
            DeValue::Boolean(value) => Value::Boolean(value),
            DeValue::Integer(value) => {
                Value::integer(value.as_str(), value.radix()).ok_or_else(out_of_range)?
            }
            DeValue::Float(value) => Value::float(value.as_str()).ok_or_else(out_of_range)?,
            DeValue::Datetime(value) => Value::Datetime(value),
            DeValue::String(value) => Value::String(self.template(offset, &value)?),
            DeValue::Array(items) => {
                let items = items.into_iter().map(|item| self.node(item, depth + 1));
                Value::Array(items.collect::<Result<Vec<_>, _>>()?.into())
            }
            DeValue::Table(entries) => {
                let entries = entries
                    .into_iter()
                    .map(|(key, item)| Ok((self.key(&key)?, self.node(item, depth + 1)?)));
                Value::Table(Arc::new(entries.collect::<Result<_, Error>>()?))
            }
        };
        Ok(Node::new(value, self.place(offset)))
    }

    fn key(&self, key: &Spanned<Cow<'_, str>>) -> Result<String, Error> {
        let offset = key.span().start;
        let template = self.template(offset, key.get_ref())?;
        let literal = template.as_literal().map(str::to_owned);
        literal.ok_or_else(|| self.error(offset, "a reference works in a value, not in a key"))
    }
}
