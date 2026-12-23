//! The recordings and films that are there, and what can be done with their files.

use crate::MovieInfo;
use crate::info::xml_of;
use crate::names::{LocalTime, free_base, stamp, titled, with_suffix};
use rustix::fs::{Advice, CWD, RenameFlags, fadvise, renameat_with};
use rustix::io::Errno;
use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Error, ErrorKind, Read, Result, Write};
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, SystemTime};

/// Below a directory of recordings.
const MAX_DEPTH: usize = 10;

/// On a network share nearly all the time goes by waiting for answers.
const WORKERS: usize = 4;

pub(crate) const COVERS: [&str; 2] = ["jpg", "png"];
const FILMS: [&str; 9] = ["avi", "mkv", "mp4", "flv", "mov", "mpg", "mpeg", "m2ts", "iso"];

/// A file that was written to this short a time ago probably still is.
const BUSY: Duration = Duration::from_secs(30);

/// The recordings of this program that ended less than `BUSY` ago, with the time of their last change.
static ENDED: Mutex<Vec<(PathBuf, SystemTime)>> = Mutex::new(Vec::new());

/// Size and time of the last change: if both are the same, so is the file.
type State = (u64, SystemTime);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
    /// None without a file about it.
    pub info: Option<MovieInfo>,
    pub cover: Option<PathBuf>,
    info_state: Option<State>,
}

impl Entry {
    /// The file name for one without a title.
    pub fn title(&self) -> &str {
        let title = self.info.as_ref().map(|info| info.title.as_str()).filter(|title| !title.is_empty());
        title.or_else(|| self.path.file_stem()?.to_str()).unwrap_or_default()
    }

    pub fn is_busy(&self, now: SystemTime) -> bool {
        may_grow(&self.path, self.modified, now)
    }
}

/// Nothing writes to this recording any more.
pub(crate) fn has_ended(path: &Path) {
    let Ok(modified) = fs::metadata(path).and_then(|meta| meta.modified()) else { return };
    let mut ended = ENDED.lock().unwrap_or_else(PoisonError::into_inner);
    ended.retain(|(old, at)| old != path && modified.duration_since(*at).is_ok_and(|age| age < BUSY));
    ended.push((path.to_owned(), modified));
}

fn may_grow(path: &Path, modified: SystemTime, now: SystemTime) -> bool {
    // a time in the future is that of a clock that was wrong
    now.duration_since(modified).is_ok_and(|age| age < BUSY) && {
        let ended = ENDED.lock().unwrap_or_else(PoisonError::into_inner);
        !ended.iter().any(|(old, at)| old == path && modified <= *at)
    }
}

/// Whether a file may be a recording that is not finished, of this program or another one.
pub fn is_busy(path: &Path, now: SystemTime) -> bool {
    let modified = fs::metadata(path).and_then(|meta| meta.modified());
    modified.is_ok_and(|modified| may_grow(path, modified, now))
}

enum Message {
    Entry(Box<Entry>),
    Failed(PathBuf),
}

struct Found {
    path: PathBuf,
    has_info: bool,
    cover: Option<PathBuf>,
}

/// Looks through directories in the background. Dropping it ends the search, after the answer it is just waiting for.
#[derive(Debug)]
pub struct Scan {
    messages: Receiver<Message>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    failed: Vec<PathBuf>,
    done: bool,
}

impl Scan {
    /// `films` wants other files than recordings, too. What is `known` from an earlier search is only read again if it
    /// has changed.
    pub fn start(dirs: Vec<PathBuf>, films: bool, known: Vec<Entry>) -> Result<Self> {
        let (sender, messages) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let cancelled = cancel.clone();
        let known = known.into_iter().map(|entry| (entry.path.clone(), entry)).collect();
        let run = move || scan(&dirs, films, &known, &sender, &cancelled);
        let thread = thread::Builder::new().name("n:scan".into()).spawn(run)?;
        Ok(Self { messages, cancel, thread: Some(thread), failed: Vec::new(), done: false })
    }

    /// What was found since the last call, in no order; does not wait.
    pub fn poll(&mut self) -> Vec<Entry> {
        let mut entries = Vec::new();
        loop {
            match self.messages.try_recv() {
                Ok(message) => self.take(message, &mut entries),
                Err(TryRecvError::Empty) => return entries,
                Err(TryRecvError::Disconnected) => {
                    self.done = true;
                    return entries;
                }
            }
        }
    }

