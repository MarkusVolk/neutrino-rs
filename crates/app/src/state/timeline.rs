//! The programmes of a bouquet side by side on a line of time.

use super::live::time_of_day;
use super::shelves::Shelf;
use super::*;
use nn_epg::Entry;
use nn_ui::{Around, Colour, Command, GridCell, GridRow, GridScreen, Span};

/// The line begins with a full quarter of an hour.
const QUARTER: i64 = 900;
const HALF: i64 = 1800;
/// How many hours are shown at a time.
const HOURS: std::ops::RangeInclusive<i64> = 1..=4;
/// As far as anybody looks ahead, in seconds.
const FAR: i64 = 28 * 86400;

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
        if self.channels.is_empty() || !self.moment.right {
            return self.tell_of("epgviewer.notfound");
        }
        let mut screen = GridScreen::new(self.skin.clone(), self.profile.clone(), self.size);
        screen.set_clock(self.clock());
        let commands = vec![
            Command::new("timer", self.text("timerlist.type.record")).on(Colour::Red),
            Command::new("shelf-before", self.text("timeline.before")).on(Colour::Green),
            Command::new("zap-timer", self.text("timerlist.type.zapto")).on(Colour::Yellow),
            Command::new("shelf-after", self.text("timeline.after")).on(Colour::Blue),
            Command::new("about", self.text("EPGMenu.eventinfo")),
            Command::new("hours", self.text("timeline.hours")),
        ];
        screen.set_commands(self.text("timeline.zap"), self.text("action.options"), commands);
        let mut shelf = self.shelf.clone();
        shelf.go_to(self.current);
        let mut line = Timeline { screen, shelf };
        self.fill_channels(&mut line, self.moment.now);
        self.push(Content::Timeline(Box::new(line)))
    }

    /// Other channels, with the one that is on marked if it is there.
    fn fill_channels(&self, line: &mut Timeline, at: i64) {
        let name = |place: &usize| {
            let channel = self.channels.get(*place).and_then(|id| self.lists.channel(*id));
            GridRow {
                name: channel.map_or(String::new(), |channel| channel.display_name().to_owned()),
                ..GridRow::default()
            }
        };
        line.screen.set_rows(line.shelf.channels().iter().map(name).collect());
        let current = line.shelf.channels().iter().position(|place| *place == self.current);
        line.screen.select(current.unwrap_or(0));
        let group = line.shelf.groups.get(line.shelf.open).map_or("", |group| &group.name);
        line.screen.set_title(format!("{}: {group}", self.text("EPGMenu.epgplus")));
        self.fill_timeline(line, at);
    }

    /// The part of the time with this one in it, and what is sent then.
    pub(super) fn fill_timeline(&self, line: &mut Timeline, at: i64) {
        let now = self.moment.now;
        let lowest = now - now.rem_euclid(QUARTER);
        let length = self.hours * 3600;
        let at = at.clamp(lowest, now + FAR);
        let mut from = line.screen.span().from.max(lowest);
        if !(from..from + length).contains(&at) {
            from = (at - at.rem_euclid(HALF)).max(lowest);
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
            left: format!("{}, {} - {}", self.day(cell.start), time_of_day(cell.start), time_of_day(cell.end)),
            right: cell.title.clone(),
            ways: (cell.start > lowest, true),
            progress: (cell.start <= now && now < cell.end)
                .then(|| ((now - cell.start) * 1000 / (cell.end - cell.start)) as u16),
        });
        line.screen.set_around(around.unwrap_or_default());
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
            let next = beside(&state.programmes.list(id), at, by);
            state.fill_timeline(line, next.unwrap_or(at + by as i64 * HALF));
        })
    }

    pub(super) fn timeline_command(&mut self, name: &str) -> Vec<Effect> {
        match name {
            "timer" | "record" => self.timer_for_shown(true),
            "zap-timer" => self.timer_for_shown(false),
            "about" => self.shown_programme().map(|(id, entry)| self.show_about(id, entry)).unwrap_or_default(),
            "hours" => {
                self.hours = if self.hours == *HOURS.end() { *HOURS.start() } else { self.hours + 1 };
                self.timeline_moved();
                vec![Effect::Draw]
            }
            "shelf-before" | "shelf-after" => self.with_timeline(|state, line| {
                line.shelf.open = line.shelf.beside(if name == "shelf-after" { 1 } else { -1 });
                state.fill_channels(line, line.screen.time());
            }),
            _ => Vec::new(),
        }
    }

    pub(super) fn programme_in(&self, line: &Timeline) -> Option<(ChannelId, Entry)> {
        let id = *self.channels.get(line.channel()?)?;
        let start = line.screen.selected_cell()?.start;
        Some((id, self.programmes.list(id).into_iter().find(|entry| entry.start == start)?))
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
}
