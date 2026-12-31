//! Cuts what a station sends into songs.

use super::frames::{Frame, Kind, ogg_content, ogg_title};
use std::fs::{self, File};
use std::io::{BufWriter, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Kept free for the names in front of the sound.
const TAG: usize = 1024;
/// What is shorter is no song but something between them.
const SHORT: Duration = Duration::from_secs(45);
/// Where the comments of an Ogg stream are, if there are any.
const COMMENTS: usize = 1 << 16;

/// How the files are named.
#[derive(Clone, Debug)]
pub struct Names {
    pub directory: PathBuf,
    pub station: String,
    /// For what has no title.
    pub plain: String,
    /// Stands behind a song without its beginning or its end.
    pub unfinished: String,
}

struct Piece {
    file: BufWriter<File>,
    title: String,
    length: Duration,
    bytes: u64,
    has_beginning: bool,
    /// The first pages of an Ogg stream until its name is found.
    head: Vec<u8>,
}

pub struct Songs {
    kind: Kind,
    names: Names,
    /// What is on its way to the next frame.
    rest: Vec<u8>,
    in_step: bool,
    piece: Option<Piece>,
    /// Counts from the next frame on.
    next: Option<String>,
    /// The next piece begins where a song does.
    at_beginning: bool,
    has_titles: bool,
    pub kept: usize,
}

impl Songs {
    pub fn new(kind: Kind, names: Names) -> Self {
        Self {
            kind,
            names,
            rest: Vec::new(),
            in_step: false,
            piece: None,
            next: None,
            at_beginning: false,
            has_titles: false,
            kept: 0,
        }
    }

    /// What the station says it plays.
    pub fn title(&mut self, title: &str) {
        let title = if title.eq_ignore_ascii_case(&self.names.station) { "" } else { title.trim() };
        if !self.has_titles {
            if title.is_empty() {
                return;
            }
            // that of the song that was on already
            self.has_titles = true;
            if let Some(piece) = &mut self.piece {
                title.clone_into(&mut piece.title);
                return;
            }
        }
        let known = self.next.as_deref().or(self.piece.as_ref().map(|piece| piece.title.as_str()));
        if known != Some(title) {
            self.next = Some(title.to_owned());
        }
    }

    pub fn sound(&mut self, data: &[u8]) -> Result<()> {
        self.rest.extend_from_slice(data);
        let mut rest = std::mem::take(&mut self.rest);
        let mut at = 0;
        loop {
            match self.kind.frame(&rest[at..]) {
                Frame::Whole { bytes, length, begins } => {
                    // two in a row are no accident
                    match self.kind.frame(&rest[at + bytes..]) {
                        Frame::Nothing if !self.in_step => {
                            at += 1;
                            continue;
                        }
                        Frame::More if !self.in_step && rest.len() < at + bytes + 4 => break,
                        _ => self.in_step = true,
                    }
                    self.frame(&rest[at..at + bytes], length, begins)?;
                    at += bytes;
                }
                Frame::More => break,
                Frame::Nothing => {
                    self.in_step = false;
                    at += 1;
                }
            }
        }
        rest.drain(..at);
        self.rest = rest;
        Ok(())
    }

    fn frame(&mut self, frame: &[u8], length: Duration, begins: bool) -> Result<()> {
        let is_fresh = self.piece.as_ref().is_none_or(|piece| piece.bytes == 0);
        if self.next.is_some() || begins && !is_fresh {
            self.finish(true)?;
        }
        if self.piece.is_none() {
            self.begin()?;
        }
        let Some(piece) = &mut self.piece else { return Ok(()) };
        piece.file.write_all(frame)?;
        piece.bytes += frame.len() as u64;
        piece.length += length;
        if self.kind == Kind::Ogg && piece.title.is_empty() && piece.bytes < COMMENTS as u64 {
            piece.head.extend_from_slice(ogg_content(frame));
            if let Some(title) = ogg_title(&piece.head) {
                piece.title = title;
                self.has_titles |= !piece.title.is_empty();
            }
        }
        Ok(())
    }

    fn part(&self) -> PathBuf {
        self.names.directory.join(format!(".{}.part", self.names.plain))
    }

    fn begin(&mut self) -> Result<()> {
        let mut file = BufWriter::new(File::create(self.part())?);
        if self.kind != Kind::Ogg {
            file.write_all(&[0; TAG])?;
        }
        self.piece = Some(Piece {
            file,
            title: self.next.take().unwrap_or_default(),
            length: Duration::ZERO,
            bytes: 0,
            has_beginning: std::mem::take(&mut self.at_beginning),
            head: Vec::new(),
        });
        Ok(())
    }

    /// Nothing follows, or not without a gap.
    pub fn end(&mut self) -> Result<()> {
        self.rest.clear();
        self.in_step = false;
        self.finish(false)?;
        self.at_beginning = false;
        Ok(())
    }

    fn finish(&mut self, has_end: bool) -> Result<()> {
        self.at_beginning = has_end;
        let Some(mut piece) = self.piece.take() else { return Ok(()) };
        if self.kind != Kind::Ogg {
            let tag = tag(&piece.title, &self.names.station);
            piece.file.seek(SeekFrom::Start(0))?;
            piece.file.write_all(&tag)?;
        }
        piece.file.flush()?;
        let part = self.part();
        // an Ogg page does not say how long it is; this is what 128 kbit/s make of it
        let length = if self.kind == Kind::Ogg { Duration::from_secs(piece.bytes / 16_000) } else { piece.length };
        let is_song = !piece.title.is_empty() || !self.has_titles;
        let goes = piece.bytes == 0 || (has_end || self.kept > 0) && (!is_song || length < SHORT);
        let into = if goes { None } else { self.place(&piece.title, piece.has_beginning && has_end, piece.bytes) };
        match into {
            Some(path) => {
                fs::rename(&part, path)?;
                self.kept += 1;
            }
            None => fs::remove_file(&part)?,
        }
        Ok(())
    }

    /// None if the song is there already.
    fn place(&self, title: &str, is_whole: bool, bytes: u64) -> Option<PathBuf> {
        let ending = self.kind.ending();
        let place = |name: &str| self.names.directory.join(format!("{name}{ending}"));
        if title.is_empty() {
            let numbers = (2..).map(|number| format!("{}_{number}", self.names.plain));
            return std::iter::once(self.names.plain.clone()).chain(numbers).map(|n| place(&n)).find(|p| !p.exists());
        }
        let name = file_name(title);
        let whole = place(&name);
        if whole.exists() {
            return None;
        }
        if is_whole {
            return Some(whole);
        }
        let path = place(&format!("{name} ({})", self.names.unfinished));
        let is_more = fs::metadata(&path).map_or(true, |old| old.len() < bytes);
        is_more.then_some(path)
    }
}

/// As it is, without what a file name must not have, also on other systems.
pub fn file_name(text: &str) -> String {
    let bad = |c: char| "/\\:*?\"<>|".contains(c) || c.is_control();
    let name: String = text.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    let name = name.trim().trim_start_matches('.');
    let name = name[..name.floor_char_boundary(180)].trim_end_matches(['.', ' ']);
    if name.is_empty() { "_".to_owned() } else { name.to_owned() }
}

/// ID3, filled up to its size.
fn tag(title: &str, station: &str) -> Vec<u8> {
    let (by, name) = title.split_once(" - ").unwrap_or(("", title));
    // 28 bits, seven in a byte
    let size = |size: usize| [21, 14, 7, 0].map(|by| (size >> by & 0x7f) as u8);
    let mut tag = b"ID3\x04\x00\x00".to_vec();
    tag.extend(size(TAG - 10));
    for (key, text) in [("TPE1", by), ("TIT2", name), ("TALB", station)] {
        let text = text.trim();
        let text = &text[..text.floor_char_boundary(250)];
        if !text.is_empty() {
            tag.extend(key.as_bytes());
            tag.extend(size(text.len() + 1));
            // no flags, and UTF-8
            tag.extend([0, 0, 3]);
            tag.extend(text.as_bytes());
        }
    }
    tag.resize(TAG, 0);
    tag
}

/// What a broken-off recording of this station has left.
pub fn clean(directory: &Path) {
    for entry in fs::read_dir(directory).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') && name.ends_with(".part") {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dir;

    /// So many seconds of silence with 128 kbit/s.
    fn sound(seconds: usize) -> Vec<u8> {
        let mut frame = vec![0xff, 0xfb, 0x90, 0];
        frame.resize(417, 0);
        frame.repeat(seconds * 1000 / 26)
    }

    fn songs(dir: &Dir) -> Songs {
        let names = Names {
            directory: dir.path(""),
            station: "Radio One".into(),
            plain: "Radio One 20330508".into(),
            unfinished: "part".into(),
        };
        Songs::new(Kind::Mpeg, names)
    }

    #[test]
    fn each_song_has_a_file() {
        let dir = Dir::new("songs");
        let mut s = songs(&dir);
        s.sound(b"rest of a frame").unwrap();
        s.sound(&sound(10)).unwrap();
        // the title comes a little after the sound
        s.title("One - First");
        s.sound(&sound(60)).unwrap();
        s.title("One - First");
        s.title("Two/Three - Second?");
        for part in sound(100).chunks(1000) {
            s.sound(part).unwrap();
        }
        s.title("Radio One");
        s.sound(&sound(60)).unwrap();
        s.title("Jingle");
        s.sound(&sound(5)).unwrap();
        s.title("Three - Third");
        s.sound(&sound(50)).unwrap();
        s.end().unwrap();
        s.end().unwrap();
        assert_eq!(s.kept, 3);
        assert_eq!(dir.names(), ["One - First (part).mp3", "Three - Third (part).mp3", "Two_Three - Second_.mp3"]);
        let file = fs::read(dir.path("Two_Three - Second_.mp3")).unwrap();
        assert!(file.starts_with(b"ID3\x04"));
        let has = |text: &[u8]| file[..TAG].windows(text.len()).any(|part| part == text);
        assert!(has(b"TPE1\0\0\0\x0a\0\0\x03Two/Three") && has(b"\x03Second?") && has(b"\x03Radio One"));
        assert_eq!(&file[TAG..TAG + 4], [0xff, 0xfb, 0x90, 0]);
        assert_eq!((file.len() - TAG) % 417, 0);

        // the same song once more is not kept, and what was a part becomes a whole
        let mut s = songs(&dir);
        for title in ["x", "Two/Three - Second?", "One - First", "x"] {
            s.title(title);
            s.sound(&sound(60)).unwrap();
        }
        assert_eq!(s.kept, 2);
        assert_eq!(dir.names().len(), 6);
        assert!(dir.names().contains(&"One - First.mp3".to_owned()));
        s.end().unwrap();
        clean(&dir.path(""));
        assert_eq!(dir.names().len(), 5);
    }

    #[test]
    fn a_station_that_names_nothing() {
        let dir = Dir::new("plain");
        for _ in 0..2 {
            let mut s = songs(&dir);
            s.title("Radio One");
            s.sound(&sound(10)).unwrap();
            s.end().unwrap();
            assert_eq!(s.kept, 1);
        }
        assert_eq!(dir.names(), ["Radio One 20330508.mp3", "Radio One 20330508_2.mp3"]);
        assert_eq!(file_name("..a: b. "), "a_ b");
        assert_eq!(file_name(""), "_");
    }
}
