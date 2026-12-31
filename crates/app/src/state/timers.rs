//! Timers, and the recordings they and the viewer start.

use super::live::{Programmes, time_of_day};
use super::quick::Order;
use super::shift::{Tape, is_shift};
use super::{Content, Effect, State};
use crate::recorder::News;
use crate::tuner::{Failure, Reach};
use nn_config::{Settings, table};
use nn_dvb::ChannelId;
use nn_dvb::allocate::Refusal;
use nn_dvb::psi::Pmt;
use nn_epg::Entry;
use nn_record::timeshift::Rules;
use nn_record::{Job, Kind, MAX_RECORDINGS, Options, Warning};
use nn_timer::{Action, Event, NewTimer, Programme, Repeat, SeriesRules, Target, Timer, Timers};
use nn_ui::{Answer as Choice, Colour, MenuItem, Shortcut};
use std::collections::HashMap;
use std::path::Path;

const SERIES: &str = "series-timers.json";

/// What the timers ask about.
pub(super) struct World<'a> {
    pub(super) programmes: &'a Programmes,
    pub(super) reach: &'a Reach,
}

impl nn_timer::World for World<'_> {
    fn offset(&self, at: i64) -> i64 {
        nn_hal::zone_offset(at)
    }

    fn programmes(&self, channel: ChannelId) -> Vec<Programme> {
        self.programmes.list(channel).iter().map(programme).collect()
    }

    fn fit(&self, channels: &[ChannelId]) -> bool {
        self.reach.fit(channels)
    }

    fn tuners(&self) -> usize {
        self.reach.count()
    }
}

fn programme(entry: &Entry) -> Programme {
    let (title, info1) = (entry.title.clone(), entry.text.clone());
    Programme { id: entry.id.0, start: entry.start, stop: entry.end(), title, info1, info2: String::new() }
}

/// Why a timer was not taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoTimer {
    NoClock,
    Conflict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    /// No tuner was free; it goes on when another recording ends.
    Waiting,
    Tuning,
    Running,
}

struct Taken {
    /// Of the timer; each recording has one.
    id: u32,
    target: Target,
    stage: Stage,
    /// Its file.
    tape: Option<Tape>,
    /// When to look for it in the media libraries again.
    look_at: Option<i64>,
}

/// Looks for what the timers wait for in the media libraries, one at a time.
#[derive(Default)]
struct Search {
    /// The programmes and when each was looked for.
    done: HashMap<(ChannelId, i64), i64>,
    next: i64,
}

impl Search {
    /// Seconds from one programme to the next.
    const PAUSE: i64 = 10;
    /// Until new timers are looked at.
    const IDLE: i64 = 60;
    const DAY: i64 = 86400;
}

pub struct Schedule {
    pub(super) timers: Timers,
    pub(super) rules: SeriesRules,
    pub(super) reach: Reach,
    options: Options,
    /// The setting record_hours.
    hours: i64,
    /// A recording started by hand ends with its programme.
    with_programme: bool,
    /// How many seconds before the programme a zap timer zaps.
    zap_before: i64,
    recordings: Vec<Taken>,
    search: Search,
    /// When the timers have to be looked at again.
    next: Option<i64>,
    /// They have changed since the last look.
    pub(super) stale: bool,
}

impl Schedule {
    pub fn new(settings: &Settings, config: &Path, reach: Reach) -> std::io::Result<Self> {
        let mut timers = Timers::load(&config.join("timerd.conf"))?;
        timers.adjust_to_guide = config.join(".adjust").exists();
        Ok(Self {
            timers,
            rules: SeriesRules::load(&config.join(SERIES))?,
            reach,
            options: Options::from_settings(settings),
            hours: settings.get(table::RECORD_HOURS),
            with_programme: settings.get(table::RECORDING_EPG_FOR_END) != 0,
            zap_before: settings.get(table::ZAPTO_PRE_TIME) * 60,
            recordings: Vec::new(),
            search: Search::default(),
            next: None,
            stale: true,
        })
    }

    /// Other channel lists.
    pub(super) fn set_reach(&mut self, reach: Reach) {
        self.reach = reach;
        self.stale = true;
    }

    fn take(&mut self, settings: &Settings) {
        self.options = Options::from_settings(settings);
        self.hours = settings.get(table::RECORD_HOURS);
        self.with_programme = settings.get(table::RECORDING_EPG_FOR_END) != 0;
        self.zap_before = settings.get(table::ZAPTO_PRE_TIME) * 60;
    }

    pub(super) fn timer(&self, id: u32) -> Option<&Timer> {
        self.timers.get(id)
    }

