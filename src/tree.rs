//! The untyped configuration tree. Every value remembers where it was written.

use std::{
    collections::{BTreeMap, BTreeSet, HashSet, btree_map::Entry},
    fmt,
    path::Path,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use toml::value::Datetime;

use crate::{
    Error, KeyPath,
    layer::text::{EXPECTED, Override},
    reference::Template,
};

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
    /// The program itself, under the name given to [`Loader::set`](crate::Loader::set).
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

/// Where a key and its value come from, according to [`Config::origin_at`](crate::Config::origin_at).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Provenance {
    key: Origin,
    value: Origin,
}

impl Provenance {
    /// Where the key is set. For a key inside a copy, this is the reference that made the copy.
    #[must_use]
    pub const fn key_origin(&self) -> &Origin {
        &self.key
    }

    /// Where the value is written. For a copy, this is the original.
    #[must_use]
    pub const fn value_origin(&self) -> &Origin {
        &self.value
    }
}

/// Whether something has been read.
#[derive(Default)]
struct Mark(AtomicBool);

impl Mark {
    fn set(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn is_set(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// What a variable or the program gave, as it is written.
pub struct Raw {
    text: String,
    is_read: Mark,
}

impl Raw {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_owned(),
            is_read: Mark::default(),
        }
    }

    /// The text. Everything that is written in it counts as read from now on.
    fn read(&self) -> &str {
        self.is_read.set();
        &self.text
    }
}

/// A place in a layer where something is written.
#[derive(Clone)]
pub struct Place {
    pub origin: Origin,
    /// The text that this is a part of, if it is not in a file.
    raw: Option<Arc<Raw>>,
    /// Copies share this.
    is_read: Arc<Mark>,
}

impl Place {
    pub fn new(origin: Origin, raw: Option<Arc<Raw>>) -> Self {
        Self {
            origin,
            raw,
            is_read: Arc::default(),
        }
    }

    /// Whether what is written there has been read, by itself or with the whole text.
    fn is_read(&self) -> bool {
        let raw = self.raw.as_ref();
        self.is_read.is_set() || raw.is_some_and(|raw| raw.is_read.is_set())
    }
}

/// A value and where it comes from.
///
/// `S` is how strings are held. Layers are merged as `Node<Template>`. Resolving references turns
/// that into `Node<String>`, the only kind that can be read into Rust types.
#[derive(Clone)]
pub struct Node<S> {
    pub value: Value<S>,
    /// What a variable or the program gave. A type that knows what it wants converts this text, and
    /// a longer text that refers to this value contains it. Types that take anything see `value`,
    /// where a table can have more keys than the text, because the tables of all layers combine.
    pub raw: Option<Arc<Raw>>,
    /// Where the value is written. For a copy that is the original, because a wrong value has to be
    /// corrected there.
    pub place: Place,
    /// Where the reference that made this copy is written.
    pub reference: Option<Place>,
}

pub type Table<S> = BTreeMap<String, Node<S>>;

#[derive(Clone)]
pub enum Value<S> {
    Boolean(bool),
    /// Any `i64` or `u64`.
    Integer(i128),
    Float(f64),
    Datetime(Datetime),
    String(S),
    /// Copies share the items.
    Array(Arc<[Node<S>]>),
    /// Copies share the entries.
    Table(Arc<Table<S>>),
}

impl<S> Value<S> {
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

    /// Reads `text` as the kind of value that this is.
    pub fn parse_like(&self, text: &str) -> Option<Self> {
        match self {
            Self::Boolean(_) => text.parse().ok().map(Self::Boolean),
            Self::Integer(_) => Self::integer(text, 10).or_else(|| {
                // Over an integer, `infinity` is a word.
                Self::float(text).filter(|value| matches!(value, Self::Float(f) if f.is_finite()))
            }),
            Self::Float(_) => Self::float(text),
            Self::Datetime(_) => text.parse().ok().map(Self::Datetime),
            Self::String(_) | Self::Array(_) | Self::Table(_) => None,
        }
    }
}

impl<S> Node<S> {
    pub const fn new(value: Value<S>, place: Place) -> Self {
        Self {
            value,
            raw: None,
            place,
            reference: None,
        }
    }

    /// The same node with its value in another form.
    pub fn with_value<T>(&self, value: Value<T>) -> Node<T> {
        Node {
            value,
            raw: self.raw.clone(),
            place: self.place.clone(),
            reference: self.reference.clone(),
        }
    }

    /// The value, which counts as read from now on.
    pub fn read(&self) -> &Value<S> {
        self.place.is_read.set();
        self.key_place().is_read.set();
        &self.value
    }

