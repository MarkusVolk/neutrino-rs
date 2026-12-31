//! What programs in the network see and do, as far as it needs the state. Nothing here shows or answers what is for
//! the viewer only.

use super::live::time_of_day;
use super::player::clock;
use super::quick::Order;
use super::timers::NoTimer;
use super::{Content, Effect, State};
use crate::plugins::Found;
use nn_dvb::ChannelId;
use nn_dvb::psi::{Audio, AudioCodec, VideoCodec};
use nn_script::Button;
use nn_timer::{Change, NewTimer, Target, Timer, Tracks};
use nn_ui::{Action, Command, MenuItem, MenuItemKind};
use nn_web::tv::{App, Mode, Pids, Sound, Streams, Track};
use std::path::{Path, PathBuf};
use std::time::Duration;

pub const VIEWER_ONLY: &str =
    "a question for the viewer at the TV is open; remote clients can neither read nor answer it";
pub(super) const STANDBY: &str = "the box is in standby";
const BUSY: &str = "a plugin works; look with tv_screen until it asks something";

/// How many lines of a list are described, around the selected one.
const PAGE: usize = 20;

/// Keys an application knows by their numbers.
const OK: u16 = 352;
pub const BACK: u16 = 158;

type Done = Result<Vec<Effect>, String>;

/// What became of a zap.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Zapped {
    Waiting,
    Here,
    Failed,
    /// Another one followed.
    Overtaken,
}

/// Something with entries to choose from.
struct Entries {
    title: String,
    /// None for what is no entry, though it counts.
    lines: Vec<Option<String>>,
    selected: Option<usize>,
}

fn message(title: &str, text: &str, answers: &str) -> String {
    format!("Message: {title}\n{text}\nAnswers: {answers}\n")
}

fn name_of(button: Button) -> &'static str {
    match button {
        Button::Ok => "ok",
        Button::Yes => "yes",
        Button::No => "no",
        Button::Cancel => "cancel",
        Button::Back => "back",
    }
}

/// The place of what is meant: a number from 1, else a text, else the only text it is a part of.
pub fn find<'a>(names: impl Iterator<Item = Option<&'a str>>, what: &str, noun: &str) -> Result<usize, String> {
    let names: Vec<_> = names.collect();
    let none = || format!("no {noun} \"{what}\"");
    if what.is_empty() {
        return Err(format!("name the {noun} or give its number"));
    }
    if what.bytes().all(|b| b.is_ascii_digit()) {
        let at = what.parse::<usize>().ok().and_then(|number| number.checked_sub(1));
        return at.filter(|at| *at < names.len()).ok_or_else(|| format!("there are {} entries", names.len()));
    }
    let wanted = what.to_lowercase();
    let lower = |name: &Option<&str>| name.map(str::to_lowercase).unwrap_or_default();
    if let Some(at) = names.iter().position(|name| lower(name) == wanted) {
        return Ok(at);
    }
    let mut parts = names.iter().enumerate().filter(|(_, name)| lower(name).contains(&wanted));
    match (parts.next(), parts.next()) {
        (Some((at, _)), None) => Ok(at),
        (Some(_), Some(_)) => Err(format!("more than one {noun} contains \"{what}\"; give its number")),
        _ => Err(none()),
    }
}

fn keys(commands: &[Command]) -> String {
    let named = commands.iter().filter_map(|command| Some(format!("{}: {}", command.colour?.name(), command.label)));
    named.collect::<Vec<_>>().join(", ")
}

fn codec(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Mpeg => "mp2",
        AudioCodec::Aac => "aac",
        AudioCodec::AacLatm => "aacplus",
        AudioCodec::Ac3 => "ac3",
        AudioCodec::Eac3 => "eac3",
        AudioCodec::Dts => "dts",
        AudioCodec::Lpcm => "lpcm",
    }
}

impl State {
    /// What is on the screen is for the viewer: no program sees it or does anything to it.
    pub fn is_for_viewer(&self) -> bool {
        let deletes = |content: &Content| matches!(content, Content::Ask { order: Order::DeleteFilm(_), .. });
        self.has_question()
            || self.has_shell()
            || self.shows_code()
            || self.view().is_some_and(|view| view.for_viewer)
            || self.layers.iter().any(|layer| deletes(&layer.content))
    }

    /// The viewer has pressed a key.
    pub fn viewer_pressed(&mut self) {
        self.pressed += 1;
    }

    pub fn viewer_presses(&self) -> u64 {
        self.pressed
    }

    pub fn volume(&self) -> u8 {
        self.volume
    }

    pub fn is_muted(&self) -> bool {
        self.muted
    }

    pub fn set_volume(&mut self, percent: u8) -> Vec<Effect> {
        self.volume = percent.min(100);
        vec![Effect::Volume(self.volume)]
    }

