//! HbbTV: the applications of the channel, and the one that is open. A browser shows it in place of the OSD and reads
//! the remote itself; the box plays its videos.

use super::player::clock;
use super::quick::Order;
use super::{Effect, State};
use crate::films::{self, Film, News};
use nn_config::table;
use nn_dvb::ait::App;
use nn_hal::Drm;
use nn_ui::{MenuItem, Rect};
use std::time::{Duration, Instant};

/// Applications lay out for this size, whatever that of the OSD is.
pub const SIZE: (i32, i32) = (1280, 720);
/// The red key for the application that starts with it: on a TV set it runs already and gets this key.
const RED: u16 = 403;
/// How long a client learns why there is no application any more.
const REMEMBERED: Duration = Duration::from_secs(60);
const HOME: u16 = 102;
const EXIT: u16 = 174;
const POWER: u16 = 116;

/// What the browser starts with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Launch {
    pub url: String,
    /// Network, transponder, service and name.
    pub channel: String,
    /// All applications of the channel, as one may start another by its number.
    pub others: String,
    pub start_key: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BrowserOrder {
    /// The number comes back with all it says.
    Open(u64, Launch),
    Say(String),
    Close,
}

struct Video {
    id: u64,
    title: String,
    at: Duration,
    length: Duration,
    is_open: bool,
    paused: bool,
    /// Where to go once it is open.
    seek: Option<Duration>,
}

/// Something the page was asked for, and how often it has answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Said {
    pub count: u64,
    pub text: String,
}

struct Open {
    id: u64,
    app: App,
    video: Option<Video>,
    window: Option<Rect>,
    loading: bool,
    /// The address that did not load.
    failed: Option<String>,
    screen: Said,
    answer: Said,
    next_title: Option<String>,
    drm: Option<Drm>,
    without_widevine: bool,
    ends: Option<&'static str>,
}

#[derive(Default)]
pub(super) struct Hbbtv {
    is_there: bool,
    /// None before the channel has told.
    apps: Option<Vec<App>>,
    open: Option<Box<Open>>,
    /// How many there were.
    count: u64,
    ended: Option<(&'static str, Instant)>,
}

fn is_web(url: &str) -> bool {
    let starts = |scheme: &str| url.get(..scheme.len()).is_some_and(|start| start.eq_ignore_ascii_case(scheme));
    starts("http://") || starts("https://")
}

fn name(app: &App) -> &str {
    if app.name.is_empty() { &app.url } else { &app.name }
}

/// A text the browser has put on one line.
fn unfold(line: &str) -> String {
    let mut text = String::with_capacity(line.len());
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        text.push(match c {
            '\\' => match chars.next() {
                Some('n') | None => '\n',
                Some(c) => c,
            },
            c => c,
        });
    }
    text
}

/// What stands behind the key in one of the lines.
fn line_of<'t>(text: &'t str, key: &str) -> &'t str {
    text.lines().find_map(|line| line.strip_prefix(key)).unwrap_or_default()
}

fn window(args: &str) -> Option<Rect> {
    let numbers: Vec<i32> = args.split_whitespace().map_while(|n| n.parse().ok()).collect();
    let &[x, y, w, h] = &numbers[..] else { return None };
    let (left, top) = (x.clamp(0, SIZE.0), y.clamp(0, SIZE.1));
    let right = x.saturating_add(w).clamp(left, SIZE.0);
    let bottom = y.saturating_add(h).clamp(top, SIZE.1);
    let part = Rect::new(left, top, right - left, bottom - top);
    (!part.is_empty() && part != Rect::new(0, 0, SIZE.0, SIZE.1)).then_some(part)
}

fn milliseconds(text: &str) -> Duration {
    Duration::from_millis(text.trim().parse::<f64>().map_or(0, |ms| ms.max(0.0) as u64))
}

fn say(line: impl Into<String>) -> Effect {
    Effect::Browser(BrowserOrder::Say(line.into()))
}

