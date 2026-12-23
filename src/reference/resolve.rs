//! Replaces every reference in a tree with the value it points at.

use std::{collections::BTreeMap, mem};

use super::template::{Part, Template};
use crate::{
    Error, KeyPath,
    tree::{Node, Value},
};

/// Resolves every reference in `root`.
///
/// A string that is one whole reference becomes a copy of its target. The copy keeps the target's
/// origin, because that is where a wrong value has to be corrected. References inside longer text
/// must point at single values.
///
/// Each string is resolved once, after the strings it needs. Those wait in a list and not on the
/// call stack, so a chain of references can have any length.
pub fn resolve(root: &Node<Template>) -> Result<Node<String>, Error> {
    let mut resolver = Resolver {
        root,
        done: BTreeMap::new(),
    };
    copy(root, &KeyPath::default(), &mut |text| {
        resolver.resolve(text)
    })
}

/// A string with references.
struct Text<'t> {
    path: KeyPath,
    template: &'t Template,
    node: &'t Node<Template>,
}

/// Why a string has no value yet.
enum Stop<'t> {
    /// This string must be resolved first.
    Needs(Text<'t>),
    Failed(Error),
}

impl From<Error> for Stop<'_> {
    fn from(error: Error) -> Self {
        Self::Failed(error)
    }
}

/// Copies `node`, which is at `path`, and asks `resolved` for each string that has references.
fn copy<'t, E>(
    node: &'t Node<Template>,
    path: &KeyPath,
    resolved: &mut impl FnMut(Text<'t>) -> Result<Node<String>, E>,
) -> Result<Node<String>, E> {
    let value = match &node.value {
        Value::Boolean(value) => Value::Boolean(*value),
        Value::Integer(value) => Value::Integer(*value),
        Value::Float(value) => Value::Float(*value),
        Value::Datetime(value) => Value::Datetime(*value),
        Value::Variable(text) => Value::Variable(text.clone()),
        Value::String(template) => match template.as_literal() {
            Some(text) => Value::String(text.to_owned()),
            None => {
                return resolved(Text {
                    path: path.clone(),
                    template,
                    node,
                });
            }
        },
        Value::Array(items) => {
            let mut copies = Vec::with_capacity(items.len());
            for (index, item) in items.iter().enumerate() {
                copies.push(copy(item, &path.join(index.to_string()), resolved)?);
            }
            Value::Array(copies)
        }
        Value::Table(entries) => {
            let mut copies = BTreeMap::new();
            for (key, item) in entries {
                copies.insert(key.clone(), copy(item, &path.join(key), resolved)?);
            }
            Value::Table(copies)
        }
    };
    Ok(Node::new(value, node.origin.clone()))
}

struct Resolver<'t> {
    root: &'t Node<Template>,
    /// Strings whose references are resolved.
    done: BTreeMap<KeyPath, Node<String>>,
}

impl<'t> Resolver<'t> {
    /// Resolves `text`, and before it every string it needs.
    fn resolve(&mut self, text: Text<'t>) -> Result<Node<String>, Error> {
        if let Some(node) = self.done.get(&text.path) {
            return Ok(node.clone());
        }
        let mut current = text;
        // Each of these needs the next one. The last needs `current`.
        let mut waiting = Vec::new();
        loop {
            match self.expand(&current) {
                Ok(node) => {
                    self.done.insert(current.path, node.clone());
                    match waiting.pop() {
                        Some(text) => current = text,
                        None => return Ok(node),
                    }
                }
                Err(Stop::Needs(text)) => {
                    waiting.push(mem::replace(&mut current, text));
                    if let Some(start) = waiting.iter().position(|text| text.path == current.path) {
                        let origin = waiting[start].node.origin.clone();
                        let chain = waiting
                            .drain(start..)
                            .chain([current])
                            .map(|text| text.path)
                            .collect();
                        return Err(Error::ReferenceCycle { chain, origin });
                    }
                }
                Err(Stop::Failed(error)) => return Err(error),
            }
        }
    }

    /// Fills in the references of `text` from strings that are done.
    fn expand(&self, text: &Text<'t>) -> Result<Node<String>, Stop<'t>> {
        if let [Part::Reference(target)] = text.template.parts() {
            return self.target(target, text);
        }
        let mut filled = String::new();
        for part in text.template.parts() {
            match part {
                Part::Literal(literal) => filled.push_str(literal),
                Part::Reference(target) => {
                    let value = self.target(target, text)?.value;
                    filled.push_str(&scalar(value).map_err(|kind| Error::NotText {
                        key: text.path.clone(),
                        target: target.clone(),
                        kind,
                        origin: text.node.origin.clone(),
                    })?);
                }
            }
        }
        Ok(Node::new(Value::String(filled), text.node.origin.clone()))
    }

    /// Copies the value that `text` refers to as `target`.
    fn target(&self, target: &KeyPath, text: &Text<'t>) -> Result<Node<String>, Stop<'t>> {
        let undefined = || Error::UndefinedReference {
            key: text.path.clone(),
            target: target.clone(),
            origin: text.node.origin.clone(),
        };
        let mut resolved =
            |text: Text<'t>| self.done.get(&text.path).cloned().ok_or(Stop::Needs(text));

        let mut found = self.root;
        let mut path = KeyPath::default();
        for (depth, segment) in target.segments().iter().enumerate() {
            if matches!(found.value, Value::String(_) | Value::Variable(_)) {
                // The rest of the path goes into whatever this text stands for.
                let rest = &target.segments()[depth..];
                return Ok(copy(found, &path, &mut resolved)?
                    .find(rest)?
                    .ok_or_else(undefined)?);
            }
            found = found.child(segment).ok_or_else(undefined)?;
            path = path.join(segment);
        }
        copy(found, &path, &mut resolved)
    }
}

/// The text of a single value. The error says what the value is if it is not a single one.
fn scalar(value: Value<String>) -> Result<String, &'static str> {
    match value {
        Value::String(value) | Value::Variable(value) => Ok(value),
        Value::Boolean(value) => Ok(value.to_string()),
        Value::Integer(value) => Ok(value.to_string()),
        // `Debug` keeps the point in whole numbers such as `1.0`.
        Value::Float(value) => Ok(format!("{value:?}")),
        Value::Datetime(value) => Ok(value.to_string()),
        Value::Array(_) => Err("an array"),
        Value::Table(_) => Err("a table"),
    }
}
