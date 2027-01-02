//! A film: the bar with its title and place, the keys, marks, and the way back to live TV.

use super::quick::Order;
use super::shift::{AT_END, Tape};
use super::skips::Skips;
use super::{Answer, Content, Effect, Layer, State};
use crate::films::{self, Edit, Film, News, Note, Number, Tracks};
use crate::stills;
use nn_config::table;
use nn_dvb::ChannelId;
use nn_record::MovieInfo;
use nn_record::info::{Bookmark, MAX_BOOKMARKS};
use nn_script::{Played, Video};
use nn_ui::{Action, Colour, Image, MenuItem, PlayerBar, PlayerData, Shortcut, Still};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant, SystemTime};

/// A jump is made this long after the last press.
const JUMP_DELAY: Duration = Duration::from_millis(750);
/// So that the picture of the place can be seen before.
const LOOK_DELAY: Duration = Duration::from_millis(1500);
/// Pictures of places that are kept, and how many may be missing in a row before no more are looked for.
const STILLS: usize = 8;
const MISSES: u32 = 3;
/// The seconds of the presses of one jump, and those each further one adds.
const JUMPS: [u64; 6] = [10, 30, 60, 180, 300, 600];
const FURTHER: u64 = 600;
/// The same for the keys that wind, in live TV from before.
const MINUTES: [u64; 4] = [60, 180, 600, 1200];
/// The end of a film can only be reached by watching it.
const BEFORE_END: Duration = Duration::from_secs(10);
/// How long before a mark the viewer learns of it, and how long marks are off when they are not wanted.
const NOTICE: Duration = Duration::from_secs(5);
const MARKS_OFF: Duration = Duration::from_secs(10);
/// How long the player may take to get to another place, and how near to the old one counts as still there.
const SEEK_TIME: Duration = Duration::from_secs(2);
const NEAR: Duration = Duration::from_secs(5);
const FASTEST: i32 = 64;
/// Seconds.
const SHORTEST_SKIP: u32 = 15;

/// The viewer is choosing where to go.
struct Jump {
    /// Presses forward, or back if it is negative.
    steps: i32,
    from: Duration,
    to: Duration,
    at: Instant,
}

/// The pictures of places, as far as they are wanted.
#[derive(Default)]
struct Stills {
    known: Vec<(Duration, Option<Rc<Image>>)>,
    asked: Option<Duration>,
    misses: u32,
}

impl Stills {
    fn of(&self, at: Duration) -> Option<&Option<Rc<Image>>> {
        self.known.iter().find(|(known, _)| *known == at).map(|(_, image)| image)
    }

    fn put(&mut self, at: Duration, image: Option<Image>) {
        self.asked.take_if(|asked| *asked == at);
        self.misses = if image.is_some() { 0 } else { self.misses + 1 };
        if self.known.len() == STILLS {
            self.known.remove(0);
        }
        self.known.push((at, image.map(Rc::new)));
    }
}

/// The film that is on.
pub(super) struct Showing {
    id: u64,
    title: String,
    /// None for a stream.
    path: Option<PathBuf>,
    info: MovieInfo,
    /// Not so while it is being opened.
    open: bool,
    at: Duration,
    length: Duration,
    /// 0 stands, 1 plays.
    speed: i32,
    jump: Option<Jump>,
    tracks: Tracks,
    audio: Option<i32>,
    subtitles: Option<i32>,
    /// Marks do nothing before this place.
    marks_off: Duration,
    /// Where something begins that is to be skipped.
    skip_from: Option<u32>,
    /// The place before a jump, and until when the player may still tell of it.
    seeking: Option<(Duration, Instant)>,
    skips: Skips,
    /// None if they are not wanted.
    stills: Option<Stills>,
    asker: Option<Asker>,
    /// It is live TV from before.
    tape: Option<Tape>,
}

/// What there is to hear and to read.
struct Heard<'a> {
    tracks: &'a Tracks,
    info: &'a MovieInfo,
    audio: Option<i32>,
    subtitles: Option<i32>,
}

/// The plugin that waits for the end of the film.
struct Asker {
    /// Its screens, which come back.
    layers: Vec<Layer>,
    played: Played,
}

/// What the viewer marks in the film that is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Here {
    Start,
    End,
    /// The first place, and then the second one.
    Skip,
}

/// Something in the film that happens by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    Jump(Duration),
    End,
}

fn seconds(at: u32) -> Duration {
    Duration::from_secs(at.into())
}

