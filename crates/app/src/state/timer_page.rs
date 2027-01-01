//! The list of the timers, the page of one, and the options for all of them.

use super::browse::Aim;
use super::other_boxes::OtherOrder;
use super::quick::Order;
use super::setup::{Does, Form, Line, Takes, Words};
use super::{Content, Effect, Keeps, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_timer::{Action, Change, NewTimer, Repeat, Rule, State as Stage, Target, Timer, Tracks};
use nn_ui::{Colour, MenuItem, Shortcut};
use std::path::{Path, PathBuf};

const DAY: i64 = 86_400;
/// How many days ahead a date can be chosen; a repeating timer goes on by itself.
const DAYS: i64 = 60;

/// Beside the numbers of `Repeat`.
const WEEKDAYS: i64 = 6;
const ALL_EPISODES: i64 = 7;

/// How long before a timer it is announced.
const ANNOUNCE: i64 = 60;
const ANNOUNCE_RECORDING: i64 = 180;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Page {
    /// All timers.
    List,
    /// The one that is edited.
    One,
    /// What counts for all.
    Options,
    /// The rules of the series timers.
    Series,
    /// The broadcasts of the programme the viewer wants to record.
    Screenings,
    /// The other boxes at home, and one of them.
    Boxes,
    Box,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Place {
    Kind,
    Day,
    Start,
    End,
    Repeat,
    /// From 0 for Monday.
    Weekday(u8),
    Count,
    Standby,
    Plugin,
    /// The tracks are those of the settings.
    Configured,
    /// A bit of the mask.
    Track(u8),
    /// Minutes a recording begins earlier and ends later.
    Before,
    After,
}

impl From<Place> for super::setup::Place {
    fn from(place: Place) -> Self {
        Self::Timer(place)
    }
}

/// What a timer does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Record,
    Zap,
    Standby,
    ShutDown,
    Remind,
    Plugin,
    /// There is only one, and it is set elsewhere.
    Sleep,
}

/// Those a new timer can have.
const KINDS: [(Kind, &str); 6] = [
    (Kind::Record, "timerlist.type.record"),
    (Kind::Zap, "timerlist.type.zapto"),
    (Kind::Standby, "timerlist.type.standby"),
    (Kind::ShutDown, "timerlist.type.shutdown"),
    (Kind::Remind, "timerlist.type.remind"),
    (Kind::Plugin, "timerlist.type.execplugin"),
];

/// A timer as it stands on its page.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Draft {
    kind: Kind,
    alarm: i64,
    stop: i64,
    /// The number of `Repeat`, or one of ours.
    repeat: i64,
    days: u8,
    count: i64,
    channel: Option<ChannelId>,
    title: String,
    /// Empty for the one of the settings.
    dir: String,
    tracks: Tracks,
    standby: bool,
    message: String,
    /// The name of its files.
    plugin: String,
}

pub(crate) struct Edited {
    /// None for a new one.
    id: Option<u32>,
    draft: Draft,
    before: Draft,
}

/// The moment on a day since 1970 at so many minutes, in local time.
fn moment(day: i64, minutes: i64) -> i64 {
    let wall = day * DAY + minutes * 60;
    let near = wall - nn_hal::zone_offset(wall);
    wall - nn_hal::zone_offset(near)
}

/// The day and the minutes of a moment.
fn wall(at: i64) -> (i64, i64) {
    let local = at + nn_hal::zone_offset(at);
    (local.div_euclid(DAY), local.rem_euclid(DAY) / 60)
}

impl Draft {
    fn new(now: i64, channel: Option<ChannelId>) -> Self {
        let alarm = now - now.rem_euclid(60) + 300;
        Self {
            kind: Kind::Record,
            alarm,
            stop: alarm + 3600,
            repeat: 0,
            days: 0,
            count: 0,
            channel,
            title: String::new(),
            dir: String::new(),
            tracks: Tracks::CONFIGURED,
            standby: true,
            message: String::new(),
            plugin: String::new(),
        }
    }

