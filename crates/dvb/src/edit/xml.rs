//! An XML file as it is, so that what is not known survives a change. Written in the layout of the old program.

use crate::lists::{decode, without_comments};
use crate::{Error, Result};
use roxmltree::{Document, Node, ParsingOptions};
use std::fmt::Write;
use std::io::ErrorKind;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Element {
    pub name: String,
    /// In the order of the file.
    attributes: Vec<(String, String)>,
    pub children: Vec<Item>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Element(Element),
    Comment(String),
    Text(String),
}

impl Element {
    pub fn new(name: &str) -> Self {
        Self { name: name.to_owned(), ..Default::default() }
    }

    pub fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_str())
    }

    /// None takes it away. A known one keeps its place.
    pub fn set(&mut self, name: &str, value: Option<&str>) {
        match (self.attributes.iter().position(|(known, _)| known == name), value) {
            (Some(at), Some(value)) => value.clone_into(&mut self.attributes[at].1),
            (Some(at), None) => drop(self.attributes.remove(at)),
            (None, Some(value)) => self.attributes.push((name.to_owned(), value.to_owned())),
            (None, None) => {}
        }
    }

    pub fn set_flag(&mut self, name: &str, on: bool) {
        self.set(name, on.then_some("1"));
    }

    pub fn elements(&self) -> impl Iterator<Item = &Self> {
        self.children.iter().filter_map(|item| if let Item::Element(element) = item { Some(element) } else { None })
    }

    pub fn elements_mut(&mut self) -> impl Iterator<Item = &mut Self> {
        self.children.iter_mut().filter_map(|item| if let Item::Element(element) = item { Some(element) } else { None })
    }

    fn of(node: Node) -> Self {
        let children = node.children().filter_map(|child| {
            if child.is_element() {
                Some(Item::Element(Self::of(child)))
            } else if child.is_comment() {
                child.text().map(|text| Item::Comment(text.to_owned()))
            } else {
                let text = child.text().map(str::trim).filter(|text| !text.is_empty() && child.is_text());
                text.map(|text| Item::Text(text.to_owned()))
            }
        });
        Self {
            name: node.tag_name().name().to_owned(),
            attributes: node.attributes().map(|a| (a.name().to_owned(), a.value().to_owned())).collect(),
            children: children.collect(),
        }
    }

    fn write(&self, depth: usize, text: &mut String) {
        let indent = "\t".repeat(depth);
        let _ = write!(text, "{indent}<{}", self.name);
        for (name, value) in &self.attributes {
            let _ = write!(text, " {name}=\"{}\"", escape(value));
        }
        // the old program closes only these at once
        if self.children.is_empty() && self.name == "S" {
            text.push_str("/>\n");
            return;
        }
        text.push_str(">\n");
        for child in &self.children {
            match child {
                Item::Element(element) => element.write(depth + 1, text),
                Item::Comment(comment) => {
                    let _ = writeln!(text, "{indent}\t<!--{comment}-->");
                }
                Item::Text(words) => {
                    let _ = writeln!(text, "{indent}\t{}", escape(words));
                }
            }
        }
        let _ = writeln!(text, "{indent}</{}>", self.name);
    }
}

fn escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '&' => escaped.push_str("&amp;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&apos;"),
            // control characters would make the whole file unreadable
            '\0'..' ' => {}
            c => escaped.push(c),
        }
    }
    escaped
}

/// None without a file. One that cannot be read is an error, so that nobody writes over it.
pub fn load(path: &Path) -> Result<Option<Element>> {
    let text = match std::fs::read(path) {
        Ok(bytes) => decode(bytes),
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(Error::io(path, e)),
    };
    let parse = |text: &str| {
        let options = ParsingOptions { allow_dtd: true, ..Default::default() };
        Document::parse_with_options(text, options).map(|document| Element::of(document.root_element()))
    };
    // comments the old program takes and the parser does not are lost
    let parsed = parse(&text).or_else(|_| parse(&without_comments(&text)));
    parsed.map(Some).map_err(|source| Error::Xml { path: path.to_owned(), source })
}

/// Leaves a file alone that has the same content already.
pub fn save(path: &Path, root: &Element) -> Result<()> {
    let mut text = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    root.write(0, &mut text);
    if std::fs::read(path).is_ok_and(|old| old == text.as_bytes()) {
        return Ok(());
    }
    nn_config::write(path, text.as_bytes(), 0o644).map_err(|e| Error::io(path, e))
}

/// The root of the channel files.
pub fn zapit() -> Element {
    let mut root = Element::new("zapit");
    root.set("api", Some("4"));
    root
}