pub(super) fn clock(time: Duration) -> String {
    let s = time.as_secs();
    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

impl Jump {
    fn text(&self) -> String {
        let s = self.to.abs_diff(self.from).as_secs();
        let sign = if self.to < self.from { '-' } else { '+' };
        if s < 3600 {
            format!("{sign}{}:{:02}", s / 60, s % 60)
        } else {
            format!("{sign}{}", clock(Duration::from_secs(s)))
        }
    }
}

/// How far so many presses lead.
fn jump_length(steps: u32, lengths: &[u64]) -> Duration {
    let last = lengths.len() as u32;
    let further = u64::from(steps.saturating_sub(last)) * FURTHER;
    let first = steps.min(last).checked_sub(1).map_or(0, |at| lengths[at as usize]);
    Duration::from_secs(first + further)
}

impl Showing {
    pub(super) fn path(&self) -> Option<&PathBuf> {
        self.path.as_ref()
    }

    /// Title, place, length, and whether it stands.
    pub(super) fn about(&self) -> (&str, Duration, Duration, bool) {
        (&self.title, self.at, self.length, self.speed == 0)
    }

    pub(super) fn info(&self) -> &MovieInfo {
        &self.info
    }

    pub(super) fn tape(&self) -> Option<&Tape> {
        self.tape.as_ref()
    }

    /// What was opened is live TV from before; it may have to stand at first.
    pub(super) fn put_on(&mut self, tape: Tape, stands: bool) {
        self.length = tape.since.elapsed();
        self.speed = i32::from(!stands);
        self.tape = Some(tape);
    }

    /// Its file gets no longer.
    pub(super) fn leave_over(&mut self) {
        self.tape.iter_mut().for_each(|tape| tape.is_left_over = true);
    }

    /// The last place that can be jumped to. After that of a timeshift comes live TV.
    fn last(&self) -> Duration {
        if self.tape.is_some() {
            return self.length;
        }
        self.length.saturating_sub(BEFORE_END)
    }

    fn data(&self) -> PlayerData {
        let at = self.jump.as_ref().map_or(self.at, |jump| jump.to);
        let icon = match self.speed {
            0 => "mp_pause",
            1 => "mp_play",
            speed if speed < 0 => "mp_b-skip",
            _ => "mp_f-skip",
        };
        let speed = || if matches!(self.speed, 0 | 1) { String::new() } else { format!("{}x", self.speed.abs()) };
        PlayerData {
            icon,
            title: self.title.clone(),
            right: self.jump.as_ref().map_or_else(speed, Jump::text),
            at: clock(at),
            length: if self.length.is_zero() { String::new() } else { clock(self.length) },
            progress: (at.as_millis() * 1000).checked_div(self.length.as_millis()).unwrap_or(0).min(1000) as u16,
        }
    }

    /// The file, if it has pictures of its places.
    fn file_of_stills(&self) -> Option<&PathBuf> {
        self.stills.as_ref().filter(|stills| stills.misses < MISSES)?;
        self.tape.as_ref().map(|tape| &tape.path).or(self.path.as_ref())
    }

    /// The picture of where the jump leads.
    fn still(&self) -> Option<Still> {
        let jump = self.jump.as_ref().filter(|jump| jump.to != jump.from)?;
        self.file_of_stills()?;
        match self.stills.as_ref()?.of(jump.to) {
            None => Some(Still::Awaited),
            Some(image) => image.clone().map(Still::There),
        }
    }

    /// The one looked for before is given up for it.
    fn wanted_still(&mut self, size: (i32, i32)) -> Option<Effect> {
        let at = self.jump.as_ref().filter(|jump| jump.to != jump.from)?.to;
        let path = self.file_of_stills()?.clone();
        let stills = self.stills.as_mut()?;
        if stills.asked == Some(at) || stills.of(at).is_some() {
            return None;
        }
        stills.asked = Some(at);
        let size = PlayerBar::still_size(size);
        Some(Effect::Still(stills::Wanted { film: self.id, path, at, size }))
    }

    /// What is marked after `from` and up to `to`.
    fn mark(&self, from: Duration, to: Duration) -> Option<Mark> {
        let between = |at: u32| at > 0 && from.max(self.marks_off) < seconds(at) && seconds(at) <= to;
        let jump = self.info.bookmarks.iter().find(|mark| mark.jump != 0 && between(mark.position));
        let jump = jump.map(|mark| Mark::Jump(seconds(mark.position.saturating_add_signed(mark.jump))));
        jump.or_else(|| between(self.info.end).then_some(Mark::End))
    }
}

impl State {
    /// Plays a recording from a place, or another film.
    pub(super) fn play_film(&mut self, path: PathBuf, info: MovieInfo, growing: bool, start: Duration) -> Vec<Effect> {
        let mut effects = self.wake(true);
        effects.extend(self.drop_page("the channel or the mode changed"));
        effects.extend(self.end_shift());
        effects.extend(self.end_film());
        self.films += 1;
        let title = if info.title.is_empty() {
            path.file_stem().unwrap_or_default().to_string_lossy().into_owned()
        } else {
            info.title.clone()
        };
        let audio = info.audio.iter().find(|track| track.selected).map(|track| track.pid);
        let film = Film { address: path.to_string_lossy().into_owned(), start, growing, audio, ..Film::default() };
        self.layers.clear();
        effects.extend(self.begin_film(title, Some(path), info, film));
        effects
    }

    /// The video of a plugin, which gets its answer at the end. None if it cannot be played.
    pub fn play_video(&mut self, video: Video) -> Option<Vec<Effect>> {
        if self.film.is_some() || self.has_page() || self.is_in_standby() {
            return None;
        }
        self.drop_info();
        let mut effects = self.end_media();
        self.films += 1;
        let mut about = video.about.into_iter();
        let info = MovieInfo {
            title: video.title.clone(),
            subtitle: about.next().unwrap_or_default(),
            description: about.collect::<Vec<_>>().join("\n"),
            ..MovieInfo::default()
        };
        let film = Film { address: video.address, sound: video.sound, ..Film::default() };
        let asker = Asker { layers: std::mem::take(&mut self.layers), played: Played::LeaveAll };
        effects.extend(self.begin_film(video.title, None, info, film));
        if let Some(film) = &mut self.film {
            film.asker = Some(asker);
            film.skips = Skips::new(video.skips);
        }
        // it waits for the viewer
        self.asked = true;
        Some(effects)
    }

    pub(super) fn begin_film(
        &mut self,
        title: String,
        path: Option<PathBuf>,
        info: MovieInfo,
        film: Film,
    ) -> Vec<Effect> {
        let start = film.start;
        self.next_films.clear();
        self.film = Some(Showing {
            id: self.films,
            title,
            path,
            length: Duration::from_secs(60 * u64::from(info.minutes)),
            info,
            open: false,
            at: start,
            speed: 1,
            jump: None,
            tracks: Tracks::default(),
            audio: None,
            subtitles: None,
            // where it begins there may be one, which would end it at once
            marks_off: start + Duration::from_secs(1),
            skip_from: None,
            seeking: None,
            skips: Skips::default(),
            stills: self.settings.get(table::MOVIEPLAYER_STILLS).then(Stills::default),
            asker: None,
            tape: None,
        });
        let mut effects = self.forget_playing();
        effects.extend(self.forget_teletext());
        effects.push(Effect::Film(films::Order::Open(self.films, film)));
        self.rearranged = true;
        effects.extend(self.show_bar());
        effects
    }

    /// The film goes; what comes next is up to the caller.
    pub(super) fn end_film(&mut self) -> Vec<Effect> {
        let mut effects = self.end_media();
        let Some(film) = self.film.take() else { return effects };
        self.media.reel = None;
        self.drop_bar();
        effects.push(Effect::Film(films::Order::Close));
        if let Some(tape) = film.tape {
            effects.extend(tape.is_left_over.then_some(Effect::DeleteFilm(tape.path)));
        } else if let Some(path) = film.path.filter(|_| film.open) {
            let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
            // at the end of the film there is nothing to go on with
            let at =
                if film.length > BEFORE_END && film.at >= film.length - BEFORE_END { 0 } else { film.at.as_secs() };
            let at = u32::try_from(at).unwrap_or(u32::MAX);
            if let Some(entry) = self.library.iter_mut().find(|entry| entry.path == path) {
                entry.info.get_or_insert_default().stopped_at = at;
            }
            effects.push(Effect::Film(films::Order::Note(path, Note::Stopped(at, now))));
        }
        if let Some(asker) = film.asker {
            self.layers = asker.layers;
            self.rearranged = true;
            self.asked = false;
            effects.push(Effect::Answer(Answer::Played(asker.played)));
        }
        effects
    }

    /// Back to where the film was chosen, over live TV.
    pub(super) fn leave_film(&mut self) -> Vec<Effect> {
        self.leave_film_as(Played::Stopped)
    }

    fn leave_film_as(&mut self, played: Played) -> Vec<Effect> {
        // whatever lies over the film belongs to it
        self.layers.clear();
        self.rearranged = true;
        if played == Played::ToTheEnd
            && let Some(effects) = self.go_on_with_reel().or_else(|| self.play_next_film())
        {
            return effects;
        }
        let asker = self.film.as_mut().and_then(|film| film.asker.as_mut());
        let is_asked_for = asker.map(|asker| asker.played = played).is_some();
        let was_live = self.film.as_ref().is_some_and(|film| film.tape.is_some());
        let reel = self.media.reel.take();
        let mut effects = self.end_film();
        self.media.reel = reel;
        let is_listed = self.leave_reel();
        effects.extend(self.current().map(|channel| self.tune_in(channel)).unwrap_or_default());
        if is_listed || is_asked_for || was_live {
            self.stay();
            effects.extend(self.refresh());
            return effects;
        }
        effects.extend(self.show_films());
        if let Some(group) = self.last_group.take() {
            effects.extend(self.show_film_wall(Some(group)));
        }
        self.stay();
        effects
    }

    pub fn film_news(&mut self, news: News) -> Vec<Effect> {
        let id = match &news {
            News::Opened(id, _)
            | News::Failed(id, _)
            | News::At(id, ..)
            | News::About(id, _)
            | News::Ended(id)
            | News::Closed(id) => *id,
        };
        if let Some(effects) = self
            .page_film_news(id, &news)
            .or_else(|| self.stream_news(id, &news))
            .or_else(|| self.music_news(id, &news))
        {
            return effects;
        }
        let Some(film) = self.film.as_mut().filter(|film| film.id == id) else { return Vec::new() };
        match news {
            News::Opened(_, tracks) => {
                film.open = true;
                let chosen = film.info.audio.iter().find(|track| track.selected).map(|track| i32::from(track.pid));
                let known = |id: &i32| tracks.audio.iter().any(|track| track.id == *id);
                film.audio = chosen.filter(known).or(tracks.audio.first().map(|track| track.id));
                film.tracks = *tracks;
                let mut effects = Vec::new();
                if film.speed == 0 {
                    effects.push(Effect::Film(films::Order::Speed(0)));
                }
                effects.extend(self.offer_bar());
                effects
            }
            News::Failed(_, why) => {
                let title = film.title.clone();
                let asker = film.asker.take();
                let is_asked_for = asker.is_some();
                let mut effects = if let Some(asker) = asker {
                    let mut effects = self.end_film();
                    self.layers = asker.layers;
                    effects.extend(self.current().map(|channel| self.tune_in(channel)).unwrap_or_default());
                    effects
                } else {
                    self.leave_film()
                };
                let text = format!("{title}\n{}\n{why}", self.text("films.not_played"));
                if is_asked_for {
                    // the plugin goes on when it was read
                    let title = self.text("messagebox.info").to_owned();
                    self.show_notice(&title, text.trim_end());
                    effects.extend(self.refresh());
                    return effects;
                }
                effects.extend(self.tell(text.trim_end()));
                effects
            }
            News::At(_, at, length) => self.film_goes_on(at, length),
            News::Ended(_) => {
                film.at = film.length;
                self.leave_film_as(Played::ToTheEnd)
            }
            News::Closed(_) | News::About(..) => Vec::new(),
        }
    }

    fn film_goes_on(&mut self, at: Duration, length: Duration) -> Vec<Effect> {
        let Some(film) = &mut self.film else { return Vec::new() };
        if film.seeking.is_some_and(|(old, until)| Instant::now() < until && at.abs_diff(old) < NEAR) {
            return Vec::new();
        }
        film.seeking = None;
        let before = std::mem::replace(&mut film.at, at);
        match &film.tape {
            Some(tape) if !tape.is_left_over => film.length = tape.since.elapsed(),
            _ if !length.is_zero() => film.length = length,
            _ => {}
        }
        self.name_film_on_tape(at);
        let Some(film) = &mut self.film else { return Vec::new() };
        if let Some(to) = film.skips.at(at) {
            return self.go_to(to);
        }
        // not where the viewer jumped over it
        let goes_on = film.speed == 1 && at >= before && at - before < Duration::from_secs(3);
        let mark = if goes_on { film.mark(before, at) } else { None };
        match mark {
            Some(Mark::Jump(to)) => {
                let to = to.min(film.last());
                return self.go_to(to);
            }
            Some(Mark::End) => return self.leave_film_as(Played::ToTheEnd),
            None => {}
        }
        if goes_on && film.mark(before + NOTICE, at + NOTICE).is_some() {
            return self.offer_bar();
        }
        self.bar_changed()
    }

    /// The programmes change while live TV from before is on.
    fn name_film_on_tape(&mut self, at: Duration) {
        let Some(mut tape) = self.film.as_mut().and_then(|film| film.tape.take()) else { return };
        let info = self.programme_on_tape(&mut tape, at);
        let Some(film) = &mut self.film else { return };
        film.tape = Some(tape);
        if let Some(info) = info {
            film.title.clone_from(&info.title);
            film.info = info;
        }
    }

    /// Whether it is open, its place, its length and whether it stands, if it is the one.
    pub(super) fn film_with(&self, id: u64) -> Option<(bool, Duration, Duration, bool)> {
        let film = self.film.as_ref().filter(|film| film.id == id)?;
        Some((film.open, film.at, film.length, film.speed == 0))
    }

    // --- the bar ---

    pub(super) fn bar_shown(&self) -> bool {
        matches!(self.layers.last().map(|l| &l.content), Some(Content::Player(_)))
    }

    fn bar_changed(&mut self) -> Vec<Effect> {
        let Some(film) = &self.film else { return Vec::new() };
        match self.layers.last_mut().map(|l| &mut l.content) {
            Some(Content::Player(bar)) => {
                let changed = bar.set(film.data()) | bar.set_still(film.still());
                changed.then_some(Effect::Draw).into_iter().collect()
            }
            _ => Vec::new(),
        }
    }

    /// Shows the bar, or what is new in it.
    pub(super) fn show_bar(&mut self) -> Vec<Effect> {
        let Some(film) = &self.film else { return Vec::new() };
        // it stays as long as the film stands
        let stays = self.viewing.bar_time.filter(|_| film.speed != 0);
        self.close_at = stays.map(|time| Instant::now() + time);
        if self.bar_shown() {
            return self.bar_changed();
        }
        let (data, still) = (film.data(), film.still());
        let hint = |icon, key: &str| (icon, self.text(key).to_owned());
        let hints = vec![
            hint("up", "movieplayer.help_button_up"),
            hint("left", "mpkey.rewind"),
            hint("right", "mpkey.forward"),
            hint("down", "mpkey.audio"),
        ];
        let mut bar = PlayerBar::new(self.skin.clone(), self.size, hints, data);
        bar.set_still(still);
        self.push(Content::Player(Box::new(bar)))
    }

    /// The same where nobody asked for it.
    fn offer_bar(&mut self) -> Vec<Effect> {
        if self.layers.is_empty() || self.bar_shown() { self.show_bar() } else { Vec::new() }
    }

    fn drop_bar(&mut self) {
        if self.bar_shown() {
            self.layers.pop();
            self.rearranged = true;
        }
    }

    // --- the keys ---

    /// Keys while nothing but the bar is shown.
    pub(super) fn act_on_film(&mut self, action: Action) -> Vec<Effect> {
        let Some(film) = &self.film else { return Vec::new() };
        let speed = film.speed;
        let middle = film.length / 2;
        let before_end = film.length.saturating_sub(Duration::from_secs(60));
        let jumping = film.jump.is_some();
        if film.tape.is_some() {
            match &action {
                Action::SeekBack => return self.jump_further(-1, &MINUTES),
                Action::SeekForward => return self.jump_further(1, &MINUTES),
                Action::ChannelUp | Action::PageUp => return self.step(1),
                Action::ChannelDown | Action::PageDown => return self.step(-1),
                Action::Command(name) if name == "epg" => return self.show_events(self.current),
                _ => {}
            }
        }
        match action {
            Action::ChannelUp => self.play_beside_reel(1).unwrap_or_default(),
            Action::ChannelDown => self.play_beside_reel(-1).unwrap_or_default(),
            Action::Stop => self.leave_film(),
            Action::Back if self.bar_shown() => {
                if let Some(film) = &mut self.film {
                    film.jump = None;
                }
                self.pop()
            }
            Action::Back => self.leave_film(),
            Action::Confirm if jumping => self.finish_jump(),
            Action::Confirm | Action::PlayPause => self.set_speed(if speed == 1 { 0 } else { 1 }),
            Action::SeekForward => self.set_speed(if speed > 1 { (speed * 2).min(FASTEST) } else { 2 }),
            Action::SeekBack => self.set_speed(if speed < 0 { (speed * 2).max(-FASTEST) } else { -2 }),
            Action::Left => self.jump_further(-1, &JUMPS),
            Action::Right => self.jump_further(1, &JUMPS),
            Action::PageUp => self.jump_by(10),
            Action::PageDown => self.jump_by(-10),
            Action::Digit(0) => {
                if let Some(film) = &mut self.film {
                    film.marks_off = film.at + MARKS_OFF;
                }
                Vec::new()
            }
            Action::Digit(2) => self.go_to(Duration::ZERO),
            Action::Digit(5) => self.go_to(middle),
            Action::Digit(8) => self.go_to(before_end),
            Action::Digit(digit @ (1 | 3 | 4 | 6 | 7 | 9)) => {
                let minutes = [1, 5, 10][usize::from(digit - 1) / 3];
                self.jump_by(if digit % 3 == 1 { -60 * minutes } else { 60 * minutes })
            }
            Action::Down => self.show_film_sounds(),
            Action::Up | Action::Info => self.show_film_about(),
            // the other way round than on live TV: here the options are wanted more often
            Action::MainMenu => self.show_film_menu(),
            Action::Context => self.show_main(),
            Action::Command(name) => match name.as_str() {
                "green" => self.show_film_sounds(),
                "yellow" => self.show_marks(),
                "blue" => self.show_film_menu(),
                "subtitles" => self.show_film_subtitles(),
                "record" => self.record_channel(false),
                "playlist" => self.show_reel(),
                "menu" => self.show_main(),
                "timers" => self.show_timers(),
                "epg" => self.show_film_about(),
                _ => Vec::new(),
            },
            action => self.act_on_sound(action),
        }
    }

    pub(super) fn set_speed(&mut self, speed: i32) -> Vec<Effect> {
        let Some(film) = self.film.as_mut().filter(|film| film.open) else { return Vec::new() };
        film.speed = speed;
        let mut effects = vec![Effect::Film(films::Order::Speed(speed))];
        effects.extend(self.show_bar());
        effects
    }

    /// Goes there at once. A film that stood goes on.
    pub(super) fn go_to(&mut self, to: Duration) -> Vec<Effect> {
        let Some(film) = self.film.as_mut().filter(|film| film.open) else { return Vec::new() };
        film.jump = None;
        if film.tape.is_some() && to + AT_END >= film.length {
            return self.leave_film();
        }
        film.skips.jumped(to);
        let old = std::mem::replace(&mut film.at, to);
        film.seeking = (old.abs_diff(to) > NEAR).then(|| (old, Instant::now() + SEEK_TIME));
        let mut effects = vec![Effect::Film(films::Order::Seek(to))];
        if film.speed != 1 {
            film.speed = 1;
            effects.push(Effect::Film(films::Order::Speed(1)));
        }
        effects.extend(self.show_bar());
        effects
    }

    fn jump_by(&mut self, seconds: i64) -> Vec<Effect> {
        let Some(film) = &self.film else { return Vec::new() };
        let by = Duration::from_secs(seconds.unsigned_abs());
        let to = if seconds < 0 { film.at.saturating_sub(by) } else { (film.at + by).min(film.last().max(film.at)) };
        self.go_to(to)
    }

    /// Each press leads further, one the other way takes a step back.
    fn jump_further(&mut self, by: i32, lengths: &[u64]) -> Vec<Effect> {
        let Some(film) = self.film.as_mut().filter(|film| film.open) else { return Vec::new() };
        let last = film.last().max(film.at);
        let delay = if film.file_of_stills().is_some() { LOOK_DELAY } else { JUMP_DELAY };
        let (at, now) = (film.at, Instant::now());
        let jump = film.jump.get_or_insert(Jump { steps: 0, from: at, to: at, at: now });
        jump.at = now + delay;
        let at_end = if by > 0 { jump.steps > 0 && jump.to >= last } else { jump.steps < 0 && jump.to.is_zero() };
        if !at_end {
            jump.steps += by;
            let length = jump_length(jump.steps.unsigned_abs(), lengths);
            jump.to = if jump.steps < 0 { jump.from.saturating_sub(length) } else { (jump.from + length).min(last) };
        }
        let still = film.wanted_still(self.size);
        let mut effects = self.show_bar();
        effects.extend(still);
        effects
    }

    /// The picture of a place is there, or there is none.
    pub fn still_found(&mut self, wanted: &stills::Wanted, mut image: Option<Image>) -> Vec<Effect> {
        let Some(film) = self.film.as_mut().filter(|film| film.id == wanted.film) else { return Vec::new() };
        film.stills.iter_mut().for_each(|stills| stills.put(wanted.at, image.take()));
        self.bar_changed()
    }

    pub(super) fn jump_at(&self) -> Option<Instant> {
        self.film.as_ref()?.jump.as_ref().map(|jump| jump.at)
    }

    pub(super) fn finish_jump(&mut self) -> Vec<Effect> {
        let jump = self.film.as_mut().and_then(|film| film.jump.take());
        match jump {
            Some(jump) if jump.to != jump.from => self.go_to(jump.to),
            _ => self.bar_changed(),
        }
    }

    // --- its menus ---

    pub(super) fn show_film_menu(&mut self) -> Vec<Effect> {
        let entry = |key: &str, order| (MenuItem::entry(self.text(key)), Some(order));
        let mut entries = vec![
            entry("EPGMenu.eventinfo", Order::Command("epg".into())),
            entry("AUDIOSelectMenue.head", Order::Command("green".into())),
            entry("subtitles.head", Order::Command("subtitles".into())),
            entry("mpkey.bookmark", Order::Command("yellow".into())),
            entry("timerlist.name", Order::Timers),
            entry("mpkey.stop", Order::LeaveFilm),
            entry("mainmenu.head", Order::Command("menu".into())),
        ];
        let before = entries.len() - 2;
        entries.splice(before..before, self.reel_entries());
        let title = self.text("quick.title").to_owned();
        self.show_choice(&title, entries, 0)
    }

    fn language_name(&self, code: &str) -> String {
        let name = self.voices.languages.name(code);
        if name.is_empty() { code.to_owned() } else { name.to_owned() }
    }

    /// Of the film or of the web channel.
    fn sound_of_player(&self) -> Option<Heard<'_>> {
        if let Some(film) = &self.film {
            return Some(Heard {
                tracks: &film.tracks,
                info: &film.info,
                audio: film.audio,
                subtitles: film.subtitles,
            });
        }
        let on = self.stream.as_ref()?;
        Some(Heard { tracks: &on.tracks, info: &on.info, audio: on.audio, subtitles: on.subtitles })
    }

    /// The track of the recording that is on: its channel, its PID and its codec.
    pub(super) fn film_track(&self) -> Option<(ChannelId, u16, &str)> {
        let film = self.film.as_ref()?;
        let track = film.tracks.audio.iter().find(|track| Some(track.id) == film.audio)?;
        let pid = u16::try_from(track.id).ok()?;
        Some((ChannelId(film.info.channel), pid, track.codec.unwrap_or("")))
    }

    pub(super) fn show_film_sounds(&mut self) -> Vec<Effect> {
        let Some(sound) = self.sound_of_player() else { return Vec::new() };
        let entry = |track: &nn_hal::AudioTrack| {
            // the recording knows them by their PID, and may have a name for it
            let kept = sound.info.audio.iter().find(|kept| i32::from(kept.pid) == track.id);
            let mut name = kept.map(|kept| kept.name.clone()).filter(|name| !name.is_empty()).unwrap_or_else(|| {
                let codec = track.codec.map_or(String::new(), |codec| format!(" ({codec})"));
                self.language_name(&track.language) + &codec
            });
            if track.description {
                name = format!("{name} ({})", self.text("audiomenu.ad"));
            }
            (MenuItem::entry(name), Some(Order::FilmSound(track.id)))
        };
        let tracks = &sound.tracks.audio;
        let selected = tracks.iter().position(|track| Some(track.id) == sound.audio).unwrap_or(0);
        let mut entries: Vec<_> = tracks.iter().map(entry).collect();
        entries.extend(self.loudness_entry().filter(|_| self.film.is_some()));
        if !sound.tracks.subtitles.is_empty() {
            let item = MenuItem::entry(self.text("subtitles.head"));
            entries.push((item, Some(Order::Command("subtitles".into()))));
        }
        self.show_list("AUDIOSelectMenue.head", entries, "infoviewer.notavailable", selected)
    }

    pub(super) fn show_film_subtitles(&mut self) -> Vec<Effect> {
        let Some(film) = self.sound_of_player() else { return Vec::new() };
        let tracks = &film.tracks.subtitles;
        let mut entries: Vec<_> = tracks
            .iter()
            .map(|t| {
                (
                    MenuItem::entry(self.language_name(&t.language)),
                    t.supported.then_some(Order::FilmSubtitles(Some(t.id))),
                )
            })
            .collect();
        if !entries.is_empty() {
            entries.push((MenuItem::entry(self.text("subtitles.stop")), Some(Order::FilmSubtitles(None))));
        }
        let selected = tracks.iter().position(|t| Some(t.id) == film.subtitles).unwrap_or(tracks.len());
        self.show_list("subtitles.head", entries, "subtitles.none", selected)
    }

    pub(super) fn choose_film_sound(&mut self, id: i32) -> Vec<Effect> {
        let audio = self.film.as_mut().map(|film| &mut film.audio);
        let Some(audio) = audio.or(self.stream.as_mut().map(|on| &mut on.audio)) else { return Vec::new() };
        *audio = Some(id);
        vec![Effect::Film(films::Order::Audio(id))]
    }

    pub(super) fn choose_film_subtitles(&mut self, id: Option<i32>) -> Vec<Effect> {
        let subtitles = self.film.as_mut().map(|film| &mut film.subtitles);
        let Some(subtitles) = subtitles.or(self.stream.as_mut().map(|on| &mut on.subtitles)) else { return Vec::new() };
        *subtitles = id;
        vec![Effect::Film(films::Order::Subtitles(id))]
    }

    fn show_film_about(&mut self) -> Vec<Effect> {
        let Some(film) = &self.film else { return Vec::new() };
        let (info, title) = (film.info.clone(), film.title.clone());
        self.show_film_details(title, &info, film.length)
    }

    /// The titles and chapters of the film, or where it can go on from.
    fn show_marks(&mut self) -> Vec<Effect> {
        let Some(film) = &self.film else { return Vec::new() };
        let (tracks, info) = (&film.tracks, &film.info);
        let place = |name: String, at: Duration| {
            (MenuItem { value: clock(at), ..MenuItem::entry(name) }, Some(Order::GoTo(at)))
        };
        let mut entries: Vec<_> = tracks
            .titles
            .iter()
            .filter(|_| tracks.titles.len() > 1)
            .map(|title| {
                let order = (!title.running).then_some(Order::FilmTitle(title.id));
                (MenuItem::entry(format!("{} {}", self.text("movieplayer.titles"), title.name)), order)
            })
            .collect();
        entries.extend(tracks.chapters.iter().map(|chapter| place(chapter.name.clone(), chapter.at)));
        if entries.is_empty() {
            let item = MenuItem {
                key: Some(Shortcut::Colour(Colour::Red)),
                ..MenuItem::entry(self.text("moviebrowser.book_add"))
            };
            entries.push((item, film.path.is_some().then_some(Order::AddMark)));
            if film.path.is_some() {
                let skip = if film.skip_from.is_some() { "films.skip_to" } else { "films.skip_from" };
                let here = [(Here::Skip, skip), (Here::Start, "films.start_here"), (Here::End, "films.end_here")];
                entries.extend(here.map(|(what, text)| (MenuItem::entry(self.text(text)), Some(Order::Here(what)))));
            }
            entries.extend(self.marks_of(info).into_iter().map(|(name, at)| place(name, at)));
        }
        let title = self.text("moviebrowser.book_head").to_owned();
        self.show_choice(&title, entries, 0)
    }

    /// Where a recording can be started from, but for its beginning.
    pub(super) fn marks_of(&self, info: &MovieInfo) -> Vec<(String, Duration)> {
        let named = |key: &str| self.text(key).trim_end_matches(':').to_owned();
        let mut marks = vec![
            (named("moviebrowser.book_lastmoviestop"), info.stopped_at),
            (named("moviebrowser.book_moviestart"), info.start),
        ];
        let plain = info.bookmarks.iter().filter(|mark| mark.jump == 0);
        marks.extend(plain.map(|mark| (mark.name.clone(), mark.position)));
        marks.into_iter().filter(|(_, at)| *at > 0).map(|(name, at)| (name, seconds(at))).collect()
    }

    /// Marks something at the place where the film is.
    pub(super) fn mark_here(&mut self, what: Here) -> Vec<Effect> {
        let Some(film) = &mut self.film else { return Vec::new() };
        let at = film.at.as_secs().max(1) as u32;
        let edit = match what {
            Here::Start => Edit::Number(Number::Start, at),
            Here::End => Edit::Number(Number::End, at),
            Here::Skip => {
                let Some(from) = film.skip_from.take() else {
                    film.skip_from = Some(at);
                    return self.show_bar();
                };
                let (from, to) = (from.min(at), from.max(at));
                if to - from < SHORTEST_SKIP {
                    return self.tell_of("films.skip_short");
                }
                // it was seen just now
                film.marks_off = film.marks_off.max(film.at);
                return self.put_mark(Bookmark { position: from, jump: (to - from) as i32, name: String::new() });
            }
        };
        // the end is here, and it is to go on nevertheless
        film.marks_off = film.marks_off.max(film.at);
        edit.apply(&mut film.info);
        let Some(path) = film.path.clone() else { return Vec::new() };
        if let Some(entry) = self.library.iter_mut().find(|entry| entry.path == path) {
            edit.apply(entry.info.get_or_insert_default());
        }
        let mut effects = vec![Effect::Film(films::Order::Note(path, Note::Edit(edit)))];
        effects.extend(self.show_bar());
        effects
    }

    pub(super) fn add_mark(&mut self) -> Vec<Effect> {
        let name = self.text("moviebrowser.book_new").to_owned();
        let position = self.film.as_ref().map_or(1, |film| film.at.as_secs().max(1) as u32);
        self.put_mark(Bookmark { position, jump: 0, name })
    }

    fn put_mark(&mut self, mark: Bookmark) -> Vec<Effect> {
        let full = self.film.as_ref().is_some_and(|film| film.info.bookmarks.len() >= MAX_BOOKMARKS);
        if full {
            let text = self.text("movieplayer.toomanybookmarks").to_owned();
            return self.tell(&text);
        }
        let Some(film) = &mut self.film else { return Vec::new() };
        film.info.add_bookmark(mark.clone());
        let Some(path) = film.path.clone() else { return Vec::new() };
        if let Some(entry) = self.library.iter_mut().find(|entry| entry.path == path) {
            entry.info.get_or_insert_default().add_bookmark(mark.clone());
        }
        let mut effects = vec![Effect::Film(films::Order::Note(path, Note::Mark(mark)))];
        effects.extend(self.show_bar());
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presses_lead_further() {
        let seconds: Vec<_> = (0..9).map(|n| jump_length(n, &JUMPS).as_secs()).collect();
        assert_eq!(seconds, [0, 10, 30, 60, 180, 300, 600, 1200, 1800]);
    }
}
