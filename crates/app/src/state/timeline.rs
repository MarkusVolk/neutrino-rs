//! The programmes of a bouquet side by side on a line of time.

use super::live::time_of_day;
use super::media::Aim;
use super::shelves::Shelf;
use super::*;
use nn_epg::Entry;
use nn_ui::{Around, Colour, Command, GridCell, GridRow, GridScreen, Span};

/// The line begins with a full quarter of an hour.
const QUARTER: i64 = 900;
const HALF: i64 = 1800;
const DAY: i64 = 86400;
/// How many hours are shown at a time.
const HOURS: std::ops::RangeInclusive<i64> = 1..=4;
/// As far as anybody looks ahead, in seconds.
const FAR: i64 = 28 * DAY;

pub(crate) struct Timeline {
    pub screen: GridScreen,
    shelf: Shelf,
}

impl Timeline {
    /// The place of the marked channel among all.
    fn channel(&self) -> Option<usize> {
        self.shelf.channels().get(self.screen.selected()).copied()
    }
}

/// Without a guide there may still be a gap that ends.
fn beside(list: &[Entry], at: i64, by: isize) -> Option<i64> {
    if by > 0 {
        return list.iter().map(|entry| entry.start).filter(|start| *start > at).min();
    }
    let current = list.iter().find(|entry| entry.start <= at && at < entry.end()).map_or(at, |entry| entry.start);
    list.iter().map(|entry| entry.start).filter(|start| *start < current).max()
}

impl State {
    pub(super) fn show_timeline(&mut self) -> Vec<Effect> {
        self.show_timeline_at(self.current, self.moment.now)
    }

    /// The timeline with the list of one channel behind the same key, if the viewer wants it at all.
    pub(super) fn show_guide(&mut self) -> Vec<Effect> {
        if self.settings.get(table::EVENTLIST_EPGPLUS) && self.moment.right {
            return self.show_timeline();
        }
        self.show_events(self.current)
    }

    /// From the timeline to the list of the marked channel or back; the programme stays marked.
    pub(super) fn turn_guide(&mut self) -> Vec<Effect> {
        let marked = self.shown_programme().map(|(_, entry)| entry.start);
        let (channel, is_line) = match self.layers.last().map(|layer| &layer.content) {
            Some(Content::Timeline(line)) => (line.channel(), true),
            Some(Content::Events(events)) if !events.is_search() => (Some(events.channel), false),
            _ => return Vec::new(),
        };
        let Some(channel) = channel else { return Vec::new() };
        if !is_line && !self.moment.right {
            return Vec::new();
        }
        let mut effects = self.pop();
        if is_line {
            effects.extend(self.show_events(channel));
            self.mark_event(marked);
        } else {
            let now = self.moment.now;
            // what is on is marked by the time of now
            let is_on =
                self.programmes.now_next(self.channels[channel], now).current.map(|entry| entry.start) == marked;
            effects.extend(self.show_timeline_at(channel, marked.filter(|_| !is_on).unwrap_or(now)));
        }
        effects
    }

    /// With this channel and time marked.
    fn show_timeline_at(&mut self, channel: usize, at: i64) -> Vec<Effect> {
        if self.channels.is_empty() || !self.moment.right {
            return self.tell_of("epgviewer.notfound");
        }
        let mut screen = GridScreen::new(self.skin.clone(), self.profile.clone(), self.size);
        screen.set_clock(self.clock());
        let mut shelf = self.shelf.clone();
        shelf.go_to(channel);
        let mut line = Timeline { screen, shelf };
        self.fill_channels(&mut line, channel, at);
        self.push(Content::Timeline(Box::new(line)))
    }

