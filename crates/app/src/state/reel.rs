//! Several films one after the other.

use super::media::MediaOrder;
use super::quick::Order;
use super::{Content, Effect, Layer, State};
use crate::films::Film;
use crate::media::{Kind, Track};
use nn_config::table;
use nn_record::MovieInfo;
use nn_ui::{Colour, Command, ListLook, ListScreen, MenuItem, Row};
use std::path::Path;
use std::time::SystemTime;

pub(super) struct Reel {
    tracks: Vec<Track>,
    at: usize,
    /// The film that is on was taken out; its place is that of the next one now.
    is_out: bool,
    /// Sorted by the date instead of the name.
    by_date: bool,
    /// 1 repeats the film, 2 all of them.
    pub repeat: i64,
    /// The screens it was started from.
    layers: Vec<Layer>,
}

impl State {
    /// Plays them from one on. The screens from now come back at the end.
    pub(super) fn start_reel(&mut self, tracks: Vec<Track>, at: usize) -> Vec<Effect> {
        let first = tracks.get(at).filter(|track| !track.is_remote());
        if let Some(dir) = first.and_then(|track| Path::new(&track.address).parent()) {
            self.settings.set(table::NETWORK_NFS_MOVIEDIR, dir.display().to_string());
        }
        let repeat = self.settings.get(table::MOVIEPLAYER_REPEAT_ON);
        let reel = Reel { tracks, at, is_out: false, by_date: false, repeat, layers: std::mem::take(&mut self.layers) };
        let mut effects = self.play_reel(reel);
        effects.push(Effect::SaveSettings);
        effects
    }

    fn play_reel(&mut self, reel: Reel) -> Vec<Effect> {
        let Some(track) = reel.tracks.get(reel.at).cloned() else { return Vec::new() };
        let mut effects = self.wake(true);
        effects.extend(self.drop_page("the channel or the mode changed"));
        effects.extend(self.end_shift());
        effects.extend(self.end_film());
        self.films += 1;
        self.layers.clear();
        let info = MovieInfo { title: track.name.clone(), ..MovieInfo::default() };
        effects.extend(self.begin_film(track.name, None, info, Film { address: track.address, ..Film::default() }));
        self.media.reel = Some(reel);
        effects
    }

    /// The entry with this place in the running list.
    pub(super) fn play_from_reel(&mut self, at: usize) -> Vec<Effect> {
        match self.media.reel.take() {
            Some(reel) if at < reel.tracks.len() => self.play_reel(Reel { at, is_out: false, ..reel }),
            reel => {
                self.media.reel = reel;
                Vec::new()
            }
        }
    }

    /// The one so many further on; None if there is no list.
    pub(super) fn play_beside_reel(&mut self, by: isize) -> Option<Vec<Effect>> {
        let reel = self.media.reel.as_ref().filter(|reel| reel.tracks.len() > 1)?;
        let from = reel.at as isize - isize::from(reel.is_out && by > 0);
        let to = (from + by).rem_euclid(reel.tracks.len() as isize) as usize;
        Some(self.play_from_reel(to))
    }

    /// What follows by itself, if there is something.
    pub(super) fn go_on_with_reel(&mut self) -> Option<Vec<Effect>> {
        let reel = self.media.reel.as_ref()?;
        let next = reel.at + usize::from(!reel.is_out);
        let to = match reel.repeat {
            1 if !reel.is_out => reel.at,
            2 => next % reel.tracks.len(),
            _ => Some(next).filter(|at| *at < reel.tracks.len())?,
        };
        Some(self.play_from_reel(to))
    }

    /// The list goes; its screens are what is shown next.
    pub(super) fn leave_reel(&mut self) -> bool {
        let Some(reel) = self.media.reel.take() else { return false };
        self.layers = reel.layers;
        self.rearranged = true;
        true
    }

    pub(super) fn set_repeat(&mut self, how: i64) -> Vec<Effect> {
        self.media.reel.iter_mut().for_each(|reel| reel.repeat = how);
        self.refresh()
    }

    /// What the menu of a film has for a list.
    pub(super) fn reel_entries(&self) -> Vec<(MenuItem, Option<Order>)> {
        let Some(reel) = &self.media.reel else { return Vec::new() };
        let mut entries = Vec::new();
        entries.push((MenuItem::entry(self.text("media.playlist")), Some(Order::Command("playlist".into()))));
        let (now, next) = match reel.repeat {
            1 => ("media.repeat_one", 2),
            2 => ("media.repeat_all", 0),
            _ => ("media.repeat_off", 1),
        };
        let item = MenuItem { value: self.text(now).to_owned(), ..MenuItem::entry(self.text("media.repeat")) };
        entries.push((item, Some(Order::Media(MediaOrder::Repeat(next)))));
        entries
    }

