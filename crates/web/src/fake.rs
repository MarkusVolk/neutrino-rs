//! A box for the tests, and a server that is asked without a network.

use crate::access::Access;
use crate::cert::Certificates;
use crate::config::Config;
use crate::http::{Body, Handler, Headers, Request, Response};
use crate::mcp::Clients;
use crate::pairing::{Pairing, Question, Viewer};
use crate::site::{Ports, Site};
use crate::surroundings::fake::Fake;
use crate::testdir::TestDir;
use crate::tv::*;
use nn_config::lists::Share;
use nn_dvb::lists::Channel;
use nn_dvb::{ChannelId, TransponderId};
use nn_epg::{Entry, EventId, NowNext};
use nn_timer::{Change, NewTimer, NoRule, Programme, Rule, SeriesRules, Target, Timer, Tracks, World};
use serde_json::{Map, Value};
use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

/// The time in the tests, 2027-01-15 08:00 UTC.
pub const NOW: i64 = 1_800_000_000;

#[derive(Default)]
pub struct State {
    pub questions: Vec<Question>,
    /// What the server had the box do.
    pub done: Vec<String>,
    pub channels: Arc<Channels>,
    pub mode: Mode,
    pub current: Option<ChannelId>,
    pub streams: Streams,
    /// No tuner is free, a question is on the screen, or the box takes nothing.
    pub no_tuner: bool,
    pub no_screen: Option<NoScreen>,
    pub has_page: bool,
    pub refuses: bool,
    pub logo: Option<PathBuf>,
    pub guide: Vec<Entry>,
    pub broadcasts: Vec<Broadcast>,
    pub timers: OwnTimers,
    pub rules: SeriesRules,
    pub record_dir: PathBuf,
    pub timeshift_dir: PathBuf,
    pub recording: bool,
    pub playing: bool,
    pub mounts: Vec<Mount>,
    pub drives: Vec<Drive>,
    pub desktop: bool,
    pub shares: Vec<Share>,
    pub passwords: BTreeMap<usize, String>,
    pub no_mount: Option<NoMount>,
    pub assistant: AssistantSettings,
    /// The program does not get to anything.
    pub is_busy: bool,
    pub is_stopped: bool,
    pub is_muted: bool,
    pub is_locked: bool,
    pub no_signal: bool,
    pub pids: Pids,
    pub sub_channels: Vec<(ChannelId, String)>,
    pub edits: Vec<Edit>,
    pub web_lists: WebLists,
    pub movie_dirs: Vec<PathBuf>,
    pub channel_dir: PathBuf,
    pub takes_no_casts: bool,
    pub cast: Option<Cast>,
    pub casting: Casting,
}

#[derive(Default)]
pub struct FakeTv(Mutex<State>);

impl FakeTv {
    pub fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap()
    }

    /// The viewer answers the question on the screen.
    pub fn say(&self, yes: bool) {
        let question = self.state().questions.pop().unwrap();
        question.answer(yes);
    }

    pub fn did(&self) -> Vec<String> {
        std::mem::take(&mut self.state().done)
    }

    fn does(&self, what: impl Into<String>) -> bool {
        let mut state = self.state();
        state.done.push(what.into());
        !state.refuses
    }
}

impl Viewer for FakeTv {
    fn ask(&self, question: Question) -> bool {
        self.state().questions.push(question);
        true
    }
}

impl Look for FakeTv {
    fn language(&self) -> String {
        "de".into()
    }

    fn text(&self, key: &str) -> String {
        format!("<{key}>")
    }

    fn texts(&self, start: &str) -> BTreeMap<String, String> {
        BTreeMap::from([("a".into(), format!("{start}a"))])
    }

    fn genre(&self, content: u8) -> String {
        format!("genre {content:x}")
    }

    fn theme(&self) -> Theme {
        Theme { accent: Colour(0, 0x80, 0xff), accent_text: Colour(1, 2, 3), second: Colour(4, 5, 6), rounded: true }
    }
}

