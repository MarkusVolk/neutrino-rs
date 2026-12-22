//! The guide on disk: `index.xml` and one file for each channel, in the format of the old program.

use crate::event::Text;
use crate::xml::{self, Element, Item, escape};
use crate::{Code, Component, Event, Link, Rating, Shared};
use nn_dvb::{Cancel, ChannelId};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};

/// Set for a saved programme, so that what comes over the air goes before it.
const SAVED: u8 = 0x80;

const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!-- programme guide, written by Neutrino -->\n";

/// Keeps `Store::is_loading` true.
pub(crate) struct Loading<'a>(&'a Shared);

impl<'a> Loading<'a> {
    pub fn new(store: &'a Shared) -> Self {
        store.write().loading += 1;
        Self(store)
    }
}

impl Drop for Loading<'_> {
    fn drop(&mut self) {
        self.0.write().loading -= 1;
    }
}

/// Reads the guide of a directory; how many programmes were taken. Broken files are skipped. Stops on `cancel`.
pub fn load(dir: &Path, store: &Shared, now: i64, cancel: &Cancel) -> usize {
    let _loading = Loading::new(store);
    let mut count = 0;
    for file in files(dir) {
        if cancel.is_cancelled() {
            break;
        }
        match read(&dir.join(&file)) {
            Ok(events) => {
                let mut store = store.write();
                let oldest = now - store.limits().old;
                let wanted = events.iter().filter(|(_, event)| event.end() >= oldest);
                count += wanted.filter(|(channel, event)| store.add_event(*channel, event, now)).count();
            }
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => eprintln!("{}: {e}", dir.join(&file).display()),
        }
    }
    count
}

/// The files of the index, or without one all that look like it.
fn files(dir: &Path) -> Vec<PathBuf> {
    if let Ok(names) = index(dir) {
        return names.into_iter().map(PathBuf::from).collect();
    }
    let entries = fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| PathBuf::from(entry.file_name()));
    let mut files: Vec<PathBuf> = entries.filter(|name| name.to_string_lossy().ends_with("xml")).collect();
    files.sort();
    files
}

fn index(dir: &Path) -> Result<BTreeSet<String>> {
    let mut names = BTreeSet::new();
    xml::read(File::open(dir.join("index.xml"))?, |item| {
        if let Item::Open(element) = item {
            // nothing outside of the directory is touched
            names.extend(element.attribute("name").filter(|name| !name.contains('/')));
        }
        true
    })?;
    Ok(names)
}

fn read(path: &Path) -> Result<Vec<(ChannelId, Event)>> {
    let mut events: Vec<(ChannelId, Event)> = Vec::new();
    let mut channel = None;
    xml::read(File::open(path)?, |item| {
        if let Item::Open(element) = item {
            match (element.depth, channel) {
                (2, _) => {
                    let ids = ["service_id", "original_network_id", "transport_stream_id"];
                    let [service, network, stream] = ids.map(|name| element.hex(name) as u16);
                    let whole = service != 0 && network != 0 && stream != 0;
                    channel = whole.then(|| ChannelId::new(service, network, stream, 0, 0));
                }
                (3, Some(channel)) => {
                    let table = match element.hex("tid") as u8 {
                        0 => 0xff,
                        table => table | SAVED,
                    };
                    events.push((channel, Event { id: element.hex("id") as u16, table, ..Event::default() }));
                }
                (4, Some(_)) => {
                    if let Some((_, event)) = events.last_mut() {
                        detail(event, &element);
                    }
                }
                _ => {}
            }
        }
        true
    })?;
    Ok(events)
}

fn detail(event: &mut Event, element: &Element) {
    let string = |name| element.attribute(name).unwrap_or_default();
    let language = || element.attribute("lang").map(|lang| Code::from(lang.as_str()));
    if element.is("name") {
        let language = language().unwrap_or(Code::from(""));
        event.text_in(language).title = string("string");
    } else if element.is("text") {
        let language = language().unwrap_or(Code::from(""));
        event.text_in(language).text = string("string");
    } else if element.is("extended_text") {
        if let Some(language) = language() {
            event.text_in(language).extended.push_str(&string("string"));
        }
    } else if element.is("time") {
        event.start = element.decimal("start_time");
        event.duration = element.decimal("duration").try_into().unwrap_or(0);
    } else if element.is("content") {
        if (event.content, event.user) == (0, 0) {
            (event.content, event.user) = (element.hex("class") as u8, element.hex("user") as u8);
        }
    } else if element.is("component") {
        event.components.push(Component {
            content: element.hex("stream_content") as u8,
            kind: element.hex("type") as u8,
            tag: element.hex("tag") as u8,
            text: string("text"),
        });
    } else if element.is("parental_rating") {
        let country = Code::from(string("country").as_str());
        event.ratings.push(Rating { country, rating: element.decimal("rating") as u8 });
    } else if element.is("linkage") {
        event.links.push(Link {
            kind: element.hex("type") as u8,
            stream: element.hex("transport_stream_id") as u16,
            network: element.hex("original_network_id") as u16,
            service: element.hex("service_id") as u16,
            name: string("linkage_descriptor"),
        });
    }
}

