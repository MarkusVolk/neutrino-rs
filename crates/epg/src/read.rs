//! Collects the guide from the sections of a transponder.

use crate::eit::{PID, PRESENT, PRESENT_OTHER};
use crate::{Added, Eit, Header, Shared};
use nn_dvb::psi::{Demux, Filter, SectionReader};
use nn_dvb::text::Encodings;
use nn_dvb::{Cancel, ChannelId, Error, Result};
use std::collections::HashSet;
use std::io;
use std::sync::Arc;
use std::thread::{Builder, JoinHandle};
use std::time::{Duration, Instant};

/// Where the sections come from.
pub trait Sections {
    /// Ends the filter before.
    fn open(&mut self, filter: &Filter) -> Result<()>;
    /// The next valid section, or None if none comes for so long.
    fn next(&mut self, wait: Duration, cancel: &Cancel) -> Result<Option<&[u8]>>;
}

pub trait Clock {
    /// Seconds since 1970, once the clock is right.
    fn now(&self) -> Option<i64>;
    /// Time that passes evenly, from any beginning.
    fn passed(&self) -> Duration;
    /// False when cancelled.
    fn sleep(&self, time: Duration, cancel: &Cancel) -> bool;
}

/// A demultiplexer of the box.
#[derive(Debug)]
pub struct DemuxSections {
    demux: Demux,
    reader: Option<SectionReader>,
}

impl DemuxSections {
    const BUFFER: usize = 512 * 1024;

    pub fn new(demux: Demux) -> Self {
        Self { demux, reader: None }
    }
}

impl Sections for DemuxSections {
    fn open(&mut self, filter: &Filter) -> Result<()> {
        // some drivers have few filters
        self.reader = None;
        self.reader = Some(SectionReader::with_filter(self.demux, filter, Some(Self::BUFFER))?);
        Ok(())
    }

