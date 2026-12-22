use crate::file::{self, Loaded};
use crate::timer::{Action, Event, NewTimer, State, Target, Timer, Tracks, moment};
use crate::world::Programme;
use crate::{Repeat, World};
use nn_config::KeyValues;
use std::path::Path;

/// The clock may be set, so nobody sleeps longer than this.
const LONGEST_WAIT: i64 = 60;
/// After a recording the box was woken for: nothing else due within this, and it goes off again.
const QUIET: i64 = 600;
const ANNOUNCE_SHUTDOWN: i64 = 120;
const SHUTDOWN: i64 = 180;
/// The box starts this long before the first timer is announced.
const TIME_TO_START: i64 = 180;

/// All timers of the box. After every call that changes something, `tick` is due.
#[derive(Debug)]
pub struct Timers {
    pub(crate) timers: Vec<Timer>,
    /// The timers of the file, until the clock tells which of them are over.
    waiting: Option<Vec<Timer>>,
    pub(crate) rest: KeyValues,
    pub(crate) lead: i64,
    pub(crate) lag: i64,
    last_id: u32,
    changed: bool,
    events: Vec<Event>,
    /// A recording ended since the last pass.
    stopped: bool,
    woken: bool,
    planned_shutdown: Option<u32>,
    /// Recordings take the times of the programme that runs in their middle, when they are announced and started.
    pub adjust_to_guide: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Answer {
    /// To be done in this order.
    pub events: Vec<Event>,
    /// When to call again at the latest; None: when something changes or the clock becomes valid.
    pub next: Option<i64>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    /// There is one that does the same.
    Double,
    Overlaps(Vec<u32>),
    /// A zap to nowhere.
    NoChannel,
}

/// New times for a timer, margins included.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    pub announce: i64,
    pub alarm: i64,
    pub stop: i64,
    pub repeat: Repeat,
    pub count: u32,
    /// None leaves it.
    pub dir: Option<String>,
}

/// When the box has to start.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Wake {
    /// In whole minutes. Not after now when the timer is that close.
    pub at: i64,
    /// Nobody is watching then: to be kept in the settings for the next start.
    pub for_recording: bool,
}

/// What a pass needs besides the timer.
struct Pass<'a, W> {
    now: i64,
    lead: i64,
    lag: i64,
    adjust: bool,
    world: &'a W,
}

impl Timers {
    /// Without a file it is the first start.
    pub fn new(file: Option<KeyValues>) -> Self {
        let changed = file.is_none();
        let Loaded { lead, lag, timers, rest } = file::read(&file.unwrap_or_default());
        Self {
            timers: Vec::new(),
            waiting: Some(timers),
            rest,
            lead,
            lag,
            last_id: 0,
            changed,
            events: Vec::new(),
            stopped: false,
            woken: false,
            planned_shutdown: None,
            adjust_to_guide: false,
        }
    }

    pub fn load(path: &Path) -> std::io::Result<Self> {
        KeyValues::load(path).map(Self::new)
    }

    /// Writes the file if anything changed. Before the clock is valid the timers are in the file only, and it stays.
    pub fn save(&mut self, path: &Path) -> std::io::Result<()> {
        if self.changed && self.is_ready() {
            file::write(self).save(path)?;
            self.changed = false;
        }
        Ok(())
    }

    pub fn changed(&self) -> bool {
        self.changed
    }

    /// The clock was valid once, so the timers of the file are here.
    pub fn is_ready(&self) -> bool {
        self.waiting.is_none()
    }

    pub fn list(&self) -> &[Timer] {
        &self.timers
    }

