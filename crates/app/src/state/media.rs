//! What the screens for films, music and pictures of the viewer share: the end and the return of live TV, and what is
//! read for them elsewhere.

use super::busy::With;
use super::{Content, Effect, Layer, State, cast, disk, gallery, jukebox, reel};
use crate::films;
use crate::media::{Job, Kind, News, Place, Source, Track};
use nn_dvb::ChannelId;
use nn_epg::Entry;
use nn_ui::Fact;
use std::collections::HashMap;
use std::path::PathBuf;

/// What the menu and its lists ask for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum MediaOrder {
    /// Files of one kind to be played.
    Files(Kind),
    Music,
    Radio,
    Pictures,
    Servers,
    /// Other stations.
    Stations(Source),
    Delete(PathBuf),
    /// What happens at the end of a film.
    Repeat(i64),
    /// The playlist is written over another one.
    Save(PathBuf),
}

#[derive(Default)]
pub(super) enum Aim {
    #[default]
    Watch,
    /// It is still to come: if it is not there, the viewer wants its channel.
    OrZap,
    /// To have it among the recordings.
    Keep(ChannelId, Entry),
}

/// A programme on its way from a media library to the recordings.
pub(super) struct Loading {
    pub id: u32,
    pub channel: ChannelId,
    /// When the guide says it begins.
    pub start: i64,
    pub title: String,
}

/// A station that is recorded.
pub(super) struct Taping {
    pub id: u32,
    pub address: String,
    pub name: String,
}

#[derive(Default)]
pub(super) struct Media {
    pub jukebox: jukebox::Jukebox,
    pub gallery: gallery::Gallery,
    pub reel: Option<reel::Reel>,
    /// Where the viewer was last, for each kind.
    pub places: [Option<Place>; 4],
    /// The number of the last job that is waited for.
    pub asked: u64,
    /// What the viewer wants with what is found in the media libraries.
    pub aim: Aim,
    pub loading: Vec<Loading>,
    pub taping: Vec<Taping>,
    /// The number of the last one of both.
    pub loads: u32,
    /// What a phone has handed over.
    pub cast: Option<cast::Handed>,
    /// Live TV has ended for something here.
    pub is_tv_gone: bool,
    /// Pictures from the network, None as long as they are on their way or if there are none.
    loaded: HashMap<String, Option<PathBuf>>,
}

fn is_of_media(layer: &Layer) -> bool {
    matches!(layer.content, Content::Music(_) | Content::Disk(_) | Content::Pictures(_) | Content::Photo(_))
}

impl State {
    pub(super) fn media_order(&mut self, order: MediaOrder) -> Vec<Effect> {
        match order {
            MediaOrder::Files(kind) => self.show_disk(Some(kind)),
            MediaOrder::Servers => self.show_disk(None),
            MediaOrder::Music => self.show_music(false),
            MediaOrder::Radio => self.show_music(true),
            MediaOrder::Pictures => self.show_gallery(),
            MediaOrder::Stations(source) => self.load_stations(source),
            MediaOrder::Delete(path) => self.delete_file(path),
            MediaOrder::Repeat(how) => self.set_repeat(how),
            MediaOrder::Save(path) => vec![Effect::Media(Job::Save(path, self.titles().to_vec()))],
        }
    }

    pub fn media_news(&mut self, news: News) -> Vec<Effect> {
        match news {
            News::Found(id, found) if id == self.media.asked => self.disk_read(found),
            News::Collected(id, kind, tracks, plays) if id == self.media.asked => {
                let mut effects = self.close_busy(With::Media);
                effects.extend(self.collected(kind, tracks, plays));
                effects
            }
            News::Stations(id, found) if id == self.media.asked => {
                let mut effects = self.close_busy(With::Media);
                effects.extend(self.stations_read(found));
                effects
            }
            News::Online(id, found) if id == self.media.asked => {
                let mut effects = self.close_busy(With::Media);
                effects.extend(self.found_online(found));
                effects
            }
            News::Saver(pictures) => {
                self.saver_pictures(pictures);
                vec![Effect::Draw]
            }
            News::Found(..) | News::Collected(..) | News::Stations(..) | News::Online(..) => Vec::new(),
            News::Picture(address, path) => {
                self.media.loaded.insert(address, path);
                let mut effects = self.renew_photo();
                self.fill_music();
                effects.extend(self.refresh_media());
                effects
            }
            News::Done(Ok(())) => self.disk_changed(),
            News::Done(Err(why)) => {
                let mut effects = self.disk_changed();
                effects.extend(self.tell(&why));
                effects
            }
        }
    }

