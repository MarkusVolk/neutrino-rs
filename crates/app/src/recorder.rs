//! The thread that owns the recordings, as their drive may take seconds to answer.

use nn_dvb::psi::{Demux, Filter, Pmt, SectionReader};
use nn_dvb::ts::PacketReader;
use nn_dvb::watch::PmtWatch;
use nn_dvb::{ChannelId, Error};
use nn_epg::read::Task;
use nn_record::marks::{Present, Timeline};
use nn_record::{
    Change, Drives, End, Job, Kind, LocalTime, MovieInfo, Now, Options, Recording, Status, Warning, Warnings,
};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant, SystemTime};

/// How often a recording is looked at.
const CHECK: Duration = Duration::from_secs(5);
/// Only to look up now and then.
const PATIENCE: Duration = Duration::from_secs(60);

/// The number is that of the timer.
#[derive(Debug)]
pub enum News {
    /// It is written to this file.
    Started(u32, PathBuf),
    /// The picture is another one, and so is the file.
    Moved(u32, PathBuf),
    /// Nothing was recorded, or it ended by itself; the text says why.
    Failed(u32, String),
    /// All is on the drive, or the timeshift is gone.
    Ended(u32),
    /// The timeshift is written no longer; it is still there.
    Broke(u32),
    /// The first one, a timeshift, is the second one now, in this file; or the reason why not.
    Kept(u32, u32, Result<PathBuf, String>),
    /// It cannot be decoded.
    Scrambled(u32),
    Warning(Warning),
}

/// Where the channel comes in.
pub struct Input {
    pub demux: Demux,
    pub pmt_pid: u16,
}

enum Command {
    Start(u32, Box<(Job, Input, Options)>),
    Tables(u32, Pmt),
    Stop(u32),
    Discard(u32),
    /// The timeshift gets another number; true if the recording begins with it.
    Keep(u32, u32, bool),
    Quit,
}

pub struct Recorder {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

struct Running {
    /// Its number, which changes when a timeshift is kept.
    id: Arc<AtomicU32>,
    recording: Recording,
    /// Looks for other tracks.
    _watch: Option<PmtWatch>,
    signals: Option<Signals>,
}

/// Notes when the channel itself says that programmes begin, pause and end.
struct Signals {
    demux: Demux,
    channel: ChannelId,
    timeline: Arc<Mutex<Timeline>>,
    began: Instant,
    _task: Task,
}

impl Signals {
    fn start(demux: Demux, channel: ChannelId) -> Result<Self, Box<dyn std::error::Error>> {
        let filter = Filter { extension: Some(channel.service_id()), ..Filter::table(nn_epg::PID, nn_epg::PRESENT) };
        let mut reader = SectionReader::with_filter(demux, &filter, None)?;
        let (timeline, began) = (Arc::new(Mutex::new(Timeline::default())), Instant::now());
        let noted = timeline.clone();
        let task = Task::start("signals", move |cancel| {
            loop {
                match reader.next(Instant::now() + PATIENCE, &cancel, "programme guide") {
                    Ok(section) => {
                        if let Some(event) = nn_epg::current(section) {
                            let position = began.elapsed().as_secs() as u32;
                            noted.lock().unwrap_or_else(PoisonError::into_inner).add(present(position, &event));
                        }
                    }
                    Err(Error::Timeout(_)) => {}
                    Err(Error::Cancelled) => return,
                    Err(e) => return eprintln!("[record] start and end of the programme are not seen: {e}"),
                }
            }
        });
        Ok(Self { demux, channel, timeline, began, _task: task? })
    }

    /// Into the information of the recording that ends.
    fn mark(&self, info: &mut MovieInfo, planned: i64) {
        let planned = (planned > 0).then(|| time(planned));
        let started = SystemTime::now() - self.began.elapsed();
        let event = info.event as u16;
        self.timeline.lock().unwrap_or_else(PoisonError::into_inner).mark(info, event, planned, started, "");
        println!("[marks] start {}, end {}, {} breaks", info.start, info.end, info.bookmarks.len());
    }
}

fn time(at: i64) -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(at.max(0) as u64)
}

