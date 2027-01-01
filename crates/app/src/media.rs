//! Films, music and pictures of the viewer, wherever they are: on drives, in playlists or on media servers.

use crate::upnp;
use crate::webchannels::{KEPT, curl};
use nn_epg::xmltv::Cache;
use std::cmp::Ordering;
use std::collections::HashSet;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::time::{Duration, SystemTime};

/// More than anybody wants to listen to at a time.
const MOST: usize = 10_000;
/// How deep directories in directories are followed.
const DEEPEST: usize = 12;
/// A public directory of stations that leaves out those that are gone. The ones most people listen to come first.
const DIRECTORY: &str = "https://all.api.radio-browser.info/json/stations/search\
                         ?hidebroken=true&order=clickcount&reverse=true&limit=1000";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Film,
    Music,
    Picture,
}

impl Kind {
    fn endings(self) -> &'static [&'static str] {
        match self {
            Self::Film => &[
                "ts", "asf", "avi", "mkv", "flv", "iso", "m2p", "m2ts", "mov", "mp4", "m4v", "mpeg", "mpg", "mpv",
                "ogv", "trp", "vdr", "vob", "webm", "wmv", "m3u", "m3u8", "pls",
            ],
            Self::Music => &[
                "aac", "aif", "aiff", "cdr", "dts", "flac", "m2a", "m4a", "mka", "mp2", "mp3", "mpa", "oga", "ogg",
                "opus", "wav", "wma", "m3u", "pls", "xml", "url",
            ],
            Self::Picture => &["jpg", "jpeg", "png", "gif", "bmp", "webp", "svg"],
        }
    }

    /// What a single file is; lists of others are nothing.
    pub fn of(path: &Path) -> Option<Self> {
        if ["m3u", "m3u8", "pls", "xml", "url"].contains(&ending(path).as_str()) {
            return None;
        }
        [Self::Film, Self::Music, Self::Picture].into_iter().find(|kind| kind.has(path))
    }

    fn has(self, path: &Path) -> bool {
        let ending = ending(path);
        self.endings().contains(&ending.as_str())
    }
}

fn ending(path: &Path) -> String {
    path.extension().and_then(|ending| ending.to_str()).unwrap_or_default().to_lowercase()
}

/// Something to play or to show.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Track {
    /// A file or an address.
    pub address: String,
    pub name: String,
    /// Who made it.
    pub by: String,
    /// The address of a picture for it.
    pub logo: String,
    /// 0 if nobody knows.
    pub length: Duration,
    /// When the file was changed, 0 if nobody knows.
    pub time: i64,
}

impl Track {
    pub fn file(path: &Path) -> Self {
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        Self { address: path.to_string_lossy().into_owned(), name, ..Self::default() }
    }

    /// One of a station has no end.
    pub fn is_remote(&self) -> bool {
        self.address.contains("://")
    }
}

/// Where something is looked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Place {
    Dir(PathBuf),
    /// The media servers in the network.
    Servers,
    Shared(upnp::Folder),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Goes {
    Into(Place),
    Plays(Kind, Track),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub goes: Goes,
    pub size: u64,
    /// When it was changed, 0 if nobody knows.
    pub time: i64,
    /// Who may do what with it, on a disk.
    pub mode: Option<u32>,
}

impl Item {
    pub fn is_folder(&self) -> bool {
        matches!(self.goes, Goes::Into(_))
    }
}

/// What there is at a place.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub place: Place,
    pub title: String,
    pub above: Option<Place>,
    pub items: Vec<Item>,
    /// What went wrong.
    pub trouble: Option<String>,
}

/// What to look for: with None everything that can be played, and with `all` files of any name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Filter {
    pub kind: Option<Kind>,
    pub all: bool,
}

/// The directory, or the next one above that can be read.
pub fn nearest(dir: &Path) -> Option<(&Path, std::fs::ReadDir)> {
    dir.ancestors().find_map(|dir| Some((dir, std::fs::read_dir(dir).ok()?)))
}