    fn of(timer: &Timer, of_series: bool) -> Self {
        let mut draft = Self { alarm: timer.alarm, stop: timer.stop, ..Self::new(timer.alarm, None) };
        draft.kind = match &timer.action {
            Action::Shutdown => Kind::ShutDown,
            Action::Sleep => Kind::Sleep,
            Action::Standby(on) => {
                draft.standby = *on;
                Kind::Standby
            }
            Action::Zap(_) => Kind::Zap,
            Action::Record(_) => Kind::Record,
            Action::Remind(text) => {
                draft.message.clone_from(text);
                Kind::Remind
            }
            Action::Plugin(name) => {
                draft.plugin.clone_from(name);
                Kind::Plugin
            }
        };
        if let Some(target) = timer.target() {
            draft.channel = Some(target.channel);
            draft.title.clone_from(&target.title);
            draft.dir.clone_from(&target.dir);
            draft.tracks = target.tracks;
        }
        (draft.repeat, draft.days) = match timer.repeat {
            Repeat::Weekdays(days) => (WEEKDAYS, days),
            Repeat::Once if of_series => (ALL_EPISODES, 0),
            repeat => (repeat.number(), 0),
        };
        draft.count = timer.count.into();
        draft
    }

    fn repeat(&self) -> Repeat {
        match self.repeat {
            WEEKDAYS => Repeat::from_number(0x100 | i64::from(self.days) << 9),
            ALL_EPISODES => Repeat::Once,
            number => Repeat::from_number(number),
        }
    }

    /// The end keeps its time of day, at most a day after the start.
    fn begin_at(&mut self, alarm: i64) {
        self.alarm = alarm;
        if self.kind == Kind::Record || self.stop > 0 {
            self.end_at(wall(self.stop).1);
        }
    }

    fn end_at(&mut self, minutes: i64) {
        let day = wall(self.alarm).0;
        let end = moment(day, minutes);
        self.stop = if end > self.alarm { end } else { moment(day + 1, minutes) };
    }

    /// None while something is missing; the key of what it is.
    fn action(&self) -> Result<Action, &'static str> {
        let target = |channel| Target {
            channel,
            dir: self.dir.clone(),
            tracks: self.tracks,
            margins: false,
            adjust: false,
            ..Target::default()
        };
        let channel = self.channel.ok_or("timerlist.channel");
        Ok(match self.kind {
            Kind::Record => Action::Record(target(channel?)),
            Kind::Zap => Action::Zap(target(channel?)),
            Kind::Standby => Action::Standby(self.standby),
            Kind::ShutDown => Action::Shutdown,
            Kind::Sleep => Action::Sleep,
            Kind::Remind if self.message.is_empty() => return Err("timerlist.message"),
            Kind::Remind => Action::Remind(self.message.clone()),
            Kind::Plugin if self.plugin.is_empty() => return Err("timerlist.plugin"),
            Kind::Plugin => Action::Plugin(self.plugin.clone()),
        })
    }
}

impl State {
    fn has_timer_page(&self, wanted: Page) -> bool {
        self.layers
            .iter()
            .any(|layer| matches!(layer.content, Content::Form { form: Form::Timer(page), .. } if page == wanted))
    }

    fn is_on_timer(&self) -> bool {
        matches!(
            self.layers.last().map(|layer| &layer.content),
            Some(Content::Form { form: Form::Timer(Page::One), .. })
        )
    }

    /// The timers or the rules have changed.
    pub(super) fn timers_changed(&mut self) {
        self.refresh_guide_screens();
        if [Page::List, Page::Series, Page::Screenings, Page::Boxes].into_iter().any(|page| self.has_timer_page(page)) {
            self.renew_forms(true);
        }
    }

    pub(super) fn timer_page_title(&self, page: Page) -> String {
        let title = match page {
            Page::List => "timerlist.name",
            Page::One if self.edited.as_ref().is_some_and(|edited| edited.id.is_none()) => "timerlist.new",
            Page::One => "timerlist.modify",
            Page::Options => "timersettings.separator",
            Page::Series => "timer.series",
            Page::Screenings => "epgviewer.select_screening",
            Page::Boxes => "remotebox_head",
            Page::Box => return self.box_title(),
        };
        self.text(title).to_owned()
    }

