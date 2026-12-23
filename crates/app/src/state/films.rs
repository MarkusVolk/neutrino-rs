//! The list of the recordings and other films, and all about one of them.

use super::live::time_of_day;
use super::player::clock;
use super::quick::Order;
use super::{Content, Effect, State};
use crate::films::Found;
use nn_config::table;
use nn_record::MovieInfo;
use nn_record::library::Entry;
use nn_ui::{Around, Colour, Command, Details, DetailsScreen, EventRow, EventsScreen, MenuItem};
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub(crate) struct FilmList {
    pub screen: EventsScreen,
    by_title: bool,
    /// In the order of the rows.
    paths: Vec<PathBuf>,
    /// The viewer has gone to an entry. Until then the list, which comes bit by bit, goes to the last film.
    moved: bool,
}

impl FilmList {
    fn selected(&self) -> Option<&PathBuf> {
        self.paths.get(self.screen.selected())
    }

    /// What stays selected when the list changes.
    fn kept<'a>(&'a self, last: Option<&'a PathBuf>) -> Option<&'a PathBuf> {
        if self.moved { self.selected() } else { last }
    }
}

/// Seconds since 1970.
pub(super) fn changed(entry: &Entry) -> i64 {
    entry.modified.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64)
}

impl State {
    /// The next film with a letter on this key.
    pub(super) fn film_with_letter(&mut self, digit: u8) -> Vec<Effect> {
        let Some(Content::Films(list)) = self.layers.last_mut().map(|layer| &mut layer.content) else {
            return Vec::new();
        };
        let rows = list.screen.rows();
        let next = super::shelves::next_letter(rows.len(), |at| &rows[at].title, list.screen.selected(), digit);
        let Some(at) = next else { return Vec::new() };
        list.screen.select(at);
        list.moved = true;
        vec![Effect::Draw]
    }

    pub(super) fn show_films(&mut self) -> Vec<Effect> {
        self.searching = true;
        let mut effects =
            if self.settings.get(table::MOVIEBROWSER_WALL) { self.show_film_wall(None) } else { self.show_film_list() };
        effects.push(Effect::FindFilms(self.library.clone()));
        effects
    }

    pub(super) fn show_film_list(&mut self) -> Vec<Effect> {
        let mut screen = EventsScreen::new(self.skin.clone(), self.profile.clone(), self.size, true);
        screen.set_clock(self.clock());
        let mut list = FilmList { screen, by_title: false, paths: Vec::new(), moved: false };
        self.fill_films(&mut list);
        self.push(Content::Films(Box::new(list)))
    }

    /// Something was found; or all, and what is gone is taken out.
    pub fn films_found(&mut self, found: Found) -> Vec<Effect> {
        match found {
            Found::Some(entries) => {
                for entry in entries {
                    self.found_films.insert(entry.path.clone());
                    match self.library.iter_mut().find(|old| old.path == entry.path) {
                        Some(old) => *old = entry,
                        None => self.library.push(entry),
                    }
                }
            }
            Found::All(failed) => {
                let found = std::mem::take(&mut self.found_films);
                // nobody knows about those of a drive that is not there now
                let unknown = |path: &Path| failed.iter().any(|dir| path.starts_with(dir));
                self.library.retain(|entry| found.contains(&entry.path) || unknown(&entry.path));
                self.searching = false;
            }
        }
        self.films_changed()
    }

    fn films_changed(&mut self) -> Vec<Effect> {
        let layers = std::mem::take(&mut self.layers);
        let (count, mut shown) = (layers.len(), false);
        for mut layer in layers {
            let stays = match &mut layer.content {
                Content::Films(list) => {
                    self.fill_films(list);
                    true
                }
                Content::FilmWall(wall) => self.fill_film_wall(wall),
                _ => {
                    shown = false;
                    self.layers.push(layer);
                    continue;
                }
            };
            shown = true;
            if stays {
                self.layers.push(layer);
            }
        }
        self.rearranged |= self.layers.len() < count;
        if shown { vec![Effect::Draw] } else { Vec::new() }
    }