    /// The channels that have a tuner for a recording, or wait for it.
    pub(super) fn recorded_now(&self) -> Vec<ChannelId> {
        let busy = self.recordings.iter().filter(|taken| taken.stage != Stage::Waiting);
        busy.map(|taken| taken.target.channel).collect()
    }

    pub(super) fn tape_of(&self, channel: ChannelId) -> Option<&Tape> {
        self.recordings.iter().filter(|taken| taken.target.channel == channel).find_map(|taken| taken.tape.as_ref())
    }

    pub(super) fn recordings_of(&self, channel: ChannelId) -> Vec<u32> {
        self.recordings.iter().filter(|taken| taken.target.channel == channel).map(|taken| taken.id).collect()
    }

    pub(super) fn fit(&self, channels: &[ChannelId]) -> bool {
        self.reach.fit(channels)
    }

    pub(super) fn is_recording_ahead(&self, now: i64) -> bool {
        self.timers.is_recording_ahead(now)
    }

    pub(super) fn sleep_minutes(&self, now: i64) -> Option<i64> {
        self.timers.sleep_minutes(now)
    }

    pub(super) fn stay_on(&mut self) {
        self.timers.stay_on();
    }

    pub(super) fn reach(&self) -> &Reach {
        &self.reach
    }

    fn taken(&mut self, id: u32) -> Option<&mut Taken> {
        self.recordings.iter_mut().find(|taken| taken.id == id)
    }
}

impl State {
    pub fn set_schedule(&mut self, schedule: Schedule) {
        self.schedule = Some(schedule);
        self.shift.set_rules(Rules::from(&self.settings));
    }

    /// The tuners are set up in another way.
    pub fn set_reach(&mut self, reach: Reach) {
        if let Some(schedule) = &mut self.schedule {
            schedule.set_reach(reach);
        }
    }

    /// Seconds before and after a recording.
    pub fn margins(&self) -> (i64, i64) {
        self.schedule.as_ref().map_or((0, 0), |schedule| schedule.timers.margins())
    }

    /// For recordings from now on.
    pub(super) fn take_recording_options(&mut self) {
        if let Some(schedule) = &mut self.schedule {
            schedule.take(&self.settings);
            self.shift.set_rules(Rules::from(&self.settings));
        }
    }

    pub fn save_timers(&mut self, config: &Path) -> std::io::Result<()> {
        let Some(schedule) = &mut self.schedule else { return Ok(()) };
        schedule.timers.save(&config.join("timerd.conf"))?;
        schedule.rules.save(&config.join(SERIES))
    }

    /// The box was woken for a recording and goes off again after it.
    pub fn set_woken(&mut self) {
        if let Some(schedule) = &mut self.schedule {
            schedule.timers.set_woken();
        }
    }

    /// When the box has to start again; to be asked at the very end.
    pub fn next_start(&mut self) -> Option<nn_timer::Wake> {
        self.schedule.as_mut()?.timers.wake()
    }

    /// When a timer is due, in seconds since 1970.
    pub fn next_timer(&self) -> Option<i64> {
        let schedule = self.schedule.as_ref().filter(|_| self.moment.right)?;
        if schedule.stale {
            return Some(self.moment.now);
        }
        schedule.next.into_iter().chain(schedule.rules.next()).min()
    }

    /// Changes the timers, which are looked at right after.
    pub(super) fn with_timers<R>(&mut self, change: impl FnOnce(&mut Timers, &World) -> R) -> Option<R> {
        let schedule = self.schedule.as_mut()?;
        schedule.stale = true;
        let world = World { programmes: &self.programmes, reach: &schedule.reach };
        let answer = change(&mut schedule.timers, &world);
        schedule.rules.count(self.moment.now, &schedule.timers);
        Some(answer)
    }

    /// Does what is due.
    pub(super) fn run_timers(&mut self) -> Vec<Effect> {
        let now = self.moment.now;
        let mut effects = self.run_series();
        effects.extend(self.look_again());
        effects.extend(self.look_ahead());
        if self.next_timer().is_none_or(|at| at > now) {
            return effects;
        }
        let Some(answer) = self.with_timers(|timers, world| timers.tick(Some(now), world)) else { return effects };
        let mut changed = false;
        if let Some(schedule) = &mut self.schedule {
            (schedule.next, schedule.stale) = (answer.next, false);
            changed = schedule.timers.changed() || schedule.rules.changed();
        }
        if changed {
            effects.push(Effect::SaveTimers);
            self.timers_changed();
            effects.extend(self.refresh());
        }
        for event in answer.events {
            effects.extend(self.timer_event(event));
        }
        effects
    }

