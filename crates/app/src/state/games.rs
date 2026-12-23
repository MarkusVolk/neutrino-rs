//! The wall of the games: those of the emulators and those that are plugins.

use super::{Content, Effect, State};
use crate::games::{Library, News, Order, Search, cover_file};
use crate::programs;
use nn_config::table;
use nn_games::covers::Job;
use nn_games::{Game, System};
use nn_ui::{Colour, Command, Shelf, Tile, WallScreen};
use std::cmp::Reverse;
use std::collections::BTreeMap;

/// Hardware with fewer games has no shelf of its own.
const SHELF: usize = 4;
/// Of those played last.
const RECENT: usize = 12;

/// What is known of the games, also while the wall is not shown.
#[derive(Default)]
pub(super) struct Games {
    systems: Vec<System>,
    /// None before the first search.
    library: Option<Library>,
    recent: Vec<String>,
    /// Until the program ends.
    by_title: bool,
    /// How many covers are done of how many.
    covers: Option<(usize, usize)>,
    /// Something was started from the wall, which may have brought new games.
    search: bool,
}

impl Games {
    pub fn has_systems(&self) -> bool {
        !self.systems.is_empty()
    }

    fn by_key(&self, key: &str) -> Option<&Game> {
        self.library.as_ref()?.games.iter().find(|game| game.key() == key)
    }
}

/// What a tile stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    /// By its key.
    Game(String),
    /// By the name of its files.
    Program(String),
}

pub(crate) struct GameWall {
    pub screen: WallScreen,
    /// In the order of the tiles.
    items: Vec<Item>,
}

type Entry = (Item, Tile);

fn joined(parts: &[&str]) -> String {
    parts.iter().filter(|part| !part.is_empty()).copied().collect::<Vec<_>>().join(" · ")
}

fn game_entry(game: &Game) -> Entry {
    let Game { title, year, maker, hardware, picture, .. } = game;
    let tile = Tile {
        caption: game.short_title().to_owned(),
        line: joined(&[year, maker]),
        picture: picture.clone(),
        info: joined(&[title, year, maker, hardware]),
        badge: None,
    };
    (Item::Game(game.key()), tile)
}

fn program_entry(program: &crate::games::Program) -> Entry {
    let about = &program.found.about;
    let tile = Tile {
        caption: about.name.clone(),
        picture: program.cover.clone().or_else(|| program.icon.clone()),
        info: joined(&[&about.name, &about.description]),
        ..Tile::default()
    };
    (Item::Program(program.found.stem.clone()), tile)
}

/// A shelf for each initial, programs among the games.
fn by_title(library: &Library) -> Vec<(String, Vec<Entry>)> {
    let games = library.games.iter().map(|game| (game.title.to_lowercase(), game_entry(game)));
    let programs = library.programs.iter().map(|p| (p.found.about.name.to_lowercase(), program_entry(p)));
    let mut entries: Vec<_> = games.chain(programs).collect();
    entries.sort_by(|a, b| a.0.cmp(&b.0));
    let mut shelves = BTreeMap::<String, Vec<Entry>>::new();
    for (title, entry) in entries {
        let initial = title.chars().next().filter(|c| c.is_alphabetic());
        let name = initial.map_or("0-9".to_owned(), |c| c.to_uppercase().collect());
        shelves.entry(name).or_default().push(entry);
    }
    shelves.into_iter().collect()
}