/// Writes the guide. False if there is none or a saved one is still being read, which would lose what is on disk.
/// When it fails half way, for lack of space, the old one stays.
pub fn save(dir: &Path, store: &Shared) -> Result<bool> {
    let channels = {
        let store = store.read();
        if store.is_empty() || store.is_loading() { Vec::new() } else { store.channels() }
    };
    if channels.is_empty() {
        return Ok(false);
    }
    let mut written = BTreeSet::new();
    let result = write_all(dir, store, &channels, &mut written);
    if result.is_err() {
        written.iter().for_each(|name| {
            let _ = fs::remove_file(side(dir, name));
        });
        return result.map(|()| false);
    }
    let before = index(dir).unwrap_or_default();
    for name in &written {
        fs::rename(side(dir, name), dir.join(name))?;
    }
    let mut list = format!("{HEAD}<dvbepgfiles>\n");
    written.iter().for_each(|name| list += &format!("\t<eventfile name=\"{name}\"/>\n"));
    list += "</dvbepgfiles>\n";
    nn_config::write(&dir.join("index.xml"), list.as_bytes(), 0o644)?;
    for name in before.difference(&written).filter(|name| *name != "index.xml") {
        let _ = fs::remove_file(dir.join(name));
    }
    Ok(true)
}

fn side(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}.tmp"))
}

fn write_all(dir: &Path, store: &Shared, channels: &[ChannelId], written: &mut BTreeSet<String>) -> Result<()> {
    for &channel in channels {
        // the store is free between the channels: writing takes its time on a slow drive
        let events: Vec<Event> = store.read().events(channel).collect();
        if events.is_empty() {
            continue;
        }
        let name = format!("{:012x}.xml", channel.0);
        written.insert(name.clone());
        fs::write(side(dir, &name), document(channel, &events))?;
    }
    // one flush for all files, instead of one for each: none is renamed before its content is on the drive
    rustix::fs::syncfs(File::open(dir)?).map_err(Error::from)
}

fn document(channel: ChannelId, events: &[Event]) -> String {
    let mut out = String::from(HEAD);
    // writing into a string cannot fail
    let _ = fill(&mut out, channel, events);
    out
}

type Part = fn(&Text) -> &str;