    fn timer_event(&mut self, event: Event) -> Vec<Effect> {
        match event {
            Event::RecordingStart { id, target, .. } => self.start_recording(id, target),
            Event::RecordingStop { id, .. } => self.stop_recording(id),
            Event::Zap { target, .. } => self.zap_to_channel(target.channel),
            Event::Remind(text) => self.tell(&text.replace('/', "\n")),
            Event::Plugin(name) => {
                let found = self.plugins.iter().find(|p| p.stem == name).filter(|_| !self.is_playing()).cloned();
                found.map(|found| Effect::StartPlugin(Box::new(found))).into_iter().collect()
            }
            Event::RecordingAnnounced { target, .. } => self.zap_to_announced(target.channel),
            Event::ZapAnnounced { .. } => self.wake(true),
            Event::ShutdownAnnounced | Event::Shutdown | Event::SleepAnnounced | Event::Sleep | Event::Standby(_) => {
                self.power_timer(&event)
            }
        }
    }

    /// Only if the viewer wants that and watches television.
    fn zap_to_announced(&mut self, channel: ChannelId) -> Vec<Effect> {
        let watches = !self.is_in_standby() && !self.is_playing() && !self.is_away() && self.current() != Some(channel);
        if watches && self.settings.get(table::RECORDING_ZAP_ON_ANNOUNCE) {
            return self.zap_to_channel(channel);
        }
        Vec::new()
    }

    /// Zaps to a channel that something else than the viewer has chosen.
    pub fn zap_to_channel(&mut self, channel: ChannelId) -> Vec<Effect> {
        self.place_of(channel).map(|at| self.zap_to(at)).unwrap_or_default()
    }

    // --- recordings ---

    pub(super) fn start_recording(&mut self, id: u32, target: Target) -> Vec<Effect> {
        let Some(schedule) = self.schedule.as_mut().filter(|s| s.recordings.iter().all(|taken| taken.id != id)) else {
            return Vec::new();
        };
        let busy = schedule.recordings.iter().filter(|taken| taken.stage != Stage::Waiting).count();
        let scans = self.scanning.as_ref().is_some_and(|scan| scan.is_search());
        let stage = if busy < MAX_RECORDINGS && !scans { Stage::Tuning } else { Stage::Waiting };
        let channel = target.channel;
        schedule.recordings.push(Taken { id, target, stage, tape: None, look_at: None });
        // it is more important than a search or a test
        let mut effects = self.end_scan(None);
        effects.extend((stage == Stage::Tuning).then_some(Effect::Record(id, channel)));
        effects.extend(self.look_beside_recording(id));
        effects
    }

    /// A tuner may be free now.
    pub(super) fn start_waiting(&mut self) -> Vec<Effect> {
        let Some(schedule) = &mut self.schedule else { return Vec::new() };
        let busy = schedule.recordings.iter().filter(|taken| taken.stage != Stage::Waiting).count();
        let waiting = schedule.recordings.iter_mut().filter(|taken| taken.stage == Stage::Waiting);
        let waiting = waiting.take(MAX_RECORDINGS.saturating_sub(busy));
        let begin = |taken: &mut Taken| {
            taken.stage = Stage::Tuning;
            Effect::Record(taken.id, taken.target.channel)
        };
        waiting.map(begin).collect()
    }

    /// The end comes as news, once all is on the drive.
    fn stop_recording(&mut self, id: u32) -> Vec<Effect> {
        let Some(schedule) = &mut self.schedule else { return Vec::new() };
        match schedule.taken(id).map(|taken| taken.stage) {
            Some(Stage::Waiting) => schedule.recordings.retain(|taken| taken.id != id),
            Some(_) => return vec![Effect::StopRecording(id)],
            None => {}
        }
        Vec::new()
    }

