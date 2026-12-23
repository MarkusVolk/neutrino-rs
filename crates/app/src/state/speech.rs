//! What is read aloud: what has changed on the screen since the last time.

use super::{Content, Effect, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_ui::{EventRow, MenuScreen, Row, WallScreen};
use std::time::Duration;

/// While the volume is being changed only the last one is said.
const VOLUME_DELAY: Duration = Duration::from_millis(600);

/// What a window says of itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Spoken {
    title: String,
    /// The shelf of a wall.
    group: String,
    /// What is selected.
    focus: String,
}

#[derive(Debug, Default)]
pub(super) struct Speech {
    /// How many windows were open, and what the topmost said.
    window: Option<(usize, Spoken)>,
    /// How often channels were changed then, and the channel.
    channel: (u64, Option<ChannelId>),
    volume: u8,
    muted: bool,
    /// It was switched on or off.
    switched: bool,
    was_on: bool,
}

/// Sentences, one after the other.
fn joined<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(". ")
}

fn row(row: &Row) -> String {
    let name = if row.number == 0 { row.name.clone() } else { format!("{} {}", row.number, row.name) };
    joined([name.as_str(), &row.event])
}

fn event(row: &EventRow) -> String {
    joined([row.title.as_str(), &row.when])
}

impl State {
    /// Holding a key does it, so it has to work without seeing.
    pub(super) fn toggle_speech(&mut self) -> Vec<Effect> {
        let on = !self.settings.get(table::SPEECH_ENABLED);
        self.settings.set(table::SPEECH_ENABLED, on);
        self.speech.switched = true;
        let mut effects = Vec::new();
        // whoever needs this is helped by that, too
        if on && !self.settings.get(table::AUDIO_DESCRIPTION) {
            self.settings.set(table::AUDIO_DESCRIPTION, true);
            effects = self.setting_changed(table::AUDIO_DESCRIPTION.info().key);
        }
        effects.push(Effect::SaveSettings);
        effects
    }

    /// What there is to say, and how long to wait for something newer. To be asked when all is done and drawn.
    pub fn next_words(&mut self) -> Option<(String, Duration)> {
        let on = self.settings.get(table::SPEECH_ENABLED);
        if std::mem::take(&mut self.speech.switched) {
            self.look_around();
            return Some((self.text(if on { "speech.on" } else { "speech.off" }).to_owned(), Duration::ZERO));
        }
        if !on {
            self.speech.was_on = false;
            return None;
        }
        let mut before = std::mem::take(&mut self.speech);
        if !before.was_on {
            // it begins with what is there, but not with the volume
            before = Speech { volume: self.volume, muted: self.is_muted(), ..Speech::default() };
        }
        self.look_around();
        let now = &self.speech;
        if self.is_in_standby() {
            return None;
        }
        let said = match (&before.window, &now.window) {
            (Some((_, old)), Some((_, new))) if before.window == now.window || old == new => String::new(),
            (Some((depth, old)), Some((now, new))) if depth == now && old.title == new.title => {
                let group = if old.group == new.group { "" } else { &new.group };
                joined([group, &new.focus])
            }
            (_, Some((_, new))) => joined([new.title.as_str(), &new.group, &new.focus]),
            (_, None) => String::new(),
        };
        if !said.is_empty() {
            return Some((said, Duration::ZERO));
        }
        if now.channel != before.channel {
            return self.channel_said().map(|text| (text, Duration::ZERO));
        }
        if now.muted != before.muted {
            let text = self.text(if now.muted { "speech.muted" } else { "speech.unmuted" });
            return Some((text.to_owned(), Duration::ZERO));
        }
        let volume = || self.text("speech.volume").replace("%d", &now.volume.to_string());
        (now.volume != before.volume).then(|| (volume(), VOLUME_DELAY))
    }

    fn look_around(&mut self) {
        let window = self.spoken().map(|spoken| (self.layers.len() + self.over.len(), spoken));
        let channel = (self.zaps, self.current());
        self.speech =
            Speech { window, channel, volume: self.volume, muted: self.is_muted(), switched: false, was_on: true };
    }