    pub fn get(&self, id: u32) -> Option<&Timer> {
        self.timers.iter().find(|timer| timer.id == id)
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Timer> {
        self.timers.iter_mut().find(|timer| timer.id == id)
    }

    /// Seconds before and after a recording.
    pub fn margins(&self) -> (i64, i64) {
        (self.lead, self.lag)
    }

    /// For timers to come, those there are keep their times.
    pub fn set_margins(&mut self, lead: i64, lag: i64) {
        (self.lead, self.lag) = (moment(lead), moment(lag));
        self.changed = true;
    }

    /// Finds the programmes that were not in the guide yet, before a list is shown.
    pub fn look_up(&mut self, world: &impl World) {
        let (lead, lag) = self.margins();
        for timer in &mut self.timers {
            timer.look_up_missing(lead, lag, world);
        }
    }

    /// Without `force` one that overlaps another is refused.
    pub fn add(&mut self, new: NewTimer, force: bool, world: &impl World) -> Result<u32, Refused> {
        let mut new = new;
        if matches!(&new.action, Action::Zap(target) if target.channel.0 == 0) {
            return Err(Refused::NoChannel);
        }
        new.action.cut_texts();
        new.action.cut_title();
        let (alarm, stop) = (new.alarm, new.stop);
        if let Action::Record(target) = &new.action
            && target.margins
        {
            // 0 is no announcement and stays that
            new.announce -= if new.announce > 0 { self.lead } else { 0 };
            new.alarm -= self.lead;
            new.stop += self.lag;
        }
        let mut timer = Timer::new(0, new);
        if self.is_double(&timer) {
            return Err(Refused::Double);
        }
        if !force {
            let others: Vec<u32> = self.overlapping(alarm, stop).iter().map(|timer| timer.id).collect();
            if !others.is_empty() {
                return Err(Refused::Overlaps(others));
            }
        }
        timer.name(self.lead, self.lag, world);
        Ok(self.insert(timer))
    }

    /// The timer of a recording that runs already; it only ends it.
    pub fn add_running(&mut self, target: Target, now: i64, stop: i64, world: &impl World) -> u32 {
        let new = NewTimer { stop, ..NewTimer::once(0, now, Action::Record(target)) };
        let mut timer = Timer::new(0, new);
        timer.state = State::Running;
        timer.name(self.lead, self.lag, world);
        self.insert(timer)
    }

    fn insert(&mut self, mut timer: Timer) -> u32 {
        self.last_id += 1;
        timer.id = self.last_id;
        self.timers.push(timer);
        self.changed = true;
        self.last_id
    }

    /// One that runs is stopped first.
    pub fn remove(&mut self, id: u32) -> bool {
        self.send_stop(id);
        let before = self.timers.len();
        self.timers.retain(|timer| timer.id != id);
        self.changed |= self.timers.len() < before;
        self.timers.len() < before
    }

    /// Ends this time only, a repeating timer comes again.
    pub fn stop(&mut self, id: u32) -> bool {
        self.send_stop(id);
        let Some(timer) = self.get_mut(id) else { return false };
        timer.state = State::Finished;
        self.changed = true;
        true
    }

    fn send_stop(&mut self, id: u32) {
        let running = self.timers.iter().find(|t| t.id == id && t.state == State::Running && t.stop > 0);
        if let Some(event) = running.and_then(Timer::stop_event) {
            self.events.push(event);
            self.stopped = true;
        }
    }

    pub fn change(&mut self, id: u32, change: Change, world: &impl World) -> bool {
        let (lead, lag) = self.margins();
        let Some(timer) = self.get_mut(id) else { return false };
        let new = NewTimer {
            announce: change.announce,
            alarm: change.alarm,
            stop: change.stop,
            repeat: change.repeat,
            count: change.count,
            action: timer.action.clone(),
        };
        let state = if timer.state == State::Announced { State::Scheduled } else { timer.state };
        *timer =
            Timer { state, previous: timer.previous, extra: std::mem::take(&mut timer.extra), ..Timer::new(id, new) };
        if let Some(target) = timer.target_mut() {
            (target.epg_id, target.epg_start) = (0, 0);
            target.dir = change.dir.unwrap_or(std::mem::take(&mut target.dir));
        }
        timer.action.cut_texts();
        timer.look_up_missing(lead, lag, world);
        self.changed = true;
        true
    }

    pub fn set_tracks(&mut self, id: u32, tracks: Tracks) -> bool {
        let Some(target) = self.get_mut(id).and_then(Timer::target_mut) else { return false };
        target.tracks = tracks;
        self.changed = true;
        true
    }

    /// Moves the end of a recording, also of one that runs.
    pub fn set_stop(&mut self, id: u32, stop: i64) -> bool {
        let Some(timer) = self.get_mut(id).filter(|timer| timer.stop > 0 && stop > 0) else { return false };
        timer.stop = moment(stop);
        self.changed = true;
        true
    }

    /// Moves a timer by differences; it starts anew.
    pub fn shift(&mut self, id: u32, announce: i64, alarm: i64, stop: i64) -> bool {
        let Some(timer) = self.get_mut(id) else { return false };
        for (at, by) in [(&mut timer.announce, announce), (&mut timer.alarm, alarm), (&mut timer.stop, stop)] {
            if *at > 0 {
                *at = moment(at.saturating_add(by));
            }
        }
        timer.state = State::Scheduled;
        self.changed = true;
        true
    }

    /// There is only one sleep timer: a second one moves it.
    pub fn set_sleep(&mut self, announce: i64, alarm: i64, world: &impl World) -> u32 {
        if let Some(id) = self.sleep_timer().map(|timer| timer.id) {
            self.change(id, Change { announce, alarm, ..Change::default() }, world);
            return id;
        }
        self.insert(Timer::new(0, NewTimer::once(announce, alarm, Action::Sleep)))
    }

    pub fn sleep_timer(&self) -> Option<&Timer> {
        self.timers.iter().find(|timer| timer.action == Action::Sleep)
    }

    /// The minutes until the sleep timer, as they are shown.
    pub fn sleep_minutes(&self, now: i64) -> Option<i64> {
        self.sleep_timer().map(|timer| ((timer.alarm + 1 - now) / 60 + 1).max(1))
    }

    /// Whether a recording runs or is still to come, for a box that must not go off then.
    pub fn is_recording_ahead(&self, now: i64) -> bool {
        self.timers.iter().any(|t| t.recording().is_some() && t.state <= State::Running && t.stop > now)
    }

    /// The box was woken for a recording and goes off again after it.
    pub fn set_woken(&mut self) {
        self.woken = true;
    }

    /// Somebody is there: the first key was pressed.
    pub fn stay_on(&mut self) {
        self.woken = false;
        if let Some(id) = self.planned_shutdown.take() {
            self.remove(id);
        }
    }

    /// When the box has to start again; to be asked at the very end, after a last `tick`. The clock may never have
    /// been valid, then all timers of the file count.
    pub fn wake(&mut self) -> Option<Wake> {
        self.enter(0);
        let wakes = |t: &&Timer| {
            let kind = matches!(t.action, Action::Record(_) | Action::Zap(_) | Action::Standby(true));
            kind && t.state < State::Running && t.first_moment() > 0
        };
        let first = self.timers.iter().filter(wakes).min_by_key(|t| t.first_moment())?;
        let at = (first.first_moment() - TIME_TO_START).max(0) / 60 * 60;
        Some(Wake { at, for_recording: !matches!(first.action, Action::Zap(_)) })
    }

    /// Takes over the timers of the file.
    fn enter(&mut self, now: i64) {
        for mut timer in self.waiting.take().unwrap_or_default() {
            if timer.is_kept(now) {
                self.insert(timer);
            } else {
                self.changed = true;
            }
        }
    }

    /// One pass: what is due at `now`, None while the clock is not valid.
    pub fn tick(&mut self, now: Option<i64>, world: &impl World) -> Answer {
        let Some(now) = now else { return Answer { events: std::mem::take(&mut self.events), next: None } };
        self.enter(now);
        let moments = self.moments(world);

        // the ends first, so that one that is handed over finds the tuner free
        for (timer, own) in self.timers.iter_mut().zip(&moments) {
            if timer.state == State::Running && timer.stop > 0 && own.stop <= now {
                self.stopped = true;
                self.changed = true;
                self.events.extend(timer.stop_event());
                timer.set_state(State::Finished);
            }
        }
        let pass = Pass { now, lead: self.lead, lag: self.lag, adjust: self.adjust_to_guide, world };
        for (timer, own) in self.timers.iter_mut().zip(&moments) {
            let mut alarm = own.alarm;
            if timer.state == State::Scheduled && timer.announce > 0 && own.announce <= now {
                self.changed = true;
                timer.set_state(State::Announced);
                let before = timer.alarm;
                self.events.extend(timer.announce(&pass));
                if timer.alarm != before {
                    alarm = timer.alarm;
                }
            }
            if timer.state <= State::Announced && timer.alarm > 0 && alarm <= now {
                self.changed = true;
                timer.set_state(State::Running);
                self.events.extend(timer.fire(&pass));
                if timer.stop == 0 {
                    timer.set_state(State::Finished);
                }
            }
            if timer.state == State::Running && timer.stop > 0 && timer.stop <= now {
                self.stopped = true;
                self.events.extend(timer.stop_event());
                timer.set_state(State::Finished);
            }
            if timer.state == State::Finished {
                timer.finish(&pass);
                self.changed = true;
            }
        }
        self.timers.retain(|timer| timer.state != State::Terminated);
        self.plan_shutdown(now);
        Answer { events: std::mem::take(&mut self.events), next: self.next(now, world) }
    }

    fn plan_shutdown(&mut self, now: i64) {
        if !std::mem::take(&mut self.stopped) || !self.woken {
            return;
        }
        let soon = |t: &Timer| t.target().is_some() && (t.state == State::Running || t.first_moment() - now <= QUIET);
        if !self.timers.iter().any(soon) {
            let new = NewTimer::once(now + ANNOUNCE_SHUTDOWN, now + SHUTDOWN, Action::Shutdown);
            self.planned_shutdown = Some(self.insert(Timer::new(0, new)));
            self.woken = false;
        }
    }

    fn next(&self, now: i64, world: &impl World) -> Option<i64> {
        let moments = self.moments(world);
        let due = self.timers.iter().zip(&moments).filter_map(|(timer, own)| {
            let announce = (timer.state == State::Scheduled && timer.announce > 0).then_some(own.announce);
            let alarm = (timer.state <= State::Announced && timer.alarm > 0).then_some(own.alarm);
            let stop = (timer.state == State::Running && timer.stop > 0).then_some(own.stop);
            announce.into_iter().chain(alarm).chain(stop).min()
        });
        let due = due.min().unwrap_or(i64::MAX);
        (!self.timers.is_empty()).then(|| due.clamp(now + 1, now + LONGEST_WAIT))
    }
}

impl Timer {
    /// Whether a timer of the file still has something to do.
    fn is_kept(&mut self, now: i64) -> bool {
        let mut over = self.alarm < now && self.stop <= now;
        if self.state == State::Running {
            // a recording ends with the program. A planned one goes on, one that was started by hand does not
            let goes_on = self.announce > 0 && self.stop > now && self.repeat == Repeat::Once;
            over |= self.recording().is_some() && !goes_on;
            self.state = State::Scheduled;
        }
        if over {
            // a repeating one moves to its next date
            self.state = State::Finished;
        }
        !over || self.repeat != Repeat::Once
    }