    /// What a variable or the program gave.
    pub fn text(&self) -> Option<&str> {
        self.raw.as_ref().map(|raw| raw.text.as_str())
    }

    /// Counts this value as read, and returns its [`text`](Self::text) if it has one. Everything
    /// written in the text counts too, but not what other layers have in the same table.
    pub fn read_text(&self) -> Option<&str> {
        self.read();
        self.raw.as_ref().map(|raw| raw.read())
    }

    /// Counts this value and everything inside it as read.
    pub fn read_all(&self) {
        // Copies share what is inside them, and that can lead to the same value in countless ways.
        let mut visited = HashSet::new();
        let mut nodes = vec![self];
        while let Some(node) = nodes.pop() {
            if visited.insert(ptr::from_ref(node)) {
                node.read();
                nodes.extend(node.children().into_iter().map(|(_, child)| child));
            }
        }
    }

    /// What a variable or the program gave, if it is not written as an array or a table.
    pub fn plain_text(&self) -> Option<&str> {
        match self.value {
            Value::Array(_) | Value::Table(_) => None,
            _ => self.text(),
        }
    }

    /// The error for a `path` that would lead into this value, with `rest` left over, if this is
    /// plain text.
    pub fn not_a_collection(&self, path: &KeyPath, rest: &[String]) -> Option<Error> {
        self.plain_text().map(|_| Error::Mismatch {
            key: path.without(rest),
            origin: self.place.origin.clone(),
            message: EXPECTED.to_owned(),
        })
    }

    /// Where the key of this value is written.
    pub fn key_place(&self) -> &Place {
        self.reference.as_ref().unwrap_or(&self.place)
    }

    /// The value under a table key or at an array index.
    fn child(&self, segment: &str) -> Option<&Self> {
        match &self.value {
            Value::Table(entries) => entries.get(segment),
            Value::Array(items) => items.get(index(segment)?),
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

    /// What [`children`](Self::children) returns, except that a copy has none, because the original
    /// has everything that is in it.
    pub fn own_children(&self) -> Vec<(String, &Self)> {
        match self.reference {
            Some(_) => Vec::new(),
            None => self.children(),
        }
    }

    /// The path to `node`, which is this value or one inside it.
    pub fn path_to(&self, node: &Self) -> Option<KeyPath> {
        let mut nodes = vec![(KeyPath::default(), self)];
        while let Some((path, other)) = nodes.pop() {
            if ptr::eq(other, node) {
                return Some(path);
            }
            let children = other.children().into_iter();
            nodes.extend(children.map(|(key, child)| (path.join(key), child)));
        }
        None
    }

    /// Follows `path` as far as it leads. Returns the value there and what is left of the path.
    fn walk<'a, 'p>(
        &'a self,
        path: &'p [String],
        mut pass: impl FnMut(&'a Self),
    ) -> (&'a Self, &'p [String]) {
        let (mut node, mut rest) = (self, path);
        while let Some((segment, tail)) = rest.split_first()
            && let Some(child) = node.child(segment)
        {
            pass(node);
            (node, rest) = (child, tail);
        }
        (node, rest)
    }

    /// The value at `path` inside this one.
    pub fn find(&self, path: &[String]) -> Option<&Self> {
        let (node, rest) = self.walk(path, |_| {});
        rest.is_empty().then_some(node)
    }

    /// Does what [`walk`](Self::walk) does, and counts every value that it goes through as read.
    pub fn follow<'p>(&self, path: &'p [String]) -> (&Self, &'p [String]) {
        self.walk(path, |node| {
            node.read();
        })
    }

    /// Does what [`walk`](Self::walk) does, but returns where the value comes from.
    pub fn trace<'p>(&self, path: &'p [String]) -> (&Self, Provenance, &'p [String]) {
        let mut copy = None;
        let (node, rest) = self.walk(path, |node| copy = copy.or(node.reference.as_ref()));
        // A path that leads into a copy is not written anywhere from there on.
        let key = copy.unwrap_or_else(|| node.key_place());
        let provenance = Provenance {
            key: key.origin.clone(),
            value: node.place.origin.clone(),
        };
        (node, provenance, rest)
    }

    /// Finds the first value here that nothing has read, which can be this one.
    ///
    /// Values that refer to others go first, because they can be why nothing reads the others.
    pub fn first_unused(&self) -> Option<Unused<'_>> {
        let place = self.key_place();
        let mut read = place.is_read();
        let mut refers = self.reference.is_some();
        let mut first: Option<Unused<'_>> = None;
        for (key, node) in self.own_children() {
            let Some(mut unused) = node.first_unused() else {
                read = true;
                continue;
            };
            read |= !unused.path.is_empty();
            refers |= unused.refers;
            unused.path.push(key);
            if first
                .as_ref()
                .is_none_or(|first| unused.refers && !first.refers)
            {
                first = Some(unused);
            }
        }
        if read {
            return first;
        }
        Some(Unused {
            path: Vec::new(),
            origin: &place.origin,
            refers,
        })
    }
}

/// A value that nothing has read.
pub struct Unused<'a> {
    /// The path to it, innermost key first.
    pub path: Vec<String>,
    /// Where its key is written.
    pub origin: &'a Origin,
    /// Whether it is or contains a copy of another value.
    refers: bool,
}

