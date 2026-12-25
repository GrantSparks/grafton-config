//! Reads a resolved tree into Rust types.
//!
//! Values read as they do with `toml` itself, and the tests compare the two. The differences are
//! deliberate. Errors carry the key and its origin, and never show the value. Text from a variable
//! or from the program is converted to the type that is asked for. A tuple needs an array of its own
//! length. A date or time can be read as a string, but not as a table. A float too large for `f32`
//! does not become infinite.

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
    error::quoted,
    layer::text::EXPECTED,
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
        Self::custom(format_args!("expected one of {}", quoted(expected, ", ")))
    }
}

/// Describes a value without showing it, because it may be secret.
pub const fn kind<'a>(found: &Unexpected<'a>) -> &'a str {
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

/// Lets a value describe itself.
fn visit<'de, V: Visitor<'de>>(value: &Value<String>, visitor: V) -> Result<V::Value, Failure> {
    match value {
        Value::Boolean(value) => visitor.visit_bool(*value),
        Value::Integer(value) => match i64::try_from(*value) {
            Ok(value) => visitor.visit_i64(value),
            Err(_) => visitor.visit_u64(u64::try_from(*value).map_err(Failure::custom)?),
        },
        Value::Float(value) => visitor.visit_f64(*value),
        Value::Datetime(value) => visitor.visit_map(DatetimeDeserializer::new(*value)),
        Value::String(text) => visitor.visit_str(text),
        Value::Array(items) => visitor.visit_seq(Items {
            items: items.iter(),
            index: 0,
        }),
        Value::Table(entries) => Entries::visit(entries, |entries| visitor.visit_map(entries)),
    }
}

/// Lets a value describe itself, unless it is a date or time, which would do so as a table.
fn visit_undated<'de, V: Visitor<'de>>(
    value: &Value<String>,
    visitor: V,
) -> Result<V::Value, Failure> {
    match value {
        Value::Datetime(_) => Err(Failure::mismatch(&visitor, "a date or time")),
        _ => visit(value, visitor),
    }
}

/// Whether this would become infinite in an `f32`.
fn overflows_f32(value: &Value<String>) -> bool {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "this finds out what is lost"
    )]
    let is_lost = |value: f64| value.is_finite() && (value as f32).is_infinite();
    matches!(value, Value::Float(value) if is_lost(*value))
}

const TOO_LARGE: &str = "a number that does not fit";

/// Converts text with [`Text`], and anything else with [`visit_undated`].
macro_rules! typed {
    ($($method:ident)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
            match (self.read(), self.text()) {
                (_, Some(text)) => Text(text).$method(visitor),
                (value, None) => visit_undated(value, visitor),
            }
        }
    )*};
}

impl<'de> Deserializer<'de> for &Node<String> {
    type Error = Failure;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visit(self.read(), visitor)
    }

    typed! {
        deserialize_bool deserialize_i8 deserialize_i16 deserialize_i32 deserialize_i64 deserialize_i128
        deserialize_u8 deserialize_u16 deserialize_u32 deserialize_u64 deserialize_u128 deserialize_f64
    }

    fn deserialize_f32<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match (self.read(), self.text()) {
            (_, Some(text)) => Text(text).deserialize_f32(visitor),
            (value, None) if overflows_f32(value) => Err(Failure::mismatch(&visitor, TOO_LARGE)),
            _ => self.deserialize_f64(visitor),
        }
    }

    fn deserialize_str<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match (self.read_text(), &self.value) {
            (Some(text), _) => visitor.visit_str(text),
            (None, Value::Datetime(value)) => visitor.visit_string(value.to_string()),
            (None, value) => visit(value, visitor),
        }
    }

    fn deserialize_string<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        self.deserialize_str(visitor)
    }

    fn deserialize_char<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        self.deserialize_str(visitor)
    }

    fn deserialize_option<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_some(self)
    }

    /// A variant without data can also be written as an empty table, such as `[store.memory]`.
    fn deserialize_unit<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match self.read() {
            Value::Table(entries) if entries.is_empty() => visitor.visit_unit(),
            value => visit(value, visitor),
        }
    }

    fn deserialize_newtype_struct<V: Visitor<'de>>(
        self,
        _: &'static str,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        visitor.visit_newtype_struct(self)
    }

    fn deserialize_seq<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        self.deserialize_map(visitor)
    }

    fn deserialize_tuple<V: Visitor<'de>>(
        self,
        len: usize,
        visitor: V,
    ) -> Result<V::Value, Failure> {
        match self.read() {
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

    fn deserialize_map<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match (self.read(), self.plain_text()) {
            (_, Some(_)) => Err(Failure::custom(EXPECTED)),
            (value, None) => visit_undated(value, visitor),
        }
    }

    fn deserialize_struct<V: Visitor<'de>>(
        self,
        name: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        if !is_datetime(name) {
            return self.deserialize_map(visitor);
        }
        let value = self.read();
        let text = self.plain_text().and_then(|text| text.parse().ok());
        visit(text.map(Value::Datetime).as_ref().unwrap_or(value), visitor)
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        name: &'static str,
        variants: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        match (self.read(), self.text()) {
            (Value::Table(entries), _) if entries.len() == 1 => {
                Entries::visit(entries, |entries| {
                    visitor.visit_enum(MapAccessDeserializer::new(entries))
                })
            }
            (Value::Table(entries), _) => {
                let found = match entries.len() {
                    0 => "none".to_owned(),
                    _ => quoted(entries.keys(), ", "),
                };
                Err(Failure::custom(format_args!(
                    "expected a table with one key, one of {}, found {found}",
                    quoted(variants, ", "),
                )))
            }
            (_, Some(text)) => Text(text).deserialize_enum(name, variants, visitor),
            (Value::String(text), None) => Text(text).deserialize_enum(name, variants, visitor),
            _ => self.deserialize_map(visitor),
        }
    }

    /// Serde asks for this when no field wants the value, so it does not count as read.
    fn deserialize_ignored_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_unit()
    }

    forward_to_deserialize_any! { bytes byte_buf unit_struct identifier }
}

