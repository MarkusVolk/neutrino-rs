//! The recordings below the record directory, as the interfaces for programs show them.

use crate::text::{hex, unhex};
use nn_record::MovieInfo;
use nn_record::episodes::{episode_name, is_numbered, series_of};
use nn_record::library::is_busy;
use std::fs;
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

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

impl Recording {
    /// The series it belongs to: the one it was given, or its title if the guide numbers it. Nothing else says so.
    pub fn of_series(&self) -> &str {
        series_of(&self.series, self.is_episode, &self.title)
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
