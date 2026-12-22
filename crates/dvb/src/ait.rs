//! The HbbTV applications of a channel, from its application information table.

use crate::psi::{Demux, SectionReader, descriptors, section};
use crate::text::{Hint, decode};
use crate::{Cancel, Error, Result};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const TABLE: u8 = 0x74;
/// Applications for HbbTV; there are others for sets of long ago.
const HBBTV: u16 = 0x10;
const TRANSPORT: u8 = 0x02;
const NAME: u8 = 0x01;
const LOCATION: u8 = 0x15;
/// By the web, not out of the broadcast.
const BY_WEB: u16 = 3;
const PATIENCE: Duration = Duration::from_secs(60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct App {
    pub organisation: u32,
    pub application: u16,
    /// The channel wants it to start by itself; on a TV set it waits for the red key.
    pub autostart: bool,
    pub name: String,
    pub url: String,
}

/// One section of the table.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Part {
    version: u8,
    number: u8,
    last: u8,
    apps: Vec<App>,
}

fn sized(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = data.split_at_checked(2)?;
    rest.split_at_checked(usize::from(u16::from_be_bytes([length[0], length[1]]) & 0xfff))
}

/// The address the first of the transports begins with.
fn base(transport: &[u8]) -> Option<&[u8]> {
    let [high, low, _label, length, rest @ ..] = transport else { return None };
    (u16::from_be_bytes([*high, *low]) == BY_WEB).then(|| rest.get(..usize::from(*length))).flatten()
}

fn app(id: &[u8], control: u8, info: &[u8]) -> Option<App> {
    let autostart = match control {
        1 => true,
        2 => false,
        _ => return None,
    };
    let (mut name, mut start, mut path) = (String::new(), None, &[][..]);
    for (tag, content) in descriptors(info) {
        match (tag, content) {
            // language, length and text of the first name
            (NAME, [_, _, _, length, rest @ ..]) if name.is_empty() => {
                name = decode(rest.get(..usize::from(*length)).unwrap_or(rest), Hint::default());
            }
            (TRANSPORT, content) => start = start.or(base(content)),
            (LOCATION, content) => path = content,
            _ => {}
        }
    }
    let address = [start?, path].concat();
    // an address is ASCII; some channels send a stray byte after it
    let end = address.iter().position(|byte| !(b'!'..=b'~').contains(byte)).unwrap_or(address.len());
    let url = String::from_utf8_lossy(&address[..end]).into_owned();
    // what is on the air may not open files
    let is_web = ["http://", "https://"].iter().any(|start| url.starts_with(start));
    is_web.then(|| App {
        organisation: u32::from_be_bytes([id[0], id[1], id[2], id[3]]),
        application: u16::from_be_bytes([id[4], id[5]]),
        autostart,
        name,
        url,
    })
}

impl Part {
    fn parse(data: &[u8]) -> Result<Self> {
        const BAD: Error = Error::Malformed("AIT");
        let section = section(data).filter(|s| s[0] == TABLE && s.len() >= 16).ok_or(BAD)?;
        let kind = u16::from_be_bytes([section[3] & 0x7f, section[4]]);
        let (_, rest) = sized(&section[8..section.len() - 4]).ok_or(BAD)?;
        let (mut list, _) = sized(rest).ok_or(BAD)?;
        let mut apps = Vec::new();
        while let Some((head, rest)) = list.split_at_checked(7) {
            let (info, next) = sized(rest).ok_or(BAD)?;
            apps.extend(app(&head[..6], head[6], info));
            list = next;
        }
        if kind != HBBTV {
            apps.clear();
        }
        Ok(Self { version: section[5] >> 1 & 0x1f, number: section[6], last: section[7], apps })
    }
}

/// Puts the sections of one version together.
#[derive(Default)]
struct Table {
    version: Option<u8>,
    parts: Vec<Option<Vec<App>>>,
    told: bool,
}

impl Table {
    /// All applications, once for each version.
    fn add(&mut self, part: Part) -> Option<Vec<App>> {
        if self.version != Some(part.version) || self.parts.len() != usize::from(part.last) + 1 {
            *self = Self { version: Some(part.version), parts: vec![None; usize::from(part.last) + 1], told: false };
        }
        *self.parts.get_mut(usize::from(part.number))? = Some(part.apps);
        if self.told || self.parts.contains(&None) {
            return None;
        }
        self.told = true;
        Some(self.parts.iter().flatten().flatten().cloned().collect())
    }
}

/// Reads the table of the running channel until it is dropped.
#[derive(Debug)]
pub struct AitWatch {
    pid: u16,
    cancel: Cancel,
    thread: Option<JoinHandle<()>>,
}

