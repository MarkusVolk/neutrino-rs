//! All programmes in memory, and the questions about them.

use crate::eit::PRESENT;
use crate::event::Packed;
use crate::{Code, Eit, Event, EventId, Filter, Header, Languages, Link};
use nn_dvb::ChannelId;
use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard};

/// How much is kept. Times in seconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// How far ahead a programme may start.
    pub ahead: i64,
    /// How far ahead long texts are kept.
    pub extended: Option<i64>,
    /// How long a programme stays after its end.
    pub old: i64,
    pub events: Option<usize>,
}

impl Limits {
    /// From the settings `epg_cache_time`, `epg_extendedcache_time`, `epg_old_events` and `epg_max_events`, where 0
    /// is no limit for the long texts and the number.
    pub fn new(days: u32, extended_hours: u32, old_hours: u32, events: u32) -> Self {
        Self {
            ahead: i64::from(days) * 86400,
            extended: (extended_hours != 0).then_some(i64::from(extended_hours) * 3600),
            old: i64::from(old_hours) * 3600,
            events: (events != 0).then_some(events as usize),
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::new(7, 168, 1, 60000)
    }
}

/// The store for several threads.
#[derive(Clone, Debug)]
pub struct Shared(Arc<RwLock<Store>>);

pub fn shared(store: Store) -> Shared {
    Shared(Arc::new(RwLock::new(store)))
}

impl Shared {
    // a thread that panicked leaves a guide with a gap at worst
    pub fn read(&self) -> RwLockReadGuard<'_, Store> {
        self.0.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn write(&self) -> RwLockWriteGuard<'_, Store> {
        self.0.write().unwrap_or_else(PoisonError::into_inner)
    }
}

/// What the current/next table of the watched channel says; it goes before the clock.
#[derive(Clone, Debug, Default)]
struct Live {
    channel: Option<ChannelId>,
    current: Option<Packed>,
    next: Option<Packed>,
    /// Which of the two came since the table was last begun.
    got: [bool; 2],
    /// Nobody reads the table, so that the current programme ends by the clock.
    paused: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Store {
    limits: Limits,
    filter: Filter,
    /// Sorted by start, by channel without its place.
    channels: BTreeMap<ChannelId, Vec<Packed>>,
    count: usize,
    live: Live,
    /// Sections of the schedules that were read, with their version.
    seen: HashMap<u64, u8>,
    pub(crate) loading: usize,
}

/// What a section brought.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Added {
    pub events: usize,
    /// Current or next of the watched channel came.
    pub live: bool,
}

/// A programme in a list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub channel: ChannelId,
    pub id: EventId,
    pub start: i64,
    pub duration: u32,
    pub title: String,
    /// The begin of the long text where there is no short one.
    pub text: String,
}

impl Entry {
    pub fn end(&self) -> i64 {
        self.start + i64::from(self.duration)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NowNext {
    pub current: Option<Entry>,
    pub next: Option<Entry>,
    /// There is a guide for the channel, perhaps not for this moment.
    pub any: bool,
    /// The current programme has other cameras or parts to choose from.
    pub options: bool,
    /// The age rating of the current programme in years.
    pub age: u8,
}

/// Where to search.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Field {
    #[default]
    Title,
    Text,
    Extended,
    All,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    /// Without regard to upper and lower case; empty fits all.
    pub text: String,
    pub field: Field,
    /// As the content of an event: up to this one in its group, so 0x1f is all of group 1.
    pub genre: Option<u8>,
    pub ages: RangeInclusive<u8>,
}

impl Search {
    pub fn new(text: &str, field: Field) -> Self {
        Self { text: text.into(), field, genre: None, ages: 0..=u8::MAX }
    }
}

/// Which of two programmes at the same time stays: the lower one. That is the table, with current/next before the
/// schedule and the stream before the saved guide. The next programme of another transponder gives way to every
/// schedule: it may be a placeholder of a whole day.
fn rank(table: u8) -> u16 {
    u16::from(table) | if is_other_present(table) { 0x100 } else { 0 }
}

fn is_other_present(table: u8) -> bool {
    table & 0x7f == 0x4f
}

impl Store {
    pub fn new(limits: Limits, filter: Filter) -> Self {
        Self { limits, filter, ..Self::default() }
    }

    pub fn limits(&self) -> Limits {
        self.limits
    }