    pub(super) fn timer_page_lines(&self, page: Page) -> Vec<Line> {
        match page {
            Page::List => self.list_lines(),
            Page::One => self.edited.as_ref().map(|edited| self.draft_lines(edited)).unwrap_or_default(),
            Page::Options => self.timer_option_lines(),
            Page::Series => self.series_lines(),
            Page::Screenings => self.screening_lines(),
            Page::Boxes => self.boxes_lines(),
            Page::Box => self.box_lines(),
        }
    }

    // --- all of them ---

    pub(super) fn show_timers(&mut self) -> Vec<Effect> {
        self.with_timers(|timers, world| timers.look_up(world));
        let mut effects = self.show_form(Form::Timer(Page::List));
        effects.extend(self.ask_other_boxes());
        effects
    }

    fn list_lines(&self) -> Vec<Line> {
        let mut timed: Vec<(i64, Line)> = self.other_timer_lines();
        for timer in self.all_timers() {
            let (when, mut what) = self.timer_texts(timer);
            let again = match timer.repeat {
                _ if self.rule_of(timer).is_some() => self.text("timerlist.repeat.byeventdescription").to_owned(),
                Repeat::Once => String::new(),
                Repeat::Weekdays(days) => self.weekdays(days),
                repeat => self.text(repeat_name(repeat.number())).to_owned(),
            };
            if !again.is_empty() {
                what.push_str(&format!(" ({again})"));
            }
            let line = (MenuItem { value: what, ..MenuItem::entry(when) }, Does::Do(Order::Timer(timer.id)));
            timed.push((timer.alarm, line));
        }
        timed.sort_by_key(|(alarm, _)| *alarm);
        let mut lines: Vec<Line> = timed.into_iter().map(|(_, line)| line).collect();
        let has_timer = |rule: &Rule| self.all_timers().filter_map(|t| self.rule_of(t)).any(|of| of.id == rule.id);
        for rule in self.series_rules().iter().filter(|rule| !has_timer(rule)) {
            let channel = self.lists.channel(rule.channel).map_or("", |channel| channel.display_name());
            let kind = self.text("timer.series.single");
            let value = format!("{kind}: {channel}, {}", self.text("timer.series.waiting"));
            lines.push((
                MenuItem { value, ..MenuItem::entry(&rule.title) },
                Does::Do(Order::EndSeries(rule.id.clone())),
            ));
        }
        for (at, (item, _)) in lines.iter_mut().take(9).enumerate() {
            item.key = Some(Shortcut::Digit(at as u8 + 1));
        }
        if lines.is_empty() {
            lines.push((MenuItem { disabled: true, ..MenuItem::entry(self.text("timers.none")) }, Does::Nothing));
        }
        lines.push((MenuItem::separator(), Does::Nothing));
        let new =
            MenuItem { key: Some(Shortcut::Colour(Colour::Green)), ..MenuItem::entry(self.text("timerlist.new")) };
        lines.push((new, Does::Do(Order::NewTimer)));
        let boxes = MenuItem::entry(self.text("remotebox_head"));
        lines.push((boxes, Does::Do(Order::Other(OtherOrder::Boxes))));
        lines
    }

    /// What can be done with a timer.
    pub(super) fn show_timer(&mut self, id: u32) -> Vec<Effect> {
        let Some(timer) = self.schedule.as_ref().and_then(|s| s.timer(id)) else { return Vec::new() };
        let title = self.timer_texts(timer).1;
        let about = timer.target().and_then(|target| {
            let list = self.programmes.list(target.channel);
            list.into_iter().find(|e| e.start == target.epg_start).map(|e| (target.channel, e))
        });
        let about = about.map(|(channel, entry)| Order::Programme(channel, Box::new(entry)));
        let red = Some(Shortcut::Colour(Colour::Red));
        let can_go = timer.recording().is_some() && timer.state != Stage::Running && self.has_other_boxes();
        let mut entries = vec![
            (MenuItem::entry(self.text("timerlist.modify")), Some(Order::EditTimer(id))),
            (MenuItem::entry(self.text("EPGMenu.eventinfo")), about),
            (MenuItem { key: red, ..MenuItem::entry(self.text("timerlist.delete")) }, Some(Order::RemoveTimer(id))),
        ];
        if can_go {
            let send = MenuItem::entry(self.text("timerlist.send.timer"));
            entries.insert(2, (send, Some(Order::Other(OtherOrder::Send(id)))));
        }
        self.show_choice(&title, entries, 0)
    }

