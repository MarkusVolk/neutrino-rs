//! What the viewer sees and hears of the running channel: infobar, guide and sound.

use super::{Answer, Content, Effect, State};
use nn_config::{Settings, table};
use nn_dvb::memory::{AudioMap, Kept, Volumes};
use nn_dvb::psi::{Audio, AudioCodec, Pmt, Subtitle, VideoCodec};
use nn_dvb::tracks::{self, Languages, Wishes};
use nn_dvb::watch::{Change, change};
use nn_dvb::{ChannelId, TunerId, zap};
use nn_epg::read::Notice;
use nn_epg::{Entry, Event, NowNext, Shared, Store, shared};
use nn_ui::{BarPlace, InfoBar, InfoData, InfoLook, LogoPlace, Programme, Screen};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

/// As the player calls it.
pub fn video_codec(codec: VideoCodec) -> nn_hal::VideoCodec {
    match codec {
        VideoCodec::Mpeg2 => nn_hal::VideoCodec::Mpeg2,
        VideoCodec::H264 => nn_hal::VideoCodec::H264,
        VideoCodec::Hevc => nn_hal::VideoCodec::Hevc,
    }
}

/// The guide as the screens ask it.
#[derive(Clone)]
pub struct Programmes {
    pub(crate) store: Shared,
    pub(crate) languages: nn_epg::Languages,
    /// Channels that show the guide of another one.
    pub(crate) maps: HashMap<ChannelId, ChannelId>,
}

impl Programmes {
    pub fn new(store: Shared, languages: nn_epg::Languages, maps: HashMap<ChannelId, ChannelId>) -> Self {
        Self { store, languages, maps }
    }

    fn mapped(&self, channel: ChannelId) -> ChannelId {
        self.maps.get(&channel).copied().unwrap_or(channel)
    }

    pub(super) fn now_next(&self, channel: ChannelId, now: i64) -> NowNext {
        self.store.read().now_next(self.mapped(channel), now, &self.languages)
    }

    /// All programmes by their start.
    pub(super) fn list(&self, channel: ChannelId) -> Vec<Entry> {
        self.store.read().list(self.mapped(channel), &self.languages)
    }

    /// Those of these channels that have the text, by their start.
    pub(super) fn search(&self, text: &str, field: nn_epg::Field, ids: &[ChannelId]) -> Vec<(ChannelId, Entry)> {
        let mut channels: HashMap<ChannelId, ChannelId> = HashMap::new();
        for id in ids {
            // several may share a guide; the first counts
            channels.entry(nn_epg::EventId::new(self.mapped(*id), 0).channel()).or_insert(*id);
        }
        let guides: Vec<ChannelId> = channels.keys().copied().collect();
        let found = self.store.read().search(&nn_epg::Search::new(text, field), Some(&guides), &self.languages);
        found.into_iter().filter_map(|entry| Some((*channels.get(&entry.id.channel())?, entry))).collect()
    }

    pub(super) fn event(&self, entry: &Entry) -> Option<Event> {
        self.store.read().event(entry.id)
    }

    /// The short and the long one.
    pub(super) fn texts(&self, event: &Event) -> (String, String) {
        (event.text(&self.languages), event.extended(&self.languages))
    }
}

impl Default for Programmes {
    fn default() -> Self {
        Self::new(shared(Store::default()), nn_epg::Languages::default(), HashMap::new())
    }
}

/// What Left and Right do while nothing is shown, as numbered in the settings.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sides {
    Zap,
    /// Show other channels in the infobar.
    #[default]
    Look,
    Volume,
    Info,
}

/// What the viewer has set about the screens of live TV. A time of None is for ever.
#[derive(Clone, Copy, Debug, Default)]
pub struct Viewing {
    /// How long the infobar stays. Without a time it does not come by itself.
    pub stays: Option<Duration>,
    /// The same for radio.
    pub radio_stays: Option<Duration>,
    pub bar: InfoLook,
    /// Shown when another programme begins.
    pub at_change: bool,
    /// With the name of the satellite or provider.
    pub source: bool,
    /// The same for the bar of a film.
    pub bar_time: Option<Duration>,
    pub list_time: Option<Duration>,
    pub guide_time: Option<Duration>,
    pub menu_time: Option<Duration>,
    pub wall_time: Option<Duration>,
    /// How long a note from outside stays.
    pub message_time: Option<Duration>,
    /// The same for what needs no answer.
    pub hint_time: Option<Duration>,
    /// How long to wait for another digit.
    pub number_time: Duration,
    /// A text beside the list of programmes.
    pub about: bool,
    pub sides: Sides,
}

