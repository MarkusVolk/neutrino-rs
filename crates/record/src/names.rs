//! Names and places of recordings (docs/contracts/files.md, 3.3).

use rustix::fs::statfs;
use std::fs;
use std::io::{Error, ErrorKind, Result};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

pub const DEFAULT_TEMPLATE: &str = "%C_%T_%d_%t";

/// What the name of a timeshift ends in, before the extension.
pub const TIMESHIFT: &str = "_temp";

/// A file name has 255 bytes, and behind this part come a number, `_temp` and `.xml.new`.
const MAX_NAME: usize = 235;
const MAX_CHANNEL: usize = 100;

/// The time on the wall; which zone that is, knows the caller.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

impl LocalTime {
    fn date(&self) -> String {
        format!("{:04}{:02}{:02}", self.year, self.month, self.day)
    }

    fn time(&self) -> String {
        format!("{:02}{:02}{:02}", self.hour, self.minute, self.second)
    }

    /// As it stands at the end of a name.
    pub(crate) fn stamp(&self) -> String {
        format!("_{}_{}", self.date(), self.time())
    }
}

/// What goes into a name; empty is unknown.
#[derive(Clone, Copy, Debug, Default)]
pub struct Parts<'a> {
    pub channel: &'a str,
    pub title: &'a str,
    pub subtitle: &'a str,
}

/// The part of a file name made from a text of the sender.
pub fn safe(text: &str) -> String {
    let bad = |c: char| " /\"%&-`'~<>!,:;?^$\\=*#@|".contains(c) || c.is_control();
    text.chars().map(|c| if bad(c) { '_' } else { c }).collect()
}

/// The first `max` bytes in whole characters.
fn cut(text: &str, max: usize) -> &str {
    &text[..text.floor_char_boundary(max)]
}

/// The name from the template: %C channel, %T title, %I second title, %d date, %t time.
pub fn file_name(template: &str, parts: Parts, now: &LocalTime) -> String {
    let or = |text: &str, missing: &str| if text.is_empty() { missing.to_owned() } else { safe(text) };
    let template = if template.is_empty() { DEFAULT_TEMPLATE } else { template };
    let channel = cut(&or(parts.channel, "no_channel"), MAX_CHANNEL).to_owned();
    let mut texts = [channel, or(parts.title, "no_title"), or(parts.subtitle, "no_info")];
    let build = |[channel, title, subtitle]: &[String; 3]| {
        let name = template.replace("%d", &now.date()).replace("%t", &now.time());
        // none of the texts has a % any more
        name.replace("%C", channel).replace("%T", title).replace("%I", subtitle).replace('/', "_")
    };
    // the texts give way, so that date and time stay
    for i in [2, 1, 0] {
        let excess = build(&texts).len().saturating_sub(MAX_NAME);
        let left = texts[i].len().saturating_sub(excess);
        texts[i] = cut(&texts[i], left).to_owned();
    }
    let name = build(&texts);
    let name = cut(&name, MAX_NAME);
    visible(name)
}

/// The name a recording gets with another title.
pub(crate) fn titled(channel: &str, title: &str, stamp: &str) -> String {
    let (channel, title) = (safe(channel), safe(title));
    let channel = cut(&channel, MAX_CHANNEL);
    let separator = if channel.is_empty() { "" } else { "_" };
    let room = MAX_NAME.saturating_sub(channel.len() + separator.len() + stamp.len());
    visible(&format!("{channel}{separator}{}{stamp}", cut(&title, room)))
}

/// A hidden file is in no list.
fn visible(name: &str) -> String {
    name.strip_prefix('.').map_or_else(|| name.to_owned(), |rest| format!("_{rest}"))
}

/// The directory of a channel below that of the recordings.
pub fn channel_directory(channel: &str) -> Option<String> {
    let name = safe(cut(channel, MAX_CHANNEL));
    (!name.is_empty()).then(|| visible(&name))
}

/// `base` with a number if a file has the name already; None if 999 have it.
pub fn free_base(base: &Path, suffix: &str) -> Option<PathBuf> {
    let numbered = (2..1000).map(|i| with_suffix(base, &format!("_{i:03}{suffix}")));
    // a link to nowhere has the name as well
    std::iter::once(with_suffix(base, suffix))
        .chain(numbered)
        .find(|base| fs::symlink_metadata(with_suffix(base, ".ts")).is_err_and(|e| e.kind() == ErrorKind::NotFound))
}

