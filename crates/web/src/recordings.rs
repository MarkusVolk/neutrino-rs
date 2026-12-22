//! The recordings below the record directory, as the interfaces for programs show them, with the rules that tell
//! episodes from films. The walls of films follow the same rules.

use crate::text::{hex, unhex};
use nn_record::MovieInfo;
use nn_record::library::is_busy;
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Longer than this no episode runs, in minutes.
const EPISODE: u32 = 70;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    /// The path in hexadecimal digits; it stays the same until the recording gets another name.
    pub id: String,
    /// Below the record directory.
    pub file: String,
    pub title: String,
    pub info: String,
    pub channel: String,
    pub minutes: u32,
    pub genre: u8,
    /// The series somebody gave it.
    pub series: String,
    /// The guide numbers it as an episode.
    pub is_episode: bool,
    pub episode_name: String,
    pub time: i64,
    pub size: u64,
    /// When the cover was written, and whether it is a picture of the recording and no poster.
    pub cover: Option<(i64, bool)>,
    pub is_busy: bool,
}

/// The paths of all recordings below a directory and in the directories in it, but in no hidden one.
pub fn files(base: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![String::new()];
    while let Some(dir) = dirs.pop() {
        let Ok(entries) = fs::read_dir(base.join(&dir)) else { continue };
        for entry in entries.flatten() {
            // a name that is no text has no id
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else { continue };
            let Ok(about) = fs::metadata(entry.path()) else { continue };
            if name.starts_with('.') {
                continue;
            }
            let path = if dir.is_empty() { name.clone() } else { format!("{dir}/{name}") };
            if about.is_dir() && dir.is_empty() {
                dirs.push(path);
            } else if about.is_file() && name.len() > 3 && name.ends_with(".ts") {
                found.push(path);
            }
        }
    }
    found
}

/// The path below the directory that belongs to an id, if there is such a recording.
pub fn find(base: &Path, id: &str) -> Option<String> {
    let path = String::from_utf8(unhex(id).filter(|bytes| bytes.len() <= 1024)?).ok()?;
    let is_good = path.len() > 3 && path.ends_with(".ts") && !path.starts_with('/');
    let is_good = is_good && !path.contains("..") && !path.contains('\0');
    (is_good && fs::metadata(base.join(&path)).is_ok_and(|about| about.is_file())).then_some(path)
}

pub fn now(seconds: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(seconds.max(0) as u64)
}

/// `seconds` is the time now.
pub fn describe(base: &Path, file: &str, seconds: i64) -> Recording {
    let path = base.join(file);
    let about = fs::metadata(&path).ok();
    let info = MovieInfo::load(&path).ok().flatten();
    let name = file.rsplit('/').next().unwrap_or(file);
    let has_info = info.is_some();
    let info = info.unwrap_or_default();
    let title = Some(&info.title).filter(|title| !title.is_empty());
    let title = title.cloned().unwrap_or_else(|| name.strip_suffix(".ts").unwrap_or(name).into());
    let jpeg = path.with_extension("jpg");
    let cover = fs::File::open(&jpeg).ok().and_then(|cover| {
        let about = cover.metadata().ok().filter(fs::Metadata::is_file)?;
        Some((about.mtime(), size_of(cover).is_some_and(|(width, height)| width > height)))
    });
    Recording {
        id: hex(file.as_bytes()),
        file: file.into(),
        info: info.subtitle.clone(),
        channel: info.channel_name.clone(),
        minutes: info.minutes,
        genre: u8::try_from(info.genre).unwrap_or(0),
        is_episode: has_info && is_numbered(&title, &info.subtitle, &info.description, info.minutes),
        episode_name: episode_name(&title, &info.series, &info.subtitle),
        series: info.series,
        title,
        time: about.as_ref().map_or(0, MetadataExt::mtime),
        size: about.as_ref().map_or(0, fs::Metadata::len),
        cover,
        is_busy: is_busy(&path, now(seconds)),
    }
}

/// Width and height of a JPEG or PNG.
fn size_of(file: impl Read) -> Option<(u16, u16)> {
    // the head may have a small picture of its own in front
    let mut head = Vec::new();
    file.take(256 * 1024).read_to_end(&mut head).ok()?;
    let number = |at: usize| Some(u16::from_be_bytes([*head.get(at)?, *head.get(at + 1)?]));
    if head.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Some((number(18)?, number(22)?));
    }
    let mut at = if head.starts_with(&[0xff, 0xd8]) { 2 } else { return None };
    loop {
        match (*head.get(at)?, *head.get(at + 1)?) {
            (0xff, 0xff) => at += 1,
            // a frame, whatever its coding; c4, c8 and cc are tables
            (0xff, 0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf) => {
                return Some((number(at + 7)?, number(at + 5)?));
            }
            (0xff, _) => at += 2 + usize::from(number(at + 2)?),
            _ => return None,
        }
    }
}