impl Live for FakeTv {
    fn channels(&self) -> Arc<Channels> {
        self.state().channels.clone()
    }

    fn mode(&self) -> Mode {
        self.state().mode
    }

    fn current(&self) -> Option<ChannelId> {
        self.state().current
    }

    fn streams(&self) -> Streams {
        self.state().streams.clone()
    }

    fn can_zap(&self, _: ChannelId) -> bool {
        !self.state().no_tuner
    }

    fn zap(&self, channel: ChannelId) -> bool {
        self.does(format!("zap {channel}"))
    }

    fn standby(&self, on: bool, cec: bool) -> bool {
        self.does(format!("standby {on} cec {cec}"))
    }

    fn power(&self, what: Power) -> bool {
        self.does(format!("{what:?}"))
    }

    fn message(&self, message: Message) {
        self.does(format!("{message:?}"));
    }

    fn press(&self, key: u16) -> Result<(), NoScreen> {
        self.does(format!("key {key}"));
        self.state().no_screen.map_or(Ok(()), Err)
    }

    fn screenshot(&self, shot: Shot) -> Result<Vec<u8>, NoScreen> {
        self.does(format!("{shot:?}"));
        self.state().no_screen.map_or(Ok(b"picture".into()), Err)
    }

    fn has_page(&self) -> bool {
        self.state().has_page
    }

    fn logo(&self, _: ChannelId) -> Option<PathBuf> {
        self.state().logo.clone()
    }

    fn model(&self) -> Model {
        Model { vendor: "Vendor".into(), name: "Box".into(), chipset: "chip".into() }
    }

    fn stream_port(&self) -> u16 {
        31339
    }
}

impl Guide for FakeTv {
    fn now_next(&self, channel: ChannelId) -> NowNext {
        let list = self.list(channel);
        let current = list.iter().find(|entry| entry.start <= NOW && NOW < entry.end()).cloned();
        let next = list.iter().find(|entry| entry.start > NOW).cloned();
        NowNext { any: !list.is_empty(), current, next, ..NowNext::default() }
    }

    fn list(&self, channel: ChannelId) -> Vec<Entry> {
        self.state().guide.iter().filter(|entry| entry.channel == channel).cloned().collect()
    }

    fn library(&self, _: ChannelId, entry: &Entry) -> Result<Library, String> {
        let offer = Offer { title: entry.title.clone(), address: "https://a/b".into(), ..Offer::default() };
        match entry.title.as_str() {
            "none" => Err("no answer".into()),
            _ => Ok(Library { sure: Some(offer.clone()), all: vec![offer], is_first: true, is_certain: true }),
        }
    }

    fn broadcast(&self, id: u64, start: Option<i64>) -> Option<Broadcast> {
        let state = self.state();
        state.broadcasts.iter().find(|b| b.id == id && start.is_none_or(|start| start == b.start)).cloned()
    }

    fn search(&self, words: &str, everywhere: bool) -> Vec<Entry> {
        let has = |entry: &&Entry| entry.title.contains(words) || everywhere && entry.text.contains(words);
        let mut found: Vec<Entry> = self.state().guide.iter().filter(has).cloned().collect();
        found.sort_by_key(|entry| entry.start);
        found
    }
}

impl Extras for FakeTv {
    fn set_mode(&self, radio: bool) -> bool {
        self.state().mode = if radio { Mode::Radio } else { Mode::Tv };
        true
    }

    fn record(&self, on: bool) -> bool {
        self.does(format!("record {on}"))
    }

    fn is_decoding(&self) -> bool {
        !self.state().is_stopped
    }

    fn set_decoding(&self, on: bool) -> bool {
        self.state().is_stopped = !on;
        true
    }

    fn is_guide_read(&self) -> bool {
        true
    }

    fn set_guide_read(&self, on: bool) -> bool {
        self.does(format!("guide {on}"))
    }

    fn volume(&self) -> u8 {
        35
    }

    fn is_muted(&self) -> bool {
        self.state().is_muted
    }