    /// One file for a client; what is in the lists of the viewer stays there.
    pub fn play_track(&mut self, kind: Kind, track: Track) -> Vec<Effect> {
        let mut effects = self.wake(true);
        effects.extend(self.close_menus());
        match kind {
            Kind::Film => effects.extend(self.start_reel(vec![track], 0)),
            Kind::Music => {
                effects.extend(self.show_music(false));
                effects.extend(self.add_titles(vec![track], true));
            }
            Kind::Picture => {
                effects.extend(self.show_gallery());
                effects.extend(self.add_pictures(vec![track], false));
                effects.extend(self.show_last_photo());
            }
        }
        effects
    }

    fn collected(&mut self, kind: Kind, tracks: Vec<Track>, plays: bool) -> Vec<Effect> {
        if tracks.is_empty() {
            let text = self.text("media.nothing").to_owned();
            return self.tell(&text);
        }
        match kind {
            Kind::Film => self.add_to_reel(tracks).unwrap_or_else(|tracks| self.start_reel(tracks, 0)),
            Kind::Music => self.add_titles(tracks, plays),
            Kind::Picture => self.add_pictures(tracks, plays),
        }
    }

    /// The next job that is waited for.
    pub(super) fn ask_media(&mut self, job: impl FnOnce(u64) -> Job) -> Effect {
        self.media.asked += 1;
        Effect::Media(job(self.media.asked))
    }

    /// While something is read.
    pub(super) fn wait_for_media(&mut self, title: &str, text: &str) -> Vec<Effect> {
        let text = Fact::Text(self.text(text).to_owned());
        self.show_busy(With::Media, title, vec![text])
    }

    pub(super) fn stop_waiting(&mut self) -> Vec<Effect> {
        self.media.asked += 1;
        let mut effects = self.close_busy(With::Media);
        effects.push(Effect::Media(Job::Stop));
        effects
    }

    /// The file of a picture, which may have to be loaded first.
    pub(super) fn picture_of(&mut self, address: &str) -> (Option<PathBuf>, Option<Effect>) {
        if address.is_empty() {
            return (None, None);
        }
        if !address.contains("://") {
            return (Some(address.into()), None);
        }
        if let Some(known) = self.media.loaded.get(address) {
            // only the last ones are kept
            let path = known.clone().filter(|path| path.is_file());
            if known.is_none() || path.is_some() {
                return (path, None);
            }
        }
        self.media.loaded.insert(address.to_owned(), None);
        (None, Some(Effect::Media(Job::Picture(address.to_owned()))))
    }

    fn refresh_media(&self) -> Vec<Effect> {
        self.layers.last().is_some_and(is_of_media).then_some(Effect::Draw).into_iter().collect()
    }

    /// The program has its place without live TV now.
    pub(super) fn leave_tv(&mut self) -> Vec<Effect> {
        if self.media.is_tv_gone {
            return Vec::new();
        }
        let mut effects = self.drop_page("something else is played");
        effects.extend(self.end_shift());
        effects.extend(self.end_film());
        self.media.is_tv_gone = true;
        effects.extend(self.forget_playing());
        effects.extend(self.forget_teletext());
        self.zaps += 1;
        effects.push(Effect::LeaveLive);
        effects
    }

    /// Live TV comes back when the last of these screens has gone.
    pub(super) fn left_media(&mut self) -> Vec<Effect> {
        if !self.media.is_tv_gone || self.layers.iter().any(is_of_media) {
            return Vec::new();
        }
        let mut effects = self.end_media();
        effects.extend(self.tune_in_again());
        effects
    }

    /// All of these screens go.
    pub(super) fn close_media(&mut self) -> Vec<Effect> {
        self.layers.retain(|layer| !is_of_media(layer));
        self.rearranged = true;
        let mut effects = self.left_media();
        effects.push(Effect::Draw);
        effects
    }

    /// Something else is on now, so these screens and what they play go.
    pub(super) fn end_media(&mut self) -> Vec<Effect> {
        let before = self.layers.len();
        let was_in_use = std::mem::take(&mut self.media.is_tv_gone);
        if was_in_use {
            self.layers.retain(|layer| !is_of_media(layer));
        }
        self.rearranged |= self.layers.len() != before;
        let mut effects = self.stop_music();
        effects.extend(was_in_use.then_some(Effect::Film(films::Order::Trim)));
        effects
    }

    /// The last place for this kind, and the one the viewer has set.
    pub(super) fn place_for(&self, kind: Option<Kind>) -> Option<Place> {
        if let Some(place) = &self.media.places[disk::slot(kind)] {
            return Some(place.clone());
        }
        Some(kind.map_or(Place::Servers, |kind| Place::Dir(self.start_of(kind))))
    }
}