    /// The same, but waits for the first one.
    pub fn wait(&mut self, timeout: Duration) -> Vec<Entry> {
        let mut entries = Vec::new();
        match self.messages.recv_timeout(timeout) {
            Ok(message) => self.take(message, &mut entries),
            Err(RecvTimeoutError::Timeout) => return entries,
            Err(RecvTimeoutError::Disconnected) => self.done = true,
        }
        entries.append(&mut self.poll());
        entries
    }

    /// Everything was delivered.
    pub fn is_done(&self) -> bool {
        self.done
    }

    /// Directories that could not be read, as those of a share that is not there: what was in them is not gone.
    pub fn failed(&self) -> &[PathBuf] {
        &self.failed
    }

    fn take(&mut self, message: Message, entries: &mut Vec<Entry>) {
        match message {
            Message::Entry(entry) => entries.push(*entry),
            Message::Failed(dir) => self.failed.push(dir),
        }
    }
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn scan(dirs: &[PathBuf], films: bool, known: &HashMap<PathBuf, Entry>, sender: &Sender<Message>, cancel: &AtomicBool) {
    let (files, found) = mpsc::channel::<Found>();
    let found = Mutex::new(found);
    thread::scope(|scope| {
        for _ in 0..WORKERS {
            // without a worker more it only takes longer
            let _ = thread::Builder::new().spawn_scoped(scope, || {
                while let Some(file) = next(&found).filter(|_| !cancel.load(Relaxed)) {
                    if let Some(entry) = look_at(file, known) {
                        let _ = sender.send(Message::Entry(Box::new(entry)));
                    }
                }
            });
        }
        let mut walk = Walk { films, files, sender, cancel, seen: HashSet::new() };
        for dir in dirs {
            walk.directory(dir, 0);
        }
        // the workers end when there is no more to come
        drop(walk);
    });
}

fn next(found: &Mutex<Receiver<Found>>) -> Option<Found> {
    found.lock().ok()?.recv().ok()
}

struct Walk<'a> {
    films: bool,
    files: Sender<Found>,
    sender: &'a Sender<Message>,
    cancel: &'a AtomicBool,
    /// Device and number of each directory: one may be below another or be reached by a link.
    seen: HashSet<(u64, u64)>,
}

impl Walk<'_> {
    fn directory(&mut self, dir: &Path, depth: usize) {
        if self.cancel.load(Relaxed) {
            return;
        }
        let read = fs::metadata(dir).and_then(|meta| {
            let new = self.seen.insert((meta.dev(), meta.ino()));
            if new { self.read(dir).map(Some) } else { Ok(None) }
        });
        match read {
            Ok(Some(dirs)) if depth < MAX_DEPTH => {
                for dir in dirs {
                    self.directory(&dir, depth + 1);
                }
            }
            Ok(_) => {}
            Err(_) => {
                let _ = self.sender.send(Message::Failed(dir.to_owned()));
            }
        }
    }

    /// Passes on the films of a directory and returns the directories in it.
    fn read(&mut self, dir: &Path) -> Result<Vec<PathBuf>> {
        let (mut dirs, mut movies, mut names, mut infos) = (Vec::new(), Vec::new(), HashSet::new(), HashSet::new());
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            let name = entry.file_name();
            if name.as_encoded_bytes().starts_with(b".") {
                continue;
            }
            // of anything else than a link the directory itself tells what it is
            let kind = entry.file_type()?;
            let is_movie = self.is_movie(&name);
            let is_dir = kind.is_dir() || !kind.is_file() && !is_movie && entry.path().is_dir();
            if is_dir {
                dirs.push(entry.path());
            } else if is_movie {
                movies.push(name.clone());
            }
            infos.insert(name.to_ascii_lowercase());
            names.insert(name);
        }
        for name in movies {
            let with = |extension: &str| Path::new(&name).with_extension(extension).into_os_string();
            // a file system that ignores case opens it under any spelling
            let has_info = infos.contains(&with("xml").to_ascii_lowercase());
            let cover = COVERS.iter().map(|extension| with(extension)).find(|cover| names.contains(cover));
            let _ =
                self.files.send(Found { has_info, cover: cover.map(|cover| dir.join(cover)), path: dir.join(name) });
        }
        Ok(dirs)
    }

    fn is_movie(&self, name: &OsStr) -> bool {
        let Some(extension) = Path::new(name).extension() else { return false };
        extension == "ts" || self.films && FILMS.iter().any(|film| extension.eq_ignore_ascii_case(film))
    }
}