impl Viewing {
    pub fn new(settings: &Settings) -> Self {
        let time = |seconds: i64| u64::try_from(seconds).ok().filter(|s| *s != 0).map(Duration::from_secs);
        Self {
            stays: time(settings.get(table::TIMING_INFOBAR_TV)),
            radio_stays: time(settings.get(table::TIMING_INFOBAR_RADIO)),
            bar: InfoLook {
                bar: BarPlace::from_number(settings.get(table::INFOBAR_PROGRESSBAR) as i32),
                logo: LogoPlace::from_number(settings.get(table::INFOBAR_SHOW_CHANNELLOGO)),
                systems: settings.get(table::INFOBAR_CASYSTEM_DISPLAY) < 2,
                framed: settings.get(table::INFOBAR_CASYSTEM_FRAME),
            },
            at_change: settings.get(table::INFOBAR_SHOW),
            source: settings.get(table::INFOBAR_SAT_DISPLAY),
            bar_time: time(settings.get(table::TIMING_INFOBAR_MEDIA_VIDEO)),
            list_time: time(settings.get(table::TIMING_CHANLIST)),
            guide_time: time(settings.get(table::TIMING_EPG)),
            menu_time: time(settings.get(table::TIMING_MENU)),
            wall_time: time(settings.get(table::TIMING_FILEBROWSER)),
            message_time: time(settings.get(table::TIMING_STATIC_MESSAGES)),
            hint_time: time(settings.get(table::TIMING_POPUP_MESSAGES)),
            number_time: time(settings.get(table::TIMING_NUMERICZAP)).unwrap_or_default(),
            about: settings.get(table::EVENTLIST_ADDITIONAL),
            sides: match settings.get(table::MODE_LEFT_RIGHT_KEY_TV) {
                0 => Sides::Zap,
                2 => Sides::Volume,
                3 => Sides::Info,
                _ => Sides::Look,
            },
        }
    }
}

/// Which sound the viewer wants.
pub struct Voices {
    pub(super) wishes: Wishes,
    pub(super) languages: Languages,
    pub(super) kept: AudioMap,
    pub(super) changed: bool,
    /// Of single tracks.
    pub(super) loudness: Volumes,
    pub(super) is_louder: bool,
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
        let loudness = Volumes::load(zapit).unwrap_or_else(|e| {
            eprintln!("[sound] {e}");
            Volumes::default()
        });
        Self { wishes: Wishes::new(settings), languages, kept, changed: false, loudness, is_louder: false }
    }

    /// Writes what the viewer has chosen.
    pub fn save(&mut self, zapit: &Path) -> nn_dvb::Result<()> {
        if std::mem::take(&mut self.is_louder) {
            self.loudness.save(zapit)?;
        }
        if std::mem::take(&mut self.changed) { self.kept.save(zapit) } else { Ok(()) }
    }

    /// What is known of the channel, with the sound that is on now where nothing is.
    pub(super) fn kept_or(&self, channel: ChannelId, audio: u16, volume: u8) -> Kept {
        let new = || Kept { audio, volume: volume.into(), ..Kept::default() };
        self.kept.get(channel).copied().unwrap_or_else(new)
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
    pub(super) channel: ChannelId,
    pub(super) tuner: TunerId,
    pub(super) pmt: Pmt,
    pub(super) audio: Option<u16>,
    pub(super) subtitle: Option<Subtitle>,
    /// The viewer has said which subtitles, or none.
    pub(super) chosen: bool,
}

/// The time as the program knows it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moment {
    /// Seconds since 1970.
    pub now: i64,
    /// Not so as long as nobody has set the clock.
    pub right: bool,
}

pub(super) fn time_of_day(at: i64) -> String {
    let time = nn_hal::local_time(at);
    format!("{:02}:{:02}", time.hour, time.minute)
}

