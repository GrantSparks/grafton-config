//! Replaces every reference in a tree with the value it points at.

use std::{borrow::Cow, collections::HashMap, mem, ptr, rc::Rc, sync::Arc};

use serde::de::Unexpected;

use super::template::{Part, Template};
use crate::{
    Error, KeyPath, de,
    layer::MAX_DEPTH,
    tree::{Node, Table, Value},
};

/// Resolves every reference in `root`.
///
/// A string that is one whole reference becomes a copy of its target, and shares everything inside
/// it. References inside longer text must point at single values.
///
/// This recurses into whatever a value needs. [`MAX_DEPTH`] limits how far, and with that also how
/// deep the result is.
pub fn resolve(root: &Node<Template>) -> Result<Node<String>, Error> {
    let mut resolver = Resolver {
        root,
        done: HashMap::new(),
        waiting: Vec::new(),
        longest: 0,
    };
    let tree = resolver.resolve(root).map_err(|error| *error)?;
    Ok(Rc::unwrap_or_clone(tree))
}

/// What resolving a value gives. Every step of the recursion has several of these on the stack, so
/// both sides are pointers.
type Outcome = Result<Rc<Node<String>>, Box<Error>>;

/// A resolved value that is kept, so that everything that needs it can share it.
struct Done {
    node: Rc<Node<String>>,
    /// The length of the longest chain that starts here, in which each value needs the next one.
    height: usize,
}

struct Resolver<'t> {
    root: &'t Node<Template>,
    /// Every value that needs others, once it is resolved, under its address in `root`.
    done: HashMap<*const Node<Template>, Done>,
    /// What is being resolved. Each value needs the next one, because it contains it or refers to
    /// it.
    waiting: Vec<&'t Node<Template>>,
    /// The length of the longest chain found so far that starts with all of `waiting`.
    longest: usize,
}

impl<'t> Resolver<'t> {
    /// Resolves `node`, and before it everything that it needs.
    fn resolve(&mut self, node: &'t Node<Template>) -> Outcome {
        if let Some(error) = self.cycle(node) {
            return Err(error);
        }
        let depth = self.waiting.len();
        let done = self.done.get(&ptr::from_ref(node));
        let longest = depth + done.map_or(0, |done| done.height);
        if longest > MAX_DEPTH {
            let key = self.key(node);
            let origin = node.place.origin.clone();
            return Err(Error::TooDeep { key, origin }.into());
        }
        if let Some(done) = done {
            self.longest = self.longest.max(longest);
            return Ok(Rc::clone(&done.node));
        }

        self.waiting.push(node);
        let before = mem::replace(&mut self.longest, depth);
        let resolved = Rc::new(self.convert(node)?);
        self.waiting.pop();
        let height = self.longest - depth;
        self.longest = self.longest.max(before);
        // A value that needs no others costs no more to convert again.
        if height != 0 {
            let done = Done {
                node: Rc::clone(&resolved),
                height,
            };
            self.done.insert(node, done);
        }
        Ok(resolved)
    }

    /// The error if `node` is waiting already, because then it needs itself.
    fn cycle(&self, node: &Node<Template>) -> Option<Box<Error>> {
        let waiting = self.waiting.iter().copied();
        let mut nodes: Vec<_> = waiting.skip_while(|other| !ptr::eq(*other, node)).collect();
        // Every loop has a reference in it. Only that can be corrected, so it comes first.
        let reference = nodes.iter().position(|node| node.refers())?;
        nodes.rotate_left(reference);
        let origin = nodes.first()?.place.origin.clone();
        let chain = nodes.iter().chain(nodes.first());
        let chain = chain.map(|node| self.key(node)).collect();
        Some(Error::ReferenceCycle { chain, origin }.into())
    }

