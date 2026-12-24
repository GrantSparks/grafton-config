//! Splits a string into literal text and references.

use std::mem;

use crate::KeyPath;

/// A string that may contain references. It always has at least one part.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Template(Vec<Part>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    Literal(String),
    Reference(KeyPath),
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "a reference is a key in braces, such as `${{server.port}}`; write `$${{` for a literal `${{`"
)]
pub struct InvalidReference;

impl Template {
    pub fn parts(&self) -> &[Part] {
        &self.0
    }

    pub fn references(&self) -> Vec<KeyPath> {
        let parts = self.0.iter();
        parts
            .filter_map(|part| match part {
                Part::Reference(target) => Some(target.clone()),
                Part::Literal(_) => None,
            })
            .collect()
    }

    /// The text, if it contains no references.
    pub fn as_literal(&self) -> Option<&str> {
        match self.parts() {
            [Part::Literal(text)] => Some(text),
            _ => None,
        }
    }

    /// The target, if the text is one whole reference.
    pub fn as_reference(&self) -> Option<&KeyPath> {
        match self.parts() {
            [Part::Reference(target)] => Some(target),
            _ => None,
        }
    }

    /// Parses `text`. In a run of `$` before a `{`, each pair stands for one literal `$`, and a `$`
    /// left over starts a reference.
    pub fn parse(text: &str) -> Result<Self, InvalidReference> {
        let mut parts = Vec::new();
        let mut literal = String::new();
        let mut rest = text;
        while let Some(brace) = rest.find("${").map(|dollar| dollar + 1) {
            let before = rest[..brace].trim_end_matches('$');
            let dollars = brace - before.len();
            literal.push_str(before);
            literal.push_str(&rest[before.len()..before.len() + dollars / 2]);
            rest = &rest[brace + 1..];
            if dollars.is_multiple_of(2) {
                literal.push('{');
                continue;
            }
            let (path, tail) = KeyPath::parse_prefix(rest).ok_or(InvalidReference)?;
            rest = tail.strip_prefix('}').ok_or(InvalidReference)?;
            if !literal.is_empty() {
                parts.push(Part::Literal(mem::take(&mut literal)));
            }
            parts.push(Part::Reference(path));
        }
        literal.push_str(rest);
        if !literal.is_empty() || parts.is_empty() {
            parts.push(Part::Literal(literal));
        }
        Ok(Self(parts))
    }
}

/// Takes the text as it is, without looking for references.
impl From<String> for Template {
    fn from(text: String) -> Self {
        Self(vec![Part::Literal(text)])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn literal(text: &str) -> Part {
        Part::Literal(text.to_owned())
    }

    fn reference(path: &str) -> Part {
        Part::Reference(KeyPath::parse(path).unwrap())
    }

    #[test]
    fn text_and_references_are_separated() {
        for (text, parts) in [
            ("", vec![literal("")]),
            ("plain $5 {x} $$", vec![literal("plain $5 {x} $$")]),
            ("${a}", vec![reference("a")]),
            ("${a}${b.c}", vec![reference("a"), reference("b.c")]),
            (
                "http://${host}:${port}/",
                vec![
                    literal("http://"),
                    reference("host"),
                    literal(":"),
                    reference("port"),
                    literal("/"),
                ],
            ),
            ("${clients.'a.b'.id}", vec![reference("clients.'a.b'.id")]),
            (
                r"C:\logs\${app}",
                vec![literal(r"C:\logs\"), reference("app")],
            ),
        ] {
            assert_eq!(Template::parse(text).unwrap().parts(), parts, "{text}");
        }
    }

    #[test]
    fn doubled_dollars_are_literal() {
        for (text, parts) in [
            ("$${a}", vec![literal("${a}")]),
            ("$$${a}", vec![literal("$"), reference("a")]),
            ("$$$${a}", vec![literal("$${a}")]),
            ("$${a} ${b}", vec![literal("${a} "), reference("b")]),
        ] {
            assert_eq!(Template::parse(text).unwrap().parts(), parts, "{text}");
        }
    }

    #[test]
    fn malformed_references_are_rejected() {
        for text in ["${", "${}", "${a", "${ a }", "${a b}", "${a${b}}", "${a.}"] {
            assert!(Template::parse(text).is_err(), "{text}");
        }
    }
}
