//! Which transponder the background scan reads next, and when it ends. Tuning and waiting is up to the caller.

use nn_dvb::{ChannelId, TransponderId};
use std::collections::{BTreeMap, HashSet};

/// The setting `epg_scan_mode`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct When {
    pub live: bool,
    pub standby: bool,
}

impl When {
    pub fn new(setting: i32) -> Self {
        Self { live: setting & 1 != 0, standby: setting & 2 != 0 }
    }
}

/// The setting `epg_scan`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Set {
    /// The bouquet that is open.
    Current,
    /// All favourites for TV.
    Favourites,
    /// The bouquets marked for it.
    Marked,
}

impl Set {
    /// None is no scan.
    pub fn new(setting: i32) -> Option<Self> {
        match setting {
            1 => Some(Self::Current),
            2 => Some(Self::Favourites),
            3 => Some(Self::Marked),
            _ => None,
        }
    }
}

/// What the box is doing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Situation {
    pub standby: bool,
    /// The channel on TV needs no tuner.
    pub web_channel: bool,
    /// How many are enabled.
    pub tuners: usize,
    pub recording: bool,
    pub streaming: bool,
}

/// The bouquet that is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Open {
    /// The kind of list, by any number, and the place of the bouquet in it.
    pub list: u32,
    pub bouquet: usize,
    /// The list is that of the favourites.
    pub favourites: bool,
    pub marked: bool,
}

pub trait Bouquets {
    fn open(&self) -> Option<Open>;
    /// The channels of the open bouquet, of all favourites for TV, or of all marked bouquets for TV.
    fn channels(&self, set: Set) -> Vec<(ChannelId, TransponderId)>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Tune to this channel, read its guide, then call `complete`, or `failed` if there is no signal.
    Tune(ChannelId),
    /// Something else needs the tuners; ask again when it is over.
    Busy,
    /// All is read or must not be: start the time to `rescan`. In standby the live channel is to be the one before
    /// again, the tuner sleeps, and the guide is saved if the settings say so.
    Done,
}

#[derive(Clone, Debug)]
pub struct Scan {
    set: Option<Set>,
    when: When,
    /// One channel for each transponder that is to be read.
    waiting: BTreeMap<TransponderId, ChannelId>,
    read: HashSet<TransponderId>,
    open: Option<(u32, usize)>,
    /// The channels of the whole set were added.
    all_added: bool,
}

impl Scan {
    pub fn new(set: Option<Set>, when: When) -> Self {
        Self { set, when, waiting: BTreeMap::new(), read: HashSet::new(), open: None, all_added: false }
    }

    /// Changed settings; another set begins anew, but what was read stays read.
    pub fn configure(&mut self, set: Option<Set>, when: When) {
        self.when = when;
        if self.set != set {
            let read = std::mem::take(&mut self.read);
            *self = Self { read, ..Self::new(set, when) };
        }
    }

    pub fn is_allowed(&self, now: &Situation) -> bool {
        let wanted = if now.standby { self.when.standby } else { self.when.live };
        self.set.is_some() && wanted && (now.standby || now.web_channel || now.tuners > 1)
    }

    /// How many transponders are to be read.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// To be called at the start and after each change of the channel.
    pub fn update(&mut self, bouquets: &dyn Bouquets) {
        let (Some(set), Some(open)) = (self.set, bouquets.open()) else { return };
        let place = Some((open.list, open.bouquet));
        let elsewhere = self.open != place;
        match set {
            Set::Marked if elsewhere && open.marked => {
                self.open = place;
                self.add(bouquets.channels(Set::Current));
            }
            Set::Marked => self.add_all(bouquets),
            Set::Favourites if !open.favourites => self.add_all(bouquets),
            Set::Current | Set::Favourites => {
                if elsewhere {
                    self.open = place;
                    self.all_added = false;
                    self.waiting.clear();
                    self.add(bouquets.channels(Set::Current));
                }
            }
        }
    }

    fn add(&mut self, channels: Vec<(ChannelId, TransponderId)>) {
        for (channel, transponder) in channels {
            if !channel.is_web() && !self.read.contains(&transponder) {
                self.waiting.entry(transponder).or_insert(channel);
            }
        }
    }

    fn add_all(&mut self, bouquets: &dyn Bouquets) {
        if let Some(set @ (Set::Favourites | Set::Marked)) = self.set
            && !self.all_added
        {
            self.all_added = true;
            self.add(bouquets.channels(set));
        }
    }

    /// `can_tune` says whether a tuner is free for a channel, other than those of the live picture and the picture in
    /// picture unless in standby.
    pub fn next(&mut self, now: &Situation, bouquets: &dyn Bouquets, can_tune: impl Fn(ChannelId) -> bool) -> Step {
        if now.recording || now.streaming {
            return Step::Busy;
        }
        if !self.is_allowed(now) {
            return Step::Done;
        }
        let find = |scan: &Self| scan.waiting.values().copied().find(|&channel| can_tune(channel));
        let mut found = find(self);
        if found.is_none() {
            self.add_all(bouquets);
            found = find(self);
        }
        found.map_or(Step::Done, Step::Tune)
    }

    /// The guide of a transponder was read to its end, for the scan or for the channel on TV.
    pub fn complete(&mut self, transponder: TransponderId) {
        self.read.insert(transponder);
        self.waiting.remove(&transponder);
    }

    /// There is no signal; the next scan tries again.
    pub fn failed(&mut self, transponder: TransponderId) {
        self.waiting.remove(&transponder);
    }

