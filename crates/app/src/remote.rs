//! What the web server asks of the program. Its threads never touch the state: they send the main loop something to
//! do and wait a moment for the answer. What may be read from any thread, as the guide and the lists, is read here.

mod bouquets;
mod casts;
mod drives;
mod library;
mod lists;
mod media;
pub mod picture;
mod timers;
mod tools;

#[cfg(test)]
mod tests;

use crate::state::reception::Reception;
use crate::state::{Effect, Exit, Programmes, State, programmes};
use crate::{online, recorder, sysinfo};
pub use lists::Shown;
use nn_config::{Settings, table};
use nn_dvb::ChannelId;
use nn_epg::{Entry, EventId, Field, NowNext, Search};
use nn_locale::Texts;
use nn_secrets::{Secrets, Store};
use nn_web::access::Access;
use nn_web::cert::Certificates;
use nn_web::config::{Config, Directories};
use nn_web::http::Limits;
use nn_web::mcp::Clients;
use nn_web::pairing::{Pairing, Question, Viewer};
use nn_web::site::Site;
use nn_web::start::Servers;
use nn_web::surroundings::Linux;
use nn_web::tv::*;

use lists::Known;
use picture::Capture;
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

/// How long the main loop may take to get to something.
const PATIENCE: Duration = Duration::from_secs(5);
/// Taking the picture of the screen takes longer.
const CAPTURE_PATIENCE: Duration = Duration::from_secs(20);

/// The program, as far as the main loop does something for the web server.
pub trait Host {
    fn state(&mut self) -> &mut State;
    fn run(&mut self, effects: Vec<Effect>);
    fn settings(&mut self) -> &mut Settings;
    /// Saves them and tells who has a copy. False if they were not written.
    fn settings_changed(&mut self) -> bool;
    /// None if the box cannot do it.
    fn capture(&mut self, shot: Shot) -> Option<Capture>;
    /// Reads the channel lists again. False if they cannot be read; then the old ones stay.
    fn reload_lists(&mut self) -> bool;
    fn reception(&self) -> Reception;
}

fn hit_of(offer: &Offer) -> online::Hit {
    online::Hit {
        title: offer.title.clone(),
        about: offer.about.clone(),
        address: offer.address.clone(),
        length: Duration::from_secs(offer.duration),
        ..online::Hit::default()
    }
}

/// Something for the main loop to do.
pub type Job = Box<dyn FnOnce(&mut dyn Host) + Send>;

/// What does not change while the program runs, or only by way of the web server.
#[derive(Clone)]
pub struct Fixed {
    pub shown: Shown,
    pub texts: Arc<Texts>,
    pub programmes: Programmes,
    pub theme: Arc<Mutex<Theme>>,
    pub logo_dirs: Vec<PathBuf>,
    /// Where `services.xml` and the bouquets are.
    pub channel_dir: PathBuf,
    /// `iso-639.tab`: the codes of the languages.
    pub languages: PathBuf,
}

/// Copies of settings, for questions that come often.
struct Kept {
    record_dir: PathBuf,
    timeshift_dir: PathBuf,
    movie_dir: PathBuf,
    enabled: bool,
    public_url: String,
    takes_casts: bool,
}

impl Kept {
    fn new(settings: &Settings) -> Self {
        Self {
            record_dir: settings.get(table::NETWORK_NFS_RECORDINGDIR).into(),
            timeshift_dir: settings.get(table::TIMESHIFTDIR).into(),
            movie_dir: settings.get(table::NETWORK_NFS_MOVIEDIR).into(),
            enabled: settings.get(table::ASSISTANT_BOX_SERVER),
            public_url: settings.get(table::ASSISTANT_BOX_SERVER_URL),
            takes_casts: settings.get(table::RENDERER),
        }
    }
}

/// The token of the server for assistants.
pub const TOKEN: &str = "assistant_box_server_token";

/// The copies the web server has.
pub struct Copies(Arc<Mutex<Kept>>);

impl Copies {
    pub fn renew(&self, settings: &Settings) {
        *lock(&self.0) = Kept::new(settings);
    }
}

pub struct Remote {
    /// False when the main loop is gone.
    send: Box<dyn Fn(Job) -> bool + Send + Sync>,
    fixed: Fixed,
    language: String,
    kept: Arc<Mutex<Kept>>,
    /// Slow: they may ask another program.
    secrets: Arc<Mutex<Secrets>>,
    /// Held by the client that presses keys.
    pressing: Mutex<()>,
}