/// Unlike `with_extension` this keeps what follows the last dot of a title.
pub fn with_suffix(base: &Path, suffix: &str) -> PathBuf {
    let mut name = base.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

/// `_YYYYMMDD_HHMMSS` at the end of a name, with the number behind it if it has one.
pub fn stamp(name: &str) -> Option<&str> {
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let is_stamp = |stamp: &str| {
        let parts: Vec<_> = stamp.split('_').collect();
        matches!(parts[..], ["", date, time] if date.len() == 8 && time.len() == 6 && digits(date) && digits(time))
    };
    let numbered = |tail: &str| {
        let (stamp, number) = tail.split_at_checked(16)?;
        (is_stamp(stamp) && number.starts_with('_') && digits(&number[1..])).then_some(())
    };
    let tail = |length: usize| name.len().checked_sub(length).filter(|&at| at > 0).and_then(|at| name.get(at..));
    tail(16).filter(|t| is_stamp(t)).or_else(|| tail(20).filter(|t| numbered(t).is_some()))
}

/// Where drives are mounted, and what is no place for a recording.
#[derive(Clone, Debug)]
pub struct Drives {
    /// Below it a directory without a drive is only a mount point.
    pub media: PathBuf,
    /// Whether a file system in memory will do, as in a test.
    pub memory: bool,
}

impl Default for Drives {
    fn default() -> Self {
        Self { media: "/media".into(), memory: false }
    }
}

impl Drives {
    /// Whether the drive a directory belongs to is not there: writing would fill the system instead.
    pub fn is_missing(&self, dir: &Path) -> bool {
        let device = |path: &Path| fs::metadata(path).map(|meta| meta.dev()).ok();
        let Some(media) = device(&self.media).filter(|_| dir.starts_with(&self.media) && dir != self.media) else {
            return false;
        };
        dir.ancestors().find_map(device) == Some(media)
    }

    /// Makes the directory if need be; an error if nothing can be recorded there.
    pub fn prepare(&self, dir: &Path) -> Result<()> {
        const RAMFS: u32 = 0x8584_58f6;
        const TMPFS: u32 = 0x0102_1994;
        const JFFS2: u32 = 0x72b6;
        if self.is_missing(dir) {
            return Err(Error::new(ErrorKind::NotFound, format!("no drive for {}", dir.display())));
        }
        fs::create_dir_all(dir)?;
        match statfs(dir)?.f_type as u32 {
            RAMFS | TMPFS | JFFS2 if !self.memory => {
                Err(Error::new(ErrorKind::Unsupported, format!("{} is in memory or flash", dir.display())))
            }
            _ => Ok(()),
        }
    }

    /// The first directory that can be used.
    pub fn choose<'a>(&self, wanted: &[&'a Path]) -> Result<&'a Path> {
        let mut error = Error::new(ErrorKind::NotFound, "no directory");
        for dir in wanted {
            match self.prepare(dir) {
                Ok(()) => return Ok(dir),
                Err(e) => error = e,
            }
        }
        Err(error)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dir;

    const NOW: LocalTime = LocalTime { year: 2033, month: 5, day: 8, hour: 1, minute: 2, second: 3 };

    #[test]
    fn placeholders() {
        let parts = Parts { channel: "One HD", title: "What? 100% \"it\"\n", subtitle: "A/B" };
        assert_eq!(file_name("", parts, &NOW), "One_HD_What__100___it___20330508_010203");
        assert_eq!(file_name("%t %I-%T%T", Parts { title: "x", ..parts }, &NOW), "010203 A_B-xx");
        assert_eq!(file_name("a/%C%T%I", Parts::default(), &NOW), "a_no_channelno_titleno_info");
        // what looks like a placeholder in a title is none
        assert_eq!(file_name("%T", Parts { title: "%C", ..parts }, &NOW), "_C");
        assert_eq!(file_name("%C", Parts { channel: ".tv", ..parts }, &NOW), "_tv");
    }

    #[test]
    fn long_names_keep_date_and_time() {
        let (channel, title) = ("ä".repeat(60), "ü".repeat(200));
        let name = file_name("", Parts { channel: &channel, title: &title, subtitle: "" }, &NOW);
        assert!(name.len() <= MAX_NAME && name.len() > MAX_NAME - 4);
        assert!(name.starts_with(&format!("{}_ü", "ä".repeat(50))) && name.ends_with("_20330508_010203"));
        let name = file_name("%C%T%I", Parts { channel: &channel, title: &title, subtitle: &title }, &NOW);
        assert!(name.len() <= MAX_NAME && name.starts_with(&"ä".repeat(50)));
        assert!(file_name(&"x".repeat(400), Parts::default(), &NOW).len() <= MAX_NAME);
        assert_eq!(channel_directory(&channel), Some("ä".repeat(50)));
        assert_eq!(channel_directory(""), None);
    }

    #[test]
    fn numbers_for_taken_names() {
        let dir = Dir::new("numbers");
        let base = dir.path("Dr. X");
        assert_eq!(free_base(&base, ""), Some(base.clone()));
        fs::write(dir.path("Dr. X.ts"), "").unwrap();
        assert_eq!(free_base(&base, ""), Some(dir.path("Dr. X_002")));
        assert_eq!(free_base(&base, TIMESHIFT), Some(dir.path("Dr. X_temp")));
        for i in 2..1000 {
            fs::write(dir.path(&format!("Dr. X_{i:03}.ts")), "").unwrap();
        }
        assert_eq!(free_base(&base, ""), None);
    }

    #[test]
    fn stamps() {
        assert_eq!(stamp("a_b_20330508_010203"), Some("_20330508_010203"));
        assert_eq!(stamp("a_20330508_010203_002"), Some("_20330508_010203_002"));
        assert_eq!(["_20330508_010203", "a_2033050x_010203", "a", "äääääääääääääääääää"].map(stamp), [None; 4]);
    }

    #[test]
    fn a_missing_drive_is_not_replaced_by_the_system() {
        let dir = Dir::new("drives");
        let drives = Drives { media: dir.path("media"), memory: true };
        fs::create_dir(dir.path("media")).unwrap();
        // no drive is mounted below
        let on_drive = dir.path("media/disk/movies");
        assert!(drives.prepare(&on_drive).is_err() && !on_drive.exists());
        let elsewhere = dir.path("other/movies");
        assert_eq!(drives.choose(&[&on_drive, &elsewhere]).unwrap(), elsewhere);
        assert!(elsewhere.is_dir());
        assert!(drives.choose(&[&on_drive]).is_err());
        let strict = Drives { media: dir.path("media"), memory: false };
        assert!(strict.prepare(Path::new("/dev/shm")).is_err());
    }
}
