//! Series timers, and the broadcasts a recording can be chosen from.

use super::live::time_of_day;
use super::quick::Order;
use super::setup::{Does, Form, Line};
use super::timer_page::Page;
use super::timers::World;
use super::{Effect, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_epg::Entry;
use nn_timer::{NoRule, Recorded, Rule, SeriesRules, Timer, Timers, series_name};
use nn_ui::{Colour, Command, MenuItem, Shortcut};

/// The guide has to come in first.
const AFTER_START: i64 = 180;
const AFTER_GUIDE: i64 = 120;

/// What the recordings that are there are looked at for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Wants {
    Series,
    /// Whether the viewer has this programme already.
    Programme(ChannelId, Box<Entry>),
}

/// The programme the viewer wants to record, whenever it is on.
pub(crate) struct Screenings {
    channel: ChannelId,
    entries: Vec<Entry>,
}

impl State {
    fn with_rules<R>(&mut self, change: impl FnOnce(&mut SeriesRules, &mut Timers, &World) -> R) -> Option<R> {
        let schedule = self.schedule.as_mut()?;
        schedule.stale = true;
        let world = World { programmes: &self.programmes, reach: &schedule.reach };
        Some(change(&mut schedule.rules, &mut schedule.timers, &world))
    }

    pub fn series_rules(&self) -> &[Rule] {
        self.schedule.as_ref().map_or(&[], |schedule| schedule.rules.list())
    }

    /// The rule for the programme of a timer.
    pub(super) fn rule_of(&self, timer: &Timer) -> Option<&Rule> {
        let target = timer.recording().filter(|target| !target.title.is_empty())?;
        self.schedule.as_ref()?.rules.find(&target.title, target.channel)
    }

    /// Looks for coming episodes when it is time to.
    pub(super) fn run_series(&mut self) -> Vec<Effect> {
        let now = self.moment.now;
        let Some(schedule) = self.schedule.as_mut().filter(|_| self.moment.right) else { return Vec::new() };
        if schedule.rules.list().is_empty() {
            return Vec::new();
        }
        match schedule.rules.next() {
            Some(at) if at <= now => self.look_for_episodes(None).1,
            Some(_) => Vec::new(),
            None => {
                schedule.rules.kick(now, AFTER_START);
                Vec::new()
            }
        }
    }

    /// How many timers were set. Without the recordings it may be that they are asked for.
    pub fn look_for_episodes(&mut self, recorded: Option<&[Recorded]>) -> (usize, Vec<Effect>) {
        let now = self.moment.now;
        let Some(looked) = self.with_rules(|rules, timers, world| rules.look(now, timers, world, recorded)) else {
            return (0, Vec::new());
        };
        if looked.asks && recorded.is_none() {
            return (looked.added, vec![Effect::FindRecorded(Wants::Series)]);
        }
        self.timers_changed();
        (looked.added, self.refresh())
    }

    /// The guide of a transponder was read.
    pub(super) fn guide_read(&mut self) {
        let now = self.moment.now;
        if let Some(schedule) = self.schedule.as_mut().filter(|s| self.moment.right && !s.rules.list().is_empty()) {
            schedule.rules.kick(now, AFTER_GUIDE);
        }
    }

    pub fn recorded_found(&mut self, wants: Wants, recorded: &[Recorded]) -> Vec<Effect> {
        match wants {
            Wants::Series => self.look_for_episodes(Some(recorded)).1,
            Wants::Programme(channel, entry) => {
                if !recorded.iter().any(|recording| recording.title.trim() == entry.title.trim()) {
                    return self.plan_recording(channel, &entry);
                }
                let text = self.text("recording.already_found").replace("%s", &entry.title);
                self.ask(&text, false, Order::PlanRecording(channel, entry))
            }
        }
    }

    // --- the rules ---

    pub fn add_series(&mut self, title: &str, channel: ChannelId) -> Result<String, NoRule> {
        let now = self.moment.now;
        self.with_rules(|rules, _, _| rules.add(title, channel, now)).unwrap_or(Err(NoRule::Nothing))
    }

    /// The rule for the programme the viewer looks at, if it can have one.
    fn shown_series(&self) -> Option<(ChannelId, String, Option<String>)> {
        let (channel, entry) = self.shown_programme().filter(|(_, entry)| !entry.title.trim().is_empty())?;
        let rule = self.schedule.as_ref()?.rules.find(&entry.title, channel).map(|rule| rule.id.clone());
        Some((channel, entry.title, rule))
    }

    /// What the options say of it.
    pub(super) fn series_command(&self) -> Option<Command> {
        let (.., rule) = self.shown_series()?;
        let text = if rule.is_some() { "web.series.delete" } else { "web.series.record_all" };
        Some(Command::new("series", self.text(text)))
    }

    /// All episodes of the programme the viewer looks at, or no longer.
    pub(super) fn turn_series(&mut self) -> Vec<Effect> {
        match self.shown_series() {
            Some((.., Some(rule))) => self.ask_to_end_series(rule),
            Some((channel, title, None)) => match self.add_series(&title, channel) {
                Ok(_) => self.say_shortly("timer.series.made", series_name(&title)),
                Err(_) => self.tell_of("timer.series.failed"),
            },
            None => Vec::new(),
        }
    }

