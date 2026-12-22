//! The `.xml` beside a recording (docs/contracts/files.md, 3.1).
//!
//! The old program takes the attributes by their order, reads each file it finds and overwrites it as a whole. So the
//! order is fixed here, a broken file gives what can be found in it, and elements nobody knows are written back.

use rustix::fs::{FlockOperation, flock};
use std::fs::{self, File};
use std::io::{ErrorKind, Result};
use std::path::{Path, PathBuf};

/// More than that the old program does not read.
pub const MAX_BOOKMARKS: usize = 20;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioTrack {
    pub pid: u16,
    /// The number of the old program, see `streams::audio_type`.
    pub kind: u32,
    pub selected: bool,
    pub name: String,
}

/// A mark of the viewer, or something to jump over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmark {
    /// Seconds from the start of the file, never 0.
    pub position: u32,
    /// Seconds: 0 is a plain mark, more jumps ahead (a break), less jumps back (a loop).
    pub jump: i32,
    pub name: String,
}

/// What is known about a recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MovieInfo {
    pub channel_name: String,
    pub title: String,
    pub channel: u64,
    pub subtitle: String,
    /// May be empty: `text` then falls back to the second title.
    pub description: String,
    pub event: u64,
    /// 1 television, 2 radio, 0 unknown.
    pub mode: u32,
    pub video_pid: u16,
    /// The number of the old program, see `streams::video_type`.
    pub video_type: u32,
    pub audio: Vec<AudioTrack>,
    pub teletext_pid: u16,
    /// The content byte of the guide.
    pub genre: u32,
    pub genre_minor: u32,
    pub series: String,
    pub minutes: u32,
    pub country: String,
    pub year: u32,
    /// 75 is 7.5 of 10.
    pub rating: u32,
    /// 0 to 3 stars.
    pub quality: u32,
    pub age: u32,
    /// Seconds since 1970, 0 for never.
    pub last_played: u64,
    /// Where the programme starts and ends and where the viewer stopped, in seconds; 0 is not set.
    pub start: u32,
    pub end: u32,
    pub stopped_at: u32,
    pub bookmarks: Vec<Bookmark>,
    /// Elements nobody knows, as they stand in the file: in the record, and among the marks.
    pub unknown: Vec<String>,
    pub unknown_marks: Vec<String>,
}

/// The file with the information about a movie.
pub fn xml_of(movie: &Path) -> PathBuf {
    movie.with_extension("xml")
}

impl MovieInfo {
    /// None without a file, and for an empty one, which a full disk leaves behind.
    pub fn load(movie: &Path) -> Result<Option<Self>> {
        match fs::read(xml_of(movie)) {
            Ok(bytes) if bytes.is_empty() => Ok(None),
            Ok(bytes) => Ok(Some(Self::parse(&bytes))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e),
        }
    }

    pub fn save(&self, movie: &Path) -> Result<()> {
        nn_config::write(&xml_of(movie), self.to_xml().as_bytes(), 0o644)
    }

    /// Changes what is on the disk now. The recorder, the player and the viewer all write to the same file, so none of
    /// them may write what it read a while ago. `fallback` is taken without a file.
    pub fn update(movie: &Path, fallback: impl FnOnce() -> Self, change: impl FnOnce(&mut Self)) -> Result<Self> {
        let _lock = lock(movie);
        let mut info = Self::load(movie)?.unwrap_or_else(fallback);
        let before = info.clone();
        change(&mut info);
        if info != before || !xml_of(movie).exists() {
            info.save(movie)?;
        }
        Ok(info)
    }

    /// The long text, or what comes closest.
    pub fn text(&self) -> &str {
        if self.description.is_empty() { &self.subtitle } else { &self.description }
    }

    /// False if there is no room, or at position 0, which means an empty entry in the file.
    pub fn add_bookmark(&mut self, mark: Bookmark) -> bool {
        let fits = mark.position > 0 && self.bookmarks.len() < MAX_BOOKMARKS;
        if fits {
            self.bookmarks.push(mark);
        }
        fits
    }

    /// A break that was found afterwards; not where the viewer or the guide has set a mark.
    pub fn add_break(&mut self, position: u32, seconds: u32, name: &str) -> bool {
        let end = position.saturating_add(seconds);
        let taken =
            |mark: &Bookmark| mark.position <= end && mark.position.saturating_add_signed(mark.jump.max(0)) >= position;
        if self.bookmarks.iter().any(taken) {
            return false;
        }
        let jump = i32::try_from(seconds).unwrap_or(i32::MAX);
        self.add_bookmark(Bookmark { position: position.max(1), jump, name: name.to_owned() })
    }

