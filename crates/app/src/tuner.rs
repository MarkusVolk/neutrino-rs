//! The thread that owns the tuners. A newer zap ends the one before it; recordings wait for their turn.

use nn_dvb::allocate::{Demand, Refusal, Task, Use};
use nn_dvb::frontend::{self, Frontend};
use nn_dvb::psi::Demux;
use nn_dvb::{Cancel, ChannelId, Lists, Options, TunerId, Tuners, zap};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;
use std::time::Instant;

enum Request {
    Tune {
        serial: u64,
        kind: Use,
        channel: ChannelId,
        cancel: Cancel,
    },
    /// Who asked with this number needs the tuner no longer.
    Release(u64),
    /// The timeshift with this number is a recording now.
    Keep(u64),
    Lists(Arc<Lists>),
    /// Closes them all for somebody else, who gets their setup.
    Lend(Sender<Tuners>),
    SetUp(Box<(Tuners, Options)>),
    /// The dish of this one was turned meanwhile.
    Dish(TunerId, i16),
    /// The tables of a channel are these now, or have to be read again.
    Tables(ChannelId, Option<zap::Known>),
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
    pub kind: Use,
    pub channel: ChannelId,
    pub result: Result<(TunerId, zap::Tuned), Failure>,
    /// Those that had to give up their tuner for it.
    pub ended: Vec<Task>,
}

pub struct Tuner {
    /// Gone when the thread is to end.
    requests: Option<Sender<Request>>,
    thread: Option<JoinHandle<()>>,
    live: Option<Cancel>,
    others: BTreeMap<u64, Cancel>,
    serial: u64,
    reach: Reach,
}

/// What the tuners could receive, whatever they do now.
#[derive(Clone)]
pub struct Reach {
    setup: Tuners,
    lists: Arc<Lists>,
    names: BTreeMap<TunerId, String>,
    /// Held by another program.
    busy: Vec<TunerId>,
}

impl Reach {
    /// Whether they could receive all of these at once.
    pub fn fit(&self, channels: &[ChannelId]) -> bool {
        let demands: Vec<Demand> = channels.iter().filter_map(|id| Demand::of(&self.lists, *id)).collect();
        self.setup.fit(&demands)
    }

    /// All that are there.
    pub fn tuners(&self) -> Vec<TunerId> {
        self.setup.list.iter().map(|tuner| tuner.id).collect()
    }

    /// With their settings.
    pub fn setup(&self) -> &Tuners {
        &self.setup
    }

    pub fn name(&self, id: TunerId) -> Option<&str> {
        self.names.get(&id).map(String::as_str)
    }

    pub fn busy(&self) -> &[TunerId] {
        &self.busy
    }

    /// Tuners switched on.
    pub fn count(&self) -> usize {
        self.setup.enabled()
    }

    #[cfg(test)]
    pub fn new(setup: Tuners, lists: Arc<Lists>) -> Self {
        Self { setup, lists, names: BTreeMap::new(), busy: Vec::new() }
    }
}

/// What the thread has.
struct Worker {
    lists: Arc<Lists>,
    zapit: PathBuf,
    options: Options,
    tuners: Tuners,
    /// Held by another program at the start.
    busy: Vec<TunerId>,
    /// The tuners in use. They feed the antenna as long as they are open.
    open: BTreeMap<TunerId, Frontend>,
    /// What they are used for, with the number of the request.
    tasks: Vec<(u64, Task)>,
    /// The tables of the channels that were on, so that the next zap there need not wait for them.
    known: BTreeMap<ChannelId, zap::Known>,
}

impl Worker {
    fn new(lists: Arc<Lists>, zapit: &Path) -> nn_dvb::Result<Self> {
        let (found, busy) = frontend::probe();
        let options = Options::load(zapit)?;
        let mut tuners = Tuners::load(zapit, &found)?;
        tuners.one_channel_each = options.one_channel_per_tuner;
        println!("[tuner] {} tuners, {} in use, {} busy", found.len(), tuners.enabled(), busy.len());
        let (open, tasks) = (BTreeMap::new(), Vec::new());
        let known = BTreeMap::new();
        Ok(Self { lists, zapit: zapit.to_owned(), options, tuners, busy, open, tasks, known })
    }

    fn tune(&mut self, serial: u64, kind: Use, channel: ChannelId, cancel: &Cancel) -> Tuned {
        let mut ended = Vec::new();
        let result = self.try_tune(serial, kind, channel, cancel, &mut ended);
        // a zap that fails may be tried again by the viewer; nobody else keeps a tuner for nothing
        if result.is_err() && kind != Use::Live {
            self.release(serial);
        }
        Tuned { serial, kind, channel, result, ended }
    }