    fn next(&mut self, wait: Duration, cancel: &Cancel) -> Result<Option<&[u8]>> {
        let reader = self.reader.as_mut().ok_or(Error::NotFound("section filter"))?;
        match reader.next(Instant::now() + wait, cancel, "programme guide") {
            Ok(section) => Ok(Some(section)),
            Err(Error::Timeout(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Notice {
    /// Current or next programme of the channel changed.
    NowNext(ChannelId),
    /// The channel does not say what is on: nobody needs to wait for it.
    NoGuide(ChannelId),
    /// The schedules of the transponder of the channel were read.
    Complete(ChannelId),
}

/// The schedules in the order in which they are read: those of the channel's own transponder, current/next of the
/// others, their schedules in two parts, and those of Freesat.
const SCHEDULES: [Filter; 5] = [
    Filter { mask: 0xf0, ..table(PID, 0x50) },
    table(PID, PRESENT_OTHER),
    Filter { mask: 0xf1, ..table(PID, 0x60) },
    Filter { mask: 0xf1, ..table(PID, 0x61) },
    Filter { mask: 0xfe, ..table(3842, 0x60) },
];

const fn table(pid: u16, table: u8) -> Filter {
    Filter { pid, table, mask: 0xff, extension: None, not_version: None }
}

/// How long to wait for the first section, and for all of them.
const FIRST: Duration = Duration::from_secs(2);
const LONGEST: Duration = Duration::from_secs(240);
/// The same for current/next, counted from the last change.
const FIRST_PRESENT: Duration = Duration::from_secs(5);
const LONGEST_PRESENT: Duration = Duration::from_secs(10);
/// From the end of the schedules to their next reading.
const REST: Duration = Duration::from_secs(3600);

/// The sections of a table that were seen, and those that must exist because of them.
#[derive(Default)]
struct Progress {
    seen: HashSet<u64>,
    wanted: HashSet<u64>,
    first_repeated: Option<u64>,
}

impl Progress {
    /// Whether the table is through: all sections were seen, or they come again with nothing new among them.
    fn add(&mut self, header: &Header, known: bool) -> bool {
        let key = header.key();
        let at = |section: u8| key & !0xff | u64::from(section);
        self.seen.insert(key);
        self.wanted.insert(key);
        // each segment has at least its first section
        self.wanted.extend((0..=header.last_section).step_by(8).map(at));
        self.wanted.extend((header.section & !7..=header.segment_last).map(at));
        if !known {
            self.first_repeated = None;
        } else if self.first_repeated == Some(key) {
            return true;
        } else if self.first_repeated.is_none() {
            self.first_repeated = Some(key);
        }
        // services come one by one, so that the first few are always complete
        self.seen.len() > 10 && self.seen.len() == self.wanted.len()
    }
}

/// Reads for one channel until it is cancelled; the two ways are for a thread each.
pub struct Reader<S> {
    pub sections: S,
    pub store: Shared,
    pub encodings: Arc<Encodings>,
    pub clock: Arc<dyn Clock + Send + Sync>,
    pub cancel: Cancel,
}

impl<S: Sections> Reader<S> {
    /// Reads the schedules of the transponder, again and again.
    pub fn schedules(mut self, channel: ChannelId, notify: impl Fn(Notice)) {
        while self.wait_for_time() {
            if !self.read_all(channel, &SCHEDULES) {
                return;
            }
            notify(Notice::Complete(channel));
            if !self.clock.sleep(REST, &self.cancel) {
                return;
            }
        }
    }

    /// Reads all there is on the transponder of a channel nobody watches. False when cancelled.
    pub fn once(mut self, channel: ChannelId) -> bool {
        self.wait_for_time() && self.read_all(channel, &[table(PID, PRESENT)]) && self.read_all(channel, &SCHEDULES)
    }

    fn read_all(&mut self, channel: ChannelId, tables: &[Filter]) -> bool {
        if self.store.read().filter().ignores(channel) {
            return true;
        }
        for filter in tables {
            match self.schedule(filter) {
                Ok(()) => {}
                Err(Error::Cancelled) => return false,
                Err(e) => eprintln!("programme guide: {e}"),
            }
        }
        true
    }

    /// Keeps current and next programme of the channel up to date, which is made the watched one of the store.
    pub fn present(mut self, channel: ChannelId, notify: impl Fn(Notice)) {
        self.store.write().set_live(Some(channel));
        if self.store.read().filter().ignores(channel) || !self.wait_for_time() {
            return;
        }
        loop {
            match self.follow(channel, &notify) {
                Err(Error::Cancelled) => return,
                Err(e) => eprintln!("current programme: {e}"),
                Ok(()) => {}
            }
            // the demultiplexer failed
            if !self.clock.sleep(LONGEST_PRESENT, &self.cancel) {
                return;
            }
        }
    }

    /// The times of the guide mean nothing before.
    fn wait_for_time(&self) -> bool {
        while self.clock.now().is_none() {
            if !self.clock.sleep(Duration::from_secs(1), &self.cancel) {
                return false;
            }
        }
        !self.cancel.is_cancelled()
    }

    fn schedule(&mut self, filter: &Filter) -> Result<()> {
        self.sections.open(filter)?;
        let end = self.clock.passed() + LONGEST;
        let mut progress = Progress::default();
        while self.clock.passed() < end {
            let Some(section) = self.sections.next(FIRST, &self.cancel)? else {
                if progress.seen.is_empty() {
                    break;
                }
                continue;
            };
            let Some(header) = Header::parse(section) else { continue };
            let known = self.store.read().knows(&header);
            if !known {
                add(&self.store, &self.encodings, &*self.clock, section);
            }
            if progress.add(&header, known) {
                break;
            }
        }
        Ok(())
    }

    fn follow(&mut self, channel: ChannelId, notify: &impl Fn(Notice)) -> Result<()> {
        loop {
            // all channels of the transponder, as they are shown in the lists
            let version = self.read_present(channel, notify)?;
            let Some(version) = version else {
                notify(Notice::NoGuide(channel));
                // it may still begin to
                if !self.clock.sleep(REST, &self.cancel) {
                    return Err(Error::Cancelled);
                }
                continue;
            };
            let service = Some(channel.service_id());
            self.sections.open(&Filter { extension: service, not_version: Some(version), ..table(PID, PRESENT) })?;
            let section = loop {
                if let Some(section) = self.sections.next(REST, &self.cancel)? {
                    break section;
                }
            };
            self.store.write().restart_live();
            if add(&self.store, &self.encodings, &*self.clock, section).live {
                notify(Notice::NowNext(channel));
            }
        }
    }

    /// The version of the table of the channel, if there is one.
    fn read_present(&mut self, channel: ChannelId, notify: &impl Fn(Notice)) -> Result<Option<u8>> {
        self.sections.open(&table(PID, PRESENT))?;
        let mut changed = self.clock.passed();
        let mut version = None;
        let mut progress = Progress::default();
        while self.clock.passed() < changed + LONGEST_PRESENT {
            let Some(section) = self.sections.next(FIRST_PRESENT, &self.cancel)? else { break };
            let Some(header) = Header::parse(section) else { continue };
            if header.channel().0 == channel.without_place() {
                version = Some(header.version);
            }
            let known = progress.seen.contains(&header.key());
            if (!known || !self.store.read().live_complete())
                && add(&self.store, &self.encodings, &*self.clock, section).live
                && !known
            {
                changed = self.clock.passed();
                notify(Notice::NowNext(channel));
            }
            if progress.add(&header, known) && version.is_some() {
                break;
            }
        }
        Ok(version)
    }
}

fn add(store: &Shared, encodings: &Encodings, clock: &dyn Clock, section: &[u8]) -> Added {
    let (Some(eit), Some(now)) = (Eit::parse(section, encodings), clock.now()) else { return Added::default() };
    store.write().add(&eit, now)
}

/// A thread that ends with its owner.
#[derive(Debug)]
pub struct Task {
    cancel: Cancel,
    thread: Option<JoinHandle<()>>,
}

impl Task {
    /// `work` has to end soon after the cancelling.
    pub fn start(name: &str, work: impl FnOnce(Cancel) + Send + 'static) -> io::Result<Self> {
        let cancel = Cancel::new()?;
        let inner = cancel.clone();
        let thread = Builder::new().name(name.into()).spawn(move || work(inner))?;
        Ok(Self { cancel, thread: Some(thread) })
    }

    pub fn is_finished(&self) -> bool {
        self.thread.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        self.cancel.cancel();
        // a panic was already reported by the thread itself
        let _ = self.thread.take().map(JoinHandle::join);
    }
}

#[cfg(test)]
mod tests;