    // --- one of them ---

    pub(super) fn new_timer(&mut self) -> Vec<Effect> {
        if !self.moment.right {
            return self.tell_of("infoviewer.waittime");
        }
        let channel = self.current().filter(|channel| !self.is_web(*channel));
        let draft = Draft::new(self.moment.now, channel);
        self.edited = Some(Edited { id: None, before: draft.clone(), draft });
        self.show_form(Form::Timer(Page::One))
    }

    /// The menu of the timer goes.
    pub(super) fn edit_timer(&mut self, id: u32) -> Vec<Effect> {
        let mut effects = self.pop();
        let Some(timer) = self.schedule.as_ref().and_then(|s| s.timer(id)) else { return effects };
        let draft = Draft::of(timer, self.rule_of(timer).is_some());
        self.edited = Some(Edited { id: Some(id), before: draft.clone(), draft });
        effects.extend(self.show_form(Form::Timer(Page::One)));
        effects
    }

    fn weekdays(&self, days: u8) -> String {
        let set = (0..7).filter(|day| days >> day & 1 == 1);
        set.map(|day| self.weekday(day)).collect::<Vec<_>>().join(" ")
    }

    /// From 0 for Monday.
    fn weekday(&self, day: usize) -> String {
        const NAMES: [&str; 7] = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
        self.text(&format!("timerlist.repeat.{}", NAMES[day])).to_owned()
    }

    fn draft_lines(&self, edited: &Edited) -> Vec<Line> {
        let Edited { id, draft, .. } = edited;
        let item = |name| MenuItem::entry(self.text(name));
        let value = |name, place, takes| self.value_line(item(name), place, takes);
        let is_new = id.is_none();
        let stage = id.and_then(|id| self.schedule.as_ref()?.timer(id)).map(|timer| timer.state);
        let runs = stage == Some(Stage::Running);
        let begun =
            |(item, does): Line| if runs { (MenuItem { disabled: true, ..item }, Does::Nothing) } else { (item, does) };

        let save = MenuItem { key: Some(Shortcut::Colour(Colour::Red)), ..item("timerlist.save") };
        let mut lines = vec![(save, Does::Do(Order::SaveTimer)), (MenuItem::separator(), Does::Nothing)];
        if is_new {
            let kinds: Vec<_> = KINDS.iter().map(|(kind, name)| (*kind as i64, *name)).collect();
            lines.push(value("timerlist.type", Place::Kind, self.one_of(&kinds)));
        }
        lines.push(begun(value("timers.day", Place::Day, self.dates(draft.alarm))));
        lines.push(begun(value("timerlist.alarmtime", Place::Start, Takes::Clock)));
        if draft.kind == Kind::Record {
            lines.push(value("timerlist.stoptime", Place::End, Takes::Clock));
        }
        if draft.kind != Kind::Sleep {
            lines.push(value("timerlist.repeat", Place::Repeat, self.repeats(draft)));
        }
        if draft.repeat == WEEKDAYS {
            for day in 0..7 {
                let item = MenuItem::entry(self.weekday(day.into()));
                lines.push(self.value_line(item, Place::Weekday(day), self.on_off()));
            }
        }
        if (1..=WEEKDAYS).contains(&draft.repeat) {
            let item = self.named("timerlist.repeatcount", "timerlist.repeatcount.hint_2");
            lines.push(self.value_line(item, Place::Count, Takes::Number(0, 99)));
        }
        if !is_new && draft.kind != Kind::Record {
            return lines;
        }
        lines.push((MenuItem::separator(), Does::Nothing));
        match draft.kind {
            Kind::Record | Kind::Zap => {
                if is_new {
                    let name = draft.channel.and_then(|id| self.lists.channel(id)).map_or("", |c| c.display_name());
                    let item = MenuItem { value: name.to_owned(), ..item("timerlist.channel") };
                    lines.push((item, Does::Do(Order::PickBouquet(Picks::Timer, None))));
                }
                if draft.kind == Kind::Record {
                    lines.extend(self.recording_lines(draft));
                }
            }
            Kind::Standby => {
                let takes = self.one_of(&[(1, "timerlist.standby.on"), (0, "timerlist.standby.off")]);
                lines.push(value("timerlist.standby", Place::Standby, takes));
            }
            Kind::Remind => {
                let item = MenuItem { value: draft.message.clone(), ..item("timerlist.message") };
                lines.push((item, Does::Write(Words::Reminder)));
            }
            Kind::Plugin => {
                let names = self.plugins.iter().enumerate().map(|(at, p)| (at as i64, p.about.name.clone()));
                lines.push(value("timerlist.plugin", Place::Plugin, Takes::One(names.collect())));
            }
            Kind::ShutDown | Kind::Sleep => {
                lines.pop();
            }
        }
        lines
    }

