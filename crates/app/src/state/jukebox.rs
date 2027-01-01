//! Music and the stations of the internet: a list of titles, and the player that goes through it.

use super::media::MediaOrder;
use super::quick::Order;
use super::setup::Words;
use super::shelves::next_with_letter;
use super::{Content, Effect, State};
use crate::films::{self, Film, News};
use crate::media::{INSIDE, Job, Kind, Source, Track};
use nn_config::table;
use nn_ui::{Action, Beside, Colour, Command, ListLook, ListScreen, MenuItem, Row, Side};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

/// How far the keys that wind go.
const STEP: Duration = Duration::from_secs(20);
/// Another digit belongs to the same number.
const NEXT_DIGIT: Duration = Duration::from_secs(2);

#[derive(Default)]
pub(super) struct Jukebox {
    /// Music, and stations.
    titles: [Vec<Track>; 2],
    /// The list that is shown has stations.
    radio: bool,
    on: Option<On>,
    typed: Option<(usize, Instant)>,
    /// The list of stations that was chosen last.
    source: usize,
}

/// The title that is on.
struct On {
    id: u64,
    radio: bool,
    /// Its place in the list; None if it was taken out.
    at: Option<usize>,
    track: Track,
    place: Duration,
    length: Duration,
    stands: bool,
    is_open: bool,
    /// What the file or the station says about itself.
    about: Vec<(String, String)>,
}

/// What others want to know of it.
pub(super) struct Title {
    pub station: String,
    pub name: String,
    /// The two parts of the name, as far as they are known.
    pub title: String,
    pub by: String,
    pub album: String,
    pub genre: String,
    pub stands: bool,
    pub place: Duration,
    pub length: Duration,
}

impl On {
    fn says(&self, name: &str) -> &str {
        let found = self.about.iter().find(|(key, _)| key.eq_ignore_ascii_case(name));
        found.map_or("", |(_, value)| value.trim())
    }
}

/// Minutes and seconds, with the hours if there are some.
pub(super) fn clock(time: Duration) -> String {
    match time.as_secs() {
        seconds @ 3600.. => super::player::clock(Duration::from_secs(seconds)),
        seconds => format!("{}:{:02}", seconds / 60, seconds % 60),
    }
}

/// The cover of a file: a picture of its name, or that of its folder.
fn picture_beside(file: &Path) -> Option<String> {
    let of_folder = ["folder", "cover", "front"].map(|name| file.with_file_name(name));
    let names = std::iter::once(file.with_extension("")).chain(of_folder);
    let mut files = names.flat_map(|name| {
        ["jpg", "jpeg", "png"].map(|ending| {
            let mut path = name.clone().into_os_string();
            path.push(".");
            path.push(ending);
            PathBuf::from(path)
        })
    });
    files.find(|path| path.is_file())?.into_os_string().into_string().ok()
}

