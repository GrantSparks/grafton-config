//! Reads TOML files into a tree, keeping the line and column of every value.

use std::{fs, io::ErrorKind, iter, path::Path, sync::Arc};

use toml::{
    Spanned,
    de::{DeTable, DeValue},
};

use super::Source;
use crate::{
    Error, Origin,
    reference::{InvalidReference, Template},
    tree::{Node, Place},
};

/// Reads the file at `path`, or returns `None` if it does not exist.
pub fn read(path: &Path) -> Result<Option<Node<Template>>, Error> {
    match fs::read_to_string(path) {
        // Editors do not count a byte-order mark as a column.
        Ok(text) => parse(path, text.strip_prefix('\u{feff}').unwrap_or(&text)).map(Some),
        Err(source) if source.kind() == ErrorKind::NotFound => Ok(None),
        Err(source) => Err(Error::Read {
            path: path.to_owned(),
            source,
        }),
    }
}

fn parse(path: &Path, text: &str) -> Result<Node<Template>, Error> {
    let characters = text.chars().enumerate();
    let after_newlines =
        characters.filter_map(|(index, character)| (character == '\n').then_some(index + 1));
    let file = File {
        path: path.into(),
        characters: text.char_indices().map(|(offset, _)| offset).collect(),
        lines: iter::once(0).chain(after_newlines).collect(),
    };
    let table = DeTable::parse(text).map_err(|error| {
        let offset = error.span().map_or(0, |span| span.start);
        file.error(offset, error.message())
    })?;
    let root = Spanned::new(table.span(), DeValue::Table(table.into_inner()));
    file.node(root, 0)
}

struct File {
    path: Arc<Path>,
    /// The byte offset of each character.
    characters: Vec<usize>,
    /// The index of the character that each line starts with.
    lines: Vec<usize>,
}

impl Source for File {
    fn place(&self, offset: usize) -> Place {
        let index = self.characters.partition_point(|&start| start < offset);
        let line = self.lines.partition_point(|&start| start <= index);
        let origin = Origin::File {
            path: Arc::clone(&self.path),
            line,
            column: index - self.lines[line - 1] + 1,
        };
        Place::new(origin, None)
    }

    fn string(&self, text: &str) -> Result<Template, InvalidReference> {
        Template::parse(text)
    }
}
