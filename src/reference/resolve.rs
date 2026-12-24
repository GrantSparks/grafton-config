//! Replaces every reference in a tree with the value it points at.

use std::{
    collections::{BTreeMap, BTreeSet},
    vec,
};

use super::template::{Part, Template};
use crate::{
    Error, KeyPath,
    layer::text::EXPECTED,
    tree::{Node, Value},
};

/// Resolves every reference in `root`.
///
/// A string that is one whole reference becomes a copy of its target. References inside longer text
/// must point at single values.
///
/// Each string is resolved once, after the strings it needs. Those wait in a list and not on the
/// call stack, so a chain of references can have any length.
pub fn resolve(root: &Node<Template>) -> Result<Node<String>, Error> {
    let mut resolver = Resolver {
        root,
        done: BTreeMap::new(),
    };
    for text in texts(root, &KeyPath::default()) {
        resolver.resolve(text)?;
    }
    Ok(resolver.copy(root, &KeyPath::default()))
}

/// A string with references.
struct Text<'t> {
    path: KeyPath,
    template: &'t Template,
    node: &'t Node<Template>,
}

impl<'t> Text<'t> {
    fn new(node: &'t Node<Template>, path: &KeyPath) -> Option<Self> {
        match &node.value {
            Value::String(template) if template.as_literal().is_none() => Some(Self {
                path: path.clone(),
                template,
                node,
            }),
            _ => None,
        }
    }
}

/// Lists the strings with references in `node`, which is at `path`.
fn texts<'t>(node: &'t Node<Template>, path: &KeyPath) -> Vec<Text<'t>> {
    let children = node.children().into_iter();
    children
        .flat_map(|(key, child)| texts(child, &path.join(key)))
        .chain(Text::new(node, path))
        .collect()
}

/// What a reference points at.
enum Target<'a, 't> {
    Node(&'t Node<Template>, KeyPath),
    /// The rest of the path leads into the value that this string stands for.
    Inside(Text<'t>, &'a [String]),
}

/// A string and what has to be resolved before it.
struct Waiting<'t> {
    text: Text<'t>,
    needs: vec::IntoIter<Text<'t>>,
}

struct Resolver<'t> {
    root: &'t Node<Template>,
    /// Strings whose references are resolved.
    done: BTreeMap<KeyPath, Node<String>>,
}

impl<'t> Resolver<'t> {
    /// Resolves `text`, and before it every string it needs.
    fn resolve(&mut self, text: Text<'t>) -> Result<(), Error> {
        // Each of these needs the next one.
        let mut waiting: Vec<Waiting<'t>> = Vec::new();
        let mut paths = BTreeSet::new();
        let mut next = Some(text);
        loop {
            if let Some(text) = next.take()
                && !self.done.contains_key(&text.path)
            {
                if !paths.insert(text.path.clone()) {
                    return Err(cycle(&waiting, &text));
                }
                let needs = self.needs(&text)?.into_iter();
                waiting.push(Waiting { text, needs });
            }
            let Some(last) = waiting.last_mut() else {
                return Ok(());
            };
            next = last.needs.next();
            if next.is_none()
                && let Some(Waiting { text, .. }) = waiting.pop()
            {
                let node = self.fill_in(&text)?;
                self.done.insert(text.path, node);
            }
        }
    }

