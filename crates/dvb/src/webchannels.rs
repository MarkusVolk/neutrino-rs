//! Lists of web channels: the xml of the old program, m3u and the bouquets of Enigma2.

use crate::lists::{self, Channel, File};
use crate::{ChannelId, Error, Lists, Result};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// What a web channel has beside what all channels have.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebChannel {
    pub description: String,
    /// The script that finds the stream; its path, or only its name.
    pub script: String,
    /// The channel whose guide is shown.
    pub guide: Option<ChannelId>,
    /// What it is called in XMLTV guides.
    pub guide_name: String,
    /// The address of its logo.
    pub logo: String,
}

/// Whose guide a channel shows, as the list says it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum Guide {
    #[default]
    Own,
    /// That of the broadcast channel whose name begins the same.
    SameName,
    Channel(ChannelId),
    /// Service, network and stream, wherever it is sent.
    Service(u64),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub name: String,
    pub url: String,
    pub bouquet: String,
    guide: Guide,
    more: WebChannel,
}

/// One list, read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WebList {
    pub radio: bool,
    /// Whose variant of a list it is, if there are several with the same name.
    tag: String,
    name: String,
    pub(crate) entries: Vec<Entry>,
    /// The addresses of XMLTV guides for it.
    pub guides: Vec<String>,
}

/// What an address or a path ends in, in small letters.
pub fn ending(source: &str) -> String {
    let path = if source.contains("://") { source.split(['?', '#']).next().unwrap_or("") } else { source };
    let name = path.rsplit('/').next().unwrap_or("");
    name.rsplit_once('.').map_or(String::new(), |(_, ending)| ending.to_ascii_lowercase())
}

fn is_local(source: &str) -> bool {
    source.starts_with('/')
}

/// A list from the network may name a script of the box, but not a file by its path.
fn script(name: &str, source: &str) -> String {
    if name.contains('/') && !is_local(source) { String::new() } else { name.to_owned() }
}

