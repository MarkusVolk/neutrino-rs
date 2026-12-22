//! The three forms of the old answers. Every value is a text in all of them.

use crate::http::{Response, plain};
use std::fmt::Write;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Plain,
    Json,
    Xml,
}

/// Puts an answer together. The texts of `pair` and its like end with a line end.
#[derive(Clone, Copy, Debug, Default)]
pub struct Out {
    pub format: Format,
    /// Plain values come without their names.
    pub bare: bool,
}

/// A name may carry attributes, which its end does not have.
fn tag(name: &str, content: &str) -> String {
    format!("<{name}>{content}</{}>", name.split(' ').next().unwrap_or_default())
}

fn escaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\0'..' ' => {
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            _ => out.push(c),
        }
    }
    out
}

pub fn xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\0'..' ' => {}
            _ => out.push(c),
        }
    }
    out
}

impl Out {
    fn is_json(self) -> bool {
        self.format == Format::Json
    }

    /// `next` says that something follows; it only counts in JSON.
    pub fn pair(self, name: &str, value: impl AsRef<str>, next: bool) -> String {
        let value = value.as_ref();
        let mut out = match self.format {
            Format::Xml => tag(name, value),
            Format::Json => format!("\"{name}\": \"{}\"{}", escaped(value), if next { "," } else { "" }),
            Format::Plain if self.bare => value.into(),
            Format::Plain => format!("{name}={value}"),
        };
        out.push('\n');
        out
    }

    fn block(self, name: &str, content: String, [open, close]: [&str; 2], next: bool) -> String {
        match self.format {
            Format::Xml => tag(name, &format!("\n{content}")) + "\n",
            Format::Json => format!("{open}{content}{close}{}\n", if next { "," } else { "" }),
            Format::Plain => content,
        }
    }

    pub fn array(self, name: &str, content: String, next: bool) -> String {
        self.block(name, content, [&format!("\"{name}\": ["), "]"], next)
    }

    pub fn object(self, name: &str, content: String, next: bool) -> String {
        self.block(name, content, [&format!("\"{name}\": {{"), "}"], next)
    }

    /// One of an array.
    pub fn item(self, name: &str, content: String, next: bool) -> String {
        self.block(name, content, ["{", "}"], next)
    }

    /// All of an array, with what goes between them.
    pub fn items(self, name: &str, contents: impl IntoIterator<Item = String>) -> String {
        let items: Vec<String> = contents.into_iter().map(|content| self.item(name, content, false)).collect();
        items.join(self.next())
    }

    /// The same with the comma right behind each, as some of the old answers have it.
    pub fn list(self, name: &str, contents: impl IntoIterator<Item = String>) -> String {
        let mut contents = contents.into_iter().peekable();
        let mut list = String::new();
        while let Some(content) = contents.next() {
            list += &self.item(name, content, contents.peek().is_some());
        }
        list
    }

    /// A text of others, for `pair`, which protects it in JSON.
    pub fn value(self, text: &str) -> String {
        match self.format {
            Format::Xml if text.contains("]]>") => xml(text),
            Format::Xml => format!("<![CDATA[{text}]]>"),
            _ => text.into(),
        }
    }

    pub fn next(self) -> &'static str {
        if self.is_json() { "," } else { "" }
    }

    pub fn page(self, text: impl Into<String>) -> Response {
        let kind = if self.format == Format::Xml { "text/xml" } else { "text/plain" };
        plain(200, &format!("{kind}; charset=UTF-8")).body(text.into())
    }

    pub fn result(self, content: String) -> Response {
        self.page(match self.format {
            Format::Json => format!("{{\"success\": \"true\", \"data\":{{{content}}}}}\n"),
            _ => content + "\n",
        })
    }

    pub fn ok(self) -> Response {
        self.page(match self.format {
            Format::Plain => "ok",
            Format::Json => "{\"success\": \"true\"}",
            Format::Xml => "<success>true</success>",
        })
    }

    pub fn error(self, text: &str) -> Response {
        self.page(match (self.format, text) {
            (Format::Plain, "") => "error".into(),
            (Format::Plain, _) => format!("error={text}"),
            (Format::Json, "") => "{\"success\": \"false\"}".into(),
            (Format::Json, _) => format!("{{\"success\": \"false\", \"error\":{{\"msg\": \"{}\"}}}}", escaped(text)),
            (Format::Xml, "") => "<success>false</success>".into(),
            (Format::Xml, _) => format!("<success>false<error>{}</error></success>", xml(text)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Out; 4] = [
        Out { format: Format::Plain, bare: false },
        Out { format: Format::Plain, bare: true },
        Out { format: Format::Json, bare: false },
        Out { format: Format::Xml, bare: false },
    ];

    #[test]
    fn values() {
        let text = ALL.map(|out| out.pair("a b=\"c\"", out.value("x\"&\n\u{1}ä"), true));
        assert_eq!(text[0], "a b=\"c\"=x\"&\n\u{1}ä\n");
        assert_eq!(text[1], "x\"&\n\u{1}ä\n");
        assert_eq!(text[2], "\"a b=\"c\"\": \"x\\\"&\\n\\u0001ä\",\n");
        assert_eq!(text[3], "<a b=\"c\"><![CDATA[x\"&\n\u{1}ä]]></a>\n");
        // what would end the section is written with entities
        assert_eq!(ALL[3].value("a]]>\u{1}'"), "a]]&gt;&apos;");
    }

    #[test]
    fn blocks() {
        let text = ALL.map(|out| out.result(out.array("l", out.items("i", ["1".into(), "2".into()]), false)));
        assert_eq!((text[0].text(), text[1].text()), ("12\n", "12\n"));
        assert_eq!(text[2].text(), "{\"success\": \"true\", \"data\":{\"l\": [{1}\n,{2}\n]\n}}\n");
        assert_eq!(text[3].text(), "<l>\n<i>\n1</i>\n<i>\n2</i>\n</l>\n\n");
        assert_eq!(text[3].header("Content-Type"), Some("text/xml; charset=UTF-8"));
        assert_eq!(ALL[2].object("o", "1".into(), true), "\"o\": {1},\n");
    }

    #[test]
    fn outcomes() {
        assert_eq!(
            ALL.map(|out| out.ok().text().to_owned())[1..],
            ["ok", "{\"success\": \"true\"}", "<success>true</success>"]
        );
        assert_eq!(
            ALL.map(|out| out.error("<\"").text().to_owned())[1..],
            [
                "error=<\"",
                "{\"success\": \"false\", \"error\":{\"msg\": \"<\\\"\"}}",
                "<success>false<error>&lt;&quot;</error></success>"
            ]
        );
        assert_eq!(ALL.map(|out| out.error("").text().len()), [5, 5, 20, 24]);
    }
}
