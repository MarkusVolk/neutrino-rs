//! Sections of the event information table (EN 300 468, 5.2.4).

use crate::{Code, Component, Event, Link, Rating};
use nn_dvb::ChannelId;
use nn_dvb::psi::descriptors;
use nn_dvb::text::{self, Encodings};
use nn_dvb::time::{epoch, seconds};

pub const PID: u16 = 0x12;
/// Current and next programme, of this transponder and of others.
pub const PRESENT: u8 = 0x4e;
pub const PRESENT_OTHER: u8 = 0x4f;

const LINKAGE: u8 = 0x4a;
const SHORT_EVENT: u8 = 0x4d;
const EXTENDED_EVENT: u8 = 0x4e;
const COMPONENT: u8 = 0x50;
const CONTENT: u8 = 0x54;
const PARENTAL_RATING: u8 = 0x55;

/// What says whether a section is worth reading.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Header {
    pub table: u8,
    pub service: u16,
    pub stream: u16,
    pub network: u16,
    pub version: u8,
    pub section: u8,
    pub last_section: u8,
    /// The last one of its segment: eight sections, for three hours of a schedule.
    pub segment_last: u8,
}

const HEADER: usize = 14;
const CHECKSUM: usize = 4;

impl Header {
    /// Takes a section that has been checked, as a `SectionReader` gives it.
    pub fn parse(section: &[u8]) -> Option<Self> {
        let &[table, _, _, a, b, version, number, last_section, c, d, e, f, segment_last, _] = section.first_chunk()?;
        let known = matches!(table, PRESENT..=0x6f) && section.len() >= HEADER + CHECKSUM;
        known.then_some(Self {
            table,
            service: u16::from_be_bytes([a, b]),
            stream: u16::from_be_bytes([c, d]),
            network: u16::from_be_bytes([e, f]),
            version: version >> 1 & 0x1f,
            section: number,
            last_section,
            segment_last,
        })
    }

    pub fn channel(&self) -> ChannelId {
        ChannelId::new(self.service, self.network, self.stream, 0, 0)
    }

    /// The table of one service; its sections share a version.
    pub(crate) fn subtable(&self) -> u64 {
        u64::from(self.table) << 48 | self.channel().0
    }

