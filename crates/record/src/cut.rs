//! Cuts recordings at their marks. A part starts and ends with a whole picture, and the times go on from one part to the
//! next, so that the length of the new film and jumps in it are right.

use crate::MovieInfo;
use crate::names::{free_base, with_suffix};
use nn_dvb::psi::{Pat, Pmt};
use nn_dvb::ts::PACKET;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{BufWriter, Error, ErrorKind, Read, Result, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

const BLOCK: usize = 4096 * PACKET;
/// How much is looked at for the tables and the first time.
const HEAD: usize = 16 * BLOCK;
/// The time runs with 90 kHz in 33 bits.
const SECOND: u64 = 90_000;
const TIMES: u64 = (1 << 33) - 1;
/// Whole pictures are never further apart in what is broadcast.
const PICTURES: u64 = 10 * SECOND;

const NULL: u16 = 0x1fff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    /// A new film without the marked parts, and without what is before the start and after the end.
    Without,
    /// A new film of the marked parts.
    Parts,
    /// One for each of them.
    Several,
    /// The film itself, without what is after its end.
    Shorten,
}

/// Seconds, up to the end of the film without a second one.
type Part = (u32, Option<u32>);

/// What each new film consists of.
fn films(info: &MovieInfo, way: Way) -> Vec<Vec<Part>> {
    let breaks = info.bookmarks.iter().filter(|mark| mark.jump > 0);
    let mut marked: Vec<_> = breaks.map(|m| (m.position, m.position.saturating_add_signed(m.jump))).collect();
    marked.sort_unstable();
    match way {
        Way::Several => marked.into_iter().map(|(from, to)| vec![(from, Some(to))]).collect(),
        Way::Parts if marked.is_empty() => Vec::new(),
        Way::Parts => vec![marked.into_iter().map(|(from, to)| (from, Some(to))).collect()],
        Way::Shorten => Vec::new(),
        Way::Without if marked.is_empty() && info.start == 0 && info.end == 0 => Vec::new(),
        Way::Without => {
            let end = (info.end > 0).then_some(info.end);
            let (mut at, mut parts) = (info.start, Vec::new());
            for (from, to) in marked {
                if from > at {
                    parts.push((at, Some(end.map_or(from, |end| end.min(from)))));
                }
                at = at.max(to);
            }
            parts.push((at, end));
            parts.retain(|(from, to)| to.is_none_or(|to| to > *from));
            if parts.is_empty() { Vec::new() } else { vec![parts] }
        }
    }
}

fn bad(why: &str) -> Error {
    Error::new(ErrorKind::InvalidData, why)
}

fn pid(packet: &[u8]) -> u16 {
    u16::from_be_bytes([packet[1], packet[2]]) & NULL
}

fn starts(packet: &[u8]) -> bool {
    packet[1] & 0x40 != 0
}

/// Where the payload is; None without one.
fn payload(packet: &[u8]) -> Option<usize> {
    let at = if packet[3] & 0x20 == 0 { 4 } else { 5 + usize::from(packet[4]) };
    (packet[3] & 0x10 != 0 && at < PACKET).then_some(at)
}

fn clock(packet: &[u8]) -> Option<u64> {
    let has = packet[3] & 0x20 != 0 && packet[4] >= 7 && packet[5] & 0x10 != 0;
    has.then(|| {
        let high = u32::from_be_bytes([packet[6], packet[7], packet[8], packet[9]]);
        u64::from(high) << 1 | u64::from(packet[10] >> 7)
    })
}

fn set_clock(packet: &mut [u8], time: u64) {
    packet[6..10].copy_from_slice(&((time >> 1) as u32).to_be_bytes());
    packet[10] = packet[10] & 0x7f | ((time & 1) as u8) << 7;
}

/// The five bytes of a time in the header of a PES packet.
fn stamp(bytes: &[u8]) -> u64 {
    let [a, b, c, d, e] = [0, 1, 2, 3, 4].map(|i| u64::from(bytes[i]));
    (a >> 1 & 7) << 30 | b << 22 | (c >> 1) << 15 | d << 7 | e >> 1
}

