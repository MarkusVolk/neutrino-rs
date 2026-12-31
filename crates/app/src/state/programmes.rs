//! The programmes of a channel as a list, and all about one of them.

use super::finder::Finder;
use super::live::{progress, time_of_day};
use super::{Content, Effect, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_epg::{Entry, Event};
use nn_ui::{Around, Colour, Command, Details, DetailsScreen, EventRow, EventsScreen};

pub(crate) struct Events {
    pub screen: EventsScreen,
    /// Its place in the list of channels.
    pub channel: usize,
    entries: Vec<(ChannelId, Entry)>,
    by_title: bool,
    /// The list has what was found by it, from any channel.
    pub(super) finder: Option<Finder>,
}

pub(crate) struct About {
    pub screen: DetailsScreen,
    channel: ChannelId,
    entry: Entry,
    /// It was on when it was opened, so what follows it takes its place.
    live: bool,
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// The texts of the genres by the upper half of their number, and how many parts each has.
const GENRES: [(&str, u8); 10] = [
    ("MOVIE", 9),
    ("NEWS", 5),
    ("SHOW", 4),
    ("SPORTS", 12),
    ("CHILDRENs_PROGRAMMES", 6),
    ("MUSIC_DANCE", 7),
    ("ARTS", 12),
    ("SOCIAL_POLITICAL", 4),
    ("DOCUS_MAGAZINES", 8),
    ("TRAVEL_HOBBIES", 8),
];

/// The key of its text.
pub fn genre(content: u8) -> String {
    let (kind, part) = (content >> 4, content & 0xf);
    let known = usize::from(kind).checked_sub(1).and_then(|at| GENRES.get(at));
    known.map_or("GENRE.UNKNOWN".to_owned(), |(name, parts)| {
        format!("GENRE.{name}.{}", if part < *parts { part } else { 0 })
    })
}

/// Short and long text. The long one often begins with the short one, or with it but for the name of the episode.
fn texts(short: String, long: String) -> (String, String) {
    if long.is_empty() || short.is_empty() {
        return (short, long);
    }
    if let Some((episode, rest)) = short.split_once(". ")
        && !rest.is_empty()
        && long.starts_with(rest)
    {
        return (String::new(), format!("{episode}.\n{long}"));
    }
    if long.starts_with(&short) { (String::new(), long) } else { (short, long) }
}

impl Events {
    pub(super) fn name(&self, state: &State) -> String {
        if let Some(finder) = &self.finder {
            return state.find_title(finder);
        }
        let channel = state.lists.channel(state.channels[self.channel]);
        channel.map_or(String::new(), |channel| channel.display_name().to_owned())
    }
}

impl State {
    pub(super) fn day(&self, at: i64) -> String {
        let weekday = nn_hal::local_time(at).weekday;
        self.text(&format!("date.{}", WEEKDAYS[usize::from(weekday)])).trim().to_owned()
    }

    pub(super) fn date(&self, at: i64) -> String {
        let time = nn_hal::local_time(at);
        let month = format!("date.{}", MONTHS[usize::from(time.month) - 1]);
        format!("{:02}. {}", time.day, self.text(&month).trim())
    }

    /// Lets something change the topmost screen with all else at hand.
    pub(super) fn with_top(&mut self, change: impl FnOnce(&Self, &mut Content)) {
        if let Some(mut layer) = self.layers.pop() {
            change(self, &mut layer.content);
            self.layers.push(layer);
        }
    }

    // --- the list ---

    pub(super) fn show_events(&mut self, channel: usize) -> Vec<Effect> {
        self.push_events(channel, None)
    }

    pub(super) fn push_events(&mut self, channel: usize, finder: Option<Finder>) -> Vec<Effect> {
        if channel >= self.channels.len() {
            return Vec::new();
        }
        let (skin, profile) = (self.skin.clone(), self.profile.clone());
        let mut screen = EventsScreen::new(skin, profile, self.size, self.viewing.about);
        screen.set_clock(self.clock());
        let mut events = Events { screen, channel, entries: Vec::new(), by_title: false, finder };
        self.fill_events(&mut events, false);
        self.push(Content::Events(Box::new(events)))
    }

    /// Reads the guide again. The selection stays on its programme, or goes to the running one.
    fn fill_events(&self, events: &mut Events, stay: bool) {
        let id = self.channels[events.channel];
        let now = self.moment.now;
        let kept = events.entries.get(events.screen.selected()).filter(|_| stay).map(|(_, e)| (e.id, e.start));
        match &events.finder {
            // looking through all of the guide takes its time
            Some(_) if stay && !events.entries.is_empty() => events.entries.sort_by_key(|(_, e)| e.start),
            Some(finder) => events.entries = self.matches_of(finder),
            None => events.entries = self.programmes.list(id).into_iter().map(|entry| (id, entry)).collect(),
        }
        if events.by_title {
            events.entries.sort_by_cached_key(|(_, e)| (e.title.to_lowercase(), e.start));
        }
        let entries = &events.entries;
        let is_on = |entry: &Entry| entry.start <= now && now < entry.end();
        let running = entries.iter().position(|(_, e)| is_on(e));
        let next = || entries.iter().position(|(_, e)| e.start > now);
        let kept = kept.and_then(|kept| entries.iter().position(|(_, e)| (e.id, e.start) == kept));
        let selected = kept.or(running).or_else(next).unwrap_or(0);
        let mut rows: Vec<_> =
            entries.iter().map(|(channel, entry)| self.event_row(*channel, entry, is_on(entry))).collect();
        if events.is_search() {
            for (row, (channel, _)) in rows.iter_mut().zip(entries) {
                let name = self.lists.channel(*channel).map_or("", |c| c.display_name());
                row.when = format!("{name}  {}", row.when);
            }
        }
        if rows.is_empty() {
            let text = if events.is_search() { "find.nothing" } else { "epglist.noevents" };
            rows.push(EventRow { title: self.text(text).to_owned(), ..EventRow::default() });
        }
        events.screen.set_title(events.name(self));
        events.screen.set_rows(rows);
        events.screen.select(selected);
        let sort = Command::new("sort", self.text("eventlistbar.eventsort")).on(Colour::Blue);
        let confirm = if entries.is_empty() { "" } else { self.text("EPGMenu.eventinfo") };
        let mut commands = if entries.is_empty() { Vec::new() } else { self.timer_commands() };
        commands.push(sort);
        if !events.is_search() {
            commands.push(Command::new("find", self.text("eventfinder.search")).on(Colour::Green));
            if self.settings.get(table::EVENTLIST_EPGPLUS) {
                commands.push(Command::new("timeline", self.text("EPGMenu.epgplus")));
            }
        }
        events.screen.set_commands(confirm, self.text("action.options"), commands);
        self.fill_selected(events);
    }

    /// The short and the long text.
    pub(super) fn description(&self, entry: &Entry) -> (String, String) {
        let event = self.programmes.event(entry);
        let (short, long) = event.map(|event| self.programmes.texts(&event)).unwrap_or_default();
        texts(short, long)
    }

    /// What is shown about the selected programme.
    fn fill_selected(&self, events: &mut Events) {
        let entry = events.entries.get(events.screen.selected()).map(|(_, entry)| entry);
        let (short, long) = entry.map(|entry| self.description(entry)).unwrap_or_default();
        let about = [short, long].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n");
        events.screen.set_about(if about.is_empty() { self.text("epglist.noevents") } else { &about });
        let name = |by: isize| {
            let id = self.channels[self.beside(events.channel, by)];
            self.lists.channel(id).map_or(String::new(), |c| c.display_name().to_owned())
        };
        let others = self.channels.len() > 1 && !events.is_search();
        let (left, right) = if others { (name(-1), name(1)) } else { Default::default() };
        let progress = entry.and_then(|e| self.passed(e));
        events.screen.set_around(Around { left, right, ways: (others, others), progress });
    }

    /// How much of it is over, if it is on.
    fn passed(&self, entry: &Entry) -> Option<u16> {
        let now = self.moment.now;
        (entry.start <= now && now < entry.end()).then(|| progress(entry, now))
    }

    fn event_row(&self, channel: ChannelId, entry: &Entry, marked: bool) -> EventRow {
        let minutes = (entry.start - self.moment.now) / 60;
        let unit = self.text("unit.short.minute");
        let soon = (1..100).contains(&minutes).then(|| format!("{} {minutes} {unit}", self.text("word.in")));
        EventRow {
            when: format!("{}, {}, {}", self.day(entry.start), time_of_day(entry.start), self.date(entry.start)),
            soon: soon.unwrap_or_default(),
            length: format!("[{} {unit}]", entry.duration / 60),
            title: entry.title.clone(),
            marked,
            symbols: self.timer_symbols(channel, entry),
        }
    }

    fn timer_commands(&self) -> Vec<Command> {
        vec![
            Command::new("timer", self.text("timerlist.type.record")).on(Colour::Red),
            Command::new("zap-timer", self.text("timerlist.type.zapto")).on(Colour::Yellow),
        ]
    }

    /// Sets a timer for the programme the viewer looks at, or takes it back.
    pub(super) fn timer_for_shown(&mut self, record: bool) -> Vec<Effect> {
        let Some((channel, entry)) = self.shown_programme() else { return Vec::new() };
        let is_over = entry.end() <= self.moment.now && self.may_be_online(&entry);
        let has_timer = self.is_to_be_recorded(channel, &entry);
        // what is still to come may be there already
        let is_early =
            entry.start > self.moment.now && self.may_be_online(&entry) && self.settings.get(table::RECORDING_LIBRARY);
        if record && !has_timer && (is_over || is_early || self.is_loading(channel, &entry)) {
            return self.toggle_load(channel, entry);
        }
        self.toggle_timer(channel, &entry, record)
    }

    /// The one the viewer looks at, in a list or alone.
    pub(super) fn shown_programme(&self) -> Option<(ChannelId, Entry)> {
        match &self.layers.last()?.content {
            Content::Events(events) => events.entries.get(events.screen.selected()).cloned(),
            Content::About(about) => Some((about.channel, about.entry.clone())),
            Content::Timeline(line) => self.programme_in(line),
            _ => None,
        }
    }

    /// Marks the programme that begins then.
    pub(super) fn mark_event(&mut self, start: Option<i64>) {
        self.with_top(|state, content| {
            if let Content::Events(events) = content
                && let Some(at) = events.entries.iter().position(|(_, entry)| Some(entry.start) == start)
            {
                events.screen.select(at);
                state.fill_selected(events);
            }
        });
    }

    pub(super) fn events_moved(&mut self) {
        self.with_top(|state, content| {
            if let Content::Events(events) = content {
                state.fill_selected(events);
            }
        });
    }

    pub(super) fn sort_events(&mut self) -> Vec<Effect> {
        self.with_top(|state, content| {
            if let Content::Events(events) = content {
                events.by_title = !events.by_title;
                state.fill_events(events, true);
            }
        });
        vec![Effect::Draw]
    }

    /// The programmes of the channel before or after this one, or the programme before or after this one.
    pub(super) fn turn_page(&mut self, by: isize) -> Vec<Effect> {
        self.with_top(|state, content| match content {
            Content::Events(events) if events.is_search() => {}
            Content::Events(events) => {
                events.channel = state.beside(events.channel, by);
                state.fill_events(events, false);
            }
            Content::About(about) => {
                let (list, at) = state.place(about);
                let to = at.and_then(|at| at.checked_add_signed(by)).and_then(|at| list.into_iter().nth(at));
                if let Some(entry) = to {
                    state.fill_about(about, entry);
                }
            }
            _ => {}
        });
        vec![Effect::Draw]
    }

    pub(super) fn refresh_guide_screens(&mut self) {
        let clock = self.clock();
        self.with_top(|state, content| match content {
            Content::Timeline(line) => {
                line.screen.set_clock(clock);
                state.fill_timeline(line, line.screen.time());
            }
            Content::Events(events) => {
                events.screen.set_clock(clock);
                state.fill_events(events, true);
            }
            Content::Films(list) => list.screen.set_clock(clock),
            Content::FilmWall(wall) => wall.screen.set_clock(clock),
            Content::FilmAbout(screen) | Content::Assistant(screen) => screen.set_clock(clock),
            Content::Facts(told) => told.screen.set_clock(clock),
            Content::Scanning(screen) | Content::Busy(_, screen) => screen.set_clock(clock),
            Content::Code(screen) => screen.set_clock(clock),
            Content::Games(wall) => wall.screen.set_clock(clock),
            Content::Disk(disk) => disk.screen.set_clock(clock),
            Content::Music(screen) | Content::Pictures(screen) | Content::Reel(screen) => screen.set_clock(clock),
            Content::About(about) => {
                about.screen.set_clock(clock);
                let current = state.programmes.now_next(about.channel, state.moment.now).current;
                let entry = current.filter(|_| about.live).unwrap_or_else(|| about.entry.clone());
                state.fill_about(about, entry);
            }
            _ => {}
        });
    }

    // --- one programme ---

    /// All about the selected programme of the list.
    pub(super) fn show_selected(&mut self, index: usize) -> Vec<Effect> {
        let Some(Content::Events(events)) = self.layers.last().map(|l| &l.content) else { return Vec::new() };
        events.entries.get(index).cloned().map(|(channel, entry)| self.show_about(channel, entry)).unwrap_or_default()
    }

    /// All about what is on.
    pub(super) fn show_running(&mut self, channel: usize) -> Vec<Effect> {
        let Some(&id) = self.channels.get(channel) else { return Vec::new() };
        match self.programmes.now_next(id, self.moment.now).current {
            Some(entry) => self.show_about(id, entry),
            None => {
                let text = self.text("epgviewer.notfound").to_owned();
                self.tell(&text)
            }
        }
    }

    pub(super) fn show_about(&mut self, channel: ChannelId, entry: Entry) -> Vec<Effect> {
        let about = self.about(channel, entry);
        self.push(Content::About(Box::new(about)))
    }

    fn about(&self, channel: ChannelId, entry: Entry) -> About {
        let (skin, profile) = (self.skin.clone(), self.profile.clone());
        let mut screen = DetailsScreen::new(skin, profile, self.size, self.large);
        screen.set_clock(self.clock());
        let mut about = About { screen, channel, entry: entry.clone(), live: false };
        self.fill_about(&mut about, entry);
        about
    }

    pub(super) fn change_size(&mut self) -> Vec<Effect> {
        self.large = !self.large;
        self.with_top(|state, content| {
            if let Content::About(about) = content {
                **about = state.about(about.channel, about.entry.clone());
            }
        });
        // another screen stands there now
        self.rearranged = true;
        vec![Effect::Draw, Effect::LargeText(self.large)]
    }

    /// The programmes of the channel and which of them is shown.
    fn place(&self, about: &About) -> (Vec<Entry>, Option<usize>) {
        let list = self.programmes.list(about.channel);
        let at = list.iter().position(|e| (e.id, e.start) == (about.entry.id, about.entry.start));
        (list, at)
    }

    fn fill_about(&self, about: &mut About, entry: Entry) {
        about.live = self.passed(&entry).is_some();
        about.entry = entry;
        let entry = &about.entry;
        let mut commands = self.timer_commands();
        if self.may_be_online(entry) {
            commands.push(Command::new("online", self.text("online.watch")).on(Colour::Green));
        }
        commands.push(Command::new("large", self.text("action.large_text")));
        about.screen.set_commands(self.text("messagebox.back"), self.text("action.options"), commands);
        let (list, at) = self.place(about);
        let event = self.programmes.event(entry).unwrap_or_default();
        let (short, long) = self.programmes.texts(&event);
        let (summary, mut text) = texts(short, long);
        if summary.is_empty() && text.is_empty() {
            text = self.text("epgviewer.nodetailed").to_owned();
        }
        if !text.is_empty() {
            text.push('\n');
        }
        for line in self.facts(entry, &event) {
            text.push('\n');
            text.push_str(&line);
        }
        let again: Vec<_> = list
            .iter()
            .filter(|e| e.title == entry.title && e.start > self.moment.now && e.start != entry.start)
            .collect();
        if !again.is_empty() {
            text.push_str(&format!("\n\n{}:", self.text("epgviewer.More_Screenings")));
        }
        for e in again {
            text.push_str(&format!("\n{} {} {}", self.day(e.start), self.date(e.start), time_of_day(e.start)));
        }
        let around = Around {
            left: format!("{} - {}", time_of_day(entry.start), time_of_day(entry.end())),
            right: format!("{}, {}", self.day(entry.start), self.date(entry.start)),
            ways: (at.is_some_and(|at| at > 0), at.is_some_and(|at| at + 1 < list.len())),
            progress: self.passed(entry),
        };
        about.screen.set(Details { title: entry.title.clone(), summary, text, around });
    }

    fn facts(&self, entry: &Entry, event: &Event) -> Vec<String> {
        let fact = |name: &str, value: String| format!("{}: {value}", self.text(name));
        let mut facts = Vec::new();
        if event.age() > 0 {
            facts.push(fact("epgviewer.age_rating", event.age().to_string()));
        }
        facts.push(fact("epgviewer.length", (entry.duration / 60).to_string()));
        let sound = event.components.iter().filter(|c| matches!(c.content, 2 | 4) && !c.text.is_empty());
        let sound: Vec<_> = sound.map(|c| c.text.as_str()).collect();
        if !sound.is_empty() {
            facts.push(fact("epgviewer.audio", sound.join(", ")));
        }
        if event.content != 0 {
            facts.push(fact("epgviewer.genre", self.text(&genre(event.content)).to_owned()));
        }
        facts
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn texts_that_say_the_same_twice() {
        let both = |short: &str, long: &str| texts(short.into(), long.into());
        let (none, long) = (String::new(), "A trip begins. It rains.".to_owned());
        assert_eq!(both("A trip begins.", &long), (none.clone(), long.clone()));
        assert_eq!(both("Part 2. A trip begins.", &long), (none.clone(), format!("Part 2.\n{long}")));
        assert_eq!(both("Film. 2025", &long), ("Film. 2025".into(), long.clone()));
        assert_eq!(both("", &long), (none.clone(), long));
        assert_eq!(both("Film", ""), ("Film".into(), none));
    }

    #[test]
    fn genres() {
        assert_eq!(genre(0x14), "GENRE.MOVIE.4");
        assert_eq!(genre(0x4f), "GENRE.SPORTS.0");
        assert_eq!(genre(0xa7), "GENRE.TRAVEL_HOBBIES.7");
        assert_eq!(genre(0x05), "GENRE.UNKNOWN");
        assert_eq!(genre(0xf1), "GENRE.UNKNOWN");
    }
}
