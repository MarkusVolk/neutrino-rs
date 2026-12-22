//! The thread that owns the recordings, as their drive may take seconds to answer.

use nn_dvb::psi::{Demux, Pmt};
use nn_dvb::ts::PacketReader;
use nn_dvb::watch::PmtWatch;
use nn_record::{Change, Drives, End, Job, LocalTime, Now, Options, Recording, Status, Warning, Warnings};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How often a recording is looked at.
const CHECK: Duration = Duration::from_secs(5);

/// The number is that of the timer.
#[derive(Debug)]
pub enum News {
    Started(u32),
    /// Nothing was recorded, or it ended by itself; the text says why.
    Failed(u32, String),
    /// All is on the drive.
    Ended(u32),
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
    Quit,
}

pub struct Recorder {
    commands: Sender<Command>,
    thread: Option<JoinHandle<()>>,
}

struct Running {
    recording: Recording,
    /// Looks for other tracks.
    _watch: Option<PmtWatch>,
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
                Ok(Command::Quit) | Err(RecvTimeoutError::Disconnected) => break,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if Instant::now() >= check {
                self.check();
                check = Instant::now() + CHECK;
            }
        }
        while let Some((&id, _)) = self.running.first_key_value() {
            self.finish(id);
        }
    }

    fn start(&mut self, id: u32, job: Job, input: &Input, options: &Options) -> Result<(), String> {
        let source = PacketReader::open(input.demux, options.demux_buffer).map_err(|e| e.to_string())?;
        let pmt = job.pmt.clone();
        let recording = Recording::start(Box::new(source), job, options, &Drives::default(), &now());
        let recording = recording.map_err(|e| e.to_string())?;
        println!("[record] {id}: {}", recording.path().display());
        let commands = self.commands.clone();
        let changed = move |pmt| {
            let _ = commands.send(Command::Tables(id, pmt));
        };
        let watch = pmt.map(|pmt| PmtWatch::start(input.demux, input.pmt_pid, pmt, changed)).transpose();
        let watch = watch.unwrap_or_else(|e| {
            eprintln!("[record] {id}: changes of the tracks are not seen: {e}");
            None
        });
        self.running.insert(id, Running { recording, _watch: watch });
        self.warnings.reset();
        (self.tell)(News::Started(id));
        Ok(())
    }

    fn change(&mut self, id: u32, pmt: &Pmt) {
        let Some(running) = self.running.get_mut(&id) else { return };
        match running.recording.update(pmt, HashMap::new(), &now()) {
            Ok(Change::NewFile(_)) => println!("[record] {id}: {}", running.recording.path().display()),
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
                self.fail(id, &detail);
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

    fn close(&mut self, id: u32) {
        let Some(Running { recording, _watch }) = self.running.remove(&id) else { return };
        let finished = recording.finish(&now(), |_| {});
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