impl AitWatch {
    /// `tell` runs on the thread of the watch, with what each version of the table has.
    pub fn start(demux: Demux, pid: u16, tell: impl Fn(Vec<App>) + Send + 'static) -> Result<Self> {
        let cancel = Cancel::new().map_err(|e| Error::io("eventfd", e))?;
        let mut reader = SectionReader::open(demux, pid, TABLE, None)?;
        let end = cancel.clone();
        let read = move || {
            let mut table = Table::default();
            loop {
                let part = reader.next(Instant::now() + PATIENCE, &end, "AIT").and_then(Part::parse);
                match part {
                    Ok(part) => table.add(part).into_iter().for_each(&tell),
                    Err(Error::Timeout(_) | Error::Malformed(_)) => {}
                    // cancelled, or the demux is gone
                    Err(_) => return,
                }
            }
        };
        let thread = std::thread::Builder::new().name("ait".into()).spawn(read).map_err(|e| Error::io("thread", e))?;
        Ok(Self { pid, cancel, thread: Some(thread) })
    }

    pub fn pid(&self) -> u16 {
        self.pid
    }
}

impl Drop for AitWatch {
    fn drop(&mut self) {
        self.cancel.cancel();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psi::seal;

    fn descriptor(tag: u8, content: &[u8]) -> Vec<u8> {
        [&[tag, content.len() as u8], content].concat()
    }

    fn transport(protocol: u8, base: &str) -> Vec<u8> {
        descriptor(TRANSPORT, &[&[0, protocol, 1, base.len() as u8], base.as_bytes(), &[0]].concat())
    }

    fn entry(application: u8, control: u8, info: &[u8]) -> Vec<u8> {
        [&[0, 0, 0, 19, 0, application, control, 0xf0, info.len() as u8], info].concat()
    }

    fn table(kind: u8, version: u8, (number, last): (u8, u8), apps: &[Vec<u8>]) -> Vec<u8> {
        let apps = apps.concat();
        let length = (5 + 4 + apps.len() + 4) as u16 | 0xf000;
        let mut data = vec![TABLE];
        data.extend(length.to_be_bytes());
        data.extend([0, kind, 0xc1 | version << 1, number, last, 0xf0, 0]);
        data.extend((apps.len() as u16 | 0xf000).to_be_bytes());
        data.extend(apps);
        seal(data)
    }

    #[test]
    fn applications_with_their_addresses() {
        let red = [
            transport(3, "http://tv.example/"),
            descriptor(NAME, b"deu\x04Text"),
            descriptor(LOCATION, b"start?a=1\x80x"),
        ];
        let carousel = [transport(1, "http://tv.example/"), descriptor(LOCATION, b"x")].concat();
        let file = [transport(3, "file:///"), descriptor(LOCATION, b"etc")].concat();
        let apps = [
            entry(1, 1, &red.concat()),
            entry(2, 2, &transport(3, "https://tv.example")),
            entry(3, 4, &red.concat()),
            entry(4, 1, &carousel),
            entry(5, 1, &file),
        ];
        let part = Part::parse(&table(0x10, 3, (0, 0), &apps)).unwrap();
        assert_eq!((part.version, part.apps.len()), (3, 2));
        let first = App {
            organisation: 19,
            application: 1,
            autostart: true,
            name: "Text".into(),
            url: "http://tv.example/start?a=1".into(),
        };
        assert_eq!(part.apps[0], first);
        assert!(!part.apps[1].autostart);
        assert!(Part::parse(&table(0x01, 3, (0, 0), &apps)).unwrap().apps.is_empty());
    }

    #[test]
    fn damaged_tables_are_no_harm() {
        let whole = table(0x10, 1, (0, 0), &[entry(1, 1, &transport(3, "http://tv.example/"))]);
        for end in 0..whole.len() {
            assert!(Part::parse(&whole[..end]).is_err());
        }
        // right checksums, wrong lengths
        for at in 8..whole.len() - 4 {
            let mut data = whole[..whole.len() - 4].to_vec();
            data[at] ^= 0xff;
            let _ = Part::parse(&seal(data));
        }
    }

    #[test]
    fn each_version_once_and_whole() {
        let part = |version, number, last| {
            let url = format!("http://{version}.{number}/");
            Part::parse(&table(0x10, version, (number, last), &[entry(1, 1, &transport(3, &url))])).unwrap()
        };
        let mut all = Table::default();
        assert_eq!(all.add(part(1, 1, 1)), None);
        assert_eq!(all.add(part(1, 0, 1)).unwrap().len(), 2);
        assert_eq!(all.add(part(1, 0, 1)), None);
        assert_eq!(all.add(part(2, 0, 0)).unwrap()[0].url, "http://2.0/");
        // more than the table says it has
        assert_eq!(all.add(part(2, 3, 0)), None);
    }
}