    /// Converts `node`, with everything it needs in its place.
    fn convert(&mut self, node: &'t Node<Template>) -> Result<Node<String>, Box<Error>> {
        let value = match &node.value {
            Value::Boolean(value) => Value::Boolean(*value),
            Value::Integer(value) => Value::Integer(*value),
            Value::Float(value) => Value::Float(*value),
            Value::Datetime(value) => Value::Datetime(*value),
            Value::String(template) => {
                if let Some(target) = template.as_reference() {
                    let target = self.target(target, node)?;
                    return Ok(Node {
                        reference: Some(node.place.clone()),
                        ..Rc::unwrap_or_clone(target)
                    });
                }
                Value::String(self.fill_in(template, node)?)
            }
            // Here a loop takes less of the stack than the closures of an iterator.
            Value::Array(items) => {
                let mut resolved = Vec::with_capacity(items.len());
                for item in items.iter() {
                    resolved.push(Rc::unwrap_or_clone(self.resolve(item)?));
                }
                Value::Array(resolved.into())
            }
            Value::Table(entries) => {
                let mut resolved = Table::new();
                for (key, entry) in entries.iter() {
                    resolved.insert(key.clone(), Rc::unwrap_or_clone(self.resolve(entry)?));
                }
                Value::Table(Arc::new(resolved))
            }
        };
        Ok(node.with_value(value))
    }

    /// Replaces the references in `template`, which is what the string `text` holds.
    fn fill_in(
        &mut self,
        template: &Template,
        text: &Node<Template>,
    ) -> Result<String, Box<Error>> {
        let mut filled = String::new();
        for part in template.parts() {
            match part {
                Part::Literal(literal) => filled.push_str(literal),
                Part::Reference(target) => {
                    let node = self.target(target, text)?;
                    // Text that is written as an array goes in with everything inside it.
                    node.read_all();
                    filled.push_str(&as_text(&node).map_err(|kind| Error::NotText {
                        key: self.key(text),
                        target: target.clone(),
                        kind,
                        origin: text.place.origin.clone(),
                    })?);
                }
            }
        }
        Ok(filled)
    }

    /// Resolves what the string `text` refers to as `target`, which counts as reading it.
    fn target(&mut self, target: &KeyPath, text: &Node<Template>) -> Outcome {
        let (node, rest) = self.root.follow(target.segments());
        node.read();
        if rest.is_empty() {
            return self.resolve(node);
        }
        // The rest of the path can only lead into the value that a reference stands for.
        if !node.refers() {
            return Err(self.dead_end(target, text, node, rest).into());
        }
        match self.resolve(node)?.follow(rest) {
            (node, []) => {
                node.read();
                Ok(Rc::new(node.clone()))
            }
            (node, rest) => Err(self.dead_end(target, text, node, rest).into()),
        }
    }

    /// The error for a reference whose path ends at `node`, with `rest` left over.
    fn dead_end<S>(
        &self,
        target: &KeyPath,
        text: &Node<Template>,
        node: &Node<S>,
        rest: &[String],
    ) -> Error {
        node.not_a_collection(target, rest)
            .unwrap_or_else(|| Error::UndefinedReference {
                key: self.key(text),
                target: target.clone(),
                origin: text.place.origin.clone(),
            })
    }

    /// The path to `node`. Only errors name keys, so nothing keeps track of them before that.
    fn key(&self, node: &Node<Template>) -> KeyPath {
        self.root.path_to(node).unwrap_or_default()
    }
}

/// The text of a single value. The error says what the value is if it is not a single one.
fn as_text(node: &Node<String>) -> Result<Cow<'_, str>, &'static str> {
    if let Some(text) = &node.text {
        return Ok(text.into());
    }
    match &node.value {
        Value::String(value) => Ok(value.into()),
        Value::Boolean(value) => Ok(value.to_string().into()),
        Value::Integer(value) => Ok(value.to_string().into()),
        // `Debug` keeps the point in whole numbers such as `1.0`.
        Value::Float(value) => Ok(format!("{value:?}").into()),
        Value::Datetime(value) => Ok(value.to_string().into()),
        Value::Array(_) => Err(de::kind(&Unexpected::Seq)),
        Value::Table(_) => Err(de::kind(&Unexpected::Map)),
    }
}
