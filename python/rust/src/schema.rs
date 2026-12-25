//! Reads values as a description says that Python has made from type hints.

use std::{cell::Cell, collections::BTreeMap, fmt, sync::Arc};

use pyo3::prelude::*;
use serde::{
    Deserializer,
    de::{DeserializeSeed, Error, IgnoredAny, MapAccess, SeqAccess, Unexpected, Visitor},
};

/// What a value has to be. It has no Python objects in it.
#[pyclass(frozen, from_py_object, module = "grafton_config._native")]
#[derive(Clone)]
pub struct Schema(Arc<Kind>);

enum Kind {
    Bool,
    Int,
    Float,
    Str,
    List(Schema),
    Dict(Schema),
    /// A table for a class with this name. Any other keys that it has are left unread.
    Table {
        name: String,
        fields: Vec<Field>,
    },
}

struct Field {
    key: String,
    schema: Schema,
    required: bool,
}

impl From<Kind> for Schema {
    fn from(kind: Kind) -> Self {
        Self(Arc::new(kind))
    }
}

#[pymethods]
impl Schema {
    #[classattr]
    #[pyo3(name = "BOOL")]
    fn bool() -> Self {
        Kind::Bool.into()
    }

    #[classattr]
    #[pyo3(name = "INT")]
    fn int() -> Self {
        Kind::Int.into()
    }

    #[classattr]
    #[pyo3(name = "FLOAT")]
    fn float() -> Self {
        Kind::Float.into()
    }

    #[classattr]
    #[pyo3(name = "STR")]
    fn str() -> Self {
        Kind::Str.into()
    }

    #[staticmethod]
    fn list_of(item: Self) -> Self {
        Kind::List(item).into()
    }

    #[staticmethod]
    fn dict_of(value: Self) -> Self {
        Kind::Dict(value).into()
    }

    /// Each of the `fields` is a key, what its value has to be, and whether it has to be there.
    #[staticmethod]
    fn table(name: String, fields: Vec<(String, Self, bool)>) -> Self {
        let fields = fields.into_iter().map(|(key, schema, required)| Field {
            key,
            schema,
            required,
        });
        let fields = fields.collect();
        Kind::Table { name, fields }.into()
    }
}

/// What was read. The table of a class has only the keys that are set.
#[derive(IntoPyObject)]
pub enum Value {
    Bool(bool),
    /// Any `i64` or `u64`, as in the crate.
    Int(i128),
    Float(f64),
    Str(String),
    List(Vec<Self>),
    Table(BTreeMap<String, Self>),
}

/// Reads a value as `schema` says.
#[derive(Clone, Copy)]
pub struct Reader<'a> {
    pub schema: &'a Schema,
    /// Where the key goes if a table lacks a required one. An error of serde has it only in its
    /// message.
    pub missing_key: &'a Cell<Option<String>>,
}

/// Asks for each value as what it has to be. That decides how the text of a variable is read.
impl<'de> DeserializeSeed<'de> for Reader<'_> {
    type Value = Value;

    fn deserialize<D: Deserializer<'de>>(self, deserializer: D) -> Result<Value, D::Error> {
        match *self.schema.0 {
            Kind::Bool => deserializer.deserialize_bool(self),
            Kind::Int => deserializer.deserialize_i128(self),
            Kind::Float => deserializer.deserialize_f64(self),
            Kind::Str => deserializer.deserialize_string(self),
            Kind::List(_) => deserializer.deserialize_seq(self),
            Kind::Dict(_) | Kind::Table { .. } => deserializer.deserialize_map(self),
        }
    }
}

/// Takes what is there if it is what was asked for. Messages have the names that types have in
/// Python.
impl<'de> Visitor<'de> for Reader<'_> {
    type Value = Value;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match &*self.schema.0 {
            Kind::Bool => "bool",
            Kind::Int => "int",
            Kind::Float => "float",
            Kind::Str => "str",
            Kind::List(_) => "list",
            Kind::Dict(_) => "dict",
            Kind::Table { name, .. } => name,
        })
    }

    fn visit_bool<E: Error>(self, value: bool) -> Result<Value, E> {
        match *self.schema.0 {
            Kind::Bool => Ok(Value::Bool(value)),
            _ => Err(E::invalid_type(Unexpected::Bool(value), &self)),
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "a float is what was asked for")]
    fn visit_i64<E: Error>(self, value: i64) -> Result<Value, E> {
        match *self.schema.0 {
            Kind::Int => Ok(Value::Int(value.into())),
            Kind::Float => Ok(Value::Float(value as f64)),
            _ => Err(E::invalid_type(Unexpected::Signed(value), &self)),
        }
    }

    #[expect(clippy::cast_precision_loss, reason = "a float is what was asked for")]
    fn visit_u64<E: Error>(self, value: u64) -> Result<Value, E> {
        match *self.schema.0 {
            Kind::Int => Ok(Value::Int(value.into())),
            Kind::Float => Ok(Value::Float(value as f64)),
            _ => Err(E::invalid_type(Unexpected::Unsigned(value), &self)),
        }
    }

    fn visit_f64<E: Error>(self, value: f64) -> Result<Value, E> {
        match *self.schema.0 {
            Kind::Float => Ok(Value::Float(value)),
            _ => Err(E::invalid_type(Unexpected::Float(value), &self)),
        }
    }

    fn visit_str<E: Error>(self, value: &str) -> Result<Value, E> {
        match *self.schema.0 {
            Kind::Str => Ok(Value::Str(value.to_owned())),
            _ => Err(E::invalid_type(Unexpected::Str(value), &self)),
        }
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<Value, A::Error> {
        let Kind::List(schema) = &*self.schema.0 else {
            return Err(A::Error::invalid_type(Unexpected::Seq, &self));
        };
        let mut values = Vec::new();
        while let Some(value) = items.next_element_seed(Reader { schema, ..self })? {
            values.push(value);
        }
        Ok(Value::List(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut entries: A) -> Result<Value, A::Error> {
        let mut values = BTreeMap::new();
        match &*self.schema.0 {
            Kind::Dict(schema) => {
                while let Some(key) = entries.next_key()? {
                    values.insert(key, entries.next_value_seed(Reader { schema, ..self })?);
                }
            }
            Kind::Table { fields, .. } => {
                while let Some(key) = entries.next_key::<String>()? {
                    let field = fields.iter().find(|field| field.key == key);
                    if let Some(Field { schema, .. }) = field {
                        values.insert(key, entries.next_value_seed(Reader { schema, ..self })?);
                    } else {
                        // This does not count as reading the value, so `deny_unused` can report it.
                        entries.next_value::<IgnoredAny>()?;
                    }
                }
                for Field { key, required, .. } in fields {
                    if *required && !values.contains_key(key) {
                        self.missing_key.set(Some(key.clone()));
                        return Err(A::Error::custom(format_args!("missing field `{key}`")));
                    }
                }
            }
            _ => return Err(A::Error::invalid_type(Unexpected::Map, &self)),
        }
        Ok(Value::Table(values))
    }
}