    fn fill_films(&mut self, list: &mut FilmList) {
        let selected = list.kept(self.last_film.as_ref()).cloned();
        if list.by_title {
            self.library.sort_by_cached_key(|entry| (entry.title().to_lowercase(), Reverse(entry.modified)));
        } else {
            self.library.sort_by_key(|entry| Reverse(entry.modified));
        }
        list.paths = self.library.iter().map(|entry| entry.path.clone()).collect();
        let mut rows: Vec<_> = self.library.iter().map(|entry| self.film_row(entry)).collect();
        if rows.is_empty() {
            let text = if self.searching { "moviebrowser.scan_for_movies" } else { "films.none" };
            rows.push(EventRow { title: self.text(text).to_owned(), ..EventRow::default() });
        }
        let screen = &mut list.screen;
        screen.set_title(self.text("moviebrowser.head"));
        screen.set_rows(rows);
        let at = selected.and_then(|path| list.paths.iter().position(|p| *p == path)).unwrap_or(0);
        list.screen.select(at);
        let command =
            |name: &str, key: &str, colour| Command::new(name, self.text(key).trim_end_matches(':')).on(colour);
        let mut commands = Vec::new();
        if !list.paths.is_empty() {
            commands.push(command("delete", "timerlist.delete", Colour::Red));
            commands.push(command("sort", "moviebrowser.foot_sort", Colour::Blue));
        }
        commands.push(command("view", "moviebrowser.foot_wall", Colour::Yellow));
        if !list.paths.is_empty() {
            commands.push(Command::new("about", self.text("moviebrowser.info_head")));
        }
        let confirm = if list.paths.is_empty() { "" } else { self.text("moviebrowser.foot_play") };
        list.screen.set_commands(confirm, self.text("action.options"), commands);
        self.fill_film(list);
    }

    fn film_row(&self, entry: &Entry) -> EventRow {
        let at = changed(entry);
        let info = entry.info.as_ref();
        let mut when = format!("{}, {}, {}", self.day(at), self.date(at), time_of_day(at));
        if let Some(info) = info.filter(|info| !info.channel_name.is_empty()) {
            when = format!("{when}, {}", info.channel_name);
        }
        let minutes = info.map_or(0, |info| info.minutes);
        let unit = self.text("unit.short.minute");
        let growing = entry.is_busy(SystemTime::now());
        EventRow {
            when,
            soon: String::new(),
            length: if minutes > 0 { format!("[{minutes} {unit}]") } else { String::new() },
            title: entry.title().to_owned(),
            marked: false,
            symbols: if growing { vec!["marker_record"] } else { Vec::new() },
        }
    }

    /// What is shown about the selected film.
    fn fill_film(&self, list: &mut FilmList) {
        let entry = self.library.get(list.screen.selected());
        let info = entry.and_then(|entry| entry.info.as_ref());
        let texts = info.map_or(Vec::new(), |info| vec![info.subtitle.as_str(), info.description.as_str()]);
        let about: Vec<_> = texts.into_iter().filter(|text| !text.is_empty()).collect();
        list.screen.set_about(about.join("\n"));
        let size = entry.map_or(String::new(), |entry| format!("{} MB", entry.size >> 20));
        let progress = info.filter(|info| info.minutes > 0 && info.stopped_at > 0);
        let progress =
            progress.map(|info| (u64::from(info.stopped_at) * 1000 / (u64::from(info.minutes) * 60)).min(1000));
        let around = Around { right: size, progress: progress.map(|part| part as u16), ..Around::default() };
        list.screen.set_around(around);
    }

    pub(super) fn films_moved(&mut self) {
        self.with_top(|state, content| {
            if let Content::Films(list) = content {
                list.moved = true;
                state.fill_film(list);
            }
        });
    }

    pub(super) fn sort_films(&mut self) -> Vec<Effect> {
        if let Some(Content::Films(list)) = self.layers.last_mut().map(|l| &mut l.content) {
            (list.by_title, list.moved) = (!list.by_title, true);
        }
        self.films_changed()
    }

    pub(super) fn selected_film(&self) -> Option<&Entry> {
        let path = match &self.layers.last()?.content {
            Content::Films(list) => list.selected()?,
            _ => self.film_on_wall()?,
        };
        self.library.iter().find(|entry| entry.path == *path)
    }