    fn set_volume(&self, percent: u8) {
        self.does(format!("volume {percent}"));
    }

    fn set_muted(&self, on: bool) {
        self.state().is_muted = on;
    }

    fn is_locked(&self) -> bool {
        self.state().is_locked
    }

    fn set_locked(&self, on: bool) -> bool {
        self.state().is_locked = on;
        true
    }

    fn picture(&self) -> Picture {
        Picture { width: 1920, height: 1080, rate: "50fps", format: "16:9" }
    }

    fn set_format(&self, format: &str) -> bool {
        self.does(format!("format {format}"))
    }

    fn sound(&self) -> String {
        "MPEG stereo (48000)".into()
    }

    fn ca_systems(&self) -> Vec<u16> {
        vec![0x1843, 0x0602, 0x0601, 0x7777]
    }

    fn pids(&self) -> Pids {
        self.state().pids.clone()
    }

    fn signal(&self) -> Option<Signal> {
        (!self.state().no_signal).then_some(Signal { strength: 80, quality: 100, errors: 5 })
    }

    fn sub_channels(&self) -> Vec<(ChannelId, String)> {
        self.state().sub_channels.clone()
    }

    fn zap_sub(&self, channel: ChannelId) -> bool {
        self.does(format!("zap sub {channel}"))
    }

    fn edit_bouquets(&self, edit: Edit) -> bool {
        self.state().edits.push(edit);
        true
    }

    fn save_bouquets(&self) -> bool {
        self.does("save bouquets")
    }

    fn reload_channels(&self, hard: bool) -> bool {
        self.does(format!("reload channels {hard}"))
    }

    fn reload_settings(&self) -> bool {
        self.does("reload settings")
    }

    fn reload_plugins(&self) -> bool {
        self.does("reload plugins")
    }

    fn start_plugin(&self, name: &str) -> bool {
        self.does(format!("plugin {name}"))
    }

    fn set_web_lists(&self, lists: WebLists) -> bool {
        self.state().web_lists = lists;
        true
    }

    fn channel_dir(&self) -> PathBuf {
        self.state().channel_dir.clone()
    }

    fn movie_dirs(&self) -> Vec<PathBuf> {
        self.state().movie_dirs.clone()
    }

    fn mac_address(&self) -> String {
        "02:00:00:AA:BB:CC".into()
    }

    fn wake(&self, mac: &str) -> bool {
        self.does(format!("wake {mac}"))
    }

    fn send_timers(&self, to: &str, by_name: bool, force: bool) -> bool {
        self.does(format!("send timers {to} {by_name} {force}")) && to == "other"
    }
}

impl Timers for FakeTv {
    fn timers(&self) -> Vec<Timer> {
        self.state().timers.0.list().to_vec()
    }

    fn conflicts(&self, start: i64, stop: i64, channel: ChannelId) -> Vec<Timer> {
        self.state().timers.0.conflicts(start, stop, Some(channel), &OneTuner).into_iter().cloned().collect()
    }

    fn add_timer(&self, timer: NewTimer) -> Option<u32> {
        self.state().timers.0.add(timer, true, &OneTuner).ok()
    }

    fn record_now(&self, target: Target, stop: i64) -> Option<u32> {
        Some(self.state().timers.0.add_running(target, NOW, stop, &OneTuner))
    }

    fn remove_timer(&self, id: u32) -> bool {
        self.state().timers.0.remove(id)
    }

    fn change_timer(&self, id: u32, change: Change, tracks: Option<Tracks>) -> bool {
        let timers = &mut self.state().timers.0;
        timers.change(id, change, &OneTuner) && tracks.is_none_or(|tracks| timers.set_tracks(id, tracks))
    }

    fn margins(&self) -> (i64, i64) {
        self.state().timers.0.margins()
    }

    fn series(&self) -> Vec<Rule> {
        self.state().rules.list().to_vec()
    }

    fn add_series(&self, title: &str, channel: ChannelId) -> Result<(Rule, usize), NoRule> {
        let mut state = self.state();
        let id = state.rules.add(title, channel, NOW)?;
        Ok((state.rules.list().iter().find(|rule| rule.id == id).unwrap().clone(), 3))
    }

