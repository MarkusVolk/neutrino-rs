//! One recording or timeshift, from its name to the finished files.

use crate::engine::{Engine, why};
use crate::info::{AudioTrack, xml_of};
use crate::names::{self, Parts, TIMESHIFT, file_name, free_base, with_suffix};
use crate::rules::ScrambleWatch;
use crate::streams::{self, Selection};
use crate::timeshift::KEEP;
use crate::{Drives, End, LocalTime, MovieInfo, Options, Source, Status, Why, library, psi};
use nn_dvb::ChannelId;
use nn_dvb::psi::{Pmt, Stream};
use rustix::io::Errno;
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, File};
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Recording,
    /// Is thrown away at the end, unless it is kept.
    Timeshift,
}

/// The time for names, and the one that does not jump when the clock is set.
#[derive(Clone, Copy, Debug)]
pub struct Now {
    pub local: LocalTime,
    pub at: Instant,
}

/// What the guide says about what is recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Programme {
    pub event: u64,
    /// Its planned start, 0 if nobody knows.
    pub start: i64,
    pub title: String,
    pub subtitle: String,
    pub description: String,
    pub genre: u32,
    pub age: u32,
    pub minutes: u32,
    /// When a film was made.
    pub year: u32,
}

/// What is to be recorded.
#[derive(Clone, Debug)]
pub struct Job {
    pub kind: Kind,
    pub channel: ChannelId,
    pub channel_name: String,
    /// If the guide has forgotten it by now, only the title, which the timer knows.
    pub programme: Programme,
    /// None for a source that brings its own tables, as one for a web channel.
    pub pmt: Option<Pmt>,
    pub selection: Selection,
    /// The track that is heard live.
    pub live_track: Option<u16>,
    /// By PID: the language in words or the text of the guide. The codec is added here.
    pub track_names: HashMap<u16, String>,
    /// Another directory than the usual one.
    pub directory: Option<PathBuf>,
}

#[derive(Debug)]
pub enum StartError {
    /// Neither the directory of the job nor the usual one can be used.
    Directory(io::Error),
    /// All numbers for the name are taken.
    Name(PathBuf),
    /// The channel has nothing to record.
    NoStreams,
    File(End),
}

impl fmt::Display for StartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Directory(e) => write!(f, "no directory for the recording: {e}"),
            Self::Name(base) => write!(f, "no free name beside {}", base.display()),
            Self::NoStreams => f.write_str("nothing to record on this channel"),
            Self::File(end) => f.write_str(&end.detail),
        }
    }
}

impl std::error::Error for StartError {}

#[derive(Debug)]
pub enum KeepError {
    /// It is a recording already.
    NoTimeshift,
    Start(StartError),
    /// The recordings are on another drive: that would be a copy.
    OtherDrive,
    Io(io::Error),
}

impl fmt::Display for KeepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoTimeshift => f.write_str("no timeshift"),
            Self::Start(e) => e.fmt(f),
            Self::OtherDrive => f.write_str("the recordings are on another drive than the timeshift"),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for KeepError {}

/// What a new PMT did.
#[derive(Debug)]
pub enum Change {
    None,
    /// More streams go into the same file.
    Added,
    /// The picture is another one: this file is finished and a new one runs. That of a timeshift is to be deleted.
    NewFile(Box<Finished>),
}

#[derive(Debug)]
pub struct Finished {
    pub path: PathBuf,
    pub info: MovieInfo,
    pub status: Status,
    /// The information could not be written; the recording itself is there.
    pub info_error: Option<io::Error>,
}

/// How a kept timeshift gets rid of its first name.
#[derive(Debug, Default)]
enum FirstName {
    #[default]
    None,
    /// The file has both; this one goes, once nobody can be playing it any more.
    Remove(PathBuf),
    /// Without hard links the file still has it and gets this one at the end.
    Become(PathBuf),
}

