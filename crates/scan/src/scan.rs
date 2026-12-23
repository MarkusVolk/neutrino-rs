//! Goes through the transponders. Nothing is stored before the end.

use crate::names::ProviderNames;
use crate::read::{Namer, Reader};
use crate::save::{self, Merge, Result as Collected};
use crate::tuner::{Sections, Tuner};
use nn_dvb::diseqc::Motor;
use nn_dvb::edit::{Scanned, Services};
use nn_dvb::frontend::Signal;
use nn_dvb::lists::{self, Lists, Transponder, Tuning};
use nn_dvb::psi::Filter;
use nn_dvb::si::{Family, Nit};
use nn_dvb::sources::{Kind, Source};
use nn_dvb::text::Encodings;
use nn_dvb::webchannels::WebList;
use nn_dvb::{Cancel, ChannelId, Error, Result, TransponderId, TunerId};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{Builder, JoinHandle};
use std::time::Duration;

/// A network names its satellite by a position that may differ a little from that in the lists.
const SAME_SATELLITE: u16 = 5;

/// Which channels to take.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub tv: bool,
    pub radio: bool,
    /// Services that are neither only come if the other two are wanted as well.
    pub data: bool,
    pub free_only: bool,
}

impl Default for Wanted {
    fn default() -> Self {
        Self { tv: true, radio: true, data: false, free_only: false }
    }
}

impl Wanted {
    fn takes(self, kind: u8, scrambled: bool) -> bool {
        let family = match Family::of(kind) {
            Family::Tv => self.tv,
            Family::Radio => self.radio,
            Family::Data => self.tv && self.radio && self.data,
        };
        family && !(self.free_only && scrambled)
    }
}

/// A satellite or provider to scan.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub source: Source,
    /// Only this transponder, and what its network names if that is asked for.
    pub only: Option<Tuning>,
}

#[derive(Clone, Debug)]
pub struct Request {
    pub targets: Vec<Target>,
    pub wanted: Wanted,
    /// Goes on with the transponders the networks name.
    pub network: bool,
    /// For cable: only this network counts.
    pub cable_network: Option<u16>,
    /// The channels get the numbers of the network, and a bouquet with them. True puts those for HD first.
    pub logical_numbers: Option<bool>,
    pub merge: Merge,
    pub reset_numbers: bool,
    /// The setting keep_channel_numbers.
    pub keep_numbers: bool,
    /// As in zapit.conf, see `nn_dvb::Options`.
    pub unlisted_services: bool,
    pub pids: bool,
    /// The ZAPITDIR with the lists.
    pub lists: PathBuf,
    /// The lists of web channels, whose numbers are kept, too.
    pub web: Vec<WebList>,
    pub encodings: Encodings,
    pub providers: ProviderNames,
}

/// Channels found so far, on all satellites.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub tv: u32,
    pub radio: u32,
    pub data: u32,
    pub transponders: u32,
    /// Without a signal or without channels.
    pub failed: u32,
}

impl Counts {
    pub fn channels(&self) -> u32 {
        self.tv + self.radio + self.data
    }
}

/// How the scan goes.
#[derive(Debug)]
pub enum Message {
    Satellite {
        name: String,
        position: i16,
    },
    /// No tuner receives this one, so it is left out.
    NoTuner {
        name: String,
        /// If there is one, but it cannot be used.
        error: Option<Error>,
    },
    /// The count of all grows while networks name more.
    Transponder {
        number: u32,
        of: u32,
        transponder: Transponder,
    },
    Turning(Duration),
    Signal(Signal),
    /// This one led to nothing.
    Failed {
        transponder: TransponderId,
        error: Error,
    },
    Channel {
        provider: String,
        name: String,
        family: Family,
        counts: Counts,
    },
    /// Where a dish points now, for frontend.conf.
    Dish {
        tuner: TunerId,
        position: i16,
    },
    /// What the network calls itself, and where its satellite is.
    Network {
        name: String,
        position: Option<i16>,
    },
    /// The motor was stopped where the signal is best.
    Best,
    /// The last one.
    Finished {
        end: End,
        counts: Counts,
    },
}

