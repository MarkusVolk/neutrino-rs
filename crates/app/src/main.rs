//! Neutrino: live TV with guide and infobar, the channel list and Lua plugins.
//! neutrino-rs [--config DIR] [--import DIR] [--data DIR] [--theme NAME] [--profile infrared|dpad|keyboard|FILE] [--channel NAME]
//!               [--plugins DIR] [--plugin FILE] [--no-web]
//! --config is its own directory; what the old program has in --import is copied there at the first start.
//! --no-web leaves the web server off, which otherwise is on as its nhttpd.conf says.
//! SIGUSR1 writes what the TV shows to /tmp/neutrino-rs.ppm.

mod assistant;
mod boxes;
mod browser;
mod copies;
mod covers;
mod display;
mod drives;
mod films;
mod games;
mod guide;
mod guide_scan;
mod keys;
mod loads;
mod logos;
mod media;
mod network;
mod online;
mod others;
mod plugins;
mod programs;
mod reading;
mod recorder;
mod remote;
mod resolver;
mod state;
mod stills;
mod streaming;
mod sysinfo;
mod system;
mod tuner;
mod update;
mod upnp;
mod webchannels;
mod webserver;
mod zone;

use crate::state::reception::{self, Reception};
use browser::Browser;
use films::Films;
use guide::{Guide, News};
use nn_config::{Settings, look, table};
use nn_dvb::ait::{AitWatch, App};
use nn_dvb::allocate::Use;
use nn_dvb::edit::Bouquets;
use nn_dvb::memory::LastChannels;
use nn_dvb::psi::{Demux, Pmt};
use nn_dvb::watch::PmtWatch;
use nn_dvb::webchannels::WebList;
use nn_dvb::{ChannelId, Lists, TransponderId, TunerId, zap};
use nn_hal::{Cec, CecRequest, Hal, Input, KeyEvent, KeyState};
use nn_locale::Texts;
use nn_scan::BoxTuner;
use nn_script::{Plugin, Shell};
use nn_terminal::{Keyboard, Press};
use nn_text::radiotext::RadioText;
use nn_text::teletext::Received;
use nn_text::{Cue, Pts};
use nn_ui::farewell::{self, Farewell};
use nn_ui::greeting::{self, Greeting};
use nn_ui::pictures::Wanted;
use nn_ui::{Canvas, CellFont, Fonts, Icons, Profile, Skin};
use nn_web::tv::Shot;
use plugins::Plugins;
use programs::Programs;
use reading::{Caption, Reading, Subtitles};
use recorder::Recorder;
use remote::picture::{Capture, shown};
use resolver::Resolver;
use signal_hook::consts::{SIGINT, SIGTERM, SIGUSR1};
use state::about;
use state::hbbtv::{self, BrowserOrder};
use state::manage::{self, ManageJob, ManageNews, ThemeOrder};
use state::scan::{Changed, ScanOrder};
use state::teletext::Teletext;
use state::{Effect, Exit, Look, Moment, Schedule, State, Voices};
use std::collections::HashMap;
use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use system::Scripts;
use tuner::{Failure, Tuned, Tuner, Zap};

const DEFAULT_THEME: &str = "Next Generation";
/// What the viewer has changed about the keys.
const OWN_KEYS: &str = "keys.conf";
/// Those the viewer has made.
const OWN_THEMES: &str = "/var/tuxbox/themes";
/// The clock of a held picture and what was read of it differ by so much at most.
const BUFFER_SLACK: Duration = Duration::from_secs(1);
const SCREENSHOT: &str = "/tmp/neutrino-rs.ppm";

enum Event {
    Key(KeyEvent),
    Tuned(Tuned),
    /// The zap with this number has other tracks now.
    Tables(u64, ChannelId, zap::Known),
    /// The same for the small picture.
    PipTables(u64, TunerId, Pmt),
    /// What the zap remembered of the channel is no longer so.
    WrongTables(u64, ChannelId),
    /// The applications of the zap with this number.
    Apps(u64, Vec<App>),
    /// This transponder was compared with its stored channels, and whether they are others now.
    Services(TransponderId, bool),
    /// From the application with this number.
    Browser(u64, browser::News),
    /// What the command with this number has found out for a page.
    Resolved(u64, String),
    News(News),
    Recording(recorder::News),
    Film(films::News),
    WebList(webchannels::News),
    Found(films::Found),
    Recorded(state::series::Wants, Vec<nn_timer::Recorded>),
    /// It could not be deleted, and why.
    NotDeleted(String),
    Cut(films::Cut),
    Loaded(loads::News),
    Others(others::News),
    /// From the conversation with this number.
    Assistant(u64, assistant::News),
    /// What the name of a host leads to, asked for a zap.
    Name(u64, String, resolver::Name),
    /// A recording has a cover now.
    Covered,
    /// Subtitles, with the number of their track.
    Caption(u64, Cue<Caption>),
    /// The addresses of the boxes that share their tuners.
    Boxes(Vec<String>),
    /// Somebody wants a channel, or no longer.
    Stream(streaming::News),
    /// From the radio station, with the number of the reading.
    RadioText(u64, RadioText),
    /// What is new in the teletext of this PID.
    Pages(u16, Vec<Received>),
    /// A plugin wants something.
    Plugin,
    /// On a whole keyboard, while text is wanted.
    Typed(Press),
    /// The web server wants something.
    Ask(remote::Job),
    /// From the program that has the display.
    Program(programs::News),
    /// From the channel search.
    Scan(nn_scan::Message),
    /// The TV set wants something.
    Cec(CecRequest),
    /// A search for games is over.
    Games(games::Library),
    Cover(games::News),
    /// None if it cannot be read.
    Picture(Wanted, Option<nn_ui::Image>),
    Still(stills::Wanted, Option<nn_ui::Image>),
    Drives(drives::News),
    Update(update::News),
    Media(media::News),
    /// About copies of the settings.
    Managed(ManageNews),
    /// The files are those of a copy now.
    Restored,
    Network(network::News),
    /// The web server has ended, to start anew.
    WebStopped,
    Screenshot,
    Quit,
}

#[derive(Default)]
struct RadioReading {
    /// Tells its texts from those of the one before.
    serial: u64,
    /// Tuner, PID, and whether it is LATM.
    source: Option<(nn_dvb::TunerId, u16, bool)>,
    /// Ends with this.
    reading: Option<Reading>,
}

struct Options {
    config: PathBuf,
    import: PathBuf,
    data: PathBuf,
    /// Instead of the one of the settings.
    theme: Option<String>,
    profile: String,
    channel: Option<String>,
    plugins: Option<PathBuf>,
    plugin: Option<PathBuf>,
    web: bool,
}

impl Options {
    fn parse() -> Result<Self, String> {
        let mut o = Self {
            config: "/etc/neutrino/config-rs".into(),
            import: "/etc/neutrino/config".into(),
            data: "/usr/share/tuxbox".into(),
            theme: None,
            profile: "infrared".into(),
            channel: None,
            plugins: None,
            plugin: None,
            web: true,
        };
        let mut args = std::env::args().skip(1);
        while let Some(name) = args.next() {
            let mut value = || args.next().ok_or(format!("{name} needs a value"));
            match name.as_str() {
                "--config" => o.config = value()?.into(),
                "--import" => o.import = value()?.into(),
                "--data" => o.data = value()?.into(),
                "--theme" => o.theme = Some(value()?),
                "--profile" => o.profile = value()?,
                "--channel" => o.channel = Some(value()?),
                "--plugins" => o.plugins = Some(value()?.into()),
                "--plugin" => o.plugin = Some(value()?.into()),
                "--no-web" => o.web = false,
                _ => return Err(format!("unknown option {name}")),
            }
        }
        Ok(o)
    }
}

/// The small picture.
struct Pip {
    /// Of the request for its tuner.
    serial: u64,
    begun: Instant,
    /// There was a picture.
    is_seen: bool,
    video: Option<(u16, nn_hal::VideoCodec)>,
    /// Who looks for changes of its tracks.
    _watch: Option<PmtWatch>,
}

struct Program {
    keeper: Option<drives::Keeper>,
    displays: display::Displays,
    /// When they were told last.
    told: Instant,
    /// Goes first, as the tuners have to stay until all is written.
    recorder: Recorder,
    loads: loads::Loads,
    /// The numbers of the recordings, and of what they asked of the tuners.
    recorded: HashMap<u32, u64>,
    config: PathBuf,
    /// Goes before the Hal.
    films: Films,
    /// The number of the film that has the video, and the channel that waits for it.
    film: Option<u64>,
    after_film: Option<ChannelId>,
    /// The lists of web channels from the network.
    loaded: webchannels::Loaded,
    /// Where films are looked for, and whether that is going on.
    film_dirs: Vec<PathBuf>,
    finding: bool,
    hal: Hal,
    /// Where the texts are.
    locales: [PathBuf; 2],
    state: State,
    plugins: Plugins,
    /// None: where the system has them.
    plugin_folder: Option<PathBuf>,
    programs: Programs,
    /// The descriptions of the emulators, and the games played last.
    systems: PathBuf,
    recent: PathBuf,
    /// The icons of the menus.
    icons: PathBuf,
    /// Where the files of the program are.
    data: PathBuf,
    started: Instant,
    load: sysinfo::Load,
    covers: games::Covers,
    covers_of_films: covers::Worker,
    /// Looks for advertisements.
    marker: covers::Marker,
    cutter: films::Cutter,
    /// The recordings that run, by their numbers.
    covered: HashMap<u32, PathBuf>,
    pictures: nn_pictures::Reader,
    stills: stills::Finder,
    /// While text is wanted.
    keyboard: Option<Keyboard>,
    /// Goes before the tuners it has.
    scanner: nn_scan::Scanner,
    tuner: Tuner,
    lists: Arc<Lists>,
    /// The same for the web server.
    shown: remote::Shown,
    guide: Guide,
    last: LastChannels,
    zapit: PathBuf,
    sender: Sender<Event>,
    /// The number of the last zap, which may have a tuner.
    live: Option<u64>,
    /// The zap that is on, and who looks for changes of its tracks.
    on: Option<(u64, PmtWatch)>,
    pip: Option<Pip>,
    /// Who reads the applications of the channel.
    apps: Option<AitWatch>,
    /// When to compare a transponder with its stored channels, and who does.
    compared: nn_scan::running::Schedule,
    comparing: Option<nn_epg::read::Task>,
    /// None without a browser.
    browser_setup: Option<browser::Setup>,
    browser: Option<Browser>,
    media: media::Worker,
    resolver: Resolver,
    /// The languages of the world, for the code of ours.
    iso_codes: PathBuf,
    speaker: nn_speech::Speaker,
    guide_scan: guide_scan::GuideScan,
    subtitles: Subtitles,
    teletext: Option<(u16, Reading)>,
    radio_text: RadioReading,
    boxes: boxes::Boxes,
    /// How full the drives were when they were asked.
    used: std::cell::Cell<Option<[Option<u8>; 2]>>,
    /// Channels for other devices. The server is None without a port for it.
    streams: streaming::Streams,
    stream_server: Option<streaming::Server>,
    /// The part of the screen with the picture of the TV, if it is not all of it.
    window: Option<nn_ui::Rect>,
    /// The part of the screen that is used.
    area: nn_ui::Rect,
    /// The zap whose picture is not there yet, and whether the old picture has gone.
    pending: Option<(Zap, bool)>,
    /// What went wrong while something was done for the web server.
    broken: Option<Box<dyn Error>>,
    scripts: Scripts,
    updates: update::Updates,
    networker: network::Networker,
    assistant: assistant::Assistant,
    web: Option<webserver::WebServer>,
    secrets: Arc<Mutex<nn_secrets::Secrets>>,
    /// What the web interface is painted with.
    theme: Arc<Mutex<nn_web::tv::Theme>>,
    /// The files are to stay as they are: they were taken from a copy, or deleted.
    keeps_files: bool,
    /// The picture of the start is on the screen; it leaves when this is set.
    greeting: Option<Arc<AtomicBool>>,
    /// CEC stays off until the box leaves standby, as the TV set is to stay off.
    without_cec: bool,
    exit: Option<Exit>,
}

fn cec(settings: &Settings) -> Cec {
    Cec {
        mode: settings.get(table::HDMI_CEC_MODE) as i32,
        volume: settings.get(table::HDMI_CEC_VOLUME) as i32,
        standby: settings.get(table::HDMI_CEC_STANDBY),
        view: settings.get(table::HDMI_CEC_VIEW_ON),
    }
}

/// Where recordings and other films are.
fn film_dirs(settings: &Settings) -> Vec<PathBuf> {
    let dirs = [table::NETWORK_NFS_RECORDINGDIR, table::NETWORK_NFS_MOVIEDIR].map(|dir| settings.get(dir));
    dirs.into_iter().filter(|dir| !dir.is_empty()).map(PathBuf::from).collect()
}

impl remote::Host for Program {
    fn state(&mut self) -> &mut State {
        &mut self.state
    }

    fn run(&mut self, effects: Vec<Effect>) {
        if let Err(e) = Program::run(self, effects) {
            self.broken = Some(e);
        }
    }

    fn settings(&mut self) -> &mut Settings {
        &mut self.state.settings
    }

    fn settings_changed(&mut self) -> bool {
        self.film_dirs = film_dirs(&self.state.settings);
        self.state.settings_changed();
        if let Some(web) = &self.web {
            web.settings_changed(&self.state.settings);
        }
        self.keep_boot_picture();
        self.state.settings.save().inspect_err(|e| eprintln!("[remote] {e}")).is_ok()
    }

