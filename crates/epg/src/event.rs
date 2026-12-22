//! One programme, as the program sees it and as it lies in memory.

use crate::Languages;
use nn_dvb::ChannelId;
use std::fmt;

/// Channel and event number in one, as timers and the web interface keep it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct EventId(pub u64);

impl EventId {
    pub fn new(channel: ChannelId, event: u16) -> Self {
        Self(channel.without_place() << 16 | u64::from(event))
    }

    /// Without the upper 16 bits, which say where the channel is sent.
    pub fn channel(self) -> ChannelId {
        ChannelId(self.0 >> 16)
    }

    pub fn event(self) -> u16 {
        self.0 as u16
    }
}

/// Language or country, three letters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Code([u8; 3]);

impl Code {
    pub const GERMAN: Self = Self(*b"deu");

    /// From the stream; what is no letter there has no place in a file.
    pub fn new(code: [u8; 3]) -> Self {
        Self(code.map(|b| if b.is_ascii_alphanumeric() { b } else { b'_' }))
    }

    pub fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).unwrap_or_default()
    }
}

impl From<&str> for Code {
    fn from(name: &str) -> Self {
        let mut bytes = name.bytes().chain(std::iter::repeat(b'_'));
        Self::new([(); 3].map(|()| bytes.next().unwrap_or(b'_')))
    }
}

impl fmt::Debug for Code {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Text {
    pub language: Code,
    pub title: String,
    pub text: String,
    pub extended: String,
}

/// A picture, sound or subtitle format of the programme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Component {
    pub content: u8,
    pub kind: u8,
    pub tag: u8,
    pub text: String,
}

/// An age rating as sent, by country.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rating {
    pub country: Code,
    pub rating: u8,
}

/// Another service that belongs to the programme.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Link {
    pub kind: u8,
    pub stream: u16,
    pub network: u16,
    pub service: u16,
    pub name: String,
}

impl Link {
    /// Kind of the links to other cameras or parts of the same broadcast.
    pub const OPTION: u8 = 0xb0;
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Event {
    pub id: u16,
    /// The table it came with; 0x80 is added for a saved one.
    pub table: u8,
    pub version: u8,
    /// Above 2 it is on air; only of use in the current/next table, and not kept.
    pub running: u8,
    pub start: i64,
    pub duration: u32,
    /// Genre, two nibbles; 0 is unknown.
    pub content: u8,
    pub user: u8,
    pub texts: Vec<Text>,
    pub components: Vec<Component>,
    pub ratings: Vec<Rating>,
    pub links: Vec<Link>,
}

impl Event {
    pub fn end(&self) -> i64 {
        self.start + i64::from(self.duration)
    }

    pub(crate) fn text_in(&mut self, language: Code) -> &mut Text {
        let known = self.texts.iter().position(|text| text.language == language);
        let at = known.unwrap_or_else(|| {
            self.texts.push(Text { language, title: String::new(), text: String::new(), extended: String::new() });
            self.texts.len() - 1
        });
        &mut self.texts[at]
    }

    pub fn title(&self, languages: &Languages) -> String {
        languages.title(self.texts.iter().map(|text| (text.language, text.title.as_str())))
    }

    pub fn text(&self, languages: &Languages) -> String {
        languages.text(self.texts.iter().map(|text| (text.language, text.text.as_str())))
    }

    pub fn extended(&self, languages: &Languages) -> String {
        languages.text(self.texts.iter().map(|text| (text.language, text.extended.as_str())))
    }