    fn recording_lines(&self, draft: &Draft) -> Vec<Line> {
        let item = |name| MenuItem::entry(self.text(name));
        let of_settings = self.settings.get(table::NETWORK_NFS_RECORDINGDIR);
        let dir = if draft.dir.is_empty() { of_settings } else { draft.dir.clone() };
        let folder = MenuItem {
            key: Some(Shortcut::Colour(Colour::Green)),
            value: dir.clone(),
            ..item("timerlist.recording_dir")
        };
        let mut lines = vec![
            (folder, Does::Do(Order::Browse(Aim::Timer, dir.into()))),
            self.value_line(item("timerlist.apids_dflt"), Place::Configured, self.on_off()),
        ];
        if draft.tracks != Tracks::CONFIGURED {
            for (name, tracks) in [
                ("recordingmenu.apids_std", Tracks::STANDARD),
                ("recordingmenu.apids_alt", Tracks::ALTERNATIVE),
                ("recordingmenu.apids_ac3", Tracks::AC3),
            ] {
                lines.push(self.value_line(item(name), Place::Track(tracks.0), self.on_off()));
            }
        }
        lines
    }

    /// Today and the days after, and the one that is set.
    fn dates(&self, alarm: i64) -> Takes {
        let (today, set) = (wall(self.moment.now).0, wall(alarm).0);
        let ahead = today..=today + DAYS;
        let other = (!ahead.contains(&set)).then_some(set);
        let mut days: Vec<_> = ahead.chain(other).collect();
        days.sort_unstable();
        let text = |day| format!("{} {}", self.day(moment(day, 720)), self.date(moment(day, 720)));
        Takes::One(days.into_iter().map(|day| (day, text(day))).collect())
    }

    fn repeats(&self, draft: &Draft) -> Takes {
        // a series is known by its title
        let last = if draft.kind == Kind::Record && !draft.title.is_empty() { ALL_EPISODES } else { WEEKDAYS };
        self.one_of(&(0..=last).map(|number| (number, repeat_name(number))).collect::<Vec<_>>())
    }

    pub(super) fn timer_number(&self, place: Place) -> i64 {
        match place {
            Place::Before => return self.margins().0 / 60,
            Place::After => return self.margins().1 / 60,
            _ => {}
        }
        let Some(Edited { draft, .. }) = &self.edited else { return 0 };
        match place {
            Place::Kind => draft.kind as i64,
            Place::Day => wall(draft.alarm).0,
            Place::Start => wall(draft.alarm).1,
            Place::End => wall(draft.stop).1,
            Place::Repeat => draft.repeat,
            Place::Weekday(day) => (draft.days >> day & 1).into(),
            Place::Count => draft.count,
            Place::Standby => draft.standby.into(),
            Place::Plugin => {
                self.plugins.iter().position(|plugin| plugin.stem == draft.plugin).map_or(-1, |at| at as i64)
            }
            Place::Configured => (draft.tracks == Tracks::CONFIGURED).into(),
            Place::Track(bit) => (draft.tracks.0 & bit != 0).into(),
            Place::Before | Place::After => 0,
        }
    }