    /// From where to where the programme goes, without the margins; a zap has no end.
    fn programme(&self, lead: i64, lag: i64) -> (i64, Option<i64>) {
        match self.recording() {
            Some(target) if target.margins => (self.alarm + lead, Some(self.stop - lag)),
            Some(_) => (self.alarm, Some(self.stop)),
            None => (self.alarm, None),
        }
    }

    fn look_up(&mut self, lead: i64, lag: i64, world: &impl World) {
        let (from, to) = self.programme(lead, lag);
        if let Some(target) = self.target_mut() {
            target.look_up(from, to, world);
        }
    }

    fn look_up_missing(&mut self, lead: i64, lag: i64, world: &impl World) {
        if self.target().is_some_and(|target| target.epg_id == 0) {
            self.look_up(lead, lag, world);
        }
    }

    /// The title of the programme a new timer is made for.
    fn name(&mut self, lead: i64, lag: i64, world: &impl World) {
        let Some(target) = self.target_mut().filter(|target| target.epg_id != 0 && target.title.is_empty()) else {
            return self.look_up_missing(lead, lag, world);
        };
        let guide = world.programmes(target.channel);
        let same_id = || guide.iter().filter(|p| p.id == target.epg_id);
        let found = same_id().find(|p| p.start == target.epg_start).or_else(|| same_id().next());
        target.title = found.map(|p| p.title.clone()).unwrap_or_default();
    }