    /// Lists the strings that have to be resolved before `text`.
    fn needs(&self, text: &Text<'t>) -> Result<Vec<Text<'t>>, Error> {
        let mut needs = Vec::new();
        for target in text.template.references() {
            match self.find(&target, text)? {
                Target::Node(node, path) => needs.extend(texts(node, &path)),
                Target::Inside(text, _) => needs.push(text),
            }
        }
        Ok(needs)
    }

    /// Replaces the references in `text`. Every string it needs is done.
    fn fill_in(&self, text: &Text<'t>) -> Result<Node<String>, Error> {
        if let Some(target) = text.template.as_reference() {
            let mut copy = self.value(target, text)?;
            copy.reference = Some(text.node.place.clone());
            return Ok(copy);
        }
        let mut filled = String::new();
        for part in text.template.parts() {
            match part {
                Part::Literal(literal) => filled.push_str(literal),
                Part::Reference(target) => {
                    let node = self.value(target, text)?;
                    // Text that is written as an array goes in with everything inside it.
                    node.read_all();
                    filled.push_str(&as_text(node).map_err(|kind| Error::NotText {
                        key: text.path.clone(),
                        target: target.clone(),
                        kind,
                        origin: text.node.place.origin.clone(),
                    })?);
                }
            }
        }
        Ok(text.node.with_value(Value::String(filled)))
    }

    /// Copies the value that `text` refers to as `target`. Every string in it is done.
    fn value(&self, target: &KeyPath, text: &Text<'t>) -> Result<Node<String>, Error> {
        match self.find(target, text)? {
            Target::Node(node, path) => Ok(self.copy(node, &path)),
            Target::Inside(other, path) => match self.done[&other.path].follow(path) {
                (node, []) => {
                    node.read();
                    Ok(node.clone())
                }
                (node, rest) => Err(dead_end(target, text, node, rest)),
            },
        }
    }

    /// Finds what `text` refers to as `target`, which counts as reading it.
    fn find<'a>(&self, target: &'a KeyPath, text: &Text<'t>) -> Result<Target<'a, 't>, Error> {
        let (node, rest) = self.root.follow(target.segments());
        node.read();
        let path = target.without(rest);
        if rest.is_empty() {
            return Ok(Target::Node(node, path));
        }
        Text::new(node, &path)
            .map(|other| Target::Inside(other, rest))
            .ok_or_else(|| dead_end(target, text, node, rest))
    }

    /// Copies `node`, which is at `path`. Every string in it is done.
    fn copy(&self, node: &Node<Template>, path: &KeyPath) -> Node<String> {
        node.with_value(match &node.value {
            Value::Boolean(value) => Value::Boolean(*value),
            Value::Integer(value) => Value::Integer(*value),
            Value::Float(value) => Value::Float(*value),
            Value::Datetime(value) => Value::Datetime(*value),
            Value::String(template) => match template.as_literal() {
                Some(text) => Value::String(text.to_owned()),
                None => return self.done[path].clone(),
            },
            Value::Array(items) => {
                let items = items.iter().enumerate();
                let copy =
                    |(index, item): (usize, _)| self.copy(item, &path.join(index.to_string()));
                Value::Array(items.map(copy).collect())
            }
            Value::Table(entries) => {
                let entries = entries.iter();
                let copy = |(key, node)| (String::clone(key), self.copy(node, &path.join(key)));
                Value::Table(entries.map(copy).collect())
            }
        })
    }
}

/// The error for a reference whose path ends at `node`, with `rest` left over.
fn dead_end<S>(target: &KeyPath, text: &Text<'_>, node: &Node<S>, rest: &[String]) -> Error {
    match node.plain_text() {
        Some(_) => Error::Mismatch {
            key: target.without(rest),
            origin: node.place.origin.clone(),
            message: EXPECTED.to_owned(),
        },
        None => Error::UndefinedReference {
            key: text.path.clone(),
            target: target.clone(),
            origin: text.node.place.origin.clone(),
        },
    }
}

/// The error if the last string in `waiting` needs `text`, which is waiting too.
fn cycle(waiting: &[Waiting<'_>], text: &Text<'_>) -> Error {
    let paths = waiting.iter().map(|waiting| &waiting.text.path);
    let paths = paths.skip_while(|path| **path != text.path);
    Error::ReferenceCycle {
        chain: paths.chain([&text.path]).cloned().collect(),
        origin: text.node.place.origin.clone(),
    }
}

/// The text of a single value. The error says what the value is if it is not a single one.
fn as_text(node: Node<String>) -> Result<String, &'static str> {
    if let Some(text) = node.text {
        return Ok(text);
    }
    match node.value {
        Value::String(value) => Ok(value),
        Value::Boolean(value) => Ok(value.to_string()),
        Value::Integer(value) => Ok(value.to_string()),
        // `Debug` keeps the point in whole numbers such as `1.0`.
        Value::Float(value) => Ok(format!("{value:?}")),
        Value::Datetime(value) => Ok(value.to_string()),
        Value::Array(_) => Err("an array"),
        Value::Table(_) => Err("a table"),
    }
}
