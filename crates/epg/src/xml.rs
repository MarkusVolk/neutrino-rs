//! XML read as a stream: the files may be far larger than what should lie in memory.

use quick_xml::Reader;
use quick_xml::XmlVersion;
use quick_xml::events::{BytesStart, Event};
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result};

/// Gives UTF-8 whatever comes in: files are said to be Latin-1, or have a broken character.
struct Clean<R> {
    source: R,
    latin1: bool,
    /// Converted and not handed out yet, from `at` on.
    ready: Vec<u8>,
    at: usize,
    /// The begin of a character whose rest is still to come.
    cut: Vec<u8>,
}

impl<R: Read> Read for Clean<R> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        let ready = self.fill_buf()?;
        let length = ready.len().min(out.len());
        out[..length].copy_from_slice(&ready[..length]);
        self.consume(length);
        Ok(length)
    }
}

impl<R: Read> BufRead for Clean<R> {
    fn fill_buf(&mut self) -> Result<&[u8]> {
        while self.at == self.ready.len() {
            self.at = 0;
            self.ready.clear();
            let mut raw = std::mem::take(&mut self.cut);
            let kept = raw.len();
            raw.resize(kept + 16 * 1024, 0);
            let read = match self.source.read(&mut raw[kept..]) {
                Err(e) if e.kind() == ErrorKind::Interrupted => 0,
                Err(e) => return Err(e),
                Ok(0) => {
                    self.ready.extend(std::iter::repeat_n(b'?', kept));
                    break;
                }
                Ok(read) => read,
            };
            raw.truncate(kept + read);
            if self.latin1 {
                raw.iter().for_each(|&b| self.ready.extend(char::from(b).encode_utf8(&mut [0; 2]).as_bytes()));
                continue;
            }
            let mut rest = &raw[..];
            loop {
                match std::str::from_utf8(rest) {
                    Ok(_) => break self.ready.extend(rest),
                    Err(e) => {
                        let (valid, after) = rest.split_at(e.valid_up_to());
                        self.ready.extend(valid);
                        let Some(bad) = e.error_len() else { break self.cut = after.to_vec() };
                        self.ready.push(b'?');
                        rest = &after[bad..];
                    }
                }
            }
        }
        Ok(&self.ready[self.at..])
    }

    fn consume(&mut self, amount: usize) {
        self.at += amount;
    }
}

/// What a caller sees of a document: elements with their attributes, and the text within them.
pub enum Item<'a> {
    Open(Element<'a>),
    Text(&'a str),
    Close,
}

pub struct Element<'a> {
    start: &'a BytesStart<'a>,
    /// 1 is the root.
    pub depth: usize,
}

impl Element<'_> {
    pub fn is(&self, name: &str) -> bool {
        self.start.name().as_ref() == name
    }

    pub fn attribute(&self, name: &str) -> Option<String> {
        let found = self.start.attributes().with_checks(false).flatten().find(|a| a.key.as_ref() == name)?;
        // an unknown entity is no reason to lose the text
        let value = found.normalized_value(XmlVersion::Implicit1_0).map(|value| value.into_owned());
        Some(value.unwrap_or_else(|_| found.value.as_ref().to_owned()))
    }

    /// Hex, with or without `0x`; 0 if it is missing or none.
    pub fn hex(&self, name: &str) -> u64 {
        let value = self.attribute(name).unwrap_or_default();
        let digits = value.trim_start();
        let digits = digits.strip_prefix("0x").or(digits.strip_prefix("0X")).unwrap_or(digits);
        let end = digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len());
        u64::from_str_radix(&digits[..end], 16).unwrap_or(0)
    }

    pub fn decimal(&self, name: &str) -> i64 {
        self.attribute(name).and_then(|value| value.trim().parse().ok()).unwrap_or(0)
    }
}