/// A running recording. Calls that touch the drive may take as long as it needs to spin up.
pub struct Recording {
    job: Job,
    options: Options,
    drives: Drives,
    engine: Option<Engine>,
    /// The file without `.ts`.
    base: PathBuf,
    /// Device and number of the file: only as long as it is there, anything is written beside it.
    identity: (u64, u64),
    info: MovieInfo,
    pids: Vec<u16>,
    /// What the tables in the file say.
    declared: Vec<Stream>,
    clock: u16,
    started: Instant,
    watch: ScrambleWatch,
    first_name: FirstName,
}

impl Recording {
    pub fn start(
        source: Box<dyn Source>,
        job: Job,
        options: &Options,
        drives: &Drives,
        now: &Now,
    ) -> Result<Self, StartError> {
        let mut recording = Self {
            job,
            options: options.clone(),
            drives: drives.clone(),
            engine: None,
            base: PathBuf::new(),
            identity: (0, 0),
            info: MovieInfo::default(),
            pids: Vec::new(),
            declared: Vec::new(),
            clock: 0,
            started: now.at,
            watch: ScrambleWatch::default(),
            first_name: FirstName::None,
        };
        recording.open(source, now)?;
        Ok(recording)
    }

    pub fn job(&self) -> &Job {
        &self.job
    }

    /// The file it is written to. It changes with `Change::NewFile` and `keep`.
    pub fn path(&self) -> PathBuf {
        with_suffix(&self.base, ".ts")
    }

    /// As of the start; the marks of the viewer are only in the file.
    pub fn info(&self) -> &MovieInfo {
        &self.info
    }

    pub fn age(&self, now: &Now) -> Duration {
        now.at.saturating_duration_since(self.started)
    }

    /// To be asked every few seconds: whether it still runs, and what to warn of.
    pub fn status(&self) -> Status {
        let gone = || End { why: Why::SourceFailed, detail: "not running".into() };
        self.engine.as_ref().map_or_else(|| Status { end: Some(gone()), ..Default::default() }, Engine::status)
    }

    /// To be asked every 5 seconds: true once, when the recording stays scrambled.
    pub fn became_scrambled(&mut self, now: &Now) -> bool {
        let watched = self.job.kind == Kind::Recording && self.job.pmt.is_some();
        let scrambled = self.engine.as_ref().is_some_and(Engine::scrambled);
        watched && self.watch.check(self.age(now), scrambled)
    }

    /// The channel has a new PMT. What goes stays in the file, what comes is added to it. On an error nothing runs any
    /// more; what was recorded before is finished then.
    pub fn update(&mut self, pmt: &Pmt, names: HashMap<u16, String>, now: &Now) -> Result<Change, StartError> {
        let Some(old) = &self.job.pmt else { return Ok(Change::None) };
        let new_video = old.video != pmt.video;
        self.job.track_names.extend(names);
        if new_video {
            self.job.pmt = Some(pmt.clone());
            let (source, finished) = self.close(now, |_| {});
            self.open(source.ok_or(StartError::NoStreams)?, now)?;
            return Ok(Change::NewFile(Box::new(finished)));
        }
        let limit = streams::MAX_STREAMS + usize::from(pmt.video.is_some());
        let selected = self.job.selection.pids(pmt);
        let new: Vec<u16> = selected.into_iter().filter(|pid| !self.pids.contains(pid)).collect();
        let new = &new[..new.len().min(limit.saturating_sub(self.pids.len()))];
        let new_clock = pmt.pcr != self.clock;
        self.job.pmt = Some(pmt.clone());
        if new.is_empty() && !new_clock {
            return Ok(Change::None);
        }
        self.clock = pmt.pcr;
        self.pids.extend(new);
        self.declared.extend(pmt.streams.iter().filter(|stream| new.contains(&stream.pid)).cloned());
        let tracks = self.tracks(pmt).into_iter().filter(|track| new.contains(&track.pid));
        let tracks: Vec<_> = tracks.map(|track| AudioTrack { selected: false, ..track }).collect();
        self.info.audio.extend(tracks.iter().cloned());
        if let Some(engine) = &self.engine {
            engine.change(self.pids.clone(), psi::tables(&self.declared, self.clock));
        }
        if !tracks.is_empty() {
            let _ = self.write_info(|info| info.audio.extend(tracks));
        }
        Ok(Change::Added)
    }