    fn capture(&mut self, shot: Shot) -> Option<Capture> {
        self.end_greeting();
        if self.state.is_away() {
            return None;
        }
        // the OSD is empty behind the page of the browser
        if shot.osd && !shot.video && self.state.has_page() {
            let (bgra, width, _) = self.hal.front()?;
            return Some(Capture { bgra, width, is_clear: true });
        }
        let (pixels, w, h, stride) = self.hal.osd();
        let osd = (&*pixels, w, h, stride);
        let part = if shot.crop { shown(osd) } else { None };
        let (capture, part) = match (shot.osd, shot.video) {
            (true, false) => (Capture::osd(osd), part),
            (true, true) => {
                let (bgra, width, height) = self.hal.screenshot()?;
                let part = part.map(|part| part.scaled((w, h), (width, height)));
                (Capture { bgra, width, is_clear: false }, part)
            }
            // the box only gives them in one
            _ => return None,
        };
        Some(match part {
            Some(part) => capture.cut(part),
            None => capture,
        })
    }

    fn reload_lists(&mut self) -> bool {
        let begun = Instant::now();
        let keeps = self.state.settings.get(table::KEEP_CHANNEL_NUMBERS);
        let lists = match read_lists(&self.zapit, keeps, &self.web_lists()) {
            Ok(lists) => lists,
            Err(e) => {
                eprintln!("[lists] {e}");
                return false;
            }
        };
        if keeps && let Err(e) = keep_numbers(&self.zapit, &lists) {
            eprintln!("[lists] {e}");
        }
        self.lists = lists.clone();
        let programmes = self.guide.programmes(&self.config, &lists, &self.state.settings);
        self.shown.set(&lists, bouquets(&self.zapit).as_ref(), programmes.maps.clone());
        self.state.set_programmes(programmes);
        if let Err(e) = self.tuner.set_lists(lists.clone()) {
            self.broken = Some(e.into());
            return false;
        }
        let effects = self.state.set_lists(lists, self.tuner.reach());
        println!("[lists] read again in {} ms", begun.elapsed().as_millis());
        remote::Host::run(self, effects);
        true
    }

    fn reception(&self) -> Reception {
        let signal = self.state.tuner().and_then(|tuner| nn_dvb::frontend::signal_of(tuner).ok());
        Reception {
            size: self.hal.video_size(),
            is_wide: self.hal.video_is_wide(),
            signal: signal.map(|signal| [signal.strength, signal.snr].map(reception::percent)),
            used: self.state.shows_used().then(|| {
                let ask = || sysinfo::used(self.state.settings.get(table::NETWORK_NFS_RECORDINGDIR).as_ref());
                if self.used.get().is_none() || self.state.may_ask_drives() {
                    self.used.set(Some(ask()));
                }
                self.used.get().unwrap_or_default()
            }),
        }
    }
}

/// Numbers count from one start to the next only if they are written down.
fn keep_numbers(zapit: &Path, lists: &Lists) -> nn_dvb::Result<()> {
    if !lists.channels.is_empty() {
        let mut services = nn_dvb::edit::Services::load(zapit)?;
        services.set_numbers(lists);
        services.save(zapit)?;
        nn_dvb::edit::save_web_numbers(zapit, lists)?;
    }
    Ok(())
}

/// As the files have them, also those the lists leave out.
fn bouquets(zapit: &Path) -> Option<Bouquets> {
    Bouquets::load(zapit).inspect_err(|e| eprintln!("[lists] {e}")).ok()
}

fn read_lists(zapit: &Path, keep_numbers: bool, web: &[WebList]) -> nn_dvb::Result<Arc<Lists>> {
    let lists = nn_dvb::lists::load_with(zapit, keep_numbers, web)?;
    for problem in &lists.problems {
        eprintln!("[lists] left out: {problem}");
    }
    Ok(Arc::new(lists))
}

impl Program {
    fn web_lists(&self) -> Vec<WebList> {
        self.loaded.read(&webchannels::wanted(&self.state.settings, self.boxes.hosts()))
    }

    /// Has those of the network loaded.
    fn load_web_lists(&mut self) -> std::io::Result<()> {
        let sender = self.sender.clone();
        self.loaded.load(&webchannels::wanted(&self.state.settings, self.boxes.hosts()), move |news| {
            let _ = sender.send(Event::WebList(news));
        })
    }

    fn run(&mut self, mut effects: Vec<Effect>) -> Result<(), Box<dyn Error>> {
        // before what is to play now needs the memory
        if self.pip.is_some() && !self.state.pip_fits() {
            self.close_pip();
            effects.extend(self.state.pip_gone());
        }
        for effect in effects {
            match effect {
                Effect::Zap(channel) if self.film.is_some() => self.after_film = Some(channel),
                Effect::Film(order) => {
                    if let films::Order::Open(id, _) = &order {
                        self.leave_live();
                        self.film = Some(*id);
                    }
                    self.films.order(order);
                }
                Effect::FindFilms(known) => self.find_films(known)?,
                Effect::Still(wanted) => {
                    let found = self.sender.clone();
                    self.stills.find(wanted, move |wanted, image| drop(found.send(Event::Still(wanted, image))))?;
                }
                Effect::FetchCover(movie, begins) => self.fetch_cover(movie, begins),
                Effect::FindRecorded(wants) => {
                    let dir = self.state.settings.get(table::NETWORK_NFS_RECORDINGDIR).into();
                    let sender = self.sender.clone();
                    std::thread::Builder::new().name("find recorded".into()).spawn(move || {
                        let recorded = films::recorded(dir).unwrap_or_else(|e| {
                            eprintln!("[timer] {e}");
                            Vec::new()
                        });
                        let _ = sender.send(Event::Recorded(wants, recorded));
                    })?;
                }
                Effect::DeleteFilm(path) => {
                    let sender = self.sender.clone();
                    let name = path.display().to_string();
                    films::delete(path, move |result| {
                        if let Err(e) = result {
                            let _ = sender.send(Event::NotDeleted(format!("{name}: {e}")));
                        }
                    })?;
                }
                Effect::Assistant(job) => {
                    let effects = self.work_on_assistant(job)?;
                    self.run(effects)?;
                }
                Effect::CheckName(zap, host) => {
                    let sender = self.sender.clone();
                    resolver::check(host, move |host, name| {
                        let _ = sender.send(Event::Name(zap, host, name));
                    })?;
                }
                Effect::DeleteCover(path) => {
                    if let Err(e) = std::fs::remove_file(&path) {
                        eprintln!("[covers] {}: {e}", path.display());
                    }
                    let effects = self.state.cover_changed();
                    self.run(effects)?;
                }
                Effect::Cut(path, way) => {
                    let sender = self.sender.clone();
                    self.cutter.start(path, way, move |news| {
                        let _ = sender.send(Event::Cut(news));
                    })?;
                }
                Effect::StopCut => self.cutter.stop(),
                Effect::Load(id, job) => {
                    self.loads.start(id, *job, nn_record::Options::from_settings(&self.state.settings));
                }
                Effect::StopLoad(id) => self.loads.stop(id),
                Effect::RecordRadio(id, job) => {
                    let sender = self.sender.clone();
                    self.loads.record(id, *job, move |news| {
                        let _ = sender.send(Event::Loaded(news));
                    })?;
                }
                Effect::LookBeside(channel, entry, wanted) => {
                    let sender = self.sender.clone();
                    loads::Loads::look(channel, entry, wanted, move |news| {
                        let _ = sender.send(Event::Loaded(news));
                    })?;
                }
                Effect::DropRecording(id) => {
                    // so that nobody looks for a picture or for breaks
                    if let Some(path) = self.covered.remove(&id) {
                        let _ = std::fs::remove_file(nn_covers::cover_of(&path));
                    }
                    self.recorder.discard(id);
                }
                Effect::Others(mut job) => {
                    self.fill_in_passwords(&mut job);
                    let sender = self.sender.clone();
                    others::start(job, move |news| {
                        let _ = sender.send(Event::Others(news));
                    })?;
                }
                Effect::FindGames(search) => {
                    let sender = self.sender.clone();
                    games::find(search, self.icons.clone(), move |library| {
                        let _ = sender.send(Event::Games(library));
                    })?;
                }
                Effect::SavePlayed(recent) => {
                    if let Err(e) = nn_games::save_recent(&self.recent, &recent) {
                        eprintln!("[games] {}: {e}", self.recent.display());
                    }
                }
                Effect::Covers(order) => {
                    let sender = self.sender.clone();
                    self.covers.order(order, move |news| {
                        let _ = sender.send(Event::Cover(news));
                    })?;
                }
                Effect::Browser(BrowserOrder::Open(id, launch)) => self.open_browser(id, &launch),
                Effect::Browser(BrowserOrder::Say(line)) => {
                    if let Some(browser) = &self.browser {
                        browser.say(&line);
                    }
                }
                Effect::Browser(BrowserOrder::Close) => self.close_browser(),
                Effect::Browser(BrowserOrder::Resolve(id, command)) => {
                    let sender = self.sender.clone();
                    self.resolver.run(command, move |text| {
                        let _ = sender.send(Event::Resolved(id, text));
                    })?;
                }
                Effect::Browser(BrowserOrder::StopResolving) => self.resolver.stop(),
                Effect::LeaveLive => self.leave_live(),
                Effect::Pip(channel) => self.set_pip(channel)?,
                Effect::ReloadSources(all) => {
                    self.load_web_lists()?;
                    if !remote::Host::reload_lists(self)
                        && let Some(e) = self.broken.take()
                    {
                        return Err(e);
                    }
                    if all {
                        self.guide.read_all_guides();
                    }
                }
                Effect::FindStream(wanted) => {
                    let effects = self.plugins.find_stream(*wanted, &mut self.state);
                    self.run(effects)?;
                }
                Effect::Zap(channel) => {
                    self.on = None;
                    self.apps = None;
                    self.subtitles.stop();
                    self.teletext = None;
                    self.guide.leave();
                    let zap = self.tuner.zap(channel)?;
                    self.hal.live_stop(true);
                    self.live = Some(zap.serial);
                    self.pending = Some((zap, self.hal.video_size().is_none()));
                }
                Effect::Play(live) => {
                    // no zap: the tracks of the channel have changed
                    if self.pending.is_none() {
                        self.hal.live_stop(false);
                    }
                    self.hal.live_start(&live);
                    self.hal.set_volume(self.state.loudness());
                }
                Effect::AdFile(text) => {
                    const FILE: &str = "/tmp/adzap.data";
                    let done = match text {
                        Some(text) => std::fs::write(FILE, text),
                        None => std::fs::remove_file(FILE),
                    };
                    if let Err(e) = done
                        && e.kind() != std::io::ErrorKind::NotFound
                    {
                        eprintln!("[adzap] {FILE}: {e}");
                    }
                }
                Effect::Volume(percent) => {
                    self.hal.set_volume(self.state.loudness());
                    self.state.settings.set(table::CURRENT_VOLUME, percent.into());
                }
                Effect::Mute(on) => self.hal.set_mute(on),
                Effect::TvVolume(key) => self.hal.cec_volume(key),
                Effect::VideoMode(mode) => self.hal.set_video_mode(mode as i32),
                Effect::LargeText(on) => self.state.settings.set(table::BIG_FONTS, on),
                Effect::Subtitles(track) => self.read_subtitles(track),
                Effect::Teletext(source) => self.read_teletext(source),
                Effect::Screenshot(path, whole, count) => self.keep_screen(&path, whole, count),
                Effect::SaveTeletext => {
                    if let Err(e) = self.state.teletext().save() {
                        eprintln!("[teletext] {e}");
                    }
                }
                Effect::Standby { on, cec } => self.standby(on, cec),
                Effect::Script(name) => self.scripts.run(name),
                Effect::Exit(exit) => self.exit = Some(exit),
                Effect::Draw | Effect::Clear
                    if self.state.is_in_standby() || self.state.has_page() || self.state.is_away() => {}
                Effect::Draw => {
                    self.draw();
                    self.subtitles.overdrawn();
                }
                Effect::Clear => self.clear(),
                Effect::Record(id, channel) => {
                    let kind = if state::is_shift(id) { Use::Timeshift } else { Use::Recording };
                    let serial = self.tuner.tune(kind, channel)?;
                    self.recorded.insert(id, serial);
                }
                Effect::StopRecording(id) => self.recorder.stop(id),
                Effect::DiscardRecording(id) => self.recorder.discard(id),
                Effect::KeepShift { from, to, from_start } => self.recorder.keep(from, to, from_start),
                Effect::Hold => {
                    let behind = self.hal.live_buffered();
                    let held = self.hal.live_pause(true).then_some(behind);
                    let effects = self.state.live_held(held);
                    self.run(effects)?;
                }
                Effect::GoOn(needed) => {
                    let has_all = self.hal.live_buffered() + BUFFER_SLACK >= needed;
                    let effects = self.state.live_goes_on(has_all && self.hal.live_pause(false));
                    self.run(effects)?;
                }
                Effect::CatchUp => drop(self.hal.live_catch_up()),
                Effect::SaveTimers => {
                    if let Err(e) = self.state.save_timers(&self.config) {
                        eprintln!("[timer] {e}");
                    }
                }
                Effect::Setting(key) => self.setting_changed(&key)?,
                Effect::SaveSettings => {
                    if let Err(e) = self.state.settings.save() {
                        eprintln!("[settings] {e}");
                    }
                    self.keep_boot_picture();
                    if let Some(web) = &self.web {
                        web.settings_changed(&self.state.settings);
                    }
                }
                Effect::StartPlugin(found) => self.start_plugin(&found)?,
                Effect::FindPlugins => self.find_plugins()?,
                Effect::Inquire(kind) => {
                    let effects = match kind {
                        about::Kind::Image => {
                            let info = sysinfo::of_image(&self.data, self.state.language(), &self.hal.version());
                            self.state.image_known(&info)
                        }
                        about::Kind::Box => {
                            let recordings = self.state.settings.get(table::NETWORK_NFS_RECORDINGDIR);
                            let tuners = self.tuner.reach().tuners();
                            let info = sysinfo::of_box(&mut self.load, self.started, &tuners, recordings.as_ref());
                            self.state.box_known(&info)
                        }
                        about::Kind::Channel => self.state.show_reception(),
                    };
                    self.run(effects)?;
                }
                Effect::ReloadLists => {
                    let done = remote::Host::reload_lists(self);
                    let effects = self.state.lists_read(done);
                    self.after_lists(effects)?;
                }
                Effect::SaveBouquets(bouquets) => {
                    let effects = match bouquets.save(&self.zapit, &self.lists) {
                        Ok(()) => {
                            remote::Host::reload_lists(self);
                            Vec::new()
                        }
                        Err(e) => {
                            eprintln!("[bouquets] {e}");
                            self.state.bouquets_not_saved()
                        }
                    };
                    self.after_lists(effects)?;
                }
                Effect::AddFavourite(channel) => self.add_to_bouquet(channel, None)?,
                Effect::AddToBouquet(channel, name) => self.add_to_bouquet(channel, Some(&name))?,
                Effect::NoLongerNew(channels) => {
                    let done = nn_dvb::edit::Services::load(&self.zapit).and_then(|mut services| {
                        if services.no_longer_new(&channels) {
                            services.save(&self.zapit)?;
                        }
                        Ok(())
                    });
                    if let Err(e) = done {
                        eprintln!("[lists] {e}");
                    }
                    remote::Host::reload_lists(self);
                    self.after_lists(Vec::new())?;
                }
                Effect::DeleteChannels { gone_only } => {
                    let deleted = if gone_only {
                        nn_dvb::edit::Services::load(&self.zapit).and_then(|mut services| {
                            services.remove_gone();
                            services.save(&self.zapit)
                        })
                    } else {
                        nn_dvb::edit::delete_all(&self.zapit)
                    };
                    if let Err(e) = &deleted {
                        eprintln!("[lists] {e}");
                    }
                    let done = remote::Host::reload_lists(self) && deleted.is_ok();
                    let effects = self.state.lists_read(done);
                    self.after_lists(effects)?;
                }
                Effect::Drives(job) => {
                    if let Some(keeper) = &self.keeper {
                        keeper.start_job(job);
                    }
                }
                Effect::InitialChannels(dir) => {
                    if let Err(e) = self.take_initial_channels(&dir) {
                        eprintln!("[wizard] {}: {e}", dir.display());
                        let effects = self.state.tell(&e.to_string());
                        self.run(effects)?;
                    }
                }
                Effect::Update(None) => self.updates.stop(),
                Effect::Update(Some(job)) => {
                    let sender = self.sender.clone();
                    self.updates.start(job, move |news| {
                        let _ = sender.send(Event::Update(news));
                    })?;
                }
                Effect::Network(mut job) => {
                    if let network::Job::Volume(network::VolumeJob::Mount { password, .. }) = &mut job {
                        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
                        password.0 = secrets.get(&password.0).unwrap_or_default();
                    }
                    let sender = self.sender.clone();
                    self.networker.start(job, move |news| {
                        let _ = sender.send(Event::Network(news));
                    })?;
                }
                Effect::Web(job) => {
                    let effects = self.work_on_web(job);
                    self.run(effects)?;
                }
                Effect::PairingAnswer(answer) => self.networker.answer(answer),
                Effect::Secret(key, text) => {
                    let kept = self.secrets.lock().unwrap_or_else(PoisonError::into_inner).set(&key, &text.0);
                    if let Err(e) = kept {
                        eprintln!("[start] {key}: {e}");
                        let effects = self.state.tell_of("network.password_not_kept");
                        self.run(effects)?;
                    }
                }
                Effect::Theme(order) => {
                    let effects = self.work_on_theme(order);
                    self.run(effects)?;
                }
                Effect::Keys(text) => {
                    if let Err(e) = nn_config::write(&self.config.join(OWN_KEYS), text.as_bytes(), 0o644) {
                        eprintln!("[keys] {e}");
                    }
                }
                Effect::Manage(job) => {
                    let effects = self.manage(job);
                    self.run(effects)?;
                }
                Effect::Media(job) => {
                    let sender = self.sender.clone();
                    self.media.run(job, move |news| {
                        let _ = sender.send(Event::Media(news));
                    })?;
                }
                Effect::Browse(aim, dir) => {
                    let effects = self.state.show_listing(aim, &state::browse::Listing::read(&dir, aim));
                    self.run(effects)?;
                }
                Effect::Scan(order) => self.scan(order)?,
                Effect::Program(programs::Order::Start { script, args, exit_key }) => {
                    self.clear();
                    self.hal.hand_over(true);
                    nn_hal::trim_memory("a program begins");
                    println!("[program] {}", script.display());
                    let sender = self.sender.clone();
                    let tell = move |news| {
                        let _ = sender.send(Event::Program(news));
                    };
                    if let Err(e) = self.programs.start(script, args, exit_key, tell) {
                        eprintln!("[program] {e}");
                        let _ = self.sender.send(Event::Program(programs::News::Ended(Some(127))));
                    }
                }
                Effect::Program(programs::Order::AskToEnd) => self.programs.end(true),
                Effect::Program(programs::Order::End) => self.programs.end(false),
                Effect::Answer(answer) => self.plugins.answer(answer),
                Effect::AbortPlugin => self.plugins.abort(),
                Effect::Press(key) => self.plugins.press(key),
            }
        }
        if self.state.has_new_marks() {
            self.draw();
            self.subtitles.overdrawn();
        }
        if self.pip.is_some() {
            self.hal.pip_show(self.state.shows_pip());
        }
        let window = self.state.window();
        if std::mem::replace(&mut self.window, window) != window {
            let area = self.state.area();
            self.hal.video_window(window.map(|window| hal_rect(window.moved(area.x, area.y))));
        }
        if self.state.wants_typing() != self.keyboard.is_some() {
            self.keyboard = if self.keyboard.is_none() { self.open_keyboard() } else { None };
            if self.keyboard.is_none() {
                self.hal.type_into(None);
            }
        }
        Ok(())
    }

