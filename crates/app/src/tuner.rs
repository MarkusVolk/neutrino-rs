//! The thread that owns the tuners. A newer zap ends the one before it.

use nn_dvb::allocate::{Demand, Refusal, Use};
use nn_dvb::frontend::{self, Frontend};
use nn_dvb::psi::Demux;
use nn_dvb::{Cancel, ChannelId, Lists, Options, TunerId, Tuners, zap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

struct Request {
    serial: u64,
    channel: ChannelId,
    cancel: Cancel,
}

/// Why a channel does not come.
#[derive(Debug)]
pub enum Failure {
    /// The lists do not know how to receive it.
    Unknown,
    Refused(Refusal),
    Dvb(nn_dvb::Error),
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => f.write_str("no transponder known"),
            Self::Refused(Refusal::NotReceivable) => f.write_str("no tuner is set up for it"),
            Self::Refused(Refusal::Busy) => f.write_str("all tuners are busy"),
            Self::Dvb(e) => e.fmt(f),
        }
    }
}

impl From<nn_dvb::Error> for Failure {
    fn from(e: nn_dvb::Error) -> Self {
        Self::Dvb(e)
    }
}

pub struct Tuned {
    pub serial: u64,
    pub channel: ChannelId,
    pub result: Result<(TunerId, zap::Tuned), Failure>,
}

pub struct Tuner {
    /// Gone when the thread is to end.
    requests: Option<Sender<Request>>,
    thread: Option<JoinHandle<()>>,
    current: Option<Cancel>,
    serial: u64,
}

/// What the thread has.
struct Worker {
    lists: Arc<Lists>,
    zapit: PathBuf,
    options: Options,
    tuners: Tuners,
    /// Held by another program at the start.
    busy: Vec<TunerId>,
    /// The tuner in use. It feeds the antenna as long as it is open.
    open: Option<(TunerId, Frontend)>,
}

impl Worker {
    fn new(lists: Arc<Lists>, zapit: &Path) -> nn_dvb::Result<Self> {
        let (found, busy) = frontend::probe();
        let options = Options::load(zapit)?;
        let mut tuners = Tuners::load(zapit, &found)?;
        tuners.one_channel_each = options.one_channel_per_tuner;
        println!("[tuner] {} tuners, {} in use, {} busy", found.len(), tuners.enabled(), busy.len());
        Ok(Self { lists, zapit: zapit.to_owned(), options, tuners, busy, open: None })
    }

    fn zap(&mut self, channel: ChannelId, cancel: &Cancel) -> Result<(TunerId, zap::Tuned), Failure> {
        let demand = Demand::of(&self.lists, channel).ok_or(Failure::Unknown)?;
        let grant = self.tuners.choose(&demand, Use::Live, &[]).map_err(Failure::Refused)?;
        let id = grant.tuner;
        if self.open.as_ref().is_none_or(|(open, _)| *open != id) {
            self.open = None;
            let config = self.tuners.get(id).ok_or(Failure::Unknown)?.config.clone();
            self.open = Some((id, Frontend::open(id.adapter, id.number, config)?));
        }
        let Some((_, frontend)) = &mut self.open else { return Err(Failure::Unknown) };
        let (demux, options) = (demux(id), &self.options);
        let request = zap::Request { lists: &self.lists, channel, demux, options, alone: grant.alone };
        let tuned = zap::tune(&request, frontend, zap::random_pause, cancel);
        let position = frontend.rotor_position();
        self.remember_position(id, position);
        Ok((id, tuned?))
    }

    /// The motor cannot be asked where it is.
    fn remember_position(&mut self, id: TunerId, position: i16) {
        let Some(tuner) = self.tuners.get_mut(id).filter(|t| t.config.rotor_position != position) else { return };
        tuner.config.rotor_position = position;
        if let Err(e) = self.tuners.save(&self.zapit, &self.busy) {
            eprintln!("[tuner] {e}");
        }
    }
}

/// The demultiplexer that belongs to a tuner.
pub fn demux(id: TunerId) -> Demux {
    Demux { adapter: id.adapter, number: id.demux() }
}

impl Tuner {
    /// `done` runs on the thread of the tuners; it hands the result to the main loop.
    pub fn start(lists: Arc<Lists>, zapit: &Path, done: impl Fn(Tuned) + Send + 'static) -> nn_dvb::Result<Self> {
        let mut worker = Worker::new(lists, zapit)?;
        let (requests, inbox): (_, Receiver<Request>) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            while let Ok(mut request) = inbox.recv() {
                // only the latest counts
                while let Ok(newer) = inbox.try_recv() {
                    request = newer;
                }
                let result = worker.zap(request.channel, &request.cancel);
                done(Tuned { serial: request.serial, channel: request.channel, result });
            }
        });
        Ok(Self { requests: Some(requests), thread: Some(thread), current: None, serial: 0 })
    }

    pub fn zap(&mut self, channel: ChannelId) -> std::io::Result<Zap> {
        if let Some(old) = self.current.take() {
            old.cancel();
        }
        let cancel = Cancel::new()?;
        self.serial += 1;
        self.current = Some(cancel.clone());
        let request = Request { serial: self.serial, channel, cancel };
        let sent = self.requests.as_ref().is_some_and(|r| r.send(request).is_ok());
        if !sent {
            return Err(std::io::Error::other("the tuner thread is gone"));
        }
        Ok(Zap { serial: self.serial, begun: Instant::now() })
    }
}

/// Waits for the thread, whose frontend switches the LNB off.
impl Drop for Tuner {
    fn drop(&mut self) {
        if let Some(zap) = self.current.take() {
            zap.cancel();
        }
        self.requests = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// A zap that is on its way.
#[derive(Clone, Copy, Debug)]
pub struct Zap {
    pub serial: u64,
    pub begun: Instant,
}
