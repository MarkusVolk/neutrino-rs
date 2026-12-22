//! Timers and recordings for clients.

use super::{Remote, lock};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_record::{MovieInfo, library};
use nn_timer::{Change, NewTimer, NoRule, Rule, Target, Timer, Tracks};
use nn_web::tv::{Recordings, Timers};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

    // --- the program does not run the rules yet ---

    fn series(&self) -> Vec<Rule> {
        Vec::new()
    }

    fn add_series(&self, _: &str, _: ChannelId) -> Result<(Rule, usize), NoRule> {
        Err(NoRule::Nothing)
    }

    fn remove_series(&self, _: &str) -> bool {
        false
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

    /// There is no timeshift yet.
    fn stop_timeshift(&self) {}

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

    fn fetch_cover(&self, _: &Path, _: bool) -> bool {
        false
    }
}
