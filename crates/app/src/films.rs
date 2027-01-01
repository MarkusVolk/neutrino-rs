//! The thread that owns the player, as opening and jumping may wait for a drive or the network; and the search for
//! films.

use crate::media::{Track, expand};
use nn_hal::{AudioTrack, Cancel, Chapter, Drm, Player, SubtitleTrack, Title};
use nn_record::MovieInfo;
use nn_record::cut::Way;
use nn_record::info::Bookmark;
use nn_record::library::{self, Entry, Scan};
use std::cell::Cell;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

/// How often it is asked where the film is.
const LOOK: Duration = Duration::from_millis(250);
/// After so many looks it is asked what the film says about itself.
const ABOUT: u8 = 4;
/// How often it is asked whether a playlist is still wanted.
const WANTED: Duration = Duration::from_millis(100);

/// What to play.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Film {
    /// A file or an address.
    pub address: String,
    /// Where the sound is, if it comes from elsewhere.
    pub sound: String,
    /// Lines for the server.
    pub headers: String,
    pub start: Duration,
    /// It is still being recorded.
    pub growing: bool,
    /// The PID of the sound that was chosen when it was recorded.
    pub audio: Option<u16>,
    pub drm: Option<Drm>,
    /// What it says about itself is wanted, as soon as it changes.
    pub tells: bool,
}

/// What is to be kept about a recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Note {
    /// Where the viewer stopped, and when.
    Stopped(u32, u64),
    Mark(Bookmark),
    Edit(Edit),
}

