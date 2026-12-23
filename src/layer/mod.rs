//! The sources a configuration is built from.

pub mod environment;
pub mod file;

use toml::{Spanned, de::DeValue};

use crate::{
    Error, Origin,
    tree::{Node, Value},
};

/// Text that TOML is parsed from. `S` is how strings are held.
trait Source<S> {
    /// The origin of the value that starts at byte `offset`.
    fn origin(&self, offset: usize) -> Origin;

    fn key(&self, text: &str, origin: &Origin) -> Result<String, Error>;

    fn text(&self, text: &str, origin: &Origin) -> Result<S, Error>;

    fn node(&self, value: Spanned<DeValue<'_>>) -> Result<Node<S>, Error> {
        let origin = self.origin(value.span().start);
        let out_of_range = || Error::Syntax {
            origin: origin.clone(),
            message: "number is out of range".to_owned(),
        };
        let value = match value.into_inner() {
            DeValue::Boolean(value) => Value::Boolean(value),
            DeValue::Integer(value) => {
                Value::integer(value.as_str(), value.radix()).ok_or_else(out_of_range)?
            }
            DeValue::Float(value) => Value::float(value.as_str()).ok_or_else(out_of_range)?,
            DeValue::Datetime(value) => Value::Datetime(value),
            DeValue::String(value) => Value::String(self.text(&value, &origin)?),
            DeValue::Array(items) => Value::Array(
                items
                    .into_iter()
                    .map(|item| self.node(item))
                    .collect::<Result<_, _>>()?,
            ),
            DeValue::Table(entries) => Value::Table(
                entries
                    .into_iter()
                    .map(|(key, item)| {
                        let origin = self.origin(key.span().start);
                        Ok((self.key(key.get_ref(), &origin)?, self.node(item)?))
                    })
                    .collect::<Result<_, Error>>()?,
            ),
        };
        Ok(Node::new(value, origin))
    }
}
