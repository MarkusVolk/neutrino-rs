//! Timers and recordings for clients.

use super::{Remote, lock};
use crate::media::{Kind, Track};
use crate::online::Hit;
use crate::state::State;
use nn_config::table;
use nn_dvb::ChannelId;
use nn_epg::Entry;
use nn_record::{MovieInfo, library};
use nn_timer::{Change, NewTimer, NoRule, Rule, Target, Timer, Tracks};
use nn_web::tv::{Offer, Recordings, Timers};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

impl Timers for Remote {
    fn timers(&self) -> Vec<Timer> {
        self.ask(|host| host.state().timers()).unwrap_or_default()
    }

    fn conflicts(&self, start: i64, stop: i64, channel: ChannelId) -> Vec<Timer> {
        self.ask(move |host| host.state().timer_conflicts(start, stop, channel)).unwrap_or_default()
    }

    fn add_timer(&self, timer: NewTimer) -> Option<u32> {
        let added = self.act(move |state| match state.put_timer(timer, true) {
            Ok((id, effects)) => (Some(id), effects),
            Err(_) => (None, Vec::new()),
        });
        added.flatten()
    }

    fn record_now(&self, target: Target, stop: i64) -> Option<u32> {
        let started = self.act(move |state| match state.record_from_outside(target, stop) {
            Some((id, effects)) => (Some(id), effects),
            None => (None, Vec::new()),
        });
        started.flatten()
    }

    fn remove_timer(&self, id: u32) -> bool {
        let removed = self.act(move |state| {
            let effects = state.take_timer(id);
            (effects.is_some(), effects.unwrap_or_default())
        });
        removed.unwrap_or(false)
    }

    fn change_timer(&self, id: u32, change: Change, tracks: Option<Tracks>) -> bool {
        self.ask(move |host| host.state().change_timer(id, change, tracks)).unwrap_or(false)
    }

    fn margins(&self) -> (i64, i64) {
        self.ask(|host| host.state().margins()).unwrap_or_default()
    }

    fn series(&self) -> Vec<Rule> {
        self.ask(|host| host.state().series_rules().to_vec()).unwrap_or_default()
    }

    fn add_series(&self, title: &str, channel: ChannelId) -> Result<(Rule, usize), NoRule> {
        let title = title.to_owned();
        let id = self.act(move |state| (state.add_series(&title, channel), Vec::new())).ok_or(NoRule::Nothing)??;
        // a drive may take its time; one that is not there has nothing recorded
        let recorded = crate::films::recorded(self.record_dir()).unwrap_or_default();
        let looked = self.act(move |state| {
            let (added, effects) = state.look_for_episodes(Some(&recorded));
            let rule = state.series_rules().iter().find(|rule| rule.id == id).cloned();
            (rule.map(|rule| (rule, added)), effects)
        });
        looked.flatten().ok_or(NoRule::Nothing)
    }

    fn remove_series(&self, id: &str) -> bool {
        let id = id.to_owned();
        let gone = self.act(move |state| {
            let gone = state.end_series(&id);
            (gone, state.refresh())
        });
        gone.unwrap_or(false)
    }
}

impl Recordings for Remote {
    fn record_dir(&self) -> PathBuf {
        self.kept().record_dir.clone()
    }

    fn timeshift_dir(&self) -> PathBuf {
        self.kept().timeshift_dir.clone()
    }

    fn set_record_dir(&self, dir: &Path) -> bool {
        let Some(text) = dir.to_str().map(str::to_owned) else { return false };
        let kept = self.kept.clone();
        let changed = self.ask(move |host| {
            let old = host.settings().get(table::NETWORK_NFS_RECORDINGDIR);
            host.settings().set(table::NETWORK_NFS_RECORDINGDIR, text.clone());
            let saved = host.settings_changed();
            if saved {
                lock(&kept).record_dir = text.into();
            } else {
                host.settings().set(table::NETWORK_NFS_RECORDINGDIR, old);
                host.settings_changed();
            }
            saved
        });
        changed.unwrap_or(false)
    }

    fn is_recording(&self) -> bool {
        // who does not know must not take a drive away
        self.ask(|host| host.state().is_recording()).unwrap_or(true)
    }

    fn stop_timeshift(&self) {
        self.act(|state| ((), state.stop_shift()));
    }

    fn is_playing(&self) -> bool {
        self.ask(|host| host.state().is_playing()).unwrap_or(true)
    }

    fn play(&self, file: &Path, title: &str) -> bool {
        // a drive may take its time
        let mut info = MovieInfo::load(file).ok().flatten().unwrap_or_default();
        info.title = title.to_owned();
        let growing = library::is_busy(file, SystemTime::now());
        let file = file.to_owned();
        let played = self.act(move |state| {
            let effects = state.play_file(&file, info, growing);
            (effects.is_some(), effects.unwrap_or_default())
        });
        played.unwrap_or(false)
    }

    fn load(&self, channel: ChannelId, entry: &Entry, offer: &Offer, is_sure: bool) -> bool {
        let hit = Hit {
            title: offer.title.clone(),
            about: offer.about.clone(),
            address: offer.address.clone(),
            length: Duration::from_secs(offer.duration),
            ..Hit::default()
        };
        let entry = entry.clone();
        let load = move |state: &mut State| {
            let effects = state.load_online(channel, &entry, &hit, is_sure);
            (!effects.is_empty(), effects)
        };
        self.act(load).unwrap_or(false)
    }

    fn play_address(&self, address: &str, title: &str) -> bool {
        let track = Track { address: address.to_owned(), name: title.to_owned(), ..Track::default() };
        self.act(move |state| (true, state.play_track(Kind::Film, track))).unwrap_or(false)
    }

    fn fetch_cover(&self, file: &Path, is_running: bool) -> bool {
        let effect = crate::state::Effect::FetchCover(file.to_owned(), is_running);
        self.act(move |_| (true, vec![effect])).unwrap_or(false)
    }
}