    /// Plays it, or asks from where.
    pub(super) fn choose_film(&mut self) -> Vec<Effect> {
        let Some(entry) = self.selected_film() else { return Vec::new() };
        let path = entry.path.clone();
        let marks = entry.info.as_ref().map(|info| self.marks_of(info)).unwrap_or_default();
        if marks.is_empty() {
            return self.start_film(&path, Duration::ZERO);
        }
        let place = |name: String, at: Duration| {
            let item = MenuItem { value: clock(at), ..MenuItem::entry(name) };
            (item, Some(Order::Film(path.clone(), at)))
        };
        let mut entries: Vec<_> = marks.into_iter().map(|(name, at)| place(name, at)).collect();
        entries.push(place(self.text("moviebrowser.start_record_start").to_owned(), Duration::ZERO));
        self.show_list("moviebrowser.start_head", entries, "films.none", 0)
    }

    pub(super) fn start_film(&mut self, path: &Path, at: Duration) -> Vec<Effect> {
        let Some(entry) = self.library.iter().find(|entry| entry.path == path) else { return Vec::new() };
        let growing = entry.is_busy(SystemTime::now());
        let info = entry.info.clone().unwrap_or_default();
        (self.last_film, self.last_group) = (Some(path.to_owned()), self.open_group());
        self.play_film(path.to_owned(), info, growing, at)
    }

    pub(super) fn delete_selected(&mut self) -> Vec<Effect> {
        let Some(entry) = self.selected_film() else { return Vec::new() };
        let (path, title) = (entry.path.clone(), entry.title().to_owned());
        if entry.is_busy(SystemTime::now()) {
            let text = format!("{}\n{title}", self.text("films.recorded"));
            return self.tell(&text);
        }
        let text = format!("{}?\n{title}", self.text("moviebrowser.delete_movie"));
        self.ask(&text, false, Order::DeleteFilm(path))
    }

    pub(super) fn delete_film(&mut self, path: PathBuf) -> Vec<Effect> {
        self.library.retain(|entry| entry.path != path);
        let mut effects = self.films_changed();
        effects.push(Effect::DeleteFilm(path));
        effects
    }

    /// It is still there.
    pub fn film_not_deleted(&mut self, why: &str) -> Vec<Effect> {
        let text = format!("{}\n{why}", self.text("films.not_deleted"));
        let mut effects = self.tell(&text);
        effects.push(Effect::FindFilms(self.library.clone()));
        effects
    }

    pub(super) fn show_selected_film(&mut self) -> Vec<Effect> {
        let Some(entry) = self.selected_film() else { return Vec::new() };
        let info = entry.info.clone().unwrap_or_default();
        let (title, length) = (entry.title().to_owned(), Duration::from_secs(60 * u64::from(info.minutes)));
        self.show_film_details(title, &info, length)
    }

    pub(super) fn show_film_details(&mut self, title: String, info: &MovieInfo, length: Duration) -> Vec<Effect> {
        let mut screen = DetailsScreen::new(self.skin.clone(), self.profile.clone(), self.size, self.large);
        screen.set_clock(self.clock());
        screen.set_commands(self.text("messagebox.back"), "", Vec::new());
        let mut facts = Vec::new();
        let mut fact = |key: &str, value: String| {
            if !value.is_empty() && value != "0" {
                facts.push(format!("{}: {value}", self.text(key)));
            }
        };
        fact("moviebrowser.info_channel", info.channel_name.clone());
        fact("moviebrowser.info_length", (length.as_secs() / 60).to_string());
        fact("moviebrowser.info_serie", info.series.clone());
        fact("moviebrowser.info_prodcountry", info.country.clone());
        fact("moviebrowser.info_prodyear", info.year.to_string());
        fact("epgviewer.age_rating", info.age.to_string());
        let mut text = info.description.clone();
        if !text.is_empty() && !facts.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&facts.join("\n"));
        if text.is_empty() && info.subtitle.is_empty() {
            text = self.text("epgviewer.nodetailed").to_owned();
        }
        screen.set(Details { title, summary: info.subtitle.clone(), text, around: Around::default() });
        self.push(Content::FilmAbout(Box::new(screen)))
    }
}