/// What stands in quotes behind a name like `tvg-id`.
fn value(line: &str, name: &str) -> Option<String> {
    let mut places = line.match_indices(name).filter(|(at, _)| {
        // a longer name may end in this one
        !line[..*at].ends_with(|c: char| c == '-' || c.is_ascii_alphanumeric())
    });
    let after = places.find_map(|(at, _)| line[at + name.len()..].trim_start().strip_prefix('='))?;
    let (value, _) = after.trim_start().strip_prefix('"')?.split_once('"')?;
    Some(value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// From where the address begins, for the kinds that can be played.
fn address(line: &str) -> Option<&str> {
    const KINDS: [&str; 6] = ["http://", "https://", "rtmp://", "rtsp://", "rtp://", "mmsh://"];
    KINDS.iter().filter_map(|kind| line.find(kind)).min().map(|at| line[at..].trim_end())
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| text.get(at + 1..at + 3)).flatten();
        match code.and_then(|code| u8::from_str_radix(code, 16).ok()) {
            Some(byte) => {
                out.push(byte);
                at += 3;
            }
            None => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl WebList {
    /// `source` is the path or the address it comes from; its ending tells the kind.
    pub fn read(source: &str, data: Vec<u8>, radio: bool) -> Result<Self> {
        let list = Self { radio, name: if radio { "WebRadio" } else { "WebTV" }.into(), ..Self::default() };
        let text = lists::decode(data);
        let text = text.trim_start_matches('\u{feff}');
        match ending(source).as_str() {
            "xml" => list.xml(source, text),
            "m3u" | "m3u8" => Ok(list.m3u(source, text)),
            "tv" => Ok(list.enigma(text)),
            _ => Err(Error::Unsupported("list of web channels")),
        }
    }

    fn xml(mut self, source: &str, text: &str) -> Result<Self> {
        let file = File::new(Path::new(source), text);
        let doc = file.parse()?;
        let root = doc.root_element();
        if let Some(name) = root.attribute("name") {
            name.clone_into(&mut self.name);
        }
        if is_local(source) {
            let stem = Path::new(source).file_stem().unwrap_or_default().to_string_lossy();
            let named = || stem.rsplit_once("-by-").map(|(_, tag)| tag.to_owned());
            let stated = root.attribute("provider").filter(|tag| !tag.is_empty()).map(str::to_owned);
            self.tag = stated.or_else(named).unwrap_or_default();
        }
        for node in lists::children(root, if self.radio { "webradio" } else { "webtv" }) {
            let get = |name| node.attribute(name).unwrap_or("").trim().to_owned();
            let (name, url) = (get("title"), get("url"));
            if name.is_empty() || url.is_empty() {
                continue;
            }
            let guide = match get("epgid").as_str() {
                "" => Guide::Own,
                "auto" => Guide::SameName,
                id => match lists::attribute_number(Some(id), 16) {
                    0 => Guide::Own,
                    // the ids of the web are above what a signed number holds
                    _ => u64::from_str_radix(id.trim_start_matches("0x"), 16)
                        .map_or(Guide::Own, |id| Guide::Channel(ChannelId(id))),
                },
            };
            let genre = get("genre");
            let bouquet = if genre.is_empty() { self.name.clone() } else { format!("{} {genre}", self.name) };
            self.guides.extend(Some(get("xmltv")).filter(|address| !address.is_empty()));
            let more = WebChannel {
                description: get("description"),
                script: script(&get("script"), source),
                guide: None,
                guide_name: get("epgmap"),
                logo: get("logo"),
            };
            self.entries.push(Entry { name, url, bouquet, guide, more });
        }
        Ok(self)
    }

    fn m3u(mut self, source: &str, text: &str) -> Self {
        let mut next: Option<Entry> = None;
        for line in text.lines().map(str::trim_end) {
            if line.contains("#EXTM3U") {
                let guides = ["tvg-url", "x-tvg-url", "url-tvg", "x-url-tvg"].iter().find_map(|name| value(line, name));
                let guides = guides.unwrap_or_default();
                self.guides.extend(guides.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_owned));
            } else if let Some((_, info)) = line.split_once("#EXTINF:") {
                // the name may have a comma, and so may a value in quotes
                let last = info.rfind('"').unwrap_or(0);
                let Some(comma) = info[last..].find(',').map(|at| at + last) else { continue };
                let (info, name) = (&info[..comma], info[comma + 1..].trim());
                let get = |name| value(info, name).unwrap_or_default();
                let (prefix, group) = (get("group-prefix"), get("group-title"));
                let bouquet = match (prefix.as_str(), group.is_empty()) {
                    (_, true) => self.name.clone(),
                    ("", _) => format!("{}: {group}", self.name),
                    ("none", _) => group,
                    _ => format!("{prefix} {group}"),
                };
                let more = WebChannel {
                    description: get("tvg-name"),
                    script: script(&get("tvg-script"), source),
                    guide: None,
                    guide_name: get("tvg-id"),
                    logo: get("tvg-logo"),
                };
                next = Some(Entry { name: name.into(), url: String::new(), bouquet, guide: Guide::Own, more });
            } else if !line.is_empty()
                && !line.starts_with('#')
                && let Some(entry) = next.take()
                && let Some(url) = address(line)
            {
                let name = if entry.name.is_empty() { entry.more.description.clone() } else { entry.name.clone() };
                if !name.is_empty() {
                    self.entries.push(Entry { name, url: url.into(), ..entry });
                }
            }
        }
        self
    }

    fn enigma(mut self, text: &str) -> Self {
        let (mut bouquet, mut service) = (self.name.clone(), None);
        for line in text.lines().map(str::trim_end) {
            if let Some(name) = line.strip_prefix("#NAME") {
                bouquet = format!("{}: {}", self.name, name.trim());
            } else if let Some(reference) = line.strip_prefix("#SERVICE") {
                // type, flags, kind, service, stream, network, place, three more, address, name
                let parts: Vec<&str> = reference.trim().splitn(11, ':').collect();
                let number = |at: usize| parts.get(at).and_then(|part| u64::from_str_radix(part, 16).ok()).unwrap_or(0);
                let id = number(4) << 32 | number(5) << 16 | number(3);
                let url = parts.get(10).and_then(|rest| rest.split(':').next()).map(percent_decoded);
                let url = url.filter(|url| address(url).is_some());
                service = url.map(|url| (url, if id == 0 { Guide::Own } else { Guide::Service(id) }));
            } else if let Some(name) = line.strip_prefix("#DESCRIPTION")
                && let Some((url, guide)) = service.take()
            {
                let name = name.trim_start_matches(':').trim().to_owned();
                self.entries.push(Entry { name, url, bouquet: bouquet.clone(), guide, more: WebChannel::default() });
            }
        }
        self
    }
}

/// Where several lists have the same name, their bouquets are told apart by whose they are.
pub(crate) fn told_apart(lists: &[WebList]) -> Vec<WebList> {
    let mut tags: BTreeMap<(bool, &str), BTreeSet<&str>> = BTreeMap::new();
    for list in lists.iter().filter(|list| !list.entries.is_empty()) {
        tags.entry((list.radio, &list.name)).or_default().insert(&list.tag);
    }
    let mut lists = lists.to_vec();
    for list in &mut lists {
        if list.tag.is_empty() || tags.get(&(list.radio, &list.name)).is_none_or(|tags| tags.len() < 2) {
            continue;
        }
        for entry in &mut list.entries {
            if let Some(rest) = entry.bouquet.strip_prefix(&list.name) {
                entry.bouquet = format!("{} ({}){rest}", list.name, list.tag);
            }
        }
    }
    lists
}

impl Entry {
    /// What the channels of the box say about its guide.
    pub fn resolved(&self, lists: &Lists) -> WebChannel {
        let broadcast = || lists.channels.values().filter(|channel| !channel.id.is_web());
        let begins = |channel: &&Channel| {
            let start = channel.name.get(..self.name.len());
            start.is_some_and(|start| start.eq_ignore_ascii_case(&self.name))
        };
        let guide = match self.guide {
            Guide::Own => None,
            Guide::SameName => broadcast().find(begins).map(|channel| channel.id),
            Guide::Channel(id) => Some(id),
            Guide::Service(id) => broadcast().find(|channel| channel.id.without_place() == id).map(|c| c.id),
        };
        WebChannel { guide, ..self.more.clone() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &WebList) -> Vec<(&str, &str, &str)> {
        list.entries.iter().map(|e| (e.name.as_str(), e.url.as_str(), e.bouquet.as_str())).collect()
    }

    #[test]
    fn endings() {
        assert_eq!(ending("/a.b/list.XML"), "xml");
        assert_eq!(ending("http://box/control/xmltv.m3u?mode=tv.xml"), "m3u");
        assert_eq!(ending("http://box/list"), "");
    }

    #[test]
    fn the_xml_of_the_old_program() {
        let text = r#"<?xml version="1.0"?><webtvs name="Mine" provider="me">
            <webtv title="One" url="http://a/1?x=1&amp;y=2" script="one.lua" epgid="auto"/>
            <webtv title="Two" url="http://a/2" genre="News" epgid="ffffffff01234567" epgmap="two.example"/>
            <webtv title="No address"/>
            <webradio title="Radio" url="http://a/3"/></webtvs>"#;
        let list = WebList::read("/lists/mine.xml", text.into(), false).unwrap();
        assert_eq!(names(&list), [("One", "http://a/1?x=1&y=2", "Mine"), ("Two", "http://a/2", "Mine News")]);
        assert_eq!((list.entries[0].more.script.as_str(), &list.entries[0].guide), ("one.lua", &Guide::SameName));
        assert_eq!(list.entries[1].guide, Guide::Channel(ChannelId(0xffff_ffff_0123_4567)));
        assert_eq!(list.tag, "me");
        assert!(WebList::read("/lists/mine.xml", b"<webtvs><webtv".to_vec(), false).is_err());
        assert!(WebList::read("/lists/mine.txt", Vec::new(), false).is_err());
    }

    #[test]
    fn scripts_from_the_network_are_those_of_the_box() {
        let text = |script| format!("<w><webtv title='a' url='b' script='{script}'/></w>").into_bytes();
        let script =
            |source, script| WebList::read(source, text(script), false).unwrap().entries[0].more.script.clone();
        assert_eq!(script("http://x/l.xml", "/tmp/a.lua"), "");
        assert_eq!(script("http://x/l.xml", "a.lua"), "a.lua");
        assert_eq!(script("/x/l.xml", "/tmp/a.lua"), "/tmp/a.lua");
    }

    #[test]
    fn an_m3u() {
        let text = "\u{feff}#EXTM3U url-tvg=\"http://g/a.xz, http://g/b.xz\"\r\n\
            #EXTINF:-1 tvg-name=\"Eins, HD\" tvg-id=\"eins.de\" group-title=\"All\" tvg-logo=\"http://l/1.png\",Eins, HD\r\n\
            #EXTVLCOPT:x\r\n\
            https://a/1.m3u8\r\n\
            #EXTINF:-1 group-prefix=\"none\" group-title=\"Mine\",Two\n\
            rtsp://a/2\n\
            #EXTINF:-1,File\n\
            file:///etc/passwd\n\
            https://a/without-a-name\n";
        let list = WebList::read("http://x/list.m3u?a=b", text.into(), false).unwrap();
        assert_eq!(names(&list), [("Eins, HD", "https://a/1.m3u8", "WebTV: All"), ("Two", "rtsp://a/2", "Mine")]);
        assert_eq!(list.guides, ["http://g/a.xz", "http://g/b.xz"]);
        let more = &list.entries[0].more;
        assert_eq!((more.guide_name.as_str(), more.logo.as_str()), ("eins.de", "http://l/1.png"));
    }

    #[test]
    fn a_bouquet_of_enigma() {
        let text = "#NAME Web\n#SERVICE 4097:0:1:1:3FB:1:C00000:0:0:0:http%3a//a/1%2ets:One\n#DESCRIPTION One\n\
            #SERVICE 1:0:1:1:3FB:1:C00000:0:0:0:\n#DESCRIPTION: Two\n\
            #SERVICE 4097:0:1:0:0:0:0:0:0:0:http%3a//a/3\n#DESCRIPTION: Three\n";
        let list = WebList::read("/x/web.tv", text.into(), false).unwrap();
        assert_eq!(names(&list), [("One", "http://a/1.ts", "WebTV: Web"), ("Three", "http://a/3", "WebTV: Web")]);
        assert_eq!(list.entries[0].guide, Guide::Service(0x03fb_0001_0001));
        assert_eq!(list.entries[1].guide, Guide::Own);
    }

    #[test]
    fn lists_with_the_same_name() {
        let list = |source: &str, name: &str| {
            let text = format!("<w name='{name}'><webtv title='a' url='b' genre='g'/></w>");
            WebList::read(source, text.into(), false).unwrap()
        };
        let lists = [list("/a/sport-by-one.xml", "Sport"), list("/a/sport.xml", "Sport"), list("/b/x-by-one.xml", "X")];
        let bouquets: Vec<_> = told_apart(&lists).iter().map(|list| list.entries[0].bouquet.clone()).collect();
        assert_eq!(bouquets, ["Sport (one) g", "Sport g", "X g"]);
    }
}