/// One with many games has a shelf for each hardware they ran on, the largest first.
fn of_system(system: &System, games: &[Game], other: &str) -> Vec<(String, Vec<Entry>)> {
    let games: Vec<_> = games.iter().filter(|game| game.system == system.id).collect();
    let mut counts = BTreeMap::<&str, usize>::new();
    for game in &games {
        *counts.entry(game.main_hardware()).or_default() += 1;
    }
    counts.remove("");
    let several = counts.len() > 1;
    let mut large: Vec<_> = counts.into_iter().filter(|(_, count)| several && *count >= SHELF).collect();
    large.sort_by_key(|(_, count)| Reverse(*count));
    let entries = |fits: &dyn Fn(&str) -> bool| {
        games.iter().filter(|game| fits(game.main_hardware())).map(|game| game_entry(game)).collect()
    };
    let named = |part: &str| format!("{}: {part}", system.name);
    let mut shelves: Vec<_> =
        large.iter().map(|(hardware, _)| (named(hardware), entries(&|of| of == *hardware))).collect();
    let rest = entries(&|of| large.iter().all(|(hardware, _)| of != *hardware));
    shelves.push((if large.is_empty() { system.name.clone() } else { named(other) }, rest));
    shelves
}

impl State {
    /// The emulators there are, and the games played last.
    pub fn set_systems(&mut self, systems: Vec<System>, recent: Vec<String>) {
        (self.wall.systems, self.wall.recent) = (systems, recent);
    }

    fn search_games(&self) -> Effect {
        Effect::FindGames(Search {
            recordings: self.settings.get(table::NETWORK_NFS_RECORDINGDIR).into(),
            systems: self.wall.systems.clone(),
            programs: self.games().cloned().collect(),
        })
    }

    /// The wall is there, but nobody knows yet what is on it.
    pub(super) fn looks_for_first_games(&self) -> bool {
        let shown = self.layers.last().is_some_and(|layer| matches!(layer.content, Content::Games(_)));
        shown && self.wall.library.is_none()
    }

    /// Shows what was found the last time until the search is over.
    pub(super) fn show_games(&mut self) -> Vec<Effect> {
        let mut screen = WallScreen::new(self.skin.clone(), self.profile.clone(), self.size);
        screen.set_clock(self.clock());
        let mut wall = GameWall { screen, items: Vec::new() };
        self.fill_wall(&mut wall);
        let mut effects = self.push(Content::Games(Box::new(wall)));
        effects.push(self.search_games());
        effects
    }

    fn shelves(&self) -> Vec<(String, Vec<Entry>)> {
        let Some(library) = &self.wall.library else { return Vec::new() };
        if self.wall.by_title {
            return by_title(library);
        }
        let recent = self.wall.recent.iter().filter_map(|key| self.wall.by_key(key)).take(RECENT);
        let mut shelves = vec![(self.text("gamewall.recent").to_owned(), recent.map(game_entry).collect())];
        let other = self.text("gamewall.other");
        shelves.extend(self.wall.systems.iter().flat_map(|system| of_system(system, &library.games, other)));
        shelves.push((self.text("gamewall.programs").to_owned(), library.programs.iter().map(program_entry).collect()));
        shelves
    }

    fn fill_wall(&self, wall: &mut GameWall) {
        let selected = wall.screen.selected().and_then(|at| wall.items.get(at).cloned());
        wall.items.clear();
        let mut shelves = Vec::new();
        for (title, entries) in self.shelves() {
            let (items, tiles): (Vec<_>, _) = entries.into_iter().unzip();
            wall.items.extend(items);
            shelves.push(Shelf { title, tiles });
        }
        wall.screen.set_shelves(shelves, |at| wall.items.get(at) == selected.as_ref());
        wall.screen.set_empty(if self.wall.library.is_some() { self.text("gamewall.empty") } else { "" });
        self.name_wall(wall);
    }

    /// The title, which counts the covers, and the keys.
    fn name_wall(&self, wall: &mut GameWall) {
        let title = self.text("mainmenu.games");
        let count = self.wall.covers.map(|(done, all)| {
            let text = self.text("gamewall.covers_progress");
            text.replacen("%d", &done.to_string(), 1).replacen("%d", &all.to_string(), 1)
        });
        let covers = if count.is_some() { "gamewall.covers_stop" } else { "gamewall.covers" };
        wall.screen.set_title(joined(&[title, &count.unwrap_or_default()]));
        let commands = vec![
            Command::new("covers", self.text(covers)).on(Colour::Green),
            Command::new("sort", self.text("gamewall.sort")).on(Colour::Yellow),
            Command::new("about", self.text("gamewall.details")),
        ];
        wall.screen.set_commands(self.text("gamewall.start"), self.text("action.options"), commands);
    }

