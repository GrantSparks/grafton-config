//! Reads a resolved tree into Rust types.
//!
//! Values read as they do with `toml` itself, and the tests compare the two. The differences are
//! deliberate. Errors carry the key and its origin, and never show the value. Environment
//! variables are converted to the type that is asked for. A tuple needs an array of its own length.
//! A date or time can be read as a string, but not as a table.

use std::{collections::btree_map, fmt, slice};

use serde::{
    Deserializer,
    de::{
        self, DeserializeSeed, Error as _, Expected, MapAccess, SeqAccess, Unexpected, Visitor,
        value::{MapAccessDeserializer, StrDeserializer},
    },
    forward_to_deserialize_any,
};
use toml_datetime::de::{DatetimeDeserializer, is_datetime};

use crate::{
    Error, KeyPath, Origin,
    layer::environment,
    tree::{Node, Table, Value},
};

/// Why a value did not fit. The path and origin are filled in as the error travels outwards.
#[derive(Debug)]
pub struct Failure {
    message: String,
    /// Innermost key first.
    path: Vec<String>,
    origin: Option<Origin>,
}

impl Failure {
    fn mismatch(expected: &dyn Expected, found: impl fmt::Display) -> Self {
        Self::custom(format_args!("expected {expected}, found {found}"))
    }

    fn at(mut self, key: impl Into<String>, origin: &Origin) -> Self {
        self.path.push(key.into());
        self.origin.get_or_insert_with(|| origin.clone());
        self
    }

    pub fn into_error(self, key: &KeyPath, origin: &Origin) -> Error {
        Error::Mismatch {
            key: key
                .segments()
                .iter()
                .cloned()
                .chain(self.path.into_iter().rev())
                .collect(),
            origin: self.origin.unwrap_or_else(|| origin.clone()),
            message: self.message,
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Failure {}

impl de::Error for Failure {
    fn custom<T: fmt::Display>(message: T) -> Self {
        Self {
            message: message.to_string(),
            path: Vec::new(),
            origin: None,
        }
    }

    fn invalid_type(found: Unexpected<'_>, expected: &dyn Expected) -> Self {
        Self::mismatch(expected, kind(&found))
    }

    fn invalid_value(found: Unexpected<'_>, expected: &dyn Expected) -> Self {
        Self::mismatch(expected, format_args!("{} that does not fit", kind(&found)))
    }

    fn unknown_variant(_: &str, expected: &'static [&'static str]) -> Self {
        Self::custom(format_args!("expected one of `{}`", expected.join("`, `")))
    }
}

/// Describes a value without showing it, because it may be secret.
const fn kind<'a>(found: &Unexpected<'a>) -> &'a str {
    match found {
        Unexpected::Bool(_) => "a boolean",
        Unexpected::Signed(_) | Unexpected::Unsigned(_) => "an integer",
        Unexpected::Float(_) => "a float",
        Unexpected::Char(_) | Unexpected::Str(_) => "a string",
        Unexpected::Seq => "an array",
        Unexpected::Map => "a table",
        Unexpected::Other(kind) => kind,
        _ => "something else",
    }
}

/// Converts a variable with [`Text`]. Anything else describes itself, except that a date or time
/// would do so as a table.
macro_rules! typed {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
            match self.read() {
                Value::Variable(text) => Text(text, &self.origin).$method(visitor),
                Value::Datetime(_) => Err(Failure::mismatch(&visitor, "a date or time")),
                _ => self.deserialize_any(visitor),
            }
        }
    )*};
}

impl<'de> Deserializer<'de> for &Node<String> {
    type Error = Failure;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Boolean(value) => visitor.visit_bool(*value),
            Value::Integer(value) => match i64::try_from(*value) {
                Ok(value) => visitor.visit_i64(value),
                Err(_) => visitor.visit_u64(u64::try_from(*value).map_err(Failure::custom)?),
            },
            Value::Float(value) => visitor.visit_f64(*value),
            Value::Datetime(value) => visitor.visit_map(DatetimeDeserializer::new(*value)),
            Value::String(text) | Value::Variable(text) => visitor.visit_str(text),
            Value::Array(items) => visitor.visit_seq(Items {
                items: items.iter(),
                index: 0,
            }),
            Value::Table(entries) => visitor.visit_map(Entries::new(entries)),
        }
    }

    typed! {
        deserialize_bool deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_u128
        deserialize_f32 deserialize_f64 deserialize_seq deserialize_map
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Datetime(value) => visitor.visit_string(value.to_string()),
            _ => self.deserialize_any(visitor),
        }
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_some(self)
    }

    /// A variant without data can also be written as an empty table, such as `[store.memory]`.
    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Table(entries) if entries.is_empty() => visitor.visit_unit(),
            _ => self.deserialize_any(visitor),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Variable(text) => Text(text, &self.origin).deserialize_tuple(len, visitor),
            Value::Array(items) if items.len() != len => Err(Failure::mismatch(
                &visitor,
                format_args!("an array of length {}", items.len()),
            )),
            _ => self.deserialize_seq(visitor),
        }
    }

    fn deserialize_tuple_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        self.deserialize_tuple(len, visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Variable(text) => {
                Text(text, &self.origin).deserialize_struct(name, fields, visitor)
            }
            Value::Datetime(_) if is_datetime(name) => self.deserialize_any(visitor),
            _ => self.deserialize_map(visitor),
        }
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Variable(text) => {
                Text(text, &self.origin).deserialize_enum(name, variants, visitor)
            }
            Value::String(variant) => visitor.visit_enum(StrDeserializer::new(variant)),
            Value::Table(entries) if entries.len() == 1 => {
                visitor.visit_enum(MapAccessDeserializer::new(Entries::new(entries)))
            }
            Value::Table(entries) => Err(Failure::custom(format_args!(
                "expected a table with one key, one of `{}`, found {} keys",
                variants.join("`, `"),
                entries.len(),
            ))),
            _ => self.deserialize_map(visitor),
        }
    }

    /// Serde asks for this when no field wants the value, so it does not count as read.
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_unit()
    }

    forward_to_deserialize_any! { char bytes byte_buf unit_struct identifier }
}