fn look_at(file: Found, known: &HashMap<PathBuf, Entry>) -> Option<Entry> {
    let Found { path, has_info, cover } = file;
    let state = |meta: fs::Metadata| Some((meta.len(), meta.modified().ok()?));
    let meta = fs::metadata(&path).ok().filter(|meta| meta.is_file())?;
    let (size, modified) = state(meta)?;
    let xml = xml_of(&path);
    let info_state = if has_info { fs::metadata(&xml).ok().and_then(state) } else { None };
    let old = known.get(&path).filter(|old| info_state.is_some() && old.info_state == info_state);
    let info = match old {
        Some(old) => old.info.clone(),
        // one that cannot be read is left out, the recording is still there
        None => info_state.and_then(|_| MovieInfo::load(&path).ok().flatten()),
    };
    Some(Entry { path, size, modified, info, cover, info_state })
}

/// Deletes a film and what belongs to it. That may take seconds for a long one. Whoever calls this has made sure that
/// it is not being recorded.
pub fn delete(path: &Path) -> Result<()> {
    remove(path)?;
    for companion in companions(path) {
        // nobody misses them, and without the film they are in no list
        let _ = remove(&companion);
    }
    Ok(())
}

/// Gives a recording a new title and its files the name the recorder would give them; the channel and the time stay.
/// Returns the new path. `local` turns the time of the file into that on the wall.
pub fn rename(path: &Path, title: &str, local: impl FnOnce(SystemTime) -> LocalTime) -> Result<PathBuf> {
    let title = title.trim();
    if title.is_empty() {
        return Err(Error::new(ErrorKind::InvalidInput, "the title is empty"));
    }
    let modified = fs::metadata(path)?.modified()?;
    let mut info = MovieInfo::load(path)?.unwrap_or_default();
    let name = path.file_stem().and_then(OsStr::to_str).unwrap_or_default();
    let stamp = stamp(name).map_or_else(|| local(modified).stamp(), str::to_owned);
    let extension = path.extension().unwrap_or_default().to_string_lossy();
    let new = path.with_file_name(format!("{}.{extension}", titled(&info.channel_name, title, &stamp)));
    if new == path {
        MovieInfo::update(path, || info, |info| info.title = title.to_owned())?;
        return Ok(new);
    }
    if fs::symlink_metadata(&new).is_ok() {
        return Err(Error::new(ErrorKind::AlreadyExists, "a recording has that name already"));
    }
    // at no moment is the recording without its information
    info.title = title.to_owned();
    info.save(&new)?;
    if let Err(e) = rename_new(path, &new) {
        let _ = fs::remove_file(xml_of(&new));
        return Err(e);
    }
    for extension in COVERS {
        let _ = fs::rename(path.with_extension(extension), new.with_extension(extension));
    }
    let _ = fs::remove_file(xml_of(path));
    Ok(new)
}

/// Moves a film with all that belongs to it to another directory, under its name, or with a number if that is taken.
/// To another drive it is a copy: `progress` gets the bytes that are through and stops it with false.
pub fn move_to(path: &Path, dir: &Path, mut progress: impl FnMut(u64) -> bool) -> Result<PathBuf> {
    let (Some(name), Some(stem)) = (path.file_name(), path.file_stem()) else {
        return Err(ErrorKind::InvalidInput.into());
    };
    if path.parent() == Some(dir) {
        return Ok(path.to_owned());
    }
    let mut new = dir.join(name);
    if fs::symlink_metadata(&new).is_ok() {
        let base = free_base(&dir.join(stem), "").ok_or(ErrorKind::AlreadyExists)?;
        new = with_suffix(&base, &format!(".{}", path.extension().unwrap_or_default().to_string_lossy()));
    }
    // first the small ones: a film never stands there without its title
    let pairs = companions(path).into_iter().zip(companions(&new)).filter(|(from, _)| from.exists());
    let pairs: Vec<_> = pairs.collect();
    let mut result = pairs.iter().try_for_each(|(from, to)| fs::copy(from, to).map(drop));
    if result.is_ok() {
        result = match rename_new(path, &new) {
            Err(e) if Errno::from_io_error(&e) == Some(Errno::XDEV) => {
                copy(path, &new, &mut progress).and_then(|()| fs::remove_file(path))
            }
            result => result,
        };
    }
    match &result {
        Ok(()) => pairs.iter().for_each(|(from, _)| drop(fs::remove_file(from))),
        // if only the deletion failed, there are two whole films, which is no reason to take one away
        Err(_) if new.exists() => {}
        Err(_) => pairs.iter().for_each(|(_, to)| drop(fs::remove_file(to))),
    }
    result.map(|()| new)
}

