//! What the program does, without doing it: events go in, effects come out. The main loop carries them out.

use nn_dvb::psi::{AudioCodec, VideoCodec};
use nn_dvb::zap::Pids;
use nn_dvb::{ChannelId, Lists};
use nn_ui::{Action, ListScreen, Profile, Reply, Row, Screen, Skin};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Effect {
    /// Stop what is running and look for this channel.
    Zap(ChannelId),
    Play(nn_hal::Live),
    Volume(u8),
    Mute(bool),
    /// The list is to be drawn.
    Draw,
    /// Nothing covers the video any more.
    Clear,
}

pub struct State {
    lists: Arc<Lists>,
    channels: Vec<ChannelId>,
    current: usize,
    list: ListScreen,
    open: bool,
    volume: u8,
    muted: bool,
}

const VOLUME_STEP: u8 = 5;

impl State {
    pub fn new(
        lists: Arc<Lists>,
        first: Option<ChannelId>,
        skin: Rc<Skin>,
        profile: Rc<Profile>,
        size: (i32, i32),
    ) -> Self {
        // a favourite is in its provider's bouquet, too
        let mut seen = HashSet::new();
        let mut channels = Vec::new();
        for bouquet in &lists.tv {
            for channel in lists.channels_of(bouquet) {
                if channel.present && channel.url.is_none() && seen.insert(channel.id) {
                    channels.push(channel.id);
                }
            }
        }
        let current = first.and_then(|id| channels.iter().position(|c| *c == id)).unwrap_or(0);
        let mut list = ListScreen::new(skin, profile, size.0, size.1);
        list.set_title("All channels");
        list.set_commands("Zap", "Options", Vec::new());
        let mut state = Self { lists, channels, current, list, open: false, volume: 60, muted: false };
        state.list.set_rows((0..state.channels.len()).map(|i| state.row(i)).collect());
        state.list.select(current);
        state
    }

    fn row(&self, index: usize) -> Row {
        let channel = self.lists.channel(self.channels[index]);
        Row {
            number: channel.map_or(0, |c| c.number),
            name: channel.map_or(String::new(), |c| c.display_name().to_owned()),
            event: String::new(),
            progress: None,
            marked: index == self.current,
            dimmed: false,
        }
    }

    pub fn list(&mut self) -> &mut ListScreen {
        &mut self.list
    }

    pub fn current(&self) -> Option<ChannelId> {
        self.channels.get(self.current).copied()
    }

    pub fn set_clock(&mut self, clock: String) -> Vec<Effect> {
        self.list.set_clock(clock);
        if self.open { vec![Effect::Draw] } else { Vec::new() }
    }

    pub fn start(&self) -> Vec<Effect> {
        self.current().map(Effect::Zap).into_iter().chain([Effect::Volume(self.volume)]).collect()
    }

    pub fn act(&mut self, action: Action) -> Vec<Effect> {
        if self.open {
            match self.list.on_action(action.clone()) {
                Reply::Handled => return vec![Effect::Draw],
                Reply::Close => return self.close(),
                Reply::Chosen(index) => {
                    let mut effects = self.close();
                    effects.extend(self.zap_to(index));
                    return effects;
                }
                Reply::Options | Reply::Run(_) => return Vec::new(),
                Reply::Ignored => {}
            }
        }
        match action {
            Action::Confirm if !self.open => {
                self.open = true;
                self.list.select(self.current);
                self.list.invalidate();
                vec![Effect::Draw]
            }
            Action::Up | Action::ChannelUp if !self.open => self.step(1),
            Action::Down | Action::ChannelDown if !self.open => self.step(-1),
            Action::VolumeUp => self.set_volume(self.volume.saturating_add(VOLUME_STEP).min(100)),
            Action::VolumeDown => self.set_volume(self.volume.saturating_sub(VOLUME_STEP)),
            Action::Mute => {
                self.muted = !self.muted;
                vec![Effect::Mute(self.muted)]
            }
            _ => Vec::new(),
        }
    }

    fn close(&mut self) -> Vec<Effect> {
        self.open = false;
        vec![Effect::Clear]
    }

    fn set_volume(&mut self, volume: u8) -> Vec<Effect> {
        self.volume = volume;
        let unmute = std::mem::take(&mut self.muted).then_some(Effect::Mute(false));
        unmute.into_iter().chain([Effect::Volume(volume)]).collect()
    }

    fn step(&mut self, by: isize) -> Vec<Effect> {
        if self.channels.is_empty() {
            return Vec::new();
        }
        self.zap_to((self.current as isize + by).rem_euclid(self.channels.len() as isize) as usize)
    }

    fn zap_to(&mut self, index: usize) -> Vec<Effect> {
        if index == self.current || index >= self.channels.len() {
            return Vec::new();
        }
        let old = std::mem::replace(&mut self.current, index);
        for i in [old, index] {
            let row = self.row(i);
            self.list.set_row(i, row);
        }
        vec![Effect::Zap(self.channels[index])]
    }

    /// The tuner has found the channel.
    pub fn found(&self, frontend: i32, pids: &Pids) -> Vec<Effect> {
        let video = pids.video.map(|(pid, codec)| {
            let codec = match codec {
                VideoCodec::Mpeg2 => nn_hal::VideoCodec::Mpeg2,
                VideoCodec::H264 => nn_hal::VideoCodec::H264,
                VideoCodec::Hevc => nn_hal::VideoCodec::Hevc,
            };
            (pid, codec)
        });
        let audio = pids.audio.iter().filter(|a| !a.description).chain(&pids.audio).find_map(|a| {
            let codec = match a.codec {
                AudioCodec::Mpeg => nn_hal::AudioCodec::Mpeg,
                AudioCodec::Aac => nn_hal::AudioCodec::Aac,
                AudioCodec::AacLatm => nn_hal::AudioCodec::AacLatm,
                AudioCodec::Ac3 => nn_hal::AudioCodec::Ac3,
                AudioCodec::Eac3 => nn_hal::AudioCodec::Eac3,
                AudioCodec::Dts => nn_hal::AudioCodec::Dts,
                AudioCodec::Lpcm => return None,
            };
            Some((a.pid, codec))
        });
        // no PCR of its own: the video carries the clock
        let pcr = if pids.pcr == 0x1fff { video.map_or(0, |(pid, _)| pid) } else { pids.pcr };
        vec![Effect::Play(nn_hal::Live { frontend, pcr, video, audio })]
    }
}

#[cfg(test)]
mod tests;