    fn channel_said(&self) -> Option<String> {
        let id = *self.channels.get(self.current)?;
        let channel = self.lists.channel(id)?;
        let now = self.programmes.now_next(id, self.moment.now).current;
        let name = format!("{}, {}", channel.number, channel.display_name());
        Some(joined([name.as_str(), now.as_ref().map_or("", |now| &now.title)]))
    }

    fn spoken(&self) -> Option<Spoken> {
        if self.is_away() || self.has_page() {
            return None;
        }
        let empty = || self.text("speech.empty").to_owned();
        let of_menu = |screen: &MenuScreen| {
            let item = screen.selected().and_then(|at| screen.items().get(at));
            let focus = item.map_or_else(empty, |item| match item.value.as_str() {
                "" => item.name.clone(),
                value => format!("{}: {value}", item.name),
            });
            Spoken { title: screen.title().to_owned(), focus, ..Spoken::default() }
        };
        let of_wall = |title: &str, screen: &WallScreen| {
            let tile = screen.selected().and_then(|at| screen.tiles().nth(at));
            let (group, focus) =
                tile.map_or_else(|| ("", empty()), |(shelf, tile)| (shelf, joined([&*tile.caption, &tile.line])));
            Spoken { title: title.to_owned(), group: group.to_owned(), focus }
        };
        let of_list = |title: String, focus: Option<String>| Spoken {
            title,
            focus: focus.unwrap_or_else(empty),
            ..Spoken::default()
        };
        let of_window = |title: &str, focus: String| Spoken { title: title.to_owned(), focus, ..Spoken::default() };
        if let Some(over) = self.over.last() {
            let focus = if over.has_answer { over.screen.answer().to_owned() } else { String::new() };
            return Some(of_window(&joined([over.screen.title(), over.screen.text()]), focus));
        }
        Some(match &self.layers.last()?.content {
            Content::Info(_) | Content::Player(_) => return None,
            Content::Choice { screen, .. }
            | Content::Menu { screen, .. }
            | Content::Page { screen, .. }
            | Content::Form { screen, .. } => of_menu(screen),
            Content::Channels => {
                of_list(self.list.title().to_owned(), self.list.rows().get(self.list.selected()).map(row))
            }
            Content::Shelves { screen, .. } | Content::Edit { screen, .. } => {
                let name = screen.rows().get(screen.selected()).map(|row| row.name.clone());
                of_list(screen.title().to_owned(), name)
            }
            Content::Music(screen) | Content::Pictures(screen) | Content::Reel(screen) => {
                of_list(screen.title().to_owned(), screen.rows().get(screen.selected()).map(row))
            }
            Content::Disk(disk) => {
                let screen = &disk.screen;
                let name = screen.rows().get(screen.selected()).map(|row| row.name.clone());
                of_list(screen.title().to_owned(), name)
            }
            Content::Events(events) => {
                of_list(events.name(self), events.screen.rows().get(events.screen.selected()).map(event))
            }
            Content::Timeline(line) => {
                let screen = &line.screen;
                let row = screen.rows().get(screen.selected());
                let told = |row: &nn_ui::GridRow| match screen.selected_cell() {
                    Some(cell) => joined([row.name.as_str(), &cell.title, &super::live::time_of_day(cell.start)]),
                    None => row.name.clone(),
                };
                of_list(screen.title().to_owned(), row.map(told))
            }
            Content::Films(list) => {
                let title = self.films_title();
                of_list(title, list.screen.rows().get(list.screen.selected()).map(event))
            }
            Content::FilmWall(wall) => of_wall(wall.name().unwrap_or(self.text("moviebrowser.head")), &wall.screen),
            Content::Games(wall) => of_wall(self.text("mainmenu.games"), &wall.screen),
            Content::About(about) => of_details(about.screen.details()),
            Content::FilmAbout(screen) | Content::Assistant(screen) => of_details(screen.details()),
            Content::Facts(told) => of_window(told.screen.title(), told.screen.text()),
            // these change all the time
            Content::Scanning(screen) | Content::Busy(_, screen) => of_window(screen.title(), String::new()),
            Content::Photo(screen) => {
                let name = screen.path().and_then(|path| path.file_name());
                of_window("", name.map(|name| name.to_string_lossy().into_owned()).unwrap_or_default())
            }
            Content::Code(screen) => of_window(screen.title(), String::new()),
            Content::Teletext(_) => of_window(self.text("usermenu.item_vtxt"), String::new()),
            Content::Terminal(screen) => of_window(screen.title(), String::new()),
            Content::Input(screen)
            | Content::Search(screen)
            | Content::Line(screen)
            | Content::Value { screen, .. }
            | Content::Named { screen, .. }
            | Content::Write { screen, .. }
            | Content::Number { screen, .. } => {
                let text = screen.text();
                let hides = screen.is_masked() && !text.is_empty();
                of_window(screen.title(), if hides { self.text("speech.hidden").to_owned() } else { text })
            }
            Content::Hint { screen, .. } => of_window(&joined([screen.title(), screen.text()]), String::new()),
            Content::Panel { screen, .. } => of_window(screen.title(), String::new()),
            Content::Progress { screen, .. } => of_window(screen.title(), String::new()),
            Content::Message { screen, .. }
            | Content::Ask { screen, .. }
            | Content::Discard(screen)
            | Content::Keep(_, screen)
            | Content::Notice(screen)
            | Content::Told(screen) => of_window(&joined([screen.title(), screen.text()]), screen.answer().to_owned()),
        })
    }
}