    /// The lists were read again, and this is for the viewer.
    fn after_lists(&mut self, effects: Vec<Effect>) -> Result<(), Box<dyn Error>> {
        self.run(effects)?;
        self.broken.take().map_or(Ok(()), Err)
    }

    fn open_keyboard(&mut self) -> Option<Keyboard> {
        let sender = self.sender.clone();
        let tell = move |press| {
            let _ = sender.send(Event::Typed(press));
        };
        let opened = if self.hal.is_windowed() {
            Keyboard::of_window(tell).map(|(keyboard, end)| {
                self.hal.type_into(Some(end));
                keyboard
            })
        } else {
            Keyboard::open(tell)
        };
        opened.inspect_err(|e| eprintln!("[keyboard] {e}")).ok()
    }

    /// The box does not send a mode the display cannot show.
    fn tell_boot_loader(&self) {
        let mode = self.state.settings.get(table::VIDEO_MODE);
        if self.hal.video_modes().checked_shr(mode as u32).is_some_and(|modes| modes & 1 != 0) {
            nn_boot::mode::keep(mode);
        }
    }

    /// The boot loader shows the picture of the start in the colours of the theme.
    fn keep_boot_picture(&self) {
        nn_boot::picture::keep(self.data.join("icons/start.jpg"), self.state.tint());
    }

    /// What the state does not see to itself.
    fn setting_changed(&mut self, key: &str) -> Result<(), Box<dyn Error>> {
        if key == table::LANGUAGE.info().key {
            let texts = Texts::load(&self.locales, &self.state.settings.get(table::LANGUAGE))?;
            let effects = self.state.set_texts(Arc::new(texts));
            self.run(effects)?;
            return self.find_plugins();
        }
        if key == table::TIMEZONE.info().key
            && let Err(e) = zone::set(&self.state.settings.get(table::TIMEZONE))
        {
            eprintln!("[time] {e}");
        }
        if look::is_of_theme(key) {
            *self.theme.lock().unwrap_or_else(PoisonError::into_inner) = remote::theme(self.state.theme());
        }
        self.film_dirs = film_dirs(&self.state.settings);
        if key.starts_with("hdmi_cec") {
            self.hal.set_cec(&cec(&self.state.settings));
        }
        if key == table::VIDEO_MODE.info().key {
            self.tell_boot_loader();
        }
        if key == table::AUDIO_OUTPUT.info().key {
            system::choose_output(&self.data, self.state.settings.get(table::AUDIO_OUTPUT));
        }
        if key == table::WEBTV_BOX_TUNERS.info().key {
            self.share_tuners();
            self.load_web_lists()?;
            remote::Host::reload_lists(self);
        }
        if key == table::STREAMING_PORT.info().key {
            self.serve_streams();
        }
        if key.starts_with("video_") {
            self.show_picture();
        }
        if key.starts_with("pip_") {
            self.place_pip();
        }
        if key.starts_with("epg_") {
            self.guide.settings_changed(&self.state.settings);
            self.guide.keep_favourites(&self.config, &self.lists);
        }
        Ok(())
    }

    /// As the settings say how a picture fits the screen.
    fn show_picture(&mut self) {
        let settings = &self.state.settings;
        let format = settings.get(table::VIDEO_FORMAT) as i32;
        self.hal.set_picture(format, settings.get(table::VIDEO_43MODE) as i32);
    }

    /// The browser has the screen from now on.
    fn open_browser(&mut self, id: u64, launch: &hbbtv::Launch) {
        self.end_greeting();
        self.clear();
        self.hal.resize_osd(hbbtv::SIZE.0 as usize, hbbtv::SIZE.1 as usize);
        let display = self.hal.show_source();
        nn_hal::trim_memory("the browser begins");
        let language = remote::language_code(&self.iso_codes, &self.state.settings.get(table::LANGUAGE));
        println!("[hbbtv] {} for {}", launch.url, launch.channel);
        let sender = self.sender.clone();
        let tell = move |news| {
            let _ = sender.send(Event::Browser(id, news));
        };
        let setup = self.browser_setup.as_ref().ok_or(std::io::ErrorKind::NotFound.into());
        match setup.and_then(|setup| Browser::start(setup, launch, &language, display, tell)) {
            Ok(browser) => self.browser = Some(browser),
            Err(e) => {
                eprintln!("[hbbtv] {e}");
                let _ = self.sender.send(Event::Browser(id, browser::News::Gone));
            }
        }
    }

    fn close_browser(&mut self) {
        self.resolver.stop();
        self.browser = None;
        self.hal.end_source();
        self.hal.resize_osd(nn_hal::OSD_SIZE.0, nn_hal::OSD_SIZE.1);
        self.clear();
        println!("[hbbtv] ended");
    }

    /// Reads the applications of the channel that is on, or goes on doing so.
    fn follow_apps(&mut self, serial: u64, demux: Demux, pid: Option<u16>) {
        if self.apps.as_ref().map(AitWatch::pid) == pid {
            return;
        }
        self.apps = None;
        let Some(pid) = pid else { return };
        let sender = self.sender.clone();
        let tell = move |apps| {
            let _ = sender.send(Event::Apps(serial, apps));
        };
        match AitWatch::start(demux, pid, tell) {
            Ok(watch) => self.apps = Some(watch),
            Err(e) => eprintln!("[hbbtv] {e}"),
        }
    }

    fn clear(&mut self) {
        self.state.screen_cleared();
        self.subtitles.overdrawn();
        if self.greeting.is_some() {
            return;
        }
        let (pixels, w, h, _) = self.hal.osd();
        pixels.fill(0);
        self.hal.set_dim(self.state.dim());
        self.hal.blit(nn_hal::Rect { x0: 0, y0: 0, x1: w as i32, y1: h as i32 });
    }

    fn standby(&mut self, on: bool, with_cec: bool) {
        self.end_greeting();
        println!("[power] standby {}", if on { "on" } else { "off" });
        system::mark_standby(on);
        let set = cec(&self.state.settings);
        if on {
            self.leave_live();
            self.clear();
        } else if std::mem::take(&mut self.without_cec) {
            self.hal.set_cec(&set);
        }
        if with_cec {
            self.hal.standby(on);
        } else {
            self.hal.cec_follow(false, false);
            self.hal.standby(on);
            self.hal.cec_follow(set.standby, set.view);
        }
        self.scripts.run(if on { "standby.on" } else { "standby.off" });
        if on {
            nn_hal::trim_memory("standby");
            if let Err(e) = self.state.settings.save() {
                eprintln!("[power] {e}");
            }
            if self.state.settings.get(table::EPG_SAVE_STANDBY) && !self.state.is_recording() {
                self.guide.save_aside();
            }
        }
    }

    /// What the TV set wants, if the settings allow it.
    fn cec_request(&mut self, request: CecRequest) -> Result<(), Box<dyn Error>> {
        let setting = if request == CecRequest::Sleep { table::HDMI_CEC_SLEEP } else { table::HDMI_CEC_WAKEUP };
        if cec(&self.state.settings).mode == 0 || !self.state.settings.get(setting) || !self.hal.cec_holds(request) {
            return Ok(());
        }
        println!("[power] CEC: {request:?}");
        let sleep = request == CecRequest::Sleep;
        let effects = if sleep { self.state.go_to_standby(true) } else { self.state.wake(true) };
        self.run(effects)
    }

    /// Saves all there is. The answer is the status to end with.
    fn end(&mut self, exit: Exit) -> Result<ExitCode, Box<dyn Error>> {
        println!("[power] {exit:?}");
        self.end_greeting();
        self.programs.finish();
        self.plugins.finish(&mut self.state);
        if self.browser.is_some() {
            self.close_browser();
        }
        self.hal.cec_listen(None);
        self.displays.stop();
        let moment = self.moment();
        // what is due now is not to wait for the next start
        self.state.tick(moment);
        let next = self.state.next_start();
        self.state.settings.set(table::SHUTDOWN_TIMER_RECORD_TYPE, next.is_some_and(|wake| wake.for_recording));
        if !self.keeps_files {
            self.state.settings.save()?;
            self.state.save_timers(&self.config)?;
            self.last.save(&self.zapit)?;
            self.state.voices().save(&self.zapit)?;
        }
        self.guide.leave();
        let shares = self.state.settings.shares();
        let save_guide = self.guide.last_save();
        // takes seconds; the guide may be on one of the shares
        let rest = std::thread::spawn(move || {
            save_guide();
            network::unmount_shares(&shares);
        });
        if exit == Exit::PowerOff {
            let is_seen = !self.state.is_in_standby();
            self.leave_live();
            self.clear();
            if is_seen {
                self.say_farewell();
            }
            // the TV set goes off with the box, not when only the program ends
            self.hal.standby(true);
        }
        if exit != Exit::Reboot {
            system::set_next_start(next.map_or(0, |wake| wake.at), moment.now);
        }
        let _ = rest.join();
        self.scripts.run("deepstandby.on");
        Ok(ExitCode::from(system::tell_exit(exit)))
    }