pub fn look(place: Place, filter: Filter) -> Found {
    match place {
        Place::Dir(dir) => look_in(&dir, filter),
        Place::Servers => {
            let servers = upnp::servers();
            let item = |folder: upnp::Folder| Item {
                name: folder.name.clone(),
                goes: Goes::Into(Place::Shared(folder)),
                size: 0,
                time: 0,
                mode: None,
            };
            Found {
                place: Place::Servers,
                title: String::new(),
                above: None,
                items: servers.into_iter().map(item).collect(),
                trouble: None,
            }
        }
        Place::Shared(folder) => {
            let (title, above) = (folder.name.clone(), folder.above.as_deref().cloned());
            let above = above.map_or(Place::Servers, Place::Shared);
            let (items, trouble) = match upnp::browse(&folder) {
                Ok(items) => (items, None),
                Err(e) => (Vec::new(), Some(e.to_string())),
            };
            Found { place: Place::Shared(folder), title, above: Some(above), items, trouble }
        }
    }
}

fn look_in(dir: &Path, filter: Filter) -> Found {
    let (dir, entries) = nearest(dir).map_or((Path::new("/"), None), |(dir, entries)| (dir, Some(entries)));
    let mut items = Vec::new();
    for entry in entries.into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(about) = std::fs::metadata(&path) else { continue };
        if name.starts_with('.') {
            continue;
        }
        let changed = about.modified().ok().and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok());
        let time = changed.map_or(0, |at| at.as_secs() as i64);
        let goes = if about.is_dir() {
            Goes::Into(Place::Dir(path))
        } else {
            // those of the film browser are known by the file beside them
            let is_recording = ending(&path) == "ts" && path.with_extension("xml").is_file();
            let kinds = [Kind::Film, Kind::Music, Kind::Picture];
            let kind =
                kinds.into_iter().find(|kind| filter.kind.is_none_or(|wanted| wanted == *kind) && kind.has(&path));
            let kind = kind.filter(|_| !is_recording).or(filter.kind.filter(|_| filter.all));
            let Some(kind) = kind else { continue };
            Goes::Plays(kind, Track { time, ..Track::file(&path) })
        };
        items.push(Item { name, goes, size: about.len(), time, mode: Some(about.mode()) });
    }
    let above = dir.parent().map(|dir| Place::Dir(dir.to_owned()));
    Found { place: Place::Dir(dir.to_owned()), title: dir.display().to_string(), above, items, trouble: None }
}

/// As the setting of the old program counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum By {
    Name,
    NameFoldersFirst,
    Type,
    Date,
    Size,
}

impl By {
    pub const ALL: [Self; 5] = [Self::Name, Self::NameFoldersFirst, Self::Type, Self::Date, Self::Size];

    pub fn from_number(number: i64) -> Self {
        usize::try_from(number).ok().and_then(|at| Self::ALL.get(at).copied()).unwrap_or(Self::NameFoldersFirst)
    }

    fn compare(self, a: &Item, b: &Item) -> Ordering {
        let name = |item: &Item| item.name.to_lowercase();
        let folders = b.is_folder().cmp(&a.is_folder());
        let by_name = name(a).cmp(&name(b));
        match self {
            Self::Name => by_name,
            Self::NameFoldersFirst => folders.then(by_name),
            Self::Type => {
                folders.then_with(|| ending(Path::new(&a.name)).cmp(&ending(Path::new(&b.name)))).then(by_name)
            }
            Self::Date => folders.then(b.time.cmp(&a.time)).then(by_name),
            Self::Size => folders.then(b.size.cmp(&a.size)).then(by_name),
        }
    }
}

pub fn sort(items: &mut [Item], by: By) {
    items.sort_by(|a, b| by.compare(a, b));
}

/// Everything of this kind that was chosen, with what is in directories and in playlists. `goes_on` ends it early.
pub fn collect(chosen: Vec<Goes>, kind: Kind, goes_on: impl Fn() -> bool) -> Vec<Track> {
    let mut tracks = Vec::new();
    for goes in chosen {
        add(goes, kind, DEEPEST, &mut tracks, &goes_on);
    }
    tracks.truncate(MOST);
    tracks
}