    pub fn set_muted(&mut self, on: bool) -> Vec<Effect> {
        self.muted = on;
        vec![Effect::Mute(on)]
    }

    // --- what is on ---

    pub fn mode(&self) -> Mode {
        if self.is_in_standby() {
            Mode::Standby
        } else if self.is_playing() {
            Mode::Playback
        } else {
            match (self.current().is_some_and(|id| self.is_web(id)), self.is_radio()) {
                (false, false) => Mode::Tv,
                (false, true) => Mode::Radio,
                (true, false) => Mode::WebTv,
                (true, true) => Mode::WebRadio,
            }
        }
    }

    /// A film or a plugin has the screen.
    pub fn is_playing(&self) -> bool {
        self.film.is_some() || self.depth > 0 || self.is_elsewhere()
    }

    /// Whether a recording leaves a tuner for the channel.
    pub fn can_zap(&self, channel: ChannelId) -> bool {
        let Some(schedule) = self.schedule.as_ref().filter(|_| !self.is_web(channel)) else { return true };
        let mut channels = schedule.recorded_now();
        channels.push(channel);
        channels.len() == 1 || schedule.fit(&channels)
    }

    /// The number is for `zapped`; None if the channel cannot be watched.
    pub fn zap_from_outside(&mut self, channel: ChannelId) -> Option<(u64, Vec<Effect>)> {
        // the zap comes after the program
        let ahead = u64::from(self.is_elsewhere());
        let at = self.place_of(channel)?;
        let effects = self.zap_to(at);
        self.stay();
        Some((self.zaps + ahead, effects))
    }

    pub fn zapped(&self, number: u64) -> Zapped {
        if self.zaps + 1 == number && self.is_elsewhere() {
            // until the program has ended
            Zapped::Waiting
        } else if self.failed_zap == number {
            Zapped::Failed
        } else if self.zaps != number {
            Zapped::Overtaken
        } else if self.playing.is_some()
            || self.stream.as_ref().is_some_and(|on| on.is_open() || on.is_looked_for() && self.asks())
        {
            Zapped::Here
        } else if self.trouble.is_some() {
            Zapped::Failed
        } else {
            Zapped::Waiting
        }
    }

    pub fn streams(&self) -> Streams {
        let Some(playing) = &self.playing else { return Streams { video: "none", ..Streams::default() } };
        let video = match playing.pmt.video {
            None => "none",
            Some((_, VideoCodec::Mpeg2)) => "mpeg2",
            Some((_, VideoCodec::H264)) => "h264",
            Some((_, VideoCodec::Hevc)) => "hevc",
        };
        let sound = |track: &Audio| Sound {
            pid: track.pid,
            codec: codec(track.codec),
            description: self.track_name(track),
            selected: playing.audio == Some(track.pid),
            describes: track.description,
        };
        let app = |app: &nn_dvb::ait::App| App {
            app: app.application.into(),
            organisation: app.organisation,
            name: app.name.clone(),
            url: app.url.clone(),
            autostart: app.autostart,
        };
        Streams {
            video,
            video_pid: playing.pmt.video.map_or(0, |(pid, _)| pid),
            audio: playing.pmt.audio.iter().map(sound).collect(),
            known: true,
            apps: self.apps().map(|apps| apps.iter().map(app).collect()),
        }
    }

    pub fn pids(&self) -> Pids {
        let Some(playing) = &self.playing else { return Pids::default() };
        let track = |track: &Audio| Track {
            pid: track.pid,
            language: self.track_name(track),
            component: None,
            ac3: track.codec == AudioCodec::Ac3,
            aac: matches!(track.codec, AudioCodec::Aac | AudioCodec::AacLatm),
            eac3: track.codec == AudioCodec::Eac3,
        };
        Pids {
            video: playing.pmt.video.map_or(0, |(pid, _)| pid),
            audio: playing.pmt.audio.iter().map(track).collect(),
            teletext: playing.pmt.teletext.unwrap_or(0),
            pmt: 0,
            pcr: playing.pmt.pcr,
        }
    }