    /// Without its picture the box just goes off.
    fn say_farewell(&mut self) {
        let (_, w, h, _) = self.hal.osd();
        let (path, tint) = (self.data.join("icons/shutdown.jpg"), self.state.tint());
        let mut farewell = match nn_pictures::load_tinted(&path, (w as i32, h as i32), tint) {
            Ok(image) => Farewell::new(image, tint),
            Err(e) => return eprintln!("[power] {}: {e}", path.display()),
        };
        let begin = Instant::now();
        let (mut goes_on, mut drawn) = (true, 0);
        while goes_on {
            paint(&mut self.hal, |canvas| goes_on = farewell.draw(canvas, begin.elapsed()));
            drawn += 1;
            let next = begin + farewell::FRAME * drawn;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        println!("[power] {drawn} pictures in {} ms", begin.elapsed().as_millis());
    }

    /// Whether there is something to see behind the picture of the start, and whether that is gone.
    fn look_after_greeting(&mut self) {
        let Some(may_leave) = &self.greeting else { return };
        if self.state.is_radio() || self.hal.video_size().is_some() {
            may_leave.store(true, Ordering::Relaxed);
        }
        if !self.hal.is_lent() {
            self.end_greeting();
        }
    }

    fn end_greeting(&mut self) {
        if self.greeting.take().is_some() {
            self.hal.take_back();
            self.clear();
            self.keep_boot_picture();
        }
    }

    /// The player and the tuner are free.
    fn leave_live(&mut self) {
        self.on = None;
        self.comparing = None;
        self.apps = None;
        self.pending = None;
        self.after_film = None;
        self.subtitles.stop();
        self.teletext = None;
        self.guide.leave();
        self.hal.live_stop(true);
        if let Some(serial) = self.live.take() {
            self.tuner.leave(serial);
        }
    }

    fn film_news(&mut self, news: films::News) -> Result<(), Box<dyn Error>> {
        if let films::News::Closed(id) = news {
            // another one may have been opened meanwhile
            self.film.take_if(|film| *film == id);
            if self.film.is_none()
                && let Some(channel) = self.after_film.take()
            {
                return self.run(vec![Effect::Zap(channel)]);
            }
            return Ok(());
        }
        let is_open = matches!(news, films::News::Opened(..));
        let effects = self.state.film_news(news);
        if let Some(channel) = self.state.web_channel_on().filter(|_| is_open) {
            self.last.store(channel, self.state.is_radio());
        }
        self.run(effects)
    }

    fn scan(&mut self, order: ScanOrder) -> Result<(), Box<dyn Error>> {
        let sender = self.sender.clone();
        let tell = move |message| {
            let _ = sender.send(Event::Scan(message));
        };
        match order {
            ScanOrder::Save => match self.state.save_scan() {
                Ok(Some(changed)) => self.set_up_tuners(changed)?,
                Ok(None) => {}
                Err(e) => eprintln!("[scan] {e}"),
            },
            ScanOrder::Start => {
                let begun = self.start_scan(tell);
                if let Err(e) = begun {
                    let end = nn_scan::End::Failed(e);
                    let _ =
                        self.sender.send(Event::Scan(nn_scan::Message::Finished { end, counts: Default::default() }));
                }
            }
            ScanOrder::Abort => self.scanner.abort(),
            ScanOrder::Watch => {
                self.scanner.stop();
                let Some(transponder) = self.state.watched() else { return Ok(()) };
                let tuner = BoxTuner::new(self.lend_tuners()?, &nn_dvb::Options::load(&self.zapit)?);
                self.scanner.watch(transponder, tuner, tell)?;
            }
            ScanOrder::Aim(aim) => self.scanner.aim(aim),
            ScanOrder::Leave => self.scanner.stop(),
        }
        Ok(())
    }

    /// Whoever has one loses it.
    fn lend_tuners(&mut self) -> std::io::Result<nn_dvb::Tuners> {
        self.streams.end_tuned();
        self.tuner.lend()
    }

    fn start_scan(&mut self, tell: impl FnMut(nn_scan::Message) + Send + 'static) -> nn_dvb::Result<()> {
        let Some(mut request) = self.state.scan_request()? else { return Ok(()) };
        let lent = self.lend_tuners().map_err(|source| nn_dvb::Error::Io { path: "tuner".into(), source })?;
        let tuner = BoxTuner::new(lent, &nn_dvb::Options::load(&self.zapit)?);
        request.web = self.web_lists();
        println!("[scan] {} satellites or providers", request.targets.len());
        if self.state.is_whole_scan() {
            self.scripts.run("scan.start");
        }
        self.scanner.stop();
        self.scanner.start(request, tuner, tell).map(|_| ())
    }

    fn scan_message(&mut self, message: nn_scan::Message) -> Result<(), Box<dyn Error>> {
        match &message {
            nn_scan::Message::Dish { tuner, position } => self.tuner.set_dish(*tuner, *position)?,
            nn_scan::Message::Failed { transponder, error } => println!("[scan] {transponder:?}: {error}"),
            nn_scan::Message::Finished { end, counts } => {
                println!("[scan] {end:?}, {counts:?}");
                self.scanner.stop();
                if self.state.is_whole_scan() {
                    self.scripts.run("scan.stop");
                }
                if matches!(end, nn_scan::End::Saved | nn_scan::End::Failed(_)) {
                    remote::Host::reload_lists(self);
                    if let Some(e) = self.broken.take() {
                        return Err(e);
                    }
                }
            }
            _ => {}
        }
        let effects = self.state.scan_message(message);
        self.run(effects)
    }

    fn take_initial_channels(&mut self, dir: &Path) -> Result<(), Box<dyn Error>> {
        std::fs::create_dir_all(&self.zapit)?;
        for entry in std::fs::read_dir(dir)? {
            let entry = entry?;
            nn_config::write(&self.zapit.join(entry.file_name()), &std::fs::read(entry.path())?, 0o644)?;
        }
        let known = self.tuner.reach();
        let found: Vec<_> = known.setup().list.iter().map(|tuner| (tuner.id, tuner.deliveries)).collect();
        let options = nn_dvb::Options::load(&self.zapit)?;
        let tuners = nn_dvb::Tuners::load(&self.zapit, &found)?;
        self.set_up_tuners(Changed { options, tuners, antenna: true, names: false })?;
        remote::Host::reload_lists(self);
        Ok(())
    }

    fn set_up_tuners(&mut self, changed: Changed) -> Result<(), Box<dyn Error>> {
        let Changed { options, tuners, antenna, names } = changed;
        if let Err(e) = options.save(&self.zapit) {
            eprintln!("[scan] {e}");
        }
        // a recording goes on as it is
        let again = antenna && self.state.may_tune_again();
        if again {
            self.lend_tuners()?;
        }
        self.tuner.set_up(tuners, options)?;
        self.state.set_reach(self.tuner.reach());
        if again {
            let effects = self.state.tune_again();
            self.run(effects)?;
        }
        if names {
            let saved = Bouquets::load(&self.zapit).and_then(|b| b.save(&self.zapit, &self.lists));
            saved.unwrap_or_else(|e| eprintln!("[scan] {e}"));
        }
        Ok(())
    }

    fn find_films(&mut self, known: Vec<nn_record::library::Entry>) -> std::io::Result<()> {
        // what is there is reported anyway
        if std::mem::replace(&mut self.finding, true) {
            return Ok(());
        }
        let sender = self.sender.clone();
        films::find(self.film_dirs.clone(), known, move |found| {
            let _ = sender.send(Event::Found(found));
        })
    }

    fn read_subtitles(&mut self, track: state::teletext::Subtitles) {
        let Some((tuner, track)) = track else { return self.subtitles.stop() };
        let sender = self.sender.clone();
        let tell = move |serial, cue| {
            let _ = sender.send(Event::Caption(serial, cue));
        };
        if let Err(e) = self.subtitles.start(tuner::demux(tuner), &track, tell) {
            eprintln!("[subtitles] {e}");
        }
    }

    fn read_teletext(&mut self, source: Option<(nn_dvb::TunerId, u16)>) {
        self.teletext = None;
        let Some((tuner, pid)) = source else { return };
        let Some(pages) = self.state.teletext().pages(pid) else { return };
        let sender = self.sender.clone();
        let tell = move |news| {
            let _ = sender.send(Event::Pages(pid, news));
        };
        match reading::teletext(tuner::demux(tuner), pid, pages, tell) {
            Ok(reading) => self.teletext = Some((pid, reading)),
            Err(e) => eprintln!("[teletext] {e}"),
        }
    }

    /// To the one of the viewer with this name, or to the favourites.
    fn add_to_bouquet(&mut self, channel: ChannelId, name: Option<&str>) -> Result<(), Box<dyn Error>> {
        let added = Bouquets::load(&self.zapit).and_then(|mut bouquets| {
            let place = |name| bouquets.iter().position(|bouquet| bouquet.user && bouquet.name == name);
            let added = match name.map(place) {
                None => bouquets.add_favourite(channel, &self.lists),
                Some(at) => at.is_some_and(|at| bouquets.add_channel(at, channel, &self.lists)),
            };
            if added {
                bouquets.save(&self.zapit, &self.lists)?;
            }
            Ok(added)
        });
        if matches!(added, Ok(true)) {
            remote::Host::reload_lists(self);
        }
        let effects = match (added, name) {
            (Ok(added), None) => self.state.favourite_added(added),
            (Ok(added), Some(_)) => self.state.added_to_bouquet(added),
            (Err(e), _) => {
                eprintln!("[bouquets] {e}");
                self.state.bouquets_not_saved()
            }
        };
        self.after_lists(effects)
    }

    fn fill_in_passwords(&self, job: &mut others::Job) {
        let mut secrets = self.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        let logins = match job {
            others::Job::Look(logins) => logins.as_mut_slice(),
            others::Job::Send(login, ..) | others::Job::Remove(login, _) => std::slice::from_mut(login),
        };
        for login in logins {
            login.password.0 = secrets.get(&login.password.0).unwrap_or_default();
        }
    }

    /// Finds the other boxes and is found by them.
    fn share_tuners(&mut self) {
        self.boxes.stop();
        let port = self.web.as_ref().and_then(webserver::WebServer::port);
        let Some(port) = port.filter(|_| self.state.settings.get(table::WEBTV_BOX_TUNERS)) else { return };
        let sender = self.sender.clone();
        let started = self.boxes.start(port, move |hosts| drop(sender.send(Event::Boxes(hosts))));
        started.unwrap_or_else(|e| eprintln!("[boxes] {e}"));
    }

    fn serve_streams(&mut self) {
        self.stream_server = None;
        let port = u16::try_from(self.state.settings.get(table::STREAMING_PORT)).unwrap_or(0);
        if port == 0 {
            return;
        }
        let server = streaming::Server::start(port, self.tell_of_streams());
        self.stream_server = server.inspect_err(|e| eprintln!("[stream] port {port}: {e}")).ok();
    }

    fn tell_of_streams(&self) -> impl Fn(streaming::News) + Clone + Send + 'static {
        let sender = self.sender.clone();
        move |news| drop(sender.send(Event::Stream(news)))
    }

    fn stream(&mut self, news: streaming::News) -> std::io::Result<()> {
        let (client, wanted) = match news {
            streaming::News::Asked(client, wanted) => (client, wanted),
            streaming::News::Empty(serial) => {
                if let Some(serial) = self.streams.end_if_empty(serial) {
                    println!("[stream] nobody reads it any more");
                    self.tuner.release(serial);
                }
                return Ok(());
            }
        };
        let current = self.state.current().filter(|_| !self.state.is_in_standby());
        let Some(channel) = wanted.find(&self.lists, current).and_then(|id| self.lists.channel(id)) else {
            streaming::refuse(client);
            return Ok(());
        };
        println!("[stream] {}", channel.display_name());
        let id = channel.id;
        if let Some(address) = &channel.url {
            // some scripts need the player for what they find
            if self.lists.web.get(&id).is_some_and(|web| !web.script.is_empty()) {
                streaming::refuse(client);
                return Ok(());
            }
            return self.streams.relay(address, client);
        }
        if let Some(client) = self.streams.join(id, client) {
            let serial = self.tuner.tune(Use::Stream, id)?;
            self.streams.begin(id, serial, client);
        }
        Ok(())
    }

    fn stream_tuned(&mut self, tuned: Tuned) -> Result<(), Box<dyn Error>> {
        self.tell_of_the_ended(&tuned)?;
        if !self.streams.is_wanted(tuned.channel, tuned.serial) {
            return Ok(());
        }
        let begun = match tuned.result {
            Ok((tuner, on)) => {
                println!("[stream] tuner {}, {}", tuner.number, on.timings);
                let tell = self.tell_of_streams();
                self.streams.tuned(tuned.channel, tuner, on, tell).map_err(|e| e.to_string())
            }
            Err(e) => Err(e.to_string()),
        };
        if let Err(e) = begun {
            println!("[stream] {e}");
            if let Some(serial) = self.streams.end(tuned.channel) {
                self.tuner.release(serial);
            }
        }
        Ok(())
    }

    /// Reads the text of the radio station that is on, and no other.
    fn read_radio_text(&mut self) -> Result<(), Box<dyn Error>> {
        let source = self.state.radio_text_source();
        if self.radio_text.source == source {
            return Ok(());
        }
        let serial = self.radio_text.serial + 1;
        self.radio_text = RadioReading { serial, source, reading: None };
        if let Some((tuner, pid, latm)) = source {
            let sender = self.sender.clone();
            let tell = move |text| {
                let _ = sender.send(Event::RadioText(serial, text));
            };
            match reading::radio_text(tuner::demux(tuner), (pid, latm), tell) {
                Ok(reading) => self.radio_text.reading = Some(reading),
                Err(e) => eprintln!("[radio] {e}"),
            }
        }
        let effects = self.state.set_radio_text(RadioText::default());
        self.run(effects)
    }

