//! What the viewer sees and hears of the running channel: infobar, guide and sound.

use super::{Content, Effect, State};
use nn_config::{Settings, table};
use nn_dvb::memory::AudioMap;
use nn_dvb::psi::{Audio, AudioCodec, Pmt, VideoCodec};
use nn_dvb::tracks::{self, Languages, Wishes};
use nn_dvb::watch::{Change, change};
use nn_dvb::{ChannelId, TunerId, zap};
use nn_epg::read::Notice;
use nn_epg::{Entry, NowNext, Shared, Store, shared};
use nn_ui::{BarPlace, InfoBar, InfoData, Programme};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// The guide as the screens ask it.
pub struct Programmes {
    store: Shared,
    languages: nn_epg::Languages,
    /// Channels that show the guide of another one.
    maps: HashMap<ChannelId, ChannelId>,
}

impl Programmes {
    pub fn new(store: Shared, languages: nn_epg::Languages, maps: HashMap<ChannelId, ChannelId>) -> Self {
        Self { store, languages, maps }
    }

    fn now_next(&self, channel: ChannelId, now: i64) -> NowNext {
        let channel = self.maps.get(&channel).copied().unwrap_or(channel);
        self.store.read().now_next(channel, now, &self.languages)
    }
}

impl Default for Programmes {
    fn default() -> Self {
        Self::new(shared(Store::default()), nn_epg::Languages::default(), HashMap::new())
    }
}

/// What the viewer has set about the infobar.
#[derive(Clone, Copy, Debug, Default)]
pub struct BarSettings {
    /// How long it stays; None if it does not come by itself, and then it stays until a key.
    pub stays: Option<Duration>,
    pub place: BarPlace,
    /// With the name of the satellite or provider.
    pub source: bool,
}

impl BarSettings {
    pub fn new(settings: &Settings) -> Self {
        let seconds = u64::try_from(settings.get(table::TIMING_INFOBAR_TV)).unwrap_or(0);
        Self {
            stays: (seconds != 0).then(|| Duration::from_secs(seconds)),
            place: BarPlace::from_number(settings.get(table::INFOBAR_PROGRESSBAR) as i32),
            source: settings.get(table::INFOBAR_SAT_DISPLAY),
        }
    }
}

/// Which sound the viewer wants.
pub struct Voices {
    wishes: Wishes,
    languages: Languages,
    kept: AudioMap,
}

impl Voices {
    /// `data` is the DATADIR, `zapit` the ZAPITDIR.
    pub fn load(settings: &Settings, data: &Path, zapit: &Path) -> Self {
        let file = data.join("iso-codes/iso-639.tab");
        let languages = Languages::load(&file).unwrap_or_else(|e| {
            eprintln!("[sound] {}: {e}", file.display());
            Languages::default()
        });
        let kept = AudioMap::load(zapit).unwrap_or_else(|e| {
            eprintln!("[sound] {e}");
            AudioMap::default()
        });
        Self { wishes: Wishes::new(settings), languages, kept }
    }

    fn choose(&self, channel: ChannelId, pmt: &Pmt) -> Option<(u16, nn_hal::AudioCodec)> {
        let playable: Vec<Audio> = pmt.audio.iter().filter(|track| codec(track.codec).is_some()).cloned().collect();
        let track = &playable[tracks::audio(&playable, &self.wishes, &self.languages, self.kept.get(channel))?];
        codec(track.codec).map(|codec| (track.pid, codec))
    }
}

/// None for what the player does not know.
fn codec(codec: AudioCodec) -> Option<nn_hal::AudioCodec> {
    Some(match codec {
        AudioCodec::Mpeg => nn_hal::AudioCodec::Mpeg,
        AudioCodec::Aac => nn_hal::AudioCodec::Aac,
        AudioCodec::AacLatm => nn_hal::AudioCodec::AacLatm,
        AudioCodec::Ac3 => nn_hal::AudioCodec::Ac3,
        AudioCodec::Eac3 => nn_hal::AudioCodec::Eac3,
        AudioCodec::Dts => nn_hal::AudioCodec::Dts,
        AudioCodec::Lpcm => return None,
    })
}