    /// The channel of a recording is there. None if nobody wants it any more.
    pub fn recording_job(&self, id: u32, pmt: Pmt) -> Option<(Job, Options)> {
        let schedule = self.schedule.as_ref()?;
        let shifted = self.shift.channel_of(id).map(|channel| self.running_target(channel).0);
        let recording = schedule.recordings.iter().find(|taken| taken.id == id).map(|taken| &taken.target);
        let target = shifted.as_ref().or(recording)?;
        let channel = self.lists.channel(target.channel)?;
        let list = self.programmes.list(target.channel);
        let entry = list.iter().find(|e| e.start == target.epg_start && target.epg_start != 0);
        let event = entry.and_then(|entry| Some((entry, self.programmes.event(entry)?)));
        let (title, start) = (target.title.clone(), target.epg_start);
        let mut programme = nn_record::Programme { title, start, ..Default::default() };
        if let Some((entry, event)) = event {
            let known = self.programme_of(entry, &event);
            programme =
                if target.title_given { nn_record::Programme { title: programme.title, ..known } } else { known };
        }
        let live = self.playing.as_ref().filter(|playing| playing.channel == target.channel);
        let mut options = schedule.options.clone();
        options.selection = options.selection.with_audio(target.tracks.0);
        let job = Job {
            kind: if shifted.is_some() { Kind::Timeshift } else { Kind::Recording },
            channel: target.channel,
            channel_name: channel.display_name().to_owned(),
            programme,
            selection: options.selection,
            live_track: live.and_then(|playing| playing.audio),
            track_names: pmt.audio.iter().map(|track| (track.pid, self.track_name(track))).collect(),
            pmt: Some(pmt),
            directory: (!target.dir.is_empty()).then(|| target.dir.clone().into()),
        };
        Some((job, options))
    }

    /// What the guide says about it, for the file beside a recording.
    pub(super) fn programme_of(&self, entry: &Entry, event: &nn_epg::Event) -> nn_record::Programme {
        let (subtitle, description) = self.programmes.texts(event);
        nn_record::Programme {
            event: entry.id.0,
            start: entry.start,
            title: entry.title.clone(),
            subtitle,
            description,
            genre: event.content.into(),
            age: event.age().into(),
            minutes: event.duration / 60,
            year: 0,
        }
    }

    /// No tuner for a recording. It waits if one may become free.
    pub fn recording_refused(&mut self, id: u32, why: &Failure) -> Vec<Effect> {
        if is_shift(id) {
            return self.shift_news(News::Failed(id, why.to_string()));
        }
        let waits = matches!(why, Failure::Refused(Refusal::Busy));
        match self.schedule.as_mut().and_then(|s| s.taken(id)).filter(|_| waits) {
            Some(taken) => {
                taken.stage = Stage::Waiting;
                Vec::new()
            }
            None => self.recording_news(News::Failed(id, why.to_string())),
        }
    }

    pub fn recording_news(&mut self, news: News) -> Vec<Effect> {
        match news {
            News::Started(id, _) | News::Moved(id, _) | News::Ended(id) | News::Failed(id, _) if is_shift(id) => {
                self.shift_news(news)
            }
            News::Broke(_) => self.shift_news(news),
            News::Kept(_, id, kept) => self.shift_kept(id, kept),
            News::Started(id, path) => {
                let tape = Tape::new(path, self.moment.now);
                self.recording_runs(id, Some(tape))
            }
            News::Moved(id, path) => {
                let tape = Tape::new(path, self.moment.now);
                if let Some(taken) = self.schedule.as_mut().and_then(|s| s.taken(id)) {
                    taken.tape = Some(tape);
                }
                Vec::new()
            }
            News::Ended(id) => self.recording_over(id),
            News::Failed(id, why) => {
                println!("[record] {id}: {why}");
                let text = format!("{}\n{why}", self.text("recording.failed"));
                let mut effects = self.recording_over(id);
                effects.extend(self.tell(&text));
                effects
            }
            News::Scrambled(id) => {
                let taken = self.schedule.as_mut().and_then(|s| s.taken(id));
                let title = taken.map_or(String::new(), |taken| taken.target.title.clone());
                self.tell(&format!("{}\n{title}", self.text("recording.scrambled")))
            }
            News::Warning(warning) => {
                let text = match warning {
                    Warning::Overflow => "streaming.overflow",
                    Warning::Slow => "streaming.slow",
                };
                self.tell_of(text)
            }
        }
    }

    pub(super) fn recording_runs(&mut self, id: u32, tape: Option<Tape>) -> Vec<Effect> {
        let taken = self.schedule.as_mut().and_then(|s| s.taken(id));
        let channel = taken.map(|taken| {
            (taken.stage, taken.tape) = (Stage::Running, tape);
            taken.target.channel
        });
        let mut effects = channel.map(|channel| self.shift_recorded(channel, true)).unwrap_or_default();
        let tells = self.layers.is_empty() && self.film.is_none() && self.settings.get(table::RECORDING_STARTSTOP_MSG);
        if tells || self.info_shown() {
            effects.extend(self.show_info());
        }
        effects
    }