    pub(super) fn set_timer_number(&mut self, place: Place, number: i64) {
        if let Place::Before | Place::After = place {
            let (before, after) = self.margins();
            let (before, after) = if place == Place::Before { (number * 60, after) } else { (before, number * 60) };
            self.with_timers(|timers, _| timers.set_margins(before, after));
            return;
        }
        let plugin = usize::try_from(number).ok().and_then(|at| self.plugins.get(at)).map(|plugin| plugin.stem.clone());
        let Some(Edited { draft, .. }) = &mut self.edited else { return };
        match place {
            Place::Kind => {
                draft.kind =
                    KINDS.iter().find(|(kind, _)| *kind as i64 == number).map_or(draft.kind, |(kind, _)| *kind);
            }
            Place::Day => draft.begin_at(moment(number, wall(draft.alarm).1)),
            Place::Start => draft.begin_at(moment(wall(draft.alarm).0, number)),
            Place::End => draft.end_at(number),
            Place::Repeat => {
                draft.repeat = number;
                if number == WEEKDAYS && draft.days == 0 {
                    // day 0 was a Thursday
                    draft.days = 1 << (wall(draft.alarm).0 + 3).rem_euclid(7);
                }
            }
            Place::Weekday(day) => draft.days = draft.days & !(1 << day) | u8::from(number != 0) << day,
            Place::Count => draft.count = number,
            Place::Standby => draft.standby = number != 0,
            Place::Plugin => draft.plugin = plugin.unwrap_or_default(),
            Place::Configured => draft.tracks = if number != 0 { Tracks::CONFIGURED } else { Tracks::STANDARD },
            Place::Track(bit) => {
                let tracks = draft.tracks.0 & !bit | if number != 0 { bit } else { 0 };
                draft.tracks = Tracks(tracks);
            }
            Place::Before | Place::After => {}
        }
    }

    pub(super) fn reminder(&self) -> String {
        self.edited.as_ref().map_or(String::new(), |edited| edited.draft.message.clone())
    }

    pub(super) fn set_reminder(&mut self, text: &str) {
        self.change_draft(|draft| text.trim().clone_into(&mut draft.message));
    }

    fn change_draft(&mut self, change: impl FnOnce(&mut Draft)) {
        if let Some(edited) = &mut self.edited {
            change(&mut edited.draft);
        }
        self.renew_forms(true);
    }

    pub(super) fn set_timer_channel(&mut self, channel: ChannelId) {
        self.change_draft(|draft| draft.channel = Some(channel));
    }

    pub(super) fn timer_directory(&mut self, dir: PathBuf) -> Vec<Effect> {
        let own = Path::new(&self.settings.get(table::NETWORK_NFS_RECORDINGDIR)) != dir;
        let dir = if own { dir.display().to_string() } else { String::new() };
        self.change_draft(|draft| draft.dir = dir);
        vec![Effect::Draw]
    }

    // --- done ---

    /// The key of a question if the page has changes nobody saved.
    pub(super) fn leave_timer(&mut self) -> Option<Vec<Effect>> {
        let changed = self.edited.as_ref().is_some_and(|edited| edited.id.is_some() && edited.draft != edited.before);
        (changed && self.is_on_timer()).then(|| self.ask_to_keep("bouqueteditor.savechanges?", Keeps::Timer))
    }

    pub(super) fn end_timer(&mut self, keep: bool) -> Vec<Effect> {
        if keep { self.save_timer() } else { self.close_timer() }
    }

    fn close_timer(&mut self) -> Vec<Effect> {
        self.edited = None;
        if self.is_on_timer() { self.pop() } else { Vec::new() }
    }