fn fill(out: &mut String, channel: ChannelId, events: &[Event]) -> std::fmt::Result {
    let (network, stream, service) = (channel.network_id(), channel.stream_id(), channel.service_id());
    writeln!(out, "<dvbepg>")?;
    writeln!(
        out,
        "\t<service original_network_id=\"{network:04x}\" transport_stream_id=\"{stream:04x}\" service_id=\"{service:04x}\">"
    )?;
    for event in events {
        writeln!(out, "\t\t<event id=\"{:04x}\" tid=\"{:02x}\">", event.id, event.table)?;
        let parts: [(&str, Part); 3] =
            [("name", |t| &t.title), ("text", |t| &t.text), ("extended_text", |t| &t.extended)];
        for (tag, part) in parts {
            for text in event.texts.iter().filter(|text| !part(text).is_empty()) {
                write!(out, "\t\t\t<{tag} lang=\"{}\" string=\"", text.language.as_str())?;
                escape(out, part(text));
                writeln!(out, "\"/>")?;
            }
        }
        writeln!(out, "\t\t\t<time start_time=\"{}\" duration=\"{}\"/>", event.start, event.duration)?;
        if (event.content, event.user) != (0, 0) {
            writeln!(out, "\t\t\t<content class=\"{:02x}\" user=\"{:02x}\"/>", event.content, event.user)?;
        }
        for Component { content, kind, tag, text } in &event.components {
            write!(
                out,
                "\t\t\t<component tag=\"{tag:02x}\" type=\"{kind:02x}\" stream_content=\"{content:02x}\" text=\""
            )?;
            escape(out, text);
            writeln!(out, "\"/>")?;
        }
        for Rating { country, rating } in &event.ratings {
            writeln!(out, "\t\t\t<parental_rating country=\"{}\" rating=\"{rating}\"/>", country.as_str())?;
        }
        for Link { kind, stream, network, service, name } in &event.links {
            write!(out, "\t\t\t<linkage type=\"{kind:02x}\" linkage_descriptor=\"")?;
            escape(out, name);
            writeln!(
                out,
                "\" transport_stream_id=\"{stream:04x}\" original_network_id=\"{network:04x}\" service_id=\"{service:04x}\" />"
            )?;
        }
        writeln!(out, "\t\t</event>")?;
    }
    writeln!(out, "\t</service>\n</dvbepg>")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Filter, Limits, Store, shared};

    const NOW: i64 = 2_000_000_000;
    const ONE: ChannelId = ChannelId(0x03f0_0001_283d);
    const TWO: ChannelId = ChannelId(0x03f0_0001_283e);

    /// An empty directory of its own for a test.
    pub fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nn-epg-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn empty() -> Shared {
        shared(Store::new(Limits::default(), Filter::default()))
    }

    fn cancel() -> Cancel {
        Cancel::new().unwrap()
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> =
            fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn reads_the_files_of_the_old_program() {
        let store = empty();
        assert_eq!(load(Path::new("../../tests/data/files/epg"), &store, NOW, &cancel()), 2);
        let events: Vec<Event> = store.read().events(ONE).collect();
        let text = |language: &str, title: &str, text: &str, extended: &str| Text {
            language: language.into(),
            title: title.into(),
            text: text.into(),
            extended: extended.into(),
        };
        let expected = Event {
            id: 0xa1,
            table: 0xd0,
            start: NOW,
            duration: 3600,
            content: 0x15,
            texts: vec![
                text("deu", "Titel & mehr", "Kurz", "Erster Teil. Zweiter Teil."),
                text("eng", "Title", "", ""),
            ],
            components: vec![Component { content: 5, kind: 3, tag: 1, text: "HD".into() }],
            ratings: vec![Rating { country: "DEU".into(), rating: 9 }],
            links: vec![Link { kind: 0xb0, stream: 0x3f0, network: 1, service: 0x283e, name: "Option".into() }],
            ..Event::default()
        };
        assert_eq!(events[0], expected);
        assert_eq!((events.len(), events[1].id, events[1].table, events[1].texts.len()), (2, 0xa2, 0xff, 0));
        // what is long over is left where it is
        assert_eq!(load(Path::new("../../tests/data/files/epg"), &empty(), NOW + 7201, &cancel()), 1);
    }

    #[test]
    fn writes_and_reads_back() {
        let dir = dir("saved");
        let store = empty();
        // nothing is written over a guide while there is none, or while one is being read
        assert!(!save(&dir, &store).unwrap());
        load(Path::new("../../tests/data/files/epg"), &store, NOW, &cancel());
        let mut second = store.read().events(ONE).next().unwrap();
        second.texts[0].extended = "Zeile\nmit \"<&>\" ä".into();
        store.write().add_event(TWO, &second, NOW);
        let loading = Loading::new(&store);
        assert!(!save(&dir, &store).unwrap() && names(&dir).is_empty());
        drop(loading);

        fs::write(dir.join("index.xml"), "<i><eventfile name='gone.xml'/><eventfile name='../kept.xml'/></i>").unwrap();
        fs::write(dir.join("gone.xml"), "").unwrap();
        fs::write(dir.join("other.xml"), "").unwrap();
        assert!(save(&dir, &store).unwrap());
        assert_eq!(names(&dir), ["03f00001283d.xml", "03f00001283e.xml", "index.xml", "other.xml"]);

        let again = empty();
        assert_eq!(load(&dir, &again, NOW, &cancel()), 3);
        for channel in [ONE, TWO] {
            assert!(store.read().events(channel).eq(again.read().events(channel)));
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn without_an_index_all_files_are_read() {
        let dir = dir("no-index");
        fs::copy("../../tests/data/files/epg/03f00001283d.xml", dir.join("03f00001283d.xml")).unwrap();
        fs::write(dir.join("broken.xml"), "<dvbepg><service").unwrap();
        fs::write(dir.join("text.txt"), "").unwrap();
        assert_eq!(load(&dir, &empty(), NOW, &cancel()), 2);
        let stopped = cancel();
        stopped.cancel();
        assert_eq!(load(&dir, &empty(), NOW, &stopped), 0);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failed_save_keeps_the_old_guide() {
        let dir = dir("failed");
        let store = empty();
        load(Path::new("../../tests/data/files/epg"), &store, NOW, &cancel());
        assert!(save(&dir, &store).unwrap());
        let before = fs::read(dir.join("index.xml")).unwrap();
        let event = store.read().events(ONE).next().unwrap();
        store.write().add_event(TWO, &event, NOW);
        // the side file of the second channel cannot be written
        fs::create_dir(side(&dir, "03f00001283e.xml")).unwrap();
        assert!(save(&dir, &store).is_err());
        assert_eq!(fs::read(dir.join("index.xml")).unwrap(), before);
        assert_eq!(names(&dir), ["03f00001283d.xml", "03f00001283e.xml.tmp", "index.xml"]);
        fs::remove_dir_all(dir).unwrap();
    }
}