    fn try_tune(
        &mut self,
        serial: u64,
        kind: Use,
        channel: ChannelId,
        cancel: &Cancel,
        ended: &mut Vec<Task>,
    ) -> Result<(TunerId, zap::Tuned), Failure> {
        let demand = Demand::of(&self.lists, channel).ok_or(Failure::Unknown)?;
        let now: Vec<Task> = self.tasks.iter().map(|(_, task)| *task).collect();
        let grant = self.tuners.choose(&demand, kind, &now).map_err(Failure::Refused)?;
        let id = grant.tuner;
        self.tasks.retain(|(_, task)| !grant.ends.contains(task) && !(kind == Use::Live && task.kind == kind));
        ended.extend(grant.ends);
        self.tasks.push((serial, Task { kind, tuner: id, demand }));
        self.close_unused();
        if !self.open.contains_key(&id) {
            let config = self.tuners.get(id).ok_or(Failure::Unknown)?.config.clone();
            self.open.insert(id, Frontend::open(id.adapter, id.number, config)?);
        }
        let Some(frontend) = self.open.get_mut(&id) else { return Err(Failure::Unknown) };
        let (demux, options) = (demux(id), &self.options);
        // only the viewer is in a hurry
        let known = self.known.get(&channel).filter(|_| kind == Use::Live);
        let request = zap::Request { lists: &self.lists, channel, demux, options, alone: grant.alone, known };
        let tuned = zap::tune(&request, frontend, zap::random_pause, cancel);
        let position = frontend.rotor_position();
        self.remember_position(id, position);
        let tuned = tuned?;
        if !tuned.from_memory {
            self.known.insert(channel, (tuned.pmt_pid, tuned.pmt.clone()));
        }
        Ok((id, tuned))
    }

    fn release(&mut self, serial: u64) {
        self.tasks.retain(|(number, _)| *number != serial);
        self.close_unused();
    }

    fn keep(&mut self, serial: u64) {
        let mut tasks = self.tasks.iter_mut();
        tasks.find(|(number, _)| *number == serial).into_iter().for_each(|(_, task)| task.kind = Use::Recording);
    }

    fn close_unused(&mut self) {
        let tasks = &self.tasks;
        self.open.retain(|id, _| tasks.iter().any(|(_, task)| task.tuner == *id));
    }

    fn close_all(&mut self) {
        self.tasks.clear();
        self.open.clear();
    }

    /// The motors stand where they stood.
    fn set_up(&mut self, mut tuners: Tuners, options: Options) {
        for tuner in &mut tuners.list {
            if let Some(old) = self.tuners.get(tuner.id) {
                tuner.config.rotor_position = old.config.rotor_position;
            }
        }
        tuners.one_channel_each = options.one_channel_per_tuner;
        (self.tuners, self.options) = (tuners, options);
        self.save();
    }

    fn save(&self) {
        if let Err(e) = self.tuners.save(&self.zapit, &self.busy) {
            eprintln!("[tuner] {e}");
        }
    }

    /// The motor cannot be asked where it is.
    fn remember_position(&mut self, id: TunerId, position: i16) {
        let Some(tuner) = self.tuners.get_mut(id).filter(|t| t.config.rotor_position != position) else { return };
        tuner.config.rotor_position = position;
        self.save();
    }
}

/// Leaves out what a newer request has overtaken: only the last zap counts.
fn drop_overtaken(waiting: &mut VecDeque<Request>) {
    let is_zap = |r: &Request| matches!(r, Request::Tune { kind: Use::Live, .. });
    let last = waiting.iter().rposition(is_zap);
    let mut at = 0;
    waiting.retain(|r| {
        at += 1;
        !is_zap(r) || Some(at - 1) == last
    });
}

/// The demultiplexer that belongs to a tuner.
pub fn demux(id: TunerId) -> Demux {
    Demux { adapter: id.adapter, number: id.demux() }
}

impl Tuner {
    /// `done` runs on the thread of the tuners; it hands the result to the main loop.
    pub fn start(lists: Arc<Lists>, zapit: &Path, done: impl Fn(Tuned) + Send + 'static) -> nn_dvb::Result<Self> {
        let mut worker = Worker::new(lists.clone(), zapit)?;
        let ids = worker.tuners.list.iter().map(|tuner| tuner.id);
        let names = ids.filter_map(|id| Some((id, frontend::name(id)?))).collect();
        let reach = Reach { setup: worker.tuners.clone(), lists, names, busy: worker.busy.clone() };
        let (requests, inbox): (_, Receiver<Request>) = mpsc::channel();
        let thread = std::thread::spawn(move || {
            let mut waiting = VecDeque::new();
            loop {
                if waiting.is_empty() {
                    let Ok(request) = inbox.recv() else { return };
                    waiting.push_back(request);
                }
                waiting.extend(inbox.try_iter());
                drop_overtaken(&mut waiting);
                match waiting.pop_front() {
                    Some(Request::Tune { serial, kind, channel, cancel }) => {
                        done(worker.tune(serial, kind, channel, &cancel));
                    }
                    Some(Request::Release(serial)) => worker.release(serial),
                    Some(Request::Keep(serial)) => worker.keep(serial),
                    Some(Request::Lists(lists)) => worker.lists = lists,
                    Some(Request::Lend(to)) => {
                        worker.close_all();
                        let _ = to.send(worker.tuners.clone());
                    }
                    Some(Request::SetUp(setup)) => worker.set_up(setup.0, setup.1),
                    Some(Request::Dish(id, position)) => worker.remember_position(id, position),
                    Some(Request::Tables(channel, Some(known))) => drop(worker.known.insert(channel, known)),
                    Some(Request::Tables(channel, None)) => drop(worker.known.remove(&channel)),
                    None => {}
                }
            }
        });
        let (requests, thread) = (Some(requests), Some(thread));
        Ok(Self { requests, thread, live: None, others: BTreeMap::new(), serial: 0, reach })
    }