// what one thread leaves behind is still whole
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The ISO 639-1 code of a language that is named as its file is.
pub fn language_code(table: &Path, name: &str) -> String {
    let name = name.split('-').next().unwrap_or(name);
    // the files have the names the people who speak them use, the table has the English ones
    let known = [("english", "en"), ("deutsch", "de"), ("nederlands", "nl"), ("slovak", "sk")];
    if let Some((_, code)) = known.iter().find(|(known, _)| *known == name) {
        return (*code).into();
    }
    let text = std::fs::read_to_string(table).unwrap_or_default();
    let code = text.lines().find_map(|line| {
        let fields: Vec<&str> = line.split('\t').collect();
        let code = fields.get(2).filter(|code| code.len() == 2)?;
        fields.iter().any(|field| field.eq_ignore_ascii_case(name)).then(|| (*code).to_owned())
    });
    code.unwrap_or_else(|| "en".into())
}

pub fn theme(theme: &nn_ui::Theme) -> Theme {
    let colour = |c: u32| Colour((c >> 16) as u8, (c >> 8) as u8, c as u8);
    Theme {
        accent: colour(theme.selected[0]),
        accent_text: colour(theme.selected_text),
        second: colour(nn_ui::tint::second(theme).unwrap_or(theme.head[0])),
        rounded: theme.rounded_corners,
    }
}

impl Remote {
    /// `send` hands something to the main loop.
    pub fn new(
        fixed: Fixed,
        settings: &Settings,
        secrets: Arc<Mutex<Secrets>>,
        send: impl Fn(Job) -> bool + Send + Sync + 'static,
    ) -> Self {
        Self {
            send: Box::new(send),
            language: language_code(&fixed.languages, fixed.texts.language()),
            fixed,
            kept: Arc::new(Mutex::new(Kept::new(settings))),
            secrets,
            pressing: Mutex::new(()),
        }
    }

    pub fn copies(&self) -> Copies {
        Copies(self.kept.clone())
    }

    /// Has the main loop do something and waits for the answer. None if it does not get to it; then it is not done
    /// later either, when nobody expects it any more.
    fn ask_for<T: Send + 'static>(
        &self,
        patience: Duration,
        job: impl FnOnce(&mut dyn Host) -> T + Send + 'static,
    ) -> Option<T> {
        let (answer, answers) = mpsc::sync_channel(1);
        let taken = Arc::new(AtomicBool::new(false));
        let mine = taken.clone();
        let sent = (self.send)(Box::new(move |host| {
            if !mine.swap(true, Ordering::Relaxed) {
                let _ = answer.send(job(host));
            }
        }));
        if !sent {
            return None;
        }
        match answers.recv_timeout(patience) {
            Ok(answer) => Some(answer),
            // it has begun, so the answer comes
            Err(RecvTimeoutError::Timeout) if taken.swap(true, Ordering::Relaxed) => answers.recv().ok(),
            Err(_) => None,
        }
    }

    fn ask<T: Send + 'static>(&self, job: impl FnOnce(&mut dyn Host) -> T + Send + 'static) -> Option<T> {
        self.ask_for(PATIENCE, job)
    }

    /// The same for what has effects.
    fn act<T: Send + 'static>(&self, job: impl FnOnce(&mut State) -> (T, Vec<Effect>) + Send + 'static) -> Option<T> {
        self.ask(move |host| {
            let (answer, effects) = job(host.state());
            host.run(effects);
            answer
        })
    }

    // --- for the assistant on the box ---

    /// By its whole name or its number.
    pub fn knows_channel(&self, name: &str) -> bool {
        let is_it = |own: &str, number: u32| {
            let own = own.to_lowercase();
            own == name || own.strip_suffix(" hd") == Some(name) || name.parse() == Ok(number)
        };
        let known = self.known();
        let mut all = known.of_mode(false).chain(known.of_mode(true));
        all.any(|channel| is_it(channel.display_name(), channel.number))
    }

    pub fn name_of_current(&self) -> Option<String> {
        let id = self.ask(|host| host.state().current()).flatten()?;
        Some(self.known().channels.get(id)?.display_name().to_owned())
    }

    pub fn volume_now(&self) -> i64 {
        self.ask(|host| host.state().volume()).unwrap_or(0).into()
    }

    /// The window of the assistant makes room. False if it is not there.
    pub fn leave_assistant(&self) -> bool {
        self.act(State::leave_assistant).unwrap_or(false)
    }

    pub fn return_to_assistant(&self) {
        self.act(|state| ((), state.return_to_assistant()));
    }

    fn known(&self) -> Arc<Known> {
        self.fixed.shown.get()
    }

    fn is_radio(&self) -> bool {
        self.ask(|host| host.state().is_radio()).unwrap_or_default()
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        lock(&self.kept)
    }
}