/// Puts them into another order; `seed` makes the difference.
pub(super) fn shuffle<T>(list: &mut [T], mut seed: u64) {
    for at in (1..list.len()).rev() {
        // splitmix64
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = (seed ^ (seed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        list.swap(at, ((mixed ^ (mixed >> 31)) % (at as u64 + 1)) as usize);
    }
}

impl State {
    pub(super) fn show_music(&mut self, radio: bool) -> Vec<Effect> {
        let look = ListLook { beside: true, video: true, below: true, numbers: true, event_right: true, icons: true };
        let mut screen = ListScreen::new(self.skin.clone(), self.profile.clone(), self.size, look);
        screen.set_clock(self.clock());
        self.media.jukebox.radio = radio;
        let mut effects = self.push(Content::Music(Box::new(screen)));
        self.fill_music();
        if radio && self.titles().is_empty() {
            let own = self.config.as_ref().map(|dir| dir.join("radio-favorites.xml")).filter(|path| path.is_file());
            effects.extend(own.map(|path| self.load_stations(Source::File(path))).unwrap_or_default());
        }
        effects
    }

    /// Those of the list that is shown.
    pub(super) fn titles(&self) -> &[Track] {
        &self.media.jukebox.titles[usize::from(self.media.jukebox.radio)]
    }

    fn titles_mut(&mut self) -> &mut Vec<Track> {
        &mut self.media.jukebox.titles[usize::from(self.media.jukebox.radio)]
    }

    pub(super) fn jukebox_plays(&self) -> bool {
        self.media.jukebox.on.is_some()
    }

    pub(super) fn title_runs(&self) -> bool {
        self.media.jukebox.on.as_ref().is_some_and(|on| on.is_open && !on.stands)
    }

    /// Whether it is open, its place, its length and whether it stands, if it is on.
    pub(super) fn title_with(&self, id: u64) -> Option<(bool, Duration, Duration, bool)> {
        let on = self.media.jukebox.on.as_ref().filter(|on| on.id == id)?;
        Some((on.is_open, on.place, on.length, on.stands))
    }

    /// It does not play any more.
    pub(super) fn take_title_out(&mut self, address: &str) {
        let titles = &mut self.media.jukebox.titles[0];
        if let Some(at) = titles.iter().rposition(|track| track.address == address) {
            titles.remove(at);
            self.fill_music();
        }
    }

    pub(super) fn title_playing(&self) -> Option<Title> {
        let on = self.media.jukebox.on.as_ref()?;
        let (artist, title) = (on.says("artist"), on.says("title"));
        let heard = match (artist.is_empty(), title.is_empty()) {
            (false, false) => format!("{artist} - {title}"),
            (true, false) => title.to_owned(),
            _ => on.says("icy-title").to_owned(),
        };
        let station = if on.radio { on.track.name.clone() } else { String::new() };
        let name = if heard.is_empty() && !on.radio { self.full_name(&on.track) } else { heard };
        let (album, genre) = (on.says("album").to_owned(), on.says("genre").to_owned());
        let or = |said: &str, known: &str| if said.is_empty() { known } else { said }.to_owned();
        let (title, by) = (or(title, &on.track.name), or(artist, &on.track.by));
        Some(Title { station, name, title, by, album, genre, stands: on.stands, place: on.place, length: on.length })
    }

    fn music(&mut self) -> Option<&mut ListScreen> {
        self.layers.iter_mut().rev().find_map(|layer| match &mut layer.content {
            Content::Music(screen) => Some(&mut **screen),
            _ => None,
        })
    }

    /// The title in the list that is on.
    fn running(&self) -> Option<usize> {
        self.media.jukebox.on.as_ref().filter(|on| on.radio == self.media.jukebox.radio)?.at
    }

    fn full_name(&self, track: &Track) -> String {
        if track.by.is_empty() {
            return track.name.clone();
        }
        match self.settings.get(table::AUDIOPLAYER_DISPLAY) {
            0 => format!("{}, {}", track.by, track.name),
            _ => format!("{}, {}", track.name, track.by),
        }
    }

    pub(super) fn fill_music(&mut self) {
        let running = self.running();
        let radio = self.media.jukebox.radio;
        let on = self.media.jukebox.on.as_ref();
        let lead = if on.is_some_and(|on| on.stands) { "mp_pause" } else { "mp_play" };
        let row = |(at, track): (usize, &Track)| Row {
            number: at as u32 + 1,
            name: self.full_name(track),
            event: if track.length.is_zero() { String::new() } else { clock(track.length) },
            marked: Some(at) == running,
            lead: (Some(at) == running).then_some(lead),
            symbols: if radio && self.taping(&track.address).is_some() { vec!["marker_record"] } else { Vec::new() },
            ..Row::default()
        };
        let mut rows: Vec<_> = self.titles().iter().enumerate().map(row).collect();
        let command = |name: &str, key: &str| Command::new(name, self.text(key));
        let mut commands = Vec::new();
        let is_empty = rows.is_empty();
        if is_empty {
            rows.push(Row { name: self.text("media.empty").to_owned(), dimmed: true, ..Row::default() });
        } else {
            commands.push(command("remove", "audioplayer.delete").on(Colour::Red));
        }
        commands.push(if radio {
            command("favourites", "audioplayer.add_fav").on(Colour::Green)
        } else {
            command("add", "audioplayer.add").on(Colour::Green)
        });
        if !is_empty {
            commands.push(command("clear", "audioplayer.deleteall").on(Colour::Yellow));
        }
        if radio {
            commands.push(command("stations", "audioplayer.load_radio_stations").on(Colour::Blue));
        } else if !is_empty {
            commands.push(command("shuffle", "audioplayer.shuffle").on(Colour::Blue));
        }
        if on.is_some() {
            commands.push(command("pause", if lead == "mp_pause" { "audioplayer.play" } else { "audioplayer.pause" }));
            commands.push(command("stop", "audioplayer.stop"));
            commands.push(command("running", "audioplayer.playing"));
        }
        if !is_empty && !radio {
            commands.push(command("save", "audioplayer.save_playlist"));
        }
        if !is_empty && radio {
            commands.push(command("record", "radio.record"));
        }
        let title = self.text(if radio { "inetradio.name" } else { "audioplayer.head" }).to_owned();
        let (confirm, options) = (self.text("audioplayer.play").to_owned(), self.text("action.options").to_owned());
        let confirm = if is_empty { String::new() } else { confirm };
        if let Some(screen) = self.music() {
            let selected = screen.selected();
            screen.set_title(title);
            screen.set_rows(rows);
            screen.select(selected);
            screen.set_commands(confirm, options, commands);
        }
        self.fill_title();
    }

    /// What is said about the title that is on.
    /// The title that is on, or what the station says it plays.
    pub(super) fn music_on(&self) -> Option<String> {
        let on = self.media.jukebox.on.as_ref()?;
        let says = on.says("icy-title");
        Some(if says.is_empty() { self.full_name(&on.track) } else { says.to_owned() })
    }

    pub(super) fn cover_on(&mut self) -> Option<std::path::PathBuf> {
        let on = self.media.jukebox.on.as_ref()?;
        let (logo, station) = (on.track.logo.clone(), on.radio.then(|| on.track.name.clone()));
        // one of ours stands in until that of the station is there
        self.picture_of(&logo).0.or_else(|| self.logos.of_station(&station?))
    }

    fn fill_title(&mut self) {
        let mut lines = nn_ui::Below::default();
        let mut about = String::new();
        if let Some(on) = &self.media.jukebox.on {
            let number = on.at.map_or(String::new(), |at| format!("{}. ", at + 1));
            let time = if on.length.is_zero() {
                clock(on.place)
            } else {
                format!("{} / {}", clock(on.place), clock(on.length))
            };
            lines[0] = (number + &self.full_name(&on.track), if on.is_open { time } else { String::new() });
            // stations send what they play in one line
            let now = if self.settings.get(table::AUDIOPLAYER_ENABLE_SC_METADATA) { on.says("icy-title") } else { "" };
            let of =
                |names: &[&str]| names.iter().map(|name| on.says(name)).find(|text| !text.is_empty()).unwrap_or("");
            lines[1].0 = if now.is_empty() { of(&["album", "icy-description"]) } else { now }.to_owned();
            lines[2].0 = of(&["genre", "icy-genre"]).to_owned();
            let rate = of(&["icy-br"]);
            lines[2].1 = if rate.is_empty() { of(&["date", "year"]).to_owned() } else { format!("{rate} kbit/s") };
            if !on.is_open {
                lines[1] = (self.text("plugins.wait").to_owned(), String::new());
            }
            of(&["lyrics", "unsyncedlyrics", "comment"]).clone_into(&mut about);
        }
        let logo = self.cover_on().map(|path| (path, Side::Right));
        if let Some(screen) = self.music() {
            screen.set_below(lines);
            screen.set_beside(Beside::Text(about));
            screen.set_logo(logo);
        }
    }

    // --- playing ---

    pub(super) fn play_title(&mut self, at: usize) -> Vec<Effect> {
        let radio = self.media.jukebox.radio;
        let Some(mut track) = self.titles().get(at).cloned() else { return Vec::new() };
        if track.logo.is_empty() && !track.is_remote() {
            track.logo =
                picture_beside(Path::new(&track.address)).unwrap_or_else(|| format!("{INSIDE}{}", track.address));
        }
        let mut effects = self.leave_tv();
        self.films += 1;
        if self.media.jukebox.on.is_none() {
            self.music_begins();
        }
        effects.extend(self.picture_of(&track.logo).1);
        let film = Film { address: track.address.clone(), tells: true, ..Film::default() };
        self.media.jukebox.on = Some(On {
            id: self.films,
            radio,
            at: Some(at),
            length: track.length,
            track,
            place: Duration::ZERO,
            stands: false,
            is_open: false,
            about: Vec::new(),
        });
        effects.push(Effect::Film(films::Order::Open(self.films, film)));
        self.fill_music();
        effects.push(Effect::Draw);
        effects
    }

    pub(super) fn stop_music(&mut self) -> Vec<Effect> {
        if self.media.jukebox.on.take().is_none() {
            return Vec::new();
        }
        self.fill_music();
        vec![Effect::Film(films::Order::Close)]
    }

    /// The title so many further on.
    fn play_beside(&mut self, by: isize) -> Vec<Effect> {
        let count = self.titles().len();
        let Some(at) = self.running().filter(|_| count > 0) else { return Vec::new() };
        let to = (at as isize + by).rem_euclid(count as isize) as usize;
        self.mark_title(to);
        self.play_title(to)
    }

    fn mark_title(&mut self, at: usize) {
        self.music().into_iter().for_each(|screen| screen.select(at));
    }

    /// None if it is not about music.
    pub(super) fn music_news(&mut self, id: u64, news: &News) -> Option<Vec<Effect>> {
        let on = self.media.jukebox.on.as_mut().filter(|on| on.id == id)?;
        let shows = matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Music(_)));
        let draw = || if shows { vec![Effect::Draw] } else { Vec::new() };
        match news {
            News::Opened(..) => on.is_open = true,
            News::At(_, at, length) => {
                // of a station that is only what has been loaded
                let length = if on.radio { &Duration::ZERO } else { length };
                let is_same = at.as_secs() == on.place.as_secs() && on.length == *length;
                (on.place, on.length) = (*at, *length);
                if is_same {
                    return Some(Vec::new());
                }
                // the list learns how long it is
                if let Some(track) = on.at.and_then(|at| self.media.jukebox.titles[usize::from(on.radio)].get_mut(at))
                    && track.length.as_secs() != length.as_secs()
                {
                    track.length = *length;
                    self.fill_music();
                }
                self.fill_title();
                return Some(draw());
            }
            News::About(_, about) => {
                on.about.clone_from(about);
                let (name, by) = (on.says("title").to_owned(), on.says("artist").to_owned());
                if !name.is_empty() && !on.radio {
                    (on.track.name, on.track.by) = (name, by);
                    let track = on.at.and_then(|at| self.media.jukebox.titles[0].get_mut(at));
                    track
                        .into_iter()
                        .for_each(|track| (track.name, track.by) = (on.track.name.clone(), on.track.by.clone()));
                }
            }
            News::Ended(_) => return Some(self.title_ended()),
            News::Failed(_, why) => {
                let name = on.track.name.clone();
                let text = format!("{name}\n{}\n{why}", self.text("films.not_played"));
                let mut effects = self.stop_music();
                effects.extend(self.tell(text.trim_end()));
                return Some(effects);
            }
            News::Closed(_) => {}
        }
        self.fill_music();
        Some(draw())
    }

    fn title_ended(&mut self) -> Vec<Effect> {
        let repeats = self.settings.get(table::AUDIOPLAYER_REPEAT_ON);
        let Some(on) = &self.media.jukebox.on else { return Vec::new() };
        if self.is_cast(on.id) {
            let mut effects = self.stop_music();
            self.cast_is_over();
            effects.push(Effect::Draw);
            return effects;
        }
        let count = self.media.jukebox.titles[usize::from(on.radio)].len();
        let next = on.at.map_or(0, |at| at + 1);
        let next = if next < count { Some(next) } else { (repeats && count > 0).then_some(0) };
        let Some(next) = next.filter(|_| !on.radio) else {
            let mut effects = self.stop_music();
            effects.push(Effect::Draw);
            return effects;
        };
        // it may run on while the viewer looks for something else
        let radio = std::mem::replace(&mut self.media.jukebox.radio, false);
        if self.settings.get(table::AUDIOPLAYER_FOLLOW) {
            self.mark_title(next);
        }
        let effects = self.play_title(next);
        self.media.jukebox.radio = radio;
        effects
    }

    pub(super) fn pause_music(&mut self) -> Vec<Effect> {
        let Some(on) = &mut self.media.jukebox.on else { return Vec::new() };
        on.stands = !on.stands;
        let speed = i32::from(!on.stands);
        self.fill_music();
        vec![Effect::Film(films::Order::Speed(speed)), Effect::Draw]
    }

    fn seek_music(&mut self, forward: bool) -> Vec<Effect> {
        let Some(on) = self.media.jukebox.on.as_mut().filter(|on| on.is_open && !on.length.is_zero()) else {
            return Vec::new();
        };
        let to = if forward { on.place + STEP } else { on.place.saturating_sub(STEP) };
        self.go_to_in_title(to)
    }

    pub(super) fn go_to_in_title(&mut self, to: Duration) -> Vec<Effect> {
        let Some(on) = self.media.jukebox.on.as_mut().filter(|on| on.is_open && !on.length.is_zero()) else {
            return Vec::new();
        };
        if to >= on.length {
            return self.title_ended();
        }
        on.place = to;
        self.fill_title();
        vec![Effect::Film(films::Order::Seek(to)), Effect::Draw]
    }

    // --- the list ---

    /// Titles for the end of the list.
    pub(super) fn add_titles(&mut self, tracks: Vec<Track>, plays: bool) -> Vec<Effect> {
        let mut effects = Vec::new();
        if matches!(self.layers.last().map(|layer| &layer.content), Some(Content::Disk(_))) {
            effects.extend(self.pop());
        }
        let first = self.titles().len();
        self.titles_mut().extend(tracks);
        self.fill_music();
        self.mark_title(first);
        effects.push(Effect::Draw);
        if plays {
            effects.extend(self.play_title(first));
        }
        effects
    }

    /// Those of a media server, instead of what is in the list.
    pub(super) fn play_these(&mut self, tracks: Vec<Track>, at: usize) -> Vec<Effect> {
        self.media.jukebox.titles[0] = tracks;
        let mut effects = self.show_music(false);
        self.mark_title(at);
        effects.extend(self.play_title(at));
        effects
    }

    pub(super) fn choose_title(&mut self, index: usize) -> Vec<Effect> {
        if self.running() == Some(index) { self.pause_music() } else { self.play_title(index) }
    }

    pub(super) fn music_command(&mut self, name: &str) -> Vec<Effect> {
        let selected = self.music().map_or(0, |screen| screen.selected());
        match name {
            "remove" if selected < self.titles().len() => {
                self.titles_mut().remove(selected);
                let radio = self.media.jukebox.radio;
                if let Some(on) = self.media.jukebox.on.as_mut().filter(|on| on.radio == radio) {
                    on.at = on.at.filter(|at| *at != selected).map(|at| at - usize::from(at > selected));
                }
            }
            "clear" => {
                let effects = self.stop_music();
                self.titles_mut().clear();
                self.fill_music();
                return [effects, vec![Effect::Draw]].concat();
            }
            "shuffle" => {
                let running = self.running();
                let titles = self.titles_mut();
                if let Some(at) = running {
                    titles.swap(0, at);
                }
                let from = usize::from(running.is_some());
                let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
                shuffle(titles.get_mut(from..).unwrap_or_default(), now.as_nanos() as u64);
                self.media.jukebox.on.iter_mut().filter(|_| running.is_some()).for_each(|on| on.at = Some(0));
                self.mark_title(0);
            }
            "add" => return self.show_disk(Some(Kind::Music)),
            "favourites" => {
                let own = self.config.as_ref().map(|dir| dir.join("radio-favorites.xml"));
                return own.map(|path| self.load_stations(Source::File(path))).unwrap_or_default();
            }
            "stations" => return self.show_station_lists(),
            "pause" => return self.pause_music(),
            "stop" => {
                let mut effects = self.stop_music();
                effects.push(Effect::Draw);
                return effects;
            }
            "running" => {
                let at = self.running();
                at.into_iter().for_each(|at| self.mark_title(at));
                return vec![Effect::Draw];
            }
            "save" => return self.write(Words::Playlist),
            "record" if self.media.jukebox.radio => return self.record_station(selected),
            _ => return Vec::new(),
        }
        self.fill_music();
        vec![Effect::Draw]
    }

    /// Beside the music, under the name the viewer has given.
    pub(super) fn save_titles(&mut self, name: &str) -> Vec<Effect> {
        let name = super::manage::file_name(name, ".m3u");
        if name.is_empty() {
            return Vec::new();
        }
        let path = PathBuf::from(self.settings.get(table::NETWORK_NFS_AUDIOPLAYERDIR)).join(name);
        if path.exists() {
            let text = format!("{}\n{}", self.text("audioplayer.playlist_fileoverwrite_msg"), path.display());
            return self.ask(&text, false, Order::Media(MediaOrder::Save(path)));
        }
        self.media_order(MediaOrder::Save(path))
    }

    /// Keys the list itself has no use for.
    pub(super) fn act_on_music(&mut self, action: Action) -> Vec<Effect> {
        match action {
            Action::Left => self.play_beside(-1),
            Action::Right => self.play_beside(1),
            Action::PlayPause if self.running().is_some() => self.pause_music(),
            Action::PlayPause => {
                let at = self.music().map_or(0, |screen| screen.selected());
                self.play_title(at)
            }
            Action::Stop => self.music_command("stop"),
            Action::SeekForward => self.seek_music(true),
            Action::SeekBack => self.seek_music(false),
            Action::Digit(digit) => self.type_title(digit),
            action => self.act_on_sound(action),
        }
    }

    /// Marks the title with this number, or with a letter of the key.
    fn type_title(&mut self, digit: u8) -> Vec<Effect> {
        let count = self.titles().len();
        let typed = self.media.jukebox.typed.take().filter(|(_, until)| Instant::now() < *until);
        let at = if self.settings.get(table::AUDIOPLAYER_SELECT_TITLE_BY_NAME) {
            self.music().and_then(|screen| next_with_letter(screen, digit))
        } else if digit == 0 && typed.is_none() {
            self.running()
        } else {
            let number = typed.map_or(0, |(number, _)| number * 10) + usize::from(digit);
            let number = if number > count { usize::from(digit) } else { number };
            self.media.jukebox.typed = Some((number, Instant::now() + NEXT_DIGIT));
            number.checked_sub(1).filter(|at| *at < count)
        };
        at.into_iter().for_each(|at| self.mark_title(at));
        vec![Effect::Draw]
    }

    // --- stations ---

    pub(super) fn show_station_lists(&mut self) -> Vec<Effect> {
        let own = |name: &str| self.config.as_ref().map(|dir| Source::File(dir.join(name)));
        let lists = [
            ("audioplayer.add_fav", own("radio-favorites.xml")),
            ("audioplayer.add_loc", own("radio-stations.xml")),
            ("audioplayer.add_rb", Some(Source::Directory(self.settings.get(table::LANGUAGE)))),
        ];
        let entries = lists.map(|(name, source)| {
            let there = source.filter(|source| !matches!(source, Source::File(path) if !path.is_file()));
            (MenuItem::entry(self.text(name)), there.map(|source| Order::Media(MediaOrder::Stations(source))))
        });
        self.show_list("audioplayer.load_radio_stations", entries.into(), "media.nothing", self.media.jukebox.source)
    }

    pub(super) fn load_stations(&mut self, source: Source) -> Vec<Effect> {
        self.media.jukebox.source = match &source {
            Source::File(path) => usize::from(path.ends_with("radio-stations.xml")),
            Source::Directory(_) => 2,
        };
        let load = self.ask_media(|id| Job::Stations(id, source));
        let mut effects = self.wait_for_media("audioplayer.load_radio_stations", "audioplayer.receiving_list");
        effects.push(load);
        effects
    }

    pub(super) fn stations_read(&mut self, found: Result<Vec<Track>, String>) -> Vec<Effect> {
        let stations = match found {
            Ok(stations) => stations,
            Err(why) => return self.tell(&why),
        };
        let mut effects = self.stop_music();
        self.media.jukebox.titles[1] = stations;
        self.fill_music();
        self.mark_title(0);
        effects.push(Effect::Draw);
        if self.settings.get(table::INETRADIO_AUTOSTART) && self.media.jukebox.radio {
            effects.extend(self.play_title(0));
        }
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shuffled_titles_are_the_same_ones() {
        let mut list: Vec<_> = (0..50).collect();
        shuffle(&mut list, 7);
        let mut sorted = list.clone();
        sorted.sort_unstable();
        assert!(sorted != list && sorted.into_iter().eq(0..50));
        shuffle::<u8>(&mut [], 1);
    }
}