    /// What was left out by the old limits is read again.
    pub fn set_limits(&mut self, limits: Limits) {
        self.limits = limits;
        self.forget_sections();
    }

    pub fn filter(&self) -> &Filter {
        &self.filter
    }

    pub fn set_filter(&mut self, filter: Filter) {
        self.filter = filter;
        self.forget_sections();
    }

    /// The number of programmes.
    pub fn len(&self) -> usize {
        self.count
    }

    pub fn is_empty(&self) -> bool {
        self.count == 0
    }

    /// Bytes the programmes take, without what the allocator adds.
    pub fn memory(&self) -> usize {
        let unused = |list: &Vec<Packed>| (list.capacity() - list.len()) * size_of::<Packed>();
        self.channels.values().map(|list| list.iter().map(Packed::size).sum::<usize>() + unused(list)).sum()
    }

    /// Drops all programmes; the stream is read again.
    pub fn clear(&mut self) {
        self.channels.clear();
        self.count = 0;
        self.forget_sections();
        self.set_live(self.live.channel);
    }

    /// A saved guide is still being read.
    pub fn is_loading(&self) -> bool {
        self.loading > 0
    }

    // --- filling ---

    /// Lets the sections of the schedules count as new again.
    pub fn forget_sections(&mut self) {
        self.seen = HashMap::new();
    }

    pub fn knows(&self, header: &Header) -> bool {
        self.seen.get(&header.key()) == Some(&header.version)
    }

    /// Adds a section from the stream.
    pub fn add(&mut self, eit: &Eit, now: i64) -> Added {
        let channel = eit.header.channel();
        if eit.header.table != PRESENT {
            self.seen.insert(eit.header.key(), eit.header.version);
        }
        let Limits { ahead, old, .. } = self.limits;
        let mut added = Added::default();
        for event in &eit.events {
            if event.start < now + ahead && event.end() > now - old && event.duration > 1 {
                if event.table == PRESENT && self.filter.keeps(channel, PRESENT) {
                    added.live |= self.add_live(channel, event);
                }
                let extended = self.limits.extended.is_none_or(|limit| event.start <= now + limit);
                added.events += usize::from(self.insert(channel, event, now, extended));
            }
        }
        added
    }

    /// Adds a programme from a file. Whether it was taken.
    pub fn add_event(&mut self, channel: ChannelId, event: &Event, now: i64) -> bool {
        event.duration > 0 && self.insert(channel, event, now, true)
    }

    fn insert(&mut self, channel: ChannelId, event: &Event, now: i64, extended: bool) -> bool {
        let channel = ChannelId(channel.without_place());
        if !self.filter.keeps(channel, event.table) {
            return false;
        }
        let Some(new) = Packed::new(event, extended) else { return false };
        if let Some(list) = self.channels.get_mut(&channel) {
            let Some(mut replaced) = overlapped(list, &new) else { return false };
            replaced.sort_unstable();
            replaced.iter().rev().for_each(|&at| {
                list.remove(at);
            });
            self.count -= replaced.len();
        }
        if !self.make_room(channel, new.end(), now) {
            return false;
        }
        let list = self.channels.entry(channel).or_default();
        list.insert(list.partition_point(|known| (known.start(), known.id) < (new.start(), new.id)), new);
        self.count += 1;
        true
    }

    /// Drops the oldest programme that is over, else the one farthest ahead, but none of the watched channel. False
    /// if the new one is that.
    fn make_room(&mut self, channel: ChannelId, end: i64, now: i64) -> bool {
        while self.limits.events.is_some_and(|max| self.count >= max) {
            let first = |(&id, list): (&ChannelId, &Vec<Packed>)| Some((list.first()?.end(), id));
            let last = |(&id, list): (&ChannelId, &Vec<Packed>)| Some((list.last()?.end(), id));
            let oldest = self.channels.iter().filter_map(first).min().filter(|(end, _)| *end < now - self.limits.old);
            let (id, at) = if let Some((_, id)) = oldest {
                (id, 0)
            } else {
                let others = self.channels.iter().filter(|(id, _)| Some(**id) != self.live.channel);
                let Some((farthest, id)) = others.filter_map(last).max() else { return true };
                if end > farthest && Some(channel) != self.live.channel {
                    return false;
                }
                (id, self.channels[&id].len() - 1)
            };
            if let Some(list) = self.channels.get_mut(&id) {
                list.remove(at);
                self.count -= 1;
                if list.is_empty() {
                    self.channels.remove(&id);
                }
            }
        }
        true
    }