    fn stop_event(&self) -> Option<Event> {
        self.recording().map(|target| Event::RecordingStop { id: self.id, channel: target.channel })
    }

    fn announce(&mut self, pass: &Pass<impl World>) -> Option<Event> {
        if self.adjust(pass) && self.announce > pass.now {
            self.state = State::Scheduled;
            return None;
        }
        self.look_up_missing(pass.lead, pass.lag, pass.world);
        match &self.action {
            Action::Shutdown => Some(Event::ShutdownAnnounced),
            Action::Sleep => Some(Event::SleepAnnounced),
            Action::Zap(target) => Some(Event::ZapAnnounced { id: self.id, target: target.clone() }),
            Action::Record(target) => Some(Event::RecordingAnnounced { id: self.id, target: target.clone() }),
            Action::Standby(_) | Action::Remind(_) | Action::Plugin(_) => None,
        }
    }

    fn fire(&mut self, pass: &Pass<impl World>) -> Option<Event> {
        if self.adjust(pass) && self.alarm > pass.now {
            self.state = if self.announce > pass.now { State::Scheduled } else { State::Announced };
            return None;
        }
        if self.recording().is_some() {
            self.look_up(pass.lead, pass.lag, pass.world);
        }
        Some(match &self.action {
            Action::Shutdown => Event::Shutdown,
            Action::Sleep => Event::Sleep,
            Action::Standby(on) => Event::Standby(*on),
            Action::Zap(target) => Event::Zap { id: self.id, target: target.clone() },
            Action::Record(target) => Event::RecordingStart { id: self.id, stop: self.stop, target: target.clone() },
            // a line break cannot be typed on the box
            Action::Remind(text) => Event::Remind(text.replace('/', "\n")),
            Action::Plugin(name) => Event::Plugin(name.clone()),
        })
    }