    /// For people: time, channel, what is on and what follows, volume.
    pub fn status(&self) -> String {
        let mut lines = Vec::new();
        let mut line = |key: &str, value: String| lines.push(format!("{}: {value}", self.text(key)));
        let now = self.moment.now;
        if self.moment.right {
            line("assistant.tool_time", format!("{} {}", self.day(now).trim(), day_and_time(now)));
        }
        line(
            "assistant.tool_mode",
            if self.is_in_standby() {
                self.text("mainmenu.standby").into()
            } else {
                let live = if self.is_radio() { "Radio" } else { "TV" };
                let held = if self.is_held() { ", held" } else { "" };
                self.film.as_ref().map_or(format!("{live}{held}"), |film| format!("Playback: {}", film.about().0))
            },
        );
        if let Some(channel) = self.current().and_then(|id| self.lists.channel(id)) {
            line("assistant.tool_channel", format!("{} {}", channel.number, channel.display_name()));
            let on = self.programmes.now_next(channel.id, now);
            if let Some(entry) = on.current.filter(|_| self.moment.right) {
                let (start, end) = (time_of_day(entry.start), time_of_day(entry.end()));
                line("assistant.tool_now", format!("{start} - {end}  {}", entry.title));
            }
            if let Some(entry) = on.next.filter(|_| self.moment.right) {
                line("assistant.tool_next", format!("{}  {}", time_of_day(entry.start), entry.title));
            }
        }
        if let Some(apps) = self.apps_line() {
            line("assistant.tool_hbbtv", apps);
        }
        let muted = if self.muted { format!(", {}", self.text("assistant.tool_muted")) } else { String::new() };
        line("assistant.tool_volume", format!("{}%{muted}", self.volume));
        lines.join("\n") + "\n"
    }

    // --- films and plugins ---

    /// Plays a file from its beginning; false while something else has the screen.
    pub fn play_file(&mut self, path: &Path, info: nn_record::MovieInfo, growing: bool) -> Option<Vec<Effect>> {
        if self.is_playing() || self.is_for_viewer() {
            return None;
        }
        Some(self.play_film(path.to_owned(), info, growing, Duration::ZERO))
    }

    /// What plays, if it is a file.
    pub fn film_path(&self) -> Option<PathBuf> {
        self.film.as_ref()?.path().cloned()
    }

    /// Those a client may start.
    pub fn open_plugins(&self) -> Vec<Found> {
        self.plugins.iter().filter(|p| !p.about.hide).cloned().collect()
    }

    /// By the name of its files.
    pub fn start_plugin(&mut self, stem: &str) -> Done {
        if self.is_in_standby() {
            return Err(STANDBY.into());
        }
        if self.is_for_viewer() {
            return Err(VIEWER_ONLY.into());
        }
        if self.is_playing() {
            return Err("the box is busy".into());
        }
        let found = self.plugin(stem).cloned().ok_or("no such plugin")?;
        let mut effects = self.drop_page("a plugin was started");
        // the menus that are open are not those it was started from
        while !self.layers.is_empty() {
            effects.extend(self.pop());
        }
        effects.push(Effect::StartPlugin(Box::new(found)));
        Ok(effects)
    }

    // --- timers and recordings ---

    pub fn timers(&mut self) -> Vec<Timer> {
        self.with_timers(|timers, world| {
            timers.look_up(world);
            timers.list().to_vec()
        })
        .unwrap_or_default()
    }

    pub fn timer_conflicts(&mut self, start: i64, stop: i64, channel: ChannelId) -> Vec<Timer> {
        let found = self.with_timers(|timers, world| {
            timers.conflicts(start, stop, Some(channel), world).into_iter().cloned().collect()
        });
        found.unwrap_or_default()
    }

    /// Whether it was taken. Without `force` one that cannot run beside the others is not.
    pub fn put_timer(&mut self, new: NewTimer, force: bool) -> Result<(u32, Vec<Effect>), NoTimer> {
        if !self.moment.right {
            return Err(NoTimer::NoClock);
        }
        if let nn_timer::Action::Record(target) = &new.action
            && !force
            && !self.timer_conflicts(new.alarm, new.stop, target.channel).is_empty()
        {
            return Err(NoTimer::Conflict);
        }
        let id = self.with_timers(|timers, world| timers.add(new, true, world).ok()).flatten();
        let id = id.ok_or(NoTimer::Conflict)?;
        self.timers_changed();
        Ok((id, self.redraw()))
    }

    pub fn take_timer(&mut self, id: u32) -> Option<Vec<Effect>> {
        self.schedule.as_ref()?.timer(id)?;
        let mut effects = self.delete_timer(id, true);
        // over the bare picture there is nothing to draw again
        effects.retain(|effect| *effect != Effect::Draw || !self.is_bare());
        Some(effects)
    }

    pub fn change_timer(&mut self, id: u32, change: Change, tracks: Option<Tracks>) -> bool {
        let changed = self.with_timers(|timers, world| {
            timers.change(id, change, world) && tracks.is_none_or(|tracks| timers.set_tracks(id, tracks))
        });
        changed.unwrap_or(false)
    }

    /// Records from now on. None without a clock.
    pub fn record_from_outside(&mut self, target: Target, stop: i64) -> Option<(u32, Vec<Effect>)> {
        let now = self.moment.right.then_some(self.moment.now)?;
        let new = target.clone();
        let id = self.with_timers(|timers, world| timers.add_running(new, now, stop, world))?;
        Some((id, self.start_recording(id, target)))
    }