    pub fn clear_marks(&mut self) {
        (self.start, self.end, self.stopped_at) = (0, 0, 0);
        self.bookmarks.clear();
    }

    pub fn parse(bytes: &[u8]) -> Self {
        let text = String::from_utf8_lossy(bytes);
        let mut info = Self::default();
        let mut scanner = Scanner { text: &text, at: 0 };
        let mut in_marks = false;
        while let Some(tag) = scanner.tag() {
            match (tag.name, tag.form) {
                ("bookmark", form) => in_marks = form == Form::Open,
                (_, Form::Close) | ("neutrino" | "record" | "audiopids", _) => {}
                ("audio", _) => info.add_audio(tag.attributes),
                ("bookmarkuser", _) => info.bookmarks.extend(bookmark(tag.attributes)),
                (name, form) => {
                    let value = if form == Form::Open { scanner.text() } else { "" };
                    if !info.set(name, value)
                        && let Some(element) = scanner.element(&tag)
                    {
                        let list = if in_marks { &mut info.unknown_marks } else { &mut info.unknown };
                        list.push(element.to_owned());
                    }
                }
            }
        }
        // very old files count from 1900
        if (51..200).contains(&info.year) {
            info.year += 1900;
        }
        info
    }

    /// False for an element nobody knows.
    fn set(&mut self, name: &str, value: &str) -> bool {
        match name {
            "channelname" | "name" => self.channel_name = decode(value),
            "epgtitle" => self.title = decode(value),
            "id" => self.channel = number(value),
            "info1" => self.subtitle = decode(value),
            "info2" => self.description = decode(value),
            "epgid" => self.event = number(value),
            "mode" => self.mode = number(value),
            "videopid" => self.video_pid = number(value),
            "videotype" => self.video_type = number(value),
            "vtxtpid" => self.teletext_pid = number(value),
            "genremajor" => self.genre = number(value),
            "genreminor" => self.genre_minor = number(value),
            "seriename" => self.series = decode(value),
            "length" => self.minutes = number(value),
            "productioncountry" => self.country = decode(value),
            "productiondate" => self.year = number(value),
            "rating" => self.rating = number(value),
            // the second spelling is that of old files
            "quality" | "qualitiy" => self.quality = number(value),
            "parentallockage" => self.age = number(value),
            "dateoflastplay" => self.last_played = number(value),
            "bookmarkstart" => self.start = number(value),
            "bookmarkend" => self.end = number(value),
            "bookmarklast" => self.stopped_at = number(value),
            _ => return false,
        }
        true
    }

    fn add_audio(&mut self, attributes: &str) {
        let value = |name| attribute(attributes, name).unwrap_or_default();
        let pid = number(value("pid"));
        if !self.audio.iter().any(|track| track.pid == pid) {
            let selected = number::<u32>(value("selected")) != 0;
            self.audio.push(AudioTrack {
                pid,
                kind: number(value("audiotype")),
                selected,
                name: decode(value("name")),
            });
        }
    }