/// The group of a genre, 0 if it is unknown.
pub fn genre_group(genre: u8) -> u8 {
    if (0x10..0xb0).contains(&genre) { genre >> 4 } else { 0 }
}

/// Education and science, or the documentary among the news.
pub fn is_documentary(genre: u8) -> bool {
    genre_group(genre) == 9 || genre == 0x23
}

impl Recording {
    /// The series it belongs to: the one it was given, or its title if the guide numbers it. Nothing else says so.
    pub fn of_series(&self) -> &str {
        match (self.series.as_str(), self.is_episode) {
            ("", true) => without_part(&self.title),
            (series, _) => series,
        }
    }
}

fn is_digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// The title without the number of its part in brackets at the end.
pub fn without_part(title: &str) -> &str {
    let Some((name, part)) = title.rsplit_once(" (") else { return title };
    let Some(part) = part.strip_suffix(')') else { return title };
    let is_number =
        part.contains(|c: char| c.is_ascii_digit()) && part.chars().all(|c| c.is_ascii_digit() || "SE/ ".contains(c));
    if is_number && !name.is_empty() { name } else { title }
}

/// The parts of a second title, which bars keep apart.
fn info_parts(info: &str) -> impl Iterator<Item = &str> {
    info.split(['║', '|']).map(|part| part.trim_matches(' ')).filter(|part| !part.is_empty())
}

/// The number in brackets that is all of a part.
fn in_brackets(part: &str) -> Option<&str> {
    part.strip_prefix('(')?.strip_suffix(')').filter(|number| is_digits(number))
}

/// Season and episode at the begin of a text in lower case: the rest behind both numbers.
fn after_numbers(text: &str) -> Option<&str> {
    let digits = |text: &str| text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = text.strip_prefix('s')?;
    let season = digits(rest);
    let rest = rest[season..].trim_start_matches(' ').strip_prefix('e').filter(|_| season > 0)?;
    Some(&rest[digits(rest)..]).filter(|after| after.len() < rest.len())
}

/// The guide numbers the programme: by season and episode, by a number in brackets as a part of the second title, or
/// by the number of a part in the title. A film in parts runs longer.
pub fn is_numbered(title: &str, info1: &str, info2: &str, minutes: u32) -> bool {
    if minutes <= EPISODE && without_part(title) != title {
        return true;
    }
    for text in [info1, info2] {
        let text = text.to_ascii_lowercase();
        let begins_word = |at: usize| !text[..at].ends_with(|c: char| c.is_ascii_alphanumeric());
        for word in ["staffel", "folge", "episode", "season"] {
            for (at, _) in text.match_indices(word).filter(|(at, _)| begins_word(*at)) {
                let rest = &text[at + word.len()..];
                if rest.starts_with(' ') && rest.trim_start_matches(' ').starts_with(|c: char| c.is_ascii_digit()) {
                    return true;
                }
            }
        }
        if text.match_indices('s').any(|(at, _)| begins_word(at) && after_numbers(&text[at..]).is_some()) {
            return true;
        }
    }
    info_parts(info1).any(|part| in_brackets(part).is_some())
}

/// Letters and digits in lower case, for comparing names. Dashes, quotes and bars beyond ASCII go, too.
fn plain(text: &str) -> String {
    let is_sign = |c| matches!(c, '\u{a0}'..='\u{bf}' | '\u{2000}'..='\u{207f}' | '\u{2500}'..='\u{257f}');
    let keep = |c: &char| if c.is_ascii() { c.is_ascii_alphanumeric() } else { !is_sign(*c) };
    text.chars().filter(keep).map(|c| c.to_ascii_lowercase()).collect()
}

/// A year, an age, a country or a line that ends with a year: no name of an episode.
fn is_aside(part: &str) -> bool {
    let is_year = |text: &str| text.len() == 4 && is_digits(text);
    is_year(part)
        || part.rsplit_once(' ').is_some_and(|(before, year)| !before.is_empty() && is_year(year))
        || part.strip_suffix('+').is_some_and(is_digits)
        || part.len() <= 3 && part.bytes().all(|b| b.is_ascii_uppercase())
}

/// What tells one episode from another: the title behind the series, and from the second title the number and the
/// first part that is no aside and does not name the series again. Without a number there the one of the title counts.
pub fn episode_name(title: &str, series: &str, info: &str) -> String {
    let base = without_part(title);
    let mut name = "";
    if !series.is_empty()
        && let Some(rest) = base.strip_prefix(series)
    {
        let rest = rest.trim_start_matches(' ');
        let rest = [":", "-", "–"].iter().find_map(|sign| rest.strip_prefix(sign)).unwrap_or(rest);
        name = rest.trim_start_matches(' ');
    }
    let mut number = "";
    let (title_plain, series_plain) = (plain(title), plain(series));
    for part in info_parts(info) {
        if let Some(of_part) = in_brackets(part) {
            number = if number.is_empty() { of_part } else { number };
        } else if after_numbers(&part.to_ascii_lowercase()) == Some("") {
            number = if number.is_empty() { part } else { number };
        } else if name.is_empty() && !is_aside(part) {
            let part_plain = plain(part);
            let names_series = !series_plain.is_empty() && part_plain.contains(&series_plain);
            if !part_plain.contains(&title_plain) && !names_series {
                name = part;
            }
        }
    }
    if number.is_empty() && base != title {
        number = title[base.len()..].trim_start_matches(" (").trim_end_matches(')');
    }
    let number = if is_digits(number) { format!("#{number}") } else { number.to_owned() };
    match (number.as_str(), name) {
        ("", name) => name.into(),
        (number, "") => number.into(),
        (number, name) => format!("{number} · {name}"),
    }
}