    fn remove_series(&self, id: &str) -> bool {
        let mut state = self.state();
        let State { rules, timers, .. } = &mut *state;
        rules.remove(id, None, &mut timers.0)
    }
}

impl Recordings for FakeTv {
    fn record_dir(&self) -> PathBuf {
        self.state().record_dir.clone()
    }

    fn timeshift_dir(&self) -> PathBuf {
        self.state().timeshift_dir.clone()
    }

    fn set_record_dir(&self, dir: &Path) -> bool {
        self.state().record_dir = dir.into();
        self.does("record dir")
    }

    fn is_recording(&self) -> bool {
        self.state().recording
    }

    fn stop_timeshift(&self) {
        self.does("stop timeshift");
    }

    fn is_playing(&self) -> bool {
        self.state().playing
    }

    fn play(&self, file: &Path, title: &str) -> bool {
        self.does(format!("play {} {title}", file.file_name().unwrap().display()))
    }

    fn load(&self, _: ChannelId, entry: &Entry, offer: &Offer, is_sure: bool) -> bool {
        self.does(format!("load {} {} {is_sure}", entry.title, offer.address))
    }

    fn fetch_cover(&self, file: &Path, is_running: bool) -> bool {
        self.does(format!("cover {} {is_running}", file.file_name().unwrap().display()))
    }
}

impl Drives for FakeTv {
    fn can_mount(&self) -> bool {
        !self.state().desktop
    }

    fn mounts(&self) -> Vec<Mount> {
        self.state().mounts.clone()
    }

    fn drives(&self) -> Vec<Drive> {
        self.state().drives.clone()
    }

    fn mount_drive(&self, name: &str) -> bool {
        self.does(format!("mount {name}"))
    }

    fn unmount_drive(&self, name: &str) -> bool {
        self.does(format!("unmount {name}"))
    }

    fn shares(&self) -> Vec<Share> {
        self.state().shares.clone()
    }

    fn has_password(&self, slot: usize) -> bool {
        self.state().passwords.contains_key(&slot)
    }

    fn set_share(&self, slot: usize, share: &Share, password: Option<&str>) -> bool {
        let mut state = self.state();
        state.shares[slot] = share.clone();
        match password {
            None => {}
            Some("") => drop(state.passwords.remove(&slot)),
            Some(password) => drop(state.passwords.insert(slot, password.into())),
        }
        !state.refuses
    }

    fn mount_share(&self, slot: usize) -> Result<(), (NoMount, String)> {
        self.does(format!("mount share {slot}"));
        self.state().no_mount.map_or(Ok(()), |why| Err((why, "why".into())))
    }

    fn unmount(&self, point: &Path) -> bool {
        self.does(format!("unmount {}", point.display()))
    }

    fn find_hosts(&self) -> Result<Vec<Host>, String> {
        Ok(vec![Host { address: "192.168.0.20".into(), name: "nas".into(), smb: true, nfs: false }])
    }

    fn can_list_shares(&self) -> bool {
        true
    }

    fn list_shares(
        &self,
        host: &str,
        nfs: bool,
        user: &str,
        password: &str,
    ) -> Result<Vec<(String, String)>, (NoList, String)> {
        match (user, password) {
            ("me", "right") => Ok(vec![(format!("{host} {nfs}"), "comment".into())]),
            _ => Err((NoList::NeedsLogin, "sign in".into())),
        }
    }
}

impl Casts for FakeTv {
    fn takes_casts(&self) -> bool {
        !self.state().takes_no_casts
    }

    fn cast(&self, cast: &Cast) -> bool {
        self.state().cast = Some(cast.clone());
        self.does(format!("cast {}", cast.address))
    }

    fn casting(&self) -> Casting {
        self.state().casting
    }

    fn hold_cast(&self, on: bool) -> bool {
        self.does(format!("hold {on}"))
    }

