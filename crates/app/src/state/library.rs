//! What is on, or was, from the media libraries of the broadcasters.

use super::media::{Aim, Loading};
use super::quick::Order;
use super::{Effect, State};
use crate::loads::News;
use crate::media::{Job, Track};
use crate::online::{Found, Hit, Wanted};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_epg::Entry;
use nn_record::Programme;
use nn_record::fetch::{Fetch, Fetched};
use nn_ui::MenuItem;
use nn_web::tv::Message;

impl State {
    /// Much is there days before it is sent.
    pub(super) fn may_be_online(&self, entry: &Entry) -> bool {
        !entry.title.is_empty() && !self.is_radio()
    }

    fn wanted_online(&self, channel: ChannelId, entry: &Entry) -> Wanted {
        let event = self.programmes.event(entry);
        let (episode, about) = event.map(|event| self.programmes.texts(&event)).unwrap_or_default();
        let channel = self.lists.channel(channel).map_or(String::new(), |c| c.display_name().to_owned());
        Wanted::new(channel, entry, episode, about)
    }

    pub(super) fn look_online(&mut self, aim: Aim) -> Vec<Effect> {
        let Some((channel, entry)) = self.shown_programme().filter(|(_, entry)| self.may_be_online(entry)) else {
            return Vec::new();
        };
        let wanted = self.wanted_online(channel, &entry);
        self.media.aim = aim;
        let mut effects = self.wait_for_media("online.title", "online.looking");
        effects.push(self.ask_media(|id| Job::Online(id, wanted)));
        effects
    }

    /// Plays the one that is meant, or lets the viewer choose.
    pub(super) fn found_online(&mut self, found: Result<Found, String>) -> Vec<Effect> {
        let aim = std::mem::take(&mut self.media.aim);
        match found {
            Ok(Found { sure: Some(hit), is_certain, .. }) if is_certain || !matches!(aim, Aim::Keep(..)) => match aim {
                Aim::Keep(channel, entry) => self.keep_online(channel, &entry, &hit, true),
                Aim::Watch | Aim::OrZap => self.play_online(&hit),
            },
            _ if matches!(aim, Aim::OrZap) => self.zap_in_timeline(),
            _ if let Aim::Keep(channel, entry) = &aim
                && entry.end() > self.moment.now =>
            {
                self.toggle_timer(*channel, entry, true)
            }
            Ok(Found { all, .. }) if all.is_empty() => {
                let text = self.text("online.nothing").to_owned();
                self.tell(&text)
            }
            Ok(Found { all, .. }) => {
                let order = |hit| match &aim {
                    Aim::Keep(channel, entry) => Order::KeepOnline(Box::new((*channel, entry.clone(), hit))),
                    Aim::Watch | Aim::OrZap => Order::Online(Box::new(hit)),
                };
                let entries = all.into_iter().map(|hit| (self.online_item(&hit), Some(order(hit)))).collect();
                self.show_list("online.title", entries, "online.nothing", 0)
            }
            Err(why) => {
                let text = format!("{}\n{why}", self.text("online.failed"));
                self.tell(text.trim_end())
            }
        }
    }

    /// Goes by itself.
    pub(super) fn say_shortly(&mut self, key: &str, more: &str) -> Vec<Effect> {
        let text = format!("{}\n{more}", self.text(key)).trim_end().to_owned();
        self.show_note(&Message { text, popup: false, silent: true, timeout: 0 })
    }

    fn online_item(&self, hit: &Hit) -> MenuItem {
        let (date, minutes) = (self.date(hit.start), hit.length.as_secs() / 60);
        let from = [hit.channel.as_str(), hit.topic.as_str()].into_iter().filter(|text| !text.is_empty());
        let mut hint = from.collect::<Vec<_>>().join(" · ");
        if !hit.about.is_empty() {
            hint = format!("{hint}\n{}", hit.about);
        }
        let value = format!("{date}, {minutes} {}", self.text("unit.short.minute"));
        MenuItem { value, hint, ..MenuItem::entry(hit.title.as_str()) }
    }

    /// The screens from now are there again after it.
    pub(super) fn play_online(&mut self, hit: &Hit) -> Vec<Effect> {
        let (address, name) = (hit.address.clone(), hit.title.clone());
        let track = Track { address, name, length: hit.length, ..Track::default() };
        self.start_reel(vec![track], 0)
    }

    /// For a client; None while something else plays.
    pub fn play_from_library(&mut self, hit: &Hit) -> Option<Vec<Effect>> {
        (!self.is_playing() && !self.is_for_viewer()).then(|| self.play_online(hit))
    }

    /// The films that are loaded, and the stations that are recorded, with their numbers.
    pub fn loads(&self) -> Vec<(u32, String)> {
        let films = self.media.loading.iter().map(|one| (one.id, one.title.clone()));
        films.chain(self.media.taping.iter().map(|one| (one.id, one.name.clone()))).collect()
    }

    /// None if there is none with this number.
    pub fn end_load(&mut self, id: u32) -> Option<Vec<Effect>> {
        let Some(one) = self.media.loading.iter().find(|one| one.id == id) else {
            return Some(self.stop_station(id)).filter(|effects| !effects.is_empty());
        };
        Some(self.drop_load(one.channel, one.start))
    }

    // --- among the recordings ---

    pub(super) fn is_loading(&self, channel: ChannelId, entry: &Entry) -> bool {
        self.media.loading.iter().any(|one| (one.channel, one.start) == (channel, entry.start))
    }