    pub fn to_xml(&self) -> String {
        let mut xml = String::from(concat!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n",
            "<neutrino commandversion=\"1\">\n\t<record command=\"record\">\n"
        ));
        // first, as the old program takes a tag by how it begins, and what comes later wins
        for element in &self.unknown {
            xml.push_str(&format!("\t\t{element}\n"));
        }
        let mut add = |name: &str, value: &str| xml.push_str(&format!("\t\t<{name}>{value}</{name}>\n"));
        add("channelname", &encode(&self.channel_name));
        add("epgtitle", &encode(&self.title));
        add("id", &self.channel.to_string());
        add("info1", &encode(&self.subtitle));
        add("info2", &encode(&self.description));
        add("epgid", &self.event.to_string());
        add("mode", &self.mode.to_string());
        add("videopid", &self.video_pid.to_string());
        add("videotype", &self.video_type.to_string());
        if !self.audio.is_empty() {
            xml.push_str("\t\t<audiopids>\n");
            for AudioTrack { pid, kind, selected, name } in &self.audio {
                let (selected, name) = (u8::from(*selected), encode(name));
                xml.push_str(&format!(
                    "\t\t\t<audio pid=\"{pid}\" audiotype=\"{kind}\" selected=\"{selected}\" name=\"{name}\"/>\n"
                ));
            }
            xml.push_str("\t\t</audiopids>\n");
        }
        let mut add = |name: &str, value: &str| xml.push_str(&format!("\t\t<{name}>{value}</{name}>\n"));
        add("vtxtpid", &self.teletext_pid.to_string());
        add("genremajor", &self.genre.to_string());
        add("genreminor", &self.genre_minor.to_string());
        add("seriename", &encode(&self.series));
        add("length", &self.minutes.to_string());
        add("productioncountry", &encode(&self.country));
        add("productiondate", &self.year.to_string());
        add("rating", &self.rating.to_string());
        add("quality", &self.quality.to_string());
        add("parentallockage", &self.age.to_string());
        add("dateoflastplay", &self.last_played.to_string());
        xml.push_str("\t\t<bookmark>\n");
        for element in &self.unknown_marks {
            xml.push_str(&format!("\t\t\t{element}\n"));
        }
        for (name, value) in
            [("bookmarkstart", self.start), ("bookmarkend", self.end), ("bookmarklast", self.stopped_at)]
        {
            xml.push_str(&format!("\t\t\t<{name}>{value}</{name}>\n"));
        }
        // the old program writes one entry at least
        let none = [Bookmark::default()];
        let marks = if self.bookmarks.is_empty() { &none[..] } else { &self.bookmarks };
        for Bookmark { position, jump, name } in marks {
            let name = encode(name);
            xml.push_str(&format!(
                "\t\t\t<bookmarkuser bookmarkuserpos=\"{position}\" bookmarkusertype=\"{jump}\" \
                 bookmarkusername=\"{name}\"/>\n"
            ));
        }
        xml.push_str("\t\t</bookmark>\n\t</record>\n</neutrino>\n");
        xml
    }
}

/// Held while the xml of a movie is changed. A lock on the directory leaves no file behind; where the file system has
/// none, it goes without.
fn lock(movie: &Path) -> Option<File> {
    let dir = File::open(movie.parent()?).ok()?;
    flock(&dir, FlockOperation::LockExclusive).ok()?;
    Some(dir)
}

/// By name, or by place where the names are in another order: the old program reads the first number as the position.
fn bookmark(attributes: &str) -> Option<Bookmark> {
    let value = |name| attribute(attributes, name).unwrap_or_default();
    let position = number(value("bookmarkuserpos"));
    let name = decode(value("bookmarkusername"));
    (position > 0).then(|| Bookmark { position, jump: number(value("bookmarkusertype")), name })
}

/// As atoi() reads it: what stands behind the digits does not matter, and without any it is 0. So is what does not fit.
fn number<T: TryFrom<i128> + Default>(text: &str) -> T {
    let text = text.trim_start();
    let digits = text.strip_prefix('-').unwrap_or(text);
    let digits = &digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())];
    let value: i128 = digits.parse().unwrap_or_default();
    T::try_from(if text.starts_with('-') { -value } else { value }).unwrap_or_default()
}

fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '&' => out.push_str("&amp;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' => out.push_str("&#x0a;"),
            // XML has no way to write the others
            c if c.is_ascii_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn decode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let entity = rest.find(';').and_then(|end| Some((entity(&rest[1..end])?, end + 1)));
        let (c, length) = entity.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[length..];
    }
    out.push_str(rest);
    // every kind of line end is one
    if out.contains('\r') { out.replace("\r\n", "\n").replace('\r', "\n") } else { out }
}

fn entity(name: &str) -> Option<char> {
    let code = match name {
        "amp" => return Some('&'),
        "lt" => return Some('<'),
        "gt" => return Some('>'),
        "quot" => return Some('"'),
        "apos" => return Some('\''),
        "nbsp" => return Some(' '),
        "euro" => return Some('€'),
        _ => name.strip_prefix('#')?,
    };
    let code = match code.strip_prefix(['x', 'X']) {
        Some(hex) => u32::from_str_radix(hex, 16),
        None => code.parse(),
    };
    code.ok().filter(|&code| code != 0).and_then(char::from_u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Open,
    Close,
    /// Closed in itself.
    Empty,
}

struct Tag<'a> {
    name: &'a str,
    attributes: &'a str,
    form: Form,
    start: usize,
}

/// Goes from tag to tag and never fails: a real XML parser gives nothing at all for a file that was cut off.
struct Scanner<'a> {
    text: &'a str,
    at: usize,
}