    /// Drops what has been over for long enough; how many.
    pub fn expire(&mut self, now: i64) -> usize {
        let (before, oldest) = (self.count, now - self.limits.old);
        self.channels.retain(|_, list| {
            list.retain(|event| event.end() >= oldest);
            list.shrink_to(list.len() + list.len() / 8);
            !list.is_empty()
        });
        self.count = self.channels.values().map(Vec::len).sum();
        before - self.count
    }

    // --- the watched channel ---

    /// The channel whose current/next table is followed; what was known about it is dropped.
    pub fn set_live(&mut self, channel: Option<ChannelId>) {
        let channel = channel.map(|id| ChannelId(id.without_place()));
        self.live = Live { channel, ..Live::default() };
    }

    /// The table has a new version: what comes now replaces the old, which stays until then.
    pub fn restart_live(&mut self) {
        self.live.got = [false; 2];
    }

    /// While nobody reads the table, such as in standby.
    pub fn pause_live(&mut self) {
        self.live.paused = true;
    }

    /// Both programmes of the watched channel are there.
    pub fn live_complete(&self) -> bool {
        self.live.got == [true; 2]
    }

    fn add_live(&mut self, channel: ChannelId, event: &Event) -> bool {
        if Some(channel) != self.live.channel || self.live_complete() {
            return false;
        }
        let Some(new) = Packed::new(event, true) else { return false };
        let live = &mut self.live;
        let before = live.got;
        let same = |known: &Option<Packed>| known.as_ref().is_some_and(|known| known.id == new.id);
        if event.running > 2 {
            live.got[0] = true;
            if same(&live.next) {
                (live.next, live.got[1]) = (None, false);
            }
            live.current = Some(new);
        } else {
            // without a running status both come as next, and the later one is it
            let later = live.next.as_ref().is_none_or(|next| next.start() < new.start());
            if !(before[1] && !later && !same(&live.next) || same(&live.current)) {
                live.next = Some(new);
            }
            live.got[1] = true;
        }
        true
    }

    fn live(&self, channel: ChannelId, now: i64) -> (Option<&Packed>, Option<&Packed>) {
        let Live { current, next, paused, .. } = &self.live;
        let over = *paused && current.as_ref().is_some_and(|event| event.end() < now);
        if self.live.channel != Some(channel) || over { (None, None) } else { (current.as_ref(), next.as_ref()) }
    }

    // --- questions ---

    fn stored(&self, channel: ChannelId) -> &[Packed] {
        self.channels.get(&ChannelId(channel.without_place())).map_or(&[], Vec::as_slice)
    }

    fn packed_now_next(&self, channel: ChannelId, now: i64) -> (Option<&Packed>, Option<&Packed>) {
        let list = self.stored(channel);
        let (current, next) = self.live(ChannelId(channel.without_place()), now);
        let by_clock = || list.iter().filter(|e| e.start() <= now && now < e.end()).min_by_key(|e| e.end());
        let current = current.or_else(by_clock);
        let after = |current: &Packed| list.iter().find(|e| e.start() > current.start());
        let coming = || list.iter().filter(|e| e.start() > now).min_by_key(|e| e.end());
        let next = next.filter(|next| current.is_none_or(|current| current.id != next.id));
        (current, next.or_else(|| current.map_or_else(coming, after)))
    }

    /// Current and next programme: as the channel says itself if it is watched, else by the clock.
    pub fn now_next(&self, channel: ChannelId, now: i64, languages: &Languages) -> NowNext {
        let (current, next) = self.packed_now_next(channel, now);
        let options = |event: &Packed| event.unpack().links.iter().any(|link| link.kind == Link::OPTION);
        NowNext {
            current: current.map(|event| entry(channel, event, languages)),
            next: next.map(|event| entry(channel, event, languages)),
            any: current.or(next).is_some() || !self.stored(channel).is_empty(),
            options: current.is_some_and(options),
            age: current.map_or(0, Packed::age),
        }
    }

    /// The current programme with all that is known about it.
    pub fn current(&self, channel: ChannelId, now: i64) -> Option<Event> {
        self.packed_now_next(channel, now).0.map(Packed::unpack)
    }

    /// All programmes of a channel by their start.
    pub fn list(&self, channel: ChannelId, languages: &Languages) -> Vec<Entry> {
        self.stored(channel).iter().map(|event| entry(channel, event, languages)).collect()
    }

