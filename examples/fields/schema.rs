//! Describes what to read, and reads it.

use std::fmt;

use serde::{
    Deserialize as _, Deserializer,
    de::{DeserializeSeed, Error as _, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use toml::{Table, Value};

/// What a value has to be.
pub enum Schema {
    Boolean,
    Integer,
    Float,
    Text,
    /// Items that all have the same schema.
    List(Box<Self>),
    Table(Vec<Field>),
}

pub struct Field {
    pub name: String,
    pub schema: Schema,
    pub required: bool,
}

/// Each value is asked for as what it has to be. That decides how the text of a variable is read.
impl<'de> DeserializeSeed<'de> for &Schema {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        match self {
            Schema::Boolean => bool::deserialize(deserializer).map(Value::Boolean),
            Schema::Integer => i64::deserialize(deserializer).map(Value::Integer),
            Schema::Float => f64::deserialize(deserializer).map(Value::Float),
            Schema::Text => String::deserialize(deserializer).map(Value::String),
            Schema::List(schema) => deserializer.deserialize_seq(Items(schema)),
            Schema::Table(fields) => deserializer.deserialize_map(Fields(fields)),
        }
    }
}

struct Items<'a>(&'a Schema);

impl<'de> Visitor<'de> for Items<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a sequence")
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(value) = items.next_element_seed(self.0)? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }
}

struct Fields<'a>(&'a [Field]);

impl<'de> Visitor<'de> for Fields<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a table")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        let mut values = Table::new();
        while let Some(key) = entries.next_key::<String>()? {
            if let Some(field) = self.0.iter().find(|field| field.name == key) {
                values.insert(key, entries.next_value_seed(&field.schema)?);
            } else {
                // This does not count as reading the value, so `deny_unused` can report it.
                entries.next_value::<IgnoredAny>()?;
            }
        }
        for Field { name, required, .. } in self.0 {
            if *required && !values.contains_key(name) {
                return Err(A::Error::custom(format_args!("missing field `{name}`")));
            }
        }
        Ok(Value::Table(values))
    }
}