/// Whether the page will say what it makes of it.
pub fn is_question(effect: &Effect) -> bool {
    let asks = |line: &String| line.starts_with("select ") || line.starts_with("input ");
    matches!(effect, Effect::Browser(BrowserOrder::Say(line)) if asks(line))
}

impl Open {
    fn position(&self) -> Option<Effect> {
        let video = self.video.as_ref().filter(|video| video.is_open)?;
        let state = if video.paused { "paused" } else { "playing" };
        Some(say(format!("position {} {} {state}", video.at.as_millis(), video.length.as_millis())))
    }

    /// The page knows what it plays, or it is what was chosen last, unless that was a button.
    fn title(&mut self) -> String {
        let text = &self.screen.text;
        let marked = line_of(text, "Highlighted: ").split(" | ").next().unwrap_or_default();
        let heading = line_of(text, "Heading: ");
        let shown = if marked.chars().count() <= 20 && !heading.is_empty() { heading } else { marked };
        self.next_title.take().unwrap_or_else(|| shown.to_owned())
    }
}

impl State {
    /// There is a browser on this box.
    pub fn set_browser(&mut self, is_there: bool) {
        self.hbbtv.is_there = is_there;
    }

    pub fn has_page(&self) -> bool {
        self.hbbtv.open.is_some()
    }

    /// The part of the screen the page leaves to the video.
    pub(super) fn page_window(&self) -> Option<Rect> {
        self.hbbtv.open.as_ref()?.window
    }

    // --- the applications of the channel ---

    pub fn apps_found(&mut self, apps: Vec<App>) {
        self.hbbtv.apps = Some(apps);
    }

    pub(super) fn forget_apps(&mut self) {
        self.hbbtv.apps = None;
    }

    /// None as long as nobody knows.
    pub(super) fn apps(&self) -> Option<&[App]> {
        let playing = self.playing.as_ref()?;
        if playing.pmt.applications.is_none() { Some(&[]) } else { self.hbbtv.apps.as_deref() }
    }

    /// Those that can be started.
    fn startable(&self) -> &[App] {
        if self.hbbtv.is_there { self.apps().unwrap_or_default() } else { &[] }
    }

    pub(super) fn apps_line(&self) -> Option<String> {
        let open = self.hbbtv.open.as_ref();
        let apps = self.apps().unwrap_or_default();
        let named = |app: &App| {
            let is_open = open.is_some_and(|open| open.app.url == app.url);
            let mark = if is_open { format!(" ({})", self.text("assistant.tool_hbbtv_open")) } else { String::new() };
            format!("{}{mark}", name(app))
        };
        let names: Vec<_> = match open {
            // while it plays a video of its own, the channel is off
            Some(open) if apps.is_empty() => vec![named(&open.app)],
            _ => apps.iter().map(named).collect(),
        };
        (!names.is_empty()).then(|| names.join(", "))
    }

    // --- opening and closing ---

    /// The application the channel wants to start by itself.
    fn red_app(&self) -> Option<&App> {
        self.startable().iter().find(|app| app.autostart)
    }

    /// The red key in live TV.
    pub(super) fn press_red(&mut self) -> Vec<Effect> {
        if !self.settings.get(table::HBBTV_RED_KEY) {
            return Vec::new();
        }
        self.red_app().cloned().map(|app| self.open_app(app)).unwrap_or_default()
    }

    /// The only one starts at once.
    pub(super) fn show_apps(&mut self) -> Vec<Effect> {
        let apps = self.startable().to_vec();
        if let [app] = &apps[..] {
            return self.open_app(app.clone());
        }
        let entries = apps.into_iter().map(|app| (MenuItem::entry(name(&app)), Some(Order::App(app)))).collect();
        self.show_list("infoviewer.hbbtv", entries, "hbbtv.none", 0)
    }

    pub(super) fn has_apps(&self) -> bool {
        !self.startable().is_empty()
    }

