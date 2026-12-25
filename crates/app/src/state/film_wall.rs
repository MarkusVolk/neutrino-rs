//! The recordings and other films as covers on shelves.

use super::live::time_of_day;
use super::{Content, Effect, State};
use nn_config::table;
use nn_record::episodes::{episode_name, genre_group, is_documentary, is_numbered, series_of, without_part};
use nn_record::library::Entry;
use nn_ui::{Colour, Command, Shelf, Tile, WallScreen};
use std::cmp::Reverse;
use std::path::PathBuf;
use std::time::SystemTime;

/// Of those just begun and of the newest.
const RECENT: usize = 12;
const NEWS: u8 = 2;
const MOVIES: u8 = 1;

/// What a tile stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Item {
    Film(PathBuf),
    /// The films of a series or with the same title, by the shelf and the name.
    Group(String, String),
}

pub(crate) struct FilmWall {
    pub screen: WallScreen,
    /// In the order of the tiles.
    items: Vec<Item>,
    /// The films of this one only. Such a wall lies above that with all.
    group: Option<Item>,
    /// The viewer has gone to a tile. Until then it is the last film.
    moved: bool,
}

impl FilmWall {
    fn selected(&self) -> Option<&Item> {
        self.items.get(self.screen.selected()?)
    }

    /// Of the group, if it shows one.
    pub fn name(&self) -> Option<&str> {
        if let Some(Item::Group(_, name)) = &self.group { Some(name) } else { None }
    }
}

/// A film with what the shelves go by.
struct Film<'a> {
    entry: &'a Entry,
    genre: u8,
    /// Empty if it belongs to none.
    series: &'a str,
    episode: String,
}

/// Films under one name, in the order of the newest ones.
type Groups<'a> = Vec<(&'a str, Vec<&'a Film<'a>>)>;

fn put<'a>(groups: &mut Groups<'a>, name: &'a str, film: &'a Film<'a>) {
    match groups.iter_mut().find(|(known, _)| *known == name) {
        Some((_, films)) => films.push(film),
        None => groups.push((name, vec![film])),
    }
}

impl<'a> Film<'a> {
    fn new(entry: &'a Entry) -> Self {
        let title = entry.title();
        let Some(info) = &entry.info else {
            return Self { entry, genre: 0, series: "", episode: episode_name(title, "", "") };
        };
        let numbered = is_numbered(title, &info.subtitle, &info.description, info.minutes);
        Self {
            entry,
            genre: u8::try_from(info.genre).unwrap_or(0),
            series: series_of(&info.series, numbered, title),
            episode: episode_name(title, &info.series, &info.subtitle),
        }
    }

    /// Without the number of the part where the episode names that anyway.
    fn title(&self) -> &str {
        let title = self.entry.title();
        let base = without_part(title);
        let part = title[base.len()..].trim_start_matches(" (").trim_end_matches(')');
        if !part.is_empty() && self.episode.contains(part) { base } else { title }
    }

    /// The series somebody gave it, or its title.
    fn caption(&self) -> &str {
        let series = self.entry.info.as_ref().map(|info| info.series.as_str());
        series.filter(|series| !series.is_empty()).unwrap_or_else(|| self.title())
    }

    fn key(&self) -> &str {
        if self.series.is_empty() { self.entry.title() } else { self.series }
    }
}

type Tiled = (Item, Tile);

impl State {
    pub(super) fn show_film_wall(&mut self, group: Option<Item>) -> Vec<Effect> {
        let mut screen = WallScreen::new(self.skin.clone(), self.profile.clone(), self.size);
        screen.set_clock(self.clock());
        let mut wall = FilmWall { screen, items: Vec::new(), group, moved: false };
        if self.fill_film_wall(&mut wall) { self.push(Content::FilmWall(Box::new(wall))) } else { Vec::new() }
    }

    /// The group that is open, in which the viewer finds himself again after the film.
    pub(super) fn open_group(&self) -> Option<Item> {
        self.layers.iter().rev().find_map(|layer| match &layer.content {
            Content::FilmWall(wall) => wall.group.clone(),
            _ => None,
        })
    }