#[derive(Debug)]
pub enum End {
    /// The lists are to be loaded again.
    Saved,
    /// No channel, so all stays as it was.
    Nothing,
    /// As it was as well.
    Aborted,
    /// The channels may be saved, but not the bouquets.
    Failed(Error),
}

/// What is wanted while a signal is watched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    Motor(Motor),
    /// Drives for so long; true is west.
    DriveFor(bool, Duration),
    /// Drives until the signal gets weaker again; true is west.
    ToBest(bool),
    /// See `Message::Network`.
    Name,
}

/// Runs one scan at a time.
#[derive(Debug, Default)]
pub struct Scanner {
    running: Option<(JoinHandle<()>, Cancel)>,
    /// To the thread that watches a signal.
    aims: Option<Sender<Aim>>,
}

impl Scanner {
    /// False if one is running. The messages come from another thread. Before that playback has to stop and all
    /// others have to leave the tuners alone, until the last message; then the tuner is closed.
    pub fn start(
        &mut self,
        request: Request,
        tuner: impl Tuner + 'static,
        send: impl FnMut(Message) + Send + 'static,
    ) -> Result<bool> {
        if self.is_running() {
            return Ok(false);
        }
        self.join();
        let failed = |source| Error::Io { path: PathBuf::from("scan"), source };
        let cancel = Cancel::new().map_err(failed)?;
        let seen = cancel.clone();
        let run = move || run(request, tuner, send, &seen);
        let thread = Builder::new().name("scan".into()).spawn(run).map_err(failed)?;
        self.running = Some((thread, cancel));
        Ok(true)
    }

    /// Tunes to this one and says how its signal is, again and again until it is stopped or another begins.
    pub fn watch(
        &mut self,
        transponder: Transponder,
        mut tuner: impl Tuner + 'static,
        mut send: impl FnMut(Message) + Send + 'static,
    ) -> Result<()> {
        self.stop();
        let failed = |source| Error::Io { path: PathBuf::from("signal"), source };
        let cancel = Cancel::new().map_err(failed)?;
        let seen = cancel.clone();
        let (aims, wanted) = channel();
        self.aims = Some(aims);
        let run = move || watch(&transponder, &mut tuner, &mut send, &seen, &wanted);
        let thread = Builder::new().name("signal".into()).spawn(run).map_err(failed)?;
        self.running = Some((thread, cancel));
        Ok(())
    }

    /// For the signal that is watched.
    pub fn aim(&self, aim: Aim) {
        if let Some(aims) = &self.aims {
            let _ = aims.send(aim);
        }
    }

    /// The tuner is free afterwards.
    pub fn stop(&mut self) {
        self.abort();
        self.join();
    }

    pub fn is_running(&self) -> bool {
        self.running.as_ref().is_some_and(|(thread, _)| !thread.is_finished())
    }

    /// Does not wait; the last message says when it is over.
    pub fn abort(&self) {
        if let Some((_, cancel)) = &self.running {
            cancel.cancel();
        }
    }