/// Text that takes whatever type is asked for: from a variable or the program, or a table key.
struct Text<'a>(&'a str);

/// Reads the text as the kind of number that is asked for.
macro_rules! numbers {
    ($($method:ident => $convert:expr;)*) => {$(
        fn $method<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
            let value: Option<Value<String>> = $convert(self.0);
            match value {
                Some(value) => visit(&value, visitor),
                None if self.0.parse::<f64>().is_ok() => {
                    Err(Failure::mismatch(&visitor, TOO_LARGE))
                }
                None => self.deserialize_any(visitor),
            }
        }
    )*};
}

fn decimal(text: &str) -> Option<Value<String>> {
    Value::integer(text, 10)
}

fn single(text: &str) -> Option<Value<String>> {
    Value::float(text).filter(|value| !overflows_f32(value))
}

/// If the text is not what is asked for, it stays text, and the type says what it expected.
impl<'de> Deserializer<'de> for Text<'_> {
    type Error = Failure;

    fn deserialize_any<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        visitor.visit_str(self.0)
    }

    fn deserialize_bool<V: Visitor<'de>>(self, visitor: V) -> Result<V::Value, Failure> {
        match self.0.parse() {
            Ok(value) => visitor.visit_bool(value),
            Err(_) => self.deserialize_any(visitor),
        }
    }

    numbers! {
        deserialize_i8 => decimal; deserialize_i16 => decimal; deserialize_i32 => decimal;
        deserialize_i64 => decimal; deserialize_i128 => decimal;
        deserialize_u8 => decimal; deserialize_u16 => decimal; deserialize_u32 => decimal;
        deserialize_u64 => decimal; deserialize_u128 => decimal;
        deserialize_f32 => single; deserialize_f64 => Value::float;
    }

    fn deserialize_enum<V: Visitor<'de>>(
        self,
        _: &'static str,
        _: &'static [&'static str],
        visitor: V,
    ) -> Result<V::Value, Failure> {
        visitor.visit_enum(StrDeserializer::new(self.0))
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

    forward_to_deserialize_any! {
        char str string bytes byte_buf unit unit_struct seq tuple tuple_struct map struct identifier
        ignored_any
    }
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
            .map_err(|failure| failure.at(index.to_string(), &node.place.origin))
    }
}

struct Entries<'a> {
    entries: btree_map::Iter<'a, String, Node<String>>,
    /// The entry whose key has been read, but not its value.
    current: Option<(&'a String, &'a Node<String>)>,
}

impl<'a> Entries<'a> {
    /// Passes the entries of `table` to `visit`. If that fails between a key and its value, then
    /// the key is what is wrong.
    fn visit<T>(
        table: &'a Table<String>,
        visit: impl FnOnce(&mut Self) -> Result<T, Failure>,
    ) -> Result<T, Failure> {
        let mut entries = Self {
            entries: table.iter(),
            current: None,
        };
        visit(&mut entries).map_err(|failure| match entries.current {
            Some((key, node)) => failure.at(key, &node.key_place().origin),
            None => failure,
        })
    }
}

impl<'de> MapAccess<'de> for Entries<'_> {
    type Error = Failure;

    fn next_key_seed<K: DeserializeSeed<'de>>(
        &mut self,
        seed: K,
    ) -> Result<Option<K::Value>, Failure> {
        self.current = self.entries.next();
        self.current
            .map(|(key, _)| seed.deserialize(Text(key)))
            .transpose()
    }

    fn next_value_seed<T: DeserializeSeed<'de>>(&mut self, seed: T) -> Result<T::Value, Failure> {
        let (key, node) = self
            .current
            .take()
            .ok_or_else(|| Failure::custom("a value was read before its key"))?;
        seed.deserialize(node)
            .map_err(|failure| failure.at(key, &node.place.origin))
    }
}