    /// From the list to the wall or back; this is how films are shown from now on.
    pub(super) fn change_film_view(&mut self) -> Vec<Effect> {
        let wall = !self.settings.get(table::MOVIEBROWSER_WALL);
        self.settings.set(table::MOVIEBROWSER_WALL, wall);
        // the selected one stays, if it is a film
        self.last_film = self.selected_film().map(|entry| entry.path.clone()).or(self.last_film.take());
        self.layers.retain(|layer| !matches!(layer.content, Content::Films(_) | Content::FilmWall(_)));
        self.rearranged = true;
        let mut effects = if wall { self.show_film_wall(None) } else { self.show_film_list() };
        effects.push(Effect::SaveSettings);
        effects
    }

    fn film_time(&self, film: &Film) -> String {
        let at = super::films::changed(film.entry);
        format!("{} {}", self.date(at), time_of_day(at))
    }

    fn film_tile(&self, film: &Film, caption: &str, line: String) -> Tiled {
        let minutes = film.entry.info.as_ref().map_or(0, |info| info.minutes);
        let length = match minutes {
            0 => String::new(),
            minutes => self.text("moviebrowser.wall_minutes").replacen("%d", &minutes.to_string(), 1),
        };
        let mut info = caption.to_owned();
        for part in [film.title(), &film.episode, &self.film_time(film), &length] {
            if !info.contains(part) {
                info.push_str(" · ");
                info.push_str(part);
            }
        }
        let tile = Tile {
            caption: caption.to_owned(),
            line,
            picture: film.entry.cover.clone(),
            info,
            badge: film.entry.is_busy(SystemTime::now()).then_some("marker_record"),
        };
        (Item::Film(film.entry.path.clone()), tile)
    }

    fn single(&self, film: &Film) -> Tiled {
        let line = if film.episode.is_empty() { self.film_time(film) } else { film.episode.clone() };
        self.film_tile(film, film.caption(), line)
    }

    fn group_tile(&self, shelf: &str, name: &str, films: &[&Film]) -> Tiled {
        let line = match (films.len(), films[0].series.is_empty()) {
            (1, false) => self.text("moviebrowser.wall_episode").to_owned(),
            (count, own) => {
                let key = if own { "moviebrowser.wall_parts" } else { "moviebrowser.wall_episodes" };
                self.text(key).replacen("%d", &count.to_string(), 1)
            }
        };
        let now = SystemTime::now();
        let tile = Tile {
            caption: name.to_owned(),
            info: format!("{name} · {line}"),
            line,
            picture: films.iter().find_map(|film| film.entry.cover.clone()),
            badge: films.iter().any(|film| film.entry.is_busy(now)).then_some("marker_record"),
        };
        (Item::Group(shelf.to_owned(), name.to_owned()), tile)
    }

    /// The shelves in their order, each with its films under their names. Films on the first two stand alone.
    fn film_shelves<'a>(&self, films: &'a [Film<'a>]) -> Vec<(String, Groups<'a>)> {
        let stopped = |film: &&Film| film.entry.info.as_ref().is_some_and(|info| info.stopped_at > 0);
        let mut begun: Vec<_> = films.iter().filter(stopped).collect();
        begun.sort_by_key(|film| Reverse(film.entry.info.as_ref().map_or(0, |info| info.last_played)));
        let alone = |films: Vec<&'a Film<'a>>| films.into_iter().take(RECENT).map(|film| ("", vec![film])).collect();
        let (mut movies, mut series, mut documentaries, mut other) = <(Groups, Groups, Groups, Groups)>::default();
        let mut genres: Vec<(u8, usize, Groups)> = Vec::new();
        for film in films {
            let group = genre_group(film.genre);
            if is_documentary(film.genre) {
                put(&mut documentaries, film.key(), film);
            } else if !film.series.is_empty() && group != NEWS {
                // each daily news programme is named as a series somewhere
                put(&mut series, film.series, film);
            } else if group == MOVIES {
                put(&mut movies, film.key(), film);
            } else if group == 0 {
                put(&mut other, film.key(), film);
            } else {
                let at = genres.iter().position(|(known, ..)| *known == group).unwrap_or_else(|| {
                    genres.push((group, 0, Vec::new()));
                    genres.len() - 1
                });
                genres[at].1 += 1;
                put(&mut genres[at].2, film.key(), film);
            }
        }
        genres.sort_by_key(|(_, count, _)| Reverse(*count));
        let named = |key: &str| self.text(key).to_owned();
        let mut shelves = vec![
            (named("moviebrowser.wall_continue"), alone(begun)),
            (named("moviebrowser.wall_newest"), alone(films.iter().collect())),
            (named("moviebrowser.wall_movies"), movies),
            (named("moviebrowser.wall_series"), series),
            (named("moviebrowser.wall_documentaries"), documentaries),
        ];
        let of_genre = |(group, _, films)| (named(&super::programmes::genre(group << 4)), films);
        shelves.extend(genres.into_iter().map(of_genre));
        shelves.push((named("moviebrowser.wall_other"), other));
        shelves
    }