    pub(super) fn show_reel(&mut self) -> Vec<Effect> {
        let Some(at) = self.media.reel.as_ref().map(|reel| reel.at) else { return Vec::new() };
        let look = ListLook { icons: true, numbers: true, event_right: true, ..ListLook::default() };
        let mut screen = ListScreen::new(self.skin.clone(), self.profile.clone(), self.size, look);
        screen.set_clock(self.clock());
        screen.set_title(self.text("media.playlist").to_owned());
        let effects = self.push(Content::Reel(Box::new(screen)));
        self.fill_reel(at);
        effects
    }

    fn reel_screen(&mut self) -> Option<&mut ListScreen> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Reel(screen) => Some(&mut **screen),
            _ => None,
        })
    }

    fn fill_reel(&mut self, selected: usize) {
        let Some(reel) = &self.media.reel else { return };
        let row = |(at, track): (usize, &Track)| {
            let is_on = at == reel.at && !reel.is_out;
            Row {
                number: at as u32 + 1,
                name: track.name.clone(),
                event: if track.time > 0 { self.date(track.time) } else { String::new() },
                marked: is_on,
                lead: is_on.then_some("mp_play"),
                ..Row::default()
            }
        };
        let rows = reel.tracks.iter().enumerate().map(row).collect();
        let sort = if reel.by_date { "pictureviewer.sortorder.date" } else { "pictureviewer.sortorder.filename" };
        let command = |name: &str, key: &str, colour| Command::new(name, self.text(key)).on(colour);
        let commands = vec![
            command("remove", "audioplayer.delete", Colour::Red),
            command("add", "audioplayer.add", Colour::Green),
            command("sort", sort, Colour::Yellow),
            command("shuffle", "audioplayer.shuffle", Colour::Blue),
        ];
        let (confirm, options) = (self.text("audioplayer.play").to_owned(), self.text("action.options").to_owned());
        let Some(screen) = self.reel_screen() else { return };
        screen.set_rows(rows);
        screen.select(selected);
        screen.set_commands(confirm, options, commands);
    }

    pub(super) fn reel_command(&mut self, name: &str) -> Vec<Effect> {
        let mut selected = self.reel_screen().map_or(0, |screen| screen.selected());
        let Some(reel) = &mut self.media.reel else { return Vec::new() };
        match name {
            "add" => return self.show_disk(Some(Kind::Film)),
            // the last one stays
            "remove" if reel.tracks.len() > 1 && selected < reel.tracks.len() => {
                reel.tracks.remove(selected);
                match selected.cmp(&reel.at) {
                    std::cmp::Ordering::Less => reel.at -= 1,
                    std::cmp::Ordering::Equal => reel.is_out = true,
                    std::cmp::Ordering::Greater => {}
                }
                selected = selected.min(reel.tracks.len() - 1);
            }
            "sort" | "shuffle" => {
                let on = reel.tracks.get(reel.at).map(|track| track.address.clone());
                if name == "shuffle" {
                    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
                    super::jukebox::shuffle(&mut reel.tracks, now.as_nanos() as u64);
                } else {
                    reel.by_date = !reel.by_date;
                    if reel.by_date {
                        reel.tracks.sort_by_key(|track| track.time);
                    } else {
                        reel.tracks.sort_by_cached_key(|track| track.name.to_lowercase());
                    }
                }
                // the film that is on goes along, or else the next one
                let place = reel.tracks.iter().position(|track| Some(&track.address) == on.as_ref());
                reel.at = place.unwrap_or(reel.tracks.len());
                selected = reel.at;
            }
            _ => return Vec::new(),
        }
        self.fill_reel(selected);
        vec![Effect::Draw]
    }

    /// Films for the end of the running list, if they were chosen for it; else they are given back.
    pub(super) fn add_to_reel(&mut self, tracks: Vec<Track>) -> Result<Vec<Effect>, Vec<Track>> {
        if self.reel_screen().is_none() {
            return Err(tracks);
        }
        let Some(reel) = &mut self.media.reel else { return Err(tracks) };
        let first = reel.tracks.len();
        reel.tracks.extend(tracks);
        if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Disk(_))) {
            self.layers.pop();
            self.rearranged = true;
        }
        self.fill_reel(first);
        Ok(vec![Effect::Draw])
    }
}