    pub(super) fn save_timer(&mut self) -> Vec<Effect> {
        let Some(Edited { id, draft, before }) = &self.edited else { return Vec::new() };
        let (id, draft, before, now) = (*id, draft.clone(), before.clone(), self.moment.now);
        let over = if draft.kind == Kind::Record { draft.stop } else { draft.alarm };
        if over <= now && draft.repeat() == Repeat::Once {
            return self.tell_of("timers.past");
        }
        let Some(id) = id else {
            let action = match draft.action() {
                Ok(action) => action,
                Err(what) => {
                    let text = format!("{}: {}", self.text("timers.missing"), self.text(what));
                    return self.tell(&text);
                }
            };
            return self.add_draft(&draft, action);
        };
        let Some(old) = self.schedule.as_ref().and_then(|s| s.timer(id)) else { return self.close_timer() };
        let lead = if old.announce > 0 { old.alarm - old.announce } else { draft.alarm };
        let (channel, start) = old.target().map_or((ChannelId(0), 0), |target| (target.channel, target.epg_start));
        let change = Change {
            announce: draft.alarm - lead,
            alarm: draft.alarm,
            stop: draft.stop,
            repeat: draft.repeat(),
            count: draft.count as u32,
            dir: Some(draft.dir.clone()),
        };
        // a series says nothing about the timer itself
        let is_single = |draft: &Draft| matches!(draft.repeat, 0 | ALL_EPISODES);
        let plain = Draft { repeat: 0, ..before.clone() } == Draft { repeat: 0, ..draft.clone() };
        if !(plain && is_single(&before) && is_single(&draft)) {
            self.change_timer(id, change, Some(draft.tracks));
        }
        let mut effects = self.close_timer();
        match (before.repeat == ALL_EPISODES, draft.repeat == ALL_EPISODES) {
            (false, true) => effects.extend(self.begin_series(&draft.title, channel)),
            (true, false) => self.end_series_of(&draft.title, channel, start),
            _ => {}
        }
        self.timers_changed();
        effects.push(Effect::Draw);
        effects
    }

    fn add_draft(&mut self, draft: &Draft, action: Action) -> Vec<Effect> {
        let is_recording = draft.kind == Kind::Record;
        let lead = if is_recording { ANNOUNCE_RECORDING } else { ANNOUNCE };
        let new = NewTimer {
            stop: if is_recording { draft.stop } else { 0 },
            repeat: draft.repeat(),
            count: draft.count as u32,
            ..NewTimer::once(draft.alarm - lead, draft.alarm, action)
        };
        self.add_unless_conflict(new)
    }

    /// The page of the new timer is done with.
    pub(super) fn timer_was_added(&mut self) -> Vec<Effect> {
        let is_new = self.edited.as_ref().is_some_and(|edited| edited.id.is_none());
        if is_new && self.is_on_timer() { self.close_timer() } else { Vec::new() }
    }

    // --- the options ---

    fn timer_option_lines(&self) -> Vec<Line> {
        let minutes = |name, hint, place| self.value_line(self.named(name, hint), place, Takes::Number(0, 99));
        let on_off = self.on_off();
        let screenings = self.one_of(&[(0, "options.off"), (1, "options.on"), (2, "options.always")]);
        let of = |setting, hint, takes| self.setting_line(setting, hint, takes);
        vec![
            minutes("timersettings.record_safety_time_before", "menu.hint_record_timebefore", Place::Before),
            minutes("timersettings.record_safety_time_after", "menu.hint_record_timeafter", Place::After),
            of(table::RECORDING_ZAP_ON_ANNOUNCE.info(), "menu.hint_record_zap", on_off),
            of(table::ZAPTO_PRE_TIME.info(), "menu.hint_record_zap_pre_time", Takes::Number(0, 10)),
            of(table::TIMER_FOLLOWSCREENINGS.info(), "menu.hint_timer_followscreenings", screenings),
            (self.named("timer.series", "menu.hint_timer_series"), Does::Open(Form::Timer(Page::Series))),
        ]
    }
}

fn repeat_name(number: i64) -> &'static str {
    match number {
        1 => "timerlist.repeat.daily",
        2 => "timerlist.repeat.weekly",
        3 => "timerlist.repeat.biweekly",
        4 => "timerlist.repeat.fourweekly",
        5 => "timerlist.repeat.monthly",
        WEEKDAYS => "timerlist.repeat.weekdays",
        ALL_EPISODES => "timerlist.repeat.byeventdescription",
        _ => "timerlist.repeat.once",
    }
}

/// What a channel is chosen for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Picks {
    /// To start with; true for radio.
    Start(bool),
    Timer,
    /// The same, for radio or not.
    TimerOf(bool),
}