    /// Starts or ends the recording of the channel that is on. False if there was nothing to do it with.
    pub fn record_current(&mut self, on: bool) -> (bool, Vec<Effect>) {
        let Some(channel) = self.current() else { return (false, Vec::new()) };
        if self.is_web(channel) {
            let taped = self.taped(channel);
            let effects = match taped {
                Some(id) if !on => self.stop_station(id),
                None if on => self.record_web(channel),
                _ => Vec::new(),
            };
            return (if on { self.taped(channel).is_some() } else { taped.is_some() }, effects);
        }
        let running: Vec<u32> = self.schedule.iter().flat_map(|schedule| schedule.recordings_of(channel)).collect();
        if on {
            let effects = if running.is_empty() { self.record_channel(true) } else { Vec::new() };
            return (self.recorded(channel), effects);
        }
        (!running.is_empty(), running.into_iter().flat_map(|id| self.end_recording(id)).collect())
    }

    // --- the screen ---

    pub(super) fn redraw(&self) -> Vec<Effect> {
        if self.is_bare() { Vec::new() } else { vec![Effect::Draw] }
    }

    /// Nothing is under way: the plugin, if there is one, waits for an answer, and a wall has its tiles.
    pub fn is_settled(&self) -> bool {
        if self.looks_for_first_games() {
            return false;
        }
        self.is_away() || self.depth == 0 || self.asked || self.is_listened_to() || self.has_page()
    }

    /// What tells one screen from another while keys are pressed: which window it is, not what is in it.
    pub fn window_key(&self) -> (usize, String) {
        let bars = |content: &Content| matches!(content, Content::Info(_) | Content::Player(_));
        let windows = self.layers.iter().filter(|layer| !bars(&layer.content)).count();
        let text = self.window_text().unwrap_or_default();
        (windows + self.over.len(), text.lines().next().unwrap_or_default().to_owned())
    }

    /// What tells one screen from another to who waits for a change. The clock does not count.
    pub fn screen_key(&self) -> String {
        let window = self.window_text();
        window.unwrap_or_else(|| format!("{} {} {:?}", self.zaps, self.depth, self.osd()))
    }

    /// The screen in words.
    pub fn screen_text(&self) -> String {
        if self.is_in_standby() {
            return format!("{STANDBY}\n");
        }
        if self.is_for_viewer() {
            return format!("{VIEWER_ONLY}\n");
        }
        if let Some(text) = self.window_text() {
            return text;
        }
        if let Some(film) = &self.film {
            let (title, at, length, stands) = film.about();
            let state = if stands { "Paused" } else { "Plays" };
            let of = if length.is_zero() { String::new() } else { format!(" of {}", clock(length)) };
            return format!(
                "A video plays, no menu is open; keys: ok pauses and plays on, left and right jump, further with each \
                 press, up shows the programme, down opens the audio tracks, stop.\n{state}: {title}, {}{of}\n",
                clock(at)
            );
        }
        let ended = self.page_ended().map(|why| format!("HbbTV ended: {why}.\n")).unwrap_or_default();
        let live = if self.is_radio() { "radio" } else { "TV" };
        let pip = self.pip().and_then(|id| self.lists.channel(id));
        let pip = pip.map(|channel| format!("Picture in picture: {}.\n", channel.display_name())).unwrap_or_default();
        let taped: String =
            self.media.taping.iter().map(|one| format!("Records the station: {}.\n", one.name)).collect();
        format!("No menu is open; live {live}.\n{}\n{pip}{taped}{ended}{}", self.osd(), self.status())
    }

    /// What is painted without a window to read.
    fn osd(&self) -> String {
        if let Some(over) = self.over.last() {
            return format!("The OSD shows a note: {}", over.screen.text());
        }
        if self.info_shown() { "The OSD shows the infobar.".into() } else { "The OSD is empty.".into() }
    }