    /// What a tuner records of this programme, or is to do so now.
    pub(super) fn recorded_target(&self, channel: ChannelId, start: i64) -> Option<&Target> {
        let schedule = self.schedule.as_ref()?;
        let timers = schedule.timers.list().iter().filter(|timer| timer.state <= nn_timer::State::Running);
        let taken = schedule.recordings.iter().map(|taken| &taken.target);
        taken.chain(timers.filter_map(Timer::recording)).find(|t| (t.channel, t.epg_start) == (channel, start))
    }

    /// Looks for it in the media libraries, now and once more when the programme is over: much comes there with it.
    fn look_beside_recording(&mut self, id: u32) -> Vec<Effect> {
        let now = self.moment.now;
        let taken = self.schedule.as_ref().and_then(|s| s.recordings.iter().find(|taken| taken.id == id));
        let Some((channel, start)) = taken.map(|taken| (taken.target.channel, taken.target.epg_start)) else {
            return Vec::new();
        };
        let entry = self.programmes.list(channel).into_iter().find(|entry| entry.start == start);
        let again = entry.as_ref().map(Entry::end).filter(|end| *end > now);
        if let Some(taken) = self.schedule.as_mut().and_then(|schedule| schedule.taken(id)) {
            taken.look_at = again;
        }
        entry.map(|entry| self.look_meanwhile(channel, entry)).unwrap_or_default()
    }

    fn look_again(&mut self) -> Vec<Effect> {
        let now = self.moment.now;
        let recordings = self.schedule.iter().flat_map(|schedule| &schedule.recordings);
        let due: Vec<_> =
            recordings.filter(|taken| taken.look_at.is_some_and(|at| at <= now)).map(|taken| taken.id).collect();
        due.into_iter().flat_map(|id| self.look_beside_recording(id)).collect()
    }

    /// What a timer waits for may be there already, and what a series timer came too late for. The timer stays until the
    /// film is there.
    fn look_ahead(&mut self) -> Vec<Effect> {
        let now = self.moment.now;
        if !self.moment.right || !self.settings.get(table::RECORDING_LIBRARY) {
            return Vec::new();
        }
        let Some(schedule) = self.schedule.as_mut().filter(|schedule| schedule.search.next <= now) else {
            return Vec::new();
        };
        let search = &mut schedule.search;
        search.done.retain(|_, at| *at > now - Search::DAY);
        let waits = |timer: &&Timer| timer.state < nn_timer::State::Running && timer.repeat == Repeat::Once;
        let waiting = schedule.timers.list().iter().filter(waits).filter_map(Timer::recording);
        let waiting = waiting.map(|target| (target.channel, target.epg_start)).filter(|what| what.1 > now);
        let what = waiting.chain(schedule.rules.missed()).find(|what| !search.done.contains_key(what));
        let Some(what) = what else {
            search.next = now + Search::IDLE;
            return Vec::new();
        };
        search.done.insert(what, now);
        search.next = now + Search::PAUSE;
        let entry = self.programmes.list(what.0).into_iter().find(|entry| entry.start == what.1);
        entry.map(|entry| self.look_meanwhile(what.0, entry)).unwrap_or_default()
    }

    /// The whole programme is there from elsewhere. One that the viewer watches stays.
    pub(super) fn drop_recordings(&mut self, channel: ChannelId, start: i64) -> Vec<Effect> {
        let watched = self.film.as_ref().and_then(|film| film.path()).cloned();
        let is_it = |taken: &&Taken| {
            (taken.target.channel, taken.target.epg_start) == (channel, start)
                && (watched.is_none() || taken.tape.as_ref().map(|tape| &tape.path) != watched.as_ref())
        };
        let taken = self.schedule.iter().flat_map(|s| s.recordings.iter().filter(is_it));
        let taken: Vec<_> = taken.map(|taken| (taken.id, taken.stage)).collect();
        let mut effects = Vec::new();
        for (id, stage) in taken {
            match stage {
                Stage::Waiting => effects.extend(self.recording_over(id)),
                _ => effects.push(Effect::DropRecording(id)),
            }
        }
        let waits = |timer: &&Timer| {
            let is_it = timer.recording().is_some_and(|t| (t.channel, t.epg_start) == (channel, start));
            is_it && timer.state < nn_timer::State::Running && timer.repeat == Repeat::Once
        };
        let waiting: Vec<_> = self.all_timers().filter(waits).map(|timer| timer.id).collect();
        if !waiting.is_empty() {
            self.with_timers(|timers, _| waiting.into_iter().filter(|id| timers.remove(*id)).count());
        }
        effects
    }