    /// Looks for a programme, to have it among the recordings, or no longer wants it.
    pub(super) fn toggle_load(&mut self, channel: ChannelId, entry: Entry) -> Vec<Effect> {
        if !self.is_loading(channel, &entry) {
            return self.look_online(Aim::Keep(channel, entry));
        }
        self.drop_load(channel, entry.start)
    }

    fn drop_load(&mut self, channel: ChannelId, start: i64) -> Vec<Effect> {
        let mut effects = self.stop_load(channel, start);
        self.settle_missed(channel, start);
        self.timers_changed();
        effects.extend(self.say_shortly("online.stopped", ""));
        effects
    }

    /// The library may have what the tuner records from now on.
    pub(super) fn look_meanwhile(&self, channel: ChannelId, entry: Entry) -> Vec<Effect> {
        let is_tv = self.lists.channel(channel).is_some_and(|channel| !channel.is_radio());
        let is_wanted = is_tv && self.settings.get(table::RECORDING_LIBRARY) && !entry.title.is_empty();
        if !is_wanted || self.is_loading(channel, &entry) {
            return Vec::new();
        }
        let wanted = self.wanted_online(channel, &entry);
        vec![Effect::LookBeside(channel, Box::new(entry), wanted)]
    }

    pub(super) fn stop_load(&mut self, channel: ChannelId, start: i64) -> Vec<Effect> {
        let Some(at) = self.media.loading.iter().position(|one| (one.channel, one.start) == (channel, start)) else {
            return Vec::new();
        };
        vec![Effect::StopLoad(self.media.loading.remove(at).id)]
    }

    pub(super) fn keep_online(&mut self, channel: ChannelId, entry: &Entry, hit: &Hit, is_sure: bool) -> Vec<Effect> {
        let mut effects = self.load_online(channel, entry, hit, is_sure);
        effects.extend(self.say_shortly("online.loading", ""));
        effects
    }

    /// What the guide says goes with it only if it is `is_sure` that this is the programme.
    pub fn load_online(&mut self, channel: ChannelId, entry: &Entry, hit: &Hit, is_sure: bool) -> Vec<Effect> {
        if self.is_loading(channel, entry) {
            return Vec::new();
        }
        let mut programme = match self.programmes.event(entry).filter(|_| is_sure) {
            Some(event) => self.programme_of(entry, &event),
            None => Programme { title: hit.title.clone(), description: hit.about.clone(), ..Programme::default() },
        };
        let target = self.recorded_target(channel, entry.start);
        let directory = target.filter(|target| !target.dir.is_empty()).map(|target| target.dir.clone().into());
        if let Some(target) = target.filter(|target| target.title_given) {
            programme.title.clone_from(&target.title);
        }
        // a part of it is worth nothing beside what the tuner has
        let only_whole = target.is_some() || self.is_missed(channel, entry.start);
        self.media.loads += 1;
        let (id, title) = (self.media.loads, programme.title.clone());
        self.media.loading.push(Loading { id, channel, start: entry.start, title });
        self.timers_changed();
        let channel_name = self.lists.channel(channel).map_or(String::new(), |c| c.display_name().to_owned());
        let (address, length) = (hit.address.clone(), hit.length);
        vec![
            Effect::Load(
                id,
                Box::new(Fetch { address, channel, channel_name, programme, length, directory, only_whole }),
            ),
            Effect::Draw,
        ]
    }

    pub fn loaded(&mut self, news: News) -> Vec<Effect> {
        let (id, done) = match news {
            News::Done(id, done) => (id, done),
            News::Heard(id, done) => return self.station_recorded(id, done),
            News::Found(channel, entry, Found { sure: Some(hit), is_certain: true, .. })
                if self.recorded_target(channel, entry.start).is_some() || self.is_missed(channel, entry.start) =>
            {
                return self.load_online(channel, &entry, &hit, true);
            }
            News::Found(..) => return Vec::new(),
        };
        let Some(at) = self.media.loading.iter().position(|one| one.id == id) else { return Vec::new() };
        let Loading { channel, start, title, .. } = self.media.loading.remove(at);
        let is_whole = done.as_ref().is_ok_and(|done| done.is_whole);
        let mut effects = Vec::new();
        if is_whole && self.settings.get(table::RECORDING_LIBRARY) {
            effects = self.drop_recordings(channel, start);
        }
        let is_missed = self.is_missed(channel, start);
        if is_whole {
            self.settle_missed(channel, start);
        }
        self.timers_changed();
        match done {
            // the tuner has it, or it is looked for again
            Err(e) if is_missed || self.recorded_target(channel, start).is_some() => eprintln!("[load] {title}: {e}"),
            done => effects.extend(self.tell_of_load(&title, done)),
        }
        effects
    }

    fn tell_of_load(&mut self, title: &str, done: Result<Fetched, String>) -> Vec<Effect> {
        let text = match done {
            Ok(done) if done.is_whole => {
                let is_free = self.layers.is_empty() && self.film.is_none() && !self.is_away();
                if is_free && self.settings.get(table::RECORDING_STARTSTOP_MSG) {
                    return self.say_shortly("online.loaded", title);
                }
                return if self.is_bare() { Vec::new() } else { vec![Effect::Draw] };
            }
            Ok(_) => format!("{}\n{title}", self.text("online.short")),
            Err(why) => format!("{}\n{title}\n{why}", self.text("recording.failed")),
        };
        self.tell(&text)
    }
}