    /// The topmost window in words, None if there is none.
    fn window_text(&self) -> Option<String> {
        if self.is_for_viewer() {
            return Some(format!("{VIEWER_ONLY}\n"));
        }
        if let Some(name) = self.away_name() {
            return Some(format!(
                "Window: {name}\n{name} runs on the whole display and has the remote control; recordings start in the \
                 background.\nKeys: exit ends it\n"
            ));
        }
        if let Some(page) = self.page_text() {
            return Some(page);
        }
        if let Some(over) = self.over.last().filter(|over| over.has_answer) {
            return Some(message(over.screen.title(), over.screen.text(), over.answers()));
        }
        if let Some(view) = self.view().filter(|_| !self.asked) {
            return Some(format!("Window: {}\n{}\n", view.title, view.text));
        }
        let content = &self.layers.last()?.content;
        let about = |details: &nn_ui::Details| {
            let parts = [&details.around.left, &details.around.right, &details.summary, &details.text];
            let lines: Vec<_> = parts.into_iter().filter(|part| !part.is_empty()).map(String::as_str).collect();
            format!("Window: {}\n{}\nAnswers: back\n", details.title, lines.join("\n"))
        };
        Some(match content {
            Content::Info(_) | Content::Player(_) => return None,
            Content::Choice { screen, .. }
            | Content::Menu { screen, .. }
            | Content::Page { screen, .. }
            | Content::Form { screen, .. } => menu_text(screen.title(), screen.items(), screen.selected()),
            Content::Channels
            | Content::Shelves { .. }
            | Content::Edit { .. }
            | Content::Events(_)
            | Content::Timeline(_)
            | Content::Films(_)
            | Content::FilmWall(_)
            | Content::Disk(_)
            | Content::Music(_)
            | Content::Pictures(_)
            | Content::Reel(_)
            | Content::Games(_) => self.list_text(content)?,
            Content::About(about_one) => {
                format!("{}Keys: left and right turn to other programmes\n", about(about_one.screen.details()))
            }
            Content::FilmAbout(screen) | Content::Assistant(screen) => about(screen.details()),
            Content::Facts(told) => format!("Window: {}\n{}\nAnswers: back\n", told.screen.title(), told.screen.text()),
            Content::Scanning(screen) | Content::Busy(_, screen) => {
                format!("Window: {}\n{}\nAnswers: back\n", screen.title(), screen.text())
            }
            Content::Photo(screen) => {
                let name = screen.path().map(|path| path.display().to_string()).unwrap_or_default();
                format!("Window: a picture on the whole screen\n{name}\nAnswers: back\n")
            }
            Content::Code(screen) => format!("Window: {}\nAnswers: back\n", screen.title()),
            Content::Teletext(_) => "Window: Teletext\nThe page can be seen with tv_screenshot; keys: 0 to 9 choose a \
                                     page, up and down turn pages.\nAnswers: back\n"
                .into(),
            Content::Terminal(screen) => {
                format!("Window: {}\n{}\nAnswers: back\n", screen.title(), screen.text())
            }
            Content::Input(screen)
            | Content::Search(screen)
            | Content::Line(screen)
            | Content::Value { screen, .. }
            | Content::Named { screen, .. }
            | Content::Write { screen, .. }
            | Content::Number { screen, .. } => {
                let text = if screen.is_masked() { "(hidden)".into() } else { screen.text() };
                format!("Text input: {}\nCurrent text: {text}\n", screen.title())
            }
            Content::Hint { screen, .. } => {
                format!("Window: {}\n{}\nA plugin works.\n", screen.title(), screen.text())
            }
            Content::Panel { screen, .. } => {
                format!("Window: {}\n{}\nA plugin works.\n", screen.title(), screen.text())
            }
            Content::Progress { screen, .. } => {
                format!("Window: {}\n{}\nA plugin works.\n", screen.title(), screen.text())
            }
            Content::Message { screen, .. }
            | Content::Ask { screen, .. }
            | Content::Discard(screen)
            | Content::Keep(_, screen)
            | Content::Notice(screen)
            | Content::Told(screen) => message(screen.title(), screen.text(), &answers(content).join(" ")),
        })
    }