fn add(goes: Goes, kind: Kind, deeper: usize, tracks: &mut Vec<Track>, goes_on: &impl Fn() -> bool) {
    if tracks.len() >= MOST || !goes_on() {
        return;
    }
    match goes {
        Goes::Plays(_, track) => tracks.extend(expand(track)),
        Goes::Into(_) if deeper == 0 => {}
        Goes::Into(place) => {
            let mut items = look(place, Filter { kind: Some(kind), all: false }).items;
            sort(&mut items, By::NameFoldersFirst);
            for item in items {
                // a list beside the files names the same again
                let is_list = matches!(&item.goes, Goes::Plays(_, track) if is_playlist(&track.address));
                let is_other = matches!(&item.goes, Goes::Plays(other, _) if *other != kind);
                if !is_list && !is_other {
                    add(item.goes, kind, deeper - 1, tracks, goes_on);
                }
            }
        }
    }
}

fn is_playlist(address: &str) -> bool {
    let path = address.split(['?', '#']).next().unwrap_or(address);
    ["m3u", "pls", "xml", "url"].contains(&ending(Path::new(path)).as_str())
}

/// A playlist becomes what is in it.
pub fn expand(track: Track) -> Vec<Track> {
    if !is_playlist(&track.address) {
        return vec![track];
    }
    let read = if track.is_remote() { load(&track.address, 10) } else { std::fs::read(&track.address) };
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(e) => {
            eprintln!("[media] {}: {e}", track.address);
            return Vec::new();
        }
    };
    let text = text_of(&bytes);
    // one for the player itself, not for us
    if text.contains("#EXT-X-") {
        return vec![track];
    }
    let base = if track.is_remote() { None } else { Path::new(&track.address).parent() };
    let mut found = if text.trim_start().starts_with('<') { stations(&text) } else { playlist(&text, base) };
    if track.is_remote() {
        // its name is known, and one of its streams is enough
        found.truncate(1);
        for one in &mut found {
            (one.name, one.logo) = (track.name.clone(), track.logo.clone());
        }
    }
    found
}

/// UTF-8, or what was common before.
fn text_of(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_owned(),
        Err(_) => bytes.iter().map(|&byte| char::from(byte)).collect(),
    }
}

fn load(address: &str, seconds: u32) -> io::Result<Vec<u8>> {
    let output = curl(address, seconds, "32M").output()?;
    if output.status.success() { Ok(output.stdout) } else { Err(io::Error::other("cannot be loaded")) }
}

/// An M3U or PLS list. Files are searched for from `base` on.
fn playlist(text: &str, base: Option<&Path>) -> Vec<Track> {
    let text = text.trim_start_matches('\u{feff}');
    let mut tracks: Vec<Track> = Vec::new();
    let mut next = Track::default();
    let place = |line: &str| {
        let line = line.strip_prefix("file://").unwrap_or(line);
        if line.contains("://") || line.starts_with('/') {
            return line.to_owned();
        }
        let line = line.replace('\\', "/");
        base.map_or(line.clone(), |base| base.join(&line).to_string_lossy().into_owned())
    };
    let named = |address: String, next: Track| {
        let name = if next.name.is_empty() { Track::file(Path::new(&address)).name } else { next.name };
        Track { address, name, ..next }
    };
    // only a PLS list has sections, and only there a line with = is no file
    let has_settings = text.lines().any(|line| line.trim().starts_with('[') && line.trim().ends_with(']'));
    for line in text.lines().map(str::trim) {
        if let Some(about) = line.strip_prefix("#EXTINF:") {
            // a value in quotes may have a comma
            let mut quoted = false;
            let is_end = |c: char| {
                quoted ^= c == '"';
                c == ',' && !quoted
            };
            let (length, name) = about.split_once(is_end).unwrap_or((about, ""));
            let length = length.split(' ').next().and_then(|length| length.parse::<i64>().ok()).unwrap_or(0);
            let (by, name) = name.split_once(" - ").unwrap_or(("", name));
            next.length = Duration::from_secs(length.max(0) as u64);
            (next.by, next.name) = (by.trim().to_owned(), name.trim().to_owned());
        } else if let Some((key, value)) = line.split_once('=').filter(|_| has_settings) {
            let key = key.trim().to_lowercase();
            let last = tracks.last_mut();
            if key.starts_with("file") || key == "url" {
                tracks.push(named(place(value.trim()), Track::default()));
            } else if let Some(last) = last.filter(|_| key.starts_with("title") && !value.trim().is_empty()) {
                last.name = value.trim().to_owned();
            }
        } else if !line.is_empty() && !line.starts_with('#') && !has_settings {
            tracks.push(named(place(line), std::mem::take(&mut next)));
        }
    }
    tracks
}