/// How much of a programme is over, in thousandths.
pub(super) fn progress(entry: &Entry, now: i64) -> u16 {
    let passed = (now - entry.start).clamp(0, entry.duration.into());
    (passed * 1000).checked_div(entry.duration.into()).unwrap_or(0) as u16
}

impl State {
    pub fn set_programmes(&mut self, programmes: Programmes) {
        self.programmes = programmes;
    }

    /// Whether what is on top has the time in its head.
    pub fn shows_clock(&self) -> bool {
        let top = self.layers.last().map(|layer| &layer.content);
        self.moment.right
            && self.over.is_empty()
            && matches!(
                top,
                Some(
                    Content::Channels
                        | Content::Shelves { .. }
                        | Content::Info(_)
                        | Content::Events(_)
                        | Content::Timeline(_)
                        | Content::About(_)
                        | Content::Films(_)
                        | Content::FilmWall(_)
                        | Content::FilmAbout(_)
                        | Content::Assistant(_)
                        | Content::Facts(_)
                        | Content::Scanning(_)
                        | Content::Busy(..)
                        | Content::Code(_)
                        | Content::Games(_)
                        | Content::Disk(_)
                        | Content::Music(_)
                        | Content::Pictures(_)
                        | Content::Reel(_)
                )
            )
    }

    /// The colon of the clock is there every other second.
    fn blink(&mut self) -> Option<Effect> {
        let off = self.shows_clock() && self.moment.now % 2 != 0;
        if self.skin.colon_off.replace(off) == off || !self.shows_clock() {
            return None;
        }
        if let Some(Content::Info(bar)) = self.layers.last_mut().map(|layer| &mut layer.content) {
            bar.invalidate();
        }
        Some(Effect::Draw)
    }

    /// The time goes on. Only the colon of the clock changes on the screen before the next minute.
    pub fn tick(&mut self, moment: Moment) -> Vec<Effect> {
        let minute = |m: Moment| (m.now.div_euclid(60), m.right);
        let changed = minute(self.moment) != minute(moment);
        self.moment = moment;
        if self.is_away() {
            // whoever plays is there
            self.stay_awake();
        }
        let mut effects = self.run_timers();
        effects.extend(self.run_wizard());
        effects.extend(self.run_power());
        effects.extend(self.follow_ads());
        effects.extend(self.look_for_new_games());
        effects.extend(self.look_for_update(moment));
        if changed {
            self.list.set_clock(self.clock());
            if self.is_editing() {
                self.renew_editor();
                effects.push(Effect::Draw);
            }
            effects.extend(self.guide_shown());
            effects.extend(self.programme_changed());
        }
        let blinks = self.blink();
        if !effects.contains(&Effect::Draw) {
            effects.extend(blinks);
        }
        effects
    }

    /// Empty while it is not known.
    pub(super) fn clock(&self) -> String {
        if self.moment.right { time_of_day(self.moment.now) } else { String::new() }
    }

    pub fn guide_changed(&mut self, notice: Option<Notice>) -> Vec<Effect> {
        let current = self.current();
        match notice {
            Some(Notice::NoGuide(channel)) if Some(channel) == current => self.silent = true,
            Some(Notice::NowNext(channel)) if Some(channel) == current => self.silent = false,
            Some(Notice::Complete(_)) => self.guide_read(),
            _ => {}
        }
        self.guide_shown()
    }

    /// Brings what is on the screen up to date.
    pub(super) fn guide_shown(&mut self) -> Vec<Effect> {
        let (data, clock) = (self.info(), self.clock());
        match self.layers.last_mut().map(|l| &mut l.content) {
            Some(Content::Channels) => {
                self.fill_rows();
                vec![Effect::Draw]
            }
            Some(
                Content::Events(_)
                | Content::Timeline(_)
                | Content::About(_)
                | Content::Films(_)
                | Content::FilmWall(_)
                | Content::FilmAbout(_)
                | Content::Assistant(_)
                | Content::Facts(_)
                | Content::Scanning(_)
                | Content::Busy(..)
                | Content::Games(_)
                | Content::Disk(_)
                | Content::Music(_)
                | Content::Pictures(_)
                | Content::Reel(_),
            ) => {
                self.refresh_guide_screens();
                vec![Effect::Draw]
            }
            Some(Content::Shelves { screen, .. }) => {
                screen.set_clock(clock);
                vec![Effect::Draw]
            }
            Some(Content::Info(bar)) => bar.set(data).then_some(Effect::Draw).into_iter().collect(),
            _ => Vec::new(),
        }
    }