    /// The time set for it has come: all is to be read again.
    pub fn rescan(&mut self) {
        *self = Self::new(self.set, self.when);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIVE: Situation =
        Situation { standby: false, web_channel: false, tuners: 2, recording: false, streaming: false };
    const STANDBY: Situation = Situation { standby: true, tuners: 1, ..LIVE };
    const BOTH: When = When { live: true, standby: true };

    fn channel(service: u16, transponder: u16) -> (ChannelId, TransponderId) {
        (ChannelId::new(service, 1, transponder, 0, 0), TransponderId::new(0, 0, 1, transponder))
    }

    struct Lists {
        open: Open,
        current: Vec<(ChannelId, TransponderId)>,
        all: Vec<(ChannelId, TransponderId)>,
    }

    impl Bouquets for Lists {
        fn open(&self) -> Option<Open> {
            Some(self.open)
        }

        fn channels(&self, set: Set) -> Vec<(ChannelId, TransponderId)> {
            if set == Set::Current { self.current.clone() } else { self.all.clone() }
        }
    }

    fn lists() -> Lists {
        Lists {
            open: Open { list: 0, bouquet: 0, favourites: false, marked: false },
            current: vec![channel(1, 1), channel(2, 1), channel(3, 2)],
            all: vec![channel(4, 2), channel(5, 3)],
        }
    }

    /// Services in the order of the scan, all read to the end.
    fn run(scan: &mut Scan, lists: &Lists) -> Vec<u16> {
        let mut order = Vec::new();
        while let Step::Tune(id) = scan.next(&LIVE, lists, |_| true) {
            order.push(id.service_id());
            scan.complete(channel(0, id.stream_id()).1);
        }
        order
    }

    #[test]
    fn when_it_is_allowed() {
        let allowed = |mode, now: &Situation| Scan::new(Some(Set::Current), When::new(mode)).is_allowed(now);
        assert_eq!([0, 1, 2, 3].map(|mode| allowed(mode, &LIVE)), [false, true, false, true]);
        assert_eq!([0, 1, 2, 3].map(|mode| allowed(mode, &STANDBY)), [false, false, true, true]);
        let single = Situation { tuners: 1, ..LIVE };
        assert!(!allowed(1, &single) && allowed(1, &Situation { web_channel: true, ..single }));
        assert!(!Scan::new(Set::new(0), BOTH).is_allowed(&LIVE));
        for busy in [Situation { recording: true, ..LIVE }, Situation { streaming: true, ..STANDBY }] {
            let mut scan = Scan::new(Some(Set::Current), BOTH);
            assert_eq!(scan.next(&busy, &lists(), |_| true), Step::Busy);
        }
    }

    #[test]
    fn one_channel_for_each_transponder() {
        let mut scan = Scan::new(Some(Set::Current), BOTH);
        let mut lists = lists();
        lists.current.push((ChannelId(0xffff_ffff_0000_0001), channel(0, 9).1));
        scan.update(&lists);
        assert_eq!((scan.waiting(), run(&mut scan, &lists)), (2, vec![1, 3]));
        // not again before the time has come
        lists.open.bouquet = 1;
        lists.current.push(channel(6, 6));
        scan.update(&lists);
        assert_eq!(run(&mut scan, &lists), [6]);
        scan.rescan();
        scan.update(&lists);
        assert_eq!(run(&mut scan, &lists), [1, 3, 6]);
    }

    #[test]
    fn channels_of_the_sets() {
        let mut lists = lists();
        let mut order = |set, open: Open| {
            lists.open = open;
            let mut scan = Scan::new(Some(set), BOTH);
            scan.update(&lists);
            run(&mut scan, &lists)
        };
        let open = Open { list: 0, bouquet: 0, favourites: false, marked: false };
        assert_eq!(order(Set::Current, open), [1, 3]);
        assert_eq!(order(Set::Favourites, open), [4, 5]);
        // the open bouquet first
        assert_eq!(order(Set::Favourites, Open { favourites: true, ..open }), [1, 3, 5]);
        assert_eq!(order(Set::Marked, open), [4, 5]);
        assert_eq!(order(Set::Marked, Open { marked: true, ..open }), [1, 3, 5]);
    }

    #[test]
    fn another_bouquet() {
        let mut lists = lists();
        let mut scan = Scan::new(Some(Set::Current), BOTH);
        scan.update(&lists);
        lists.open.bouquet = 1;
        lists.current = vec![channel(7, 7)];
        scan.update(&lists);
        assert_eq!(run(&mut scan, &lists), [7]);
        scan.configure(Some(Set::Favourites), BOTH);
        scan.update(&lists);
        assert_eq!(run(&mut scan, &lists), [4, 5]);
    }

    #[test]
    fn transponders_out_of_reach() {
        let lists = lists();
        let mut scan = Scan::new(Some(Set::Current), BOTH);
        scan.update(&lists);
        // it stays for a time when a tuner is free
        assert_eq!(scan.next(&LIVE, &lists, |id| id.stream_id() != 1), Step::Tune(channel(3, 2).0));
        scan.failed(channel(3, 2).1);
        assert_eq!(scan.next(&LIVE, &lists, |id| id.stream_id() != 1), Step::Done);
        assert_eq!(scan.next(&STANDBY, &lists, |_| true), Step::Tune(channel(1, 1).0));
        // without a signal it is not read, so that the next bouquet may bring it again
        scan.configure(Some(Set::Marked), BOTH);
        scan.update(&lists);
        assert_eq!(run(&mut scan, &lists), [4, 5]);
    }
}
