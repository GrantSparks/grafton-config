//! Reads TOML files into a tree, keeping the line and column of every value.

use std::{fs, io::ErrorKind, iter, path::Path, sync::Arc};

use toml::{
    Spanned,
    de::{DeTable, DeValue},
};

use super::Source;
use crate::{Error, Origin, reference::Template, tree::Node};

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
    let file = File {
        path: path.into(),
        text,
        lines: iter::once(0)
            .chain(text.match_indices('\n').map(|(newline, _)| newline + 1))
            .collect(),
    };
    let table = DeTable::parse(text).map_err(|error| Error::Syntax {
        origin: file.origin(error.span().map_or(0, |span| span.start)),
        message: error.message().to_owned(),
    })?;
    file.node(Spanned::new(
        table.span(),
        DeValue::Table(table.into_inner()),
    ))
}

struct File<'a> {
    path: Arc<Path>,
    text: &'a str,
    /// Where each line starts.
    lines: Vec<usize>,
}

impl Source<Template> for File<'_> {
    fn origin(&self, offset: usize) -> Origin {
        let line = self.lines.partition_point(|&start| start <= offset);
        let column = self.text[self.lines[line - 1]..offset].chars().count() + 1;
        Origin::File {
            path: Arc::clone(&self.path),
            line,
            column,
        }
    }

    fn key(&self, text: &str, origin: &Origin) -> Result<String, Error> {
        let key = self.text(text, origin)?;
        key.as_literal()
            .map(str::to_owned)
            .ok_or_else(|| Error::Syntax {
                origin: origin.clone(),
                message: "a reference works in a value, not in a key".to_owned(),
            })
    }

    fn text(&self, text: &str, origin: &Origin) -> Result<Template, Error> {
        Template::parse(text).map_err(|invalid| Error::Syntax {
            origin: origin.clone(),
            message: invalid.to_string(),
        })
    }
}