/// Reads an array index. Each index has one form, so two paths are the same if their texts are.
fn index(segment: &str) -> Option<usize> {
    let index: usize = segment.parse().ok()?;
    (index.to_string() == segment).then_some(index)
}

impl Node<Template> {
    /// The string that this value is, if it is one.
    pub const fn template(&self) -> Option<&Template> {
        match &self.value {
            Value::String(template) => Some(template),
            _ => None,
        }
    }

    /// Whether this is a string with references.
    pub fn refers(&self) -> bool {
        let template = self.template();
        template.is_some_and(|template| template.as_literal().is_none())
    }

    /// The target of every reference inside this value.
    pub fn references(&self) -> Vec<KeyPath> {
        if let Some(template) = self.template() {
            return template.references();
        }
        let children = self.children().into_iter();
        children.flat_map(|(_, node)| node.references()).collect()
    }

    /// The value that `path` leads to when references are followed. A loop leads nowhere.
    pub fn look_up(&self, path: &KeyPath) -> Option<&Value<Template>> {
        let mut path = path.clone();
        let mut passed = BTreeSet::new();
        loop {
            let (node, rest) = self.walk(path.segments(), |_| {});
            let Some(target) = node.template().and_then(Template::as_reference) else {
                return rest.is_empty().then_some(&node.value);
            };
            let next = target.segments().iter().chain(rest).cloned().collect();
            if !passed.insert(path.without(rest)) {
                return None;
            }
            path = next;
        }
    }

    /// Lays `over` on top: tables combine key by key, and anything else is replaced. The targets
    /// of references that this removes are added to `dropped`.
    pub fn merge(&mut self, over: Self, dropped: &mut Vec<KeyPath>) {
        match (&mut self.value, over) {
            (
                Value::Table(entries),
                Self {
                    value: Value::Table(over),
                    raw,
                    place,
                    ..
                },
            ) => {
                // The table is in the text of `over` too, but it still comes from the first layer.
                self.raw = raw;
                self.place.raw = place.raw;
                let entries = Arc::make_mut(entries);
                for (key, node) in Arc::unwrap_or_clone(over) {
                    match entries.entry(key) {
                        Entry::Occupied(mut entry) => entry.get_mut().merge(node, dropped),
                        Entry::Vacant(entry) => {
                            entry.insert(node);
                        }
                    }
                }
            }
            (_, over) => {
                dropped.extend(self.references());
                *self = over;
            }
        }
    }

    /// Lays a value from a variable or from the program on the one at its key.
    pub fn apply(&mut self, over: &Override, dropped: &mut Vec<KeyPath>) -> Result<(), Error> {
        self.set(over.key.segments(), over.node.clone(), dropped)
            .map_err(|message| over.error(message))
    }

    fn set(
        &mut self,
        path: &[String],
        over: Self,
        dropped: &mut Vec<KeyPath>,
    ) -> Result<(), &'static str> {
        let Some((segment, rest)) = path.split_first() else {
            self.merge(over, dropped);
            return Ok(());
        };
        // From here on, this value is more than its text.
        self.raw = None;
        match &mut self.value {
            Value::Table(entries) => {
                let entries = Arc::make_mut(entries);
                if let Some(node) = entries.get_mut(segment) {
                    return node.set(rest, over, dropped);
                }
                let node = rest.iter().rev().fold(over, |node, key| {
                    let place = Place::new(node.place.origin.clone(), None);
                    let entries = Table::from([(key.clone(), node)]);
                    Self::new(Value::Table(Arc::new(entries)), place)
                });
                entries.insert(segment.clone(), node);
                Ok(())
            }
            Value::Array(items) => index(segment)
                .and_then(|index| Arc::make_mut(items).get_mut(index))
                .ok_or("is an item that the array does not have")?
                .set(rest, over, dropped),
            _ => Err("is inside a value that is not a table"),
        }
    }
}