/// The channel whose picture is on.
pub(super) struct Playing {
    channel: ChannelId,
    tuner: TunerId,
    pmt: Pmt,
    audio: Option<u16>,
}

/// The time as the program knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// Seconds since 1970.
    pub now: i64,
    /// Not so as long as nobody has set the clock.
    pub right: bool,
}

fn time_of_day(at: i64) -> String {
    let time = nn_hal::local_time(at);
    format!("{:02}:{:02}", time.hour, time.minute)
}

/// How much of a programme is over, in thousandths.
fn progress(entry: &Entry, now: i64) -> u16 {
    let passed = (now - entry.start).clamp(0, entry.duration.into());
    (passed * 1000).checked_div(entry.duration.into()).unwrap_or(0) as u16
}

impl State {
    pub fn set_programmes(&mut self, programmes: Programmes) {
        self.programmes = programmes;
    }

    /// The time goes on. Nothing changes on the screen before the next minute.
    pub fn tick(&mut self, moment: Moment) -> Vec<Effect> {
        let minute = |m: Moment| (m.now.div_euclid(60), m.right);
        let changed = minute(self.moment) != minute(moment);
        self.moment = moment;
        if !changed {
            return Vec::new();
        }
        self.list.set_clock(self.clock());
        self.guide_shown()
    }

    /// Empty while it is not known.
    fn clock(&self) -> String {
        if self.moment.right { time_of_day(self.moment.now) } else { String::new() }
    }

    pub fn guide_changed(&mut self, notice: Option<Notice>) -> Vec<Effect> {
        let current = self.current();
        match notice {
            Some(Notice::NoGuide(channel)) if Some(channel) == current => self.silent = true,
            Some(Notice::NowNext(channel)) if Some(channel) == current => self.silent = false,
            _ => {}
        }
        self.guide_shown()
    }