    /// The wall, wherever it is; it need not be drawn if something lies above it.
    fn with_wall(&mut self, change: impl FnOnce(&Self, &mut GameWall)) -> Vec<Effect> {
        let is_wall = |layer: &super::Layer| matches!(layer.content, Content::Games(_));
        let Some(at) = self.layers.iter().position(is_wall) else { return Vec::new() };
        let mut layer = self.layers.remove(at);
        if let Content::Games(wall) = &mut layer.content {
            change(self, wall);
        }
        self.layers.insert(at, layer);
        if at + 1 == self.layers.len() { vec![Effect::Draw] } else { Vec::new() }
    }

    /// It comes back after something that was started from it.
    pub(super) fn renew_wall(&mut self) {
        self.wall.search = !self.with_wall(Self::fill_wall).is_empty();
    }

    pub(super) fn look_for_new_games(&mut self) -> Option<Effect> {
        std::mem::take(&mut self.wall.search).then(|| self.search_games())
    }

    pub fn games_found(&mut self, library: Library) -> Vec<Effect> {
        let none = library.games.is_empty() && library.programs.is_empty();
        let same = self.wall.library.replace(library) == self.wall.library;
        // there are plugins, though without their files: these say how to get them
        if none
            && self.games().next().is_some()
            && let Some(Content::Games(_)) = self.layers.last().map(|layer| &layer.content)
        {
            self.pop();
            let entries = self.games().map(super::quick::plugin_entry).collect();
            return self.show_list("mainmenu.games", entries, "plugins.none", 0);
        }
        if same { Vec::new() } else { self.with_wall(Self::fill_wall) }
    }

    pub(super) fn sort_games(&mut self) -> Vec<Effect> {
        self.wall.by_title = !self.wall.by_title;
        self.with_wall(Self::fill_wall)
    }

    fn selected_item(&self) -> Option<Item> {
        let Some(Content::Games(wall)) = self.layers.last().map(|layer| &layer.content) else { return None };
        wall.items.get(wall.screen.selected()?).cloned()
    }

    pub(super) fn show_selected_game(&mut self) -> Vec<Effect> {
        let text = match self.selected_item() {
            Some(Item::Game(key)) => self.wall.by_key(&key).map(|game| {
                let file = game.file.to_string_lossy();
                [&game.title, &game.year, &game.maker, &game.hardware, &*file].map(str::to_owned)
            }),
            Some(Item::Program(name)) => self.plugin(&name).map(|found| {
                let about = &found.about;
                [&about.name, &about.description, "", "", ""].map(str::to_owned)
            }),
            None => None,
        };
        let lines = text.into_iter().flatten().filter(|line| !line.is_empty()).collect::<Vec<_>>();
        if lines.is_empty() { Vec::new() } else { self.tell(&lines.join("\n")) }
    }

    pub(super) fn start_tile(&mut self, index: usize) -> Vec<Effect> {
        let Some(Content::Games(wall)) = self.layers.last().map(|layer| &layer.content) else { return Vec::new() };
        match wall.items.get(index).cloned() {
            Some(Item::Game(key)) => self.start_game(&key),
            Some(Item::Program(name)) => self.start_from_menu(&name),
            None => Vec::new(),
        }
    }

    fn start_game(&mut self, key: &str) -> Vec<Effect> {
        let Some(game) = self.wall.by_key(key) else { return Vec::new() };
        let Some(system) = self.wall.systems.iter().find(|system| system.id == game.system) else { return Vec::new() };
        let args = vec![game.id.clone().into(), game.file.clone().into()];
        let start = programs::Order::Start { script: system.run.clone(), args, exit_key: true };
        let name = game.short_title().to_owned();
        let mut effects = self.keep_menus();
        effects.extend(self.go_away(&name, Some(key.to_owned()), start));
        effects
    }