fn set_stamp(bytes: &mut [u8], time: u64) {
    bytes[0] = bytes[0] & 0xf1 | ((time >> 30 & 7) as u8) << 1;
    bytes[1] = (time >> 22) as u8;
    bytes[2] = (time >> 14) as u8 | 1;
    bytes[3] = (time >> 7) as u8;
    bytes[4] = (time << 1) as u8 | 1;
}

/// Whether a picture starts here that needs no other one.
fn is_whole(packet: &[u8]) -> bool {
    if !starts(packet) {
        return false;
    }
    if packet[3] & 0x20 != 0 && packet[4] > 0 && packet[5] & 0x40 != 0 {
        return true;
    }
    // scrambled ones cannot be looked into
    let Some(at) = payload(packet).filter(|_| packet[3] & 0xc0 == 0) else { return false };
    let codes = packet[at..].windows(4).filter(|w| w[..3] == [0, 0, 1]).map(|w| w[3]);
    // the parameters of MPEG-2, of H.264 and of HEVC, which are sent with such pictures only
    codes.skip(1).any(|code| code == 0xb3 || matches!(code, 0x67 | 0x47 | 0x27) || matches!(code, 0x40 | 0x42))
}

struct Movie {
    file: File,
    size: u64,
    /// Before the first packet.
    offset: u64,
    /// The packets with the tables.
    tables: Vec<u8>,
    clock_pid: u16,
    first: u64,
    video: Option<u16>,
}