    fn entries(&self, content: &Content) -> Option<Entries> {
        let lines = |rows: Vec<String>| rows.into_iter().map(Some).collect();
        Some(match content {
            Content::Channels => {
                let line =
                    |row: &nn_ui::Row| format!("{} {}  {}", row.number, row.name, row.event).trim_end().to_owned();
                Entries {
                    title: self.list.title().to_owned(),
                    lines: lines(self.list.rows().iter().map(line).collect()),
                    selected: Some(self.list.selected()),
                }
            }
            Content::Shelves { screen, .. } => {
                let line = |row: &nn_ui::Row| format!("{} ({})", row.name, row.event);
                Entries {
                    title: screen.title().to_owned(),
                    lines: lines(screen.rows().iter().map(line).collect()),
                    selected: Some(screen.selected()),
                }
            }
            Content::Edit { screen, .. } => {
                let line = |row: &nn_ui::Row| {
                    // the icons in words
                    let words = row.lead.iter().chain(&row.symbols).map(|name| match *name {
                        "btn_checked" => "in the bouquet",
                        "btn_yellow" => "is being moved",
                        "marker_tv" => "TV",
                        "marker_radio" => "radio",
                        "marker_hidden" => "hidden",
                        "marker_scrambled" => "scrambled",
                        "marker_streaming" => "stream",
                        other => other,
                    });
                    let words = words.collect::<Vec<_>>().join(", ");
                    let words = if words.is_empty() { words } else { format!("  ({words})") };
                    format!("{} {}  {}", row.number, row.name, row.event).trim_end().to_owned() + &words
                };
                let rows = screen.rows().iter().map(line).collect();
                Entries { title: screen.title().to_owned(), lines: lines(rows), selected: Some(screen.selected()) }
            }
            Content::Timeline(line) => {
                let screen = &line.screen;
                let row = |(at, row): (usize, &nn_ui::GridRow)| {
                    let cell = screen.selected_cell().filter(|_| at == screen.selected());
                    let time = time_of_day(cell.map_or(screen.time(), |cell| cell.start));
                    let cell = cell.or_else(|| row.cells.iter().find(|c| (c.start..c.end).contains(&screen.time())));
                    let title = cell.map_or("", |cell| cell.title.as_str());
                    format!("{}  {time}  {title}", row.name).trim_end().to_owned()
                };
                let rows = screen.rows().iter().enumerate().map(row).collect();
                Entries { title: screen.title().to_owned(), lines: lines(rows), selected: Some(screen.selected()) }
            }
            Content::Events(_) | Content::Films(_) => {
                let (screen, title) = match content {
                    Content::Events(events) => (&events.screen, events.name(self)),
                    Content::Films(list) => (&list.screen, self.films_title()),
                    _ => return None,
                };
                let is_films = matches!(content, Content::Films(_));
                let line = |row: &nn_ui::EventRow| {
                    let mut line = format!("{}  {}  {}", row.when, row.title, row.length).trim().to_owned();
                    for symbol in &row.symbols {
                        line += match *symbol {
                            "btn_checked" => "  (marked)",
                            _ if is_films => "  (being recorded)",
                            "marker_record" => "  (will be recorded)",
                            _ => "  (timer)",
                        };
                    }
                    line
                };
                let rows = screen.rows().iter().map(line).collect();
                Entries { title, lines: lines(rows), selected: Some(screen.selected()) }
            }
            Content::FilmWall(wall) => Entries {
                title: wall.name().unwrap_or(self.text("moviebrowser.head")).to_owned(),
                lines: lines(wall.screen.tiles().map(|(_, t)| format!("{}  {}", t.caption, t.line)).collect()),
                selected: wall.screen.selected(),
            },
            Content::Disk(_) | Content::Music(_) | Content::Pictures(_) | Content::Reel(_) => {
                let screen = match content {
                    Content::Disk(disk) => &disk.screen,
                    Content::Music(screen) | Content::Pictures(screen) | Content::Reel(screen) => &**screen,
                    _ => return None,
                };
                let line = |row: &nn_ui::Row| {
                    let words = match row.lead {
                        Some("folder") => "  (folder)",
                        Some("btn_checked") => "  (marked)",
                        Some("mp_play") => "  (plays)",
                        Some("mp_pause") => "  (stands)",
                        _ => "",
                    };
                    format!("{}  {}", row.name, row.event).trim_end().to_owned() + words
                };
                let rows = screen.rows().iter().map(line).collect();
                Entries { title: screen.title().to_owned(), lines: lines(rows), selected: Some(screen.selected()) }
            }
            Content::Games(wall) => Entries {
                title: self.text("mainmenu.games").to_owned(),
                lines: lines(wall.screen.tiles().map(|(_, tile)| tile.caption.clone()).collect()),
                selected: wall.screen.selected(),
            },
            Content::Choice { screen, .. }
            | Content::Menu { screen, .. }
            | Content::Page { screen, .. }
            | Content::Form { screen, .. } => {
                let name = |item: &MenuItem| (item.kind != MenuItemKind::Separator).then(|| item.name.clone());
                let lines = screen.items().iter().map(name).collect();
                Entries { title: screen.title().to_owned(), lines, selected: screen.selected() }
            }
            _ => return None,
        })
    }