    pub(super) fn played(&mut self, key: String) -> Effect {
        nn_games::note_played(&mut self.wall.recent, key);
        Effect::SavePlayed(self.wall.recent.clone())
    }

    // --- covers ---

    /// Those that are missing; or no more, if some are being fetched.
    pub(super) fn fetch_covers(&mut self) -> Vec<Effect> {
        if self.wall.covers.is_some() {
            return vec![Effect::Covers(Order::Stop)];
        }
        let Some(library) = &self.wall.library else { return Vec::new() };
        let mut jobs = Vec::new();
        for game in library.games.iter().filter(|game| game.picture.is_none()) {
            let system = self.wall.systems.iter().find(|system| system.id == game.system);
            let sources = system.map(|system| system.covers.clone()).unwrap_or_default();
            jobs.push(Job { title: game.title.clone(), file: game.file.clone(), sources });
        }
        let base = library.base.clone().unwrap_or_default();
        for program in library.programs.iter().filter(|p| p.cover.is_none() && library.base.is_some()) {
            let about = &program.found.about;
            let title = if about.cover.is_empty() { &about.name } else { &about.cover };
            let file = cover_file(&base, &program.found);
            jobs.push(Job { title: title.clone(), file, sources: about.covers.clone() });
        }
        jobs.retain(|job| !job.sources.is_empty());
        if jobs.is_empty() {
            return self.tell_of("gamewall.covers_none");
        }
        self.wall.covers = Some((0, jobs.len()));
        let mut effects = self.with_wall(Self::name_wall);
        effects.push(Effect::Covers(Order::Fetch(base, jobs)));
        effects
    }

    pub fn cover_news(&mut self, news: News) -> Vec<Effect> {
        let News::Done(found) = news else {
            self.wall.covers = None;
            return self.with_wall(Self::name_wall);
        };
        if let Some((done, _)) = &mut self.wall.covers {
            *done += 1;
        }
        let mut item = None;
        if let (Some((file, picture)), Some(library)) = (&found, &mut self.wall.library) {
            if let Some(game) = library.games.iter_mut().find(|game| game.file == *file) {
                game.picture = Some(picture.clone());
                item = Some(Item::Game(game.key()));
            }
            let base = library.base.clone().unwrap_or_default();
            if let Some(program) = library.programs.iter_mut().find(|p| cover_file(&base, &p.found) == *file) {
                program.cover = Some(picture.clone());
                item = Some(Item::Program(program.found.stem.clone()));
            }
        }
        self.with_wall(|state, wall| {
            state.name_wall(wall);
            let Some((_, picture)) = found else { return };
            let tiles = wall.items.iter().enumerate().filter(|(_, known)| Some(*known) == item.as_ref());
            // one played last is there twice
            tiles.for_each(|(at, _)| wall.screen.set_picture(at, picture.clone()));
        })
    }

    pub fn theme(&self) -> &nn_ui::Theme {
        &self.skin.theme
    }

    pub fn pictures(&self) -> &nn_ui::Pictures {
        &self.skin.pictures
    }

    /// One that was missing on the screen has been read.
    pub fn picture_read(&mut self) -> Vec<Effect> {
        if self.is_saving() {
            return self.saver_picture_read().then_some(Effect::Draw).into_iter().collect();
        }
        let is_info = matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Info(_)));
        self.list.renew_logo();
        if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Channels)) {
            return vec![Effect::Draw];
        }
        if is_info || self.backdrop().is_some() {
            self.rearranged = true;
            return self.refresh();
        }
        let shows =
            self.layers.last().is_some_and(|layer| matches!(layer.content, Content::Games(_) | Content::FilmWall(_)));
        let shows = match self.layers.last_mut().map(|layer| &mut layer.content) {
            Some(Content::Photo(screen)) => {
                screen.renew();
                true
            }
            Some(Content::Music(screen)) => {
                screen.renew_logo();
                true
            }
            _ => shows,
        };
        shows.then_some(Effect::Draw).into_iter().collect()
    }
}
