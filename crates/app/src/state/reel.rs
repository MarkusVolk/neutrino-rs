//! Several films one after the other.

use super::media::MediaOrder;
use super::quick::Order;
use super::{Effect, Layer, State};
use crate::films::Film;
use crate::media::Track;
use nn_config::table;
use nn_record::MovieInfo;
use nn_ui::MenuItem;
use std::path::Path;

pub(super) struct Reel {
    tracks: Vec<Track>,
    at: usize,
    /// 1 repeats the film, 2 all of them.
    repeat: i64,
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
        let reel = Reel { tracks, at, repeat, layers: std::mem::take(&mut self.layers) };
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
            Some(reel) if at < reel.tracks.len() => self.play_reel(Reel { at, ..reel }),
            reel => {
                self.media.reel = reel;
                Vec::new()
            }
        }
    }

    /// The one so many further on; None if there is no list.
    pub(super) fn play_beside_reel(&mut self, by: isize) -> Option<Vec<Effect>> {
        let reel = self.media.reel.as_ref().filter(|reel| reel.tracks.len() > 1)?;
        let to = (reel.at as isize + by).rem_euclid(reel.tracks.len() as isize) as usize;
        Some(self.play_from_reel(to))
    }

    /// What follows by itself, if there is something.
    pub(super) fn go_on_with_reel(&mut self) -> Option<Vec<Effect>> {
        let reel = self.media.reel.as_ref()?;
        let to = match reel.repeat {
            1 => reel.at,
            2 => (reel.at + 1) % reel.tracks.len(),
            _ => Some(reel.at + 1).filter(|at| *at < reel.tracks.len())?,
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
        if reel.tracks.len() > 1 {
            entries.push((MenuItem::entry(self.text("media.playlist")), Some(Order::Command("playlist".into()))));
        }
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
        let Some(reel) = &self.media.reel else { return Vec::new() };
        let entry = |(at, track): (usize, &Track)| {
            (MenuItem::entry(track.name.clone()), Some(Order::Media(MediaOrder::Title(at))))
        };
        let entries = reel.tracks.iter().enumerate().map(entry).collect();
        self.show_list("media.playlist", entries, "media.nothing", reel.at)
    }
}