    /// Other channels, with this one marked if it is there.
    fn fill_channels(&self, line: &mut Timeline, marked: usize, at: i64) {
        let name = |place: &usize| {
            let channel = self.channels.get(*place).and_then(|id| self.lists.channel(*id));
            GridRow {
                name: channel.map_or(String::new(), |channel| channel.display_name().to_owned()),
                ..GridRow::default()
            }
        };
        line.screen.set_rows(line.shelf.channels().iter().map(name).collect());
        let marked = line.shelf.channels().iter().position(|place| *place == marked);
        line.screen.select(marked.unwrap_or(0));
        let group = line.shelf.groups.get(line.shelf.open).map_or("", |group| &group.name);
        line.screen.set_title(format!("{}: {group}", self.text("EPGMenu.epgplus")));
        self.fill_timeline(line, at);
    }

    /// The part of the time with this one in it, and what is sent then.
    pub(super) fn fill_timeline(&self, line: &mut Timeline, at: i64) {
        let now = self.moment.now;
        let lowest = now - now.rem_euclid(QUARTER);
        let length = self.hours * 3600;
        let earliest = lowest - self.settings.get(table::EPG_OLD_EVENTS).max(0) * 3600;
        let shown = line.screen.span();
        // it goes along with the time, unless the viewer looks at what was before
        let since = shown.now - shown.now.rem_euclid(QUARTER);
        let least = if shown.from >= since && at >= since { lowest } else { earliest };
        let at = at.clamp(least, now + FAR);
        let mut from = shown.from.max(least);
        if !(from..from + length).contains(&at) {
            from = (at - at.rem_euclid(HALF)).max(if at < lowest { earliest } else { lowest });
        }
        let to = from + length;
        let step = if self.hours > 2 { 2 * HALF } else { HALF };
        // full hours by the clock of the viewer, not by that of the world
        let first = from + (-i64::from(nn_hal::local_time(from).minute) * 60).rem_euclid(HALF);
        let starts = std::iter::once(from).chain((0..).map(|n| first + n * step).take_while(|time| *time < to));
        let mut marks: Vec<_> = starts.map(|time| (time, time_of_day(time))).collect();
        marks.dedup();
        marks[0].1 = format!("{} {}", self.day(from), marks[0].1);
        line.screen.set_span(Span { from, to, now, marks });
        line.screen.set_time(at);
        line.screen.set_marked(line.shelf.channels().iter().position(|place| *place == self.current));
        for row in line.screen.shown() {
            let Some(&id) = line.shelf.channels().get(row).and_then(|place| self.channels.get(*place)) else { break };
            let list = self.programmes.list(id);
            let shown = list.iter().filter(|entry| entry.end() > from && entry.start < to);
            let cell = |entry: &Entry| GridCell {
                start: entry.start,
                end: entry.end(),
                title: entry.title.clone(),
                symbol: self.timer_symbols(id, entry).first().copied(),
            };
            line.screen.set_cells(row, shown.map(cell).collect());
        }
        let around = line.screen.selected_cell().map(|cell| Around {
            left: format!(
                "{}, {}, {} - {}",
                self.day(cell.start),
                self.date(cell.start),
                time_of_day(cell.start),
                time_of_day(cell.end)
            ),
            right: cell.title.clone(),
            ways: (cell.start > earliest, true),
            progress: (cell.start <= now && now < cell.end)
                .then(|| ((now - cell.start) * 1000 / (cell.end - cell.start)) as u16),
        });
        line.screen.set_around(around.unwrap_or_default());
        self.name_keys(line);
    }

    /// OK is for the programme where it cannot be for the channel.
    fn name_keys(&self, line: &mut Timeline) {
        let mut commands = vec![
            Command::new("timer", self.text("timerlist.type.record")).on(Colour::Red),
            Command::new("shelf-before", self.text("timeline.before")).on(Colour::Green),
            Command::new("zap-timer", self.text("timerlist.type.zapto")).on(Colour::Yellow),
            Command::new("shelf-after", self.text("timeline.after")).on(Colour::Blue),
            Command::new("about", self.text("EPGMenu.eventinfo")),
            Command::new("day-before", self.text("web.epg.prev_day")),
            Command::new("day-after", self.text("web.epg.next_day")),
            Command::new("hours", self.text("timeline.hours")),
        ];
        let entry = self.programme_in(line).map(|(_, entry)| entry).filter(|entry| self.may_be_online(entry));
        if entry.is_some() {
            commands.push(Command::new("online", self.text("online.watch")));
        }
        let confirm = match entry {
            Some(entry) if entry.end() <= self.moment.now => "online.watch",
            Some(entry) if entry.start > self.moment.now => "online.or_zap",
            _ => "timeline.zap",
        };
        line.screen.set_commands(self.text(confirm), self.text("action.options"), commands);
    }