    fn recording_over(&mut self, id: u32) -> Vec<Effect> {
        // if it ended by itself, its timer is not to go on
        self.with_timers(|timers, _| timers.stop(id));
        let Some(schedule) = &mut self.schedule else { return Vec::new() };
        let channel = schedule.taken(id).map(|taken| taken.target.channel);
        schedule.recordings.retain(|taken| taken.id != id);
        let mut effects = self.start_waiting();
        effects.extend(channel.map(|channel| self.shift_recorded(channel, false)).unwrap_or_default());
        if self.info_shown() {
            effects.extend(self.show_info());
        }
        effects
    }

    pub fn is_recording(&self) -> bool {
        self.schedule.iter().flat_map(|s| &s.recordings).any(|taken| taken.stage == Stage::Running)
    }

    pub(super) fn recorded(&self, channel: ChannelId) -> bool {
        self.schedule.iter().flat_map(|s| &s.recordings).any(|taken| taken.target.channel == channel)
    }

    /// Its number and the title.
    pub(super) fn recording_of(&self, channel: ChannelId) -> Option<(u32, String)> {
        let mut running = self.schedule.iter().flat_map(|s| &s.recordings);
        running.find(|taken| taken.target.channel == channel).map(|taken| (taken.id, taken.target.title.clone()))
    }

    /// The channel that is on, unless it is recorded and the viewer has not said to do so again.
    pub(super) fn record_channel(&mut self, again: bool) -> Vec<Effect> {
        let Some(channel) = self.current() else { return Vec::new() };
        if !again && let Some(effects) = self.ask_to_keep_shift() {
            return effects;
        }
        if self.recorded(channel) && !again {
            let text = self.text("recording.is_running").to_owned();
            return self.ask(&text, true, Order::Record(true));
        }
        self.record(channel)
    }

    pub(super) fn record(&mut self, channel: ChannelId) -> Vec<Effect> {
        if self.is_web(channel) {
            return self.record_web(channel);
        }
        if !self.moment.right {
            return self.tell_of("infoviewer.waittime");
        }
        let new = self.add_running_timer(channel);
        new.map(|(id, target)| self.start_recording(id, target)).unwrap_or_default()
    }

    /// The channel with its programme of now, and when that ends.
    fn running_target(&self, channel: ChannelId) -> (Target, Option<i64>) {
        let mut target = Target { channel, margins: false, adjust: false, ..Target::default() };
        let Some(entry) = self.programmes.now_next(channel, self.moment.now).current else { return (target, None) };
        let end = entry.end();
        (target.epg_id, target.epg_start, target.title) = (entry.id.0, entry.start, entry.title);
        (target, Some(end))
    }

    fn add_running_timer(&mut self, channel: ChannelId) -> Option<(u32, Target)> {
        let now = self.moment.now;
        let (target, end) = self.running_target(channel);
        let schedule = self.schedule.as_ref()?;
        let end = end.map(|end| end + schedule.timers.margins().1).filter(|_| schedule.with_programme);
        let stop = end.filter(|end| *end > now).unwrap_or(now + schedule.hours * 3600);
        let new = target.clone();
        let id = self.with_timers(|timers, world| timers.add_running(new, now, stop, world))?;
        Some((id, target))
    }

    /// One that goes on with what runs already; the answer is its number.
    pub(super) fn add_recording(&mut self, channel: ChannelId) -> Option<u32> {
        let (id, target) = self.add_running_timer(channel)?;
        let schedule = self.schedule.as_mut()?;
        schedule.recordings.push(Taken { id, target, stage: Stage::Tuning, tape: None, look_at: None });
        Some(id)
    }

    /// It has to look for its channel itself.
    pub(super) fn begin_recording(&mut self, id: u32) -> Vec<Effect> {
        let taken = self.schedule.as_mut().and_then(|schedule| schedule.taken(id));
        taken.map(|taken| Effect::Record(id, taken.target.channel)).into_iter().collect()
    }