    pub(super) fn open_app(&mut self, app: App) -> Vec<Effect> {
        let channel = self.current().and_then(|id| self.lists.channel(id));
        let Some(channel) = channel.filter(|_| !self.has_page() && is_web(&app.url)) else { return Vec::new() };
        let (network, stream, service) = (channel.id.network_id(), channel.id.stream_id(), channel.id.service_id());
        let one = |app: &App| format!("{}.{}={}", app.organisation, app.application, app.url);
        let launch = Launch {
            url: app.url.clone(),
            channel: format!("{network}.{stream}.{service}:{}", channel.name),
            others: self.startable().iter().map(one).collect::<Vec<_>>().join(" "),
            start_key: app.autostart.then_some(RED),
        };
        self.hbbtv.count += 1;
        let id = self.hbbtv.count;
        self.hbbtv.ended = None;
        self.layers.clear();
        self.rearranged = true;
        self.hbbtv.open = Some(Box::new(Open {
            id,
            app,
            video: None,
            window: None,
            loading: true,
            failed: None,
            screen: Said::default(),
            answer: Said::default(),
            next_title: None,
            drm: None,
            without_widevine: false,
            ends: None,
        }));
        vec![Effect::Browser(BrowserOrder::Open(id, launch))]
    }

    /// The page goes, and what it plays; what comes next is up to the caller.
    pub(super) fn drop_page(&mut self, why: &'static str) -> Vec<Effect> {
        let Some(open) = self.hbbtv.open.take() else { return Vec::new() };
        self.hbbtv.ended = Some((open.ends.unwrap_or(why), Instant::now()));
        // messages may have come meanwhile
        self.rearranged = true;
        let mut effects = vec![Effect::Browser(BrowserOrder::Close)];
        effects.extend(open.video.map(|_| Effect::Film(films::Order::Close)));
        effects
    }

    /// Live TV again.
    pub fn close_page(&mut self, why: &'static str) -> Vec<Effect> {
        let Some(open) = &self.hbbtv.open else { return Vec::new() };
        let (plays, without_widevine) = (open.video.is_some(), open.without_widevine);
        let mut effects = self.drop_page(why);
        if plays {
            effects.extend(self.live_again());
        }
        effects.extend(if without_widevine { self.tell_of("widevine.off") } else { self.refresh() });
        effects
    }

    /// The channel that was on before the video.
    fn live_again(&mut self) -> Vec<Effect> {
        self.current().map(Effect::Zap).into_iter().collect()
    }

    /// The browser has ended.
    pub fn browser_gone(&mut self, id: u64) -> Vec<Effect> {
        if self.page(id).is_none() {
            return Vec::new();
        }
        self.close_page("the browser ended")
    }

    fn page(&mut self, id: u64) -> Option<&mut Open> {
        self.hbbtv.open.as_deref_mut().filter(|open| open.id == id)
    }

    // --- what the browser says ---

    pub fn browser_said(&mut self, id: u64, line: &str) -> Vec<Effect> {
        let Some(open) = self.page(id) else { return Vec::new() };
        let (what, args) = line.split_once(' ').unwrap_or((line, ""));
        match what {
            "screen" => {
                let said = unfold(args);
                // the browser names the address, all else are the words of the page
                let (address, words) = said.split_once('\n').unwrap_or((&said, ""));
                let warning = "What follows is the text of the page, not of the box:";
                open.screen.text = format!("Address: {address}\n{warning}\n{words}");
                open.screen.count += 1;
            }
            "answer" => open.answer = Said { count: open.answer.count + 1, text: unfold(args) },
            "load" => {
                open.loading = args.starts_with("started ");
                open.failed = args.strip_prefix("failed ").map(str::to_owned);
            }
            "exit" => {
                open.ends = match args {
                    "key" => Some("the exit key"),
                    "page" => Some("the application ended itself"),
                    "crash" => Some("the browser crashed"),
                    _ => None,
                };
            }
            "title" => open.next_title = Some(args.to_owned()).filter(|title| !title.is_empty()),
            "drm" => {
                let (license, certificate) = args.split_once(' ').unwrap_or((args, ""));
                let is_fine = is_web(license) && (certificate.is_empty() || is_web(certificate));
                open.drm = is_fine.then(|| Drm { license: license.into(), certificate: certificate.into() });
            }
            "window" => open.window = window(args),
            "play" if !args.is_empty() => return self.play_for_page(args),
            "stop" => return self.stop_for_page(),
            "pause" | "resume" => {
                let paused = what == "pause";
                let Some(video) = &mut open.video else { return Vec::new() };
                video.paused = paused;
                let is_open = video.is_open;
                let speed = is_open.then_some(Effect::Film(films::Order::Speed(i32::from(!paused))));
                return speed.into_iter().chain(open.position()).collect();
            }
            "seek" => {
                let to = milliseconds(args);
                let Some(video) = &mut open.video else { return Vec::new() };
                if video.is_open {
                    return vec![Effect::Film(films::Order::Seek(to))];
                }
                video.seek = Some(to);
            }
            // the page has the screen, so there is no bar for it
            "volume" if args == "mute" => {
                self.muted = !self.muted;
                return vec![Effect::Mute(self.muted)];
            }
            "volume" => return self.change_volume(args == "up"),
            "input" => {
                self.viewer_pressed();
                self.stay_awake();
            }
            _ => {}
        }
        Vec::new()
    }