    pub fn zap(&mut self, channel: ChannelId) -> std::io::Result<Zap> {
        if let Some(old) = self.live.take() {
            old.cancel();
        }
        let cancel = Cancel::new()?;
        self.live = Some(cancel.clone());
        let serial = self.ask(Use::Live, channel, cancel)?;
        Ok(Zap { serial, begun: Instant::now() })
    }

    /// Live TV needs its tuner no longer. The number is that of its zap.
    pub fn leave(&mut self, serial: u64) {
        if let Some(cancel) = self.live.take() {
            cancel.cancel();
        }
        let _ = self.send(Request::Release(serial));
    }

    /// Looks for a tuner beside live TV. The number is for `release`, which has to follow once it is not needed.
    pub fn tune(&mut self, kind: Use, channel: ChannelId) -> std::io::Result<u64> {
        let cancel = Cancel::new()?;
        let serial = self.ask(kind, channel, cancel.clone())?;
        self.others.insert(serial, cancel);
        Ok(serial)
    }

    pub fn release(&mut self, serial: u64) {
        if let Some(cancel) = self.others.remove(&serial) {
            cancel.cancel();
        }
        let _ = self.send(Request::Release(serial));
    }

    /// Nobody but a recording may take the tuner of this timeshift from now on.
    pub fn keep(&self, serial: u64) {
        let _ = self.send(Request::Keep(serial));
    }

    fn ask(&mut self, kind: Use, channel: ChannelId, cancel: Cancel) -> std::io::Result<u64> {
        self.serial += 1;
        self.send(Request::Tune { serial: self.serial, kind, channel, cancel })?;
        Ok(self.serial)
    }

    fn send(&self, request: Request) -> std::io::Result<()> {
        let sent = self.requests.as_ref().is_some_and(|r| r.send(request).is_ok());
        if sent { Ok(()) } else { Err(std::io::Error::other("the tuner thread is gone")) }
    }

    /// What is asked for from now on is looked up in these.
    pub fn set_lists(&mut self, lists: Arc<Lists>) -> std::io::Result<()> {
        self.reach.lists = lists.clone();
        self.send(Request::Lists(lists))
    }

    /// All that was asked for ends, and the tuners are free until something is asked for again.
    pub fn lend(&mut self) -> std::io::Result<Tuners> {
        for cancel in self.live.take().iter().chain(std::mem::take(&mut self.others).values()) {
            cancel.cancel();
        }
        let (to, tuners) = mpsc::channel();
        self.send(Request::Lend(to))?;
        tuners.recv().map_err(std::io::Error::other)
    }

    /// Other settings, which are written to frontend.conf. A tuner that is open goes on with the old ones.
    pub fn set_up(&mut self, tuners: Tuners, options: Options) -> std::io::Result<()> {
        self.reach.setup = Tuners { one_channel_each: options.one_channel_per_tuner, ..tuners.clone() };
        self.send(Request::SetUp(Box::new((tuners, options))))
    }

    pub fn set_dish(&self, id: TunerId, position: i16) -> std::io::Result<()> {
        self.send(Request::Dish(id, position))
    }

    /// What the next zap to the channel starts with; without it the tables are read first.
    pub fn set_tables(&self, channel: ChannelId, known: Option<zap::Known>) {
        let _ = self.send(Request::Tables(channel, known));
    }

    pub fn reach(&self) -> Reach {
        self.reach.clone()
    }
}

/// Waits for the thread, whose frontends switch the LNB off.
impl Drop for Tuner {
    fn drop(&mut self) {
        for cancel in self.live.take().iter().chain(self.others.values()) {
            cancel.cancel();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_zap_counts() {
        let tune = |serial, kind| Request::Tune { serial, kind, channel: ChannelId(1), cancel: Cancel::new().unwrap() };
        let mut waiting = VecDeque::from([
            tune(1, Use::Live),
            tune(2, Use::Recording),
            Request::Release(9),
            tune(3, Use::Live),
            tune(4, Use::Recording),
        ]);
        drop_overtaken(&mut waiting);
        let number = |r: &Request| match r {
            Request::Tune { serial, .. } | Request::Release(serial) => *serial,
            _ => 0,
        };
        assert_eq!(waiting.iter().map(number).collect::<Vec<_>>(), [2, 9, 3, 4]);
    }
}