    /// What the subtitles need while nothing covers them; the answer is when they change next.
    fn show_subtitles(&mut self) -> Option<Duration> {
        let now = Pts::new(self.hal.live_pts()?);
        self.subtitles.tick(now);
        if self.state.is_bare() && self.greeting.is_none() {
            let subtitles = &mut self.subtitles;
            paint(&mut self.hal, |canvas| subtitles.draw(canvas));
        }
        self.subtitles.next(now)
    }

    fn find_plugins(&mut self) -> Result<(), Box<dyn Error>> {
        let settings = &self.state.settings;
        let folders = self.plugin_folder.clone().map_or_else(|| plugins::folders(settings), |folder| vec![folder]);
        let found = plugins::find(&folders, self.state.language(), settings);
        self.state.set_systems(nn_games::systems(&self.systems), nn_games::load_recent(&self.recent));
        let effects = self.state.set_plugins(found);
        self.run(effects)
    }

    fn program_news(&mut self, news: programs::News) -> Result<(), Box<dyn Error>> {
        let effects = match news {
            programs::News::ExitKey => self.state.exit_key_pressed(Instant::now()),
            programs::News::Ended(code) => {
                println!("[program] ended: {code:?}");
                self.hal.hand_over(false);
                self.state.program_ended(code)
            }
        };
        self.run(effects)
    }

    fn start_plugin(&mut self, found: &plugins::Found) -> Result<(), Box<dyn Error>> {
        let effects = self.plugins.start(found, &mut self.state);
        self.run(effects)
    }

    fn draw(&mut self) {
        if self.greeting.is_some() {
            return;
        }
        let state = &mut self.state;
        let area = state.area();
        if std::mem::replace(&mut self.area, area) != area {
            self.clear();
        }
        let state = &mut self.state;
        self.hal.set_dim(state.dim());
        paint_in(&mut self.hal, area, |canvas| state.draw(canvas));
        self.displays.drawn();
        if let Some(wanted) = self.state.pictures().next() {
            self.pictures.read(wanted);
        }
    }

    /// Says when they want to be told again.
    fn tell_displays(&mut self) -> Option<Instant> {
        const OFTEN: Duration = Duration::from_millis(250);
        if self.greeting.is_some() || !self.displays.are_there(&self.state.settings) {
            return None;
        }
        let next = self.told + OFTEN;
        if next > Instant::now() {
            return Some(next);
        }
        let on = self.state.on(&remote::Host::reception(self));
        self.displays.show(&on, &self.state.settings, self.state.theme());
        self.displays.look(on.menu.is_some(), &self.state.settings, {
            let (pixels, w, h, stride) = self.hal.osd();
            (&*pixels, w, h, stride)
        });
        self.told = Instant::now();
        self.displays.deadline()
    }

    /// Pictures of the screen as the viewer sees it. They are written beside the main loop.
    fn keep_screen(&mut self, path: &Path, is_whole: bool, count: i64) {
        let video = self.state.settings.get(table::SCREENSHOT_VIDEO);
        let shot = Shot { osd: true, video, crop: false, jpeg: true };
        let format = if is_whole { 1 } else { self.state.settings.get(table::SCREENSHOT_FORMAT) };
        let captures: Vec<_> = (0..count).map_while(|_| remote::Host::capture(self, shot)).collect();
        if captures.is_empty() {
            eprintln!("[screenshot] no picture");
        }
        let at = recorder::local(nn_hal::now()).stamp();
        let path = path.to_owned();
        std::thread::spawn(move || {
            for (number, capture) in captures.into_iter().enumerate() {
                let (data, ending) = match format {
                    0 => (capture.encode(false), "png"),
                    2 => (Ok(capture.encode_bmp()), "bmp"),
                    _ => (capture.encode(true), "jpg"),
                };
                let mut file = path.clone();
                if !is_whole {
                    file.as_mut_os_string().push(format!("{at}_{number}.{ending}"));
                }
                let written = data.and_then(|data| {
                    std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
                    Ok(nn_config::write(&file, &data, 0o644)?)
                });
                match written {
                    Ok(()) => println!("[screenshot] {}", file.display()),
                    Err(e) => eprintln!("[screenshot] {}: {e}", file.display()),
                }
            }
        });
    }

    fn screenshot(&mut self, path: &std::path::Path) -> std::io::Result<()> {
        if self.state.is_away() {
            return Err(std::io::Error::other("another program has the display"));
        }
        if self.state.is_for_viewer() {
            return Err(std::io::Error::other("the screen is for the viewer only"));
        }
        let Some((bgra, w, h)) = self.hal.screenshot() else { return Err(std::io::Error::other("no picture")) };
        let mut file = format!("P6\n{w} {h}\n255\n").into_bytes();
        file.extend(bgra.as_chunks::<4>().0.iter().flat_map(|&[b, g, r, _]| [r, g, b]));
        // whole or not at all: who waits for the file reads it at once
        let part = path.with_extension("part");
        std::fs::write(&part, file)?;
        std::fs::rename(part, path)
    }

    /// A tuner for a recording is there, or not.
    fn recording_tuned(&mut self, tuned: Tuned) -> Result<(), Box<dyn Error>> {
        self.tell_of_the_ended(&tuned)?;
        // stopped meanwhile
        let Some(id) = self.recorded.iter().find(|(_, serial)| **serial == tuned.serial).map(|(id, _)| *id) else {
            return Ok(());
        };
        let effects = match tuned.result {
            Ok((tuner, zap::Tuned { pmt, pmt_pid, timings, .. })) => {
                println!("[record] {id}: tuner {}, {timings}", tuner.number);
                if let Some((job, options)) = self.state.recording_job(id, pmt) {
                    self.recorder.start(id, job, recorder::Input { demux: tuner::demux(tuner), pmt_pid }, options);
                }
                // live TV had this tuner, so it goes where the recording is
                let taken = tuned.ended.iter().any(|task| task.kind == Use::Live);
                if taken { self.state.zap_to_channel(tuned.channel) } else { Vec::new() }
            }
            Err(e) => {
                println!("[record] {id}: {e}");
                self.recorded.remove(&id);
                self.tuner.release(tuned.serial);
                self.state.recording_refused(id, &e)
            }
        };
        self.run(effects)
    }

    // --- picture in picture ---

    fn set_pip(&mut self, channel: Option<ChannelId>) -> std::io::Result<()> {
        self.close_pip();
        if let Some(channel) = channel {
            let serial = self.tuner.tune(Use::Pip, channel)?;
            self.pip = Some(Pip { serial, begun: Instant::now(), is_seen: false, video: None, _watch: None });
        }
        Ok(())
    }

    fn close_pip(&mut self) {
        if let Some(pip) = self.pip.take() {
            self.hal.pip_stop();
            self.tuner.release(pip.serial);
        }
    }

    fn place_pip(&mut self) {
        self.hal.pip_window(hal_rect(self.state.pip_place()), state::pip::SCREEN);
    }

    fn pip_tuned(&mut self, tuned: Tuned) -> Result<(), Box<dyn Error>> {
        self.tell_of_the_ended(&tuned)?;
        let Some(pip) = self.pip.as_mut().filter(|pip| pip.serial == tuned.serial) else { return Ok(()) };
        let name = self.lists.channel(tuned.channel).map_or("?", |c| c.display_name());
        match tuned.result {
            Ok((tuner, zap::Tuned { pmt, pmt_pid, timings, .. })) => {
                println!("[pip] {name}: tuner {}, {timings}", tuner.number);
                let (sender, serial) = (self.sender.clone(), tuned.serial);
                let changed = move |pmt| {
                    let _ = sender.send(Event::PipTables(serial, tuner, pmt));
                };
                match PmtWatch::start(tuner::demux(tuner), pmt_pid, pmt.clone(), changed) {
                    Ok(watch) => pip._watch = Some(watch),
                    Err(e) => eprintln!("[pip] {e}"),
                }
                self.show_pip(tuner, &pmt)
            }
            Err(e) => {
                println!("[pip] {name}: {e}");
                self.close_pip();
                let effects = self.state.pip_failed(Some(&e));
                self.run(effects)
            }
        }
    }

    /// At the start, and once the channel has other tracks.
    fn show_pip(&mut self, tuner: TunerId, pmt: &Pmt) -> Result<(), Box<dyn Error>> {
        let video = pmt.video.map(|(pid, codec)| (pid, state::video_codec(codec)));
        let Some(pip) = self.pip.as_mut().filter(|pip| video.is_none() || pip.video != video) else { return Ok(()) };
        pip.video = video;
        if video.is_some_and(|video| self.hal.pip_start(tuner.number as i32, video)) {
            self.place_pip();
            self.hal.pip_show(self.state.shows_pip());
            return Ok(());
        }
        self.close_pip();
        let effects = self.state.pip_failed(None);
        self.run(effects)
    }

    fn look_for_pip(&mut self) -> Result<(), Box<dyn Error>> {
        let Some(pip) = self.pip.as_mut().filter(|pip| !pip.is_seen) else { return Ok(()) };
        if self.hal.pip_has_picture() {
            pip.is_seen = true;
            println!("[pip] picture after {} ms", pip.begun.elapsed().as_millis());
        } else if pip.begun.elapsed() > Self::PICTURE_TIME && self.state.shows_pip() {
            self.close_pip();
            let effects = self.state.pip_failed(None);
            self.run(effects)?;
        }
        Ok(())
    }

    /// Channels come and go without a scan. A recording must not find them changed.
    fn compare_services(&mut self, channel: ChannelId, demux: Demux) -> std::io::Result<()> {
        self.comparing = None;
        let transponder = self.lists.channel(channel).and_then(|channel| channel.transponder);
        let is_wanted = self.state.settings.get(table::ENABLE_SDT) != 0 && !self.state.is_recording();
        let Some(transponder) = transponder.filter(|_| is_wanted) else { return Ok(()) };
        let Some(wait) = self.compared.due(transponder, self.started.elapsed()) else { return Ok(()) };
        let (zapit, lists, sender) = (self.zapit.clone(), self.lists.clone(), self.sender.clone());
        let encodings = self.guide.encodings();
        let mut demux = demux;
        self.comparing = Some(nn_epg::read::Task::start("services", move |cancel| {
            if !cancel.sleep(wait) {
                return;
            }
            let compare = |demux: &mut Demux| {
                let options = nn_dvb::Options::load(&zapit)?;
                nn_scan::running::check(&zapit, &lists, transponder, demux, &encodings, &options, &cancel)
            };
            match compare(&mut demux) {
                Ok(changed) => {
                    let _ = sender.send(Event::Services(transponder, changed));
                }
                Err(nn_dvb::Error::Cancelled) => {}
                Err(e) => eprintln!("[lists] comparing the channels: {e}"),
            }
        })?);
        Ok(())
    }

    /// Reads the guide of others while a tuner is free.
    fn scan_guide(&mut self) -> Result<(), Box<dyn Error>> {
        let (state, now) = (&self.state, Instant::now());
        let may = state.may_scan_guide(self.tuner.reach().count());
        let step = self.guide_scan.step(now, may, state.scan_guide_again(), &self.lists, || state.scanned_channels());
        match step {
            guide_scan::Step::Nothing => {}
            guide_scan::Step::Release(serial) => self.tuner.release(serial),
            guide_scan::Step::Tune(channel) => {
                let serial = self.tuner.tune(Use::Guide, channel)?;
                self.guide_scan.asked(serial, channel, &self.lists);
            }
            guide_scan::Step::Ended => {
                println!("[guide] all transponders were read");
                let settings = &self.state.settings;
                if self.state.is_in_standby() && settings.get(table::EPG_SAVE_STANDBY) {
                    self.guide.save_aside();
                }
            }
        }
        self.state.set_guide_scan(self.guide_scan.is_on());
        Ok(())
    }

    fn guide_tuned(&mut self, tuned: Tuned) {
        if !self.guide_scan.is_mine(tuned.serial) {
            return;
        }
        let name = self.lists.channel(tuned.channel).map_or("?", |c| c.display_name());
        let gone = match tuned.result {
            Ok((tuner, zap::Tuned { timings, .. })) => {
                println!("[guide] reads that of {name}, tuner {}, {timings}", tuner.number);
                match self.guide.read_beside(tuned.serial, tuned.channel, tuner::demux(tuner)) {
                    Ok(task) => {
                        self.guide_scan.reads(task);
                        None
                    }
                    Err(e) => {
                        eprintln!("[guide] {e}");
                        self.guide_scan.stop(Instant::now())
                    }
                }
            }
            Err(Failure::Refused(nn_dvb::allocate::Refusal::Busy)) => self.guide_scan.stop(Instant::now()),
            Err(e) => {
                println!("[guide] {name}: {e}");
                self.guide_scan.read(tuned.serial)
            }
        };
        if let Some(serial) = gone {
            self.tuner.release(serial);
        }
    }

    fn tell_of_the_ended(&mut self, tuned: &Tuned) -> Result<(), Box<dyn Error>> {
        if tuned.ended.iter().any(|task| task.kind == Use::Guide)
            && let Some(serial) = self.guide_scan.stop(Instant::now())
        {
            self.tuner.release(serial);
        }
        for task in tuned.ended.iter().filter(|task| task.kind == Use::Stream) {
            println!("[stream] a recording needs its tuner");
            if let Some(serial) = self.streams.end(task.demand.channel) {
                self.tuner.release(serial);
            }
        }
        if tuned.ended.iter().any(|task| task.kind == Use::Pip) {
            println!("[pip] its tuner is needed");
            self.close_pip();
            let effects = self.state.pip_gone();
            self.run(effects)?;
        }
        if tuned.ended.iter().any(|task| task.kind == Use::Timeshift) {
            let effects = self.state.shift_lost();
            self.run(effects)?;
        }
        Ok(())
    }

