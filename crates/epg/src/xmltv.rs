//! Guides in the XMLTV format, plain or packed with gzip or xz.

use crate::event::Text;
use crate::saved::Loading;
use crate::xml::{self, Item};
use crate::{Code, Event, Shared};
use flate2::bufread::MultiGzDecoder;
use nn_dvb::{Cancel, ChannelId};
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Error, ErrorKind, Read, Result};
use std::path::{Path, PathBuf};
use xz4rust::XzDecoder;

/// As if it came from the schedule of the channel itself: the newer of the two wins.
const TABLE: u8 = 0x50;
/// Programmes taken into the store at once.
const BATCH: usize = 200;
/// What the highest level of xz needs.
const XZ_WINDOW: usize = 64 << 20;

/// Which channel of the box a name in the guide stands for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    channels: HashMap<String, ChannelId>,
    /// Channels with a name that an earlier one has: they show the guide of that one.
    pub same: HashMap<ChannelId, ChannelId>,
}

impl Names {
    /// From the name and the guide id of each channel, in the order of the channel lists.
    pub fn new(channels: impl IntoIterator<Item = (String, ChannelId)>) -> Self {
        let mut names = Self::default();
        for (name, channel) in channels {
            let first = *names.channels.entry(name).or_insert(channel);
            if first != channel {
                names.same.insert(channel, first);
            }
        }
        names
    }
}

/// Reads the programmes that are not over; how many were taken. What was read before an error stays.
pub fn import(path: &Path, names: &Names, store: &Shared, now: i64, cancel: &Cancel) -> Result<usize> {
    let _loading = Loading::new(store);
    let mut batch = Vec::new();
    let mut count = 0;
    let mut flush = |batch: &mut Vec<(ChannelId, Event)>| {
        let mut store = store.write();
        count += batch.drain(..).filter(|(channel, event)| store.add_event(*channel, event, now)).count();
    };
    let mut programme = None;
    let result = xml::read(unpack(path)?, |item| {
        match item {
            Item::Open(element) if element.depth == 2 => {
                programme = element.is("programme").then(|| Programme::new(&element, names, now)).flatten();
            }
            Item::Open(element) => {
                if let Some(programme) = &mut programme {
                    let parts = [("title", Part::Title), ("sub-title", Part::Text), ("desc", Part::Extended)];
                    let part = parts.iter().find(|(name, _)| element.depth == 3 && element.is(name));
                    programme.depth = element.depth;
                    programme.part = part.map(|(_, part)| *part).or(programme.part);
                }
            }
            Item::Text(text) => {
                if let Some(programme) = programme.as_mut().filter(|p| p.depth == 3 && p.part.is_some()) {
                    programme.content.push_str(text);
                }
            }
            Item::Close => {
                let Some(open) = &mut programme else { return true };
                open.depth -= 1;
                if open.depth == 2 {
                    open.finish_part();
                } else if open.depth == 1 {
                    batch.extend(programme.take().map(|done| (done.channel, done.event())));
                    if batch.len() >= BATCH {
                        flush(&mut batch);
                        return !cancel.is_cancelled();
                    }
                }
            }
        }
        true
    });
    flush(&mut batch);
    result.map(|()| count)
}

#[derive(Clone, Copy)]
enum Part {
    Title,
    Text,
    Extended,
}

struct Programme {
    channel: ChannelId,
    start: i64,
    duration: u32,
    text: Text,
    depth: usize,
    part: Option<Part>,
    content: String,
}

impl Programme {
    fn new(element: &xml::Element, names: &Names, now: i64) -> Option<Self> {
        let channel = *names.channels.get(&element.attribute("channel")?)?;
        let start = time(&element.attribute("start")?)?;
        let stop = time(&element.attribute("stop")?)?;
        // also none that ends before it starts
        let duration = u32::try_from(stop - start).ok().filter(|_| stop > now)?;
        // the format has a language, but the old program knows only this one here
        let text = Text { language: Code::GERMAN, title: String::new(), text: String::new(), extended: String::new() };
        Some(Self { channel, start, duration, text, depth: 2, part: None, content: String::new() })
    }