    fn seek_cast(&self, to: Duration) -> bool {
        self.does(format!("seek {}", to.as_secs()))
    }

    fn stop_cast(&self) {
        self.does("stop cast");
    }
}

impl Assistant for FakeTv {
    fn assistant(&self) -> AssistantSettings {
        self.state().assistant.clone()
    }

    fn set_assistant(&self, settings: AssistantSettings) -> bool {
        let mut state = self.state();
        let is_taken = !state.is_busy;
        if is_taken {
            state.assistant = settings;
        }
        is_taken
    }

    fn run_tool(&self, name: &str, arguments: &Map<String, Value>, _: Duration) -> Result<(bool, String), String> {
        self.does(format!("{name} {}", Value::Object(arguments.clone())));
        if self.state().is_busy { Err("busy".into()) } else { Ok((name != "tv_zap", "done".into())) }
    }
}

pub fn channel(id: u64, number: u32, name: &str, service_type: u8) -> Channel {
    let id = ChannelId(id);
    Channel {
        id,
        transponder: (!id.is_web()).then(|| TransponderId::new(11494, 192, id.network_id(), id.stream_id())),
        position: if id.is_web() { 0 } else { 192 },
        name: name.into(),
        user_name: None,
        number,
        service_type,
        scrambled: false,
        locked: false,
        url: id.is_web().then(|| format!("http://stream.example/{number}")),
        present: true,
        is_new: false,
    }
}

pub const FIRST: u64 = 0xb35803f300012b66;
pub const SECOND: u64 = 0xb35803f300012b67;
pub const RADIO: u64 = 0xb35803f300012b68;
pub const WEB_TV: u64 = 0xffffffff00000001;
pub const WEB_TV_2: u64 = 0xffffffff00000002;

/// Two TV channels, one of the radio and two of the web in two bouquets. The guide of the second web channel is that
/// of the first channel.
pub fn channels() -> Channels {
    let all = [
        channel(FIRST, 1, "First", 0x19),
        channel(SECOND, 2, "Second \"HD\"", 1),
        channel(RADIO, 1, "Radio", 2),
        channel(WEB_TV, 3, "Web", 1),
        channel(WEB_TV_2, 4, "Web 2", 1),
    ];
    let user = Bouquet {
        name: "Favourites & more".into(),
        user: true,
        tv: vec![ChannelId(SECOND), ChannelId(FIRST)],
        ..Bouquet::default()
    };
    let provider = Bouquet {
        name: "Provider".into(),
        tv: vec![ChannelId(FIRST)],
        radio: vec![ChannelId(RADIO)],
        ..Bouquet::default()
    };
    Channels {
        all: all.into_iter().map(|channel| (channel.id, channel)).collect(),
        guides: [(ChannelId(WEB_TV_2), ChannelId(FIRST))].into(),
        bouquets: vec![user, provider],
        web_tv: true,
        web_radio: true,
    }
}

/// A programme of the first channel that started so many seconds ago.
pub fn entry(event: u16, since: i64, duration: u32, title: &str) -> Entry {
    let channel = ChannelId(FIRST);
    let text = format!("about {title}");
    Entry { channel, id: EventId::new(channel, event), start: NOW - since, duration, title: title.into(), text }
}

/// For the timers: a box with one tuner, without a guide, in Greenwich.
struct OneTuner;

pub struct OwnTimers(pub nn_timer::Timers);

impl Default for OwnTimers {
    fn default() -> Self {
        Self(nn_timer::Timers::new(None))
    }
}

impl World for OneTuner {
    fn offset(&self, _: i64) -> i64 {
        0
    }

    fn programmes(&self, _: ChannelId) -> Vec<Programme> {
        Vec::new()
    }

    fn fit(&self, channels: &[ChannelId]) -> bool {
        channels.iter().all(|channel| *channel == channels[0])
    }

    fn tuners(&self) -> usize {
        1
    }
}

pub struct Test {
    pub site: Site,
    pub tv: Arc<FakeTv>,
    pub world: Arc<Fake>,
    pub dir: TestDir,
}