    /// What is on, for the rows that can be seen.
    pub(super) fn fill_rows(&mut self) {
        for index in self.list.shown() {
            let Some(row) = self.listed(index).map(|at| self.row(at)) else { break };
            self.list.set_row(index, row);
        }
        self.fill_marked();
    }

    pub(super) fn on_air(&self, channel: ChannelId) -> (String, Option<u16>) {
        let current = self.programmes.now_next(channel, self.moment.now).current;
        current.filter(|_| self.moment.right).map_or((String::new(), None), |entry| {
            let done = progress(&entry, self.moment.now);
            (entry.title, Some(done))
        })
    }

    // --- the infobar ---

    pub(super) fn info(&self) -> InfoData {
        let other = self.pick.is_some();
        let channel = self.looked_at().and_then(|at| self.lists.channel(self.channels[at]));
        let Some(channel) = channel else {
            let number = self.picked_number().unwrap_or_default();
            return InfoData { number, other, clock: self.clock(), ..InfoData::default() };
        };
        let source = self.lists.sources.get(&channel.position).filter(|_| self.viewing.source);
        let mut data = InfoData {
            number: self.picked_number().unwrap_or_else(|| channel.number.to_string()),
            other,
            name: channel.display_name().to_owned(),
            source: source.cloned().unwrap_or_default(),
            clock: self.clock(),
            logo: self.logos.of(channel),
            ..InfoData::default()
        };
        if !other {
            self.say_reception(&mut data);
        }
        if let Some(trouble) = self.trouble.as_ref().filter(|_| !other) {
            data.message.clone_from(trouble);
            return data;
        }
        if !self.moment.right {
            data.message = self.text("infoviewer.waittime").to_owned();
            return data;
        }
        let NowNext { current, next, any, .. } =
            self.picked_programmes(channel.id, self.programmes.now_next(channel.id, self.moment.now));
        let now = self.moment.now;
        data.progress = current.as_ref().map(|entry| progress(entry, now));
        let missing = match (any, self.silent || other) {
            (true, _) => "infoviewer.nocurrent",
            (false, true) => "infoviewer.noepg",
            (false, false) => "infoviewer.epgwait",
        };
        if current.is_none() {
            let web = channel.url.is_some().then(|| self.web_description(channel.id).unwrap_or_default());
            data.message = web.unwrap_or_else(|| self.text(missing)).to_owned();
        }
        if let Some(entry) = current.as_ref().filter(|_| self.settings.get(table::CHANNELLIST_SHOW_EVENTLOGO)) {
            data.logo = self.logos.of_programme(&entry.title).or(data.logo);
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
        if self.is_in_standby() {
            return Vec::new();
        }
        self.close_at = self.pick_time().or(self.info_time()).map(|time| Instant::now() + time);
        let data = self.info();
        if let Some(Content::Info(bar)) = self.layers.last_mut().map(|l| &mut l.content) {
            return bar.set(data).then_some(Effect::Draw).into_iter().collect();
        }
        let bar = InfoBar::new(self.skin.clone(), self.size, self.viewing.bar, data);
        self.push(Content::Info(Box::new(bar)))
    }

    fn info_time(&self) -> Option<Duration> {
        if self.is_radio() { self.viewing.radio_stays } else { self.viewing.stays }
    }

    /// The same where nobody asked for it.
    pub(super) fn offer_info(&mut self) -> Vec<Effect> {
        let shown = self.info_shown();
        if shown || self.layers.is_empty() && self.info_time().is_some() { self.show_info() } else { Vec::new() }
    }

    pub(super) fn info_shown(&self) -> bool {
        matches!(self.layers.last().map(|l| &l.content), Some(Content::Info(_)))
    }

    /// How long the topmost screen stays without a key; the infobar has a time of its own.
    fn time_of_top(&self) -> Option<Duration> {
        if self.has_wizard() {
            return None;
        }
        match &self.layers.last()?.content {
            Content::Channels | Content::Shelves { .. } => self.viewing.list_time,
            Content::Events(_) | Content::Timeline(_) | Content::About(_) => self.viewing.guide_time,
            Content::Choice { .. } | Content::Page { .. } | Content::Form { .. } => self.viewing.menu_time,
            Content::Facts(told) if told.kind == super::about::Kind::Box => self.viewing.menu_time,
            Content::Films(_) | Content::FilmWall(_) | Content::Games(_) => self.viewing.wall_time,
            Content::Disk(_) if !self.jukebox_plays() => self.viewing.wall_time,
            Content::Message { time, .. } => *time,
            Content::Code(_) => Some(Duration::from_secs(300)),
            Content::Terminal(screen) => self.time_of_terminal(screen),
            _ => None,
        }
    }

    /// The viewer is there, so the time starts anew.
    pub(super) fn stay(&mut self) {
        if !self.info_shown() && !self.bar_shown() {
            self.close_at = self.time_of_top().map(|time| Instant::now() + time);
        }
    }

    /// When to call `timeout`.
    pub fn deadline(&self) -> Option<Instant> {
        [
            self.closing(),
            self.flash(),
            self.jump_at(),
            self.over_until(),
            self.marks_until(),
            self.power_deadline(),
            self.page_until(),
            self.ask_again_at(),
            self.stream_due(),
            self.slide_due(),
            self.cast_due(),
            self.shift.wake_at(),
            self.saver_due(),
            self.deck_due(),
            self.glow_due(),
            self.ads_due(),
            self.ad_file_due(),
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// When letters on the screen change by themselves.
    fn flash(&self) -> Option<Instant> {
        match &self.layers.last()?.content {
            Content::Teletext(reader) => reader.flash(),
            _ => None,
        }
    }

    pub(super) fn closing(&self) -> Option<Instant> {
        self.close_at.filter(|_| self.info_shown() || self.bar_shown() || self.time_of_top().is_some())
    }

    pub fn timeout(&mut self, now: Instant) -> Vec<Effect> {
        self.end_marks(now);
        if self.ads_due().is_some_and(|at| at <= now) {
            return self.ad_time_over();
        }
        if let Some(effects) = self.end_over(now) {
            return effects;
        }
        if self.page_until().is_some_and(|at| at <= now) {
            return self.keep_page(now);
        }
        if self.stream_due().is_some_and(|at| at <= now) {
            return self.reopen_stream();
        }
        if self.slide_due().is_some_and(|at| at <= now) {
            return self.next_slide();
        }
        if self.cast_due().is_some_and(|at| at <= now) {
            return self.end_cast();
        }
        if self.saver_due().is_some_and(|at| at <= now) {
            return self.run_saver(now);
        }
        if self.deck_due().is_some_and(|at| at <= now) {
            self.turn_deck(now);
            return vec![Effect::Draw];
        }
        if self.glow_due().is_some_and(|at| at <= now) {
            self.go_on_glowing(now);
            return vec![Effect::Draw];
        }
        if self.shift.wake_at().is_some_and(|at| at <= now) {
            return self.shift_due();
        }
        if self.flash().is_some_and(|at| at <= now) {
            return vec![Effect::Draw];
        }
        if self.jump_at().is_some_and(|at| at <= now) {
            return self.finish_jump();
        }
        if self.closing().is_none_or(|end| end > now) {
            return self.ask_again(now).into_iter().collect();
        }
        if let Some(Content::Message { .. }) = self.layers.last().map(|layer| &layer.content) {
            return self.answer(Answer::Cancel, false);
        }
        if let Some(Content::Terminal(_)) = self.layers.last().map(|layer| &layer.content) {
            return self.abort();
        }
        let typed = self.picked_number().is_some();
        let effects = if typed { self.take_pick() } else { self.pop() };
        self.stay();
        effects
    }

    // --- picture and sound ---

    /// Nothing is on any more; the player of a web channel has to be told.
    #[must_use]
    pub(super) fn forget_playing(&mut self) -> Vec<Effect> {
        self.playing = None;
        self.shift.forget_held();
        self.forget_apps();
        self.trouble = None;
        self.silent = false;
        self.end_stream()
    }

    /// The tuner has found the channel.
    pub fn found(&mut self, channel: ChannelId, tuner: TunerId, pmt: Pmt) -> Vec<Effect> {
        let audio = self.voices.choose(channel, &pmt).map(|(pid, _)| pid);
        let before = self.playing.take();
        let (subtitle, chosen) = before.map_or((None, false), |before| (before.subtitle, before.chosen));
        let mut effects = self.play(Playing { channel, tuner, pmt, audio, subtitle, chosen });
        effects.extend(self.follow_texts());
        effects.extend(self.shift_zapped());
        effects
    }

    fn play(&mut self, playing: Playing) -> Vec<Effect> {
        let video = playing.pmt.video.map(|(pid, codec)| (pid, video_codec(codec)));
        let track = playing.pmt.audio.iter().find(|track| Some(track.pid) == playing.audio);
        let audio = track.and_then(|track| Some((track.pid, codec(track.codec)?)));
        let live = nn_hal::Live { frontend: playing.tuner.number as i32, pcr: zap::clock(&playing.pmt), video, audio };
        self.playing = Some(playing);
        self.shift.forget_held();
        vec![Effect::Play(live)]
    }

    /// Its language, without the codec.
    pub(super) fn track_name(&self, track: &Audio) -> String {
        let mut name = self.voices.languages.name(&track.language).to_owned();
        if name.is_empty() {
            name = format!("PID {}", track.pid);
        }
        if track.description {
            name = format!("{name} ({})", self.text("audiomenu.ad"));
        }
        name
    }

    /// The tracks that can be heard, with their names.
    pub(super) fn sounds(&self) -> Vec<(u16, String)> {
        let tracks = self.playing.iter().flat_map(|playing| &playing.pmt.audio);
        let named = |track: &Audio| {
            codec(track.codec)?;
            let name = self.track_name(track);
            let kind = match track.codec {
                AudioCodec::Mpeg => "",
                AudioCodec::Aac => " (AAC)",
                AudioCodec::AacLatm => " (AACP)",
                AudioCodec::Ac3 => " (AC3)",
                AudioCodec::Eac3 => " (EAC3)",
                AudioCodec::Dts => " (DTS)",
                AudioCodec::Lpcm => " (LPCM)",
            };
            Some((track.pid, name + kind))
        };
        tracks.filter_map(named).collect()
    }

    /// The track that is heard.
    pub(super) fn sound(&self) -> Option<u16> {
        self.playing.as_ref()?.audio
    }

    pub(super) fn choose_sound(&mut self, pid: u16) -> Vec<Effect> {
        let Some(mut playing) = self.playing.take_if(|playing| playing.audio != Some(pid)) else { return Vec::new() };
        playing.audio = Some(pid);
        let kept = self.voices.kept_or(playing.channel, pid, self.volume);
        self.voices.changed |= self.voices.kept.set(playing.channel, Kept { audio: pid, ..kept });
        self.play(playing)
    }

    pub fn voices(&mut self) -> &mut Voices {
        &mut self.voices
    }

    /// The channel has other tracks than before.
    pub fn tables_changed(&mut self, pmt: Pmt) -> Vec<Effect> {
        let Some(playing) = &mut self.playing else { return Vec::new() };
        match change(playing.pmt.video, playing.audio, &pmt) {
            Change::Inform => {
                playing.pmt = pmt;
                self.follow_texts()
            }
            Change::Restart => {
                let (channel, tuner) = (playing.channel, playing.tuner);
                self.found(channel, tuner, pmt)
            }
        }
    }

    /// The channel is there, but nothing of it can be seen.
    pub fn no_picture(&mut self) -> Vec<Effect> {
        let is_radio = self.current().is_some_and(|id| self.lists.channel(id).is_some_and(|c| c.is_radio()));
        if is_radio || self.film.is_some() || self.is_away() {
            return Vec::new();
        }
        // it would only keep what cannot be played
        let mut effects = self.end_shift();
        if self.settings.get(table::SCRAMBLED_MESSAGE) {
            let screen = self.dialog(self.text("messagebox.info"), self.text("scrambled_channel"), Vec::new(), 0);
            effects.extend(self.note(screen, Duration::from_secs(5)));
        }
        effects
    }

    pub fn not_found(&mut self) -> Vec<Effect> {
        self.shift_not_zapped();
        self.trouble = Some(self.text("infoviewer.notavailable").to_owned());
        if !self.has_page() && (self.layers.is_empty() || self.info_shown()) { self.show_info() } else { Vec::new() }
    }
}