    /// Stops it. `edit` gets the information as it is on the drive now, with the length, to add what only the end
    /// tells, as `marks::Timeline` does.
    pub fn finish(mut self, now: &Now, edit: impl FnOnce(&mut MovieInfo)) -> Finished {
        self.close(now, edit).1
    }

    /// Stops it and deletes its files: the end of a timeshift nobody plays.
    pub fn discard(mut self) {
        self.engine = None;
        if self.is_there() {
            let _ = fs::remove_file(self.path());
            let _ = fs::remove_file(xml_of(&self.path()));
        }
    }

    /// Turns the timeshift into a recording with all it holds, without a copy. A player goes on under the old name. The
    /// recording starts at its beginning, or here, by a mark. On an error it stays a timeshift.
    pub fn keep(&mut self, from_start: bool, now: &Now) -> Result<(), KeepError> {
        if self.job.kind != Kind::Timeshift {
            return Err(KeepError::NoTimeshift);
        }
        let dir = self.drives.choose(&[&self.options.directory]).map_err(StartError::Directory);
        let dir = dir.map_err(KeepError::Start)?.to_owned();
        let to = self.name(&dir, Kind::Recording, now).map_err(KeepError::Start)?;
        let from = self.base.clone();
        let base = match link(&from, &to, &dir) {
            Ok(base) => {
                self.first_name = FirstName::Remove(from.clone());
                base
            }
            Err(e) => match Errno::from_io_error(&e) {
                Some(Errno::PERM | Errno::NOTSUP | Errno::MLINK | Errno::NOSYS) => {
                    // if the program does not get to the end, the next start finds the name here
                    let note = [to.as_os_str().as_encoded_bytes(), b"\n"].concat();
                    nn_config::write(&with_suffix(&from, KEEP), &note, 0o644).map_err(KeepError::Io)?;
                    self.first_name = FirstName::Become(to);
                    from.clone()
                }
                Some(Errno::XDEV) => return Err(KeepError::OtherDrive),
                _ => return Err(KeepError::Io(e)),
            },
        };
        let start = if from_start { 0 } else { seconds(self.age(now)) };
        let old = MovieInfo::load(&self.path()).ok().flatten();
        self.info = MovieInfo { start, ..old.unwrap_or_else(|| self.info.clone()) };
        self.job.kind = Kind::Recording;
        self.base = base;
        let _ = self.info.save(&self.path());
        if self.base != from {
            let _ = fs::remove_file(with_suffix(&from, ".xml"));
        }
        Ok(())
    }

    fn open(&mut self, source: Box<dyn Source>, now: &Now) -> Result<(), StartError> {
        let (mut head, mut pids, mut streams, mut clock) = (Vec::new(), Vec::new(), Vec::new(), 0);
        if let Some(pmt) = &self.job.pmt {
            pids = self.job.selection.pids(pmt);
            if pids.iter().all(|&pid| pid == pmt.pcr) && pmt.video.is_none() && pmt.audio.is_empty() {
                return Err(StartError::NoStreams);
            }
            streams = pmt.streams.iter().filter(|stream| pids.contains(&stream.pid)).cloned().collect();
            clock = pmt.pcr;
            head = psi::tables(&streams, clock);
        }
        let usual = match self.job.kind {
            Kind::Recording => &self.options.directory,
            Kind::Timeshift => &self.options.timeshift_directory,
        };
        let wanted = [self.job.directory.as_ref().unwrap_or(usual), &self.options.directory];
        let dir = self.drives.choose(&wanted.map(PathBuf::as_path)).map_err(StartError::Directory)?;
        self.base = self.name(dir, self.job.kind, now)?;
        self.info = self.describe();

        let failed = |why, e: io::Error| StartError::File(End { why, detail: e.to_string() });
        let path = self.path();
        let file = File::options().write(true).create_new(true).open(&path).map_err(|e| failed(why(&e), e))?;
        let meta = file.metadata().map_err(|e| failed(Why::Drive, e))?;
        self.identity = (meta.dev(), meta.ino());
        // without it the recording is still worth having, and the end tries again
        let _ = self.info.save(&path);
        match Engine::start(source, file, &head, &pids, self.options.buffer) {
            Ok(engine) => self.engine = Some(engine),
            Err((why, e)) => {
                let _ = fs::remove_file(&path);
                let _ = fs::remove_file(xml_of(&path));
                return Err(failed(why, e));
            }
        }
        (self.pids, self.declared, self.clock) = (pids, streams, clock);
        (self.started, self.watch) = (now.at, ScrambleWatch::default());
        Ok(())
    }