/// A list of stations as this program has it.
fn stations(text: &str) -> Vec<Track> {
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let Ok(list) = roxmltree::Document::parse_with_options(text, options) else { return Vec::new() };
    let station = |node: roxmltree::Node| {
        let text = |name| node.attribute(name).unwrap_or_default().trim().to_owned();
        let track = Track { address: text("url"), name: text("name"), logo: text("logo"), ..Track::default() };
        track.is_remote().then_some(track)
    };
    list.root_element().children().filter_map(station).collect()
}

/// The answer of the directory, in its order.
fn directory(answer: &[u8]) -> io::Result<Vec<Track>> {
    let found: Vec<serde_json::Value> = serde_json::from_slice(answer)?;
    let mut known = HashSet::new();
    let station = |one: &serde_json::Value| {
        let text = |name: &str| one[name].as_str().unwrap_or_default().trim().to_owned();
        // where it leads to may be good for one visit only
        let track = Track { address: text("url"), name: text("name"), logo: text("favicon"), ..Track::default() };
        // some are TV
        let is_sound = track.is_remote() && !text("codec").contains(',');
        (is_sound && known.insert(track.address.clone())).then_some(track)
    };
    Ok(found.iter().filter_map(station).collect())
}

/// The stations of this answer, or those of the last good one.
fn listed_or_kept(address: &str, answer: io::Result<Vec<u8>>, cache: Option<&Cache>) -> io::Result<Vec<Track>> {
    let listed = answer.and_then(|answer| match directory(&answer)? {
        found if found.is_empty() => Err(io::Error::other("the directory is empty")),
        found => Ok((answer, found)),
    });
    match listed {
        Ok((answer, found)) => {
            if let Some(Err(e)) = cache.map(|cache| cache.keep(address, &answer)) {
                eprintln!("[media] {address}: {e}");
            }
            Ok(found)
        }
        Err(e) => {
            eprintln!("[media] {address}: {e}");
            let kept = cache.and_then(|cache| std::fs::read(cache.path(address)).ok());
            kept.and_then(|kept| directory(&kept).ok()).ok_or(e)
        }
    }
}

/// Where the stations come from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    File(PathBuf),
    /// Those of the directory that speak the language of this locale.
    Directory(String),
}

pub fn read_stations(source: &Source) -> io::Result<Vec<Track>> {
    let mut found = match source {
        Source::File(path) => stations(&text_of(&std::fs::read(path)?)),
        Source::Directory(locale) => {
            let language = match locale.split('-').next().unwrap_or_default() {
                "deutsch" => "german",
                "nederlands" => "dutch",
                "slovak" => "slovak",
                _ => "english",
            };
            let address = format!("{DIRECTORY}&language={language}");
            listed_or_kept(&address, load(&address, 30), Cache::open(Path::new(KEPT)).as_ref())?
        }
    };
    found.truncate(MOST);
    Ok(found)
}