    fn with_timeline(&mut self, change: impl FnOnce(&Self, &mut Timeline)) -> Vec<Effect> {
        self.with_top(|state, content| {
            if let Content::Timeline(line) = content {
                change(state, line);
            }
        });
        vec![Effect::Draw]
    }

    pub(super) fn timeline_moved(&mut self) {
        self.with_timeline(|state, line| state.fill_timeline(line, line.screen.time()));
    }

    /// The programme before or after the marked one. Without one it goes on by half an hour.
    pub(super) fn step_in_timeline(&mut self, by: isize) -> Vec<Effect> {
        self.with_timeline(|state, line| {
            let at = line.screen.time();
            let Some(&id) = line.channel().and_then(|place| state.channels.get(place)) else { return };
            let (list, now) = (state.programmes.list(id), state.moment.now);
            let next = beside(&list, at, by);
            let is_on =
                |start: &i64| list.iter().any(|entry| entry.start == *start && *start <= now && now < entry.end());
            let next = next.map(|start| if is_on(&start) { now } else { start });
            let step = at + by as i64 * HALF;
            // what was before is only known where there is a programme
            let step = if by < 0 { step.max(at.min(now)) } else { step };
            state.fill_timeline(line, next.unwrap_or(step));
        })
    }

    /// To the same time of another day.
    pub(super) fn turn_day(&mut self, by: i64) -> Vec<Effect> {
        self.with_timeline(|state, line| {
            let span = line.screen.span();
            // the marked programme may have begun before
            let at = line.screen.time().max(span.from) + by * DAY;
            state.fill_timeline(line, at);
        })
    }

    pub(super) fn timeline_command(&mut self, name: &str) -> Vec<Effect> {
        match name {
            "timer" | "record" => self.timer_for_shown(true),
            "zap-timer" => self.timer_for_shown(false),
            "online" => self.look_online(Aim::Watch),
            "about" => self.shown_programme().map(|(id, entry)| self.show_about(id, entry)).unwrap_or_default(),
            "hours" => {
                self.hours = if self.hours == *HOURS.end() { *HOURS.start() } else { self.hours + 1 };
                self.timeline_moved();
                vec![Effect::Draw]
            }
            "day-before" => self.turn_day(-1),
            "day-after" => self.turn_day(1),
            "shelf-before" | "shelf-after" => self.with_timeline(|state, line| {
                line.shelf.open = line.shelf.beside(if name == "shelf-after" { 1 } else { -1 });
                state.fill_channels(line, state.current, line.screen.time());
            }),
            _ => Vec::new(),
        }
    }

    pub(super) fn programme_in(&self, line: &Timeline) -> Option<(ChannelId, Entry)> {
        let id = *self.channels.get(line.channel()?)?;
        let start = line.screen.selected_cell()?.start;
        Some((id, self.programmes.list(id).into_iter().find(|entry| entry.start == start)?))
    }

    /// Goes to the channel, or plays what is over or there already.
    pub(super) fn choose_in_timeline(&mut self) -> Vec<Effect> {
        let now = self.moment.now;
        match self.shown_programme().filter(|(_, entry)| self.may_be_online(entry)) {
            Some((_, entry)) if entry.end() <= now => self.look_online(Aim::Watch),
            Some((_, entry)) if entry.start > now => self.look_online(Aim::OrZap),
            _ => self.zap_in_timeline(),
        }
    }