/// What the viewer knows better.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Edit {
    Text(Text, String),
    Number(Number, u32),
    /// The mark at this second.
    Unmark(u32),
    ClearMarks,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Text {
    Title,
    Subtitle,
    Series,
    Country,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Number {
    Genre,
    Age,
    Year,
    Minutes,
    Rating,
    Quality,
    Start,
    End,
}

impl Number {
    fn place(self, info: &mut MovieInfo) -> &mut u32 {
        match self {
            Self::Genre => &mut info.genre,
            Self::Age => &mut info.age,
            Self::Year => &mut info.year,
            Self::Minutes => &mut info.minutes,
            Self::Rating => &mut info.rating,
            Self::Quality => &mut info.quality,
            Self::Start => &mut info.start,
            Self::End => &mut info.end,
        }
    }

    pub fn of(self, info: &MovieInfo) -> u32 {
        *self.place(&mut info.clone())
    }
}

impl Edit {
    pub fn apply(&self, info: &mut MovieInfo) {
        match self {
            Self::Text(Text::Title, text) => info.title.clone_from(text),
            Self::Text(Text::Subtitle, text) => info.subtitle.clone_from(text),
            Self::Text(Text::Series, text) => info.series.clone_from(text),
            Self::Text(Text::Country, text) => info.country.clone_from(text),
            Self::Number(of, number) => *of.place(info) = *number,
            Self::Unmark(at) => info.bookmarks.retain(|mark| mark.position != *at),
            Self::ClearMarks => info.clear_marks(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Order {
    /// The number comes back with the news.
    Open(u64, Film),
    Speed(i32),
    Seek(Duration),
    Audio(i32),
    Subtitles(Option<i32>),
    Title(i32),
    Close,
    /// What the player and its screens had goes back to the system.
    Trim,
    Note(PathBuf, Note),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Tracks {
    pub audio: Vec<AudioTrack>,
    pub subtitles: Vec<SubtitleTrack>,
    pub chapters: Vec<Chapter>,
    pub titles: Vec<Title>,
}

/// The number is that of the film.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    /// It plays.
    Opened(u64, Box<Tracks>),
    /// The text may be empty.
    Failed(u64, String),
    /// Where it is, and how long it is, 0 if nobody knows.
    At(u64, Duration, Duration),
    /// What it says about itself: names and values.
    About(u64, Vec<(String, String)>),
    /// At its end. It has to be closed nevertheless.
    Ended(u64),
    /// The video and the sound are free for live TV.
    Closed(u64),
}

enum Command {
    Open(u64, Film, Cancel),
    Order(Order),
}

struct Worker {
    player: Player,
    charset: String,
    tell: Box<dyn Fn(News) + Send>,
    /// The number of the last film.
    film: u64,
    /// The number of the last one that was opened, or could not be.
    done: Arc<AtomicU64>,
    open: bool,
    last: Option<(Duration, Duration)>,
    /// What the film has said about itself, if that is wanted, and how many looks ago.
    about: Option<(Vec<(String, String)>, u8)>,
}

impl Worker {
    fn run(mut self, inbox: Receiver<Command>) {
        let mut next = None;
        loop {
            let command = if next.is_some() {
                next.take()
            } else if self.open {
                match inbox.recv_timeout(LOOK) {
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Ok(command) => Some(command),
                }
            } else {
                let Ok(command) = inbox.recv() else { break };
                Some(command)
            };
            // a jump may take seconds, so of several only the last one counts
            if matches!(command, Some(Command::Order(Order::Seek(_)))) {
                next = inbox.try_recv().ok();
                if matches!(next, Some(Command::Order(Order::Seek(_)))) {
                    continue;
                }
            }
            match command {
                Some(Command::Open(id, film, cancel)) => {
                    self.open(id, &film, &cancel);
                    self.done.store(id, Relaxed);
                }
                Some(Command::Order(order)) => self.carry_out(order),
                None => {}
            }
            self.look();
        }
        self.player.close();
    }

    fn open(&mut self, id: u64, film: &Film, cancel: &Cancel) {
        (self.film, self.last) = (id, None);
        self.about = film.tells.then(|| (Vec::new(), ABOUT));
        let more = (film.headers.as_str(), film.sound.as_str());
        let address = if film.tells { stream(&film.address, cancel) } else { film.address.clone() };
        if let Err(why) = self.player.open(&address, film.start, film.growing, more, film.drm.as_ref(), cancel) {
            println!("[film] {}: {why}", film.address);
            (self.tell)(News::Failed(id, why));
            return;
        }
        println!("[film] {}", film.address);
        if let Some(pid) = film.audio {
            self.player.set_audio(pid.into());
        }
        self.open = true;
        self.player.set_speed(1);
        let player = &self.player;
        let (audio, subtitles) = (player.audio(), player.subtitles());
        let tracks = Tracks { audio, subtitles, chapters: player.chapters(), titles: player.titles() };
        (self.tell)(News::Opened(id, Box::new(tracks)));
    }

    fn carry_out(&mut self, order: Order) {
        let player = &mut self.player;
        let done = match order {
            Order::Open(..) => true,
            Order::Speed(speed) => player.set_speed(speed),
            Order::Seek(to) => player.seek(to),
            Order::Audio(id) => player.set_audio(id),
            Order::Subtitles(id) => player.set_subtitles(id, &self.charset),
            Order::Title(id) => {
                player.set_title(id);
                true
            }
            Order::Close => {
                player.close();
                self.open = false;
                (self.tell)(News::Closed(self.film));
                true
            }
            Order::Trim => {
                nn_hal::trim_memory("player left");
                true
            }
            Order::Note(path, note) => {
                if let Err(e) = keep(&path, note) {
                    eprintln!("[film] {}: {e}", path.display());
                }
                true
            }
        };
        if !done {
            println!("[film] the player refused");
        }
    }

    fn look(&mut self) {
        if !self.open {
            return;
        }
        let place = self.player.position();
        if place.is_none() {
            self.open = false;
            (self.tell)(News::Ended(self.film));
        }
        if let Some((at, length)) = place.filter(|_| place != self.last) {
            (self.tell)(News::At(self.film, at, length));
        }
        self.last = place;
        let Some((before, looks)) = self.about.as_mut().filter(|_| self.open) else { return };
        *looks += 1;
        if *looks < ABOUT {
            return;
        }
        *looks = 0;
        let about = self.player.metadata();
        if about != *before {
            before.clone_from(&about);
            (self.tell)(News::About(self.film, about));
        }
    }
}

/// The player takes no playlists, and a station may have the address of one.
fn stream(address: &str, cancel: &Cancel) -> String {
    let track = Track { address: address.to_owned(), ..Track::default() };
    if !track.is_remote() {
        return track.address;
    }
    let (tell, found) = mpsc::channel();
    let look = move || drop(tell.send(expand(track)));
    if let Err(e) = std::thread::Builder::new().name("playlist".into()).spawn(look) {
        eprintln!("[film] {address}: {e}");
    }
    while !cancel.is_cancelled() {
        match found.recv_timeout(WANTED) {
            Err(RecvTimeoutError::Timeout) => {}
            // some are named like a playlist and are the stream itself
            found => return found.ok().and_then(|mut found| found.pop()).map_or(address.to_owned(), |one| one.address),
        }
    }
    address.to_owned()
}

fn keep(path: &Path, note: Note) -> io::Result<()> {
    let new =
        || MovieInfo { title: path.file_stem().unwrap_or_default().to_string_lossy().into(), ..Default::default() };
    let change = |info: &mut MovieInfo| match note {
        Note::Stopped(at, now) => (info.stopped_at, info.last_played) = (at, now),
        Note::Mark(mark) => drop(info.add_bookmark(mark)),
        Note::Edit(edit) => edit.apply(info),
    };
    MovieInfo::update(path, new, change).map(drop)
}

pub struct Films {
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
    /// Ends the opening of the last film.
    cancel: Cancel,
    /// The number of the last film, and of the last one the player is done with opening.
    last: u64,
    done: Arc<AtomicU64>,
}

impl Films {
    /// `charset` is that of subtitles that do not say theirs. `tell` runs on the thread of the player.
    pub fn new(player: Player, charset: String, tell: impl Fn(News) + Send + 'static) -> io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let cancel = player.cancel();
        let (tell, done) = (Box::new(tell), Arc::<AtomicU64>::default());
        let worker =
            Worker { player, charset, tell, film: 0, done: done.clone(), open: false, last: None, about: None };
        let thread = std::thread::Builder::new().name("films".into()).spawn(move || worker.run(inbox))?;
        Ok(Self { commands: Some(commands), thread: Some(thread), cancel, last: 0, done })
    }

    /// Live TV has to be stopped before a film is opened.
    pub fn order(&mut self, order: Order) {
        let command = match order {
            Order::Open(id, film) => {
                // nobody waits any more for one that does not answer
                if self.done.load(Relaxed) != self.last {
                    self.cancel.cancel();
                }
                self.last = id;
                self.cancel = self.cancel.another();
                Command::Open(id, film, self.cancel.clone())
            }
            order => {
                if order == Order::Close {
                    self.cancel.cancel();
                }
                Command::Order(order)
            }
        };
        if let Some(commands) = &self.commands {
            let _ = commands.send(command);
        }
    }
}

/// The player has to be gone before the Hal.
impl Drop for Films {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.commands = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What the search for films has found.
#[derive(Debug)]
pub enum Found {
    Some(Vec<Entry>),
    /// All was found but for what is in these directories.
    All(Vec<PathBuf>),
}

/// Looks for films. What is `known` is not read again as long as it stays the same.
pub fn find(dirs: Vec<PathBuf>, known: Vec<Entry>, tell: impl Fn(Found) + Send + 'static) -> io::Result<()> {
    let mut scan = Scan::start(dirs, true, known)?;
    let find = move || {
        while !scan.is_done() {
            let entries = scan.wait(LOOK);
            if !entries.is_empty() {
                tell(Found::Some(entries));
            }
        }
        tell(Found::All(scan.failed().to_vec()));
    };
    std::thread::Builder::new().name("find films".into()).spawn(find).map(drop)
}

/// What is recorded. It takes as long as the drive and its size want.
pub fn recorded(dir: PathBuf) -> io::Result<Vec<nn_timer::Recorded>> {
    let mut scan = Scan::start(vec![dir], false, Vec::new())?;
    let mut recorded = Vec::new();
    while !scan.is_done() {
        let infos = scan.wait(LOOK).into_iter().filter_map(|entry| entry.info);
        recorded.extend(infos.map(|info| nn_timer::Recorded {
            title: info.title,
            info1: info.subtitle,
            info2: info.description,
        }));
    }
    Ok(recorded)
}

/// Deletes a film, which may take seconds. `tell` gets what went wrong.
pub fn delete(path: PathBuf, tell: impl FnOnce(io::Result<()>) + Send + 'static) -> io::Result<()> {
    std::thread::Builder::new().name("delete film".into()).spawn(move || tell(library::delete(&path))).map(drop)
}

/// Cuts one film after the other in the background, and can be stopped.
#[derive(Default)]
pub struct Cutter(Arc<AtomicBool>);

/// How far it is, and then how it went. The reason is empty if it was stopped.
#[derive(Debug)]
pub enum Cut {
    At(u32),
    Done(Option<String>),
}

impl Cutter {
    pub fn start(&mut self, path: PathBuf, way: Way, tell: impl Fn(Cut) + Send + 'static) -> io::Result<()> {
        self.0 = Arc::default();
        let stop = self.0.clone();
        let work = move || {
            let told = Cell::new(0);
            let progress = |percent| {
                if told.replace(percent) != percent {
                    tell(Cut::At(percent));
                }
            };
            let done = nn_record::cut::cut(&path, way, &progress, &stop);
            println!("[cut] {}: {done:?}", path.display());
            tell(Cut::Done(match done {
                Ok(_) => None,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => Some(String::new()),
                Err(e) => Some(e.to_string()),
            }));
        };
        std::thread::Builder::new().name("cut".into()).spawn(work).map(drop)
    }

    pub fn stop(&self) {
        self.0.store(true, Relaxed);
    }
}
