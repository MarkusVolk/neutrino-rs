use nn_dvb::psi::{Pmt, Stream};

const VBI_TELETEXT: u8 = 0x46;
const TELETEXT: u8 = 0x56;
const SUBTITLING: u8 = 0x59;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The pages of `dvb::Decoder`.
    Dvb {
        composition: u16,
        ancillary: u16,
    },
    Teletext {
        page: crate::teletext::PageNumber,
    },
}

/// Subtitles that a programme offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub pid: u16,
    /// ISO 639, three letters.
    pub language: String,
    pub hard_of_hearing: bool,
    pub kind: Kind,
}

/// All subtitles, in the order of the PMT.
pub fn tracks(pmt: &Pmt) -> Vec<Track> {
    let mut tracks: Vec<Track> = Vec::new();
    for stream in &pmt.streams {
        let pid = stream.pid;
        let teletext = entries(stream).filter_map(|entry| {
            let hard_of_hearing = match entry.kind {
                2 => false,
                5 => true,
                _ => return None,
            };
            Some(Track { pid, language: entry.language, hard_of_hearing, kind: Kind::Teletext { page: entry.page? } })
        });
        let dvb = stream.descriptors().filter(|&(tag, _)| tag == SUBTITLING && stream.is_subtitle());
        let dvb = dvb.flat_map(|(_, data)| data.as_chunks::<8>().0).map(|entry| Track {
            pid,
            language: language(entry),
            hard_of_hearing: (0x20..0x30).contains(&entry[3]),
            kind: Kind::Dvb {
                composition: u16::from_be_bytes([entry[4], entry[5]]),
                ancillary: u16::from_be_bytes([entry[6], entry[7]]),
            },
        });
        for track in teletext.chain(dvb) {
            if !tracks.contains(&track) {
                tracks.push(track);
            }
        }
    }
    tracks
}

/// The PID of the teletext and its language, which decides about the characters; empty if unknown.
pub fn teletext(pmt: &Pmt) -> Option<(u16, String)> {
    let stream = pmt.streams.iter().find(|stream| stream.is_teletext())?;
    let language = entries(stream).find(|entry| entry.kind == 1).map(|entry| entry.language);
    Some((stream.pid, language.unwrap_or_default()))
}

/// The track to start by itself. `wanted` has the codes of each preferred language, the best one first; DVB subtitles
/// go before teletext, and those for everybody before those for the hard of hearing.
pub fn choose<'a, C: AsRef<str>>(tracks: &'a [Track], wanted: &[Vec<C>]) -> Option<&'a Track> {
    wanted.iter().find_map(|codes| {
        let fits = tracks.iter().filter(|track| codes.iter().any(|code| code.as_ref() == track.language));
        fits.min_by_key(|track| (matches!(track.kind, Kind::Teletext { .. }), track.hard_of_hearing))
    })
}

struct Entry {
    language: String,
    kind: u8,
    page: Option<crate::teletext::PageNumber>,
}

fn entries(stream: &Stream) -> impl Iterator<Item = Entry> {
    let descriptors = stream.descriptors().filter(|&(tag, _)| tag == TELETEXT || tag == VBI_TELETEXT);
    descriptors.flat_map(|(_, data)| data.as_chunks::<5>().0).map(|entry| Entry {
        language: language(entry),
        kind: entry[3] >> 3,
        page: crate::teletext::PageNumber::in_magazine(entry[3] & 7, entry[4]),
    })
}

fn language(entry: &[u8]) -> String {
    entry[..3].iter().map(|&byte| char::from(byte).to_ascii_lowercase()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::teletext::PageNumber;

    fn pmt(streams: Vec<Stream>) -> Pmt {
        let (video, audio) = (None, Vec::new());
        Pmt { service: 1, version: 0, pcr: 0x100, video, audio, scrambled: false, streams, ..Default::default() }
    }

    fn stream(pid: u16, tag: u8, data: &[u8]) -> Stream {
        Stream { kind: 6, pid, info: [&[tag, data.len() as u8], data].concat() }
    }

    fn sample() -> Pmt {
        // initial page 100, subtitles 150 and 850, those for the hard of hearing 151
        let text = b"deu\x09\x00deu\x11\x50eng\x10\x50deu\x29\x51deu\x11\x50";
        let dvb = b"eng\x10\0\x01\0\x02FRA\x20\0\x03\0\x03";
        pmt(vec![stream(0x20, TELETEXT, text), stream(0x21, SUBTITLING, dvb)])
    }

    #[test]
    fn from_the_pmt() {
        let page = |number| Kind::Teletext { page: PageNumber::new(number).unwrap() };
        let track = |pid, language: &str, hard_of_hearing, kind| Track {
            pid,
            language: language.into(),
            hard_of_hearing,
            kind,
        };
        let want = [
            track(0x20, "deu", false, page(0x150)),
            track(0x20, "eng", false, page(0x850)),
            track(0x20, "deu", true, page(0x151)),
            track(0x21, "eng", false, Kind::Dvb { composition: 1, ancillary: 2 }),
            track(0x21, "fra", true, Kind::Dvb { composition: 3, ancillary: 3 }),
        ];
        assert_eq!(tracks(&sample()), want);
        assert_eq!(teletext(&sample()), Some((0x20, "deu".into())));
        assert_eq!(teletext(&pmt(vec![stream(0x20, TELETEXT, b"deu")])), Some((0x20, String::new())));
        assert_eq!(teletext(&pmt(vec![])), None);
    }

    /// GUI-SUB-07
    #[test]
    fn preferred_languages() {
        let tracks = tracks(&sample());
        let pick = |wanted: &[Vec<&str>]| choose(&tracks, wanted).map(|track| (track.pid, track.language.as_str()));
        assert_eq!(pick(&[vec!["eng"], vec!["deu"]]), Some((0x21, "eng")));
        assert_eq!(pick(&[vec!["ita"], vec!["ger", "deu"], vec!["eng"]]), Some((0x20, "deu")));
        assert_eq!((pick(&[vec!["ita"], vec![]]), pick(&[])), (None, None));
        assert!(!choose(&tracks, &[vec!["deu"]]).unwrap().hard_of_hearing);
    }
}