impl Viewer for Remote {
    fn ask(&self, question: Question) -> bool {
        self.act(|state| state.ask_viewer(question)).unwrap_or(false)
    }
}

impl Look for Remote {
    fn language(&self) -> String {
        self.language.clone()
    }

    fn text(&self, key: &str) -> String {
        self.fixed.texts.get(key).to_owned()
    }

    fn texts(&self, start: &str) -> BTreeMap<String, String> {
        self.fixed.texts.starting(start).map(|(key, text)| (key.to_owned(), text.to_owned())).collect()
    }

    fn genre(&self, content: u8) -> String {
        self.text(&programmes::genre(content))
    }

    fn theme(&self) -> Theme {
        *lock(&self.fixed.theme)
    }
}

impl Live for Remote {
    fn channels(&self) -> Arc<Channels> {
        self.known().channels.clone()
    }

    fn mode(&self) -> Mode {
        self.ask(|host| host.state().mode()).unwrap_or_default()
    }

    fn current(&self) -> Option<ChannelId> {
        self.ask(|host| host.state().current()).flatten()
    }

    fn streams(&self) -> Streams {
        self.ask(|host| host.state().streams()).unwrap_or_default()
    }

    fn can_zap(&self, channel: ChannelId) -> bool {
        self.ask(move |host| host.state().can_zap(channel)).unwrap_or(false)
    }

    fn zap(&self, channel: ChannelId) -> bool {
        let zapped = self.act(move |state| {
            let mut effects = state.end_plugins();
            let zapped = state.zap_from_outside(channel);
            let done = zapped.is_some();
            effects.extend(zapped.into_iter().flat_map(|(_, effects)| effects));
            (done, effects)
        });
        zapped.unwrap_or(false)
    }

    fn standby(&self, on: bool, cec: bool) -> bool {
        self.act(move |state| (true, if on { state.go_to_standby(cec) } else { state.wake(cec) })).unwrap_or(false)
    }

    fn power(&self, what: Power) -> bool {
        self.act(move |state| {
            let effects = match what {
                Power::Restart => state.exit(Exit::Restart, false),
                Power::Reboot => state.exit(Exit::Reboot, false),
                Power::Shutdown => state.shut_down(),
            };
            (true, effects)
        })
        .unwrap_or(false)
    }

    fn message(&self, message: Message) {
        self.act(move |state| ((), state.show_note(&message)));
    }

    fn press(&self, key: u16) -> Result<(), NoScreen> {
        let pressed = self.act(move |state| match state.press(key) {
            Some(effects) => (Ok(()), effects),
            None => (Err(NoScreen::ForTheViewer), Vec::new()),
        });
        pressed.unwrap_or(Err(NoScreen::Impossible))
    }

    fn screenshot(&self, shot: Shot) -> Result<Vec<u8>, NoScreen> {
        let capture = self.ask_for(CAPTURE_PATIENCE, move |host| {
            if host.state().is_for_viewer() {
                return Err(NoScreen::ForTheViewer);
            }
            host.capture(shot).ok_or(NoScreen::Impossible)
        });
        // the main loop does not wait for this
        let picture = capture.unwrap_or(Err(NoScreen::Impossible))?.encode(shot.jpeg);
        picture.map_err(|e| {
            eprintln!("[remote] {e}");
            NoScreen::Impossible
        })
    }

    fn has_page(&self) -> bool {
        self.ask(|host| host.state().has_page()).unwrap_or(false)
    }

    fn logo(&self, channel: ChannelId) -> Option<PathBuf> {
        crate::logos::find(&self.fixed.logo_dirs, self.known().channels.get(channel)?)
    }

    fn model(&self) -> Model {
        sysinfo::model()
    }

    fn stream_port(&self) -> u16 {
        let port = self.ask(|host| host.state().settings.get(table::STREAMING_PORT));
        port.and_then(|port| port.try_into().ok()).unwrap_or(0)
    }
}