impl Movie {
    fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path)?;
        let size = file.metadata()?.len();
        let mut head = Vec::new();
        Read::by_ref(&mut file).take(HEAD as u64).read_to_end(&mut head)?;
        let is_start = |at: &usize| (0..3).all(|i| head.get(at + i * PACKET) == Some(&0x47));
        let offset = (0..PACKET).find(is_start).ok_or_else(|| bad("no transport stream"))?;
        let packets = || head[offset..].as_chunks::<PACKET>().0.iter().map(<[u8; PACKET]>::as_slice);
        let found = packets().find_map(|p| Some((pid(p), clock(p)?)));
        let (clock_pid, first) = found.ok_or_else(|| bad("no clock"))?;
        let program = table(packets(), 0).and_then(|data| Pat::parse(&data).ok());
        let table_pid = program.and_then(|pat| pat.programs.iter().find(|(service, _)| *service != 0).map(|p| p.1));
        let table_pid = table_pid.ok_or_else(|| bad("no PAT"))?;
        let pmt = table(packets(), table_pid).and_then(|data| Pmt::parse(&data).ok()).ok_or_else(|| bad("no PMT"))?;
        let of_tables = |p: &&[u8]| [0, table_pid].contains(&pid(p));
        // the first of each, as many as the tables take
        let mut tables = Vec::new();
        for wanted in [0, table_pid] {
            let mut own = packets().filter(of_tables).filter(|p| pid(p) == wanted).skip_while(|p| !starts(p));
            tables.extend(own.next().into_iter().flatten());
            tables.extend(own.take_while(|p| !starts(p)).flatten());
        }
        Ok(Self { file, size, offset: offset as u64, tables, clock_pid, first, video: pmt.video.map(|v| v.0) })
    }

    fn packets(&self) -> u64 {
        (self.size - self.offset) / PACKET as u64
    }

    fn place(&self, packet: u64) -> u64 {
        self.offset + packet * PACKET as u64
    }

    /// Calls `each` with the number of a packet and itself until it answers.
    fn walk<T>(&mut self, from: u64, mut each: impl FnMut(&Self, u64, &[u8]) -> Option<T>) -> Result<Option<T>> {
        let mut buffer = vec![0; BLOCK];
        let (mut at, all) = (from, self.packets());
        while at < all {
            let count = ((all - at) as usize).min(BLOCK / PACKET);
            let data = &mut buffer[..count * PACKET];
            self.file.seek(SeekFrom::Start(self.place(at)))?;
            self.file.read_exact(data)?;
            for (i, packet) in data.as_chunks::<PACKET>().0.iter().enumerate() {
                if let Some(found) = each(self, at + i as u64, packet) {
                    return Ok(Some(found));
                }
            }
            at += count as u64;
        }
        Ok(None)
    }

    /// The time since the start of the film.
    fn since(&self, clock: u64) -> u64 {
        clock.wrapping_sub(self.first) & TIMES
    }

    /// The first time from this packet on.
    fn time(&mut self, from: u64) -> Result<Option<u64>> {
        self.walk(from, |movie, _, packet| {
            clock(packet).filter(|_| pid(packet) == movie.clock_pid).map(|clock| movie.since(clock))
        })
    }

    /// A packet not after this time, but close to it.
    fn near(&mut self, time: u64) -> Result<u64> {
        let (mut low, mut high) = (0, self.packets());
        while high - low > (BLOCK / PACKET) as u64 {
            let middle = low.midpoint(high);
            match self.time(middle)? {
                // a clock that runs back a little at the start is before all
                Some(found) if found <= time || found > TIMES / 2 => low = middle,
                _ => high = middle,
            }
        }
        Ok(low)
    }

    /// The last whole picture up to this time.
    fn start_of(&mut self, seconds: u32) -> Result<u64> {
        let time = u64::from(seconds) * SECOND;
        if time == 0 {
            return Ok(0);
        }
        let near = self.near(time.saturating_sub(PICTURES))?;
        let Some(video) = self.video else { return self.near(time) };
        let mut last = None;
        self.walk(near, |movie, at, packet| {
            let now = clock(packet).filter(|_| pid(packet) == movie.clock_pid);
            if now.is_some_and(|now| movie.since(now) > time && movie.since(now) < TIMES / 2) {
                return Some(());
            }
            if pid(packet) == video && is_whole(packet) {
                last = Some(at);
            }
            None
        })?;
        last.map_or_else(|| self.near(time), Ok)
    }

    /// The first one from this time on, or the end of the film.
    fn end_of(&mut self, seconds: u32) -> Result<u64> {
        let from = self.near(u64::from(seconds) * SECOND)?;
        let Some(video) = self.video else { return Ok(from) };
        let time = u64::from(seconds) * SECOND;
        let (mut there, mut end) = (false, None);
        self.walk(from, |movie, at, packet| {
            if let Some(clock) = clock(packet).filter(|_| pid(packet) == movie.clock_pid) {
                let now = movie.since(clock);
                there |= now >= time;
                // no such picture for a long time
                end = (now > time + 2 * PICTURES).then_some(at);
            }
            if there && pid(packet) == video && is_whole(packet) { Some(at) } else { end }
        })
        .map(|found| found.unwrap_or(self.packets()))
    }
}

/// The first section with this PID, with what is behind it.
fn table<'a>(packets: impl Iterator<Item = &'a [u8]>, of: u16) -> Option<Vec<u8>> {
    let mut data = Vec::new();
    for packet in packets.filter(|p| pid(p) == of) {
        let Some(at) = payload(packet) else { continue };
        match (starts(packet), data.is_empty()) {
            (true, true) => data.extend(packet.get(at + 1 + usize::from(packet[at])..)?),
            (false, false) => data.extend(&packet[at..]),
            (true, false) => break,
            (false, true) => continue,
        }
        let length = usize::from(u16::from_be_bytes([*data.get(1)?, *data.get(2)?]) & 0xfff) + 3;
        if data.len() >= length {
            break;
        }
    }
    (!data.is_empty()).then_some(data)
}

/// Makes one stream of several parts.
struct Joiner {
    /// What is added to the times.
    shift: u64,
    /// The PIDs of which the part has had the start of something.
    begun: Option<HashSet<u16>>,
    /// The last number of each PID.
    numbers: Vec<Option<u8>>,
}