    fn close(&mut self, now: &Now, edit: impl FnOnce(&mut MovieInfo)) -> (Option<Box<dyn Source>>, Finished) {
        let (source, status) = match self.engine.take() {
            Some(engine) => engine.stop(),
            None => (None, self.status()),
        };
        let minutes = (seconds(self.age(now)) + 30) / 60;
        let written = self.write_info(|info| {
            info.minutes = minutes;
            edit(info);
        });
        if self.is_there() {
            match std::mem::take(&mut self.first_name) {
                FirstName::None => {}
                FirstName::Remove(first) => {
                    let _ = fs::remove_file(with_suffix(&first, ".ts"));
                }
                FirstName::Become(last) => {
                    // the note stays if that fails, and the next start tries again
                    if let Ok(base) = settle(&self.base, &last) {
                        self.base = base;
                    }
                }
            }
        }
        library::has_ended(&self.path());
        let info_error = written.err();
        (source, Finished { path: self.path(), info: self.info.clone(), status, info_error })
    }

    /// To what the file says now, which the viewer may have changed.
    fn write_info(&mut self, change: impl FnOnce(&mut MovieInfo)) -> io::Result<()> {
        if !self.is_there() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "the recording is gone"));
        }
        self.info = MovieInfo::update(&self.path(), || self.info.clone(), change)?;
        Ok(())
    }

    /// Not if it was deleted, or if its drive was, and the path leads elsewhere now.
    fn is_there(&self) -> bool {
        fs::metadata(self.path()).is_ok_and(|meta| (meta.dev(), meta.ino()) == self.identity)
    }

    fn name(&self, dir: &Path, kind: Kind, now: &Now) -> Result<PathBuf, StartError> {
        base_for(&self.options, dir, kind, &self.job.channel_name, &self.job.programme, &now.local)
    }

    fn describe(&self) -> MovieInfo {
        let mut info = describe(self.job.channel, &self.job.channel_name, &self.job.programme);
        if let Some(pmt) = &self.job.pmt {
            info.mode = if pmt.video.is_some() { 1 } else { 2 };
            (info.video_pid, info.video_type) =
                pmt.video.map_or((0, 0), |(pid, codec)| (pid, streams::video_type(codec)));
            info.audio = self.tracks(pmt);
            info.teletext_pid = pmt.streams.iter().find(|stream| stream.is_teletext()).map_or(0, |stream| stream.pid);
        }
        info
    }

    fn tracks(&self, pmt: &Pmt) -> Vec<AudioTrack> {
        let tracks = self.job.selection.tracks(pmt);
        let track = |track: &&nn_dvb::psi::Audio| AudioTrack {
            pid: track.pid,
            kind: streams::audio_type(track.codec),
            selected: self.job.live_track == Some(track.pid),
            name: streams::track_name(self.job.track_names.get(&track.pid).unwrap_or(&track.language), track.codec),
        };
        tracks.iter().map(track).collect()
    }
}