    /// False if the wall is that of a group and this is gone.
    pub(super) fn fill_film_wall(&self, wall: &mut FilmWall) -> bool {
        let last = self.last_film.clone().map(Item::Film);
        let kept = if wall.moved { wall.selected().cloned() } else { last };
        let mut entries: Vec<_> = self.library.iter().collect();
        entries.sort_by_key(|entry| Reverse(entry.modified));
        let films: Vec<_> = entries.into_iter().map(Film::new).collect();
        let shelves = self.film_shelves(&films);
        wall.items.clear();
        if let Some(Item::Group(shelf, name)) = &wall.group {
            let groups = shelves.iter().filter(|(title, _)| title == shelf).flat_map(|(_, groups)| groups);
            let Some((_, films)) = groups.into_iter().find(|(known, _)| known == name) else { return false };
            let part = |film: &&Film| {
                let caption = if film.episode.is_empty() { film.entry.title() } else { &film.episode };
                self.film_tile(film, caption, self.film_time(film))
            };
            let (items, tiles): (Vec<_>, Vec<_>) = films.iter().map(part).unzip();
            wall.items = items;
            wall.screen.set_grid(name, &tiles, |at| wall.items.get(at) == kept.as_ref());
        } else {
            let mut rows = Vec::new();
            for (title, groups) in shelves {
                let tile = |(name, films): &(&str, Vec<&Film>)| match &films[..] {
                    // a series is one even with its first episode
                    [film] if name.is_empty() || film.series.is_empty() => self.single(film),
                    films => self.group_tile(&title, name, films),
                };
                let (items, tiles): (Vec<_>, _) = groups.iter().map(tile).unzip();
                wall.items.extend(items);
                rows.push(Shelf { title, tiles });
            }
            wall.screen.set_shelves(rows, |at| wall.items.get(at) == kept.as_ref());
        }
        let empty = if self.searching { "moviebrowser.scan_for_movies" } else { "moviebrowser.wall_empty" };
        wall.screen.set_empty(self.text(empty));
        wall.screen.set_title(self.text("moviebrowser.head"));
        self.name_film_keys(wall);
        true
    }

    fn name_film_keys(&self, wall: &mut FilmWall) {
        let is_film = matches!(wall.selected(), Some(Item::Film(_)));
        let mut commands = Vec::new();
        if is_film {
            let delete = self.text("timerlist.delete").trim_end_matches(':');
            commands.push(Command::new("delete", delete).on(Colour::Red));
        }
        commands.push(Command::new("view", self.text("moviebrowser.foot_list")).on(Colour::Yellow));
        if is_film {
            let more = [
                ("about", "moviebrowser.info_head"),
                ("edit", "films.edit"),
                ("cut", "moviebrowser.menu_cut_head"),
                ("cover", "films.cover"),
            ];
            commands.extend(more.map(|(name, text)| Command::new(name, self.text(text))));
        }
        let confirm = if is_film { self.text("moviebrowser.foot_play") } else { "" };
        wall.screen.set_commands(confirm, self.text("action.options"), commands);
    }

    pub(super) fn film_wall_moved(&mut self) {
        self.with_top(|state, content| {
            if let Content::FilmWall(wall) = content {
                wall.moved = true;
                state.name_film_keys(wall);
            }
        });
    }

    pub(super) fn film_on_wall(&self) -> Option<&PathBuf> {
        let Some(Content::FilmWall(wall)) = self.layers.last().map(|layer| &layer.content) else { return None };
        if let Item::Film(path) = wall.selected()? { Some(path) } else { None }
    }

    pub(super) fn choose_on_film_wall(&mut self) -> Vec<Effect> {
        let Some(Content::FilmWall(wall)) = self.layers.last().map(|layer| &layer.content) else { return Vec::new() };
        match wall.selected().cloned() {
            Some(Item::Film(_)) => self.choose_film(),
            Some(group) => self.show_film_wall(Some(group)),
            None => Vec::new(),
        }
    }
}