    fn join(&mut self) {
        if let Some((thread, _)) = self.running.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for Scanner {
    fn drop(&mut self) {
        self.stop();
    }
}

/// How often a signal is measured.
const MEASURE: Duration = Duration::from_millis(300);
/// The same while the motor turns.
const MEASURE_FAST: Duration = Duration::from_millis(100);

fn watch(
    transponder: &Transponder,
    tuner: &mut dyn Tuner,
    send: &mut dyn FnMut(Message),
    cancel: &Cancel,
    wanted: &Receiver<Aim>,
) {
    let selected = tuner.select(transponder.tuning.kind(), transponder.position);
    if !matches!(selected, Ok(true)) {
        return send(Message::NoTuner { name: String::new(), error: selected.err() });
    }
    if let Some(time) = tuner.time_to_turn(transponder) {
        send(Message::Turning(time));
    }
    // one without a lock goes on trying
    let _ = tuner.tune(transponder, cancel);
    if let Some((tuner, position)) = tuner.dish().filter(|_| transponder.tuning.kind() == Kind::Satellite) {
        send(Message::Dish { tuner, position });
    }
    let mut to_best: Option<Best> = None;
    while !cancel.is_cancelled() {
        let signal = tuner.signal();
        if to_best.as_mut().is_some_and(|best| best.is_past(signal.snr)) {
            tell(tuner, Motor::Stop);
            to_best = None;
            send(Message::Best);
        }
        send(Message::Signal(signal));
        let pause = if to_best.is_some() { MEASURE_FAST } else { MEASURE };
        let Ok(aim) = wanted.recv_timeout(pause) else { continue };
        if aim != Aim::Name {
            to_best = None;
        }
        match aim {
            Aim::Motor(order) => tell(tuner, order),
            Aim::DriveFor(west, time) => {
                tell(tuner, Motor::Drive(west));
                cancel.sleep(time);
                tell(tuner, Motor::Stop);
            }
            Aim::ToBest(west) => {
                tell(tuner, Motor::Drive(west));
                to_best = Some(Best::default());
            }
            Aim::Name => send(network_name(tuner, cancel)),
        }
    }
    if to_best.is_some() {
        tell(tuner, Motor::Stop);
    }
}

fn tell(tuner: &mut dyn Tuner, order: Motor) {
    match tuner.motor(order) {
        Ok(()) => println!("[motor] {order:?}"),
        Err(e) => eprintln!("[motor] {order:?}: {e}"),
    }
}

/// Whether the best of the signal is over.
#[derive(Default)]
struct Best {
    last: u16,
    has_grown: bool,
}

impl Best {
    fn is_past(&mut self, now: u16) -> bool {
        let before = std::mem::replace(&mut self.last, now);
        self.has_grown |= before > 0 && now > before;
        self.has_grown && now < before
    }
}

fn network_name(tuner: &mut dyn Tuner, cancel: &Cancel) -> Message {
    let encodings = Encodings::default();
    let mut read = || {
        let mut sections = tuner.open(&Filter::nit(None))?;
        Reader { source: &mut *tuner, cancel, encodings: &encodings, unlisted: false, pids: false }.nit(&mut *sections)
    };
    let tables = read().unwrap_or_default();
    let of = |nit: &Nit| nit.streams.iter().flat_map(|stream| &stream.tunings).find_map(|(position, _)| *position);
    Message::Network {
        name: tables.iter().find_map(|nit| nit.name.clone()).unwrap_or_default(),
        position: tables.iter().find_map(of),
    }
}

fn run(request: Request, tuner: impl Tuner, mut send: impl FnMut(Message), cancel: &Cancel) {
    let mut scan =
        Scan { request: &request, tuner, send: &mut send, cancel, counts: Counts::default(), number: 0, dish: None };
    let end = match scan.all() {
        Ok(true) => End::Saved,
        Ok(false) => End::Nothing,
        Err(Error::Cancelled) => End::Aborted,
        Err(e) => End::Failed(e),
    };
    let counts = scan.counts;
    // closes the tuner, so that others can have it at the last message
    drop(scan);
    send(Message::Finished { end, counts });
}

struct Scan<'a, T: Tuner> {
    request: &'a Request,
    tuner: T,
    send: &'a mut dyn FnMut(Message),
    cancel: &'a Cancel,
    counts: Counts,
    /// Of the transponder.
    number: u32,
    dish: Option<(TunerId, i16)>,
}

/// What a network says about itself.
#[derive(Default)]
struct Network {
    name: Option<String>,
    transponders: Vec<Transponder>,
    /// By `ChannelId::without_place`. The first network that has a channel counts.
    numbers: HashMap<u64, u16>,
    hd_numbers: HashMap<u64, u16>,
}

impl<T: Tuner> Scan<'_, T> {
    /// Whether anything was found and saved.
    fn all(&mut self) -> Result<bool> {
        let dir = &self.request.lists;
        let services = Services::load(dir)?;
        let lists = lists::load(dir)?;
        let mut results = Vec::new();
        for target in &self.request.targets {
            let source = &target.source;
            let name = source.name.clone();
            // the lists go by name
            let position = match source.kind {
                Kind::Satellite => source.position,
                kind => services.position(kind, &name).unwrap_or(source.position),
            };
            let selected = self.tuner.select(source.kind, position);
            if !matches!(selected, Ok(true)) {
                (self.send)(Message::NoTuner { name, error: selected.err() });
                continue;
            }
            (self.send)(Message::Satellite { name, position });
            results.push(self.target(target, position, &lists)?);
        }
        self.check()?;
        if self.counts.channels() == 0 {
            return Ok(false);
        }
        save::save(self.request, results)?;
        Ok(true)
    }