impl Joiner {
    /// Changes a packet for its new place; false if it is of no use there.
    fn take(&mut self, packet: &mut [u8]) -> bool {
        let pid = pid(packet);
        if packet[0] != 0x47 || pid == NULL {
            return false;
        }
        let start = payload(packet);
        if let (Some(begun), Some(_)) = (&mut self.begun, start)
            && !begun.contains(&pid)
        {
            if !starts(packet) {
                return false;
            }
            begun.insert(pid);
        }
        let last = &mut self.numbers[usize::from(pid)];
        let number = match (*last, start) {
            (None, _) => packet[3] & 15,
            // it counts what has a payload
            (Some(last), None) => last,
            (Some(last), Some(_)) => (last + 1) & 15,
        };
        *last = Some(number);
        packet[3] = packet[3] & 0xf0 | number;
        if self.shift == 0 {
            return true;
        }
        if let Some(time) = clock(packet) {
            set_clock(packet, (time + self.shift) & TIMES);
        }
        let Some(at) = start.filter(|_| starts(packet) && packet[3] & 0xc0 == 0) else { return true };
        let pes = &mut packet[at..];
        // those of video, sound and private data have such a header
        let has_header = pes.len() >= 14 && pes[..3] == [0, 0, 1] && matches!(pes[3], 0xbd | 0xc0..=0xef | 0xfd);
        if has_header && pes[6] & 0xc0 == 0x80 {
            if pes[7] & 0x80 != 0 {
                let time = stamp(&pes[9..]);
                set_stamp(&mut pes[9..], (time + self.shift) & TIMES);
            }
            if pes[7] & 0xc0 == 0xc0 && pes.len() >= 19 {
                let time = stamp(&pes[14..]);
                set_stamp(&mut pes[14..], (time + self.shift) & TIMES);
            }
        }
        true
    }
}

/// Packets from the first to before the second.
type Range = (u64, u64);

/// What is done of all there is to do.
struct Progress<'a> {
    done: u64,
    all: u64,
    tell: &'a dyn Fn(u32),
    stop: &'a AtomicBool,
}

impl Movie {
    fn ranges(&mut self, parts: &[Part]) -> Result<Vec<Range>> {
        let mut ranges: Vec<Range> = Vec::new();
        for (from, to) in parts {
            let from = self.start_of(*from)?;
            let to = to.map_or(Ok(self.packets()), |to| self.end_of(to))?;
            // what is left between two breaks may be shorter than from one whole picture to the next
            let from = ranges.last().map_or(from, |last| last.1.max(from));
            if to > from {
                ranges.push((from, to));
            }
        }
        Ok(ranges)
    }

    fn write(&mut self, ranges: &[Range], to: &Path, progress: &mut Progress) -> Result<()> {
        let mut out = BufWriter::with_capacity(BLOCK, File::create(to)?);
        let mut joiner = Joiner { shift: 0, begun: None, numbers: vec![None; 1 << 13] };
        let mut buffer = vec![0; BLOCK];
        // how much of the new film is written, in its time
        let mut length = 0u64;
        for &(from, end) in ranges {
            let (start, stop) = (self.time(from)?.unwrap_or(0), self.time(end)?);
            if from > 0 {
                if length == 0 {
                    for packet in self.tables.clone().as_chunks_mut::<PACKET>().0 {
                        joiner.take(packet);
                        out.write_all(packet)?;
                    }
                }
                joiner.begun = Some(HashSet::new());
            }
            joiner.shift = length.wrapping_sub(start) & TIMES;
            length += stop.map_or(0, |stop| stop.wrapping_sub(start) & TIMES);
            let mut at = from;
            while at < end {
                if progress.stop.load(Relaxed) {
                    return Err(ErrorKind::Interrupted.into());
                }
                let count = ((end - at) as usize).min(BLOCK / PACKET);
                let data = &mut buffer[..count * PACKET];
                self.file.seek(SeekFrom::Start(self.place(at)))?;
                self.file.read_exact(data)?;
                for packet in data.as_chunks_mut::<PACKET>().0 {
                    if joiner.take(packet) {
                        out.write_all(packet)?;
                    }
                }
                at += count as u64;
                progress.done += count as u64;
                (progress.tell)((progress.done * 100 / progress.all.max(1)) as u32);
            }
        }
        out.into_inner()?.sync_all()
    }
}