    fn fetch_cover(&self, movie: PathBuf, begins: bool) {
        let settings = &self.state.settings;
        // the key belongs to who builds the program
        let key = option_env!("TMDB_API_KEY").filter(|key| !key.is_empty() && settings.get(table::TMDB_ENABLED));
        let access = key.map(|key| nn_covers::Access {
            key: key.into(),
            language: remote::language_code(&self.iso_codes, &settings.get(table::LANGUAGE)),
        });
        self.covers_of_films.fetch(nn_covers::Job { movie, begins }, access);
    }

    /// The poster already while it is recorded, a frame of it only at the end.
    fn cover_recording(&mut self, news: &recorder::News) {
        let (ended, begun) = match news {
            recorder::News::Started(id, path) if !state::is_shift(*id) => (None, Some((*id, path))),
            recorder::News::Moved(id, path) if !state::is_shift(*id) => (self.covered.remove(id), Some((*id, path))),
            recorder::News::Kept(_, id, Ok(path)) => (None, Some((*id, path))),
            recorder::News::Ended(id) | recorder::News::Failed(id, _) => (self.covered.remove(id), None),
            _ => return,
        };
        if let Some(path) = ended.as_ref().filter(|_| self.state.settings.get(table::RECORDING_MARK_ADS)) {
            self.marker.mark(path.clone());
        }
        let is_wanted = self.state.settings.get(table::AUTO_COVER);
        if let Some(path) = ended.filter(|_| is_wanted) {
            self.fetch_cover(path, false);
        }
        if let Some((id, path)) = begun {
            self.covered.insert(id, path.clone());
            if is_wanted {
                self.fetch_cover(path.clone(), true);
            }
        }
    }

    fn recording_news(&mut self, news: recorder::News) -> Result<(), Box<dyn Error>> {
        self.cover_recording(&news);
        if let recorder::News::Kept(from, to, Ok(_)) = &news
            && let Some(serial) = self.recorded.remove(from)
        {
            self.recorded.insert(*to, serial);
            self.tuner.keep(serial);
        }
        if let recorder::News::Ended(id) | recorder::News::Failed(id, _) = &news
            && let Some(serial) = self.recorded.remove(id)
        {
            self.tuner.release(serial);
        }
        let effects = self.state.recording_news(news);
        self.run(effects)
    }

    fn tuned(&mut self, tuned: Tuned) -> Result<(), Box<dyn Error>> {
        match &tuned.result {
            Ok(_) => self.boxes.tuned(true, false),
            Err(Failure::Dvb(nn_dvb::Error::Timeout("lock"))) => self.boxes.tuned(false, tuned.kind == Use::Live),
            Err(_) => {}
        }
        if matches!(tuned.kind, Use::Recording | Use::Timeshift) {
            return self.recording_tuned(tuned);
        }
        if tuned.kind == Use::Stream {
            return self.stream_tuned(tuned);
        }
        if tuned.kind == Use::Pip {
            return self.pip_tuned(tuned);
        }
        if tuned.kind == Use::Guide {
            self.guide_tuned(tuned);
            return Ok(());
        }
        self.tell_of_the_ended(&tuned)?;
        // a zap that was overtaken
        if self.pending.is_none_or(|(zap, _)| zap.serial != tuned.serial) {
            return Ok(());
        }
        let name = self.lists.channel(tuned.channel).map_or("?", |c| c.display_name());
        match tuned.result {
            Ok((tuner, zap::Tuned { pmt, pmt_pid, timings, from_memory })) => {
                println!("[zap] {name}: {timings}{}", if from_memory { ", tables from memory" } else { "" });
                let effects = self.state.found(tuned.channel, tuner, pmt.clone());
                self.run(effects)?;
                self.last.store(tuned.channel, self.state.is_radio());
                let (sender, serial, channel) = (self.sender.clone(), tuned.serial, tuned.channel);
                let again = sender.clone();
                let changed = move |pmt| {
                    let _ = sender.send(Event::Tables(serial, channel, (pmt_pid, pmt)));
                };
                let wrong = move || {
                    let _ = again.send(Event::WrongTables(serial, channel));
                };
                let demux = tuner::demux(tuner);
                self.follow_apps(serial, demux, pmt.applications);
                let watch = if from_memory {
                    PmtWatch::confirm(demux, pmt_pid, pmt, changed, wrong)
                } else {
                    PmtWatch::start(demux, pmt_pid, pmt, changed)
                };
                match watch {
                    Ok(watch) => self.on = Some((serial, watch)),
                    Err(e) => eprintln!("[zap] {e}"),
                }
                if let Err(e) = self.guide.follow(tuned.channel, demux) {
                    eprintln!("[guide] {e}");
                }
                if let Err(e) = self.compare_services(tuned.channel, demux) {
                    eprintln!("[lists] {e}");
                }
                Ok(())
            }
            Err(Failure::Dvb(nn_dvb::Error::Cancelled)) => Ok(()),
            Err(e) => {
                println!("[zap] {name}: {e}");
                self.pending = None;
                let effects = self.state.not_found();
                self.run(effects)
            }
        }
    }

    /// On a box the browser reads the remote itself; in a window the keys come through here.
    fn key_for_page(&self, key: KeyEvent) {
        if let Some(browser) = self.browser.as_ref().filter(|_| self.hal.is_windowed()) {
            browser.say(&format!("key {} {}", key.code, key.state as u8));
        }
    }

    fn speak(&mut self) {
        let Some((text, delay)) = self.state.next_words() else { return };
        let settings = &self.state.settings;
        let language = remote::language_code(&self.iso_codes, &settings.get(table::LANGUAGE));
        self.speaker.say(text, nn_speech::Voice { language, rate: settings.get(table::SPEECH_RATE) }, delay);
    }

    fn moment(&self) -> Moment {
        let right = self.guide.now();
        Moment { now: right.unwrap_or_else(nn_hal::now), right: right.is_some() }
    }

    /// How long a channel may take to show one.
    const PICTURE_TIME: Duration = Duration::from_secs(10);

    fn look_for_picture(&mut self) -> Result<(), Box<dyn Error>> {
        let Some((zap, gone)) = &mut self.pending else { return Ok(()) };
        match self.hal.video_size() {
            None if zap.begun.elapsed() > Self::PICTURE_TIME => {
                self.pending = None;
                let effects = self.state.no_picture();
                self.run(effects)?;
            }
            None => *gone = true,
            Some((w, h)) if *gone => {
                println!("[zap] picture {w}x{h} after {} ms", zap.begun.elapsed().as_millis());
                self.pending = None;
            }
            Some(_) => {}
        }
        Ok(())
    }
}

/// What the last run has left. The drive may need some time.
fn clean_timeshift(dir: PathBuf) -> std::io::Result<()> {
    let clean = move || match nn_record::timeshift::clean(&dir) {
        Ok(kept) => kept.iter().for_each(|path| println!("[timeshift] kept: {}", path.display())),
        Err(e) => eprintln!("[timeshift] {}: {e}", dir.display()),
    };
    std::thread::Builder::new().name("timeshift".into()).spawn(clean).map(drop)
}

fn hal_rect(r: nn_ui::Rect) -> nn_hal::Rect {
    nn_hal::Rect { x0: r.x, y0: r.y, x1: r.right(), y1: r.bottom() }
}

/// Shows the picture of the start in a thread of its own, while the program loads; the answer tells it to leave.
fn greet(hal: &mut Hal, mut greeting: Greeting) -> std::io::Result<Arc<AtomicBool>> {
    const AT_MOST: Duration = Duration::from_secs(5);
    let may_leave = Arc::new(AtomicBool::new(false));
    let may = may_leave.clone();
    hal.lend(move |loan| {
        let begin = Instant::now();
        let (mut left, mut drawn) = (100, 0);
        while left > 0 && !loan.is_wanted() {
            let since = begin.elapsed();
            let (pixels, w, h, stride) = loan.osd();
            let mut canvas = Canvas::new(pixels, w, h, stride);
            left = greeting.draw(&mut canvas, since, may.load(Ordering::Relaxed) || since > AT_MOST);
            let damage = canvas.take_damage().unwrap_or_default();
            loan.fade(left);
            loan.blit(hal_rect(damage));
            drawn += 1;
            // behind time it goes on from there, without a rush
            std::thread::sleep(greeting::FRAME.saturating_sub(begin.elapsed() - since));
        }
        println!("[start] greeting: {drawn} pictures in {} ms", begin.elapsed().as_millis());
    })?;
    Ok(may_leave)
}

/// Draws on the OSD and shows what has changed.
fn paint(hal: &mut Hal, draw: impl FnOnce(&mut Canvas)) {
    let (_, w, h, _) = hal.osd();
    paint_in(hal, nn_ui::Rect::new(0, 0, w as i32, h as i32), draw);
}

/// Only in this part of the screen, which has its own origin.
fn paint_in(hal: &mut Hal, area: nn_ui::Rect, draw: impl FnOnce(&mut Canvas)) {
    let (pixels, _, _, stride) = hal.osd();
    let first = area.y as usize * stride + area.x as usize;
    let mut canvas = Canvas::new(&mut pixels[first..], area.w as usize, area.h as usize, stride);
    draw(&mut canvas);
    if let Some(damage) = canvas.take_damage() {
        hal.blit(hal_rect(damage.moved(area.x, area.y)));
    }
}

impl Program {
    fn work_on_theme(&mut self, order: ThemeOrder) -> Vec<Effect> {
        let done = match &order {
            ThemeOrder::List => Ok(Vec::new()),
            ThemeOrder::Take(found) => {
                std::fs::read_to_string(&found.path).map(|file| self.state.take_theme(&found.name, &file))
            }
            ThemeOrder::Save(name) => std::fs::create_dir_all(OWN_THEMES).and_then(|()| {
                nn_config::write(&Path::new(OWN_THEMES).join(name), self.state.theme_file().as_bytes(), 0o644)?;
                Ok(Vec::new())
            }),
        };
        let mut effects = done.unwrap_or_else(|e| {
            eprintln!("[theme] {e}");
            self.state.tell(&e.to_string())
        });
        if effects.iter().any(|effect| matches!(effect, Effect::Setting(_))) || effects.is_empty() {
            let mut themes = Vec::new();
            for (dir, own) in [(self.data.join("themes"), false), (OWN_THEMES.into(), true)] {
                for path in std::fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
                    if path.extension().is_some_and(|ending| ending == "theme") {
                        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                        themes.push(manage::Found { name, path, own });
                    }
                }
            }
            themes.sort_by_cached_key(|theme| theme.name.to_lowercase());
            effects.extend(self.state.show_themes(themes));
        }
        effects
    }

    fn manage(&mut self, job: ManageJob) -> Vec<Effect> {
        let (config, sender) = (self.config.clone(), self.sender.clone());
        let done = match job {
            ManageJob::Export(path) => match self.state.settings.export(&path) {
                Ok(()) => return self.state.manage_news(ManageNews::BackedUp),
                Err(e) => Err(e),
            },
            ManageJob::Load(path) => match self.state.settings.replace(&path) {
                Ok(Some(())) => return self.state.start_anew(),
                Ok(None) => return self.state.manage_news(ManageNews::NoBackup),
                Err(e) => Err(e),
            },
            ManageJob::SaveKeys(path, text) => match std::fs::write(&path, text) {
                Ok(()) => return self.state.manage_news(ManageNews::BackedUp),
                Err(e) => Err(e),
            },
            ManageJob::LoadKeys(path) => match std::fs::read_to_string(&path) {
                Ok(text) => return self.state.load_keys(&text),
                Err(e) => Err(e),
            },
            ManageJob::Forget => copies::forget(&config).map(|()| {
                self.keeps_files = true;
                self.exit = Some(Exit::Reboot);
            }),
            ManageJob::Backup(path) => {
                let saved = self.state.settings.save().and_then(|()| self.state.save_timers(&config));
                saved.and_then(|()| {
                    std::thread::Builder::new().name("backup".into()).spawn(move || {
                        let news = match copies::save(&config, &path) {
                            Ok(()) => ManageNews::BackedUp,
                            Err(e) => {
                                eprintln!("[backup] {}: {e}", path.display());
                                ManageNews::BackupFailed
                            }
                        };
                        let _ = sender.send(Event::Managed(news));
                    })?;
                    Ok(())
                })
            }
            ManageJob::Restore(path) => std::thread::Builder::new()
                .name("restore".into())
                .spawn(move || {
                    let event = if !copies::is_ours(&config, &path) {
                        Event::Managed(ManageNews::NoBackup)
                    } else if let Err(e) = copies::restore(&path) {
                        eprintln!("[backup] {}: {e}", path.display());
                        Event::Managed(ManageNews::NoBackup)
                    } else {
                        Event::Restored
                    };
                    let _ = sender.send(event);
                })
                .map(drop),
        };
        let Err(e) = done else { return Vec::new() };
        eprintln!("[backup] {e}");
        self.state.manage_news(ManageNews::BackupFailed)
    }

    fn start_web(&mut self) {
        let asked = self.sender.clone();
        if let Some(web) = &mut self.web {
            web.start(&self.state.settings, move |job| asked.send(Event::Ask(job)).is_ok());
        }
        self.share_tuners();
    }

    fn work_on_assistant(&mut self, job: assistant::Job) -> std::io::Result<Vec<Effect>> {
        use assistant::Job;
        let question = match job {
            Job::Ask(text) => Some(text),
            Job::Listen => None,
            Job::Enough => {
                self.assistant.enough();
                return Ok(Vec::new());
            }
            Job::Stop => {
                self.assistant.stop();
                return Ok(Vec::new());
            }
            Job::Anew => {
                self.assistant.begin_anew();
                return Ok(Vec::new());
            }
        };
        let asked = self.sender.clone();
        let send = move |job| asked.send(Event::Ask(job)).is_ok();
        let Some(remote) = self.web.as_ref().map(|web| web.remote(&self.state.settings, send)) else {
            let mut effects = self.state.assistant_news(assistant::News::Done);
            effects.extend(self.state.tell_of("web.off"));
            return Ok(effects);
        };
        let sender = self.sender.clone();
        let tell = move |serial, news| drop(sender.send(Event::Assistant(serial, news)));
        let setup = assistant::Setup::new(&self.state.settings);
        self.assistant.start(question, setup, remote, self.secrets.clone(), tell)?;
        Ok(Vec::new())
    }

    fn work_on_web(&mut self, job: webserver::WebJob) -> Vec<Effect> {
        use webserver::WebJob;
        let Some(web) = &mut self.web else { return self.state.tell_of("web.off") };
        let sender = self.sender.clone();
        let stopped = move || drop(sender.send(Event::WebStopped));
        let done = match job {
            WebJob::Look => match web.look() {
                Ok(seen) => return self.state.web_seen(seen),
                Err(e) => Err(e),
            },
            WebJob::Save(config) => web.save(&config).and_then(|()| web.stop(stopped)),
            WebJob::NewCertificate => web.renew_certificate().and_then(|()| web.stop(stopped)),
            WebJob::Pair => {
                let invitation = web.invite();
                return self.state.show_invitation(invitation);
            }
            WebJob::Serve(change) => match web.serve(change, &mut self.state.settings) {
                Ok(server) => return self.state.box_server_seen(server),
                Err(e) => Err(e),
            },
            WebJob::Remove(id) => {
                web.remove(Some(&id));
                Ok(())
            }
            WebJob::RemoveAll => {
                web.remove(None);
                Ok(())
            }
        };
        let Err(e) = done else { return Vec::new() };
        eprintln!("[web] {e}");
        self.state.tell_of("networkmenu.httpd_save_failed")
    }
}