    fn finish_part(&mut self) {
        let content = std::mem::take(&mut self.content);
        let content = content.trim();
        let part = self.part.take();
        if content.is_empty() {
            return;
        }
        match part {
            Some(Part::Title) => self.text.title = content.replace(['\n', '\t'], " "),
            Some(Part::Text) => self.text.text = content.replace("\\n", "\n"),
            Some(Part::Extended) => {
                if !self.text.extended.is_empty() {
                    self.text.extended.push('\n');
                }
                self.text.extended.push_str(&content.replace("\\n", "\n"));
            }
            None => {}
        }
    }

    fn event(self) -> Event {
        // the minute of the start: the same number at each reading, and unique for three weeks
        let id = 0x8000 | (self.start / 60) as u16 & 0x7fff;
        let Self { start, duration, text, .. } = self;
        Event { id, table: TABLE, start, duration, texts: vec![text], ..Event::default() }
    }
}

/// `YYYYMMDDhhmmss`, and perhaps the offset to UTC as `+hhmm`.
fn time(text: &str) -> Option<i64> {
    let text = text.trim();
    let (digits, zone) = text.split_at_checked(14)?;
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let number = |range: std::ops::Range<usize>| digits[range].parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(4..6)?, number(6..8)?);
    let (hour, minute, second) = (number(8..10)?, number(10..12)?, number(12..14)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 60 {
        return None;
    }
    // days since 1970, with years that begin in March
    let (year, month) = if month > 2 { (year, month - 3) } else { (year - 1, month + 9) };
    let days = year * 365 + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    let days = days + (month * 153 + 2) / 5 + day - 1 - 719_468;
    let zone = zone.trim_start();
    let offset = match zone.split_at_checked(1) {
        Some((sign @ ("+" | "-"), hhmm)) if hhmm.len() >= 4 && hhmm.is_ascii() => {
            let seconds = hhmm[..2].parse::<i64>().ok()? * 3600 + hhmm[2..4].parse::<i64>().ok()? * 60;
            if sign == "-" { -seconds } else { seconds }
        }
        _ => 0,
    };
    Some(days * 86400 + hour * 3600 + minute * 60 + second - offset)
}

/// Goes by the first bytes, as the name of a download says little.
fn unpack(path: &Path) -> Result<Box<dyn Read>> {
    let mut file = BufReader::new(File::open(path)?);
    let head = file.fill_buf()?;
    if head.starts_with(&[0x1f, 0x8b]) {
        return Ok(Box::new(MultiGzDecoder::new(file)));
    }
    if head.starts_with(b"\xfd7zXZ\0") {
        let decoder = XzDecoder::in_heap_with_alloc_dict_size(0, XZ_WINDOW);
        return Ok(Box::new(Xz { file, decoder, started: true }));
    }
    Ok(Box::new(file))
}

/// Several packed files in a row are one, as xz itself has it.
struct Xz<R> {
    file: R,
    decoder: Box<XzDecoder<'static>>,
    /// Within a packed file, not behind one.
    started: bool,
}

impl<R: BufRead> Read for Xz<R> {
    fn read(&mut self, out: &mut [u8]) -> Result<usize> {
        while !out.is_empty() {
            let data = self.file.fill_buf()?;
            if data.is_empty() {
                return if self.started { Err(ErrorKind::UnexpectedEof.into()) } else { Ok(0) };
            }
            if !self.started {
                // they are padded with zeros
                let padding = data.iter().take_while(|&&byte| byte == 0).count();
                if padding > 0 {
                    self.file.consume(padding);
                    continue;
                }
                self.decoder.reset();
                self.started = true;
            }
            let step = self.decoder.decode(data, out).map_err(|e| Error::new(ErrorKind::InvalidData, e))?;
            self.file.consume(step.input_consumed());
            self.started = !step.is_end_of_stream();
            if step.output_produced() > 0 {
                return Ok(step.output_produced());
            }
            if !step.made_progress() && self.started {
                return Err(ErrorKind::InvalidData.into());
            }
        }
        Ok(0)
    }
}

/// Keeps the downloads, so that the guide is there before the network is. Whoever builds the box decides with the
/// directory whether there is room for it.
#[derive(Clone, Debug)]
pub struct Cache(PathBuf);

impl Cache {
    /// None if the directory is missing or cannot be written to.
    pub fn open(dir: &Path) -> Option<Self> {
        use rustix::fs::{Access, access};
        (dir.is_dir() && access(dir, Access::WRITE_OK).is_ok()).then(|| Self(dir.into()))
    }