    pub(crate) fn key(&self) -> u64 {
        self.subtable() << 8 | u64::from(self.section)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Eit {
    pub header: Header,
    /// Those with a start and a duration.
    pub events: Vec<Event>,
}

impl Eit {
    pub fn parse(section: &[u8], encodings: &Encodings) -> Option<Self> {
        let header = Header::parse(section)?;
        let mut rest = &section[HEADER..section.len() - CHECKSUM];
        let mut events = Vec::new();
        while let Some((head, after)) = rest.split_first_chunk::<12>() {
            let &[id1, id2, s1, s2, s3, s4, s5, d1, d2, d3, high, low] = head;
            let length = usize::from(u16::from_be_bytes([high, low]) & 0xfff);
            // a cut one keeps the descriptors that are whole
            let (info, next) = after.split_at_checked(length).unwrap_or((after, &[]));
            rest = next;
            let start = epoch([s1, s2, s3, s4, s5]).unwrap_or(0);
            let duration = seconds([d1, d2, d3]).unwrap_or(0);
            if start == 0 || duration == 0 {
                continue;
            }
            let mut event = Event {
                id: u16::from_be_bytes([id1, id2]),
                table: header.table,
                version: header.version,
                running: high >> 5,
                start,
                duration,
                ..Event::default()
            };
            describe(&mut event, info, &header, encodings);
            events.push(event);
        }
        Some(Self { header, events })
    }
}

/// What a section says about the current programme of its channel, without the texts; number 0 if it names none. None for
/// a section about the next one.
pub fn current(section: &[u8]) -> Option<Event> {
    let header = Header::parse(section).filter(|header| header.table == PRESENT && header.section == 0)?;
    let mut event = Event { table: header.table, version: header.version, ..Event::default() };
    let head = section[HEADER..section.len() - CHECKSUM].first_chunk::<12>();
    if let Some(&[id1, id2, s1, s2, s3, s4, s5, d1, d2, d3, high, _]) = head {
        event.id = u16::from_be_bytes([id1, id2]);
        event.start = epoch([s1, s2, s3, s4, s5]).unwrap_or(0);
        event.duration = seconds([d1, d2, d3]).unwrap_or(0);
        event.running = high >> 5;
    }
    Some(event)
}

fn describe(event: &mut Event, info: &[u8], header: &Header, encodings: &Encodings) {
    let hint = |language: Code| encodings.hint(header.stream, header.network, language.as_str());
    let language = |a: u8, b: u8, c: u8| Code::new([a, b, c].map(|byte| byte.to_ascii_lowercase()));
    let string = |data: &[u8], code: Code| text::decode(data, hint(code));
    // long texts come in several descriptors
    let mut extended: Vec<(Code, Vec<u8>)> = Vec::new();
    for descriptor in descriptors(info) {
        match descriptor {
            (SHORT_EVENT, [a, b, c, rest @ ..]) => {
                let code = language(*a, *b, *c);
                let Some((title, rest)) = counted(rest) else { continue };
                let text = counted(rest).map_or(rest.get(1..).unwrap_or_default(), |(text, _)| text);
                let entry = event.text_in(code);
                entry.title = string(title, code).replace(['\n', '\t'], " ");
                entry.text = breaks(string(text, code));
            }
            (EXTENDED_EVENT, [_, a, b, c, rest @ ..]) => {
                let code = language(*a, *b, *c);
                // the items before the text, such as names of actors, are not used
                let Some((text, _)) = counted(rest).and_then(|(_, rest)| counted(rest)) else { continue };
                let at = extended.iter().position(|(known, _)| *known == code).unwrap_or_else(|| {
                    extended.push((code, Vec::new()));
                    extended.len() - 1
                });
                text::append(&mut extended[at].1, text, hint(code));
            }
            // the first pair is the one shown
            (CONTENT, [content, user, ..]) => (event.content, event.user) = (*content, *user),
            (COMPONENT, [content, kind, tag, a, b, c, text @ ..]) => event.components.push(Component {
                content: content & 15,
                kind: *kind,
                tag: *tag,
                text: string(text, language(*a, *b, *c)),
            }),
            (PARENTAL_RATING, data) => {
                let (entries, _) = data.as_chunks();
                let rating = |&[a, b, c, rating]: &[u8; 4]| Rating { country: Code::new([a, b, c]), rating };
                event.ratings.extend(entries.iter().map(rating));
            }
            (LINKAGE, [a, b, c, d, e, f, kind, name @ ..]) => event.links.push(Link {
                kind: *kind,
                stream: u16::from_be_bytes([*a, *b]),
                network: u16::from_be_bytes([*c, *d]),
                service: u16::from_be_bytes([*e, *f]),
                // the kinds of the standard have numbers there, no name
                name: if *kind >= 0x80 { string(name, Code::new([0; 3])) } else { String::new() },
            }),
            _ => {}
        }
    }
    for (code, bytes) in extended {
        event.text_in(code).extended = breaks(text::finish(bytes));
    }
}

/// Splits off what stands behind its length in one byte.
fn counted(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = data.split_first()?;
    rest.split_at_checked(usize::from(*length))
}

/// Some senders write the line break as two letters.
fn breaks(text: String) -> String {
    if text.contains("\\n") { text.replace("\\n", "\n") } else { text }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use nn_dvb::psi::seal;

    /// Makes a section, for all tests of this crate.
    pub fn section(header: Header, events: &[Vec<u8>]) -> Vec<u8> {
        let body = events.concat();
        let length = (HEADER - 3 + body.len() + CHECKSUM) as u16 | 0xf000;
        let mut data = vec![header.table];
        data.extend(length.to_be_bytes());
        data.extend(header.service.to_be_bytes());
        data.extend([0xc1 | header.version << 1, header.section, header.last_section]);
        data.extend(header.stream.to_be_bytes());
        data.extend(header.network.to_be_bytes());
        data.extend([header.segment_last, header.table]);
        data.extend(body);
        seal(data)
    }

    pub fn header(table: u8, service: u16) -> Header {
        Header { table, service, stream: 2, network: 1, version: 0, section: 0, last_section: 0, segment_last: 0 }
    }

    pub fn bcd(seconds: u32) -> [u8; 3] {
        [seconds / 3600, seconds / 60 % 60, seconds % 60].map(|n| (n / 10 * 16 + n % 10) as u8)
    }

    pub fn event(id: u16, start: i64, duration: u32, running: u8, info: &[u8]) -> Vec<u8> {
        let mut data = id.to_be_bytes().to_vec();
        data.extend(((start / 86400 + 40587) as u16).to_be_bytes());
        data.extend(bcd((start % 86400) as u32));
        data.extend(bcd(duration));
        data.extend((u16::from(running) << 13 | info.len() as u16).to_be_bytes());
        data.extend(info);
        data
    }

    pub fn descriptor(tag: u8, parts: &[&[u8]]) -> Vec<u8> {
        let content = parts.concat();
        [&[tag, content.len() as u8][..], &content].concat()
    }

    pub fn title(text: &str) -> Vec<u8> {
        descriptor(SHORT_EVENT, &[b"deu", &[text.len() as u8], text.as_bytes(), &[0]])
    }

    const START: i64 = 2_000_000_000;

    fn one(info: &[u8]) -> Event {
        let data = section(header(0x50, 3), &[event(7, START, 3600, 4, info)]);
        Eit::parse(&data, &Encodings::default()).unwrap().events.remove(0)
    }

    #[test]
    fn the_current_programme() {
        let of = |header, events: &[Vec<u8>]| {
            current(&section(header, events)).map(|e| (e.id, e.start, e.duration, e.running))
        };
        let now = header(PRESENT, 3);
        assert_eq!(of(now, &[event(7, START, 3600, 3, &title("A"))]), Some((7, START, 3600, 3)));
        // between two programmes
        assert_eq!(of(now, &[]), Some((0, 0, 0, 0)));
        assert_eq!(of(Header { section: 1, last_section: 1, ..now }, &[event(8, START, 60, 1, &[])]), None);
        assert_eq!(of(header(PRESENT_OTHER, 3), &[event(8, START, 60, 4, &[])]), None);
    }

    #[test]
    fn header_and_times() {
        let head = Header { version: 5, section: 8, last_section: 16, segment_last: 9, ..header(0x51, 0x283d) };
        let open = [&event(2, START, 0, 0, &[])[..7], &[0xff, 0xff, 0xff, 0, 0]].concat();
        let shifted = [&[0, 3][..], &[0xff; 5], &[0, 0x30, 0, 0, 0]].concat();
        let data = section(head, &[event(1, START, 5400, 4, &[]), open, shifted, event(4, START, 0, 0, &[])]);
        let eit = Eit::parse(&data, &Encodings::default()).unwrap();
        assert_eq!(eit.header, head);
        assert_eq!(head.channel(), ChannelId(0x0002_0001_283d));
        assert_eq!(head.key(), 0x5100_0200_0128_3d08);
        // without a start or a duration there is no programme
        assert_eq!(eit.events.len(), 1);
        let first = &eit.events[0];
        assert_eq!((first.id, first.table, first.version, first.running), (1, 0x51, 5, 4));
        assert_eq!((first.start, first.duration), (START, 5400));
        assert_eq!(Header::parse(&[0; 40]), None);
    }

    #[test]
    fn texts() {
        let info = [
            descriptor(SHORT_EVENT, &[b"DEU", &[6], b"\x15a\nb\tc", &[8], b"one\\ntwo"]),
            descriptor(EXTENDED_EVENT, &[&[0x01], b"deu", &[4, 1, b'x', 1, b'y'], &[3], b"\x15a\xc3"]),
            descriptor(EXTENDED_EVENT, &[&[0x01], b"eng", &[0], &[4], b"long"]),
            descriptor(EXTENDED_EVENT, &[&[0x11], b"deu", &[0], &[3], b"\x15\xa4b"]),
        ];
        let event = one(&info.concat());
        let texts: Vec<_> =
            event.texts.iter().map(|t| (t.language.as_str(), &t.title[..], &t.text[..], &t.extended[..])).collect();
        assert_eq!(texts, [("deu", "a b c", "one\ntwo", "aäb"), ("eng", "", "", "long")]);
    }

    #[test]
    fn other_descriptors() {
        let info = [
            descriptor(CONTENT, &[&[0x15, 0x01, 0x20, 0x02]]),
            descriptor(COMPONENT, &[&[0xf5, 0x0b, 0x01], b"deu", b"HD"]),
            descriptor(PARENTAL_RATING, &[b"DEU\x09FRA\x05", b"cut"]),
            descriptor(LINKAGE, &[&[0, 2, 0, 1, 0, 4, Link::OPTION], b"Other"]),
            descriptor(LINKAGE, &[&[0, 2, 0, 1, 0, 5, 0x04, 1, 2]]),
            descriptor(0x69, &[&[1, 2, 3]]),
        ];
        let event = one(&info.concat());
        assert_eq!((event.content, event.user, event.age()), (0x15, 1, 12));
        assert_eq!(event.components, [Component { content: 5, kind: 11, tag: 1, text: "HD".into() }]);
        assert_eq!(event.ratings.len(), 2);
        let links: Vec<_> = event.links.iter().map(|link| (link.kind, link.service, link.name.as_str())).collect();
        assert_eq!(links, [(0xb0, 4, "Other"), (4, 5, "")]);
    }

    #[test]
    fn cut_sections_do_not_panic() {
        let info = [title("a title"), descriptor(EXTENDED_EVENT, &[&[0], b"deu", &[0], &[4], b"text"])].concat();
        let data = section(header(0x4e, 1), &[event(1, START, 60, 0, &info), event(2, START, 60, 0, &info)]);
        for length in 0..data.len() {
            let _ = Eit::parse(&data[..length], &Encodings::default());
        }
        for at in 0..data.len() {
            let mut damaged = data.clone();
            damaged[at] = 0xff;
            let _ = Eit::parse(&damaged, &Encodings::default());
        }
        // a text longer than its descriptor is taken as far as it goes
        let short = one(&descriptor(SHORT_EVENT, &[b"deu", &[1], b"a", &[9], b"bc"]));
        assert_eq!((short.texts[0].title.as_str(), short.texts[0].text.as_str()), ("a", "bc"));
    }
}
