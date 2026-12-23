//! What can be done with the films of the list: sorting, choosing some of them, changing what is known about them, and
//! cutting them.

use super::busy::With;
use super::films::FilmList;
use super::player::clock;
use super::quick::Order;
use super::setup::{Does, Form, Line, Place, Takes, Words};
use super::*;
use crate::films::{Edit, Note, Number, Order as Player, Text};
use nn_record::cut::Way;
use nn_record::library::Entry as Film;
use nn_ui::{Fact, MenuItem};
use std::cmp::Reverse;
use std::time::SystemTime;

const SORT: &str = "films_sort";
/// What a kind of filter is called, and its value.
const FILTER: &str = "films_filter";

/// By what the films are sorted: the name in the file and the text.
const SORTS: [(&str, &str); 7] = [
    ("date", "moviebrowser.info_recorddate"),
    ("title", "moviebrowser.info_title"),
    ("played", "moviebrowser.info_prevplaydate"),
    ("channel", "moviebrowser.info_channel"),
    ("size", "moviebrowser.info_size"),
    ("length", "moviebrowser.info_length"),
    ("rating", "moviebrowser.info_rating"),
];
const FILTERS: [(&str, &str); 4] = [
    ("genre", "moviebrowser.info_genre_major"),
    ("series", "moviebrowser.info_serie"),
    ("channel", "moviebrowser.info_channel"),
    ("folder", "moviebrowser.info_path"),
];
const AGES: [u32; 5] = [0, 6, 12, 16, 18];

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum FilmsOrder {
    Sort(&'static str),
    /// The values of a kind, or the kinds.
    Filters(Option<&'static str>),
    Filter(String),
    AskCut(Way),
    Cut(Way),
    DeleteAll,
    DeleteCover(PathBuf),
    Series,
    TakeSeries(String),
    Marks,
    AskUnmark(u32),
    Edit(Edit),
}

/// What is known about a film, and the value of a filter.
fn value_of(film: &Film, kind: &str) -> String {
    let info = film.info.as_ref();
    let text = match kind {
        "genre" => info.map(|info| (info.genre >> 4).to_string()),
        "series" => info.map(|info| info.series.clone()),
        "channel" => info.map(|info| info.channel_name.clone()),
        _ => film.path.parent().map(|dir| dir.display().to_string()),
    };
    text.unwrap_or_default()
}

impl State {
    fn film_sort(&self) -> &'static str {
        let name = self.settings.file().get(SORT).unwrap_or_default();
        SORTS.iter().find(|(known, _)| *known == name).map_or(SORTS[0].0, |(known, _)| known)
    }

    /// The best and the newest first, and texts by the alphabet.
    pub(super) fn sort_library(&mut self) {
        let number = |film: &Film, of: fn(&nn_record::MovieInfo) -> u64| Reverse(film.info.as_ref().map_or(0, of));
        let library = &mut self.library;
        library.sort_by_key(|film| Reverse(film.modified));
        match self.settings.file().get(SORT).unwrap_or_default() {
            "title" => library.sort_by_cached_key(|film| film.title().to_lowercase()),
            "channel" => library.sort_by_cached_key(|film| value_of(film, "channel").to_lowercase()),
            "played" => library.sort_by_key(|film| number(film, |info| info.last_played)),
            "length" => library.sort_by_key(|film| number(film, |info| info.minutes.into())),
            "rating" => library.sort_by_key(|film| number(film, |info| info.rating.into())),
            "size" => library.sort_by_key(|film| Reverse(film.size)),
            _ => {}
        }
    }

    /// The kind and the value of the filter.
    fn film_filter(&self) -> Option<(&'static str, &str)> {
        let (kind, value) = self.settings.file().get(FILTER)?.split_once(':')?;
        FILTERS.iter().find(|(known, _)| *known == kind).map(|(known, _)| (*known, value))
    }

    pub(super) fn is_film_wanted(&self, film: &Film) -> bool {
        self.film_filter().is_none_or(|(kind, value)| value_of(film, kind) == value)
    }

    fn filter_text(&self, kind: &str, value: &str) -> String {
        match kind {
            "genre" => {
                let group = value.parse::<u8>().ok().filter(|group| *group < 16).unwrap_or(0);
                self.text(&super::programmes::genre(group << 4)).to_owned()
            }
            _ => value.to_owned(),
        }
    }

    /// The title of the list says what is left out.
    pub(super) fn films_title(&self) -> String {
        let head = self.text("moviebrowser.head");
        match self.film_filter() {
            Some((kind, value)) => format!("{head}: {}", self.filter_text(kind, value)),
            None => head.to_owned(),
        }
    }

    pub(super) fn show_film_sorts(&mut self) -> Vec<Effect> {
        let now = self.film_sort();
        let entry = |(name, text): &(&'static str, &str)| {
            (MenuItem::entry(self.text(text)), Some(Order::OfFilms(FilmsOrder::Sort(name))))
        };
        let entries = SORTS.iter().map(entry).collect();
        let title = self.text("moviebrowser.foot_sort").trim_end_matches(':').to_owned();
        self.show_choice(&title, entries, SORTS.iter().position(|(name, _)| *name == now).unwrap_or(0))
    }

    pub(super) fn films_order(&mut self, order: FilmsOrder) -> Vec<Effect> {
        match order {
            FilmsOrder::Sort(name) => self.set_of_films(SORT, name),
            FilmsOrder::Filter(filter) => {
                // that of the kinds is below
                self.layers.retain(|layer| !matches!(layer.content, Content::Choice { .. }));
                self.rearranged = true;
                self.set_of_films(FILTER, &filter)
            }
            FilmsOrder::Filters(None) => self.show_filter_kinds(),
            FilmsOrder::Filters(Some(kind)) => self.show_filters(kind),
            FilmsOrder::AskCut(way) => self.ask_to_cut(way),
            FilmsOrder::Cut(way) => self.cut_film(way),
            FilmsOrder::DeleteAll => self.delete_marked(),
            FilmsOrder::DeleteCover(path) => vec![Effect::DeleteCover(path)],
            FilmsOrder::Series => self.show_series_names(),
            FilmsOrder::TakeSeries(name) => {
                let mut effects = self.pop();
                effects.extend(self.edit_films(&Edit::Text(Text::Series, name)));
                effects
            }
            FilmsOrder::Marks => self.show_film_marks(),
            FilmsOrder::AskUnmark(at) => {
                let text = format!("{}?\n{}", self.text("timerlist.delete"), clock(Duration::from_secs(at.into())));
                self.ask(&text, true, Order::OfFilms(FilmsOrder::Edit(Edit::Unmark(at))))
            }
            FilmsOrder::Edit(edit) => self.edit_films(&edit),
        }
    }

    /// Deletes the cover of the selected film, or looks for one if it has none.
    pub(super) fn change_cover(&mut self) -> Vec<Effect> {
        let Some(film) = self.selected_film() else { return Vec::new() };
        let path = film.path.clone();
        // not that of the folder
        match film.cover.clone().filter(|cover| cover.file_stem() == path.file_stem()) {
            None => {
                let mut effects = self.tell_of("films.cover_wanted");
                effects.insert(0, Effect::FetchCover(path, false));
                effects
            }
            Some(cover) => {
                let text = format!("{}\n{}", self.text("moviebrowser.delete_screenshot"), film.title());
                self.ask(&text, false, Order::OfFilms(FilmsOrder::DeleteCover(cover)))
            }
        }
    }

    /// The films are looked at again if they are to be seen.
    pub fn cover_changed(&mut self) -> Vec<Effect> {
        let is_open = |layer: &super::Layer| matches!(layer.content, Content::Films(_) | Content::FilmWall(_));
        if self.layers.iter().any(is_open) { vec![Effect::FindFilms(self.library.clone())] } else { Vec::new() }
    }

    fn set_of_films(&mut self, key: &str, value: &str) -> Vec<Effect> {
        let mut effects = if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Choice { .. })) {
            self.pop()
        } else {
            Vec::new()
        };
        self.settings.set_raw(key, value);
        for layer in &mut self.layers {
            if let Content::Films(list) = &mut layer.content {
                list.stay();
            }
        }
        effects.extend(self.films_changed());
        effects.push(Effect::SaveSettings);
        effects
    }

    fn show_filter_kinds(&mut self) -> Vec<Effect> {
        let now = self.film_filter().map(|(kind, _)| kind);
        let off = (MenuItem::entry(self.text("moviebrowser.filter_off")), None::<&str>);
        let kinds = FILTERS.iter().map(|(kind, text)| (MenuItem::entry(self.text(text)), Some(*kind)));
        let entry = |(item, kind): (MenuItem, Option<&'static str>)| {
            let order = kind.map_or(FilmsOrder::Filter(String::new()), |kind| FilmsOrder::Filters(Some(kind)));
            (item, Some(Order::OfFilms(order)))
        };
        let entries = std::iter::once(off).chain(kinds).map(entry).collect();
        let at = FILTERS.iter().position(|(kind, _)| Some(*kind) == now).map_or(0, |at| at + 1);
        let title = self.text("moviebrowser.head_filter").trim_end_matches(':').to_owned();
        self.show_choice(&title, entries, at)
    }

    /// Those that films have, with the number of them.
    fn show_filters(&mut self, kind: &'static str) -> Vec<Effect> {
        let mut values = std::collections::BTreeMap::<String, usize>::new();
        for value in self.library.iter().map(|film| value_of(film, kind)).filter(|value| !value.is_empty()) {
            *values.entry(value).or_default() += 1;
        }
        let mut values: Vec<_> =
            values.into_iter().map(|(value, count)| (self.filter_text(kind, &value), value, count)).collect();
        values.sort_by_cached_key(|(text, ..)| text.to_lowercase());
        let now = self.film_filter().filter(|(of, _)| *of == kind).map(|(_, value)| value);
        let at = values.iter().position(|(_, value, _)| Some(value.as_str()) == now).unwrap_or(0);
        let entry = |(text, value, count): (String, String, usize)| {
            let item = MenuItem { value: count.to_string(), ..MenuItem::entry(text) };
            (item, Some(Order::OfFilms(FilmsOrder::Filter(format!("{kind}:{value}")))))
        };
        let entries = values.into_iter().map(entry).collect();
        let title = FILTERS.iter().find(|(of, _)| *of == kind).map_or("", |(_, text)| text);
        self.show_list(title, entries, "films.none", at)
    }

    // --- several of them ---

    fn film_list(&mut self) -> Option<&mut FilmList> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Films(list) => Some(&mut **list),
            _ => None,
        })
    }

    /// Marks the selected film or not, and goes to the next one.
    pub(super) fn mark_film(&mut self) -> Vec<Effect> {
        if let Some(list) = self.film_list() {
            list.turn_mark();
        }
        self.films_changed()
    }

    fn marked_films(&mut self) -> Vec<PathBuf> {
        self.film_list().map_or(Vec::new(), |list| list.marked_ones())
    }

    /// What is done is done with these: the marked ones, or the selected one.
    fn meant_films(&mut self) -> Vec<PathBuf> {
        let marked = self.marked_films();
        if !marked.is_empty() {
            return marked;
        }
        self.selected_film().map(|film| film.path.clone()).into_iter().collect()
    }

    /// Plays all that are marked, one after the other. None if there are none.
    pub(super) fn play_marked(&mut self) -> Option<Vec<Effect>> {
        let mut films = self.marked_films();
        if films.is_empty() {
            return None;
        }
        let first = films.remove(0);
        let effects = self.start_film(&first, Duration::ZERO);
        self.next_films = films;
        Some(effects)
    }

    /// The next of the marked ones, if one has ended.
    pub(super) fn play_next_film(&mut self) -> Option<Vec<Effect>> {
        while !self.next_films.is_empty() {
            let mut films = std::mem::take(&mut self.next_films);
            let next = films.remove(0);
            let effects = self.start_film(&next, Duration::ZERO);
            self.next_films = films;
            // one of them may be gone by now
            if !effects.is_empty() {
                return Some(effects);
            }
        }
        None
    }

    /// Asks about all marked films. None if there are none.
    pub(super) fn ask_to_delete_marked(&mut self) -> Option<Vec<Effect>> {
        let count = self.marked_films().len();
        (count > 0).then(|| {
            let text = format!("{}\n({count})", self.text("moviebrowser.delete_all"));
            self.ask(&text, false, Order::OfFilms(FilmsOrder::DeleteAll))
        })
    }

    fn delete_marked(&mut self) -> Vec<Effect> {
        let now = SystemTime::now();
        let is_free = |film: &&Film| !film.is_busy(now);
        let free: Vec<_> = self.library.iter().filter(is_free).map(|film| film.path.clone()).collect();
        let paths: Vec<_> = self.marked_films().into_iter().filter(|path| free.contains(path)).collect();
        paths.into_iter().flat_map(|path| self.delete_film(path)).collect()
    }

    // --- what is known about them ---

    pub(super) fn edit_selected(&mut self) -> Vec<Effect> {
        self.edited_films = self.meant_films();
        if self.edited_films.is_empty() { Vec::new() } else { self.show_form(Form::Film) }
    }

    /// Of the first one that is changed.
    fn edited_film(&self) -> Option<&Film> {
        let path = self.edited_films.first()?;
        self.library.iter().find(|film| film.path == *path)
    }

    fn edited_info(&self) -> nn_record::MovieInfo {
        self.edited_film().and_then(|film| film.info.clone()).unwrap_or_default()
    }

    /// Changes them on the screen and in their files.
    fn edit_films(&mut self, edit: &Edit) -> Vec<Effect> {
        let mut effects = Vec::new();
        for path in self.edited_films.clone() {
            if let Some(film) = self.library.iter_mut().find(|film| film.path == path) {
                edit.apply(film.info.get_or_insert_default());
                effects.push(Effect::Film(Player::Note(path, Note::Edit(edit.clone()))));
            }
        }
        self.renew_forms(false);
        effects.extend(self.films_changed());
        effects
    }

    pub(super) fn film_lines(&self) -> Vec<Line> {
        let info = self.edited_info();
        let named = |key: &str| MenuItem::entry(self.text(key));
        let text = |key: &str, of: Text| {
            (MenuItem { value: info_text(&info, of).to_owned(), ..named(key) }, Does::Write(Words::Film(of)))
        };
        let genres = (0..=10)
            .map(|group: u8| (i64::from(group) << 4, self.text(&super::programmes::genre(group << 4)).to_owned()));
        let ages = AGES.iter().map(|age| {
            let text = if *age == 0 { "-".to_owned() } else { age.to_string() };
            (i64::from(*age), text)
        });
        let ratings = (0..=100).map(|n| (n, if n == 0 { "-".to_owned() } else { format!("{}.{}", n / 10, n % 10) }));
        let value = |key: &str, of: Number, takes: Takes| self.value_line(named(key), Place::Film(of), takes);
        let series = MenuItem { value: info.series.clone(), ..named("moviebrowser.info_serie") };
        // of several only what they can have together
        let mut lines = vec![
            (series, Does::Do(Order::OfFilms(FilmsOrder::Series))),
            value("moviebrowser.info_genre_major", Number::Genre, Takes::One(genres.collect())),
            value("moviebrowser.info_parental_lockage", Number::Age, Takes::One(ages.collect())),
            value("moviebrowser.info_prodyear", Number::Year, Takes::Number(0, 2100)),
            text("moviebrowser.info_prodcountry", Text::Country),
            value("moviebrowser.info_rating", Number::Rating, Takes::One(ratings.collect())),
            value("moviebrowser.info_quality", Number::Quality, Takes::Number(0, 3)),
        ];
        if let [path] = self.edited_films.as_slice() {
            let marks = info.bookmarks.len() + [info.start, info.end].iter().filter(|at| **at > 0).count();
            let marks = MenuItem { value: marks.to_string(), ..named("moviebrowser.menu_main_bookmarks") };
            let own = [
                text("moviebrowser.info_title", Text::Title),
                text("moviebrowser.info_info1", Text::Subtitle),
                value("moviebrowser.info_length", Number::Minutes, Takes::Number(0, 999)),
                (marks, Does::Do(Order::OfFilms(FilmsOrder::Marks))),
            ];
            lines.splice(0..0, own);
            let file = MenuItem { value: path.display().to_string(), ..named("moviebrowser.info_filename") };
            lines.push((MenuItem { disabled: true, ..file }, Does::Nothing));
        }
        lines
    }

    pub(super) fn film_form_title(&self) -> String {
        match self.edited_films.as_slice() {
            [_] => self.edited_film().map_or(String::new(), |film| film.title().to_owned()),
            several => format!("{} ({})", self.text("moviebrowser.info_head"), several.len()),
        }
    }

    pub(super) fn film_number(&self, of: Number) -> i64 {
        let number = of.of(&self.edited_info());
        // the page has no parts of a genre
        i64::from(if of == Number::Genre { number & 0xf0 } else { number })
    }

    pub(super) fn set_film_number(&mut self, of: Number, number: i64) -> Vec<Effect> {
        self.edit_films(&Edit::Number(of, u32::try_from(number).unwrap_or(0)))
    }

    pub(super) fn film_words(&self, of: Text) -> String {
        info_text(&self.edited_info(), of).to_owned()
    }

    pub(super) fn set_film_words(&mut self, of: Text, text: &str) -> Vec<Effect> {
        self.edit_films(&Edit::Text(of, text.trim().to_owned()))
    }

    /// Those that are known, to choose from.
    fn show_series_names(&mut self) -> Vec<Effect> {
        let names = self.library.iter().map(|film| value_of(film, "series"));
        let mut names: Vec<_> = names.filter(|name| !name.is_empty()).collect();
        names.sort_by_cached_key(|name| name.to_lowercase());
        names.dedup();
        let take = |item, name| (item, Some(Order::OfFilms(FilmsOrder::TakeSeries(name))));
        let mut entries = vec![
            (MenuItem::entry(self.text("moviebrowser.serie_name")), Some(Order::Write(Words::Film(Text::Series)))),
            take(MenuItem::entry(self.text("films.no_series")), String::new()),
        ];
        let now = self.film_words(Text::Series);
        let at = names.iter().position(|name| *name == now).map_or(0, |at| at + entries.len());
        entries.extend(names.into_iter().map(|name| take(MenuItem::entry(&name), name)));
        self.show_list("moviebrowser.info_serie", entries, "films.none", at)
    }

    /// Choosing one deletes it.
    fn show_film_marks(&mut self) -> Vec<Effect> {
        let info = self.edited_info();
        let time = |at: u32| clock(Duration::from_secs(at.into()));
        let named = |key: &str| self.text(key).trim_end_matches(':').to_owned();
        let mut entries = Vec::new();
        let ends = [(info.start, Number::Start, "book_moviestart"), (info.end, Number::End, "book_movieend")];
        for (at, of, name) in ends.into_iter().filter(|(at, ..)| *at > 0) {
            let item = MenuItem { value: time(at), ..MenuItem::entry(named(&format!("moviebrowser.{name}"))) };
            entries.push((item, Some(Order::OfFilms(FilmsOrder::Edit(Edit::Number(of, 0))))));
        }
        for mark in &info.bookmarks {
            let (name, to) = match mark.jump {
                0 => (mark.name.clone(), String::new()),
                jump => {
                    let key = if jump > 0 { "book_type_forward" } else { "book_type_backward" };
                    let to = time(mark.position.saturating_add_signed(jump));
                    (named(&format!("moviebrowser.{key}")), format!(" - {to}"))
                }
            };
            let item = MenuItem { value: time(mark.position) + &to, ..MenuItem::entry(name) };
            entries.push((item, Some(Order::OfFilms(FilmsOrder::AskUnmark(mark.position)))));
        }
        if !entries.is_empty() {
            let all = MenuItem::entry(self.text("moviebrowser.book_clear_all"));
            entries.push((all, Some(Order::OfFilms(FilmsOrder::Edit(Edit::ClearMarks)))));
        }
        self.show_list("films.delete_marks", entries, "films.no_marks", 0)
    }

    // --- cutting ---

    pub(super) fn show_ways_to_cut(&mut self) -> Vec<Effect> {
        let Some(film) = self.selected_film() else { return Vec::new() };
        let info = film.info.clone().unwrap_or_default();
        let is_free = !film.is_busy(SystemTime::now()) && self.cutting.is_none();
        let is_stream = film.path.extension().is_some_and(|extension| extension == "ts");
        self.edited_films = vec![film.path.clone()];
        let has_parts = info.bookmarks.iter().any(|mark| mark.jump > 0);
        let ways = [
            (Way::Without, "menu_cut", "hint_cut", has_parts || info.start > 0 || info.end > 0),
            (Way::Parts, "menu_copy_onefile", "hint_copy_onefile", has_parts),
            (Way::Several, "menu_copy_several", "hint_copy_several", has_parts),
            (Way::Shorten, "menu_truncate", "hint_truncate", info.end > 0),
        ];
        let entry = |(way, name, hint, can): (Way, &str, &str, bool)| {
            let item = MenuItem {
                hint: self.text(&format!("moviebrowser.{hint}")).to_owned(),
                disabled: !(can && is_free && is_stream),
                ..MenuItem::entry(self.text(&format!("moviebrowser.{name}")))
            };
            let order = (!item.disabled).then_some(Order::OfFilms(FilmsOrder::AskCut(way)));
            (item, order)
        };
        let mut entries: Vec<_> = ways.into_iter().map(entry).collect();
        entries.push((MenuItem::entry(self.text("films.delete_marks")), Some(Order::OfFilms(FilmsOrder::Marks))));
        let title = self.text("moviebrowser.menu_cut_head").to_owned();
        self.show_choice(&title, entries, 0)
    }

    fn ask_to_cut(&mut self, way: Way) -> Vec<Effect> {
        let question = match way {
            Way::Without => "moviebrowser.cut",
            Way::Parts => "moviebrowser.copy",
            Way::Several => "moviebrowser.copies",
            Way::Shorten => "moviebrowser.truncate",
        };
        let title = self.edited_film().map_or("", Film::title);
        let text = format!("{}\n{title}", self.text(question));
        // only this one is without return
        self.ask(&text, way != Way::Shorten, Order::OfFilms(FilmsOrder::Cut(way)))
    }

    fn cut_film(&mut self, way: Way) -> Vec<Effect> {
        let Some(path) = self.edited_films.first().cloned().filter(|_| self.cutting.is_none()) else {
            return Vec::new();
        };
        if way == Way::Shorten && self.film.as_ref().is_some_and(|film| film.path() == Some(&path)) {
            return self.tell_of("moviebrowser.truncate_failed_playing");
        }
        self.cutting = Some(way);
        let mut effects = self.close_menus();
        effects.push(Effect::Cut(path, way));
        effects.extend(self.show_busy(With::Films, cutting_text(way), self.cut_facts(0)));
        effects
    }

    fn cut_facts(&self, percent: u32) -> Vec<Fact> {
        vec![
            Fact::Text(self.edited_film().map_or(String::new(), |film| film.title().to_owned())),
            Fact::Gap,
            Fact::Level(self.text("films.done").to_owned(), format!("{percent} %"), (percent * 10) as u16),
        ]
    }

    /// So much of it is done.
    pub fn cut_goes_on(&mut self, percent: u32) -> Vec<Effect> {
        self.say_busy(With::Films, self.cut_facts(percent))
    }

    /// Ends it if the viewer wants that.
    pub(super) fn stop_cut(&mut self) -> Vec<Effect> {
        let mut effects = self.close_busy(With::Films);
        effects.push(Effect::StopCut);
        effects
    }

    /// It is over; with the reason if it went wrong, which is empty if the viewer has ended it.
    pub fn cut_done(&mut self, why: Option<&str>) -> Vec<Effect> {
        let way = self.cutting.take();
        let mut effects = self.close_busy(With::Films);
        let failed = match way {
            Some(Way::Shorten) => "moviebrowser.truncate_failed",
            Some(Way::Without) => "moviebrowser.cut_failed",
            _ => "moviebrowser.copy_failed",
        };
        if let Some(why) = why.filter(|why| !why.is_empty()) {
            let text = format!("{}\n{why}", self.text(failed));
            effects.extend(self.tell(&text));
        }
        // of several the first ones may be there
        effects.push(Effect::FindFilms(self.library.clone()));
        effects
    }
}

fn cutting_text(way: Way) -> &'static str {
    match way {
        Way::Without => "moviebrowser.cutting",
        Way::Parts | Way::Several => "moviebrowser.copying",
        Way::Shorten => "moviebrowser.truncating",
    }
}

fn info_text(info: &nn_record::MovieInfo, of: Text) -> &str {
    match of {
        Text::Title => &info.title,
        Text::Subtitle => &info.subtitle,
        Text::Series => &info.series,
        Text::Country => &info.country,
    }
}
