//! Pictures: a list of them, each on the whole screen, and a slide show.

use super::media::MediaOrder;
use super::quick::Order;
use super::{Content, Effect, State};
use crate::media::{Kind, Track};
use nn_config::table;
use nn_ui::{Action, Colour, Command, ListLook, ListScreen, MenuItem, PhotoScreen, Row};
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct Gallery {
    pictures: Vec<Track>,
    /// Sorted by the date instead of the name.
    by_date: bool,
    /// The one on the whole screen.
    at: usize,
    /// When the slide show goes on.
    next: Option<Instant>,
}

impl State {
    pub(super) fn show_gallery(&mut self) -> Vec<Effect> {
        let look = ListLook { icons: true, event_right: true, ..ListLook::default() };
        let mut screen = ListScreen::new(self.skin.clone(), self.profile.clone(), self.size, look);
        screen.set_clock(self.clock());
        let effects = self.push(Content::Pictures(Box::new(screen)));
        self.fill_gallery();
        effects
    }

    fn gallery(&mut self) -> Option<&mut ListScreen> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Pictures(screen) => Some(&mut **screen),
            _ => None,
        })
    }

    fn fill_gallery(&mut self) {
        let date = |track: &Track| if track.time > 0 { self.date(track.time) } else { String::new() };
        let kind = |track: &Track| {
            let ending = Path::new(&track.address).extension().filter(|_| !track.is_remote()).unwrap_or_default();
            ending.to_string_lossy().to_uppercase()
        };
        let row = |(at, track): (usize, &Track)| Row {
            number: at as u32 + 1,
            name: track.name.clone(),
            event: [kind(track), date(track)].join("  ").trim().to_owned(),
            lead: Some("picture"),
            ..Row::default()
        };
        let mut rows: Vec<_> = self.media.gallery.pictures.iter().enumerate().map(row).collect();
        let command = |name: &str, key: &str| Command::new(name, self.text(key));
        let is_empty = rows.is_empty();
        let mut commands = Vec::new();
        if is_empty {
            rows.push(Row { name: self.text("media.empty").to_owned(), dimmed: true, ..Row::default() });
        } else {
            commands.push(command("remove", "audioplayer.delete").on(Colour::Red));
        }
        commands.push(command("add", "audioplayer.add").on(Colour::Green));
        if !is_empty {
            let sort = if self.media.gallery.by_date { "date" } else { "filename" };
            commands.push(command("clear", "audioplayer.deleteall").on(Colour::Yellow));
            commands.push(command("slides", "pictureviewer.slideshow").on(Colour::Blue));
            commands.push(command("sort", &format!("pictureviewer.sortorder.{sort}")));
            commands.push(command("delete", "filebrowser.delete"));
        }
        let title = self.text("pictureviewer.head").to_owned();
        let confirm = if is_empty { String::new() } else { self.text("pictureviewer.show").to_owned() };
        let options = self.text("action.options").to_owned();
        let Some(screen) = self.gallery() else { return };
        let selected = screen.selected();
        screen.set_title(title);
        screen.set_rows(rows);
        screen.select(selected);
        screen.set_commands(confirm, options, commands);
    }

    pub(super) fn add_pictures(&mut self, tracks: Vec<Track>, plays: bool) -> Vec<Effect> {
        let mut effects = Vec::new();
        if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Disk(_))) {
            effects.extend(self.pop());
        }
        let first = self.media.gallery.pictures.len();
        self.media.gallery.pictures.extend(tracks);
        self.fill_gallery();
        self.gallery().into_iter().for_each(|screen| screen.select(first));
        effects.push(Effect::Draw);
        if plays {
            effects.extend(self.show_photo(first, true));
        }
        effects
    }

    pub(super) fn take_picture_out(&mut self, address: &str) {
        self.media.gallery.pictures.retain(|picture| picture.address != address);
        self.fill_gallery();
    }

    /// On the whole screen.
    pub(super) fn shows_picture(&self, address: &str) -> bool {
        let gallery = &self.media.gallery;
        let is_there = self.layers.iter().any(|layer| matches!(layer.content, Content::Photo(_)));
        is_there && gallery.pictures.get(gallery.at).is_some_and(|picture| picture.address == address)
    }

    /// Those of a media server, instead of what is in the list.
    pub(super) fn show_these(&mut self, tracks: Vec<Track>, at: usize) -> Vec<Effect> {
        self.media.gallery.pictures = tracks;
        self.show_photo(at, false)
    }

    pub(super) fn gallery_command(&mut self, name: &str) -> Vec<Effect> {
        let selected = self.gallery().map_or(0, |screen| screen.selected());
        let gallery = &mut self.media.gallery;
        match name {
            "add" => return self.show_disk(Some(Kind::Picture)),
            "remove" if selected < gallery.pictures.len() => drop(gallery.pictures.remove(selected)),
            "clear" => gallery.pictures.clear(),
            "sort" => {
                gallery.by_date = !gallery.by_date;
                if gallery.by_date {
                    gallery.pictures.sort_by_key(|picture| picture.time);
                } else {
                    gallery.pictures.sort_by_cached_key(|picture| picture.name.to_lowercase());
                }
            }
            "slides" => return self.show_photo(selected, true),
            "delete" => return self.ask_to_delete(selected),
            _ => return Vec::new(),
        }
        self.fill_gallery();
        vec![Effect::Draw]
    }

    pub(super) fn act_on_gallery(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::PlayPause => self.gallery_command("slides"),
            Action::Mute => self.gallery_command("delete"),
            action => self.act_on_sound(action),
        }
    }

    fn ask_to_delete(&mut self, at: usize) -> Vec<Effect> {
        let picture = self.media.gallery.pictures.get(at).filter(|picture| !picture.is_remote());
        let Some(path) = picture.map(|picture| picture.address.clone()) else { return Vec::new() };
        let text = format!("{} {path} {}", self.text("filebrowser.dodelete1"), self.text("filebrowser.dodelete2"));
        self.ask(&text, false, Order::Media(MediaOrder::Delete(path.into())))
    }

    /// The file is about to go.
    pub(super) fn forget_picture(&mut self, path: &Path) -> Vec<Effect> {
        let gallery = &mut self.media.gallery;
        let before = gallery.pictures.len();
        gallery.pictures.retain(|picture| Path::new(&picture.address) != path);
        if gallery.pictures.len() == before {
            return Vec::new();
        }
        self.fill_gallery();
        if self.media.gallery.pictures.is_empty() {
            self.layers.retain(|layer| !matches!(layer.content, Content::Photo(_)));
            self.rearranged = true;
        }
        self.media.gallery.at = self.media.gallery.at.min(self.media.gallery.pictures.len().saturating_sub(1));
        self.renew_photo()
    }

    // --- on the whole screen ---

    pub(super) fn show_last_photo(&mut self) -> Vec<Effect> {
        self.show_photo(self.media.gallery.pictures.len().saturating_sub(1), false)
    }

    pub(super) fn show_photo(&mut self, at: usize, slides: bool) -> Vec<Effect> {
        if at >= self.media.gallery.pictures.len() {
            return Vec::new();
        }
        // it covers the picture of the TV, and the sound alone is of no use
        let mut effects = if self.jukebox_plays() { Vec::new() } else { self.leave_tv() };
        let screen = PhotoScreen::new(self.skin.clone(), self.size, self.text("media.unreadable").to_owned());
        effects.extend(self.push(Content::Photo(Box::new(screen))));
        effects.extend(self.go_to_photo(at, slides));
        effects
    }

    fn photo(&mut self) -> Option<&mut PhotoScreen> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Photo(screen) => Some(&mut **screen),
            _ => None,
        })
    }

    fn go_to_photo(&mut self, at: usize, slides: bool) -> Vec<Effect> {
        let time = Duration::from_secs(self.settings.get(table::PICVIEWER_SLIDE_TIME).max(1) as u64);
        self.media.gallery.at = at;
        self.media.gallery.next = slides.then(|| Instant::now() + time);
        self.gallery().into_iter().for_each(|screen| screen.select(at));
        let mut effects = self.renew_photo();
        effects.push(Effect::Draw);
        effects
    }

    /// Shows the file of the picture, once it is there.
    pub(super) fn renew_photo(&mut self) -> Vec<Effect> {
        if self.photo().is_none() {
            return Vec::new();
        }
        let gallery = &self.media.gallery;
        let address = |at: usize| gallery.pictures.get(at).map(|picture| picture.address.clone()).unwrap_or_default();
        let (this, next) = (address(gallery.at), address((gallery.at + 1) % gallery.pictures.len().max(1)));
        let (path, first) = self.picture_of(&this);
        let (next, second) = self.picture_of(&next);
        if let Some(screen) = self.photo() {
            screen.set(path, next);
            screen.renew();
        }
        first.into_iter().chain(second).collect()
    }

    fn turn_photo(&mut self, by: isize) -> Vec<Effect> {
        let (count, at) = (self.media.gallery.pictures.len(), self.media.gallery.at);
        if count == 0 {
            return Vec::new();
        }
        let to = (at as isize + by).rem_euclid(count as isize) as usize;
        self.go_to_photo(to, self.media.gallery.next.is_some())
    }

    pub(super) fn slide_due(&self) -> Option<Instant> {
        let shows = matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Photo(_)));
        self.media.gallery.next.filter(|_| shows)
    }

    pub(super) fn next_slide(&mut self) -> Vec<Effect> {
        self.turn_photo(1)
    }

    pub(super) fn photo_command(&mut self, name: &str) -> Vec<Effect> {
        let at = self.media.gallery.at;
        match name {
            "closer" | "further" => {
                self.media.gallery.next = None;
                self.photo().into_iter().for_each(|screen| screen.zoom(name == "closer"));
                vec![Effect::Draw]
            }
            "slides" => {
                let runs = self.media.gallery.next.is_some();
                self.go_to_photo(at, !runs)
            }
            "delete" => self.ask_to_delete(at),
            _ => Vec::new(),
        }
    }

    pub(super) fn act_on_photo(&mut self, action: Action) -> Vec<Effect> {
        let is_zoomed = self.photo().is_some_and(|screen| screen.is_zoomed());
        let go = |state: &mut Self, by| {
            state.photo().into_iter().for_each(|screen| screen.go(by));
            vec![Effect::Draw]
        };
        match action {
            Action::Left if is_zoomed => go(self, (-1, 0)),
            Action::Right if is_zoomed => go(self, (1, 0)),
            Action::Up if is_zoomed => go(self, (0, -1)),
            Action::Down if is_zoomed => go(self, (0, 1)),
            Action::Digit(4) => go(self, (-1, 0)),
            Action::Digit(6) => go(self, (1, 0)),
            Action::Digit(2) => go(self, (0, -1)),
            Action::Digit(8) => go(self, (0, 1)),
            Action::Digit(1) => self.photo_command("further"),
            Action::Digit(3) => self.photo_command("closer"),
            Action::Left | Action::Up | Action::ChannelDown | Action::PageUp => self.turn_photo(-1),
            Action::Right | Action::Down | Action::ChannelUp | Action::PageDown => self.turn_photo(1),
            Action::Confirm if is_zoomed => {
                // all of it again
                while self.photo().is_some_and(|screen| screen.is_zoomed()) {
                    self.photo_command("further");
                }
                vec![Effect::Draw]
            }
            Action::Confirm | Action::PlayPause => self.photo_command("slides"),
            Action::Command(name) if name == "blue" => self.photo_command("slides"),
            Action::Stop => self.pop(),
            Action::Mute => self.photo_command("delete"),
            Action::Context | Action::MainMenu => self.show_photo_menu(),
            action => self.act_on_sound(action),
        }
    }

    fn show_photo_menu(&mut self) -> Vec<Effect> {
        let can = |state: &mut Self, closer| state.photo().is_some_and(|screen| screen.can_zoom(closer));
        let (closer, further) = (can(self, true), can(self, false));
        let entry = |key: &str, name: &str, can: bool| {
            (MenuItem::entry(self.text(key)), can.then(|| Order::Command(name.to_owned())))
        };
        let runs = self.media.gallery.next.is_some();
        let slides = if runs { "audioplayer.pause" } else { "pictureviewer.slideshow" };
        let entries = vec![
            entry(slides, "slides", true),
            entry("pictureviewer.help14", "closer", closer),
            entry("pictureviewer.help13", "further", further),
            entry("filebrowser.delete", "delete", true),
        ];
        self.show_list("action.options", entries, "media.nothing", 0)
    }
}