/// Writes them as a playlist.
pub fn save(path: &Path, tracks: &[Track]) -> io::Result<()> {
    let mut text = String::from("#EXTM3U\n");
    for track in tracks {
        let length = if track.length.is_zero() { -1 } else { track.length.as_secs() as i64 };
        let by = if track.by.is_empty() { String::new() } else { format!("{} - ", track.by) };
        text.push_str(&format!("#EXTINF:{length},{by}{}\n{}\n", track.name, track.address));
    }
    std::fs::write(path, text)
}

/// Loads the picture of a station into this file.
pub fn load_picture(address: &str, into: &Path) -> io::Result<()> {
    if let Some(file) = address.strip_prefix(INSIDE) {
        return picture_inside(file, into);
    }
    std::fs::write(into, load(address, 20)?)
}

/// Before the path of a music file: the picture it carries.
pub const INSIDE: &str = "inside://";

fn picture_inside(file: &str, into: &Path) -> io::Result<()> {
    let mut command = Command::new("ffmpeg");
    command.args(["-nostdin", "-loglevel", "error", "-y", "-i"]).arg(format!("file:{file}"));
    command.args(["-map", "0:v:0", "-frames:v", "1", "-vf", "scale=min(1280\\,iw):-2", "-f", "mjpeg"]).arg(into);
    let output = command.stdin(Stdio::null()).output()?;
    if output.status.success() { Ok(()) } else { Err(io::Error::other("has no picture")) }
}

/// Deletes a file or a whole directory; what belongs to a recording goes with it.
pub fn delete(path: &Path) -> io::Result<()> {
    if std::fs::symlink_metadata(path)?.is_dir() {
        return std::fs::remove_dir_all(path);
    }
    std::fs::remove_file(path)?;
    if ending(path) == "ts" {
        let _ = std::fs::remove_file(path.with_extension("xml"));
    }
    Ok(())
}

/// What takes its time. The numbers come back with the news.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Look(u64, Place, Filter),
    /// The last one tells whether it is to be played at once.
    Collect(u64, Vec<Goes>, Kind, bool),
    Stations(u64, Source),
    /// Looks for a programme in the media libraries.
    Online(u64, crate::online::Wanted),
    /// The picture at this address.
    Picture(String),
    Save(PathBuf, Vec<Track>),
    Delete(PathBuf),
    /// The pictures of a folder.
    Saver(PathBuf),
    /// Nobody waits for the last one any more.
    Stop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    Found(u64, Found),
    Collected(u64, Kind, Vec<Track>, bool),
    Stations(u64, Result<Vec<Track>, String>),
    Online(u64, Result<crate::online::Found, String>),
    /// Where it is now.
    Picture(String, Option<PathBuf>),
    Saver(Vec<PathBuf>),
    /// Something was written or deleted, or why not.
    Done(Result<(), String>),
}

/// In the order of their names.
fn pictures_in(dir: &Path) -> Vec<PathBuf> {
    let is_picture = |path: &PathBuf| {
        let ending = path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        Kind::Picture.endings().contains(&ending.as_str())
    };
    let entries = std::fs::read_dir(dir).inspect_err(|e| eprintln!("[screensaver] {}: {e}", dir.display()));
    let mut found: Vec<_> =
        entries.into_iter().flatten().flatten().map(|entry| entry.path()).filter(is_picture).collect();
    found.sort_unstable();
    found
}

/// Pictures of the network that are kept.
const PICTURES: usize = 8;

#[derive(Default)]
pub struct Worker {
    /// The number of the last job somebody waits for.
    wanted: Arc<AtomicU64>,
    pictures: Vec<PathBuf>,
    loaded: usize,
}