/// All that loads something finds it in the environment, also the programs started from here.
fn use_proxy(settings: &Settings, secrets: &mut nn_secrets::Secrets) {
    let server = settings.get(table::SOFTUPDATE_PROXYSERVER);
    if server.trim().is_empty() {
        return;
    }
    let password = secrets.get("softupdate_proxypassword").unwrap_or_default();
    let address = nn_net::proxy::address(&server, &settings.get(table::SOFTUPDATE_PROXYUSERNAME), &password);
    for name in ["http_proxy", "https_proxy"] {
        if let Some(address) = &address {
            // SAFETY: there is no other thread yet
            unsafe { std::env::set_var(name, address) };
        }
    }
}

/// What started it switches the box off at 1, the status Rust gives to an error of `main`.
const FAILED: u8 = 4;

fn main() -> ExitCode {
    start().unwrap_or_else(|e| {
        eprintln!("[start] {e}");
        ExitCode::from(FAILED)
    })
}

fn start() -> Result<ExitCode, Box<dyn Error>> {
    let started = Instant::now();
    // a thread less would leave a program that does only half of its work; what started it starts it again
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        std::process::abort();
    }));
    system::forget_exit();
    let options = Options::parse()?;
    if nn_config::import(&options.import, &options.config)? {
        println!("[start] settings taken from {}", options.import.display());
    }
    let mut settings = Settings::load(options.config.join("neutrino.conf"))?;
    let is_first = settings.is_first_start();
    let mut secrets = remote::secrets(&options.config);
    secrets.adopt(&mut settings);
    if !settings.file().contains(webchannels::SCRIPTS) {
        // the scripts read it themselves
        settings.set_raw(webchannels::SCRIPTS, &webchannels::folders(false)[1].to_string_lossy());
    }
    settings.save()?;
    use_proxy(&settings, &mut secrets);
    let secrets = Arc::new(Mutex::new(secrets));
    let locales: [PathBuf; 2] = ["/var/tuxbox/locale".into(), options.data.join("neutrino/locale")];
    let texts = Arc::new(Texts::load(&locales, &settings.get(table::LANGUAGE))?);
    let zapit = options.config.join("zapit");
    std::fs::create_dir_all(&zapit)?;
    let loaded = webchannels::Loaded::default();
    let boxes = boxes::Boxes::new(&options.config);
    let web_lists = loaded.read(&webchannels::wanted(&settings, boxes.hosts()));
    let lists = read_lists(&zapit, settings.get(table::KEEP_CHANNEL_NUMBERS), &web_lists)?;
    let last = LastChannels::load(&zapit)?;
    let first = match &options.channel {
        Some(name) => Some(lists.find(name).ok_or(format!("no channel {name}"))?.id),
        None => {
            let fixed = |id: i64| (id != 0 && !settings.get(table::USELASTCHANNEL)).then_some(ChannelId(id as u64));
            let tv = fixed(settings.get(table::STARTCHANNELTV_ID));
            let radio = fixed(settings.get(table::STARTCHANNELRADIO_ID));
            let first = if last.radio_mode { last.start(&lists, true, radio) } else { None };
            first.or_else(|| last.start(&lists, false, tv))
        }
    };
    if options.theme.is_some() || !settings.file().contains(look::FIRST) {
        let name = options.theme.as_deref().unwrap_or(DEFAULT_THEME);
        let file = std::fs::read_to_string(options.data.join(format!("neutrino/themes/{name}.theme")))?;
        manage::put_theme(&mut settings, name, &file);
    }
    state::style::import_margins(&mut settings);
    keys::import_hold(&mut settings);
    if let Err(e) = zone::set(&settings.get(table::TIMEZONE)) {
        eprintln!("[time] {e}");
    }
    let profile = Rc::new(match options.profile.as_str() {
        "infrared" => Profile::parse(Profile::INFRARED)?,
        "dpad" => Profile::parse(Profile::DPAD)?,
        "keyboard" => Profile::parse(Profile::KEYBOARD)?,
        file => Profile::load(file)?,
    });
    let skin = Rc::new(Skin {
        theme: manage::theme_of(&settings).into(),
        fonts: Fonts::load(options.data.join("fonts/neutrino.ttf"), &[options.data.join("fonts/UnDotum.ttf")])?,
        icons: Icons::new(
            vec![plugins::ICONS_BEFORE.into(), options.data.join("neutrino/icons")],
            nn_pictures::load_icon,
        ),
        pictures: Default::default(),
        style: Default::default(),
        colon_off: Default::default(),
    });

    skin.take_inks();

    let by_clock = system::woken_by_clock();
    let for_recording = nn_timer::woken_for_recording(by_clock, settings.get(table::SHUTDOWN_TIMER_RECORD_TYPE));
    let in_standby =
        nn_timer::start_in_standby(settings.get(table::POWER_STANDBY), for_recording, system::standby_wanted());
    let is_alone = ["WAYLAND_DISPLAY", "DISPLAY"].iter().all(|name| std::env::var_os(name).is_none());
    let mut scene = None;
    if is_alone {
        let mode = nn_config::display_mode(settings.get(table::VIDEO_MODE))
            .filter(|_| std::env::var_os("GLFB_MODE").is_none());
        if let Some((width, height, rate)) = mode {
            Hal::begin_with(&format!("{width}x{height}@{rate}"));
        }
        // the boot loader has shown the same one until now
        if !is_first && !in_standby && options.plugin.is_none() {
            let path = options.data.join("neutrino/icons/start.jpg");
            let size = (nn_hal::OSD_SIZE.0 as i32, nn_hal::OSD_SIZE.1 as i32);
            let tint = skin.pictures.tint();
            let load = move || {
                nn_pictures::load(&path, size).map(|picture| Greeting::new(picture, nn_boot::picture::shown(), tint))
            };
            scene = Some(std::thread::spawn(load));
        }
    }
    let mut hal = Hal::open()?;
    let (_, w, h, _) = hal.osd();
    let size = (w as i32, h as i32);
    let greeting = match scene.and_then(|scene| scene.join().ok()) {
        Some(Ok(scene)) => greet(&mut hal, scene).inspect_err(|e| eprintln!("[start] {e}")).ok(),
        Some(Err(e)) => {
            eprintln!("[start] start.jpg: {e}");
            None
        }
        None => None,
    };
    let radio_picture = options.data.join("neutrino/icons/radiomode.jpg");
    let voices = Voices::load(&settings, &options.data, &zapit);
    let fonts = [PathBuf::from(settings.get(table::FONT_FILE_MONOSPACE)), options.data.join("fonts/tuxtxt.ttf")];
    let font = Rc::new(CellFont::load(&[&fonts[..], &[options.data.join("fonts/neutrino.ttf")]].concat())?);
    let teletext = Teletext::load(Some(options.config.join("tuxtxt")), font.clone(), settings.get(table::CACHE_TXT));
    let subtitles = Subtitles::new(font, teletext.settings().clone());
    let theme = Arc::new(Mutex::new(remote::theme(&skin.theme)));
    let own_keys = std::fs::read_to_string(options.config.join(OWN_KEYS))
        .unwrap_or_else(|_| state::bindings::from_old(&settings, &profile));
    let look = Look { skin, profile, size, texts: texts.clone() };
    let mut state = State::new(lists.clone(), first, look, settings, voices, teletext);
    state.take_keys(&own_keys);
    state.set_config_dir(options.config.clone());
    let start_picture = radio_picture.with_file_name("start.jpg");
    state.set_radio_picture(radio_picture);
    state.draw_sound();
    state.set_can_shutdown(hal.can_shutdown());
    let browser_setup = browser::Setup::find(&options.config, hal.render_node(), hal.is_windowed());
    state.set_slots(update::has_slots());
    state.set_browser(browser_setup.is_some());
    state.set_languages(nn_locale::languages(&locales));
    state.set_zones(zone::all().into_iter().map(|(name, _)| name).collect());

    let (sender, events) = mpsc::channel();
    let asked = sender.clone();
    let wake = Arc::new(move || {
        let _ = asked.send(Event::Plugin);
    });
    let plugins = Plugins::new(&options.config, wake, |script, args, wake| {
        Plugin::start_with(script, args, Shell, move || wake())
    });
    let tuned = sender.clone();
    let tuner = Tuner::start(lists.clone(), &zapit, move |t| {
        let _ = tuned.send(Event::Tuned(t));
    })?;
    state.set_schedule(Schedule::new(&state.settings, &options.config, tuner.reach())?);
    clean_timeshift(nn_record::Options::from_settings(&state.settings).timeshift_directory)?;
    let recording = sender.clone();
    let recorder = Recorder::new(state.settings.get(table::RECORDING_SLOW_WARNING), move |news| {
        let _ = recording.send(Event::Recording(news));
    })?;
    let fetched = sender.clone();
    let loads = loads::Loads::new(move |news| {
        let _ = fetched.send(Event::Loaded(news));
    })?;
    let news = sender.clone();
    let mut guide = Guide::start(&state.settings, &options.config, move |n| {
        let _ = news.send(Event::News(n));
    })?;
    let programmes = guide.programmes(&options.config, &lists, &state.settings);
    let shown = remote::Shown::new(&lists, bouquets(&zapit).as_ref(), programmes.maps.clone());
    state.set_programmes(programmes.clone());
    let news = sender.clone();
    let films = Films::new(hal.player(), state.settings.get(table::SUBS_CHARSET), move |n| {
        let _ = news.send(Event::Film(n));
    })?;
    let mut input = Input::open()?;
    let pressed = sender.clone();
    std::thread::spawn(move || {
        while let Ok(keys) = input.wait(-1) {
            for key in keys {
                if pressed.send(Event::Key(key)).is_err() {
                    return;
                }
            }
        }
    });
    let asked = sender.clone();
    let mut signals = signal_hook::iterator::Signals::new([SIGTERM, SIGINT, SIGUSR1])?;
    std::thread::spawn(move || {
        for signal in signals.forever() {
            let event = if signal == SIGUSR1 { Event::Screenshot } else { Event::Quit };
            if asked.send(event).is_err() {
                return;
            }
        }
    });

    let read = sender.clone();
    let pictures = nn_pictures::Reader::start(move |wanted, image| {
        let _ = read.send(Event::Picture(wanted, image));
    })?;

    let found = sender.clone();
    let covered = move || drop(found.send(Event::Covered));
    let told = sender.clone();
    let rules = nn_drives::Rules {
        foreign_disks: hal.has_foreign_disks(),
        own_flash: hal.has_own_flash(),
        loops: std::env::var_os("NN_LOOP_DRIVES").is_some(),
    };
    let (record, rest) = (state::drives::record(&state.settings), state::drives::rest(&state.settings));
    let keeper = drives::Keeper::start(rules, record, rest, move |news| {
        let _ = told.send(Event::Drives(news));
    });
    let displays = display::Displays::new(options.data.join("neutrino/icons"));
    state.set_front(displays.front());
    let mut program = Program {
        displays,
        told: Instant::now(),
        keeper: keeper.inspect_err(|e| eprintln!("[drives] {e}")).ok(),
        recorder,
        loads,
        recorded: HashMap::new(),
        config: options.config.clone(),
        films,
        film: None,
        after_film: None,
        loaded,
        film_dirs: film_dirs(&state.settings),
        finding: false,
        hal,
        locales,
        state,
        plugins,
        plugin_folder: options.plugins.clone(),
        programs: Programs::new(),
        systems: options.data.join("neutrino/games"),
        recent: options.config.join("games.recent"),
        icons: options.data.join("neutrino/icons"),
        data: options.data.join("neutrino"),
        started,
        load: sysinfo::Load::default(),
        covers: games::Covers::default(),
        covers_of_films: covers::Worker::start(options.config.join("ard-posters"), covered)?,
        marker: covers::Marker::start(options.config.join("logos"))?,
        cutter: films::Cutter::default(),
        covered: HashMap::new(),
        pictures,
        stills: stills::Finder::default(),
        keyboard: None,
        scanner: nn_scan::Scanner::default(),
        tuner,
        lists,
        shown,
        guide,
        last,
        zapit,
        sender,
        live: None,
        on: None,
        pip: None,
        subtitles,
        teletext: None,
        radio_text: RadioReading::default(),
        boxes,
        used: std::cell::Cell::default(),
        streams: streaming::Streams::default(),
        stream_server: None,
        apps: None,
        browser_setup,
        browser: None,
        media: media::Worker::default(),
        resolver: Resolver::default(),
        iso_codes: options.data.join("iso-codes/iso-639.tab"),
        speaker: Default::default(),
        guide_scan: Default::default(),
        compared: Default::default(),
        comparing: None,
        window: None,
        area: nn_ui::Rect::new(0, 0, size.0, size.1),
        pending: None,
        broken: None,
        scripts: Scripts::start()?,
        updates: Default::default(),
        networker: Default::default(),
        assistant: Default::default(),
        web: None,
        secrets: secrets.clone(),
        theme: theme.clone(),
        keeps_files: false,
        greeting,
        without_cec: false,
        exit: None,
    };
    if is_alone {
        system::choose_output(&program.data, program.state.settings.get(table::AUDIO_OUTPUT));
    }
    if options.web {
        let fixed = remote::Fixed {
            shown: program.shown.clone(),
            texts,
            programmes,
            theme,
            logo_dirs: logos::folders(&program.state.settings),
            channel_dir: program.zapit.clone(),
            languages: program.iso_codes.clone(),
        };
        program.web = Some(webserver::WebServer::new(fixed, options.config.clone(), options.data.clone(), secrets));
        program.start_web();
        program.serve_streams();
    }
    let at_start = |(slot, share): (usize, nn_config::lists::Share)| {
        let mut secrets = program.secrets.lock().unwrap_or_else(PoisonError::into_inner);
        let password = secrets.get(&nn_config::lists::Share::password_key(slot)).unwrap_or_default();
        (share, network::Hidden(password))
    };
    let shares = program.state.settings.shares().into_iter().enumerate();
    let shares = shares.filter(|(_, share)| share.mount_at_start && !share.host.is_empty());
    network::mount_at_start(shares.map(at_start).collect())?;
    println!("[start] ready after {} ms", started.elapsed().as_millis());
    program.find_plugins()?;
    program.load_web_lists()?;
    let moment = program.moment();
    program.state.tick(moment);
    if is_first {
        let initial = options.config.join("initial");
        program.state.begin_wizard(start_picture, initial.is_dir().then_some(initial));
    }
    program.state.settings.set(table::SHUTDOWN_TIMER_RECORD_TYPE, false);
    if for_recording {
        program.state.set_woken();
    }
    if !by_clock {
        program.scripts.run("deepstandby.off");
    }
    program.state.set_video_modes(program.hal.video_modes());
    program.state.set_can_pip(program.hal.can_pip());
    program.hal.set_video_mode(program.state.settings.get(table::VIDEO_MODE) as i32);
    program.tell_boot_loader();
    if program.greeting.is_none() {
        program.keep_boot_picture();
    }
    program.show_picture();
    let asked = program.sender.clone();
    program.hal.cec_listen(Some(Box::new(move |request| {
        let _ = asked.send(Event::Cec(request));
    })));
    program.without_cec = for_recording;
    if !for_recording {
        program.hal.set_cec(&cec(&program.state.settings));
    }
    let effects = if in_standby {
        let mut effects = vec![Effect::Volume(program.state.volume())];
        effects.extend(program.state.go_to_standby(true));
        effects
    } else {
        program.state.start()
    };
    program.run(effects)?;
    if let Some(script) = &options.plugin {
        program.start_plugin(&plugins::Found::alone(script, program.state.language()))?;
    }

    let mut keys = keys::Keys::default();
    loop {
        let moment = program.moment();
        program.load.tick(moment.now.div_euclid(60));
        let mut effects = program.state.tick(moment);
        effects.extend(program.state.timeout(Instant::now()));
        if program.state.wants_reception().is_some_and(|at| at <= Instant::now()) {
            let on = remote::Host::reception(&program);
            effects.extend(program.state.receive(on));
        }
        program.run(effects)?;
        if let Some(exit) = program.exit {
            return program.end(exit);
        }
        program.guide.keep(program.state.is_in_standby());
        program.state.set_streaming(program.streams.is_on());
        program.scan_guide()?;
        program.read_radio_text()?;
        let minute = Duration::from_secs(60 - moment.now.rem_euclid(60) as u64);
        // the clock may become right at any time
        let mut wait = if moment.right { minute } else { Duration::from_secs(1) };
        if let Some(end) = [program.state.deadline(), program.state.wants_reception()].into_iter().flatten().min() {
            wait = wait.min(end.saturating_duration_since(Instant::now()));
        }
        if program.state.shows_clock() {
            wait = wait.min(nn_hal::to_next_second());
        }
        if let Some(at) = program.state.next_timer() {
            wait = wait.min(Duration::from_secs(at.saturating_sub(moment.now).max(0) as u64));
        }
        if program.state.shows_code() {
            wait = wait.min(Duration::from_millis(500));
            if program.web.as_ref().is_some_and(|web| web.code_was_used()) {
                let effects = program.state.device_was_paired();
                program.run(effects)?;
            }
        }
        program.look_after_greeting();
        if program.pip.as_ref().is_some_and(|pip| !pip.is_seen) {
            wait = wait.min(Duration::from_millis(100));
        }
        if program.pending.is_some() || program.greeting.is_some() {
            wait = wait.min(Duration::from_millis(10));
        }
        if let Some(time) = program.show_subtitles() {
            wait = wait.min(time);
        }
        if let Some(at) = program.tell_displays() {
            wait = wait.min(at.saturating_duration_since(Instant::now()));
        }
        program.speak();
        match events.recv_timeout(wait) {
            Ok(Event::Key(key)) => {
                program.end_greeting();
                if program.state.has_page() {
                    program.key_for_page(key);
                    continue;
                }
                if key.state == KeyState::Down {
                    program.speaker.stop();
                    program.state.viewer_pressed();
                }
                program.state.set_repeats(key.state == KeyState::Repeat);
                let times = keys::Times::of(&program.state.settings);
                if program.state.wants_key() {
                    if let Some(mut press) = keys.press(key, Instant::now(), true, times) {
                        press.held &= program.state.profile().can_hold;
                        let effects = program.state.key_chosen(press);
                        program.run(effects)?;
                    }
                    continue;
                }
                if let Some(action) = keys.action(key, Instant::now(), program.state.profile(), times) {
                    let effects = program.state.act_by_remote(action);
                    program.run(effects)?;
                }
            }
            Ok(Event::Tuned(tuned)) => program.tuned(tuned)?,
            Ok(Event::WrongTables(serial, channel)) => {
                program.tuner.set_tables(channel, None);
                if program.on.as_ref().is_some_and(|(on, _)| *on == serial) {
                    println!("[zap] the tables are not where they were, reading them");
                    program.run(vec![Effect::Zap(channel)])?;
                }
            }
            Ok(Event::PipTables(serial, tuner, pmt)) => {
                if program.pip.as_ref().is_some_and(|pip| pip.serial == serial) {
                    program.show_pip(tuner, &pmt)?;
                }
            }
            Ok(Event::Tables(serial, channel, known)) => {
                program.tuner.set_tables(channel, Some(known.clone()));
                let (_, pmt) = known;
                if program.on.as_ref().is_some_and(|(on, _)| *on == serial) {
                    if let Some(tuner) = program.state.tuner() {
                        program.follow_apps(serial, tuner::demux(tuner), pmt.applications);
                    }
                    let effects = program.state.tables_changed(pmt);
                    program.run(effects)?;
                }
            }
            Ok(Event::Services(transponder, changed)) => {
                program.compared.done(transponder, program.started.elapsed());
                println!("[lists] transponder {:x}: {}", transponder.0, if changed { "changed" } else { "as stored" });
                if changed {
                    remote::Host::reload_lists(&mut program);
                }
            }
            Ok(Event::Apps(serial, apps)) => {
                if program.on.as_ref().is_some_and(|(on, _)| *on == serial) {
                    program.state.apps_found(apps);
                }
            }
            Ok(Event::Browser(id, news)) => {
                let effects = match news {
                    browser::News::Said(line) => program.state.browser_said(id, &line),
                    browser::News::Gone => program.state.browser_gone(id),
                };
                program.run(effects)?;
            }
            Ok(Event::Resolved(id, text)) => {
                let effects = program.state.resolved(id, &text);
                program.run(effects)?;
            }
            Ok(Event::Recording(news)) => program.recording_news(news)?,
            Ok(Event::Film(news)) => program.film_news(news)?,
            Ok(Event::WebList(news)) => {
                if program.loaded.take(news) {
                    remote::Host::reload_lists(&mut program);
                }
            }
            Ok(Event::Found(found)) => {
                program.finding &= !matches!(found, films::Found::All(_));
                let effects = program.state.films_found(found);
                program.run(effects)?;
            }
            Ok(Event::Media(news)) => {
                let effects = program.state.media_news(news);
                program.run(effects)?;
            }
            Ok(Event::Recorded(wants, recorded)) => {
                let effects = program.state.recorded_found(wants, &recorded);
                program.run(effects)?;
            }
            Ok(Event::Name(zap, host, name)) => {
                let effects = program.state.name_checked(zap, &host, &name);
                program.run(effects)?;
            }
            Ok(Event::Covered) => {
                let effects = program.state.cover_changed();
                program.run(effects)?;
            }
            Ok(Event::Assistant(serial, news)) if program.assistant.is_current(serial) => {
                let effects = program.state.assistant_news(news);
                program.run(effects)?;
            }
            Ok(Event::Assistant(..)) => {}
            Ok(Event::Others(news)) => {
                let effects = program.state.others_news(news);
                program.run(effects)?;
            }
            Ok(Event::Loaded(news)) => {
                if let loads::News::Done(_, Ok(done)) = &news
                    && program.state.settings.get(table::AUTO_COVER)
                {
                    program.fetch_cover(done.path.clone(), false);
                }
                let effects = program.state.loaded(news);
                program.run(effects)?;
            }
            Ok(Event::Cut(news)) => {
                let effects = match news {
                    films::Cut::At(percent) => program.state.cut_goes_on(percent),
                    films::Cut::Done(why) => program.state.cut_done(why.as_deref()),
                };
                program.run(effects)?;
            }
            Ok(Event::NotDeleted(why)) => {
                let effects = program.state.film_not_deleted(&why);
                program.run(effects)?;
            }
            Ok(Event::News(guide::News::Scanned(serial))) => {
                if let Some(serial) = program.guide_scan.read(serial) {
                    println!("[guide] that transponder is read");
                    program.tuner.release(serial);
                }
            }
            Ok(Event::News(news)) => {
                if let guide::News::Guide(nn_epg::read::Notice::Complete(channel)) = news {
                    program.guide_scan.is_known(channel, &program.lists);
                }
                let notice = if let News::Guide(notice) = news { Some(notice) } else { None };
                let effects = program.state.guide_changed(notice);
                program.run(effects)?;
            }
            Ok(Event::Caption(serial, cue)) => {
                let now = program.hal.live_pts().map(Pts::new);
                program.subtitles.push(serial, cue, now);
            }
            Ok(Event::Boxes(hosts)) => {
                program.boxes.set_hosts(hosts);
                program.load_web_lists()?;
                remote::Host::reload_lists(&mut program);
            }
            Ok(Event::Stream(news)) => {
                program.stream(news).unwrap_or_else(|e| eprintln!("[stream] {e}"));
            }
            Ok(Event::RadioText(serial, text)) => {
                if program.radio_text.serial == serial {
                    let effects = program.state.set_radio_text(text);
                    program.run(effects)?;
                }
            }
            Ok(Event::Pages(pid, news)) => {
                if program.teletext.as_ref().is_some_and(|(on, _)| *on == pid) {
                    let effects = program.state.pages_received(&news);
                    program.run(effects)?;
                }
            }
            Ok(Event::Plugin) => {
                let effects = program.plugins.pump(&mut program.state);
                program.run(effects)?;
            }
            Ok(Event::Typed(press)) => {
                if program.keyboard.is_some() {
                    program.state.viewer_pressed();
                    let effects = program.state.typed(press);
                    program.run(effects)?;
                }
            }
            Ok(Event::Program(news)) => program.program_news(news)?,
            Ok(Event::Games(library)) => {
                let effects = program.state.games_found(library);
                program.run(effects)?;
            }
            Ok(Event::Cover(news)) => {
                let effects = program.state.cover_news(news);
                program.run(effects)?;
            }
            Ok(Event::Picture(wanted, image)) => {
                program.state.pictures().put(wanted, image);
                let effects = program.state.picture_read();
                program.run(effects)?;
            }
            Ok(Event::Still(wanted, image)) => {
                let effects = program.state.still_found(&wanted, image);
                program.run(effects)?;
            }
            Ok(Event::Ask(job)) => {
                job(&mut program);
                if let Some(e) = program.broken.take() {
                    return Err(e);
                }
            }
            Ok(Event::Screenshot) => {
                if let Err(e) = program.screenshot(SCREENSHOT.as_ref()) {
                    eprintln!("[screenshot] {e}");
                }
            }
            Ok(Event::Scan(message)) => program.scan_message(message)?,
            Ok(Event::WebStopped) => program.start_web(),
            Ok(Event::Network(news)) => {
                let effects = program.state.network_news(news);
                program.run(effects)?;
            }
            Ok(Event::Managed(news)) => {
                let effects = program.state.manage_news(news);
                program.run(effects)?;
            }
            Ok(Event::Restored) => {
                program.keeps_files = true;
                program.exit = Some(Exit::Reboot);
            }
            Ok(Event::Drives(news)) => {
                let effects = program.state.drive_news(news);
                program.run(effects)?;
            }
            Ok(Event::Update(news)) => {
                let effects = program.state.update_news(news);
                program.run(effects)?;
            }
            Ok(Event::Cec(request)) => program.cec_request(request)?,
            Ok(Event::Quit) | Err(RecvTimeoutError::Disconnected) => return program.end(Exit::Quit),
            Err(RecvTimeoutError::Timeout) => {}
        }
        program.look_for_picture()?;
        program.look_for_pip()?;
    }
}