/// A request from 192.168.0.9 over HTTP, unless something else is said.
pub fn request(method: &str, uri: &str) -> Request {
    Request {
        method: method.into(),
        uri: uri.into(),
        headers: Headers::from_iter([("Host", "192.168.0.7")]),
        body: Vec::new(),
        too_large: false,
        client: "192.168.0.9".parse().unwrap(),
        local: "192.168.0.7".parse().unwrap(),
        secure: false,
    }
}

impl Request {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.set(name, value);
        self
    }

    pub fn content(mut self, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self
    }

    pub fn secure(mut self) -> Self {
        self.secure = true;
        self
    }

    pub fn from(mut self, client: &str) -> Self {
        self.client = client.parse().unwrap();
        self
    }
}

impl Test {
    pub fn new() -> Self {
        Self::with(|_, _| ())
    }

    /// With a password, so that the network at home may only read.
    pub fn protected() -> Self {
        Self::with(|config, _| {
            (config.authenticate, config.user, config.password) = (true, "root".into(), "right".into());
        })
    }

    pub fn with(change: impl FnOnce(&mut Config, &TestDir)) -> Self {
        let (dir, world, tv) = (TestDir::new(), Arc::new(Fake::default()), Arc::new(FakeTv::default()));
        let types = [("html", "text/html"), ("json", "application/json")];
        let mut config = Config {
            own: dir.path().join("www"),
            types: types.map(|(a, b)| (a.into(), b.into())).into(),
            ..Config::default()
        };
        change(&mut config, &dir);
        {
            let mut state = tv.state();
            state.channels = Arc::new(channels());
            state.current = Some(ChannelId(FIRST));
            state.channel_dir = dir.path().join("zapit");
            state.record_dir = dir.path().join("record");
            state.shares = (0..nn_config::lists::SHARES).map(Share::empty).collect();
        }
        let pairing = Arc::new(Pairing::new(dir.path().join("web-devices.json"), world.clone()));
        let access = Access::new(&config, world.clone(), pairing);
        let clients = Arc::new(Clients::new(dir.path().join("mcp-oauth.json"), world.clone()));
        let certificates = Certificates::new(dir.path().join("https"));
        let mut site = Site::new(&config, access, certificates, clients, tv.clone());
        (site.root, site.mode_time) = (dir.path().to_path_buf(), Duration::ZERO);
        site.set_ports(Ports { http: 80, https: 8443 });
        Self { site, tv, world, dir }
    }

    pub fn ask(&self, request: Request) -> Response {
        self.site.answer(request)
    }

    pub fn get(&self, uri: &str) -> Response {
        self.ask(request("GET", uri))
    }

    pub fn post(&self, uri: &str, body: &str) -> Response {
        self.ask(request("POST", uri).content(body))
    }

    pub fn delete(&self, uri: &str) -> Response {
        self.ask(request("DELETE", uri))
    }
}

/// The body of an answer.
pub fn value(answer: &Response) -> Value {
    serde_json::from_str(answer.text()).unwrap()
}

/// What a client gets, also of a file.
pub fn bytes(answer: Response) -> Vec<u8> {
    match answer.body {
        Body::Bytes(bytes) => bytes,
        Body::File { mut file, start, len } => {
            file.seek(SeekFrom::Start(start)).unwrap();
            let mut bytes = Vec::new();
            file.take(len).read_to_end(&mut bytes).unwrap();
            bytes
        }
    }
}

/// The status and the code of a refusal.
#[track_caller]
pub fn code(answer: &Response) -> (u16, String) {
    assert_eq!(answer.header("Content-Type"), Some("application/problem+json"), "{answer:?}");
    let body = value(answer);
    assert_eq!(body["status"], answer.status);
    let code = body["type"].as_str().unwrap().strip_prefix("/errors/").unwrap();
    (answer.status, code.to_owned())
}

/// The same for comparing.
pub fn is(status: u16, code: &str) -> (u16, String) {
    (status, code.to_owned())
}