    pub(super) fn is_missed(&self, channel: ChannelId, start: i64) -> bool {
        self.schedule.iter().flat_map(|schedule| schedule.rules.missed()).any(|missed| missed == (channel, start))
    }

    pub(super) fn settle_missed(&mut self, channel: ChannelId, start: i64) {
        if self.is_missed(channel, start) {
            self.with_rules(|rules, _, _| rules.is_settled(channel, start));
        }
    }

    pub(super) fn begin_series(&mut self, title: &str, channel: ChannelId) -> Vec<Effect> {
        match self.add_series(title, channel) {
            Ok(_) | Err(NoRule::Exists(_)) => Vec::new(),
            Err(_) => self.tell_of("timer.series.failed"),
        }
    }

    /// The timer of the broadcast that starts at `keep` stays.
    pub(super) fn end_series_of(&mut self, title: &str, channel: ChannelId, keep: i64) {
        self.with_rules(|rules, timers, _| {
            let id = rules.find(title, channel).map(|rule| rule.id.clone());
            id.map(|id| rules.remove(&id, Some(keep), timers))
        });
    }

    /// With the timers it has set. Whether there was one.
    pub fn end_series(&mut self, id: &str) -> bool {
        let gone = self.with_rules(|rules, timers, _| rules.remove(id, None, timers)).unwrap_or(false);
        self.timers_changed();
        gone
    }

    pub(super) fn ask_to_end_series(&mut self, id: String) -> Vec<Effect> {
        let rules = self.series_rules().iter();
        let Some(title) = rules.filter(|rule| rule.id == id).map(|rule| rule.title.clone()).next() else {
            return Vec::new();
        };
        let text = format!("{title}\n{}", self.text("timer.series.delete_ask"));
        self.ask(&text, false, Order::EndSeriesNow(id))
    }

    pub(super) fn series_lines(&self) -> Vec<Line> {
        let mut lines = Vec::new();
        for rule in self.series_rules() {
            let channel = self.lists.channel(rule.channel).map_or("", |channel| channel.display_name());
            let mut hint = match rule.timers {
                0 => self.text("timer.series.waiting").to_owned(),
                count => format!("{}: {count}", self.text("timersettings.separator")),
            };
            if rule.conflicts > 0 {
                let left_out = self.text("timer.series.conflicts").replace("%d", &rule.conflicts.to_string());
                hint.push_str(&format!("\n{left_out}"));
            }
            let item = MenuItem { value: channel.to_owned(), hint, ..MenuItem::entry(&rule.title) };
            lines.push((item, Does::Do(Order::EndSeries(rule.id.clone()))));
        }
        if lines.is_empty() {
            lines.push((MenuItem { disabled: true, ..MenuItem::entry(self.text("timer.series.none")) }, Does::Nothing));
        }
        lines
    }

    // --- broadcasts of one programme ---

    /// Records it, or lets the viewer choose from its broadcasts.
    pub(super) fn choose_screening(&mut self, channel: ChannelId, entry: &Entry) -> Vec<Effect> {
        const ALWAYS: i64 = 2;
        let same = |e: &Entry| e.start >= entry.start && e.title == entry.title;
        let entries: Vec<_> = self.programmes.list(channel).into_iter().filter(same).collect();
        match self.settings.get(table::TIMER_FOLLOWSCREENINGS) {
            0 => return self.want_recording(channel, entry),
            ALWAYS => {}
            _ if entries.len() < 2 => return self.want_recording(channel, entry),
            _ => {}
        }
        self.screenings = Some(Screenings { channel, entries });
        self.show_form(Form::Timer(Page::Screenings))
    }

    pub(super) fn screening_lines(&self) -> Vec<Line> {
        let Some(Screenings { channel, entries }) = &self.screenings else { return Vec::new() };
        let line = |(at, entry): (usize, &Entry)| {
            let value = match () {
                () if self.is_to_be_recorded(*channel, entry) => self.text("timerlist.type.record"),
                () if self.has_conflicts(*channel, entry) => self.text("timers.no_tuner"),
                () => "",
            };
            let key = match at {
                0 => Some(Shortcut::Colour(Colour::Red)),
                1..10 => Some(Shortcut::Digit(at as u8)),
                _ => None,
            };
            let when = format!("{} {} {}", self.day(entry.start), self.date(entry.start), time_of_day(entry.start));
            (MenuItem { value: value.to_owned(), key, ..MenuItem::entry(when) }, Does::Do(Order::Screening(at)))
        };
        entries.iter().enumerate().map(line).collect()
    }

    /// Sets the timer or takes it back; the list stays.
    pub(super) fn turn_screening(&mut self, at: usize) -> Vec<Effect> {
        let Some(Screenings { channel, entries }) = &self.screenings else { return Vec::new() };
        let (channel, Some(entry)) = (*channel, entries.get(at).cloned()) else { return Vec::new() };
        match self.recording_for(channel, &entry) {
            Some(id) => self.delete_timer(id, false),
            None => self.want_recording(channel, &entry),
        }
    }

    /// If the settings want it, not before it is known whether there is a recording of it.
    fn want_recording(&mut self, channel: ChannelId, entry: &Entry) -> Vec<Effect> {
        if self.settings.get(table::RECORDING_ALREADY_FOUND_CHECK) {
            return vec![Effect::FindRecorded(Wants::Programme(channel, Box::new(entry.clone())))];
        }
        self.plan_recording(channel, entry)
    }
}