/// Without slashes at the end.
pub fn clean(dir: PathBuf) -> PathBuf {
    dir.components().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testdir::TestDir;

    #[test]
    fn only_recordings_are_found() {
        let dir = TestDir::new();
        for name in ["a.ts", "b.txt", ".ts", ".hidden.ts", "sub/c.ts", "sub/deep/d.ts", ".timeshift/e.ts"] {
            dir.write(name, "");
        }
        let mut found = files(dir.path());
        found.sort();
        assert_eq!(found, ["a.ts", "sub/c.ts"]);
        let find = |path: &str| find(dir.path(), &hex(path.as_bytes()));
        assert_eq!((find("a.ts").as_deref(), find("sub/c.ts").as_deref()), (Some("a.ts"), Some("sub/c.ts")));
        let outside = format!("{}/a.ts", dir.path().display());
        for path in ["b.txt", "none.ts", "sub/../a.ts", "", ".ts", "a.ts\0", "sub", outside.as_str()] {
            assert_eq!(find(path), None, "{path}");
        }
        assert_eq!(super::find(dir.path(), "612e7"), None);
    }

    #[test]
    fn parts_and_numbers() {
        for (title, without) in [("Title (3)", "Title"), ("Title (S1/E2)", "Title"), ("Title (3/4)", "Title")] {
            assert_eq!(without_part(title), without);
        }
        for title in ["Title", "Title (a)", "Title ()", " (3)", "Title (3) x", "Title(3)", "Title ( / )"] {
            assert_eq!(without_part(title), title);
        }
        for (title, info1, info2, minutes) in [
            ("Title (3)", "", "", 70),
            ("Title", "Staffel 2", "", 90),
            ("Title", "", "x, folge  12", 90),
            ("Title", "Name S01 E05", "", 0),
            ("Title", "s1e5", "", 0),
            ("Title", "Name ║ (7) ║ 2020", "", 0),
        ] {
            assert!(is_numbered(title, info1, info2, minutes), "{title} {info1} {info2}");
        }
        for (title, info1, info2, minutes) in [
            ("Title (3)", "", "", 71),
            ("Title", "Vorfolge 2", "Folge", 0),
            ("Title", "Folge2", "", 0),
            ("Title", "as1e5 s1", "s 1 e 5", 0),
            ("Title", "in (7) parts", "(7)", 0),
        ] {
            assert!(!is_numbered(title, info1, info2, minutes), "{title} {info1} {info2}");
        }
    }

    #[test]
    fn names_of_episodes() {
        for (title, series, info, name) in [
            ("Series: The Name", "Series", "", "The Name"),
            ("Series – Name (3)", "Series", "", "#3 · Name"),
            ("Series", "Series", "The Name | S01 E05 | 2020", "S01 E05 · The Name"),
            ("Series", "", "(12) | Series, more | Other", "#12 · Other"),
            ("Series", "Series", "DEU | 12+ | Film, 2019 | 2020", ""),
            ("Title (S1/E2)", "", "", "S1/E2"),
            ("Series", "Series", "S01 E05 more", "S01 E05 more"),
        ] {
            assert_eq!(episode_name(title, series, info), name, "{title} {info}");
        }
    }

    #[test]
    fn genres() {
        assert_eq!([0x0f, 0x10, 0x9f, 0xaf, 0xb0].map(genre_group), [0, 1, 9, 10, 0]);
        assert_eq!([0x90, 0x23, 0x20, 0x33].map(is_documentary), [true, true, false, false]);
    }

    #[test]
    fn sizes_of_pictures() {
        let jpeg =
            [&[0xff, 0xd8, 0xff, 0xe0, 0, 4, 1, 2, 0xff, 0xff, 0xc4, 0, 2][..], &[0xff, 0xc2, 0, 17, 8, 2, 0, 3, 0]]
                .concat();
        assert_eq!(size_of(&jpeg[..]), Some((0x300, 0x200)));
        assert_eq!(size_of(&jpeg[..jpeg.len() - 1]), None);
        let png = [&b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..], &[0, 0, 1, 0, 0, 0, 2, 0]].concat();
        assert_eq!(size_of(&png[..]), Some((0x100, 0x200)));
        assert_eq!((size_of(&b""[..]), size_of(&b"\xff\xd8\0\0"[..])), (None, None));
    }
}