    /// What is recorded now, to be stopped.
    pub(super) fn show_recordings(&mut self) -> Vec<Effect> {
        let recordings: Vec<&Taken> = self.schedule.iter().flat_map(|s| &s.recordings).collect();
        if recordings.is_empty() && self.media.taping.is_empty() {
            return self.tell_of("recordingmenu.record_is_not_running");
        }
        let record = MenuItem {
            key: Some(Shortcut::Colour(Colour::Red)),
            ..MenuItem::entry(self.text("recordingmenu.multimenu.rec_akt"))
        };
        let mut entries = vec![(record, Some(Order::Record(false)))];
        for (at, taken) in recordings.iter().enumerate() {
            let name = self.lists.channel(taken.target.channel).map_or("", |c| c.display_name());
            let key = (at < 9).then(|| Shortcut::Digit(at as u8 + 1));
            let name = format!("{} {name}", self.text("mainmenu.recording_stop"));
            let item = MenuItem { value: taken.target.title.clone(), key, ..MenuItem::entry(name) };
            entries.push((item, Some(Order::StopRecording(taken.id))));
        }
        let stations = self.media.taping.iter().zip(recordings.len()..).map(|(station, at)| {
            let key = (at < 9).then(|| Shortcut::Digit(at as u8 + 1));
            let name = format!("{} {}", self.text("mainmenu.recording_stop"), station.name);
            (MenuItem { key, ..MenuItem::entry(name) }, Some(Order::StopRadio(station.id)))
        });
        entries.extend(stations);
        let count = recordings.len();
        if count > 1 {
            entries.push((MenuItem::entry(self.text("recordingmenu.multimenu.stop_all")), Some(Order::StopAll(false))));
        }
        let title = self.text("mainmenu.recording").to_owned();
        let selected = if count > 1 { entries.len() - 1 } else { 1 };
        self.show_choice(&title, entries, selected)
    }

    /// Ends a recording and its timer; a repeating one comes again.
    pub(super) fn end_recording(&mut self, id: u32) -> Vec<Effect> {
        self.with_timers(|timers, _| timers.stop(id));
        // the timer says so, too, but it may have been over before
        let mut effects = self.stop_recording(id);
        effects.extend(self.stop_load_of(id));
        effects
    }

    pub(super) fn end_all_recordings(&mut self, sure: bool) -> Vec<Effect> {
        let ids: Vec<u32> = self.schedule.iter().flat_map(|s| &s.recordings).map(|taken| taken.id).collect();
        if !sure {
            let text = self.text("recordingmenu.multimenu.ask_stop_all").replace("%d", &ids.len().to_string());
            return self.ask(&text, false, Order::StopAll(true));
        }
        ids.into_iter().flat_map(|id| self.end_recording(id)).collect()
    }

    // --- timers ---

    /// The timers for a programme.
    fn timers_for(&self, channel: ChannelId, entry: &Entry) -> impl Iterator<Item = &Timer> {
        let (id, start) = (entry.id.0, entry.start);
        let same = move |target: &Target| {
            target.channel == channel && target.epg_start == start && (target.epg_id == id || target.epg_id == 0)
        };
        let timers = self.schedule.iter().flat_map(|s| s.timers.list());
        timers.filter(move |timer| timer.target().is_some_and(same))
    }