impl Guide for Remote {
    fn now_next(&self, channel: ChannelId) -> NowNext {
        let guide = &self.fixed.programmes;
        guide.store.read().now_next(channel, nn_hal::now(), &guide.languages)
    }

    fn list(&self, channel: ChannelId) -> Vec<Entry> {
        let guide = &self.fixed.programmes;
        guide.store.read().list(channel, &guide.languages)
    }

    fn broadcast(&self, id: u64, start: Option<i64>) -> Option<Broadcast> {
        let guide = &self.fixed.programmes;
        let event = guide.store.read().event(EventId(id))?;
        if start.is_some_and(|start| start != event.start) {
            return None;
        }
        let languages = &guide.languages;
        Some(Broadcast {
            id,
            start: event.start,
            duration: event.duration,
            title: event.title(languages),
            info1: event.text(languages),
            info2: event.extended(languages),
            content: event.content,
            age: event.age(),
        })
    }

    fn library(&self, channel: ChannelId, entry: &Entry) -> Result<Library, String> {
        let guide = &self.fixed.programmes;
        let event = guide.store.read().event(entry.id);
        let texts = event.map(|event| (event.text(&guide.languages), event.extended(&guide.languages)));
        let (episode, about) = texts.unwrap_or_default();
        let name = self.known().channels.all.get(&channel).map_or("", |channel| channel.display_name()).to_owned();
        let found = online::look(&online::Wanted::new(name, entry, episode, about))?;
        let offer = |hit: online::Hit| Offer {
            title: hit.title,
            channel: hit.channel,
            start: hit.start,
            duration: hit.length.as_secs(),
            address: hit.address,
            about: hit.about,
        };
        let is_first = self.ask(|host| host.state().settings.get(table::RECORDING_LIBRARY)).unwrap_or(false);
        let all = found.all.into_iter().map(offer).collect();
        Ok(Library { sure: found.sure.map(offer), all, is_first, is_certain: found.is_certain })
    }

    fn search(&self, words: &str, everywhere: bool) -> Vec<Entry> {
        let guide = &self.fixed.programmes;
        let field = if everywhere { Field::All } else { Field::Title };
        let mut found = guide.store.read().search(&Search::new(words, field), None, &guide.languages);
        let now = nn_hal::now();
        found.retain(|entry| entry.end() > now);
        found
    }
}

/// Where the servers have their files.
pub struct Places<'a> {
    /// The CONFIGDIR.
    pub config: &'a Path,
    /// The DATADIR.
    pub data: &'a Path,
    /// For address and token, which the programs of the box read.
    pub run: &'a Path,
}

/// What the file of the old server says.
pub fn config(places: &Places) -> io::Result<Config> {
    let own = places.data.join("neutrino/httpd");
    let dirs = Directories { own, replacing: "/var/tuxbox/httpd".into(), hosted: "/mnt/hosted".into() };
    Config::load(&places.config.join("nhttpd.conf"), &dirs)
}

/// Starts the servers; what they cannot do is a line in the log.
pub fn start(remote: Remote, config: &Config, places: &Places) -> io::Result<Servers> {
    let kept = remote.kept.clone();
    let public_url = move || lock(&kept).public_url.clone();
    let surroundings = Arc::new(Linux::new("/", public_url, recorder::local));
    let pairing = Arc::new(Pairing::new(places.config.join("web-devices.json"), surroundings.clone()));
    let access = Access::new(config, surroundings.clone(), pairing);
    let clients = Arc::new(Clients::new(places.config.join("mcp-oauth.json"), surroundings));
    let certificates = Certificates::new(places.config.join("https"));
    let site = Site::new(config, access, certificates, clients, Arc::new(remote));
    let servers = Servers::start(Arc::new(site), config, places.run, Limits::default())?;
    for problem in &servers.problems {
        eprintln!("[web] {problem}");
    }
    Ok(servers)
}

/// Where passwords and keys are, the best place first.
pub fn secrets(config: &Path) -> Secrets {
    let creds = nn_secrets::SystemdCreds::new(config.join("credentials"));
    let sealed = nn_secrets::SealedFile::new(config.join("secrets.conf"), "/var/tuxbox/secrets.key");
    let creds = creds.map(|creds| Box::new(creds) as Box<dyn Store>);
    Secrets::new(creds.into_iter().chain([Box::new(sealed) as Box<dyn Store>]).collect())
}
