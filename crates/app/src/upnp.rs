//! Media servers in the network (UPnP AV): finding them and reading their folders.

use crate::media::{Goes, Item, Kind, Place, Track};
use crate::webchannels::curl;
use roxmltree::{Document, Node};
use std::io::{self, Write};
use std::net::{Ipv4Addr, UdpSocket};
use std::process::Stdio;
use std::time::{Duration, Instant};

const GROUP: (Ipv4Addr, u16) = (Ipv4Addr::new(239, 255, 255, 250), 1900);
const DIRECTORY: &str = "urn:schemas-upnp-org:service:ContentDirectory:1";
/// How long the servers have to answer; they are told to do it within two seconds.
const PATIENCE: Duration = Duration::from_millis(2500);
/// Entries asked for at a time, and altogether.
const PAGE: usize = 200;
const MOST: usize = 10_000;

/// One of a server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Folder {
    pub name: String,
    /// Where its server is asked.
    pub control: String,
    pub id: String,
    pub above: Option<Box<Self>>,
}

pub fn servers() -> Vec<Folder> {
    let found = search().unwrap_or_else(|e| {
        eprintln!("[upnp] {e}");
        Vec::new()
    });
    let ask = |address: String| {
        std::thread::spawn(move || {
            let output = curl(&address, 5, "1M").output().ok()?;
            describe(&String::from_utf8_lossy(&output.stdout), &address)
        })
    };
    let asked: Vec<_> = found.into_iter().map(ask).collect();
    let mut servers: Vec<_> = asked.into_iter().filter_map(|thread| thread.join().ok()?).collect();
    servers.sort_by_cached_key(|server| server.name.to_lowercase());
    servers
}

/// The addresses where servers describe themselves.
fn search() -> io::Result<Vec<String>> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0))?;
    let question = format!(
        "M-SEARCH * HTTP/1.1\r\nHOST: 239.255.255.250:1900\r\nMAN: \"ssdp:discover\"\r\nMX: 2\r\nST: {DIRECTORY}\r\n\r\n"
    );
    // one may get lost
    for _ in 0..2 {
        socket.send_to(question.as_bytes(), GROUP)?;
    }
    let (end, mut found, mut answer) = (Instant::now() + PATIENCE, Vec::new(), [0; 2048]);
    while let Some(left) = end.checked_duration_since(Instant::now()).filter(|left| !left.is_zero()) {
        socket.set_read_timeout(Some(left))?;
        let Ok((length, from)) = socket.recv_from(&mut answer) else { continue };
        let text = String::from_utf8_lossy(&answer[..length]);
        let place = location(&text).filter(|place| host(place) == Some(from.ip().to_string().as_str()));
        if let Some(place) = place.filter(|place| !found.contains(place)) {
            found.push(place);
        }
    }
    Ok(found)
}

fn location(answer: &str) -> Option<String> {
    let mut lines = answer.lines().filter_map(|line| line.split_once(':'));
    let place = lines.find(|(name, _)| name.trim().eq_ignore_ascii_case("location"))?.1.trim();
    place.starts_with("http://").then(|| place.to_owned())
}

/// Of an address with a number.
fn host(address: &str) -> Option<&str> {
    let rest = address.strip_prefix("http://")?.split('/').next()?;
    Some(rest.rsplit_once(':').map_or(rest, |(host, _)| host))
}

/// An address on a page is meant as seen from this one.
fn absolute(address: &str, base: &str) -> String {
    if address.contains("://") {
        return address.to_owned();
    }
    let start = base.find("://").map_or(0, |at| at + 3);
    let root = base[start..].find('/').map_or(base.len(), |at| start + at);
    if address.starts_with('/') {
        return format!("{}{address}", &base[..root]);
    }
    let dir = base.rfind('/').filter(|at| *at >= root).unwrap_or(root);
    format!("{}/{address}", &base[..dir])
}

fn text<'a>(node: Node<'a, '_>, name: &str) -> &'a str {
    let child = node.children().find(|child| child.tag_name().name() == name);
    child.and_then(|child| child.text()).unwrap_or_default().trim()
}

fn describe(page: &str, address: &str) -> Option<Folder> {
    let page = Document::parse(page).ok()?;
    let base = page.descendants().find(|node| node.tag_name().name() == "URLBase").and_then(|node| node.text());
    let base = base.map(str::trim).filter(|base| !base.is_empty()).unwrap_or(address);
    let device = page.descendants().find(|node| node.tag_name().name() == "device")?;
    let mut services = page.descendants().filter(|node| node.tag_name().name() == "service");
    let service = services.find(|node| text(*node, "serviceType").contains(":ContentDirectory:"))?;
    let control = absolute(text(service, "controlURL"), base);
    Some(Folder { name: text(device, "friendlyName").to_owned(), control, id: "0".into(), above: None })
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

pub fn browse(folder: &Folder) -> io::Result<Vec<Item>> {
    let mut items = Vec::new();
    loop {
        let (page, all) = ask(folder, items.len())?;
        let count = page.len();
        items.extend(page);
        if count == 0 || items.len() >= all.min(MOST) {
            return Ok(items);
        }
    }
}

fn ask(folder: &Folder, from: usize) -> io::Result<(Vec<Item>, usize)> {
    let question = format!(
        "<?xml version=\"1.0\"?><s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\"><s:Body><u:Browse xmlns:u=\"{DIRECTORY}\">\
         <ObjectID>{}</ObjectID><BrowseFlag>BrowseDirectChildren</BrowseFlag><Filter>*</Filter>\
         <StartingIndex>{from}</StartingIndex><RequestedCount>{PAGE}</RequestedCount><SortCriteria></SortCriteria>\
         </u:Browse></s:Body></s:Envelope>",
        escaped(&folder.id)
    );
    let mut command = curl(&folder.control, 20, "16M");
    command.args(["-H", "Content-Type: text/xml; charset=\"utf-8\"", "--data-binary", "@-"]);
    command.args(["-H", &format!("SOAPAction: \"{DIRECTORY}#Browse\"")]);
    let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn()?;
    child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(question.as_bytes()))?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other("the server does not answer"));
    }
    read(&String::from_utf8_lossy(&output.stdout), folder).ok_or_else(|| io::ErrorKind::InvalidData.into())
}