    /// The window stays open.
    pub(super) fn zap_in_timeline(&mut self) -> Vec<Effect> {
        let Some(Content::Timeline(line)) = self.layers.last().map(|layer| &layer.content) else { return Vec::new() };
        let place = line.channel().filter(|at| *at != self.current && self.can_zap(self.channels[*at]));
        let (Some(place), shelf) = (place, line.shelf.clone()) else { return Vec::new() };
        self.home = shelf;
        let mut effects = self.zap_to(place);
        self.timeline_moved();
        effects.push(Effect::Draw);
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{state, with_programmes};
    use super::*;

    #[test]
    fn the_line_is_seen_again_after_a_film() {
        let Some(mut s) = state("timeline-film") else { return };
        let now = 1_798_836_450;
        s.tick(Moment { now, right: true });
        s.start();
        with_programmes(&mut s, 0, &[(now - 600, 1200, "First")]);
        s.show_timeline();
        s.play_online(&crate::online::Hit::default());
        assert!(!matches!(s.top(), Some(Content::Timeline(_))) && s.film.is_some());
        let effects = s.leave_film();
        assert!(matches!(s.top(), Some(Content::Timeline(_))) && s.film.is_none());
        assert!(effects.contains(&Effect::Draw));
        // and then live TV as ever
        s.act(Action::Back);
        assert!(s.top().is_none());
        s.act(Action::Confirm);
        assert!(!matches!(s.top(), None | Some(Content::Timeline(_))));
    }

    #[test]
    fn moving_along_the_time() {
        let Some(mut s) = state("timeline") else { return };
        // 20:47:30 in the world
        let now = 1_798_836_450;
        s.tick(Moment { now, right: true });
        s.start();
        let two_days = now + 2 * 86400;
        with_programmes(&mut s, 0, &[(now - 600, 1200, "First"), (now + 600, 5400, "Second"), (two_days, 60, "Late")]);
        s.show_timeline();
        let shown = |s: &State| {
            let Some(Content::Timeline(line)) = s.top() else { panic!("no line") };
            let title = line.screen.selected_cell().map(|cell| cell.title.clone()).unwrap_or_default();
            assert!((line.screen.span().from..line.screen.span().to).contains(&line.screen.time()));
            (title, line.screen.span().clone())
        };
        let (title, span) = shown(&s);
        assert_eq!((title.as_str(), span.now - span.from, span.to - span.from), ("First", 150, 7200));
        assert_eq!(s.shown_programme().map(|(id, entry)| (id, entry.title)), Some((s.channels[0], "First".into())));
        s.act(Action::Left);
        assert_eq!(shown(&s).0, "First");
        s.act(Action::Right);
        assert_eq!(shown(&s), ("Second".into(), span.clone()));
        s.act(Action::Right);
        let (title, late) = shown(&s);
        assert!(title == "Late" && late.from > span.to);
        s.act(Action::Left);
        s.act(Action::Left);
        assert_eq!(shown(&s), ("First".into(), span.clone()));
        // a channel without a guide
        s.act(Action::Down);
        assert_eq!(shown(&s).0, "");
        s.act(Action::Right);
        s.timeline_command("hours");
        assert_eq!(shown(&s).1.to - shown(&s).1.from, 3 * 3600);
        let before = s.current;
        s.act(Action::Confirm);
        assert!(s.current != before && matches!(s.top(), Some(Content::Timeline(_))));
        s.act(Action::Command("blue".into()));
        shown(&s);
        s.act(Action::Back);
        assert!(s.top().is_none());
    }

    #[test]
    fn what_was_and_what_comes() {
        let Some(mut s) = state("timeline_past") else { return };
        let now = 1_798_836_450;
        s.tick(Moment { now, right: true });
        s.start();
        let old = now - 5 * 3600;
        with_programmes(&mut s, 1, &[(old, 3600, "Old"), (now - 600, 1200, "Now"), (now + 600, 5400, "Next")]);
        s.show_timeline();
        s.act(Action::Down);
        let title = |s: &State| {
            let Some(Content::Timeline(line)) = s.top() else { panic!("no line") };
            assert!((line.screen.span().from..line.screen.span().to).contains(&line.screen.time()));
            line.screen.selected_cell().map(|cell| cell.title.clone()).unwrap_or_default()
        };
        let asks = |effects: &[Effect]| {
            effects.iter().find_map(|effect| match effect {
                Effect::Media(crate::media::Job::Online(id, wanted)) => Some((*id, wanted.title.clone())),
                _ => None,
            })
        };
        s.act(Action::Left);
        assert_eq!(title(&s), "Old");
        // nothing is known from before
        s.act(Action::Left);
        assert_eq!(title(&s), "Old");
        // it stays there as time goes by
        s.tick(Moment { now: now + 1000, right: true });
        assert_eq!(title(&s), "Old");
        s.tick(Moment { now, right: true });
        let (id, wanted) = asks(&s.act(Action::Confirm)).unwrap();
        assert_eq!(wanted, "Old");
        s.media_news(crate::media::News::Online(id, Ok(crate::online::Found::default())));
        assert!(matches!(s.top(), Some(Content::Told(_))));
        s.act(Action::Back);
        s.act(Action::Right);
        assert_eq!(title(&s), "Now");
        s.act(Action::Right);
        // not there yet, so the channel is what remains
        let (id, wanted) = asks(&s.act(Action::Confirm)).unwrap();
        assert_eq!((wanted.as_str(), s.current), ("Next", 0));
        s.media_news(crate::media::News::Online(id, Ok(crate::online::Found::default())));
        assert!(s.current == 1 && matches!(s.top(), Some(Content::Timeline(_))));
    }

    #[test]
    fn one_key_for_both() {
        let Some(mut s) = state("guide_key") else { return };
        let now = 1_798_836_450;
        s.tick(Moment { now, right: true });
        s.start();
        with_programmes(&mut s, 1, &[(now - 600, 1200, "Now"), (now + 600, 5400, "Next")]);
        let press = |s: &mut State| s.act(Action::Command("epg".into()));
        let title = |s: &State| s.shown_programme().map_or(String::new(), |(_, entry)| entry.title);
        press(&mut s);
        assert!(matches!(s.top(), Some(Content::Timeline(_))));
        s.act(Action::Down);
        s.act(Action::Right);
        assert_eq!(title(&s), "Next");
        press(&mut s);
        assert!(matches!(s.top(), Some(Content::Events(_))));
        assert_eq!(title(&s), "Next");
        press(&mut s);
        assert!(matches!(s.top(), Some(Content::Timeline(_))));
        assert_eq!(title(&s), "Next");
        s.act(Action::Back);
        assert!(s.top().is_none());
        // without the timeline it is the list as before
        s.settings.set(table::EVENTLIST_EPGPLUS, false);
        press(&mut s);
        assert!(matches!(s.top(), Some(Content::Events(_))));
    }

    #[test]
    fn day_by_day() {
        let Some(mut s) = state("timeline_days") else { return };
        let now = 1_798_836_450;
        s.tick(Moment { now, right: true });
        s.start();
        let day = |by: i64, title: &'static str| (now + by * DAY - 600, 3600, title);
        let days = [day(-7, "Last week"), day(-1, "Yesterday"), day(0, "Today"), day(1, "Tomorrow")];
        with_programmes(&mut s, 0, &days);
        s.show_timeline();
        let title = |s: &State| s.shown_programme().map_or(String::new(), |(_, entry)| entry.title);
        for wanted in ["Yesterday", ""] {
            s.act(Action::SeekBack);
            assert_eq!(title(&s), wanted);
        }
        for wanted in ["Yesterday", "Today", "Tomorrow"] {
            s.act(Action::SeekForward);
            assert_eq!(title(&s), wanted);
        }
        // not further than the guide is kept
        for _ in 0..12 {
            s.timeline_command("day-before");
        }
        let Some(Content::Timeline(line)) = s.top() else { panic!("no line") };
        assert_eq!(line.screen.time(), now - 150 - 7 * DAY);
        assert_eq!(title(&s), "Last week");
    }
}