    /// The icons of its timers.
    pub(super) fn timer_symbols(&self, channel: ChannelId, entry: &Entry) -> Vec<&'static str> {
        let icon = |timer: &Timer| if timer.recording().is_some() { "marker_record" } else { "marker_zap" };
        let loads = self.is_loading(channel, entry).then_some("marker_record");
        let mut icons: Vec<_> = self.timers_for(channel, entry).map(icon).chain(loads).collect();
        icons.dedup();
        icons
    }

    /// Sets a timer for a programme, or takes back the one it has.
    pub(super) fn toggle_timer(&mut self, channel: ChannelId, entry: &Entry, record: bool) -> Vec<Effect> {
        let now = self.moment.now;
        let old = self.timers_for(channel, entry).find(|t| t.recording().is_some() == record).map(|t| t.id);
        if let Some(id) = old {
            return self.delete_timer(id, false);
        }
        let over = if record { entry.end() } else { entry.start };
        if over <= now || !self.moment.right {
            return Vec::new();
        }
        if record {
            return self.choose_screening(channel, entry);
        }
        let before = self.schedule.as_ref().map_or(0, |s| s.zap_before);
        self.add_timer(NewTimer::zap(channel, &programme(entry), before))
    }

    pub(super) fn plan_recording(&mut self, channel: ChannelId, entry: &Entry) -> Vec<Effect> {
        self.add_unless_conflict(NewTimer::recording(channel, &programme(entry), self.moment.now))
    }

    pub(super) fn recording_for(&self, channel: ChannelId, entry: &Entry) -> Option<u32> {
        self.timers_for(channel, entry).find(|timer| timer.recording().is_some()).map(|timer| timer.id)
    }

    pub(super) fn is_to_be_recorded(&self, channel: ChannelId, entry: &Entry) -> bool {
        self.recording_for(channel, entry).is_some()
    }

    pub(super) fn has_conflicts(&self, channel: ChannelId, entry: &Entry) -> bool {
        self.schedule.as_ref().is_some_and(|schedule| {
            let world = World { programmes: &self.programmes, reach: &schedule.reach };
            !schedule.timers.conflicts(entry.start, entry.end(), Some(channel), &world).is_empty()
        })
    }

    pub(super) fn all_timers(&self) -> impl Iterator<Item = &Timer> {
        self.schedule.iter().flat_map(|schedule| schedule.timers.list())
    }

    /// A recording that cannot run beside the others is only added after a question.
    pub(super) fn add_unless_conflict(&mut self, new: NewTimer) -> Vec<Effect> {
        let Action::Record(target) = &new.action else { return self.add_timer(new) };
        let conflicts = self.timer_conflicts(new.alarm, new.stop, target.channel);
        if conflicts.is_empty() {
            return self.add_timer(new);
        }
        let mut text = self.text("timerlist.overlapping_timer").to_owned();
        for timer in &conflicts {
            let (when, what) = self.timer_texts(timer);
            text.push_str(&format!("\n{when} {what}"));
        }
        self.ask(&text, false, Order::AddTimer(Box::new(new)))
    }

    pub(super) fn add_timer(&mut self, new: NewTimer) -> Vec<Effect> {
        let _ = self.with_timers(|timers, world| timers.add(new, true, world));
        let mut effects = self.timer_was_added();
        self.timers_changed();
        effects.push(Effect::Draw);
        effects
    }

    /// One that records now is not deleted without a question.
    /// The film that is loaded beside the recording of this timer.
    fn stop_load_of(&mut self, id: u32) -> Vec<Effect> {
        let timer = self.schedule.as_ref().and_then(|s| s.timer(id));
        let what = timer.and_then(|timer| timer.recording()).map(|target| (target.channel, target.epg_start));
        what.map(|(channel, start)| self.stop_load(channel, start)).unwrap_or_default()
    }

    pub(super) fn delete_timer(&mut self, id: u32, sure: bool) -> Vec<Effect> {
        if !sure && self.schedule.as_mut().is_some_and(|s| s.taken(id).is_some()) {
            let text = self.text("timerlist.ask_to_delete").replace("%s", "");
            return self.ask(&text, false, Order::DeleteTimer(id));
        }
        let mut effects = self.stop_recording(id);
        effects.extend(self.stop_load_of(id));
        self.with_timers(|timers, _| timers.remove(id));
        self.timers_changed();
        effects.push(Effect::Draw);
        effects
    }

    /// As the lists show it; 0 is no end.
    pub(super) fn timer_time(&self, alarm: i64, stop: i64) -> String {
        let mut when = format!("{} {} {}", self.day(alarm), self.date(alarm), time_of_day(alarm));
        if stop > 0 {
            when.push_str(&format!("-{}", time_of_day(stop)));
        }
        when
    }

    /// When it is, and what it does.
    pub(super) fn timer_texts(&self, timer: &Timer) -> (String, String) {
        let when = self.timer_time(timer.alarm, timer.stop);
        let kind = self.text(match &timer.action {
            Action::Shutdown => "timerlist.type.shutdown",
            Action::Sleep => "timerlist.type.sleeptimer",
            Action::Standby(true) => "timerlist.standby.on",
            Action::Standby(false) => "timerlist.standby.off",
            Action::Zap(_) => "timerlist.type.zapto",
            Action::Record(_) => "timerlist.type.record",
            Action::Remind(_) => "timerlist.type.remind",
            Action::Plugin(_) => "timerlist.type.execplugin",
        });
        let what = match &timer.action {
            Action::Zap(target) | Action::Record(target) => {
                let name = self.lists.channel(target.channel).map_or("", |c| c.display_name());
                let title =
                    if target.title.is_empty() { self.text("timerlist.program.unknown") } else { &target.title };
                format!("{kind}: {name}, {title}")
            }
            Action::Remind(text) | Action::Plugin(text) => format!("{kind}: {text}"),
            _ => kind.to_owned(),
        };
        (when, what)
    }

    // --- questions ---

    /// Tells the viewer the text with this name.
    pub fn tell_of(&mut self, key: &str) -> Vec<Effect> {
        let text = self.text(key).to_owned();
        self.tell(&text)
    }

    /// Asks before something is done.
    pub(super) fn ask(&mut self, text: &str, yes: bool, order: Order) -> Vec<Effect> {
        let choices = vec![
            Choice::new(self.text("messagebox.yes")).on(Colour::Green),
            Choice::new(self.text("messagebox.no")).on(Colour::Red).leaving(),
        ];
        let screen = self.dialog(self.text("messagebox.info"), text, choices, usize::from(!yes));
        self.push(Content::Ask { screen, order, other: None })
    }
}