/// The entries of an answer, and how many there are altogether.
fn read(answer: &str, folder: &Folder) -> Option<(Vec<Item>, usize)> {
    let answer = Document::parse(answer).ok()?;
    let of = |name| answer.descendants().find(|node| node.tag_name().name() == name)?.text();
    let list = Document::parse(of("Result")?).ok()?;
    let items = list.root_element().children().filter(Node::is_element).filter_map(|node| item(node, folder)).collect();
    Some((items, of("TotalMatches").and_then(|count| count.trim().parse().ok()).unwrap_or(0)))
}

fn item(node: Node, folder: &Folder) -> Option<Item> {
    let name = text(node, "title").to_owned();
    if node.tag_name().name() == "container" {
        let above = Some(Box::new(folder.clone()));
        let into = Folder { name: name.clone(), id: node.attribute("id")?.to_owned(), above, ..folder.clone() };
        return Some(Item { name, goes: Goes::Into(Place::Shared(into)), size: 0, time: 0, mode: None });
    }
    let source = node.children().find(|child| child.tag_name().name() == "res" && child.text().is_some())?;
    let class = text(node, "class");
    let is = |part| class.contains(part) || source.attribute("protocolInfo").is_some_and(|info| info.contains(part));
    let kind = if is("audio") {
        Kind::Music
    } else if is("image") {
        Kind::Picture
    } else {
        Kind::Film
    };
    let by = [text(node, "artist"), text(node, "creator")].into_iter().find(|by| !by.is_empty()).unwrap_or_default();
    let track = Track {
        address: absolute(source.text()?.trim(), &folder.control),
        name: name.clone(),
        by: by.to_owned(),
        logo: text(node, "albumArtURI").to_owned(),
        length: source.attribute("duration").map_or(Duration::ZERO, duration),
        time: 0,
    };
    let size = source.attribute("size").and_then(|size| size.parse().ok()).unwrap_or(0);
    Some(Item { name, goes: Goes::Plays(kind, track), size, time: 0, mode: None })
}

/// Hours, minutes and seconds.
fn duration(text: &str) -> Duration {
    let whole = text.split('.').next().unwrap_or_default();
    Duration::from_secs(whole.split(':').fold(0, |sum, part| sum * 60 + part.trim().parse::<u64>().unwrap_or(0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGE: &str = r#"<root xmlns="urn:schemas-upnp-org:device-1-0"><device><friendlyName>Attic</friendlyName>
      <serviceList><service><serviceType>urn:schemas-upnp-org:service:ConnectionManager:1</serviceType>
      <controlURL>/cm</controlURL></service><service>
      <serviceType>urn:schemas-upnp-org:service:ContentDirectory:1</serviceType><controlURL>/cd</controlURL>
      </service></serviceList></device></root>"#;

    /// GUI-UPNP-01, 02
    #[test]
    fn a_server_describes_itself() {
        let server = describe(PAGE, "http://10.0.0.2:80/a/b.xml").unwrap();
        assert_eq!((server.name.as_str(), server.control.as_str()), ("Attic", "http://10.0.0.2:80/cd"));
        assert!(describe("<root/>", "http://x").is_none());
        assert_eq!(
            location("HTTP/1.1 200 OK\r\nLocation: http://10.0.0.2/x\r\n").as_deref(),
            Some("http://10.0.0.2/x")
        );
        assert_eq!(location("LOCATION: file:///etc/passwd\r\n"), None);
        assert_eq!(host("http://10.0.0.2:8200/x"), Some("10.0.0.2"));
        assert_eq!(absolute("c", "http://h/a/b"), "http://h/a/c");
        assert_eq!(absolute("c", "http://h"), "http://h/c");
        assert_eq!(absolute("http://o/c", "http://h/a"), "http://o/c");
    }

    /// GUI-UPNP-05
    #[test]
    fn folders_and_items() {
        let list = r#"<DIDL-Lite xmlns="d" xmlns:dc="c" xmlns:upnp="u"><container id="5"><dc:title>Music &amp; more</dc:title>
          </container><item><dc:title>Song</dc:title><upnp:artist>She</upnp:artist><upnp:class>object.item.audioItem</upnp:class>
          <res protocolInfo="http-get:*:audio/mpeg:*" duration="0:03:05.000" size="99">http://h/s.mp3</res></item>
          <item><dc:title>None</dc:title></item></DIDL-Lite>"#;
        let answer = format!("<a><Result>{}</Result><TotalMatches>3</TotalMatches></a>", escaped(list));
        let folder = Folder { name: "Attic".into(), control: "http://h/cd".into(), id: "0".into(), above: None };
        let (items, all) = read(&answer, &folder).unwrap();
        assert_eq!((items.len(), all), (2, 3));
        let Goes::Into(Place::Shared(into)) = &items[0].goes else { panic!("no folder") };
        assert_eq!((into.name.as_str(), into.id.as_str(), into.above.as_deref()), ("Music & more", "5", Some(&folder)));
        let Goes::Plays(Kind::Music, track) = &items[1].goes else { panic!("no music") };
        assert_eq!((track.by.as_str(), track.length.as_secs(), items[1].size), ("She", 185, 99));
    }
}