/// Text that takes whatever type is asked for: an environment variable or a table key.
struct Text<'a>(&'a str, &'a Origin);

impl Text<'_> {
    /// The array or table that is written in this text.
    fn parse(&self) -> Result<Node<String>, Failure> {
        environment::parse(self.0, self.1).ok_or_else(|| Failure::custom(environment::EXPECTED))
    }
}

/// Reads the text as the kind of value that is asked for. If it is not one, it stays text, and the
/// type says what it expected.
macro_rules! converted {
    ($($method:ident => $convert:expr;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
            let value: Option<Value<String>> = $convert(self.0);
            match value {
                Some(value) => Node::new(value, self.1.clone()).deserialize_any(visitor),
                None => self.deserialize_any(visitor),
            }
        }
    )*};
}

fn decimal(text: &str) -> Option<Value<String>> {
    Value::integer(text, 10)
}

impl<'de> Deserializer<'de> for Text<'_> {
    type Error = Failure;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_str(self.0)
    }

    converted! {
        deserialize_bool => Value::boolean;
        deserialize_i8 => decimal; deserialize_i16 => decimal; deserialize_i32 => decimal;
        deserialize_i64 => decimal; deserialize_i128 => decimal;
        deserialize_u8 => decimal; deserialize_u16 => decimal; deserialize_u32 => decimal;
        deserialize_u64 => decimal; deserialize_u128 => decimal;
        deserialize_f32 => Value::float; deserialize_f64 => Value::float;
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        self.parse()?.deserialize_seq(visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        self.parse()?.deserialize_tuple(len, visitor)
    }

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        self.parse()?.deserialize_map(visitor)
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        fields: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        if is_datetime(name) {
            return match self.0.parse() {
                Ok(value) => visitor.visit_map(DatetimeDeserializer::new(value)),
                Err(_) => self.deserialize_any(visitor),
            };
        }
        self.parse()?.deserialize_struct(name, fields, visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_some(self)
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        visitor.visit_newtype_struct(self)
    }

    /// The text is the name of a variant, or a table such as `{ size = 9 }` for one with data.
    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        match self.parse() {
            Ok(node) if matches!(node.value, Value::Table(_)) => {
                node.deserialize_enum(name, variants, visitor)
            }
            _ => visitor.visit_enum(StrDeserializer::new(self.0)),
        }
    }

    forward_to_deserialize_any! { char str string bytes byte_buf unit unit_struct tuple_struct identifier ignored_any }
}

struct Items<'a> {
    items: slice::Iter<'a, Node<String>>,
    index: usize,
}

impl<'de> SeqAccess<'de> for Items<'_> {
    type Error = Failure;

    fn next_element_seed<T: DeserializeSeed<'de>>(
        &mut self,
        seed: T,
    ) -> Result<Option<T::Value>, Failure> {
        let Some(node) = self.items.next() else {
            return Ok(None);
        };
        let index = self.index;
        self.index += 1;
        seed.deserialize(node)
            .map(Some)
            .map_err(|failure| failure.at(index.to_string(), &node.origin))
    }
}

struct Entries<'a> {
    entries: btree_map::Iter<'a, String, Node<String>>,
    value: Option<(&'a String, &'a Node<String>)>,
}

impl<'a> Entries<'a> {
    fn new(entries: &'a Table<String>) -> Self {
        Self {
            entries: entries.iter(),
            value: None,
        }
    }
}

impl<'de> MapAccess<'de> for Entries<'_> {
    type Error = Failure;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Failure> {
        self.value = self.entries.next();
        let Some((key, node)) = self.value else {
            return Ok(None);
        };
        seed.deserialize(Text(key, &node.origin))
            .map(Some)
            .map_err(|failure| failure.at(key, &node.origin))
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Failure> {
        let (key, node) = self
            .value
            .take()
            .ok_or_else(|| Failure::custom("a value was read before its key"))?;
        seed.deserialize(node)
            .map_err(|failure| failure.at(key, &node.origin))
    }
}