    pub fn event(&self, id: EventId) -> Option<Event> {
        let channel = id.channel();
        let (current, next) = if self.live.channel == Some(channel) {
            (self.live.current.as_ref(), self.live.next.as_ref())
        } else {
            (None, None)
        };
        let all = self.stored(channel).iter().chain(current).chain(next);
        all.into_iter().find(|event| event.id == id.event()).map(Packed::unpack)
    }

    /// Searches these channels, or all, and sorts by start.
    pub fn search(&self, search: &Search, channels: Option<&[ChannelId]>, languages: &Languages) -> Vec<Entry> {
        let needle = search.text.to_lowercase();
        let mut found = Vec::new();
        let mut look = |channel: ChannelId, list: &[Packed]| {
            let hits = list.iter().filter(|event| search.fits(&needle, event, languages));
            found.extend(hits.map(|event| entry(channel, event, languages)));
        };
        match channels {
            Some(channels) => channels.iter().for_each(|&channel| look(channel, self.stored(channel))),
            None => self.channels.iter().for_each(|(&channel, list)| look(channel, list)),
        }
        found.sort_by_key(|entry| entry.start);
        found
    }

    /// The channels that have a guide, and their programmes; for the files on disk.
    pub(crate) fn channels(&self) -> Vec<ChannelId> {
        self.channels.keys().copied().collect()
    }

    pub(crate) fn events(&self, channel: ChannelId) -> impl Iterator<Item = Event> {
        self.stored(channel).iter().map(Packed::unpack)
    }
}

/// Places of the programmes in a sorted list that go when the new one comes; None if it is not to come itself.
fn overlapped(list: &[Packed], new: &Packed) -> Option<Vec<usize>> {
    let begun = list.partition_point(|known| known.start() <= new.start());
    let mut gone = Vec::new();
    for (at, known) in list[..begun].iter().enumerate().rev() {
        if known.id == new.id {
            if known.table < new.table {
                return None;
            }
            continue;
        }
        if known.end() <= new.start() {
            break;
        }
        if rank(known.table) < rank(new.table) {
            return None;
        }
        // some channels announce a short insert with the start of the programme it interrupts
        let insert = known.table == new.table && new.table & 0xfe == PRESENT && known.start() == new.start();
        if !insert {
            gone.push(at);
        }
    }
    for (at, known) in list.iter().enumerate().skip(begun) {
        if known.start() >= new.end() {
            break;
        }
        if known.id == new.id {
            continue;
        }
        if rank(known.table) < rank(new.table) {
            // it stays beside the new one, rather than leaving the time before it empty
            if is_other_present(new.table) {
                return None;
            }
            continue;
        }
        gone.push(at);
    }
    // also at another time, to which it was moved
    gone.extend(list.iter().position(|known| known.id == new.id));
    Some(gone)
}

fn entry(channel: ChannelId, event: &Packed, languages: &Languages) -> Entry {
    let part = |at: usize| languages.text(texts(event, at));
    let mut text = part(1);
    if text.is_empty() {
        text = part(2);
        text.truncate(text.floor_char_boundary(120));
    }
    let title = languages.title(texts(event, 0));
    let id = EventId::new(channel, event.id);
    Entry { channel, id, start: event.start(), duration: event.duration, title, text }
}

/// Title, short or long text in all languages.
fn texts(event: &Packed, at: usize) -> impl Iterator<Item = (Code, &str)> + Clone {
    event.texts().map(move |(code, parts)| (code, parts[at]))
}

impl Search {
    fn fits(&self, needle: &str, event: &Packed, languages: &Languages) -> bool {
        let genre =
            self.genre.is_none_or(|genre| event.content != 0 && (genre & 0xf0..=genre).contains(&event.content));
        if !genre || (self.ages != (0..=u8::MAX) && !self.ages.contains(&event.age())) {
            return false;
        }
        let has = |at: usize| {
            let text = if at == 0 { languages.title(texts(event, 0)) } else { languages.text(texts(event, at)) };
            text.to_lowercase().contains(needle)
        };
        needle.is_empty()
            || match self.field {
                Field::Title => has(0),
                Field::Text => has(1),
                Field::Extended => has(2),
                Field::All => (0..3).any(has),
            }
    }
}

#[cfg(test)]
mod tests;