impl<'a> Scanner<'a> {
    fn tag(&mut self) -> Option<Tag<'a>> {
        loop {
            let start = self.at + self.text[self.at..].find('<')?;
            self.at = start + 1;
            let rest = &self.text[self.at..];
            if rest.starts_with(['!', '?']) {
                let end = if rest.starts_with("!--") { "-->" } else { ">" };
                self.at += rest.find(end)? + end.len();
                continue;
            }
            let (rest, closing) = rest.strip_prefix('/').map_or((rest, false), |rest| (rest, true));
            if !rest.starts_with(|c: char| c.is_alphabetic() || c == '_') {
                continue;
            }
            let mut quoted = false;
            let end = rest.find(|c| {
                quoted ^= c == '"';
                // a tag that was cut off ends where the next one starts
                c == '<' || c == '>' && !quoted
            });
            let end = end.unwrap_or(rest.len());
            self.at = self.text.len() - rest.len() + end;
            self.at += usize::from(rest[end..].starts_with('>'));
            let inside = &rest[..end];
            let name = &inside[..inside.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(end)];
            let form = match closing {
                true => Form::Close,
                false if inside.ends_with('/') => Form::Empty,
                false => Form::Open,
            };
            return Some(Tag { name, attributes: &inside[name.len()..], form, start });
        }
    }

    /// Up to the next tag, without going there.
    fn text(&self) -> &'a str {
        let rest = &self.text[self.at..];
        &rest[..rest.find('<').unwrap_or(rest.len())]
    }

    /// The whole element of a tag that was just read, and goes behind it. None if it has no end.
    fn element(&mut self, tag: &Tag<'a>) -> Option<&'a str> {
        let behind = self.at;
        let mut depth = u32::from(tag.form == Form::Open);
        while depth > 0 {
            match self.tag() {
                Some(next) if next.name == tag.name && next.form == Form::Open => depth += 1,
                Some(next) if next.name == tag.name && next.form == Form::Close => depth -= 1,
                Some(_) => {}
                None => {
                    self.at = behind;
                    return None;
                }
            }
        }
        Some(&self.text[tag.start..self.at])
    }
}