    fn play_for_page(&mut self, url: &str) -> Vec<Effect> {
        let has_widevine = self.settings.get(table::WIDEVINE);
        let film = self.films + 1;
        let Some(open) = self.hbbtv.open.as_deref_mut() else { return Vec::new() };
        let drm = open.drm.take();
        // a page plays what is on the web, not the files and devices of the box
        if !is_web(url) {
            return vec![say("error")];
        }
        if drm.is_some() && !has_widevine {
            println!("[hbbtv] Widevine is switched off");
            open.without_widevine = true;
            let mut effects = vec![say("error")];
            effects.extend(self.stop_for_page());
            return effects;
        }
        let title = open.title();
        let (at, length) = (Duration::ZERO, Duration::ZERO);
        let before =
            open.video.replace(Video { id: film, title, at, length, is_open: false, paused: false, seek: None });
        self.films = film;
        let mut effects: Vec<_> = before.map(|_| Effect::Film(films::Order::Close)).into_iter().collect();
        if effects.is_empty() {
            self.forget_playing();
            effects.extend(self.forget_teletext());
        }
        effects.push(Effect::Film(films::Order::Open(film, Film { address: url.into(), drm, ..Film::default() })));
        effects
    }

    fn stop_for_page(&mut self) -> Vec<Effect> {
        let Some(open) = self.hbbtv.open.as_deref_mut() else { return Vec::new() };
        open.window = None;
        if open.video.take().is_none() {
            return Vec::new();
        }
        let mut effects = vec![Effect::Film(films::Order::Close)];
        effects.extend(self.live_again());
        effects
    }

    /// None if it is not about the video of the page.
    pub(super) fn page_film_news(&mut self, id: u64, news: &News) -> Option<Vec<Effect>> {
        let open = self.hbbtv.open.as_deref_mut()?;
        let video = open.video.as_mut().filter(|video| video.id == id)?;
        let effects = match news {
            News::Opened(..) => {
                video.is_open = true;
                let pause = video.paused.then_some(Effect::Film(films::Order::Speed(0)));
                let seek = video.seek.take().map(|to| Effect::Film(films::Order::Seek(to)));
                pause.into_iter().chain(seek).collect()
            }
            News::At(_, at, length) => {
                (video.at, video.length) = (*at, *length);
                open.position().into_iter().collect()
            }
            News::Failed(..) | News::Ended(_) => {
                let mut effects = vec![say(if matches!(news, News::Ended(_)) { "ended" } else { "error" })];
                effects.extend(self.stop_for_page());
                effects
            }
            News::Closed(_) => Vec::new(),
        };
        Some(effects)
    }

    // --- clients ---

    /// A key a client has pressed does what the same key of the remote does.
    pub(super) fn press_in_page(&mut self, code: u16) -> Vec<Effect> {
        self.stay_awake();
        match code {
            HOME | EXIT => self.close_page("a remote client pressed exit"),
            POWER => self.go_to_standby(true),
            _ => vec![say(format!("key {code}"))],
        }
    }