/// A free name in this directory, without `.ts`.
pub(crate) fn base_for(
    options: &Options,
    dir: &Path,
    kind: Kind,
    channel: &str,
    programme: &Programme,
    now: &LocalTime,
) -> Result<PathBuf, StartError> {
    let Programme { title, subtitle, .. } = programme;
    let name = file_name(&options.template, Parts { channel, title, subtitle }, now);
    let (mut dir, mut suffix) = (dir.to_owned(), TIMESHIFT);
    if kind == Kind::Recording {
        suffix = "";
        let own = names::channel_directory(channel).filter(|_| options.channel_directories);
        if let Some(own) = own.map(|own| dir.join(own)).filter(|own| fs::create_dir_all(own).is_ok()) {
            dir = own;
        }
    }
    let base = dir.join(name);
    free_base(&base, suffix).ok_or(StartError::Name(base))
}

/// What the guide says.
pub(crate) fn describe(channel: ChannelId, channel_name: &str, programme: &Programme) -> MovieInfo {
    let or = |text: &str, other: &str| if text.is_empty() { other.to_owned() } else { text.to_owned() };
    MovieInfo {
        channel_name: or(channel_name, "unknown"),
        title: or(&programme.title, "not available"),
        channel: channel.0,
        subtitle: programme.subtitle.clone(),
        description: programme.description.clone(),
        event: programme.event,
        genre: programme.genre,
        minutes: programme.minutes,
        year: programme.year,
        age: programme.age,
        ..Default::default()
    }
}

fn seconds(time: Duration) -> u32 {
    u32::try_from(time.as_secs()).unwrap_or(u32::MAX - 30)
}

/// Gives the file of the timeshift a second name; the one it got, without the extension.
fn link(from: &Path, to: &Path, dir: &Path) -> io::Result<PathBuf> {
    let ts = with_suffix(from, ".ts");
    let error = match fs::hard_link(&ts, with_suffix(to, ".ts")) {
        Ok(()) => return Ok(to.to_owned()),
        Err(e) => e,
    };
    // in a sandbox the same directory can be mounted twice; the way that stays in one mount leads over the parent
    let identity = |dir: &Path| fs::metadata(dir).map(|meta| (meta.dev(), meta.ino())).ok();
    let parent = from.parent().and_then(Path::parent).filter(|_| Errno::from_io_error(&error) == Some(Errno::XDEV));
    let (Some(parent), Ok(rest)) = (parent, to.strip_prefix(dir)) else { return Err(error) };
    if identity(parent).is_none() || identity(parent) != identity(dir) {
        return Err(error);
    }
    let to = parent.join(rest);
    fs::hard_link(&ts, with_suffix(&to, ".ts")).map(|()| to)
}

