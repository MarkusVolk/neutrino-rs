//! What stands on the picture by itself: how loud it is, that it is mute, and the time.

use super::live::time_of_day;
use super::quick::Order;
use super::{Effect, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_dvb::psi::AudioCodec;
use nn_ui::Action;
use nn_ui::{Canvas, ClockMark, Marks, MenuItem, Rect, VolumeMark, VolumePlace};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

/// With no time set, a key takes the volume away.
const LONG: Duration = Duration::from_secs(24 * 3600);
/// How long the arrows change the volume after the last one.
const ARROWS: Duration = Duration::from_secs(5);
/// From one loudness of a track to the next, in percent.
const FINER: usize = 5;

#[derive(Default)]
pub(super) struct Standing {
    /// The viewer has just changed the volume.
    pub(super) volume_until: Option<Instant>,
    /// So long the arrows are for the volume, for a remote control without keys for it.
    arrows_until: Option<Instant>,
    /// As drawn last, and where.
    drawn: Marks,
    places: Vec<Rect>,
}

impl State {
    /// The keys for the volume go to the TV set.
    pub(super) fn tv_has_volume(&self) -> bool {
        self.settings.get(table::HDMI_CEC_MODE) != 0 && self.settings.get(table::HDMI_CEC_VOLUME) != 0
    }

    pub(super) fn show_volume(&mut self) {
        let time = u64::try_from(self.settings.get(table::TIMING_VOLUMEBAR)).ok().filter(|time| *time > 0);
        self.standing.volume_until = Some(Instant::now() + time.map_or(LONG, Duration::from_secs));
    }

    pub(super) fn volume_by_arrows(&mut self) -> Vec<Effect> {
        self.standing.arrows_until = Some(Instant::now() + ARROWS);
        if !self.tv_has_volume() {
            self.show_volume();
        }
        vec![Effect::Draw]
    }

    /// OK turns the sound off and on; any other key ends it and does its own work.
    pub(super) fn act_on_volume(&mut self, action: &Action) -> Option<Vec<Effect>> {
        self.standing.arrows_until.take().filter(|until| Instant::now() < *until)?;
        let meant = match action {
            Action::Up | Action::Right => Action::VolumeUp,
            Action::Down | Action::Left => Action::VolumeDown,
            Action::Confirm => Action::Mute,
            _ => return None,
        };
        let effects = self.act_on_sound(meant);
        self.standing.arrows_until = Some(Instant::now() + ARROWS);
        Some(effects)
    }

    /// Whether there was one.
    pub(super) fn hide_volume(&mut self) -> bool {
        self.standing.volume_until.take().is_some()
    }

    /// The volume goes, or the clock moves on.
    pub(super) fn marks_until(&self) -> Option<Instant> {
        let next_second = self.marks().clock.filter(|_| self.settings.get(table::INFO_CLOCK_SECONDS)).map(|_| {
            let over = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().subsec_millis();
            Instant::now() + Duration::from_millis(u64::from(1000 - over))
        });
        self.standing.volume_until.into_iter().chain(next_second).min()
    }

    pub(super) fn end_marks(&mut self, now: Instant) {
        self.standing.volume_until.take_if(|until| *until <= now);
    }

    fn marks(&self) -> Marks {
        if self.has_page() || self.is_away() || self.is_in_standby() {
            return Marks::default();
        }
        let set = |setting: nn_config::Bool| self.settings.get(setting);
        let volume = self.standing.volume_until.map(|_| VolumeMark {
            percent: self.volume,
            place: VolumePlace::from_number(self.settings.get(table::VOLUME_POS)),
            height: self.settings.get(table::VOLUME_SIZE) as i32,
            digits: set(table::VOLUME_DIGITS),
        });
        let is_bare = self.layers.is_empty() && self.over.is_empty();
        let clock = (is_bare && self.moment.right && set(table::MODE_CLOCK)).then(|| {
            let seconds = set(table::INFO_CLOCK_SECONDS);
            let seconds = if seconds { format!(":{:02}", self.moment.now.rem_euclid(60)) } else { String::new() };
            ClockMark {
                text: time_of_day(self.moment.now) + &seconds,
                height: self.settings.get(table::INFO_CLOCK_FONT_SIZE) as i32,
                boxed: set(table::INFO_CLOCK_BACKGROUND),
            }
        });
        let muted = self.muted || self.volume == 0 && set(table::SHOW_MUTE_ICON);
        Marks { volume, muted, clock }
    }

    /// They are others than those on the screen.
    pub fn has_new_marks(&self) -> bool {
        self.marks() != self.standing.drawn
    }

    /// There are or were some, so that a screen below cannot draw only what changed on it.
    pub(super) fn is_marked(&self) -> bool {
        !self.standing.drawn.is_empty() || !self.marks().is_empty()
    }

    /// Where they are, if they are as they were drawn last.
    pub(super) fn places_of_marks(&self) -> Option<&[Rect]> {
        (self.marks() == self.standing.drawn).then_some(&self.standing.places)
    }

    /// `is_empty`: nothing else is on the screen, and what was drawn before is still there.
    pub(super) fn draw_marks(&mut self, canvas: &mut Canvas, is_empty: bool) {
        let marks = self.marks();
        if is_empty {
            if marks == self.standing.drawn {
                return;
            }
            for place in &self.standing.places {
                canvas.fill(*place, 0);
            }
        }
        // clear of the title of a window
        let below = if self.layers.is_empty() { 0 } else { self.size.1 / 12 };
        self.standing.places = marks.draw(canvas, &self.skin, below);
        self.standing.drawn = marks;
    }

    // --- a picture of the screen ---

    /// Named after what is on. While a recording is played it may become its cover.
    pub(super) fn take_screenshot(&mut self) -> Vec<Effect> {
        let film = self.film.as_ref();
        let recording = film.and_then(|film| film.path()).filter(|_| self.settings.get(table::SCREENSHOT_COVER));
        if let Some(path) = recording {
            return vec![Effect::Screenshot(path.with_extension("jpg"), true, 1)];
        }
        let title = match film {
            Some(film) => film.about().0.to_owned(),
            None => {
                let info = self.info();
                let title = info.current.map(|programme| programme.title);
                [info.name, title.unwrap_or_default()].join("_")
            }
        };
        let title = nn_record::names::safe(&title);
        let title = &title[..title.floor_char_boundary(180)];
        let count = if self.is_bare() { self.settings.get(table::SCREENSHOT_COUNT) } else { 1 };
        let path = PathBuf::from(self.settings.get(table::SCREENSHOT_DIR)).join(title);
        vec![Effect::Screenshot(path, false, count)]
    }

    // --- how loud a track is made ---

    /// The track that is on, and whether it is AC3.
    fn track_on(&self) -> Option<(ChannelId, u16, bool)> {
        if let Some((channel, pid, codec)) = self.film_track() {
            return Some((channel, pid, codec.contains("ac3")));
        }
        let playing = self.playing.as_ref()?;
        let track = playing.pmt.audio.iter().find(|track| Some(track.pid) == playing.audio)?;
        Some((playing.channel, track.pid, matches!(track.codec, AudioCodec::Ac3 | AudioCodec::Eac3)))
    }

    /// In percent, so that all channels sound alike.
    fn track_loudness(&self) -> Option<u8> {
        let (channel, pid, is_ac3) = self.track_on()?;
        let setting = if is_ac3 { table::AUDIO_VOLUME_PERCENT_AC3 } else { table::AUDIO_VOLUME_PERCENT_PCM };
        let usual = || self.settings.get(setting).clamp(0, 100) as u8;
        Some(self.voices.loudness.get(channel, pid).unwrap_or_else(usual))
    }

    /// What the player is to be set to.
    pub fn loudness(&self) -> u8 {
        let percent = u32::from(self.track_loudness().unwrap_or(100));
        (u32::from(self.volume) * percent / 100) as u8
    }

    pub(super) fn loudness_entry(&self) -> Option<(MenuItem, Option<Order>)> {
        let percent = self.track_loudness()?;
        let item = MenuItem { value: format!("{percent} %"), ..MenuItem::entry(self.text("audiomenu.volume_adjust")) };
        Some((item, Some(Order::Loudness)))
    }

    pub(super) fn show_loudness(&mut self) -> Vec<Effect> {
        let Some(own) = self.track_loudness() else { return Vec::new() };
        let entry = |percent: u8| (MenuItem::entry(format!("{percent} %")), Some(Order::MakeLoud(percent)));
        let entries = (0..=100).rev().step_by(FINER).map(entry).collect();
        let title = self.text("audiomenu.volume_adjust").to_owned();
        self.show_choice(&title, entries, usize::from(100 - own.min(100)) / FINER)
    }

    pub(super) fn make_loud(&mut self, percent: u8) -> Vec<Effect> {
        let mut effects = self.pop();
        if let Some((channel, pid, _)) = self.track_on() {
            self.voices.loudness.set(channel, pid, percent);
            self.voices.is_louder = true;
            effects.push(Effect::Volume(self.volume));
        }
        // the list of the tracks says how loud it is now
        effects.extend(self.pop());
        effects.extend(if self.film_track().is_some() { self.show_film_sounds() } else { self.show_sounds() });
        effects
    }

    pub(super) fn forget_loudness(&mut self) -> Vec<Effect> {
        self.voices.loudness.clear();
        self.voices.is_louder = true;
        let mut effects = vec![Effect::Volume(self.volume)];
        effects.extend(self.tell_of("sound.loudness_forgotten"));
        effects
    }
}