/// Calls back for everything in the document, until the callback says false. What was read before an error stays read.
pub fn read(source: impl Read, mut each: impl FnMut(Item) -> bool) -> Result<()> {
    let mut source = BufReader::new(source);
    let line = source.fill_buf()?.split(|&b| b == b'\n').next().unwrap_or_default().to_ascii_uppercase();
    let latin1 = line.windows(10).any(|part| part == b"ISO-8859-1");
    let clean = Clean { source, latin1, ready: Vec::new(), at: 0, cut: Vec::new() };
    let mut reader = Reader::from_reader(clean);
    reader.config_mut().expand_empty_elements = true;
    let (mut buffer, mut depth) = (Vec::new(), 0);
    loop {
        buffer.clear();
        let event = reader.read_event_into(&mut buffer).map_err(|e| Error::new(ErrorKind::InvalidData, e))?;
        let go_on = match &event {
            Event::Start(start) => {
                depth += 1;
                each(Item::Open(Element { start, depth }))
            }
            Event::End(_) => {
                depth -= 1;
                each(Item::Close)
            }
            Event::Text(text) => each(Item::Text(&text.xml10_content())),
            Event::CData(text) => each(Item::Text(&text.xml10_content())),
            Event::GeneralRef(entity) => {
                let known = match entity.resolve_char_ref() {
                    Ok(Some(c)) => c.to_string(),
                    _ => quick_xml::escape::resolve_predefined_entity(entity).unwrap_or_default().to_owned(),
                };
                each(Item::Text(&known))
            }
            Event::Eof if depth > 0 => return Err(Error::new(ErrorKind::UnexpectedEof, "the document is cut off")),
            Event::Eof => return Ok(()),
            _ => true,
        };
        if !go_on {
            return Ok(());
        }
    }
}

pub fn escape(out: &mut String, text: &str) {
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#x0a;"),
            '\r' => out.push_str("&#x0d;"),
            '\0'..' ' | '\u{fffe}' | '\u{ffff}' => {}
            c => out.push(c),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(data: &[u8]) -> (String, bool) {
        /// One byte at a time, so that every character is cut.
        struct Slow<'a>(&'a [u8]);
        impl Read for Slow<'_> {
            fn read(&mut self, out: &mut [u8]) -> Result<usize> {
                let length = out.len().min(1);
                self.0.read(&mut out[..length])
            }
        }
        let run = |source: &mut dyn Read| {
            let mut out = String::new();
            let result = read(source, |item| {
                match item {
                    Item::Open(element) => {
                        out += &format!("<{}{}", element.depth, element.attribute("a").unwrap_or_default());
                    }
                    Item::Text(text) => out += text,
                    Item::Close => out += ">",
                }
                true
            });
            (out, result.is_ok())
        };
        let (mut whole, mut slow) = (data, Slow(data));
        let clean = Clean { source: &mut slow, latin1: false, ready: Vec::new(), at: 0, cut: Vec::new() };
        let result = run(&mut whole);
        if !data.starts_with(b"<?xml") {
            assert_eq!(run(&mut { clean }), result);
        }
        result
    }

    #[test]
    fn documents() {
        assert_eq!(
            all(b"<r a='1 &amp; &#x0a;2'>x&lt;&#65;<b/><![CDATA[<y>]]></r>"),
            ("<11 & \n2x<A<2><y>>".into(), true)
        );
        assert_eq!(all("<r>ä€😀</r>".as_bytes()), ("<1ä€😀>".into(), true));
        assert_eq!(all(b"<r>a\xffb\xe2\x82</r>"), ("<1a?b?>".into(), true));
        assert_eq!(all(b"<r a='&what;'>&what;</r>"), ("<1&what;>".into(), true));
        let latin1 = b"<?xml version=\"1.0\" encoding=\"iso-8859-15\"?><r>\xe4</r>";
        assert_eq!(all(latin1), ("<1ä>".into(), true));
    }

    #[test]
    fn broken_documents() {
        for broken in [&b"<r><b>x</r>"[..], b"<r><b>x", b"<r", b"<r>x\xe2"] {
            assert!(!all(broken).1, "{broken:?}");
        }
        assert_eq!(all(b"<r><b>x"), ("<1<2x".into(), false));
        assert_eq!(all(b""), (String::new(), true));
    }

    #[test]
    fn numbers() {
        let mut seen = Vec::new();
        read(&b"<r a='0x1F' b=' ffz' c='-5' d='x'/>"[..], |item| {
            if let Item::Open(e) = item {
                seen = vec![e.hex("a") as i64, e.hex("b") as i64, e.hex("d") as i64, e.decimal("c"), e.decimal("d")];
            }
            true
        })
        .unwrap();
        assert_eq!(seen, [31, 255, 0, -5, 0]);
    }

    #[test]
    fn written_text() {
        let mut out = String::new();
        escape(&mut out, "a<b>&\"'\n\r\u{1}ä");
        assert_eq!(out, "a&lt;b&gt;&amp;&quot;&apos;&#x0a;&#x0d;ä");
    }
}