    /// Where the download of an address is kept, whether it is there or not.
    pub fn path(&self, url: &str) -> PathBuf {
        // FNV-1a
        let hash = url
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |hash, byte| (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3));
        let kind = url.split('?').next().unwrap_or("").rsplit_once('.').map_or("", |(_, kind)| kind);
        let plain = (1..=8).contains(&kind.len()) && kind.bytes().all(|b| b.is_ascii_alphanumeric());
        self.0.join(format!("{hash:016x}.{}", if plain { kind } else { "data" }))
    }

    /// Keeps a new download that is not in a file.
    pub fn keep(&self, url: &str, data: &[u8]) -> Result<()> {
        let kept = self.path(url);
        let side = kept.with_added_extension("new");
        let write = || {
            let mut file = File::create(&side)?;
            std::io::Write::write_all(&mut file, data)?;
            file.sync_all()?;
            fs::rename(&side, &kept)
        };
        write().inspect_err(|_| drop(fs::remove_file(&side)))
    }

    /// Keeps a new download. False if it is the same as before and need not be read again.
    pub fn update(&self, url: &str, file: &Path) -> Result<bool> {
        let kept = self.path(url);
        if fs::metadata(file)?.len() == 0 {
            return Err(Error::new(ErrorKind::InvalidData, "empty download"));
        }
        if same(file, &kept).unwrap_or(false) {
            return Ok(false);
        }
        let side = kept.with_added_extension("new");
        let copied = fs::copy(file, &side).and_then(|_| File::open(&side)?.sync_all());
        if let Err(e) = copied.and_then(|()| fs::rename(&side, &kept)) {
            // no room is no reason not to read the new one
            eprintln!("{}: {e}", kept.display());
            let _ = fs::remove_file(&side);
        }
        Ok(true)
    }
}

