//! The untyped configuration tree. Every value remembers where it was written.

use std::{
    collections::BTreeMap,
    fmt, mem,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use toml::value::Datetime;

use crate::{Error, KeyPath, layer::environment, reference::Template};

/// Where a configuration value was written.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum Origin {
    /// A position in a TOML file. Lines and columns start at 1.
    File {
        /// The file.
        path: Arc<Path>,
        /// The line in the file.
        line: usize,
        /// The column in the line, counted in characters.
        column: usize,
    },
    /// An environment variable.
    Variable(Arc<str>),
    /// The program itself: [`Loader::run_mode`](crate::Loader::run_mode), or the source that was
    /// given to [`Loader::set`](crate::Loader::set).
    Program(Arc<str>),
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File { path, line, column } => write!(f, "{}:{line}:{column}", path.display()),
            Self::Variable(name) => write!(f, "environment variable {name}"),
            Self::Program(source) => f.write_str(source),
        }
    }
}

/// A value and its origin.
///
/// `S` is how strings are held. Layers are merged as `Node<Template>`. Resolving references turns
/// that into `Node<String>`, the only kind that can be read into Rust types.
#[derive(Clone)]
pub struct Node<S> {
    pub value: Value<S>,
    pub origin: Origin,
    /// Whether anything has read the value. Copies share this.
    used: Arc<AtomicBool>,
}

pub type Table<S> = BTreeMap<String, Node<S>>;

#[derive(Clone)]
pub enum Value<S> {
    Boolean(bool),
    /// Any `i64` or `u64`, as in `toml`.
    Integer(i128),
    Float(f64),
    Datetime(Datetime),
    String(S),
    /// Text from outside the files, or the run mode. It takes whatever type its field asks for.
    Variable(String),
    Array(Vec<Node<S>>),
    Table(Table<S>),
}

impl<S> Value<S> {
    pub fn boolean(text: &str) -> Option<Self> {
        text.parse().ok().map(Self::Boolean)
    }

    pub fn integer(text: &str, radix: u32) -> Option<Self> {
        let value = i128::from_str_radix(text, radix).ok()?;
        let range = i128::from(i64::MIN)..=i128::from(u64::MAX);
        range.contains(&value).then_some(Self::Integer(value))
    }

    /// Reads a float, but not a number so large that it would become infinite.
    pub fn float(text: &str) -> Option<Self> {
        let value: f64 = text.parse().ok()?;
        let overflowed = value.is_infinite() && text.contains(|c: char| c.is_ascii_digit());
        (!overflowed).then_some(Self::Float(value))
    }
}

impl<S: From<String>> Value<S> {
    /// Reads `text` as the same kind of value as this one, if it is one.
    fn parse_like(&self, text: &str, origin: &Origin) -> Option<Self> {
        match self {
            Self::Boolean(_) => Self::boolean(text),
            Self::Integer(_) => Self::integer(text, 10),
            Self::Float(_) => Self::float(text),
            Self::Datetime(_) => text.parse().ok().map(Self::Datetime),
            Self::String(_) | Self::Variable(_) => None,
            Self::Array(_) | Self::Table(_) => {
                let value = environment::parse(text, origin)?.value;
                (mem::discriminant(&value) == mem::discriminant(self)).then_some(value)
            }
        }
    }
}

impl<S> Node<S> {
    pub fn new(value: Value<S>, origin: Origin) -> Self {
        Self {
            value,
            origin,
            used: Arc::default(),
        }
    }

    /// The value, which counts as used from now on.
    pub fn read(&self) -> &Value<S> {
        self.used.store(true, Ordering::Relaxed);
        &self.value
    }

    /// Counts this value and everything inside it as used.
    pub fn read_all(&self) {
        self.read();
        for (_, node) in self.children() {
            node.read_all();
        }
    }

    /// The value under a table key or at an array index.
    pub fn child(&self, segment: &str) -> Option<&Self> {
        match &self.value {
            Value::Table(entries) => entries.get(segment),
            Value::Array(items) => items.get(segment.parse::<usize>().ok()?),
            _ => None,
        }
    }

    /// Every value directly inside this one, with its key or index.
    pub fn children(&self) -> Vec<(String, &Self)> {
        match &self.value {
            Value::Table(entries) => entries
                .iter()
                .map(|(key, node)| (key.clone(), node))
                .collect(),
            Value::Array(items) => items
                .iter()
                .enumerate()
                .map(|(index, node)| (index.to_string(), node))
                .collect(),
            _ => Vec::new(),
        }
    }