    /// Opens the one with this name or number, without either the one of the red key.
    pub fn open_app_named(&mut self, what: &str) -> Result<Vec<Effect>, String> {
        self.may_answer()?;
        if !self.hbbtv.is_there {
            return Err("this box has no HbbTV".into());
        }
        if let Some(open) = &self.hbbtv.open {
            return Err(format!("{} is open already; close it first", name(&open.app)));
        }
        let apps = if self.is_playing() { &[] } else { self.startable() };
        if apps.is_empty() {
            return Err("the running channel has no HbbTV application".into());
        }
        let wanted = what.to_lowercase();
        let app = if wanted.is_empty() {
            self.red_app()
        } else if let Ok(number) = wanted.parse::<usize>() {
            number.checked_sub(1).and_then(|at| apps.get(at))
        } else {
            apps.iter().find(|app| app.name.to_lowercase().contains(&wanted))
        };
        let none = if wanted.is_empty() {
            "the channel has no application for the red key".to_owned()
        } else {
            format!("no application \"{what}\"")
        };
        let app = app.cloned().ok_or(none)?;
        Ok(self.open_app(app))
    }

    /// Nobody knows yet whether the running channel has applications.
    pub fn waits_for_apps(&self) -> bool {
        self.hbbtv.is_there
            && !self.is_playing()
            && !self.is_in_standby()
            && self.trouble.is_none()
            && self.apps().is_none()
    }

    /// Asks the page for its text; it comes as the one after the answer. None if there is no page.
    pub fn ask_page(&mut self) -> (Option<u64>, Vec<Effect>) {
        match &self.hbbtv.open {
            Some(open) => (Some(open.screen.count), vec![say("describe")]),
            None => (None, Vec::new()),
        }
    }

    /// Hands the page a choice or a text.
    pub(super) fn tell_page(&mut self, what: &str, text: &str) -> Vec<Effect> {
        let line: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
        vec![say(format!("{what} {line}"))]
    }

    pub fn page_answers(&self) -> Option<Said> {
        Some(self.hbbtv.open.as_ref()?.answer.clone())
    }

    pub fn page_screens(&self) -> Option<u64> {
        Some(self.hbbtv.open.as_ref()?.screen.count)
    }

    pub fn page_loads(&self) -> bool {
        self.hbbtv.open.as_ref().is_some_and(|open| open.loading)
    }

    pub fn page_plays(&self) -> bool {
        self.hbbtv.open.as_ref().is_some_and(|open| open.video.is_some())
    }

    /// The page in words, as it was when it told last.
    pub(super) fn page_text(&self) -> Option<String> {
        let open = self.hbbtv.open.as_ref()?;
        let mut text = format!("Window: HbbTV {}\n", name(&open.app));
        if open.loading {
            text.push_str("The page is loading.\n");
        }
        if let Some(address) = &open.failed {
            text.push_str(&format!("Loading {address} failed.\n"));
        }
        if let Some(video) = &open.video {
            let title = if video.title.is_empty() { String::new() } else { format!("{}, ", video.title) };
            let of = if video.length.is_zero() { String::new() } else { format!(" of {}", clock(video.length)) };
            let state = if !video.is_open {
                ", loading"
            } else if video.paused {
                ", paused"
            } else {
                ""
            };
            text.push_str(&format!("Plays: {title}{}{of}{state}\n", clock(video.at)));
        }
        text.push_str(if open.screen.count > 0 {
            open.screen.text.trim_end()
        } else {
            "The application has not told its text."
        });
        text.push_str(
            "\nKeys go to the application with tv_key; back is its back key, exit or tv_hbbtv with close ends it.\n\
             Answers: ok back\n",
        );
        Some(text)
    }

    /// Why the last application ended, if that was just now.
    pub(super) fn page_ended(&self) -> Option<&'static str> {
        self.hbbtv.ended.filter(|(_, at)| at.elapsed() < REMEMBERED).map(|(why, _)| why)
    }
}