    fn check(&self) -> Result<()> {
        if self.cancel.is_cancelled() { Err(Error::Cancelled) } else { Ok(()) }
    }

    fn target(&mut self, target: &Target, position: i16, lists: &Lists) -> Result<Collected> {
        let kind = target.source.kind;
        let mut result = Collected::new(kind, &target.source.name, position, target.only.is_some());
        let (mut done, mut failed) = (Vec::<Transponder>::new(), Vec::<Transponder>::new());
        let mut network = Network::default();
        let mut round = match &target.only {
            Some(tuning) => vec![by_hand(tuning.clone(), position)],
            None => known(&target.source, position, lists),
        };
        while !round.is_empty() {
            self.counts.transponders += round.len() as u32;
            for transponder in round {
                self.check()?;
                self.number += 1;
                if done.iter().any(|other| other.is_near(&transponder)) {
                    continue;
                }
                let (number, of) = (self.number, self.counts.transponders);
                (self.send)(Message::Transponder { number, of, transponder: transponder.clone() });
                match self.transponder(&transponder, kind, &mut network, &mut result) {
                    Ok(()) => done.push(transponder),
                    Err(Error::Cancelled) => return Err(Error::Cancelled),
                    Err(error) => {
                        self.counts.failed += 1;
                        (self.send)(Message::Failed { transponder: transponder.id, error });
                        failed.push(transponder);
                    }
                }
            }
            for found in &network.transponders {
                result.set_circular(found);
            }
            round = Vec::new();
            for found in network.transponders.drain(..) {
                // one that failed gets another chance if the network describes it in another way
                let known = failed.iter().chain(&round).any(|other| other.is_same(&found));
                if !known && !done.iter().any(|other| other.is_near(&found)) {
                    round.push(found);
                }
            }
        }
        result.transponders = done.len();
        if let Some(hd_first) = self.request.logical_numbers {
            result.number(network.name, network.numbers, if hd_first { network.hd_numbers } else { HashMap::new() });
        }
        Ok(result)
    }

    fn transponder(
        &mut self,
        transponder: &Transponder,
        kind: Kind,
        network: &mut Network,
        result: &mut Collected,
    ) -> Result<()> {
        if !self.tuner.supports(transponder.tuning.delivery()) {
            return Err(Error::Unsupported("delivery system"));
        }
        if let Some(time) = self.tuner.time_to_turn(transponder) {
            (self.send)(Message::Turning(time));
        }
        let tuned = self.tuner.tune(transponder, self.cancel);
        let dish = self.tuner.dish().filter(|dish| self.dish != Some(*dish));
        if let Some((tuner, position)) = dish.filter(|_| kind == Kind::Satellite) {
            self.dish = dish;
            (self.send)(Message::Dish { tuner, position });
        }
        (self.send)(Message::Signal(self.tuner.signal()));
        tuned?;

        // the network is sent seldom, so it is collected while the services are read
        let sdt = self.tuner.open(&Filter::sdt())?;
        let filter = Filter::nit(self.request.cable_network.filter(|_| kind == Kind::Cable));
        let early = if self.request.network { self.tuner.open(&filter).ok() } else { None };
        let services = self.services(sdt, transponder, kind, result);
        if self.request.network && !matches!(services, Err(Error::Cancelled)) {
            // some demultiplexers have few filters
            if let Ok(mut sections) = early.map_or_else(|| self.tuner.open(&filter), Ok) {
                let tables = match self.reader().nit(&mut *sections) {
                    Err(Error::Cancelled) => return Err(Error::Cancelled),
                    tables => tables.unwrap_or_default(),
                };
                for table in tables {
                    network.add(table, kind, transponder.position, |delivery| self.tuner.supports(delivery));
                }
            }
        }
        services
    }

