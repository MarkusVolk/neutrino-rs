//! What is on, for displays beside the TV set.

use super::live::time_of_day;
use super::reception::Reception;
use super::setup::{Does, Line, Takes};
use super::*;
use nn_dvb::psi::{Audio, AudioCodec};
use nn_ui::MenuItem;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Panel {
    #[default]
    Channel,
    Film,
    Music,
    /// Something else has the screen.
    Other,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Logo {
    #[default]
    None,
    Channel(String, ChannelId),
    /// Of a media library, by its name; true while it plays.
    Library(String, bool),
    /// One of the program itself.
    Icon(&'static str),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct On {
    pub standby: bool,
    pub panel: Panel,
    pub radio: bool,
    pub service: String,
    /// 0 if it is no channel.
    pub number: u32,
    pub logo: Logo,
    pub title: String,
    pub next: String,
    pub about: String,
    pub description: String,
    /// In percent.
    pub progress: u8,
    /// Passed and all, passed, left, all; each on a line.
    pub duration: String,
    /// Of a film.
    pub place: Option<Duration>,
    pub start: String,
    pub end: String,
    /// What is chosen in the menu that is open.
    pub menu: Option<String>,
    pub volume: u8,
    pub muted: bool,
    pub recordings: usize,
    pub shifted: bool,
    /// Something is to be recorded or switched to.
    pub timers: bool,
    pub teletext: bool,
    pub radio_text: bool,
    pub dolby: &'static str,
    pub tuner: usize,
    pub size: Option<(i32, i32)>,
    pub is_wide: bool,
    pub signal: Option<[u8; 2]>,
    /// Hour and minute.
    pub time: (u8, u8),
    pub time_is_right: bool,
}

impl On {
    /// How far it is, by the clock and in the words of `count`.
    fn at(&mut self, now: i64, place: Duration, length: Duration, count: impl Fn(Duration) -> String) {
        self.start = time_of_day(now - place.as_secs() as i64);
        if length.is_zero() {
            return;
        }
        let left = length.saturating_sub(place);
        self.end = time_of_day(now + left.as_secs() as i64);
        self.progress = (place.as_millis() * 100 / length.as_millis()).min(100) as u8;
        let (passed, left, all) = (count(place), count(left), count(length));
        self.duration = format!("{passed}/{all}\n{passed}\n{left}\n{all}");
    }
}

fn minutes(time: Duration) -> String {
    (time.as_secs() / 60).to_string()
}

impl State {
    pub fn on(&self, reception: &Reception) -> On {
        let now = self.moment.now;
        let mut on = On {
            standby: self.is_in_standby(),
            radio: self.is_radio(),
            volume: self.volume,
            muted: self.muted,
            recordings: self.schedule.as_ref().map_or(0, |schedule| schedule.recorded_now().len())
                + self.media.taping.len(),
            timers: self.next_timer().is_some(),
            radio_text: self.has_radio_text(),
            size: reception.size,
            is_wide: reception.is_wide,
            signal: reception.signal,
            tuner: self.tuner().map_or(0, |tuner| tuner.number as usize + 1),
            menu: self.locked_line().or_else(|| self.menu_line()),
            dolby: "no",
            time_is_right: self.moment.right,
            ..On::default()
        };
        let time = nn_hal::local_time(now);
        on.time = (time.hour as u8, time.minute as u8);
        if let Some(playing) = &self.playing {
            on.teletext = playing.pmt.teletext.is_some();
            let is_dolby = |track: &Audio| matches!(track.codec, AudioCodec::Ac3 | AudioCodec::Eac3);
            let tracks = &playing.pmt.audio;
            if tracks.iter().any(|track| is_dolby(track) && playing.audio == Some(track.pid)) {
                on.dolby = "yes";
            } else if tracks.iter().any(is_dolby) {
                on.dolby = "available";
            }
        }
        if on.standby {
            on.service = "STANDBY".into();
        } else if let Some(name) = self.away_name() {
            (on.panel, on.service) = (Panel::Other, name.to_owned());
        } else if self.has_page() && self.say_page(&mut on) {
        } else if let Some(film) = &self.film {
            self.say_film(film, &mut on);
        } else if self.jukebox_plays() {
            self.say_music(&mut on);
        } else {
            self.say_channel(&mut on);
        }
        on
    }

    fn say_page(&self, on: &mut On) -> bool {
        let Some((name, video)) = self.page_video() else { return false };
        on.panel = Panel::Other;
        on.service = name;
        on.logo = Logo::Library(on.service.clone(), video.is_some());
        if let Some((title, at, length, paused)) = video {
            on.panel = Panel::Film;
            title.clone_into(&mut on.title);
            on.at(self.moment.now, at, length, minutes);
            if paused {
                on.logo = Logo::Icon("pause");
            }
        }
        true
    }

    fn say_film(&self, film: &player::Showing, on: &mut On) {
        let (title, at, length, stands) = film.about();
        let info = film.info();
        on.panel = Panel::Film;
        on.place = Some(at);
        on.title = title.to_owned();
        on.about.clone_from(&info.subtitle);
        on.description.clone_from(&info.description);
        on.shifted = film.tape().is_some();
        on.logo = match (stands, &on.shifted) {
            (true, _) => Logo::Icon("pause"),
            (false, true) => Logo::Channel(info.channel_name.clone(), ChannelId(info.channel)),
            _ => Logo::Icon("play"),
        };
        let name = if on.shifted { "recordingmenu.timeshift" } else { "movieplayer.head" };
        on.service = if info.channel_name.is_empty() || on.shifted {
            self.text(name).to_owned()
        } else {
            info.channel_name.clone()
        };
        on.at(self.moment.now, at, length, minutes);
    }

    fn say_music(&self, on: &mut On) {
        let Some(title) = self.title_playing() else { return };
        on.panel = Panel::Music;
        on.service = if title.station.is_empty() { self.text("audioplayer.name").to_owned() } else { title.station };
        on.title = title.name;
        on.about = title.album;
        on.description = title.genre;
        on.logo = Logo::Icon(if title.stands { "pause" } else { "play" });
        on.at(self.moment.now, title.place, title.length, jukebox::clock);
    }

    fn say_channel(&self, on: &mut On) {
        let Some(channel) = self.current().and_then(|id| self.lists.channel(id)) else { return };
        on.service = channel.display_name().to_owned();
        on.number = channel.number;
        on.logo = Logo::Channel(channel.name.clone(), channel.id);
        if !self.moment.right {
            return;
        }
        let programmes = self.programmes.now_next(channel.id, self.moment.now);
        if let Some(entry) = programmes.current {
            let passed = Duration::from_secs((self.moment.now - entry.start).max(0) as u64);
            on.at(self.moment.now, passed, Duration::from_secs(entry.duration.into()), minutes);
            (on.start, on.end) = (time_of_day(entry.start), time_of_day(entry.end()));
            if let Some(event) = self.programmes.event(&entry) {
                (on.about, on.description) = self.programmes.texts(&event);
            }
            on.title = entry.title;
        } else if channel.url.is_some() {
            on.title = self.web_description(channel.id).unwrap_or_default().to_owned();
        }
        if let Some(entry) = programmes.next {
            on.next = entry.title;
        }
    }

    /// None while no window is open. What only the viewer may read stays out of it.
    fn menu_line(&self) -> Option<String> {
        if self.is_in_standby() || self.has_page() || self.is_away() {
            return None;
        }
        let top = self.layers.last().map(|layer| &layer.content);
        if self.over.is_empty() && matches!(top, None | Some(Content::Info(_) | Content::Player(_))) {
            return None;
        }
        if self.is_for_viewer() {
            return Some(String::new());
        }
        if let Some(screen) = top.and_then(setup::menu_of) {
            let item = screen.selected().and_then(|at| screen.items().get(at));
            return Some(item.map_or_else(|| screen.title().to_owned(), |item| item.name.clone()));
        }
        let list = match top {
            Some(Content::Channels) => Some(&self.list),
            Some(
                Content::Shelves { screen, .. }
                | Content::Music(screen)
                | Content::Pictures(screen)
                | Content::Reel(screen),
            ) => Some(&**screen),
            _ => None,
        };
        if let Some(row) = list.and_then(|list| list.rows().get(list.selected())) {
            return Some(row.name.clone());
        }
        let (_, first) = self.window_key();
        Some(first.split_once(": ").map_or(first.as_str(), |(_, name)| name).to_owned())
    }

    // --- the page of the settings ---

    /// So many characters has the display in the front of the box.
    pub fn set_front(&mut self, chars: Option<usize>) {
        self.front = chars;
    }

    pub(super) fn has_displays(&self) -> bool {
        self.front.is_some() || crate::display::has_lcd4linux()
    }

    pub(super) fn display_lines(&self) -> Vec<Line> {
        let line = |setting: &'static nn_config::Setting, hint: &str| {
            let takes = match &setting.kind {
                nn_config::Kind::Choice { values, .. } => self.one_of(values),
                nn_config::Kind::Int { min, max, .. } => Takes::Number(*min, *max),
                _ => self.on_off(),
            };
            self.setting_line(setting, hint, takes)
        };
        let mut lines = Vec::new();
        if let Some(chars) = self.front {
            lines.push(line(table::LCD_INFO_LINE.info(), "menu.hint_vfd_infoline"));
            if chars > 4 {
                lines.push(line(table::LCD_SCROLL.info(), "menu.hint_vfd_scroll"));
                lines.push(line(table::MOVIEPLAYER_DISPLAY_PLAYTIME.info(), "menu.hint_movieplayer_display_playtime"));
                lines.push(line(table::LCD_NOTIFY_RCLOCK.info(), "menu.hint_vfd_notify_rclock"));
            }
        }
        let can = crate::display::has_lcd4linux();
        if !lines.is_empty() {
            let name = "LCD4Linux".to_owned();
            lines.push((MenuItem { name, ..MenuItem::separator() }, Does::Nothing));
        }
        let first = lines.len();
        lines.push(line(table::LCD4L_SUPPORT.info(), "menu.hint_lcd4l_support"));
        let kind = table::LCD4L_DISPLAY_TYPE.info();
        let kinds = [(0, "320x240 Pearl DPF"), (1, "800x480 Samsung SPF"), (2, "800x600 Samsung SPF")];
        let kinds = kinds.into_iter().chain([(3, "1024x600 Samsung SPF"), (5, "800x480 PNG"), (6, "800x600 PNG")]);
        let kinds = kinds.chain([(7, "1024x600 PNG")]).map(|(number, name)| (number, name.to_owned())).collect();
        lines.push(self.setting_line(kind, "menu.hint_lcd4l_display_type", Takes::One(kinds)));
        lines.push(line(table::LCD4L_SKIN.info(), "menu.hint_lcd4l_skin"));
        lines.push(line(table::LCD4L_SKIN_RADIO.info(), "menu.hint_lcd4l_skin_radio"));
        let most = crate::display::most_bright(self.settings.get(table::LCD4L_DISPLAY_TYPE));
        for (setting, hint) in [
            (table::LCD4L_BRIGHTNESS.info(), "menu.hint_lcd4l_brightness"),
            (table::LCD4L_BRIGHTNESS_STANDBY.info(), "menu.hint_lcd4l_brightness_standby"),
        ] {
            lines.push(self.setting_line(setting, hint, Takes::Number(1, most)));
        }
        let folder = MenuItem {
            value: self.settings.get(table::LCD4L_LOGODIR).clone(),
            ..self.named("lcd4l_logodir", "menu.hint_lcd4l_logodir")
        };
        let aim = browse::Aim::Folder(table::LCD4L_LOGODIR.info());
        lines.push((folder, Does::Do(Order::Browse(aim, self.settings.get(table::LCD4L_LOGODIR).into()))));
        lines.push(line(table::LCD4L_CONVERT.info(), "menu.hint_lcd4l_convert"));
        lines[first..].iter_mut().for_each(|(item, _)| item.disabled = !can);
        lines
    }
}