    /// The lowest age in years, 0 if there is none.
    pub fn age(&self) -> u8 {
        age(self.ratings.iter().copied())
    }
}

/// The countries that count in their own way go first, in the order they are sent.
fn age(ratings: impl Iterator<Item = Rating> + Clone) -> u8 {
    let common = |rating| match rating {
        0 => 0,
        1..=0x0f => rating + 3,
        _ => 18,
    };
    ratings
        .clone()
        .find_map(|Rating { country, rating }| match (country.as_str(), rating) {
            ("DEU", _) => Some(common(rating)),
            ("FRA", 0x10) | ("ITA", 1) | ("ESP", 0x10 | 0x11) => Some(0),
            ("ESP", 0x12) => Some(18),
            ("ESP", _) => Some(rating.saturating_add(1)),
            _ => None,
        })
        .or_else(|| ratings.clone().next().map(|first| common(first.rating)))
        .unwrap_or(0)
}

/// An event in memory: one small block and one allocation for everything of varying length.
#[derive(Clone, Debug)]
pub(crate) struct Packed {
    /// Seconds since 1970 fit until 2106.
    start: u32,
    pub duration: u32,
    pub id: u16,
    pub table: u8,
    pub version: u8,
    pub content: u8,
    pub user: u8,
    /// Texts, components, ratings, links: each a count of one byte and the entries, strings behind their lengths.
    data: Box<[u8]>,
}

impl Packed {
    /// None if the start lies outside of what fits.
    pub fn new(event: &Event, extended: bool) -> Option<Self> {
        let start = u32::try_from(event.start).ok()?;
        let mut out = Vec::new();
        let texts = &event.texts[..event.texts.len().min(255)];
        out.push(texts.len() as u8);
        for text in texts {
            out.extend(text.language.0);
            let parts = [text.title.as_str(), &text.text, if extended { &text.extended } else { "" }].map(cut);
            parts.iter().for_each(|part| out.extend((part.len() as u16).to_le_bytes()));
            parts.iter().for_each(|part| out.extend(part.as_bytes()));
        }
        let components = &event.components[..event.components.len().min(255)];
        out.push(components.len() as u8);
        for component in components {
            out.extend([component.content, component.kind, component.tag]);
            string(&mut out, &component.text);
        }
        let ratings = &event.ratings[..event.ratings.len().min(255)];
        out.push(ratings.len() as u8);
        for rating in ratings {
            out.extend(rating.country.0);
            out.push(rating.rating);
        }
        let links = &event.links[..event.links.len().min(255)];
        out.push(links.len() as u8);
        for link in links {
            out.push(link.kind);
            [link.stream, link.network, link.service].iter().for_each(|id| out.extend(id.to_le_bytes()));
            string(&mut out, &link.name);
        }
        let &Event { duration, id, table, version, content, user, .. } = event;
        Some(Self { start, duration, id, table, version, content, user, data: out.into() })
    }

    pub fn start(&self) -> i64 {
        self.start.into()
    }

    pub fn end(&self) -> i64 {
        self.start() + i64::from(self.duration)
    }

    /// Bytes it takes in memory.
    pub fn size(&self) -> usize {
        size_of::<Self>() + self.data.len()
    }

    /// Language, title, short and long text.
    pub fn texts(&self) -> impl Iterator<Item = (Code, [&str; 3])> + Clone {
        Reader(&self.data).texts().into_iter()
    }

    pub fn age(&self) -> u8 {
        let mut reader = Reader(&self.data);
        reader.texts();
        reader.components();
        age(reader.ratings().into_iter())
    }