    fn list_text(&self, content: &Content) -> Option<String> {
        let Entries { title, lines, selected } = self.entries(content)?;
        let (count, selected) = (lines.len(), selected.unwrap_or(0));
        let first = selected.saturating_sub(PAGE / 2).min(count.saturating_sub(PAGE));
        let end = count.min(first + PAGE);
        let mut text = format!("List: {title}\n");
        if first > 0 {
            text.push_str(&format!("  ... {first} before\n"));
        }
        let shelves: Vec<_> = match content {
            // that of a group has one shelf in several rows
            Content::FilmWall(wall) if wall.name().is_some() => Vec::new(),
            Content::FilmWall(wall) => wall.screen.tiles().map(|(shelf, _)| shelf).collect(),
            Content::Games(wall) => wall.screen.tiles().map(|(shelf, _)| shelf).collect(),
            _ => Vec::new(),
        };
        for (at, line) in lines.iter().enumerate().take(end).skip(first) {
            if let Some(shelf) = shelves.get(at).filter(|shelf| at == first || shelves[at - 1] != **shelf) {
                text.push_str(&format!("--- {shelf} ---\n"));
            }
            let mark = if at == selected { ">" } else { " " };
            text.push_str(&format!("{mark} {}. {}\n", at + 1, line.as_deref().unwrap_or_default()));
        }
        if end < count {
            text.push_str(&format!("  ... {} more\n", count - end));
        }
        let (does, commands) = match content {
            Content::Channels => ("switches to the channel", self.list.commands()),
            Content::Shelves { screen, .. } => ("shows its channels", screen.commands()),
            Content::Edit { level, screen } => {
                let does = match level {
                    super::bouquets::Level::Bouquets => "shows its channels",
                    super::bouquets::Level::Channels => "switches to the channel",
                    super::bouquets::Level::All => "adds it to the bouquet or takes it out",
                };
                (does, screen.commands())
            }
            Content::Events(events) => ("shows all about the programme", events.screen.commands()),
            Content::Timeline(line) => {
                ("switches to the channel; left and right turn to other programmes", line.screen.commands())
            }
            Content::Films(list) => ("plays it", list.screen.commands()),
            Content::FilmWall(wall) => ("plays it or shows what is in it", wall.screen.commands()),
            Content::Games(wall) => ("starts the game", wall.screen.commands()),
            Content::Disk(disk) => ("opens a folder or takes the file", disk.screen.commands()),
            Content::Music(screen) => ("plays it", screen.commands()),
            Content::Pictures(screen) => ("shows it", screen.commands()),
            Content::Reel(screen) => ("plays it", screen.commands()),
            _ => return None,
        };
        text.push_str(&format!("Choosing an entry: {does}\n"));
        let keys = keys(commands);
        if !keys.is_empty() {
            text.push_str(&format!("Keys: {keys}\n"));
        }
        if !commands.is_empty() {
            text.push_str("Choosing options opens the menu of the marked entry\n");
        }
        Some(text)
    }

    /// A key of a remote control, by its code in Linux. Only what the viewer allows access with keeps it away.
    pub fn press(&mut self, code: u16) -> Option<Vec<Effect>> {
        if self.wants_key() {
            return Some(self.key_chosen(nn_ui::Press { code, held: false }));
        }
        if self.has_question() || self.has_shell() {
            return None;
        }
        if self.has_page() {
            return Some(self.press_in_page(code));
        }
        Some(self.meaning(code).map(|action| self.act(action)).unwrap_or_default())
    }

    /// Whether the key means anything.
    pub fn knows_key(&self, code: u16) -> bool {
        self.has_page() || self.meaning(code).is_some()
    }

    /// Clients have the keys of a classic remote, also where the viewer has a smaller one.
    fn meaning(&self, code: u16) -> Option<Action> {
        self.profile.action(code, false).or_else(|| self.classic.action(code, false))
    }

    pub(super) fn may_answer(&self) -> Result<(), String> {
        if self.is_in_standby() {
            return Err(STANDBY.into());
        }
        if self.is_for_viewer() {
            return Err(VIEWER_ONLY.into());
        }
        if self.over.last().is_none_or(|over| !over.has_answer) && !self.is_settled() {
            return Err(BUSY.into());
        }
        Ok(())
    }

    /// Chooses an entry of the topmost window by its number or name, or gives an answer.
    pub fn select(&mut self, what: &str) -> Done {
        self.may_answer()?;
        let what = what.trim();
        let word = what.to_lowercase();
        if self.has_page() {
            return Ok(match word.as_str() {
                "ok" => self.press_in_page(OK),
                "back" => self.press_in_page(BACK),
                "exit" => self.close_page("a remote client pressed exit"),
                _ => self.tell_page("select", what),
            });
        }
        if let Some(over) = self.over.last().filter(|over| over.has_answer) {
            return match word.as_str() {
                "yes" if over.answers() != "ok" => Ok(self.act(Action::Command("green".into()))),
                "no" if over.answers() != "ok" => Ok(self.act(Action::Back)),
                "ok" | "back" => Ok(self.act(Action::Back)),
                _ => Err(format!("this box has no answer \"{what}\"; see its answers")),
            };
        }
        let Some(content) = self.layers.last().map(|layer| &layer.content) else {
            return Err("no menu or message box is open".into());
        };
        if matches!(content, Content::Info(_) | Content::Player(_)) {
            return Err("no menu or message box is open".into());
        }
        let answers = answers(content);
        if let Some(at) = answers.iter().position(|answer| *answer == word) {
            let effects = self.choose(at);
            self.stay();
            return Ok(effects);
        }
        if ["back", "exit"].contains(&word.as_str()) && (answers.is_empty() || word == "exit") {
            return Ok(self.act(Action::Back));
        }
        if !answers.is_empty() {
            return Err(format!("this box has no answer \"{what}\"; see its answers"));
        }
        let Some(entries) = self.entries(content) else {
            return Err("there is nothing to choose in this window".into());
        };
        let named = find(entries.lines.iter().map(Option::as_deref), what, "entry");
        if named.is_err() && word == "options" && self.list_text(content).is_some() {
            return Ok(self.act(Action::Context));
        }
        let at = named?;
        let can = match self.layers.last_mut().map(|layer| &mut layer.content) {
            Some(
                Content::Choice { screen, .. }
                | Content::Menu { screen, .. }
                | Content::Page { screen, .. }
                | Content::Form { screen, .. },
            ) => screen.choose(at),
            Some(Content::Timeline(line)) => {
                line.screen.select(at);
                self.timeline_moved();
                true
            }
            Some(Content::Events(events)) => {
                events.screen.select(at);
                self.events_moved();
                true
            }
            Some(Content::Shelves { screen, .. }) => {
                screen.select(at);
                true
            }
            Some(Content::Edit { screen, .. }) => {
                screen.select(at);
                true
            }
            Some(Content::Games(wall)) => {
                wall.screen.select(at);
                true
            }
            Some(Content::Disk(disk)) => {
                disk.screen.select(at);
                true
            }
            Some(Content::Music(screen) | Content::Pictures(screen) | Content::Reel(screen)) => {
                screen.select(at);
                true
            }
            Some(Content::FilmWall(wall)) => {
                wall.screen.select(at);
                self.film_wall_moved();
                true
            }
            Some(Content::Films(list)) => {
                list.screen.select(at);
                self.films_moved();
                true
            }
            _ => {
                self.list.select(at);
                true
            }
        };
        if !can {
            return Err(format!("the entry \"{what}\" cannot be chosen"));
        }
        let effects = self.choose(at);
        self.stay();
        Ok(effects)
    }

