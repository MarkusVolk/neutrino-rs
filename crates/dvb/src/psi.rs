//! Sections of the transport stream and the two tables that lead to the PIDs of a channel.

use crate::frontend::open_device;
use crate::{Cancel, Error, Result, sys};
use std::fs::File;
use std::io::{ErrorKind, Read};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub const PAT_TIMEOUT: Duration = Duration::from_millis(2000);
pub const PMT_TIMEOUT: Duration = Duration::from_millis(1500);

const PAT_PID: u16 = 0;
const PAT_TABLE: u8 = 0;
const PMT_TABLE: u8 = 2;

/// Which demultiplexer to read from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Demux {
    pub adapter: u32,
    pub number: u32,
}

/// Which sections of a PID to read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub pid: u16,
    pub table: u8,
    /// The bits of the table id that count.
    pub mask: u8,
    /// The number after the table id and length: the service in a PMT, the stream in a PAT.
    pub extension: Option<u16>,
    /// Only tables of another version, which means waiting for a change without reading the repetitions.
    pub not_version: Option<u8>,
}

impl Filter {
    pub fn table(pid: u16, table: u8) -> Self {
        Self { pid, table, mask: 0xff, extension: None, not_version: None }
    }

    /// Value, mask and which bits have to differ. The demux skips the length: byte 1 is byte 3 of the section.
    fn bytes(&self) -> [[u8; 16]; 3] {
        let [mut value, mut mask, mut differ] = [[0; 16]; 3];
        (value[0], mask[0]) = (self.table, self.mask);
        if let Some(extension) = self.extension {
            value[1..3].copy_from_slice(&extension.to_be_bytes());
            mask[1..3].fill(0xff);
        }
        if let Some(version) = self.not_version {
            (value[3], mask[3], differ[3]) = (version << 1 | 1, 0x3f, 0x3e);
        }
        [value, mask, differ]
    }
}

/// Reads the sections of one table from one PID.
#[derive(Debug)]
pub struct SectionReader {
    device: File,
    path: PathBuf,
    buffer: Vec<u8>,
}

impl SectionReader {
    /// `extension` as in `Filter`.
    pub fn open(demux: Demux, pid: u16, table: u8, extension: Option<u16>) -> Result<Self> {
        Self::with_filter(demux, &Filter { extension, ..Filter::table(pid, table) }, None)
    }

    /// `buffer` in bytes: the few KB the kernel gives are too small for a table that is sent fast.
    pub fn with_filter(demux: Demux, filter: &Filter, buffer: Option<usize>) -> Result<Self> {
        let path = PathBuf::from(format!("/dev/dvb/adapter{}/demux{}", demux.adapter, demux.number));
        let device = open_device(&path)?;
        if let Some(size) = buffer {
            sys::set_demux_buffer(&device, size).map_err(|e| Error::io(&path, e))?;
        }
        sys::set_section_filter(&device, filter.pid, filter.bytes()).map_err(|e| Error::io(&path, e))?;
        Ok(Self { device, path, buffer: vec![0; 4096] })
    }