    /// Finds the first value inside this one, which is at `path`, that nothing has read.
    pub fn first_unused(&self, path: &KeyPath) -> Option<(KeyPath, &Origin)> {
        self.children().into_iter().find_map(|(key, node)| {
            let path = path.join(key);
            if node.is_used() {
                node.first_unused(&path)
            } else {
                Some((path, &node.origin))
            }
        })
    }

    fn is_used(&self) -> bool {
        self.used.load(Ordering::Relaxed) || self.children().iter().any(|(_, node)| node.is_used())
    }

    /// Lays `over` on top: tables combine key by key, and anything else is replaced.
    ///
    /// Variables have no order, so it is an error if one would replace a value from another.
    pub fn merge(&mut self, over: Self) -> Result<(), Error> {
        match (&mut self.value, over) {
            (
                Value::Table(entries),
                Self {
                    value: Value::Table(over),
                    ..
                },
            ) => {
                for (key, node) in over {
                    if let Some(entry) = entries.get_mut(&key) {
                        entry.merge(node)?;
                    } else {
                        entries.insert(key, node);
                    }
                }
            }
            (_, over) => {
                if let Origin::Variable(_) = over.origin
                    && let Some(other) = self.first_variable()
                {
                    return Err(Error::Syntax {
                        message: format!("sets the same value as {other}"),
                        origin: over.origin,
                    });
                }
                *self = over;
            }
        }
        Ok(())
    }

    /// The first variable that set this value or one inside it.
    fn first_variable(&self) -> Option<&Origin> {
        match self.origin {
            Origin::Variable(_) => Some(&self.origin),
            _ => self
                .children()
                .into_iter()
                .find_map(|(_, node)| node.first_variable()),
        }
    }
}

impl Node<Template> {
    /// The target of every reference inside this value.
    pub fn references(&self) -> Vec<KeyPath> {
        if let Value::String(template) = &self.value {
            return template.references();
        }
        let children = self.children().into_iter();
        children.flat_map(|(_, node)| node.references()).collect()
    }

    /// Sets the value at `path` from the text of a variable, or of a value from the program.
    ///
    /// The text becomes the kind of value that it replaces. If it replaces nothing, or is not of
    /// that kind, it takes the type of its field later.
    pub fn set(&mut self, path: &[String], text: &str, origin: &Origin) -> Result<(), Error> {
        let Some((segment, rest)) = path.split_first() else {
            let value = self.value.parse_like(text, origin);
            let value = value.unwrap_or_else(|| Value::Variable(text.to_owned()));
            return self.merge(Self::new(value, origin.clone()));
        };
        // There is a key inside, so if this is text, it can only stand for a table or an array.
        if let Value::Variable(text) = &self.value
            && let Some(node) = environment::parse(text, &self.origin)
        {
            self.value = node.value;
        }
        let misplaced = |message: &str| Error::Syntax {
            origin: origin.clone(),
            message: message.to_owned(),
        };
        match &mut self.value {
            Value::Table(entries) => {
                if let Some(node) = entries.get_mut(segment) {
                    return node.set(rest, text, origin);
                }
                let value = Value::Variable(text.to_owned());
                let node = rest.iter().rev().fold(value, |value, key| {
                    let node = Self::new(value, origin.clone());
                    Value::Table(Table::from([(key.clone(), node)]))
                });
                entries.insert(segment.clone(), Self::new(node, origin.clone()));
                Ok(())
            }
            Value::Array(items) => segment
                .parse()
                .ok()
                .and_then(|index: usize| items.get_mut(index))
                .ok_or_else(|| misplaced("sets an item that the array does not have"))?
                .set(rest, text, origin),
            _ => Err(misplaced("sets a key inside a value that is not a table")),
        }
    }
}

impl Node<String> {
    /// Copies the value at `path` inside this one. A path into a variable reads its text as TOML.
    pub fn find(&self, path: &[String]) -> Result<Option<Self>, Error> {
        let Some((segment, rest)) = path.split_first() else {
            return Ok(Some(self.clone()));
        };
        if let Value::Variable(text) = &self.value {
            self.read();
            let node: Self =
                environment::parse(text, &self.origin).ok_or_else(|| Error::Syntax {
                    origin: self.origin.clone(),
                    message: environment::EXPECTED.to_owned(),
                })?;
            return node.find(path);
        }
        self.child(segment)
            .map_or(Ok(None), |child| child.find(rest))
    }
}