/// What is known about the new film.
fn about(info: &MovieInfo, parts: &[Part], seconds: u32) -> MovieInfo {
    let (mut marks, mut before) = (Vec::new(), 0);
    for (from, to) in parts {
        let inside = |at: u32| at >= *from && to.is_none_or(|to| at < to);
        for mark in info.bookmarks.iter().filter(|mark| mark.jump <= 0 && inside(mark.position)) {
            let mut mark = mark.clone();
            mark.position = (mark.position - from + before).max(1);
            marks.push(mark);
        }
        before += to.map_or(0, |to| to - from);
    }
    let minutes = (seconds + 30) / 60;
    MovieInfo { minutes, start: 0, end: 0, stopped_at: 0, last_played: 0, bookmarks: marks, ..info.clone() }
}

/// Returns the new films, or the film itself if it was shortened. `tell` gets the percentage; a set `stop` ends it with
/// `Interrupted`, and what is not finished is gone then.
pub fn cut(path: &Path, way: Way, tell: &dyn Fn(u32), stop: &AtomicBool) -> Result<Vec<PathBuf>> {
    let info = MovieInfo::load(path)?.unwrap_or_default();
    let modified = fs::metadata(path)?.modified()?;
    let mut movie = Movie::open(path)?;
    if way == Way::Shorten {
        return shorten(path, &info, &mut movie, modified).map(|()| vec![path.to_owned()]);
    }
    let films = films(&info, way);
    let ranges = films.iter().map(|parts| movie.ranges(parts)).collect::<Result<Vec<_>>>()?;
    if ranges.iter().all(Vec::is_empty) {
        return Err(Error::new(ErrorKind::NotFound, "no marks"));
    }
    let all = ranges.iter().flatten().map(|(from, to)| to - from).sum();
    let mut progress = Progress { done: 0, all, tell, stop };
    let base = path.with_extension("");
    // no other list of films takes it for one until it is whole
    let unfinished = with_suffix(&base, ".cut");
    let mut new = Vec::new();
    for (parts, ranges) in films.iter().zip(&ranges).filter(|(_, ranges)| !ranges.is_empty()) {
        let written = movie.write(ranges, &unfinished, &mut progress).and_then(|()| {
            let base = free_base(&base, "").ok_or(ErrorKind::AlreadyExists)?;
            let target = with_suffix(&base, ".ts");
            let seconds = Movie::open(&unfinished)?.length()?;
            File::options().append(true).open(&unfinished)?.set_modified(modified)?;
            about(&info, parts, seconds).save(&target)?;
            for cover in crate::library::COVERS {
                // without a cover the film is as good
                let _ = fs::copy(path.with_extension(cover), target.with_extension(cover));
            }
            fs::rename(&unfinished, &target)?;
            Ok(target)
        });
        match written {
            Ok(target) => new.push(target),
            Err(e) => {
                let _ = fs::remove_file(&unfinished);
                return Err(e);
            }
        }
    }
    Ok(new)
}

impl Movie {
    fn length(&mut self) -> Result<u32> {
        let mut last = 0;
        let from = self.packets().saturating_sub((HEAD / PACKET) as u64);
        self.walk(from, |movie, _, packet| {
            if let Some(clock) = clock(packet).filter(|_| pid(packet) == movie.clock_pid) {
                last = movie.since(clock);
            }
            None::<()>
        })?;
        Ok((last / SECOND) as u32)
    }
}

