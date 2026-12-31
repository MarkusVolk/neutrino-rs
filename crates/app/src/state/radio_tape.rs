//! Stations of the internet as music files.

use super::media::Taping;
use super::{Effect, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_record::radio::{Job, directory};
use std::path::Path;
use std::time::Duration;

impl State {
    /// The number of its recording.
    pub(super) fn taping(&self, address: &str) -> Option<u32> {
        self.media.taping.iter().find(|one| one.address == address).map(|one| one.id)
    }

    /// Where the sound of a web channel comes from. None if it is no radio, or if only its script knows.
    fn station_address(&self, channel: ChannelId) -> Option<&str> {
        let channel = self.lists.channel(channel).filter(|channel| channel.is_radio())?;
        let has_script = self.lists.web.get(&channel.id).is_some_and(|web| !web.script.is_empty());
        channel.url.as_deref().filter(|_| !has_script)
    }

    pub(super) fn taped(&self, channel: ChannelId) -> Option<u32> {
        self.taping(self.station_address(channel)?)
    }

    pub(super) fn record_web(&mut self, channel: ChannelId) -> Vec<Effect> {
        let Some(address) = self.station_address(channel).map(str::to_owned) else {
            return self.tell_of("recording.no_web");
        };
        let name = self.lists.channel(channel).map_or("", |channel| channel.display_name()).to_owned();
        self.turn_tape(address, name)
    }

    /// The one at this place of the list.
    pub(super) fn record_station(&mut self, at: usize) -> Vec<Effect> {
        let Some(track) = self.titles().get(at) else { return Vec::new() };
        let (address, name) = (track.address.clone(), track.name.clone());
        self.turn_tape(address, name)
    }

    fn turn_tape(&mut self, address: String, name: String) -> Vec<Effect> {
        if let Some(id) = self.taping(&address) {
            return self.stop_station(id);
        }
        self.media.loads += 1;
        let id = self.media.loads;
        let job = Job {
            address: address.clone(),
            station: name.clone(),
            directory: directory(Path::new(&self.settings.get(table::NETWORK_NFS_AUDIOPLAYERDIR))),
            unfinished: self.text("radio.unfinished").to_owned(),
            longest: Duration::from_hours(self.settings.get(table::RECORD_HOURS).unsigned_abs()),
        };
        self.media.taping.push(Taping { id, address, name: name.clone() });
        let mut effects = vec![Effect::RecordRadio(id, Box::new(job))];
        effects.extend(self.tapes_changed());
        effects.extend(self.say_shortly("radio.recording", &name));
        effects
    }

    /// The news of its end follows.
    pub(super) fn stop_station(&self, id: u32) -> Vec<Effect> {
        self.media.taping.iter().filter(|one| one.id == id).map(|one| Effect::StopLoad(one.id)).collect()
    }

    pub(super) fn station_recorded(&mut self, id: u32, done: Result<usize, String>) -> Vec<Effect> {
        let Some(at) = self.media.taping.iter().position(|one| one.id == id) else { return Vec::new() };
        let name = self.media.taping.remove(at).name;
        let mut effects = self.tapes_changed();
        match done {
            Ok(count) => {
                let files = self.text("radio.files").replace("%d", &count.to_string());
                let text = format!("{name}\n{files}");
                if !self.is_in_standby() && self.film.is_none() && !self.is_away() {
                    effects.extend(self.say_shortly("radio.recorded", &text));
                }
            }
            Err(why) => {
                let text = format!("{}\n{name}\n{why}", self.text("recording.failed"));
                effects.extend(self.tell(&text));
            }
        }
        effects
    }

    fn tapes_changed(&mut self) -> Vec<Effect> {
        self.fill_music();
        self.refresh()
    }
}