fn copy(from: &Path, to: &Path, progress: &mut dyn FnMut(u64) -> bool) -> Result<()> {
    const STEP: usize = 1 << 20;
    const SYNC_STEPS: u64 = 16;
    let part = with_suffix(to, ".part");
    let mut write = || {
        let mut source = File::open(from)?;
        let mut target = File::create(&part)?;
        let mut buffer = vec![0; STEP];
        let mut copied = 0;
        for step in 1.. {
            let length = match source.read(&mut buffer) {
                Ok(0) => break,
                Ok(length) => length,
                Err(e) if e.kind() == ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            target.write_all(&buffer[..length])?;
            copied += length as u64;
            if step % SYNC_STEPS == 0 {
                // else the memory fills up, and the end takes as long as the rest
                target.sync_data()?;
                let _ = fadvise(&target, 0, None, Advice::DontNeed);
                let _ = fadvise(&source, 0, None, Advice::DontNeed);
            }
            if !progress(copied) {
                return Err(Error::new(ErrorKind::Interrupted, "cancelled"));
            }
        }
        // lists are sorted by it
        let _ = source.metadata().and_then(|meta| target.set_modified(meta.modified()?));
        target.sync_all()?;
        rename_new(&part, to)
    };
    let result = write();
    if result.is_err() {
        let _ = fs::remove_file(&part);
    }
    result
}

fn companions(path: &Path) -> Vec<PathBuf> {
    std::iter::once("xml").chain(COVERS).map(|extension| path.with_extension(extension)).collect()
}

fn remove(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Never over another file, where the file system can do that.
fn rename_new(from: &Path, to: &Path) -> Result<()> {
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Err(Errno::INVAL | Errno::NOSYS | Errno::NOTSUP) if fs::symlink_metadata(to).is_err() => fs::rename(from, to),
        result => Ok(result?),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::Dir;
    use std::os::unix::fs::symlink;

    fn info(title: &str) -> MovieInfo {
        MovieInfo { title: title.into(), channel_name: "One HD".into(), ..Default::default() }
    }

    fn all(dirs: &[PathBuf], films: bool, known: Vec<Entry>) -> (Vec<Entry>, Vec<PathBuf>) {
        let mut scan = Scan::start(dirs.to_vec(), films, known).unwrap();
        let mut entries = Vec::new();
        while !scan.is_done() {
            entries.append(&mut scan.wait(Duration::from_secs(10)));
        }
        entries.sort_by(|a, b| a.path.cmp(&b.path));
        (entries, scan.failed().to_vec())
    }

    #[test]
    fn a_search() {
        let dir = Dir::new("scan");
        fs::create_dir_all(dir.path("a/b")).unwrap();
        fs::create_dir(dir.path(".timeshift")).unwrap();
        for name in ["1.ts", "a/2.x.ts", "a/b/3.MKV", ".timeshift/4.ts", ".5.ts", "6.TS", "7.txt", "2.x.jpg", "1.png"] {
            fs::write(dir.path(name), name).unwrap();
        }
        info("One").save(&dir.path("1.ts")).unwrap();
        fs::write(dir.path("a/2.x.XML"), "").unwrap();
        symlink(dir.path(""), dir.path("a/loop")).unwrap();
        symlink(dir.path("nowhere"), dir.path("gone.ts")).unwrap();
        let none = dir.path("none");
        let (entries, failed) = all(&[dir.path(""), dir.path("a"), none.clone()], false, vec![]);
        assert_eq!(entries.iter().map(Entry::title).collect::<Vec<_>>(), ["One", "2.x"]);
        assert_eq!(
            (entries[0].cover.clone(), entries[0].size, entries[1].cover.clone()),
            (Some(dir.path("1.png")), 4, None)
        );
        assert_eq!(failed, [none]);
        assert!(entries[0].is_busy(SystemTime::now()));
        assert!(!entries[0].is_busy(SystemTime::now() + BUSY) && !entries[0].is_busy(SystemTime::UNIX_EPOCH));
        assert_eq!(all(&[dir.path("")], true, vec![]).0.len(), 3);

        // the same file is not read again
        let mut known = entries.clone();
        known[0].info = Some(info("remembered"));
        let again = |known: &Vec<Entry>| all(&[dir.path("")], false, known.clone()).0[0].title().to_owned();
        assert_eq!(again(&known), "remembered");
        info("changed").save(&dir.path("1.ts")).unwrap();
        assert_eq!(again(&known), "changed");
    }

    #[test]
    fn a_search_that_is_dropped() {
        let dir = Dir::new("drop");
        for i in 0..200 {
            fs::write(dir.path(&format!("{i}.ts")), "").unwrap();
        }
        let scan = Scan::start(vec![dir.path("")], false, vec![]).unwrap();
        drop(scan);
        assert_eq!(all(&[dir.path("")], false, vec![]).0.len(), 200);
    }

    fn film(dir: &Dir, name: &str) -> PathBuf {
        let path = dir.path(name);
        for path in [&path, &path.with_extension("jpg"), &path.with_extension("png")] {
            fs::write(path, "x").unwrap();
        }
        info("Old").save(&path).unwrap();
        path
    }

    #[test]
    fn delete_all_of_it() {
        let dir = Dir::new("delete");
        let path = film(&dir, "a.b.ts");
        film(&dir, "a.ts");
        delete(&path).unwrap();
        assert_eq!(dir.names(), ["a.jpg", "a.png", "a.ts", "a.xml"]);
        delete(&path).unwrap();
        fs::create_dir(&path).unwrap();
        fs::write(dir.path("a.b.xml"), "").unwrap();
        assert!(delete(&path).is_err() && dir.path("a.b.xml").exists());
    }

    #[test]
    fn a_new_title() {
        let dir = Dir::new("rename");
        let local = |_| LocalTime { year: 2030, ..Default::default() };
        let path = film(&dir, "One_HD_Old_20330508_010203.ts");
        let new = rename(&path, " New: 1 ", |_| unreachable!()).unwrap();
        assert_eq!(new, dir.path("One_HD_New__1_20330508_010203.ts"));
        assert_eq!(dir.names().len(), 4);
        assert_eq!(MovieInfo::load(&new).unwrap().unwrap().title, "New: 1");
        // another title with the same name
        assert_eq!(rename(&new, "New? 1", local).unwrap(), new);
        assert_eq!(MovieInfo::load(&new).unwrap().unwrap().title, "New? 1");

        let other = film(&dir, "One_HD_Old_20330508_010203.ts");
        assert_eq!(rename(&other, "New: 1", local).unwrap_err().kind(), ErrorKind::AlreadyExists);
        assert_eq!(rename(&other, "  ", local).unwrap_err().kind(), ErrorKind::InvalidInput);
        assert_eq!(MovieInfo::load(&other).unwrap().unwrap().title, "Old");
        let plain = film(&dir, "x.ts");
        assert_eq!(rename(&plain, "T", local).unwrap(), dir.path("One_HD_T_20300000_000000.ts"));
        let long = rename(&other, &"ü".repeat(300), local).unwrap();
        assert!(long.to_str().unwrap().ends_with("ü_20330508_010203.ts"));
    }

    #[test]
    fn to_another_directory() {
        let dir = Dir::new("move");
        fs::create_dir(dir.path("to")).unwrap();
        let path = film(&dir, "a.b.ts");
        let to = dir.path("to");
        assert_eq!(move_to(&path, &dir.path(""), |_| true).unwrap(), path);
        assert_eq!(move_to(&path, &to, |_| true).unwrap(), to.join("a.b.ts"));
        assert_eq!(dir.names(), ["to"]);
        let path = film(&dir, "a.b.ts");
        assert_eq!(move_to(&path, &to, |_| true).unwrap(), to.join("a.b_002.ts"));
        assert_eq!(fs::read_dir(&to).unwrap().count(), 8);
        let path = film(&dir, "a.b.ts");
        assert!(move_to(&path, &dir.path("none"), |_| true).is_err());
        assert_eq!(dir.names().len(), 5);
    }

    #[test]
    fn a_copy() {
        let dir = Dir::new("copy");
        let (from, to) = (dir.path("a"), dir.path("b"));
        let data: Vec<u8> = (0..3 << 20).map(|i| (i >> 9) as u8).collect();
        fs::write(&from, &data).unwrap();
        let old = SystemTime::UNIX_EPOCH + Duration::from_secs(1000);
        File::options().write(true).open(&from).unwrap().set_modified(old).unwrap();
        assert_eq!(copy(&from, &to, &mut |bytes| bytes < 2 << 20).unwrap_err().kind(), ErrorKind::Interrupted);
        assert_eq!(dir.names(), ["a"]);
        copy(&from, &to, &mut |_| true).unwrap();
        assert!(fs::read(&to).unwrap() == data);
        assert_eq!(fs::metadata(&to).unwrap().modified().unwrap(), old);
        assert!(copy(&from, &to, &mut |_| true).is_err());
        assert_eq!(dir.names(), ["a", "b"]);
    }
}