/// The kept file gets its name, or one with a number if that was taken meanwhile. The note goes last.
pub(crate) fn settle(from: &Path, to: &Path) -> io::Result<PathBuf> {
    let to = free_base(to, "").ok_or_else(|| io::Error::from(io::ErrorKind::AlreadyExists))?;
    fs::rename(with_suffix(from, ".ts"), with_suffix(&to, ".ts"))?;
    let _ = fs::rename(with_suffix(from, ".xml"), with_suffix(&to, ".xml"));
    let _ = fs::remove_file(with_suffix(from, KEEP));
    Ok(to)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::info::Bookmark;
    use crate::source::Read;
    use crate::streams::tests::{TELETEXT, pmt};
    use crate::testing::{Dir, Script};
    use nn_dvb::psi::{AudioCodec::*, VideoCodec};
    use nn_dvb::ts::PACKET;
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    const LOCAL: LocalTime = LocalTime { year: 2033, month: 5, day: 8, hour: 1, minute: 2, second: 3 };
    const HEAD: u64 = 7 * PACKET as u64;

    struct Test {
        dir: Dir,
        options: Options,
        drives: Drives,
        now: Now,
        given: Arc<Mutex<Vec<Vec<u16>>>>,
    }

    impl Test {
        fn new(name: &str) -> Self {
            let dir = Dir::new(name);
            let options = Options {
                directory: dir.path("movies"),
                timeshift_directory: dir.path("movies/.timeshift"),
                template: String::new(),
                channel_directories: false,
                selection: Selection { audio: 5, teletext: true, subtitles: true },
                buffer: 0,
                demux_buffer: 0,
            };
            let drives = Drives { media: dir.path("none"), memory: true };
            Self { dir, options, drives, now: Now { local: LOCAL, at: Instant::now() }, given: Default::default() }
        }

        fn job(&self, kind: Kind) -> Job {
            let video = Some((0x100, VideoCodec::H264));
            Job {
                kind,
                channel: ChannelId(0x1234),
                channel_name: "One HD".into(),
                programme: Programme { event: 7, title: "Title".into(), minutes: 45, ..Default::default() },
                pmt: Some(pmt(0x100, video, &[(0x102, Mpeg), (0x103, Ac3)], &[(0x104, TELETEXT)])),
                selection: self.options.selection,
                live_track: Some(0x103),
                track_names: HashMap::from([(0x103, "German".into())]),
                directory: None,
            }
        }

        fn start(&self, job: Job) -> Result<Recording, StartError> {
            let source = Script { given: self.given.clone(), ..Script::new(vec![Read::Data(PACKET); 3]).endless() };
            Recording::start(Box::new(source), job, &self.options, &self.drives, &self.now)
        }

        fn later(&self, seconds: u64) -> Now {
            Now { at: self.now.at + Duration::from_secs(seconds), ..self.now }
        }

        fn names(&self, dir: &str) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(self.dir.path(dir)).unwrap().map(|e| e.unwrap().file_name()).collect();
            names.sort();
            names.into_iter().map(|name| name.into_string().unwrap()).filter(|name| name != ".timeshift").collect()
        }
    }

    /// Until so many packets are in the file.
    fn wait(recording: &Recording, packets: u64) {
        while recording.status().size < HEAD + packets * PACKET as u64 {
            std::thread::yield_now();
        }
    }

    #[test]
    fn a_whole_recording() {
        let test = Test::new("whole");
        let recording = test.start(test.job(Kind::Recording)).unwrap();
        let path = test.dir.path("movies/One_HD_Title_20330508_010203.ts");
        assert_eq!(recording.path(), path);
        assert_eq!(*test.given.lock().unwrap(), [[0x100, 0x102, 0x103, 0x104]]);
        let info = MovieInfo::load(&path).unwrap().unwrap();
        assert_eq!((info.title.as_str(), info.channel, info.event, info.minutes), ("Title", 0x1234, 7, 45));
        assert_eq!((info.mode, info.video_pid, info.video_type, info.teletext_pid), (1, 0x100, 1, 0x104));
        let tracks: Vec<_> = info.audio.iter().map(|a| (a.pid, a.kind, a.selected, a.name.as_str())).collect();
        assert_eq!(tracks, [(0x102, 1, false, "deu"), (0x103, 0, true, "German (AC3)")]);
        wait(&recording, 3);
        assert_eq!(recording.status().end, None);
        assert!(library::is_busy(&path, SystemTime::now()));

        // a mark that is set meanwhile stays
        let mark = Bookmark { position: 5, jump: 0, name: "m".into() };
        MovieInfo::update(&path, || unreachable!(), |info| assert!(info.add_bookmark(mark.clone()))).unwrap();
        let finished = recording.finish(&test.later(60 * 90 + 30), |info| info.start = 9);
        assert_eq!((&finished.path, finished.info_error.is_none()), (&path, true));
        assert!(!library::is_busy(&path, SystemTime::now()));
        let info = MovieInfo::load(&path).unwrap().unwrap();
        assert_eq!((info.minutes, info.start, info.bookmarks.as_slice()), (91, 9, &[mark][..]));
        assert_eq!(info, finished.info);
        assert_eq!(fs::metadata(&path).unwrap().len(), HEAD + 3 * PACKET as u64);
        assert_eq!(test.names("movies").len(), 2);
    }

    #[test]
    fn missing_data_and_a_directory_per_channel() {
        let mut test = Test::new("channel");
        test.options.channel_directories = true;
        let job = Job { programme: Programme::default(), ..test.job(Kind::Recording) };
        let first = test.start(job.clone()).unwrap();
        let second = test.start(job.clone()).unwrap();
        assert_eq!(first.path(), test.dir.path("movies/One_HD/One_HD_no_title_20330508_010203.ts"));
        assert_eq!(second.path(), test.dir.path("movies/One_HD/One_HD_no_title_20330508_010203_002.ts"));
        let nameless = test.start(Job { channel_name: String::new(), ..job }).unwrap();
        assert_eq!(nameless.path(), test.dir.path("movies/no_channel_no_title_20330508_010203.ts"));
        assert_eq!(
            (nameless.info().title.as_str(), nameless.info().channel_name.as_str()),
            ("not available", "unknown")
        );
    }

    #[test]
    fn a_start_that_fails_leaves_nothing() {
        let mut test = Test::new("fails");
        let nothing = Job { pmt: Some(pmt(0x1f0, None, &[], &[])), ..test.job(Kind::Recording) };
        assert!(matches!(test.start(nothing), Err(StartError::NoStreams)));
        // the directory of the timer is gone, the usual one serves
        test.drives.media = test.dir.path("media");
        fs::create_dir(test.dir.path("media")).unwrap();
        let away = Some(test.dir.path("media/usb/movies"));
        let recording = test.start(Job { directory: away, ..test.job(Kind::Recording) }).unwrap();
        assert!(recording.path().starts_with(&test.options.directory));
        drop(recording);
        test.options.directory = test.dir.path("media/disk");
        assert!(matches!(test.start(test.job(Kind::Recording)), Err(StartError::Directory(_))));
        assert!(test.names("media").is_empty());
    }

    #[test]
    fn new_tracks_go_into_the_same_file() {
        let test = Test::new("tracks");
        let mut recording = test.start(test.job(Kind::Recording)).unwrap();
        let video = Some((0x100, VideoCodec::H264));
        let none = HashMap::new;
        // one goes: nothing happens
        let new = pmt(0x100, video, &[(0x102, Mpeg)], &[]);
        assert!(matches!(recording.update(&new, none(), &test.now), Ok(Change::None)));
        let new = pmt(0x1f0, video, &[(0x102, Mpeg), (0x106, Eac3)], &[]);
        assert!(matches!(recording.update(&new, none(), &test.now), Ok(Change::Added)));
        while test.given.lock().unwrap().len() < 2 {
            std::thread::yield_now();
        }
        assert_eq!(test.given.lock().unwrap()[1], [0x100, 0x102, 0x103, 0x104, 0x1f0, 0x106]);
        wait(&recording, 3);
        let finished = recording.finish(&test.later(60), |_| {});
        assert_eq!(finished.info.audio.iter().map(|a| a.pid).collect::<Vec<_>>(), [0x102, 0x103, 0x106]);
        let data = fs::read(&finished.path).unwrap();
        let table = Pmt::parse(&data[PACKET + 5..2 * PACKET]).unwrap();
        assert_eq!(table.pcr, 0x1f0);
        assert_eq!(table.streams.iter().map(|s| s.pid).collect::<Vec<_>>(), [0x100, 0x102, 0x103, 0x104, 0x106]);
        assert_eq!(data.len() as u64, HEAD + 3 * PACKET as u64);
    }

    #[test]
    fn another_picture_is_another_file() {
        let test = Test::new("picture");
        let mut recording = test.start(test.job(Kind::Recording)).unwrap();
        let first = recording.path();
        wait(&recording, 3);
        let new = pmt(0x200, Some((0x200, VideoCodec::Hevc)), &[(0x201, Mpeg)], &[]);
        let Ok(Change::NewFile(old)) = recording.update(&new, HashMap::new(), &test.later(120)) else { panic!() };
        assert_eq!((&old.path, old.info.minutes), (&first, 2));
        assert_ne!(recording.path(), first);
        assert_eq!((recording.info().video_pid, recording.info().video_type), (0x200, 6));
        let finished = recording.finish(&test.later(180), |_| {});
        assert_eq!(finished.info.minutes, 1);
        assert_eq!(test.given.lock().unwrap()[1], [0x200, 0x201]);
        assert_eq!(test.names("movies").len(), 4);
    }

    #[test]
    fn nothing_is_written_beside_a_recording_that_is_gone() {
        let test = Test::new("gone");
        let recording = test.start(test.job(Kind::Recording)).unwrap();
        fs::remove_file(recording.path()).unwrap();
        fs::remove_file(xml_of(&recording.path())).unwrap();
        // another file under that name, as when a drive was taken away
        fs::write(recording.path(), "other").unwrap();
        let finished = recording.finish(&test.now, |_| {});
        assert!(finished.info_error.is_some());
        assert_eq!(test.names("movies"), ["One_HD_Title_20330508_010203.ts"]);
    }

    #[test]
    fn a_source_with_its_own_tables() {
        let test = Test::new("web");
        let source = Script { given: test.given.clone(), ..Script::new(vec![]) };
        let job = Job { pmt: None, ..test.job(Kind::Recording) };
        let mut recording = Recording::start(Box::new(source), job, &test.options, &test.drives, &test.now).unwrap();
        while recording.status().end.is_none() {
            std::thread::yield_now();
        }
        assert_eq!(recording.status().end.unwrap().why, Why::SourceEnded);
        let table = pmt(0x100, None, &[(0x101, Mpeg)], &[]);
        assert!(matches!(recording.update(&table, HashMap::new(), &test.now), Ok(Change::None)));
        assert!(!recording.became_scrambled(&test.later(60)));
        assert_eq!(recording.finish(&test.now, |_| {}).status.size, 0);
    }

    #[test]
    fn a_timeshift_that_is_thrown_away() {
        let mut test = Test::new("shift");
        test.options.channel_directories = true;
        let shift = test.start(test.job(Kind::Timeshift)).unwrap();
        assert_eq!(shift.path(), test.dir.path("movies/.timeshift/One_HD_Title_20330508_010203_temp.ts"));
        shift.discard();
        assert!(test.names("movies/.timeshift").is_empty() && test.names("movies").is_empty());
    }

    #[test]
    fn a_timeshift_that_is_kept() {
        let test = Test::new("keep");
        let mut shift = test.start(test.job(Kind::Timeshift)).unwrap();
        let first = shift.path();
        MovieInfo::update(&first, || unreachable!(), |info| info.stopped_at = 4).unwrap();
        shift.keep(false, &test.later(100)).unwrap();
        assert!(matches!(shift.keep(false, &test.now), Err(KeepError::NoTimeshift)));
        assert_eq!(shift.path(), test.dir.path("movies/One_HD_Title_20330508_010203.ts"));
        // the player still has the old name
        assert_eq!(test.names("movies/.timeshift"), ["One_HD_Title_20330508_010203_temp.ts"]);
        wait(&shift, 3);
        let finished = shift.finish(&test.later(120), |_| {});
        assert_eq!((finished.info.start, finished.info.stopped_at, finished.info.minutes), (100, 4, 2));
        assert_eq!(finished.status.size, HEAD + 3 * PACKET as u64);
        assert!(!first.exists() && test.names("movies").len() == 2);
    }

    #[test]
    fn kept_without_hard_links() {
        let test = Test::new("fat");
        let mut shift = test.start(test.job(Kind::Timeshift)).unwrap();
        // as keep() leaves it where link() is not supported
        let (from, to) = (shift.base.clone(), test.dir.path("movies/Kept"));
        nn_config::write(&with_suffix(&from, KEEP), b"x", 0o644).unwrap();
        (shift.first_name, shift.job.kind) = (FirstName::Become(to.clone()), Kind::Recording);
        let finished = shift.finish(&test.later(60), |_| {});
        assert_eq!(finished.path, with_suffix(&to, ".ts"));
        assert_eq!(test.names("movies"), ["Kept.ts", "Kept.xml"]);
        assert!(test.names("movies/.timeshift").is_empty());
    }
}