    fn reader(&mut self) -> Reader<'_, T> {
        Reader {
            source: &mut self.tuner,
            cancel: self.cancel,
            encodings: &self.request.encodings,
            unlisted: self.request.unlisted_services,
            pids: self.request.pids,
        }
    }

    fn services(
        &mut self,
        sdt: Box<dyn Sections>,
        transponder: &Transponder,
        kind: Kind,
        result: &mut Collected,
    ) -> Result<()> {
        let network = network_id(transponder.id);
        let (streams, pat) = self.reader().services(sdt, kind == Kind::Cable, network)?;
        let mut namer = Namer::new(&self.request.providers);
        for stream in streams {
            let id =
                TransponderId::new(transponder.tuning.freq_id(), transponder.position, stream.network, stream.stream);
            let mut scanned = Scanned { transponder: Transponder { id, ..transponder.clone() }, services: Vec::new() };
            for listed in &stream.list {
                let kind = listed.service.about.as_ref().map_or(1, |about| about.kind);
                if !self.request.wanted.takes(kind, listed.service.scrambled)
                    || scanned.services.iter().any(|found| found.service == listed.service.id)
                {
                    continue;
                }
                let (provider, mut found) = namer.name(listed, stream.stream, stream.network);
                if self.request.pids {
                    self.reader().look_closer(&mut found, &pat, true)?;
                }
                let family = Family::of(kind);
                match family {
                    Family::Tv => self.counts.tv += 1,
                    Family::Radio => self.counts.radio += 1,
                    Family::Data => self.counts.data += 1,
                }
                let (name, counts) = (found.name.clone(), self.counts);
                (self.send)(Message::Channel { provider: provider.clone(), name, family, counts });
                result.provided(provider, channel_id(id, transponder, found.service));
                scanned.services.push(found);
            }
            result.scanned.push(scanned);
        }
        Ok(())
    }
}

fn network_id(id: TransponderId) -> u16 {
    id.0 as u16
}

fn channel_id(id: TransponderId, transponder: &Transponder, service: u16) -> ChannelId {
    let stream = (id.0 >> 16) as u16;
    ChannelId::new(service, network_id(id), stream, transponder.position, id.freq_id())
}

/// Its network is not known yet.
pub fn by_hand(tuning: Tuning, position: i16) -> Transponder {
    Transponder { id: TransponderId::new(tuning.freq_id(), position, 1, 1), position, tuning }
}

/// Those of the file and those that are stored, each once; what is stored was received at some time.
pub fn known(source: &Source, position: i16, lists: &Lists) -> Vec<Transponder> {
    let stored = lists.transponders.values().filter(|t| t.position == position && t.tuning.kind() == source.kind);
    let of_file = source.transponders.iter().map(|transponder| {
        let network = network_id(transponder.id);
        let id = TransponderId::new(transponder.id.freq_id(), position, network, network);
        Transponder { id, position, tuning: transponder.tuning.clone() }
    });
    let mut list: Vec<Transponder> = Vec::new();
    for transponder in stored.cloned().chain(of_file) {
        if !list.iter().any(|other| other.is_same(&transponder)) {
            list.push(transponder);
        }
    }
    // which spares the switches some work
    list.sort_by_key(|transponder| transponder.id);
    list
}

impl Network {
    fn add(&mut self, nit: Nit, kind: Kind, position: i16, supports: impl Fn(nn_dvb::tuners::Delivery) -> bool) {
        self.name = nit.name.or(self.name.take());
        for stream in nit.streams {
            let key = |service| ChannelId::new(service, stream.network, stream.stream, 0, 0).without_place();
            for (list, numbers) in [(&stream.numbers, &mut self.numbers), (&stream.hd_numbers, &mut self.hd_numbers)] {
                for &(service, number) in list {
                    if let Entry::Vacant(place) = numbers.entry(key(service)) {
                        place.insert(number);
                    }
                }
            }
            for (orbit, tuning) in stream.tunings {
                let here = orbit.is_none_or(|orbit| orbit.abs_diff(position) < SAME_SATELLITE);
                if !here || tuning.kind() != kind || tuning.freq_id() == 0 || !supports(tuning.delivery()) {
                    continue;
                }
                let id = TransponderId::new(tuning.freq_id(), position, stream.network, stream.stream);
                let transponder = Transponder { id, position, tuning };
                if !self.transponders.iter().any(|other| other.is_same(&transponder)) {
                    self.transponders.push(transponder);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