    /// Brings what is on the screen up to date.
    fn guide_shown(&mut self) -> Vec<Effect> {
        let data = self.info();
        match self.layers.last_mut().map(|l| &mut l.content) {
            Some(Content::Channels) => {
                self.fill_rows();
                vec![Effect::Draw]
            }
            Some(Content::Info(bar)) => bar.set(data).then_some(Effect::Draw).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// What is on, for the rows that can be seen.
    pub(super) fn fill_rows(&mut self) {
        for index in self.list.shown() {
            let row = self.row(index);
            self.list.set_row(index, row);
        }
    }

    pub(super) fn on_air(&self, channel: ChannelId) -> (String, Option<u16>) {
        let current = self.programmes.now_next(channel, self.moment.now).current;
        current.filter(|_| self.moment.right).map_or((String::new(), None), |entry| {
            let done = progress(&entry, self.moment.now);
            (entry.title, Some(done))
        })
    }

    // --- the infobar ---

    fn info(&self) -> InfoData {
        let Some(channel) = self.current().and_then(|id| self.lists.channel(id)) else { return InfoData::default() };
        let source = self.lists.sources.get(&channel.position).filter(|_| self.bar.source);
        let mut data = InfoData {
            number: channel.number.to_string(),
            name: channel.display_name().to_owned(),
            source: source.cloned().unwrap_or_default(),
            clock: self.clock(),
            ..InfoData::default()
        };
        if let Some(trouble) = &self.trouble {
            data.message.clone_from(trouble);
            return data;
        }
        if !self.moment.right {
            data.message = self.text("infoviewer.waittime").to_owned();
            return data;
        }
        let NowNext { current, next, any, .. } = self.programmes.now_next(channel.id, self.moment.now);
        let now = self.moment.now;
        data.progress = current.as_ref().map(|entry| progress(entry, now));
        let missing = match (any, self.silent) {
            (true, _) => "infoviewer.nocurrent",
            (false, true) => "infoviewer.noepg",
            (false, false) => "infoviewer.epgwait",
        };
        if current.is_none() {
            data.message = self.text(missing).to_owned();
        }
        data.current = current.map(|entry| self.programme(&entry, self.remaining(&entry)));
        data.next = next.map(|entry| {
            let length = format!("{} {}", entry.duration / 60, self.text("unit.short.minute"));
            self.programme(&entry, length)
        });
        data
    }

    fn programme(&self, entry: &Entry, time: String) -> Programme {
        Programme { start: time_of_day(entry.start), title: entry.title.clone(), time }
    }

    /// Minutes since the start and to the end, or how far it is over its end.
    fn remaining(&self, entry: &Entry) -> String {
        let unit = self.text("unit.short.minute");
        let (now, length) = (self.moment.now, i64::from(entry.duration / 60));
        if now < entry.start {
            return format!("{} {} {unit}", self.text("word.in"), (entry.start - now + 30) / 60);
        }
        let passed = (now - entry.start + 30) / 60;
        match length - passed {
            left @ 0.. => format!("{passed} / {left} {unit}"),
            over => format!("{length} +{} {unit}", -over),
        }
    }

    /// Shows the infobar, or what is new in it.
    pub(super) fn show_info(&mut self) -> Vec<Effect> {
        self.hide_at = self.bar.stays.map(|time| Instant::now() + time);
        let data = self.info();
        if let Some(Content::Info(bar)) = self.layers.last_mut().map(|l| &mut l.content) {
            return bar.set(data).then_some(Effect::Draw).into_iter().collect();
        }
        let bar = InfoBar::new(self.skin.clone(), self.size, self.bar.place, data);
        self.push(Content::Info(Box::new(bar)))
    }

    /// The same where nobody asked for it.
    pub(super) fn offer_info(&mut self) -> Vec<Effect> {
        let shown = self.info_shown();
        if shown || self.layers.is_empty() && self.bar.stays.is_some() { self.show_info() } else { Vec::new() }
    }

    pub(super) fn info_shown(&self) -> bool {
        matches!(self.layers.last().map(|l| &l.content), Some(Content::Info(_)))
    }

    /// When to call `timeout`.
    pub fn deadline(&self) -> Option<Instant> {
        self.hide_at.filter(|_| self.info_shown())
    }

    pub fn timeout(&mut self, now: Instant) -> Vec<Effect> {
        if self.deadline().is_some_and(|end| end <= now) { self.pop() } else { Vec::new() }
    }

    // --- picture and sound ---

    pub(super) fn forget_playing(&mut self) {
        self.playing = None;
        self.trouble = None;
        self.silent = false;
    }

    /// The tuner has found the channel.
    pub fn found(&mut self, channel: ChannelId, tuner: TunerId, pmt: Pmt) -> Vec<Effect> {
        let video = pmt.video.map(|(pid, codec)| {
            let codec = match codec {
                VideoCodec::Mpeg2 => nn_hal::VideoCodec::Mpeg2,
                VideoCodec::H264 => nn_hal::VideoCodec::H264,
                VideoCodec::Hevc => nn_hal::VideoCodec::Hevc,
            };
            (pid, codec)
        });
        let audio = self.voices.choose(channel, &pmt);
        let live = nn_hal::Live { frontend: tuner.number as i32, pcr: zap::clock(&pmt), video, audio };
        self.playing = Some(Playing { channel, tuner, pmt, audio: audio.map(|(pid, _)| pid) });
        vec![Effect::Play(live)]
    }

    /// The channel has other tracks than before.
    pub fn tables_changed(&mut self, pmt: Pmt) -> Vec<Effect> {
        let Some(playing) = &mut self.playing else { return Vec::new() };
        match change(playing.pmt.video, playing.audio, &pmt) {
            Change::Inform => {
                playing.pmt = pmt;
                Vec::new()
            }
            Change::Restart => {
                let (channel, tuner) = (playing.channel, playing.tuner);
                self.found(channel, tuner, pmt)
            }
        }
    }

    pub fn not_found(&mut self) -> Vec<Effect> {
        self.trouble = Some(self.text("infoviewer.notavailable").to_owned());
        if self.layers.is_empty() || self.info_shown() { self.show_info() } else { Vec::new() }
    }
}