fn present(position: u32, event: &nn_epg::Event) -> Present {
    let nn_epg::Event { id, start, duration, running, .. } = *event;
    Present { position, event: id, start: time(start), duration: Duration::from_secs(duration.into()), running }
}

impl Running {
    fn is_shift(&self) -> bool {
        self.recording.job().kind == Kind::Timeshift
    }
}

struct Worker {
    commands: Sender<Command>,
    tell: Box<dyn Fn(News) + Send>,
    running: BTreeMap<u32, Running>,
    warnings: Warnings,
    /// The setting recording_slow_warning.
    slow_wanted: bool,
}

/// On the clock of the box.
pub fn local(at: i64) -> LocalTime {
    let nn_hal::LocalTime { year, month, day, hour, minute, second, .. } = nn_hal::local_time(at);
    LocalTime { year, month, day, hour, minute, second }
}

fn now() -> Now {
    Now { local: local(nn_hal::now()), at: Instant::now() }
}

impl Worker {
    fn run(mut self, inbox: Receiver<Command>) {
        let mut check = Instant::now() + CHECK;
        loop {
            let wait = if self.running.is_empty() { CHECK } else { check.saturating_duration_since(Instant::now()) };
            match inbox.recv_timeout(wait) {
                Ok(Command::Start(id, begin)) => {
                    let (job, input, options) = *begin;
                    if let Err(text) = self.start(id, job, &input, &options) {
                        (self.tell)(News::Failed(id, text));
                    }
                }
                Ok(Command::Tables(id, pmt)) => self.change(id, &pmt),
                Ok(Command::Stop(id)) => self.finish(id),
                Ok(Command::Discard(id)) => self.discard(id),
                Ok(Command::Keep(from, to, from_start)) => {
                    let kept = self.keep(from, to, from_start);
                    (self.tell)(News::Kept(from, to, kept));
                }
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= check {
                self.check();
                check = Instant::now() + CHECK;
            }
        }
        while let Some((&id, running)) = self.running.first_key_value() {
            if running.is_shift() { self.discard(id) } else { self.finish(id) }
        }
    }

    fn start(&mut self, id: u32, job: Job, input: &Input, options: &Options) -> Result<(), String> {
        let source = PacketReader::open(input.demux, options.demux_buffer).map_err(|e| e.to_string())?;
        let pmt = job.pmt.clone();
        let watched = (job.kind == Kind::Recording && pmt.is_some()).then_some(job.channel);
        let recording = Recording::start(Box::new(source), job, options, &Drives::default(), &now());
        let recording = recording.map_err(|e| e.to_string())?;
        let path = recording.path();
        println!("[record] {id}: {}", path.display());
        let commands = self.commands.clone();
        let number = Arc::new(AtomicU32::new(id));
        let current = number.clone();
        let changed = move |pmt| {
            let _ = commands.send(Command::Tables(current.load(Ordering::Relaxed), pmt));
        };
        let watch = pmt.map(|pmt| PmtWatch::start(input.demux, input.pmt_pid, pmt, changed)).transpose();
        let watch = watch.unwrap_or_else(|e| {
            eprintln!("[record] {id}: changes of the tracks are not seen: {e}");
            None
        });
        let signals = watched.map(|channel| Signals::start(input.demux, channel)).transpose().unwrap_or_else(|e| {
            eprintln!("[record] {id}: start and end of the programme are not seen: {e}");
            None
        });
        self.running.insert(id, Running { id: number, recording, _watch: watch, signals });
        self.warnings.reset();
        (self.tell)(News::Started(id, path));
        Ok(())
    }

    fn change(&mut self, id: u32, pmt: &Pmt) {
        let Some(running) = self.running.get_mut(&id) else { return };
        match running.recording.update(pmt, HashMap::new(), &now()) {
            Ok(Change::NewFile(old)) => {
                // the times count from the beginning of the file
                running.signals = running.signals.take().and_then(|old| Signals::start(old.demux, old.channel).ok());
                let path = running.recording.path();
                println!("[record] {id}: {}", path.display());
                if running.is_shift() {
                    let _ = std::fs::remove_file(&old.path);
                    let _ = std::fs::remove_file(old.path.with_extension("xml"));
                }
                (self.tell)(News::Moved(id, path));
            }
            Ok(_) => {}
            Err(e) => self.fail(id, &e.to_string()),
        }
    }

    fn check(&mut self) {
        let now = now();
        let status: Vec<(u32, Status)> = self.running.iter().map(|(id, r)| (*id, r.recording.status())).collect();
        if let Some(warning) = self.warnings.check(status.iter().map(|(_, status)| status), self.slow_wanted) {
            (self.tell)(News::Warning(warning));
        }
        for (id, status) in status {
            if let Some(End { detail, .. }) = status.end {
                if self.running.get(&id).is_some_and(Running::is_shift) {
                    println!("[record] {id}: {detail}");
                    (self.tell)(News::Broke(id));
                } else {
                    self.fail(id, &detail);
                }
            } else if self.running.get_mut(&id).is_some_and(|r| r.recording.became_scrambled(&now)) {
                (self.tell)(News::Scrambled(id));
            }
        }
    }

    /// It ended by itself. What is there is closed as any other.
    fn fail(&mut self, id: u32, why: &str) {
        self.close(id);
        (self.tell)(News::Failed(id, why.to_owned()));
    }

    fn finish(&mut self, id: u32) {
        self.close(id);
        (self.tell)(News::Ended(id));
    }

    fn discard(&mut self, id: u32) {
        if let Some(Running { recording, .. }) = self.running.remove(&id) {
            println!("[record] {id}: discarded");
            recording.discard();
        }
        (self.tell)(News::Ended(id));
    }

    fn keep(&mut self, from: u32, to: u32, from_start: bool) -> Result<PathBuf, String> {
        let running = self.running.get_mut(&from).ok_or("it is over")?;
        running.recording.keep(from_start, &now()).map_err(|e| e.to_string())?;
        let path = running.recording.path();
        println!("[record] {from}: kept as {to}, {}", path.display());
        running.id.store(to, Ordering::Relaxed);
        self.running.remove(&from).into_iter().for_each(|running| drop(self.running.insert(to, running)));
        Ok(path)
    }

    fn close(&mut self, id: u32) {
        let Some(Running { recording, signals, .. }) = self.running.remove(&id) else { return };
        let planned = recording.job().programme.start;
        let finished = recording.finish(&now(), |info| {
            if let Some(signals) = &signals {
                signals.mark(info, planned);
            }
        });
        let status = &finished.status;
        println!(
            "[record] {id}: ended, {} MB, lost {}, slow {}, errors {}",
            status.size >> 20,
            status.lost,
            status.slow,
            status.errors
        );
        if let Some(e) = finished.info_error {
            eprintln!("[record] {id}: no information written: {e}");
        }
    }
}

impl Recorder {
    /// `tell` runs on the thread of the recordings.
    pub fn new(slow_wanted: bool, tell: impl Fn(News) + Send + 'static) -> io::Result<Self> {
        let (commands, inbox) = mpsc::channel();
        let (running, warnings) = (BTreeMap::new(), Warnings::default());
        let worker = Worker { commands: commands.clone(), tell: Box::new(tell), running, warnings, slow_wanted };
        let thread = std::thread::Builder::new().name("recorder".into()).spawn(move || worker.run(inbox))?;
        Ok(Self { commands, thread: Some(thread) })
    }

    pub fn start(&self, id: u32, job: Job, input: Input, options: Options) {
        let _ = self.commands.send(Command::Start(id, Box::new((job, input, options))));
    }

    /// A timeshift nobody wants any more.
    pub fn discard(&self, id: u32) {
        let _ = self.commands.send(Command::Discard(id));
    }

    pub fn keep(&self, from: u32, to: u32, from_start: bool) {
        let _ = self.commands.send(Command::Keep(from, to, from_start));
    }

    pub fn stop(&self, id: u32) {
        let _ = self.commands.send(Command::Stop(id));
    }
}

/// Waits until all recordings are on the drive.
impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.commands.send(Command::Quit);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