    /// Takes the times of the programme that runs in the middle of the recording. Whether that changed anything.
    fn adjust(&mut self, pass: &Pass<impl World>) -> bool {
        let Some(target) = self.recording().filter(|target| pass.adjust && target.adjust && self.stop > 0) else {
            return false;
        };
        let (lead, lag) = if target.margins { (pass.lead, pass.lag) } else { (0, 0) };
        let middle = (self.alarm + lead + self.stop - lag) / 2;
        let guide = pass.world.programmes(target.channel);
        let runs = |p: &&Programme| p.start <= middle && p.stop >= middle;
        let Some(found) = guide.iter().find(runs) else { return false };
        let (alarm, stop) = (moment(found.start - lead), moment(found.stop + lag));
        if (alarm, stop) == (self.alarm, self.stop) {
            return false;
        }
        if self.announce > 0 {
            self.announce = moment(self.announce + alarm - self.alarm);
        }
        (self.alarm, self.stop) = (alarm, stop);
        true
    }

    /// Moves a repeating timer to its next date, the others are over.
    fn finish(&mut self, pass: &Pass<impl World>) {
        if self.repeat == Repeat::Once || self.count == 1 {
            return self.set_state(State::Terminated);
        }
        while self.alarm <= pass.now {
            let next = self.repeat.next(self.alarm, pass.world).filter(|&next| next > self.alarm);
            let Some(next) = next else { return self.set_state(State::Terminated) };
            for at in [&mut self.announce, &mut self.stop] {
                if *at > 0 {
                    *at += next - self.alarm;
                }
            }
            self.alarm = next;
        }
        self.state = State::Scheduled;
        self.count = self.count.saturating_sub(1);
        if let Some(target) = self.target_mut() {
            (target.epg_id, target.epg_start) = (0, 0);
            if !target.title_given {
                target.title.clear();
            }
        }
        self.look_up_missing(pass.lead, pass.lag, pass.world);
    }
}

#[cfg(test)]
mod tests;