    /// The next valid section that is in force. `what` names it in the error when none comes.
    pub fn next(&mut self, deadline: Instant, cancel: &Cancel, what: &'static str) -> Result<&[u8]> {
        loop {
            cancel.wait(&self.device, deadline, what)?;
            match self.device.read(&mut self.buffer) {
                Ok(len) => {
                    if let Some(len) = section(&self.buffer[..len]).map(<[u8]>::len) {
                        return Ok(&self.buffer[..len]);
                    }
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {}
                // the next section is as good as the lost one
                Err(e) if e.raw_os_error() == Some(rustix::io::Errno::OVERFLOW.raw_os_error()) => {}
                Err(e) => return Err(Error::io(&self.path, e)),
            }
        }
    }
}

/// Cuts a section to its length; None if it is damaged or not yet in force.
pub fn section(data: &[u8]) -> Option<&[u8]> {
    let length = usize::from(u16::from_be_bytes([*data.get(1)?, *data.get(2)?]) & 0xfff);
    let section = data.get(..length + 3)?;
    // the two clock tables have no version, and the shorter one no checksum
    match section[0] {
        0x70 => return (length == 5).then_some(section),
        0x73 => return (length >= 11 && crc32(section) == 0).then_some(section),
        _ => {}
    }
    let whole = section.len() >= 12 && section[1] & 0x80 != 0 && section[5] & 1 != 0;
    // the checksum at the end makes the sum over all of it 0
    (whole && crc32(section) == 0).then_some(section)
}

const CRC_TABLE: [u32; 256] = {
    let mut table = [0; 256];
    let mut i = 0;
    while i < 256 {
        let mut crc = (i as u32) << 24;
        let mut bit = 0;
        while bit < 8 {
            crc = (crc << 1) ^ if crc >> 31 != 0 { 0x04c1_1db7 } else { 0 };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

/// The checksum of a section; 0 over a section that includes its own.
pub fn crc32(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, &byte| (crc << 8) ^ CRC_TABLE[usize::from((crc >> 24) as u8 ^ byte)])
}

fn pid(high: u8, low: u8) -> u16 {
    u16::from_be_bytes([high & 0x1f, low])
}

/// One section of the program association table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pat {
    pub stream_id: u16,
    pub version: u8,
    pub section: u8,
    pub last_section: u8,
    /// Service and PID of its PMT.
    pub programs: Vec<(u16, u16)>,
}

impl Pat {
    pub fn parse(data: &[u8]) -> Result<Self> {
        let section = section(data).filter(|s| s[0] == PAT_TABLE).ok_or(Error::Malformed("PAT"))?;
        let (entries, _) = section[8..section.len() - 4].as_chunks::<4>();
        let programs = entries
            .iter()
            .map(|&[a, b, high, low]| (u16::from_be_bytes([a, b]), pid(high, low)))
            // service 0 is the network table
            .filter(|&(service, _)| service != 0)
            .collect();
        Ok(Self {
            stream_id: u16::from_be_bytes([section[3], section[4]]),
            version: section[5] >> 1 & 0x1f,
            section: section[6],
            last_section: section[7],
            programs,
        })
    }

    /// Reads the table until it names the service; the PID of its PMT.
    pub fn find(demux: Demux, service: u16, timeout: Duration, cancel: &Cancel) -> Result<u16> {
        let deadline = Instant::now() + timeout;
        let mut reader = SectionReader::open(demux, PAT_PID, PAT_TABLE, None)?;
        let mut search = Search::new(service);
        loop {
            let pat = Pat::parse(reader.next(deadline, cancel, "PAT")?)?;
            match search.add(&pat) {
                Some(Some(pid)) => return Ok(pid),
                Some(None) => return Err(Error::NotFound("service in the PAT")),
                None => {}
            }
        }
    }
}

/// Looks for a service in the sections of a PAT, which come in any order.
struct Search {
    service: u16,
    table: Option<(u16, u8)>,
    seen: [bool; 256],
}

impl Search {
    fn new(service: u16) -> Self {
        Self { service, table: None, seen: [false; 256] }
    }

    /// None while sections are missing, then the PID or that there is none.
    fn add(&mut self, pat: &Pat) -> Option<Option<u16>> {
        if let Some(&(_, pid)) = pat.programs.iter().find(|&&(service, pid)| service == self.service && pid != 0) {
            return Some(Some(pid));
        }
        let table = Some((pat.stream_id, pat.version));
        if self.table != table {
            (self.table, self.seen) = (table, [false; 256]);
        }
        self.seen[usize::from(pat.section)] = true;
        self.seen[..=usize::from(pat.last_section)].iter().all(|&seen| seen).then_some(None)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoCodec {
    /// MPEG-1 as well.
    Mpeg2,
    H264,
    Hevc,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    Mpeg,
    /// With ADTS headers.
    Aac,
    /// In LATM, as HE-AAC is sent.
    AacLatm,
    Ac3,
    Eac3,
    Dts,
    Lpcm,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Audio {
    pub pid: u16,
    pub codec: AudioCodec,
    /// ISO 639, three letters; empty if the sender gives none.
    pub language: String,
    /// For the blind.
    pub description: bool,
    /// The description comes without the main sound, which the receiver has to mix in.
    pub receiver_mix: bool,
}

/// A stream as the PMT has it, for a table that is made from it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stream {
    pub kind: u8,
    pub pid: u16,
    pub info: Vec<u8>,
}

impl Stream {
    /// Tag and content; a cut one ends the list.
    pub fn descriptors(&self) -> impl Iterator<Item = (u8, &[u8])> {
        descriptors(&self.info)
    }

    pub fn is_teletext(&self) -> bool {
        self.kind == PRIVATE && self.descriptors().any(|(tag, _)| tag == TELETEXT)
    }

    pub fn is_subtitle(&self) -> bool {
        self.kind == PRIVATE && self.descriptors().any(|(tag, _)| tag == SUBTITLING)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Subtitle {
    /// Pictures. The two pages tell the services on one PID apart.
    Dvb { pid: u16, language: String, kind: u8, composition: u16, ancillary: u16 },
    /// The page as it is typed, in hexadecimal: 0x150 is page 150.
    Teletext { pid: u16, language: String, page: u16, hearing_impaired: bool },
}

impl Subtitle {
    /// ISO 639, three letters.
    pub fn language(&self) -> &str {
        match self {
            Self::Dvb { language, .. } | Self::Teletext { language, .. } => language,
        }
    }

    pub fn hearing_impaired(&self) -> bool {
        match self {
            Self::Dvb { kind, .. } => (0x20..0x30).contains(kind),
            Self::Teletext { hearing_impaired, .. } => *hearing_impaired,
        }
    }

    pub fn pid(&self) -> u16 {
        match self {
            Self::Dvb { pid, .. } | Self::Teletext { pid, .. } => *pid,
        }
    }
}

/// The program map table of one service.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Pmt {
    pub service: u16,
    pub version: u8,
    /// 0x1fff if there is no clock.
    pub pcr: u16,
    pub video: Option<(u16, VideoCodec)>,
    pub audio: Vec<Audio>,
    /// The numbers of the encryption systems, each once.
    pub systems: Vec<u16>,
    /// All of them, in the order of the table.
    pub streams: Vec<Stream>,
    pub subtitles: Vec<Subtitle>,
    pub teletext: Option<u16>,
    /// That of the first teletext page.
    pub teletext_language: String,
    /// Where the table with the HbbTV applications is.
    pub applications: Option<u16>,
    /// Component tag and PID: the guide names the tracks of a programme by the tag.
    pub components: Vec<(u8, u16)>,
}

impl Pmt {
    pub fn read(demux: Demux, pid: u16, service: u16, timeout: Duration, cancel: &Cancel) -> Result<Self> {
        let deadline = Instant::now() + timeout;
        let mut reader = SectionReader::open(demux, pid, PMT_TABLE, Some(service))?;
        Self::parse(reader.next(deadline, cancel, "PMT")?)
    }

    pub fn parse(data: &[u8]) -> Result<Self> {
        const BAD: Error = Error::Malformed("PMT");
        let section = section(data).filter(|s| s[0] == PMT_TABLE && s.len() >= 16).ok_or(BAD)?;
        let body = &section[8..section.len() - 4];
        let (common, mut streams) = sized(&body[2..]).ok_or(BAD)?;
        let mut pmt = Self {
            service: u16::from_be_bytes([section[3], section[4]]),
            version: section[5] >> 1 & 0x1f,
            pcr: pid(body[0], body[1]),
            ..Default::default()
        };
        pmt.encryption(common);
        while let [kind, high, low, rest @ ..] = streams {
            let (info, next) = sized(rest).ok_or(BAD)?;
            pmt.stream(*kind, pid(*high, *low), info);
            pmt.streams.push(Stream { kind: *kind, pid: pid(*high, *low), info: info.to_vec() });
            streams = next;
        }
        Ok(pmt)
    }

    pub fn is_scrambled(&self) -> bool {
        !self.systems.is_empty()
    }

    fn encryption(&mut self, info: &[u8]) {
        for (tag, data) in descriptors(info) {
            if let (CA, [high, low, ..]) = (tag, data) {
                let system = u16::from_be_bytes([*high, *low]);
                if !self.systems.contains(&system) {
                    self.systems.push(system);
                }
            }
        }
    }

    fn stream(&mut self, kind: u8, pid: u16, info: &[u8]) {
        self.encryption(info);
        for descriptor in descriptors(info) {
            self.data(kind, pid, descriptor);
        }
        let video = match kind {
            0x01 | 0x02 => Some(VideoCodec::Mpeg2),
            0x1b => Some(VideoCodec::H264),
            0x24 | 0x27 => Some(VideoCodec::Hevc),
            _ => None,
        };
        if let Some(codec) = video {
            self.video = Some((pid, codec));
            return;
        }
        let codec = match kind {
            0x03 | 0x04 => AudioCodec::Mpeg,
            0x0f => AudioCodec::Aac,
            0x11 => AudioCodec::AacLatm,
            0x81 => AudioCodec::Ac3,
            0x82 => AudioCodec::Dts,
            0x83 => AudioCodec::Lpcm,
            0x87 => AudioCodec::Eac3,
            // private data, which only its descriptors explain
            PRIVATE => match descriptors(info).filter_map(described_codec).last() {
                Some(codec) => codec,
                None => return,
            },
            _ => return,
        };
        let audio = describe(pid, codec, info);
        match self.audio.iter_mut().find(|known| known.pid == pid) {
            Some(known) => *known = audio,
            None => self.audio.push(audio),
        }
    }

    /// Everything that comes with picture and sound.
    fn data(&mut self, kind: u8, pid: u16, descriptor: (u8, &[u8])) {
        match descriptor {
            (COMPONENT, [tag, ..]) => self.components.push((*tag, pid)),
            (APPLICATIONS, _) if kind == 0x05 => self.applications = Some(pid),
            (TELETEXT, entries) => {
                self.teletext = Some(pid);
                for &[a, b, c, place, page] in entries.as_chunks::<5>().0 {
                    let language = letters(&[a, b, c]);
                    let magazine = if place & 7 == 0 { 8 } else { u16::from(place & 7) };
                    let page = magazine << 8 | u16::from(page);
                    match place >> 3 {
                        1 => self.teletext_language = language,
                        kind @ (2 | 5) => self.teletext_subtitle(pid, language, page, kind == 5),
                        _ => {}
                    }
                }
            }
            (SUBTITLING, entries) if kind == 0x06 => {
                for &[a, b, c, kind, c1, c2, a1, a2] in entries.as_chunks::<8>().0 {
                    let (language, composition) = (letters(&[a, b, c]), u16::from_be_bytes([c1, c2]));
                    let subtitle =
                        Subtitle::Dvb { pid, language, kind, composition, ancillary: u16::from_be_bytes([a1, a2]) };
                    if !self.subtitles.contains(&subtitle) {
                        self.subtitles.push(subtitle);
                    }
                }
            }
            _ => {}
        }
    }

    /// One for each language, the last one counts.
    fn teletext_subtitle(&mut self, pid: u16, language: String, page: u16, hearing_impaired: bool) {
        let same = |known: &&mut Subtitle| matches!(known, Subtitle::Teletext { .. }) && known.language() == language;
        let place = self.subtitles.iter_mut().find(same);
        let subtitle = Subtitle::Teletext { pid, language: language.clone(), page, hearing_impaired };
        match place {
            Some(known) => *known = subtitle,
            None => self.subtitles.push(subtitle),
        }
    }
}

/// Stream type for private data in PES packets.
const PRIVATE: u8 = 0x06;

const TELETEXT: u8 = 0x56;
const SUBTITLING: u8 = 0x59;
const REGISTRATION: u8 = 0x05;
const CA: u8 = 0x09;
const LANGUAGE: u8 = 0x0a;
const COMPONENT: u8 = 0x52;
const APPLICATIONS: u8 = 0x6f;
const EXTENSION: u8 = 0x7f;
const SUPPLEMENTARY_AUDIO: u8 = 0x06;

fn described_codec((tag, data): (u8, &[u8])) -> Option<AudioCodec> {
    match (tag, data) {
        (0x6a, _) | (REGISTRATION, [b'A', b'C', b'-', b'3', ..]) => Some(AudioCodec::Ac3),
        (0x7a, _) | (REGISTRATION, [b'E', b'A', b'C', b'3', ..]) => Some(AudioCodec::Eac3),
        (0x7b, _) | (REGISTRATION, [b'D', b'T', b'S', b'1'..=b'3', ..]) => Some(AudioCodec::Dts),
        (0x7c, _) => Some(AudioCodec::Aac),
        _ => None,
    }
}

fn letters(code: &[u8]) -> String {
    code.iter().map(|&b| char::from(b)).filter(char::is_ascii_alphabetic).collect()
}

fn describe(pid: u16, codec: AudioCodec, info: &[u8]) -> Audio {
    let mut audio = Audio { pid, codec, language: String::new(), description: false, receiver_mix: false };
    let mut supplementary = None;
    for descriptor in descriptors(info) {
        match descriptor {
            (LANGUAGE, [a, b, c, kind, ..]) => {
                audio.language = letters(&[*a, *b, *c]);
                audio.description |= *kind == 3;
            }
            // EN 300 468, 6.4.11: mix type, editorial class (1 is a description), whether a language follows.
            // Some senders give the language only here and "mis" in the other place.
            (EXTENSION, [SUPPLEMENTARY_AUDIO, flags, rest @ ..]) => {
                audio.description |= flags >> 2 & 0x1f == 1;
                audio.receiver_mix = flags & 0x80 == 0;
                if let (1, Some(code)) = (flags & 1, rest.get(..3)) {
                    supplementary = Some(letters(code));
                }
            }
            _ => {}
        }
    }
    audio.receiver_mix &= audio.description;
    audio.language = supplementary.unwrap_or(audio.language);
    audio
}

/// Splits off a part whose length stands before it in 12 bits.
pub(crate) fn sized(data: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = data.split_at_checked(2)?;
    rest.split_at_checked(usize::from(u16::from_be_bytes([length[0], length[1]]) & 0xfff))
}

/// Tag and content of each descriptor; a cut one ends the list.
pub fn descriptors(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let [tag, length, rest @ ..] = data else { return None };
        let (content, next) = rest.split_at_checked(usize::from(*length))?;
        data = next;
        Some((*tag, content))
    })
}

/// Puts the checksum at the end of a section, for tests.
#[doc(hidden)]
pub fn seal(mut section: Vec<u8>) -> Vec<u8> {
    section.extend(crc32(&section).to_be_bytes());
    section
}

#[cfg(test)]
mod tests {
    use super::section as check;
    use super::*;

    /// A section with the right length and checksum; `head` is the 5 bytes after the length.
    fn section(table: u8, head: [u8; 5], body: &[u8]) -> Vec<u8> {
        let length = (5 + body.len() + 4) as u16 | 0xb000;
        let mut data = vec![table];
        data.extend(length.to_be_bytes());
        data.extend(head);
        data.extend(body);
        seal(data)
    }

    fn stream(kind: u8, pid: u16, info: &[u8]) -> Vec<u8> {
        let mut data = vec![kind];
        data.extend((pid | 0xe000).to_be_bytes());
        data.extend((info.len() as u16 | 0xf000).to_be_bytes());
        data.extend(info);
        data
    }

    fn pmt(common: &[u8], streams: &[Vec<u8>]) -> Vec<u8> {
        let mut body = vec![0xe1, 0x00];
        body.extend((common.len() as u16 | 0xf000).to_be_bytes());
        body.extend(common);
        body.extend(streams.concat());
        section(2, [0x12, 0x34, 0xc1 | 5 << 1, 0, 0], &body)
    }

    #[test]
    fn crc_check_value() {
        assert_eq!(crc32(b"123456789"), 0x0376_e6e7);
    }

    #[test]
    fn damaged_sections_are_refused() {
        let good = section(0, [0, 1, 0xc1, 0, 0], &[0, 1, 0xe1, 0]);
        // what follows the section in the buffer does not matter
        assert_eq!(check(&[&good[..], &[0xff; 9]].concat()), Some(&good[..]));
        for length in 0..good.len() {
            assert_eq!(check(&good[..length]), None);
        }
        let mut flipped = good.clone();
        flipped[9] ^= 1;
        assert_eq!(check(&flipped), None);
        assert_eq!(check(&section(0, [0, 1, 0xc0, 0, 0], &[0, 1, 0xe1, 0])), None);
    }

    #[test]
    fn filter_bytes() {
        let filter = Filter { extension: Some(0x1234), not_version: Some(5), ..Filter::table(0x12, 0x4e) };
        let [value, mask, differ] = filter.bytes();
        assert_eq!(value[..5], [0x4e, 0x12, 0x34, 0x0b, 0]);
        assert_eq!(mask[..5], [0xff, 0xff, 0xff, 0x3f, 0]);
        assert_eq!(differ[..5], [0, 0, 0, 0x3e, 0]);
        assert_eq!(Filter { mask: 0xf0, ..Filter::table(0x12, 0x50) }.bytes()[1][..2], [0xf0, 0]);
    }

    #[test]
    fn pat_programs() {
        let data = section(0, [0x03, 0xfb, 0xc1 | 9 << 1, 1, 2], &[0, 0, 0xe0, 0x10, 0x28, 0x3d, 0xe1, 0x23]);
        let pat = Pat { stream_id: 0x3fb, version: 9, section: 1, last_section: 2, programs: vec![(0x283d, 0x123)] };
        assert_eq!(Pat::parse(&data).unwrap(), pat);
        assert!(Pat::parse(&pmt(&[], &[])).is_err());
    }

    #[test]
    fn pat_in_several_sections() {
        let part = |version, section, programs: &[(u16, u16)]| Pat {
            stream_id: 1,
            version,
            section,
            last_section: 1,
            programs: programs.to_vec(),
        };
        let mut search = Search::new(7);
        assert_eq!(search.add(&part(0, 1, &[(1, 100)])), None);
        assert_eq!(search.add(&part(0, 1, &[(1, 100)])), None);
        // a new version starts over
        assert_eq!(search.add(&part(1, 0, &[(2, 200)])), None);
        assert_eq!(search.add(&part(1, 1, &[(3, 300)])), Some(None));
        assert_eq!(Search::new(3).add(&part(1, 1, &[(3, 300)])), Some(Some(300)));
    }

    #[test]
    fn pmt_streams() {
        let data = pmt(
            &[],
            &[
                stream(0x1b, 0x100, &[0x52, 1, 1]),
                stream(0x03, 0x101, &[LANGUAGE, 4, b'd', b'e', b'u', 0]),
                stream(0x06, 0x102, &[LANGUAGE, 4, b'e', b'n', b'g', 0, 0x6a, 1, 0]),
                stream(0x06, 0x103, &[0x56, 5, b'd', b'e', b'u', 9, 0]),
                stream(0x06, 0x104, &[REGISTRATION, 4, b'E', b'A', b'C', b'3']),
                stream(0x11, 0x105, &[LANGUAGE, 4, b'f', b'r', b'a', 3]),
                stream(0x0f, 0x106, &[]),
            ],
        );
        let pmt = Pmt::parse(&data).unwrap();
        assert_eq!((pmt.service, pmt.version, pmt.pcr), (0x1234, 5, 0x100));
        assert_eq!(pmt.video, Some((0x100, VideoCodec::H264)));
        assert!(!pmt.is_scrambled());
        let audio: Vec<_> = pmt.audio.iter().map(|a| (a.pid, a.codec, a.language.as_str(), a.description)).collect();
        assert_eq!(
            audio,
            [
                (0x101, AudioCodec::Mpeg, "deu", false),
                (0x102, AudioCodec::Ac3, "eng", false),
                (0x104, AudioCodec::Eac3, "", false),
                (0x105, AudioCodec::AacLatm, "fra", true),
                (0x106, AudioCodec::Aac, "", false),
            ]
        );
    }

    #[test]
    fn subtitles_teletext_and_applications() {
        let teletext =
            |entries: &[[u8; 5]]| [&[TELETEXT, entries.len() as u8 * 5], entries.concat().as_slice()].concat();
        let data = pmt(
            &[],
            &[
                stream(
                    0x06,
                    0x200,
                    &teletext(&[
                        [b'd', b'e', b'u', 1 << 3 | 1, 0],
                        [b'd', b'e', b'u', 2 << 3, 0x88],
                        [b'e', b'n', b'g', 5 << 3 | 1, 0x50],
                        [b'd', b'e', b'u', 2 << 3 | 1, 0x51],
                    ]),
                ),
                stream(0x06, 0x201, &[SUBTITLING, 8, b'd', b'e', b'u', 0x10, 0, 1, 0, 2, COMPONENT, 1, 7]),
                // no private data, so it means something else here
                stream(0x05, 0x202, &[SUBTITLING, 8, b'd', b'e', b'u', 0x10, 0, 1, 0, 2, APPLICATIONS, 3, 0, 0, 0]),
            ],
        );
        let pmt = Pmt::parse(&data).unwrap();
        assert_eq!((pmt.teletext, pmt.teletext_language.as_str()), (Some(0x200), "deu"));
        assert_eq!((pmt.applications, pmt.components), (Some(0x202), vec![(7, 0x201)]));
        let text = |language: &str, page, hearing_impaired| Subtitle::Teletext {
            pid: 0x200,
            language: language.into(),
            page,
            hearing_impaired,
        };
        let picture = Subtitle::Dvb { pid: 0x201, language: "deu".into(), kind: 0x10, composition: 1, ancillary: 2 };
        assert_eq!(pmt.subtitles, [text("deu", 0x151, false), text("eng", 0x150, true), picture]);
    }

    #[test]
    fn video_codecs_and_scrambling() {
        let video = |kind| Pmt::parse(&pmt(&[], &[stream(kind, 0x100, &[])])).unwrap().video.map(|v| v.1);
        assert_eq!(video(0x02), Some(VideoCodec::Mpeg2));
        assert_eq!(video(0x24), Some(VideoCodec::Hevc));
        assert_eq!(video(0x05), None);
        let text = |kind, tag| {
            let pmt = Pmt::parse(&pmt(&[], &[stream(kind, 0x100, &[0x52, 1, 1, tag, 0])])).unwrap();
            (pmt.streams[0].is_teletext(), pmt.streams[0].is_subtitle())
        };
        assert_eq!((text(6, 0x56), text(6, 0x59), text(5, 0x56)), ((true, false), (false, true), (false, false)));
        let ca = [CA, 4, 0x18, 0x30, 0xe5, 0x00];
        assert!(Pmt::parse(&pmt(&ca, &[])).unwrap().is_scrambled());
        assert!(Pmt::parse(&pmt(&[], &[stream(2, 0x100, &ca)])).unwrap().is_scrambled());
    }

    #[test]
    fn supplementary_audio() {
        let audio = |flags| {
            let info = [LANGUAGE, 4, b'm', b'i', b's', 0, EXTENSION, 5, SUPPLEMENTARY_AUDIO, flags, b'd', b'e', b'u'];
            Pmt::parse(&pmt(&[], &[stream(0x06, 0x100, &[&info[..], &[0x7a, 0]].concat())])).unwrap().audio.remove(0)
        };
        let whole = audio(0x80 | 1 << 2 | 1);
        assert_eq!((whole.language.as_str(), whole.description, whole.receiver_mix), ("deu", true, false));
        assert!(audio(1 << 2 | 1).receiver_mix);
        let plain = audio(0);
        assert_eq!((plain.language.as_str(), plain.description, plain.receiver_mix), ("mis", false, false));
    }

    #[test]
    fn cut_tables_do_not_panic() {
        let mut streams = stream(0x03, 0x101, &[LANGUAGE, 4, b'd', b'e', b'u', 0]);
        streams[4] = 200;
        assert!(Pmt::parse(&pmt(&[], &[streams])).is_err());
        let short = Pmt::parse(&pmt(&[], &[stream(0x03, 0x101, &[LANGUAGE, 40, b'd'])])).unwrap();
        assert_eq!(short.audio[0].language, "");
    }
}