impl Worker {
    pub fn run(&mut self, job: Job, tell: impl FnOnce(News) + Send + 'static) -> io::Result<()> {
        if let Job::Look(id, ..) | Job::Collect(id, ..) | Job::Stations(id, _) | Job::Online(id, _) = &job {
            self.wanted.store(*id, SeqCst);
        }
        let mut into = PathBuf::new();
        match job {
            Job::Stop => {
                self.wanted.store(0, SeqCst);
                return Ok(());
            }
            Job::Picture(_) => {
                self.loaded += 1;
                into = std::env::temp_dir().join(format!("neutrino-rs-{}-{}", std::process::id(), self.loaded));
                self.pictures.push(into.clone());
                if self.pictures.len() > PICTURES {
                    let _ = std::fs::remove_file(self.pictures.remove(0));
                }
            }
            _ => {}
        }
        let wanted = self.wanted.clone();
        let work = move || {
            let done = |result: io::Result<()>, path: &Path| {
                News::Done(result.map_err(|e| format!("{}\n{e}", path.display())))
            };
            tell(match job {
                Job::Look(id, place, filter) => News::Found(id, look(place, filter)),
                Job::Collect(id, chosen, kind, plays) => {
                    News::Collected(id, kind, collect(chosen, kind, || wanted.load(SeqCst) == id), plays)
                }
                Job::Stations(id, source) => News::Stations(id, read_stations(&source).map_err(|e| e.to_string())),
                Job::Online(id, wanted) => News::Online(id, crate::online::look(&wanted)),
                Job::Picture(address) => {
                    let loaded = load_picture(&address, &into);
                    if let Err(e) = &loaded {
                        eprintln!("[media] {address}: {e}");
                    }
                    News::Picture(address, loaded.is_ok().then_some(into))
                }
                Job::Saver(dir) => News::Saver(pictures_in(&dir)),
                Job::Save(path, tracks) => done(save(&path, &tracks), &path),
                Job::Delete(path) => done(delete(&path), &path),
                Job::Stop => return,
            });
        };
        std::thread::Builder::new().name("media".into()).spawn(work).map(drop)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        for path in &self.pictures {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nn-media-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn names(items: &[Item]) -> Vec<&str> {
        items.iter().map(|item| item.name.as_str()).collect()
    }

    /// GUI-FILE-01, 06, 07, 08, 15
    #[test]
    fn files_of_a_kind() {
        let dir = dir("files");
        std::fs::create_dir_all(dir.join("z")).unwrap();
        for (name, size) in [("b.mp3", 1), ("A.OGG", 5), ("film.ts", 2), ("rec.ts", 2), ("rec.xml", 0), (".x.mp3", 1)] {
            std::fs::write(dir.join(name), vec![0; size]).unwrap();
        }
        let look = |kind, all| {
            let mut found = look(Place::Dir(dir.join("gone")), Filter { kind, all });
            assert_eq!(found.place, Place::Dir(dir.clone()));
            sort(&mut found.items, By::NameFoldersFirst);
            found.items
        };
        assert_eq!(names(&look(Some(Kind::Film), false)), ["z", "film.ts"]);
        let mut music = look(Some(Kind::Music), false);
        assert_eq!(names(&music), ["z", "A.OGG", "b.mp3", "rec.xml"]);
        sort(&mut music, By::Size);
        assert_eq!(names(&music), ["z", "A.OGG", "b.mp3", "rec.xml"]);
        sort(&mut music, By::Name);
        assert_eq!(names(&music), ["A.OGG", "b.mp3", "rec.xml", "z"]);
        assert_eq!(look(Some(Kind::Picture), true).len(), 6);
        delete(&dir.join("rec.ts")).unwrap();
        assert!(!dir.join("rec.xml").exists());
        delete(&dir).unwrap();
        assert!(!dir.exists());
    }

    /// GUI-PLAY-04, GUI-MUSIC-16
    #[test]
    fn directories_and_playlists() {
        let dir = dir("lists");
        std::fs::create_dir_all(dir.join("sub")).unwrap();
        for name in ["2.mp3", "1.mp3", "sub/3.mp3", "film.mkv"] {
            std::fs::write(dir.join(name), "").unwrap();
        }
        let list = "\u{feff}#EXTM3U\r\n#EXTINF:61,Some One - A Song\r\nsub\\3.mp3\r\n\r\nhttp://radio/x\r\n";
        std::fs::write(dir.join("list.m3u"), list).unwrap();
        let of = |goes| collect(vec![goes], Kind::Music, || true);
        let all = of(Goes::Into(Place::Dir(dir.clone())));
        assert_eq!(all.iter().map(|track| track.name.as_str()).collect::<Vec<_>>(), ["3", "1", "2"]);
        let listed = of(Goes::Plays(Kind::Music, Track::file(&dir.join("list.m3u"))));
        let place = dir.join("sub/3.mp3").display().to_string();
        assert_eq!((listed[0].address.as_str(), listed[0].name.as_str()), (place.as_str(), "A Song"));
        assert_eq!((listed[0].by.as_str(), listed[0].length.as_secs()), ("Some One", 61));
        assert_eq!((listed[1].address.as_str(), listed[1].by.as_str()), ("http://radio/x", ""));
        save(&dir.join("saved.m3u"), &listed).unwrap();
        assert_eq!(expand(Track::file(&dir.join("saved.m3u"))), listed);
        assert!(collect(vec![Goes::Into(Place::Dir(dir.clone()))], Kind::Music, || false).is_empty());
        std::fs::remove_dir_all(dir).unwrap();

        let pls =
            playlist("\u{feff}[playlist]\nFile1=http://a/b?c=d\nTitle1=One\nLength1=-1\nFile2=/x/two.mp3\n", None);
        assert_eq!(
            pls.iter().map(|t| (t.address.as_str(), t.name.as_str())).collect::<Vec<_>>(),
            [("http://a/b?c=d", "One"), ("/x/two.mp3", "two")]
        );
        let named = "#EXTINF:5 logo=\"a,b\",By - \"One\", Two\nE=mc2.mp3\n#EXTINF:6,Next\n[sub] x=y.mp3\n";
        assert_eq!(
            playlist(named, None).iter().map(|t| (t.address.as_str(), t.name.as_str())).collect::<Vec<_>>(),
            [("E=mc2.mp3", "\"One\", Two"), ("[sub] x=y.mp3", "Next")]
        );
        // a page of the player's own kind is left to it
        assert!(!is_playlist("http://a/live.m3u8?x=1") && is_playlist("http://a/live.m3u?x=1"));
    }

    /// GUI-MUSIC-23, 24
    #[test]
    fn lists_of_stations() {
        let own =
            stations(r#"<list><station url="http://a" name="A" logo="http://l"/><station url="x" name="B"/></list>"#);
        assert_eq!(own.len(), 1);
        assert_eq!((own[0].name.as_str(), own[0].logo.as_str()), ("A", "http://l"));
        assert!(stations("<broken").is_empty());

        let entry = |address, codec| {
            format!(
                r#"{{"name":" S ","url":"{address}","url_resolved":"http://x","favicon":"http://l","codec":"{codec}"}}"#
            )
        };
        let all =
            [entry("http://s", "MP3"), entry("http://s", "AAC"), entry("http://t", "AAC,H.264"), entry("", "MP3")];
        let found = directory(format!("[{}]", all.join(",")).as_bytes()).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].address.as_str(), found[0].name.as_str()), ("http://s", "S"));
        assert_eq!(found[0].logo, "http://l");
        assert!(directory(b"<html>").is_err());
    }

    #[test]
    fn the_last_directory_is_kept() {
        let dir = std::env::temp_dir().join(format!("nn-media-{}-directory", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let cache = Cache::open(&dir);
        let ask = |answer| listed_or_kept("http://d", answer, cache.as_ref());
        let gone = || Err(io::Error::other("gone"));
        assert!(ask(gone()).is_err() && ask(Ok(b"[]".to_vec())).is_err());
        let found = ask(Ok(br#"[{"name":"S","url":"http://s"}]"#.to_vec())).unwrap();
        assert_eq!(found[0].name, "S");
        for answer in [gone(), Ok(b"[]".to_vec()), Ok(b"<html>".to_vec())] {
            assert_eq!(ask(answer).unwrap(), found);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