fn of_details(details: &nn_ui::Details) -> Spoken {
    let focus = joined([details.summary.as_str(), &details.text]);
    Spoken { title: details.title.clone(), focus, ..Spoken::default() }
}

#[cfg(test)]
mod tests {
    use super::super::quick::Order;
    use super::super::tests::state;
    use super::*;
    use nn_ui::{Action, MenuItem};

    fn said(s: &mut State) -> Option<String> {
        s.next_words().map(|(text, _)| text)
    }

    #[test]
    fn a_menu_is_read_aloud() {
        let Some(mut s) = state("speech-menu") else { return };
        s.start();
        let entries = || {
            let entry = |name: &str, value: &str| {
                (MenuItem { value: value.into(), ..MenuItem::entry(name) }, Some(Order::Timers))
            };
            vec![entry("One", ""), entry("Two", "on")]
        };
        s.show_choice("Menu", entries(), 0);
        assert_eq!(said(&mut s), None, "it is off");
        s.toggle_speech();
        assert!(s.settings.get(table::AUDIO_DESCRIPTION));
        assert_eq!(said(&mut s).as_deref(), Some("speech.on"));
        assert_eq!(said(&mut s), None);
        s.act(Action::Down);
        assert_eq!(said(&mut s).as_deref(), Some("Two: on"));
        // another window, though it has the same entries
        s.show_choice("Other", entries(), 0);
        assert_eq!(said(&mut s).as_deref(), Some("Other. One"));
        s.toggle_speech();
        assert_eq!(said(&mut s).as_deref(), Some("speech.off"));
        s.act(Action::Down);
        assert_eq!(said(&mut s), None);
    }

    #[test]
    fn the_volume_and_the_channel() {
        let Some(mut s) = state("speech-live") else { return };
        s.start();
        s.settings.set(table::SPEECH_ENABLED, true);
        assert!(said(&mut s).is_some());
        s.set_volume(35);
        assert_eq!(s.next_words(), Some(("speech.volume".into(), VOLUME_DELAY)));
        s.set_muted(true);
        assert_eq!(said(&mut s).as_deref(), Some("speech.muted"));
        s.act(Action::ChannelUp);
        let channel = s.current().and_then(|id| s.lists.channel(id)).unwrap();
        let name = format!("{}, {}", channel.number, channel.display_name());
        assert_eq!(said(&mut s), Some(name));
    }
}