    pub fn unpack(&self) -> Event {
        let mut reader = Reader(&self.data);
        let texts = reader.texts().into_iter().map(|(language, [title, text, extended])| Text {
            language,
            title: title.into(),
            text: text.into(),
            extended: extended.into(),
        });
        Event {
            id: self.id,
            table: self.table,
            version: self.version,
            running: 0,
            start: self.start(),
            duration: self.duration,
            content: self.content,
            user: self.user,
            texts: texts.collect(),
            components: reader.components(),
            ratings: reader.ratings(),
            links: reader.links(),
        }
    }
}

/// What fits behind a length of two bytes.
fn cut(text: &str) -> &str {
    &text[..text.floor_char_boundary(u16::MAX.into())]
}

fn string(out: &mut Vec<u8>, text: &str) {
    let text = cut(text);
    out.extend((text.len() as u16).to_le_bytes());
    out.extend(text.as_bytes());
}

/// Reads what `Packed::new` wrote.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn bytes<const N: usize>(&mut self) -> [u8; N] {
        let (bytes, rest) = self.0.split_first_chunk().unwrap_or((&[0; N], &[]));
        self.0 = rest;
        *bytes
    }

    fn byte(&mut self) -> u8 {
        self.bytes::<1>()[0]
    }

    fn number(&mut self) -> u16 {
        u16::from_le_bytes(self.bytes())
    }

    fn slice(&mut self, length: u16) -> &'a str {
        let (text, rest) = self.0.split_at_checked(length.into()).unwrap_or_default();
        self.0 = rest;
        std::str::from_utf8(text).unwrap_or_default()
    }

    fn string(&mut self) -> String {
        let length = self.number();
        self.slice(length).into()
    }

    fn list<T>(&mut self, mut entry: impl FnMut(&mut Self) -> T) -> Vec<T> {
        (0..self.byte()).map(|_| entry(self)).collect()
    }

    fn texts(&mut self) -> Vec<(Code, [&'a str; 3])> {
        self.list(|r| {
            let language = Code(r.bytes());
            let lengths = [r.number(), r.number(), r.number()];
            (language, lengths.map(|length| r.slice(length)))
        })
    }

    fn components(&mut self) -> Vec<Component> {
        self.list(|r| Component { content: r.byte(), kind: r.byte(), tag: r.byte(), text: r.string() })
    }

    fn ratings(&mut self) -> Vec<Rating> {
        self.list(|r| Rating { country: Code(r.bytes()), rating: r.byte() })
    }

    fn links(&mut self) -> Vec<Link> {
        self.list(|r| Link {
            kind: r.byte(),
            stream: r.number(),
            network: r.number(),
            service: r.number(),
            name: r.string(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(language: &str, title: &str, text: &str, extended: &str) -> Text {
        Text { language: language.into(), title: title.into(), text: text.into(), extended: extended.into() }
    }

    fn full() -> Event {
        Event {
            id: 7,
            table: 0x50,
            version: 3,
            running: 0,
            start: 2_000_000_000,
            duration: 3600,
            content: 0x15,
            user: 1,
            texts: vec![text("deu", "Größe", "kurz", "lang"), text("eng", "Size", "", "long")],
            components: vec![Component { content: 5, kind: 3, tag: 1, text: "HD".into() }],
            ratings: vec![Rating { country: "DEU".into(), rating: 9 }],
            links: vec![Link { kind: Link::OPTION, stream: 1, network: 2, service: 3, name: "Option".into() }],
        }
    }

    #[test]
    fn packing_keeps_everything() {
        let event = full();
        let packed = Packed::new(&event, true).unwrap();
        assert_eq!(packed.unpack(), event);
        assert_eq!((packed.age(), packed.end()), (12, 2_000_003_600));
        assert!(size_of::<Packed>() <= 32);
        let short = Packed::new(&event, false).unwrap().unpack();
        assert_eq!((short.texts[0].text.as_str(), short.texts[0].extended.as_str()), ("kurz", ""));
        assert_eq!(short.links, event.links);
    }

    #[test]
    fn packing_cuts_what_does_not_fit() {
        let huge = "ä".repeat(40_000);
        let event = Event { start: 1, texts: vec![text("deu", &huge, "x", "")], ..Event::default() };
        let texts = Packed::new(&event, true).unwrap().unpack().texts;
        assert_eq!((texts[0].title.len(), texts[0].text.as_str()), (65534, "x"));
        assert!(Packed::new(&Event { start: -1, ..Event::default() }, true).is_none());
        assert!(Packed::new(&Event { start: 1 << 33, ..Event::default() }, true).is_none());
    }

    #[test]
    fn ages() {
        let of =
            |list: &[(&str, u8)]| age(list.iter().map(|&(country, rating)| Rating { country: country.into(), rating }));
        assert_eq!((of(&[]), of(&[("DEU", 0)]), of(&[("DEU", 13)]), of(&[("DEU", 0x10)])), (0, 0, 16, 18));
        assert_eq!((of(&[("FRA", 0x10)]), of(&[("FRA", 7)]), of(&[("ITA", 1)])), (0, 10, 0));
        assert_eq!((of(&[("ESP", 0x11)]), of(&[("ESP", 0x12)]), of(&[("ESP", 6)])), (0, 18, 7));
        // a country with its own rule goes before the first one
        assert_eq!((of(&[("GBR", 9), ("DEU", 3)]), of(&[("GBR", 9), ("POL", 3)])), (6, 12));
    }

    #[test]
    fn ids_and_codes() {
        let id = EventId::new(ChannelId(0xb458_03fb_0001_283d), 0x8001);
        assert_eq!((id.0, id.channel(), id.event()), (0x03fb_0001_283d_8001, ChannelId(0x03fb_0001_283d), 0x8001));
        assert_eq!((Code::new(*b"d\"\xff").as_str(), Code::from("de").as_str()), ("d__", "de_"));
    }
}