fn same(a: &Path, b: &Path) -> Result<bool> {
    let (mut a, mut b) = (BufReader::new(File::open(a)?), BufReader::new(File::open(b)?));
    if a.get_ref().metadata()?.len() != b.get_ref().metadata()?.len() {
        return Ok(false);
    }
    loop {
        let (left, right) = (a.fill_buf()?, b.fill_buf()?);
        let length = left.len().min(right.len());
        if length == 0 {
            return Ok(left.len() == right.len());
        }
        if left[..length] != right[..length] {
            return Ok(false);
        }
        a.consume(length);
        b.consume(length);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::tests::dir;
    use crate::{EventId, Filter, Limits, Store, shared};

    const DATA: &str = "../../tests/data/files/epg";
    const NOW: i64 = 1_900_000_000;
    const ONE: ChannelId = ChannelId(0x03f0_0001_283d);
    const TWO: ChannelId = ChannelId(0x03f0_0001_283e);

    fn names() -> Names {
        Names::new([("one.example".into(), ONE), ("two.example".into(), TWO)])
    }

    fn read(path: &Path) -> (Vec<Event>, Result<usize>) {
        let store = shared(Store::new(Limits::default(), Filter::default()));
        let result = import(path, &names(), &store, NOW, &Cancel::new().unwrap());
        assert!(!store.read().is_loading());
        let events = store.read().events(ONE).collect();
        (events, result)
    }

    #[test]
    fn times() {
        assert_eq!(time("20330518033320 +0000"), Some(2_000_000_000));
        assert_eq!((time("20330518033320"), time("20330518053320 +0200")), (Some(2_000_000_000), Some(2_000_000_000)));
        assert_eq!(time("20330518003320 -0300"), Some(2_000_000_000));
        assert_eq!((time("19700101000000"), time("20000229000000")), (Some(0), Some(951_782_400)));
        for bad in ["", "203305180333", "2033051803332x", "20331318033320", "äääääääääääääää"] {
            assert_eq!(time(bad), None, "{bad}");
        }
    }

    #[test]
    fn plain_and_packed_guides() {
        let (events, result) = read(&Path::new(DATA).join("xmltv.xml"));
        assert_eq!((events.len(), result.unwrap()), (2, 2));
        let text = &events[0].texts[0];
        assert_eq!((events[0].start, events[0].duration, events[0].table), (2_000_000_000 - 7200, 3600, 0x50));
        assert_eq!((text.language, text.title.as_str()), (Code::GERMAN, "Titel"));
        assert_eq!((text.text.as_str(), text.extended.as_str()), ("Unter", "Eins\nZwei"));
        assert_eq!((events[1].start, events[1].texts[0].title.as_str()), (2_000_000_000, "UTC"));
        assert!(events.iter().all(|event| event.id >= 0x8000) && events[0].id != events[1].id);
        assert_eq!(read(&Path::new(DATA).join("xmltv.xml.gz")).0, events);

        let dir = dir("xmltv");
        // two streams in a row, made with xz
        fs::write(dir.join("guide"), XZ).unwrap();
        let (packed, result) = read(&dir.join("guide"));
        assert_eq!((packed.len(), result.unwrap()), (1, 1));
        assert_eq!(packed[0].texts[0].title, "A & B");
        fs::write(dir.join("cut"), &XZ[..XZ.len() - 60]).unwrap();
        assert!(read(&dir.join("cut")).1.is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    /// `<tv><programme start="20330518033320 +0000" stop="20330518043320 +0000" channel="one.example">` and
    /// `<title>A &amp; B</title></programme></tv>`
    const XZ: &[u8] = include_bytes!("../../../tests/data/files/epg/xmltv-two-streams.xz");

    #[test]
    fn broken_guides_give_what_they_have() {
        let dir = dir("xmltv-broken");
        let whole = fs::read_to_string(Path::new(DATA).join("xmltv.xml")).unwrap();
        let path = dir.join("cut.xml");
        fs::write(&path, &whole[..whole.find("Past").unwrap()]).unwrap();
        let (events, result) = read(&path);
        assert!(events.len() == 2 && result.is_err());
        assert!(read(&dir.join("none.xml")).1.is_err());
        let backwards = "<tv><programme channel='one.example' start='20330518033320' stop='20330518023320'/></tv>";
        fs::write(&path, backwards).unwrap();
        assert_eq!(read(&path).1.unwrap(), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_second_reading_moves_programmes() {
        let dir = dir("xmltv-again");
        let store = shared(Store::new(Limits::default(), Filter::default()));
        let path = dir.join("guide.xml");
        let programme = |start: &str, stop: &str, title: &str| {
            format!(
                "<programme channel='one.example' start='203305{start}' stop='203305{stop}'><title>{title}</title></programme>"
            )
        };
        let read = |list: &[String]| {
            fs::write(&path, format!("<tv>{}</tv>", list.concat())).unwrap();
            import(&path, &names(), &store, NOW, &Cancel::new().unwrap()).unwrap();
            store.read().events(ONE).map(|event| (event.id, event.texts[0].title.clone())).collect::<Vec<_>>()
        };
        let evening = programme("18200000", "18210000", "Evening");
        let first = read(&[evening.clone(), programme("18210000", "18220000", "Late")]);
        let second = read(&[evening, programme("18210500", "18220000", "Late")]);
        assert_eq!((first.len(), second.len(), first[0].clone()), (2, 2, second[0].clone()));
        assert!(store.read().event(EventId::new(ONE, second[1].0)).is_some());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn channels_with_the_same_name() {
        let names = Names::new([("a".into(), ONE), ("b".into(), ONE), ("a".into(), TWO), ("a".into(), ONE)]);
        assert_eq!((names.channels["a"], names.channels["b"]), (ONE, ONE));
        assert_eq!(names.same, [(TWO, ONE)].into());
    }

    #[test]
    fn kept_downloads() {
        let dir = dir("xmltv-cache");
        assert!(Cache::open(&dir.join("none")).is_none());
        let cache = Cache::open(&dir).unwrap();
        // the hash of the empty string is the offset of FNV
        assert_eq!(cache.path(""), dir.join("cbf29ce484222325.data"));
        let url = "http://example.org/guide.xml.gz";
        assert_eq!(cache.path(url).extension().unwrap(), "gz");
        assert_eq!(cache.path("http://example.org/?a=.b&c").extension().unwrap(), "data");
        let file = dir.join("download");
        fs::write(&file, "one").unwrap();
        assert!(cache.update(url, &file).unwrap() && !cache.update(url, &file).unwrap());
        fs::write(&file, "two").unwrap();
        assert!(cache.update(url, &file).unwrap());
        assert_eq!(fs::read(cache.path(url)).unwrap(), b"two");
        fs::write(&file, "").unwrap();
        assert!(cache.update(url, &file).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