    /// Replaces the text of the input that is open and confirms it.
    pub fn input(&mut self, text: &str) -> Done {
        self.may_answer()?;
        if self.has_page() {
            return Ok(self.tell_page("input", text));
        }
        if self.over.last().is_some_and(|over| over.has_answer) {
            return Err("this dialog takes no text".into());
        }
        match self.layers.last_mut().map(|layer| &mut layer.content) {
            Some(
                Content::Input(screen)
                | Content::Search(screen)
                | Content::Value { screen, .. }
                | Content::Number { screen, .. }
                | Content::Write { screen, .. }
                | Content::Named { screen, .. },
            ) => screen.set_text(text),
            None | Some(Content::Info(_) | Content::Player(_)) => return Err("no text input is open".into()),
            Some(_) => return Err("this dialog takes no text".into()),
        }
        let effects = self.choose(0);
        self.stay();
        Ok(effects)
    }

    /// Ends a plugin and what it shows, for a zap that is to be seen.
    pub fn end_plugins(&mut self) -> Vec<Effect> {
        let mut effects = Vec::new();
        self.kept.clear();
        if self.depth > 0 {
            effects.extend(self.close_page("the plugin was ended"));
            effects.extend(self.end_film());
        }
        while self.depth > 0 {
            effects.extend(self.abort());
        }
        effects
    }
}

/// `YYYY-MM-DD HH:MM` on the clock of the box.
pub fn day_and_time(at: i64) -> String {
    let time = nn_hal::local_time(at);
    format!("{:04}-{:02}-{:02} {:02}:{:02}", time.year, time.month, time.day, time.hour, time.minute)
}

fn menu_text(title: &str, items: &[MenuItem], selected: Option<usize>) -> String {
    let mut text = format!("Menu: {title}\n");
    for (at, item) in items.iter().enumerate() {
        if item.kind == MenuItemKind::Separator {
            if !item.name.is_empty() {
                text.push_str(&format!("--- {} ---\n", item.name));
            }
            continue;
        }
        let mark = if selected == Some(at) { ">" } else { " " };
        let value = if item.value.is_empty() { String::new() } else { format!(" = {}", item.value) };
        let disabled = if item.disabled { " (not selectable)" } else { "" };
        text.push_str(&format!("{mark} {}. {}{value}{disabled}\n", at + 1, item.name));
    }
    if let Some(hint) = selected.map(|at| &items[at].hint).filter(|hint| !hint.is_empty()) {
        text.push_str(&format!("Hint of the selected entry: {hint}\n"));
    }
    text
}

/// What a dialog can be answered with, in the order of its buttons.
fn answers(content: &Content) -> Vec<&'static str> {
    match content {
        Content::Message { buttons, .. } => buttons.iter().map(|button| name_of(*button)).collect(),
        Content::Ask { other: None, .. } => vec!["yes", "no"],
        Content::Discard(_) => vec!["yes", "cancel"],
        Content::Ask { .. } | Content::Keep(..) => vec!["yes", "no", "cancel"],
        Content::Notice(_) | Content::Told(_) => vec!["ok"],
        _ => Vec::new(),
    }
}