fn attribute<'a>(attributes: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = attributes;
    loop {
        let (key, value) = rest.split_once('=')?;
        let (_, value) = value.split_once('"')?;
        let (value, next) = value.split_once('"').unwrap_or((value, ""));
        if key.trim() == name {
            return Some(value);
        }
        rest = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dir;

    fn sample(name: &str) -> Vec<u8> {
        fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/data/files/recording").join(name)).unwrap()
    }

    #[test]
    fn a_file_of_the_old_program() {
        let info = MovieInfo::parse(&sample("full.xml"));
        assert_eq!((info.channel_name.as_str(), info.title.as_str()), ("Example <HD>", "Tom & Jerry's \"Show\""));
        assert_eq!((info.channel, info.event), (13835902053662265917, 3476778913792));
        assert_eq!((info.subtitle.as_str(), info.description.as_str()), ("Line one\nLine two – dash", ""));
        assert_eq!(info.text(), info.subtitle);
        assert_eq!((info.mode, info.video_pid, info.video_type, info.teletext_pid), (1, 5101, 1, 5104));
        let track = |pid, kind, selected, name: &str| AudioTrack { pid, kind, selected, name: name.into() };
        assert_eq!(info.audio, [track(5102, 0, false, "deutsch"), track(5106, 1, true, "AC3/5.1")]);
        assert_eq!((info.genre, info.genre_minor, info.series.as_str()), (21, 0, "Series"));
        assert_eq!((info.minutes, info.country.as_str(), info.year), (95, "DEU", 1987));
        assert_eq!((info.rating, info.quality, info.age, info.last_played), (75, 2, 12, 1700000000));
        assert_eq!((info.start, info.end, info.stopped_at), (120, 5600, 1800));
        let mark = |position, jump, name: &str| Bookmark { position, jump, name: name.into() };
        assert_eq!(info.bookmarks, [mark(1500, 420, "Break & so"), mark(3000, -30, "a/b")]);
        assert_eq!(MovieInfo::parse(info.to_xml().as_bytes()), info);
    }

    #[test]
    fn what_a_broken_file_still_has() {
        let info = MovieInfo::parse(&sample("odd.xml"));
        assert_eq!((info.channel_name.as_str(), info.title.as_str()), ("Old tag", "A &lt;b&gt; &unknown; & bare"));
        // the old program takes <idx> for <id>, and loses info2 to <info1/>
        assert_eq!((info.channel, info.subtitle.as_str(), info.description.as_str()), (0, "", "x"));
        assert_eq!((info.quality, info.minutes, info.mode, info.year), (3, 0, 12, 1999));
        assert_eq!(
            info.audio.iter().map(|a| (a.pid, a.kind, a.selected)).collect::<Vec<_>>(),
            [(1, 0, false), (2, 1, true)]
        );
        assert_eq!((info.bookmarks[0].position, info.bookmarks[0].jump), (10, 5));
        assert!(info.to_xml().contains("\t\t<idx>77</idx>\n\t\t<future>lost</future>\n"));

        let whole = sample("full.xml");
        for length in 0..whole.len() {
            MovieInfo::parse(&whole[..length]);
        }
        assert_eq!(MovieInfo::parse(&whole[..200]).channel_name, "Example <HD>");
        assert_eq!(MovieInfo::parse(&sample("crlf.xml")).subtitle, "a\nb");
        MovieInfo::parse(b"\xff<\xc3<\"</</>=<a<b/><!--<?<audio =\"\" pid=<bookmarkuser");
    }

    #[test]
    fn the_layout_the_old_program_writes() {
        let mut info = MovieInfo { title: "a\tb\u{1}\nc".into(), ..Default::default() };
        let xml = info.to_xml();
        assert!(
            xml.starts_with("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\n<neutrino commandversion=\"1\">\n\t<record")
        );
        assert!(xml.contains("\t\t<epgtitle>a\tb&#x0a;c</epgtitle>\n") && !xml.contains("audiopids"));
        let empty = "\t\t\t<bookmarkuser bookmarkuserpos=\"0\" bookmarkusertype=\"0\" bookmarkusername=\"\"/>\n";
        assert!(xml.contains(empty));
        assert!(info.add_bookmark(Bookmark { position: 7, jump: -3, name: "x".into() }));
        assert!(!info.to_xml().contains(empty));
    }

    #[test]
    fn unknown_elements_survive() {
        let text = "<neutrino><record><epgtitle>T</epgtitle><new a=\"1>\"><new>x</new><id>5</id></new><flag/>\
                    <bookmark><chapter>9</chapter></bookmark><open></record></neutrino>";
        let info = MovieInfo::parse(text.as_bytes());
        assert_eq!(info.unknown, ["<new a=\"1>\"><new>x</new><id>5</id></new>", "<flag/>"]);
        assert_eq!((info.unknown_marks.as_slice(), info.channel), (&["<chapter>9</chapter>".to_owned()][..], 0));
        assert_eq!(MovieInfo::parse(info.to_xml().as_bytes()), info);
    }

    #[test]
    fn bookmarks() {
        let mut info = MovieInfo::default();
        let mark = |position| Bookmark { position, jump: 0, name: "m".into() };
        assert!(!info.add_bookmark(mark(0)));
        assert!((1..=20).all(|i| info.add_bookmark(mark(i * 100))));
        assert!(!info.add_bookmark(mark(9999)));
        info.clear_marks();
        assert!(info.add_break(600, 300, "break") && info.add_break(0, 60, "break"));
        // it touches the first one
        assert!(!info.add_break(900, 60, "break") && !info.add_break(500, 100, "break"));
        assert_eq!(info.bookmarks[1], Bookmark { position: 1, jump: 60, name: "break".into() });
    }

    #[test]
    fn a_change_is_made_to_what_is_on_the_disk() {
        let dir = Dir::new("info");
        let movie = dir.path("a.b.ts");
        let fallback = || MovieInfo { title: "new".into(), ..Default::default() };
        MovieInfo::update(&movie, fallback, |_| {}).unwrap();
        MovieInfo::update(&movie, || unreachable!(), |info| info.stopped_at = 5).unwrap();
        let info = MovieInfo::update(&movie, || unreachable!(), |info| info.minutes = 3).unwrap();
        assert_eq!((info.title.as_str(), info.stopped_at, info.minutes), ("new", 5, 3));
        assert_eq!(MovieInfo::load(&movie).unwrap(), Some(info));
        assert_eq!(dir.names(), ["a.b.xml"]);
        fs::write(dir.path("a.b.xml"), "").unwrap();
        assert_eq!(MovieInfo::load(&movie).unwrap(), None);
        // what cannot be read is not replaced
        fs::remove_file(dir.path("a.b.xml")).unwrap();
        fs::create_dir(dir.path("a.b.xml")).unwrap();
        assert!(MovieInfo::update(&movie, fallback, |_| {}).is_err());
    }
}