fn shorten(path: &Path, info: &MovieInfo, movie: &mut Movie, modified: std::time::SystemTime) -> Result<()> {
    if info.end == 0 {
        return Err(Error::new(ErrorKind::NotFound, "no mark for the end"));
    }
    let end = movie.end_of(info.end)?;
    let file = File::options().write(true).open(path)?;
    file.set_len(movie.place(end))?;
    file.set_modified(modified)?;
    let minutes = (info.end + 30) / 60;
    MovieInfo::update(path, MovieInfo::default, |info| {
        let end = std::mem::take(&mut info.end);
        info.minutes = minutes;
        info.bookmarks.retain(|mark| mark.position < end);
        if info.stopped_at >= end {
            info.stopped_at = 0;
        }
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::Bookmark;
    use crate::testing::Dir;
    use nn_dvb::psi::Stream;

    const VIDEO: u16 = 0x100;
    const SOUND: u16 = 0x101;

    fn mark(position: u32, jump: i32) -> Bookmark {
        Bookmark { position, jump, name: "x".into() }
    }

    /// A film with a picture and a sound each second; every second picture is a whole one. The clock starts shortly
    /// before it runs over.
    fn film(path: &Path, seconds: u32) {
        let streams = [(0x1b, VIDEO), (4, SOUND)].map(|(kind, pid)| Stream { kind, pid, info: Vec::new() });
        let mut data = crate::tables(&streams, VIDEO);
        for second in 0..seconds {
            for (at, of) in [VIDEO, SOUND, VIDEO, SOUND].into_iter().enumerate() {
                let time = TIMES - 5 * SECOND + u64::from(second) * SECOND;
                let mut packet = vec![0xff; PACKET];
                packet[..4].copy_from_slice(&[
                    0x47,
                    (of >> 8) as u8,
                    of as u8,
                    0x10 | (second * 2 + at as u32 / 2) as u8 & 15,
                ]);
                let mut body = 4;
                if at < 2 {
                    packet[1] |= 0x40;
                    if of == VIDEO {
                        packet[3] |= 0x20;
                        packet[4..12].copy_from_slice(&[7, 0x10, 0, 0, 0, 0, 0x7e, 0]);
                        set_clock(&mut packet, time & TIMES);
                        body = 12;
                    }
                    packet[body..body + 9].copy_from_slice(&[
                        0,
                        0,
                        1,
                        if of == VIDEO { 0xe0 } else { 0xc0 },
                        0,
                        0,
                        0x80,
                        0x80,
                        5,
                    ]);
                    packet[body + 9] = 0x21;
                    set_stamp(&mut packet[body + 9..], (time + 9000) & TIMES);
                    let code = if second % 2 == 0 { 0x67 } else { 0x41 };
                    packet[body + 14..body + 18].copy_from_slice(&[0, 0, 1, code]);
                }
                // which second it is
                packet[180..184].copy_from_slice(&second.to_be_bytes());
                data.extend(packet);
            }
        }
        fs::write(path, data).unwrap();
    }

    /// The seconds the pictures and sounds of a film were made in, having looked whether times and numbers go on.
    fn look(path: &Path) -> Vec<u32> {
        let data = fs::read(path).unwrap();
        let mut movie = Movie::open(path).unwrap();
        assert_eq!(movie.video, Some(VIDEO));
        let first = movie.first;
        let (mut seconds, mut numbers) = (Vec::new(), std::collections::HashMap::new());
        for packet in data.chunks(PACKET).filter(|p| [VIDEO, SOUND].contains(&pid(p))) {
            let number = packet[3] & 15;
            if let Some(last) = numbers.insert(pid(packet), number) {
                assert_eq!(number, (last + 1) & 15);
            }
            if starts(packet) {
                let at = payload(packet).unwrap();
                let time = stamp(&packet[at + 9..]).wrapping_sub(first) & TIMES;
                let second = u32::from_be_bytes(packet[180..184].try_into().unwrap());
                if pid(packet) == VIDEO {
                    assert_eq!(clock(packet).map(|clock| movie.since(clock)), Some(time - 9000));
                    assert_eq!(time - 9000, seconds.len() as u64 * SECOND);
                    seconds.push(second);
                } else {
                    assert_eq!(seconds.last(), Some(&second));
                }
            }
        }
        assert_eq!(movie.length().unwrap() as usize, seconds.len() - 1);
        seconds
    }

    #[test]
    fn times_in_packets() {
        let mut bytes = [0x31, 0, 1, 0, 1];
        for time in [0, 1, 0x1_2345_6789, TIMES] {
            set_stamp(&mut bytes, time);
            assert_eq!((stamp(&bytes), bytes[0] & 0xf1, bytes[2] & 1, bytes[4] & 1), (time, 0x31, 1, 1));
        }
        let mut packet = [0; PACKET];
        packet[3..6].copy_from_slice(&[0x30, 7, 0x10]);
        for time in [0, 1, 0x1_2345_6789, TIMES] {
            set_clock(&mut packet, time);
            assert_eq!(clock(&packet), Some(time));
        }
    }

    #[test]
    fn what_is_kept() {
        let mut info = MovieInfo { bookmarks: vec![mark(50, 20), mark(5, 0), mark(20, 10)], ..Default::default() };
        assert_eq!(films(&info, Way::Without), [[(0, Some(20)), (30, Some(50)), (70, None)]]);
        assert_eq!(films(&info, Way::Parts), [[(20, Some(30)), (50, Some(70))]]);
        assert_eq!(films(&info, Way::Several).len(), 2);
        (info.start, info.end) = (25, 60);
        assert_eq!(films(&info, Way::Without), [[(30, Some(50))]]);
        info.bookmarks.clear();
        assert_eq!(films(&info, Way::Without), [[(25, Some(60))]]);
        assert!(films(&info, Way::Parts).is_empty());
        assert!(films(&MovieInfo::default(), Way::Without).is_empty());
    }

    #[test]
    fn cutting() {
        let dir = Dir::new("cut");
        let path = dir.path("ARD_Film_20261223_201500.ts");
        film(&path, 100);
        fs::write(path.with_extension("jpg"), "cover").unwrap();
        let bookmarks = vec![mark(21, 10), mark(41, 0), mark(60, 20)];
        let info = MovieInfo { title: "Film".into(), start: 11, bookmarks, ..Default::default() };
        info.save(&path).unwrap();
        let never = AtomicBool::new(false);
        let last = std::cell::Cell::new(0);
        let new = cut(&path, Way::Without, &|percent| last.set(percent), &never).unwrap();
        assert_eq!((new.as_slice(), last.get()), ([dir.path("ARD_Film_20261223_201500_002.ts")].as_slice(), 100));
        // it starts with the last whole picture before, and ends with the next one after
        let expected: Vec<u32> = (10..22).chain(30..60).chain(80..100).collect();
        assert_eq!(look(&new[0]), expected);
        let about = MovieInfo::load(&new[0]).unwrap().unwrap();
        assert_eq!((about.title.as_str(), about.minutes, about.bookmarks), ("Film", 1, vec![mark(20, 0)]));
        assert!(new[0].with_extension("jpg").exists() && look(&path).len() == 100);

        let new = cut(&path, Way::Several, &|_| (), &never).unwrap();
        assert_eq!(new.iter().map(|path| look(path).len()).collect::<Vec<_>>(), [12, 20]);
        let new = cut(&path, Way::Parts, &|_| (), &never).unwrap();
        assert_eq!(look(&new[0]), (20..32).chain(60..80).collect::<Vec<_>>());

        let before = dir.names();
        let stopped = cut(&path, Way::Without, &|_| (), &AtomicBool::new(true)).unwrap_err();
        assert_eq!((stopped.kind(), dir.names()), (ErrorKind::Interrupted, before));
    }

    #[test]
    fn shortening() {
        let dir = Dir::new("shorten");
        let path = dir.path("a.ts");
        film(&path, 50);
        let info = MovieInfo { bookmarks: vec![mark(5, 0), mark(40, 0)], stopped_at: 45, ..Default::default() };
        info.save(&path).unwrap();
        let shorten = || cut(&path, Way::Shorten, &|_| (), &AtomicBool::new(false));
        assert!(shorten().is_err());
        MovieInfo { end: 31, ..info }.save(&path).unwrap();
        shorten().unwrap();
        assert_eq!(look(&path), (0..32).collect::<Vec<_>>());
        let info = MovieInfo::load(&path).unwrap().unwrap();
        assert_eq!((info.end, info.stopped_at, info.bookmarks.len()), (0, 0, 1));
        // nothing to cut, and no film at all
        assert!(cut(&path, Way::Parts, &|_| (), &AtomicBool::new(false)).is_err());
        fs::write(&path, "text").unwrap();
        assert!(cut(&path, Way::Without, &|_| (), &AtomicBool::new(false)).is_err());
    }
}
