//! The tools of the assistants (docs/contracts/mcp.md). What they answer is for a client to read.

use super::{Remote, TOKEN, lock};
use crate::plugins::Found;
use crate::state::hbbtv;
use crate::state::remote::{BACK, VIEWER_ONLY, Zapped, day_and_time, find};
use crate::state::walk::Walk;
use crate::state::{Effect, NoTimer, State};
use nn_config::table;
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use nn_epg::{Entry, Field, Search};
use nn_record::library;
use nn_script::{Integration, Kind};
use nn_timer::{Action, NewTimer, NoRule, Programme, Rule, Target, series_name};
use nn_web::recordings::{self, Recording};
use nn_web::tv::{Assistant, AssistantSettings, Live, Mode, Recordings, Timers};
use serde_json::{Map, Value};
use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::{MutexGuard, TryLockError};
use std::thread::sleep;
use std::time::{Duration, Instant};

const MOST_CHANNELS: usize = 100;
const MOST_EVENTS: i64 = 40;
const LONG_TEXT: usize = 600;
/// How often the main loop is asked whether something has come.
const LOOK: Duration = Duration::from_millis(100);
/// How long a plugin may take to show something.
const PLUGIN_TIME: Duration = Duration::from_secs(5);
/// The same for a page of an application after a key, and after it was opened.
const PAGE_TIME: Duration = Duration::from_secs(5);
const PAGE_OPEN_TIME: Duration = Duration::from_secs(18);
/// How long the page may take to say something.
const PAGE_PATIENCE: Duration = Duration::from_secs(1);
/// How often it is looked at until it holds still, and how long that takes for one that did not change, and for one
/// that always does.
const PAGE_LOOK: Duration = Duration::from_millis(150);
const PAGE_QUIET: Duration = Duration::from_millis(600);
const PAGE_RESTLESS: Duration = Duration::from_secs(1);
/// How long a page that has loaded may take to its first word; some wait unseen for a key.
const PAGE_SILENT: Duration = Duration::from_secs(6);
/// How long a channel may take to tell of its applications.
const APPS_TIME: Duration = Duration::from_secs(5);
/// How long the small picture is watched until it counts as there.
const PIP_TIME: Duration = Duration::from_secs(3);
/// Channels named for one programme.
const MOST_NAMES: usize = 3;

const KEYS: &[(&str, u16)] = &[
    ("ok", 352),
    ("exit", 174),
    ("back", 174),
    ("menu", 139),
    ("up", 103),
    ("down", 108),
    ("left", 105),
    ("right", 106),
    ("red", 398),
    ("green", 399),
    ("yellow", 400),
    ("blue", 401),
    ("info", 358),
    ("epg", 365),
    ("0", 11),
    ("1", 2),
    ("2", 3),
    ("3", 4),
    ("4", 5),
    ("5", 6),
    ("6", 7),
    ("7", 8),
    ("8", 9),
    ("9", 10),
    ("play", 207),
    ("pause", 119),
    ("stop", 128),
    ("forward", 208),
    ("rewind", 168),
    ("next", 407),
    ("record", 167),
    ("volume_up", 115),
    ("volume_down", 114),
    ("mute", 113),
    ("page_up", 402),
    ("page_down", 403),
    ("tv", 377),
    ("radio", 385),
    ("www", 150),
    ("text", 388),
    ("audio", 392),
    ("help", 138),
    ("favorites", 364),
];

/// What tv_plugins tells apart.
const KINDS: [&str; 5] = ["game", "tool", "script", "media", "lua"];

fn kind_of(plugin: &Found) -> &'static str {
    match (plugin.about.kind, plugin.about.integration) {
        (Kind::Game, _) => "game",
        (_, Integration::Multimedia) => "media",
        (Kind::Tool, _) => "tool",
        (Kind::Script, _) => "script",
        (Kind::Lua | Kind::Disabled, _) => "lua",
    }
}

/// Ok is what was done, Err why it was not.
pub(super) type Told = Result<String, String>;

pub(super) fn text<'a>(input: &'a Map<String, Value>, name: &str) -> &'a str {
    input.get(name).and_then(Value::as_str).unwrap_or_default().trim()
}

fn number(input: &Map<String, Value>, name: &str) -> Option<i64> {
    input.get(name).and_then(Value::as_i64)
}

fn flag(input: &Map<String, Value>, name: &str) -> Option<bool> {
    input.get(name).and_then(Value::as_bool)
}

/// How many are wanted.
fn limit(input: &Map<String, Value>, usual: i64) -> usize {
    number(input, "limit").unwrap_or(usual).clamp(1, MOST_EVENTS) as usize
}

fn time_of_day(at: i64) -> String {
    let time = nn_hal::local_time(at);
    format!("{:02}:{:02}", time.hour, time.minute)
}

/// Days since 1970 of a day in our calendar.
fn days(year: i64, month: i64, day: i64) -> i64 {
    // the year begins in March, so that the leap day is its last one
    let year = if month <= 2 { year - 1 } else { year };
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    365 * year + year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400) + of_year - 719_468
}

/// `YYYY-MM-DD HH:MM`, or with a T, on the clock of the box.
fn moment(text: &str) -> Option<i64> {
    let (date, time) = text.split_once(['T', ' '])?;
    let numbers = |text: &str, mark| text.trim().split(mark).map(|n| n.parse().ok()).collect::<Option<Vec<i64>>>();
    let (date, time) = (numbers(date, '-')?, numbers(time, ':')?);
    let ([year, month, day], [hour, minute] | [hour, minute, _]) = (&date[..], &time[..]) else { return None };
    let is_good = (1970..=9999).contains(year)
        && (1..=12).contains(month)
        && (1..=31).contains(day)
        && (0..24).contains(hour)
        && (0..60).contains(minute);
    if !is_good {
        return None;
    }
    let local = days(*year, *month, *day) * 86400 + hour * 3600 + minute * 60;
    // the offset is that of the moment itself, which may lie behind a change of the clock
    let near = local - nn_hal::zone_offset(local);
    let at = local - nn_hal::zone_offset(near);
    (day_and_time(at).get(8..10) == Some(&format!("{day:02}"))).then_some(at)
}

/// The time a client gave, if it gave one.
pub(super) fn time(input: &Map<String, Value>, name: &str) -> Result<Option<i64>, String> {
    let text = text(input, name);
    if text.is_empty() {
        return Ok(None);
    }
    moment(text).map(Some).ok_or_else(|| format!("{name}: expected YYYY-MM-DD HH:MM"))
}

fn line(entry: &Entry) -> String {
    format!("{} - {}  {}", day_and_time(entry.start), time_of_day(entry.end()), entry.title)
}

/// Whether a programme has just that title, perhaps with that of an episode or a word like LIVE.
fn is_title(have: &str, wanted: &str) -> bool {
    have == wanted
        || have.strip_prefix(wanted).is_some_and(|rest| rest.starts_with(':'))
        || have.strip_suffix(wanted).is_some_and(|rest| rest.ends_with(": "))
}

fn describe(recording: &Recording) -> String {
    let mut parts = vec![recording.title.clone()];
    parts.extend(Some(recording.channel.clone()).filter(|channel| !channel.is_empty()));
    parts.push(day_and_time(recording.time));
    if recording.minutes > 0 {
        parts.push(format!("{} min", recording.minutes));
    }
    parts.push(format!("{:.1} GB", recording.size as f64 / 1e9));
    parts.join(" - ") + if recording.is_busy { " (being recorded)" } else { "" }
}

impl Assistant for Remote {
    fn assistant(&self) -> AssistantSettings {
        let (enabled, public_url) = {
            let kept = self.kept();
            (kept.enabled, kept.public_url.clone())
        };
        AssistantSettings { enabled, token: lock(&self.secrets).get(TOKEN).unwrap_or_default(), public_url }
    }

    fn set_assistant(&self, settings: AssistantSettings) -> bool {
        if let Err(e) = lock(&self.secrets).set(TOKEN, &settings.token) {
            eprintln!("[remote] {e}");
            return false;
        }
        let kept = self.kept.clone();
        let saved = self.ask(move |host| {
            host.settings().set(table::ASSISTANT_BOX_SERVER, settings.enabled);
            host.settings().set(table::ASSISTANT_BOX_SERVER_URL, settings.public_url.clone());
            let saved = host.settings_changed();
            // what is refused is so at once, also if the file could not be written
            let mut kept = lock(&kept);
            (kept.enabled, kept.public_url) = (settings.enabled, settings.public_url);
            saved
        });
        saved.unwrap_or(false)
    }

    fn run_tool(&self, name: &str, input: &Map<String, Value>, time: Duration) -> Result<(bool, String), String> {
        if name == "tv_screen"
            && let Some(seconds) = number(input, "wait")
        {
            self.wait_for_screen(Duration::from_secs(seconds.clamp(1, 15) as u64));
        }
        let end = Instant::now() + time;
        let told = match name {
            "tv_status" => self.know(|state| state.status())?,
            "tv_screen" => match self.page_screen() {
                Some(text) => Ok(text),
                None => self.know(|state| state.screen_text())?,
            },
            "tv_channels" => Ok(self.list_channels(input)),
            "tv_zap" => self.zap(input, end)?,
            "tv_epg" => self.epg(input),
            "tv_epg_search" => self.search_epg(input),
            "tv_timers" => Ok(self.list_timers()),
            "tv_timer_add" => self.timer_add(input),
            "tv_timer_remove" => self.timer_remove(input),
            "tv_volume" => self.change_volume(input),
            "tv_plugins" => self.list_plugins(input),
            "tv_plugin_start" => {
                let begun = self.begin_plugin(text(input, "name"));
                begun.map(|said| self.with_page(&said, end))
            }
            "tv_library" => self.media_library(input, end)?,
            "tv_recordings" => self.list_recordings(input),
            "tv_recording_play" => self.play_recording(input),
            "tv_recording_rename" => self.rename_recording(input),
            "tv_select" => {
                let choice = match input.get("choice") {
                    Some(Value::Number(number)) => number.to_string(),
                    _ => text(input, "choice").to_owned(),
                };
                self.answer(input, end, move |state| state.select(&choice))?
            }
            "tv_input" => {
                // blanks may be meant
                let text = input.get("text").and_then(Value::as_str).unwrap_or_default().to_owned();
                self.answer(input, end, move |state| state.input(&text))?
            }
            "tv_key" => self.press_keys(input, end)?,
            "tv_standby" if flag(input, "on") == Some(false) => {
                if self.mode() == Mode::Standby {
                    Live::standby(self, false, true);
                    Ok("the box wakes up".into())
                } else {
                    Err("the box is not in standby".into())
                }
            }
            "tv_standby" => {
                Live::standby(self, true, true);
                Ok(self.fixed.texts.get("assistant.tool_standby").to_owned())
            }
            "tv_series_timers" => Ok(self.list_series()),
            "tv_series_timer_add" => self.series_add(input),
            "tv_series_timer_remove" => self.series_remove(input),
            "tv_media" => self.list_media(input),
            "tv_media_play" => self.play_media(input),
            "tv_hbbtv" => self.hbbtv(input, end)?,
            "tv_menu" => self.walk(input, end)?,
            _ => Err("unknown tool".into()),
        };
        Ok(match told {
            Ok(text) => (true, text),
            Err(text) => (false, text),
        })
    }
}

/// Whether the first line of the screen has the text in it.
fn is_on(state: &State, on: &str) -> Result<(), String> {
    let text = state.screen_text();
    let is_it = text.lines().next().unwrap_or_default().to_lowercase().contains(on);
    if is_it { Ok(()) } else { Err(format!("not pressed, the screen is another one\n\n{text}")) }
}

/// When the main loop does not get to it.
pub(super) fn late() -> String {
    "the box did not get to the tool in time".into()
}

impl Remote {
    fn say(&self, key: &'static str) -> &str {
        self.fixed.texts.get(key)
    }

    /// Asks the state something. The outer error is for no answer.
    fn know(&self, question: impl FnOnce(&mut State) -> String + Send + 'static) -> Result<Told, String> {
        self.ask(move |host| question(host.state())).map(Ok).ok_or_else(late)
    }

    // --- channels ---

    /// By number, id or name; without all of these the one that is on.
    pub(super) fn channel(&self, what: &str) -> Result<Channel, String> {
        self.channel_in(what, None)
    }

    /// A number is one of TV or radio, by itself of what is on.
    fn channel_in(&self, what: &str, radio: Option<bool>) -> Result<Channel, String> {
        let known = self.known();
        if what.is_empty() {
            let current = self.ask(|host| host.state().current()).flatten();
            let current = current.and_then(|id| known.channels.get(id));
            return current.cloned().ok_or_else(|| self.say("assistant.tool_no_channel_on").to_owned());
        }
        known
            .find(what, radio.unwrap_or_else(|| self.is_radio()))
            .cloned()
            .ok_or_else(|| format!("{} \"{what}\"", self.say("assistant.tool_no_channel")))
    }

    fn list_channels(&self, input: &Map<String, Value>) -> String {
        let query = text(input, "query").to_lowercase();
        let known = self.known();
        let mode = self.is_radio();
        let radio = flag(input, "radio").unwrap_or(mode);
        let mut all: Vec<_> = if radio == mode { known.of_mode(mode).collect() } else { known.channels.all_of(radio) };
        all.sort_by_key(|channel| channel.number);
        all.retain(|channel| channel.display_name().to_lowercase().contains(&query));
        if all.is_empty() {
            return self.say("assistant.tool_no_channels").into();
        }
        let lines = all.iter().take(MOST_CHANNELS).map(|c| format!("{}  {}\n", c.number, c.display_name()));
        let mut out: String = lines.collect();
        if all.len() > MOST_CHANNELS {
            out.push_str(&format!("... {} {}\n", all.len() - MOST_CHANNELS, self.say("assistant.tool_more")));
        }
        out
    }

    fn zap(&self, input: &Map<String, Value>, end: Instant) -> Result<Told, String> {
        let (what, radio) = (text(input, "channel"), flag(input, "radio"));
        if let Some(on) = flag(input, "pip") {
            return self.small_picture(what, on, end);
        }
        if what.is_empty() {
            let Some(radio) = radio else { return Ok(Err("channel is needed".into())) };
            let is_it = self.act(move |state| {
                let effects = state.set_radio(radio);
                (state.is_radio() == radio, effects)
            });
            return Ok(match is_it.ok_or_else(late)? {
                true => Ok(self.with_screen("switched", end)),
                false => Err(self.say("assistant.tool_no_channels").into()),
            });
        }
        let channel = match self.channel_in(what, radio) {
            Ok(channel) => channel,
            Err(why) => return Ok(Err(why)),
        };
        let (id, name) = (channel.id, channel.display_name().to_owned());
        let begun = self.act(move |state| {
            if !state.can_zap(id) {
                return (Err(()), Vec::new());
            }
            match state.zap_from_outside(id) {
                Some((number, effects)) => (Ok(number), effects),
                None => (Err(()), Vec::new()),
            }
        });
        let Ok(number) = begun.ok_or_else(late)? else {
            return Ok(Err(format!("{name} {}", self.say("assistant.tool_no_tuner"))));
        };
        let mut said = Ok(format!("{} {name}", self.say("assistant.tool_switched")));
        loop {
            match self.ask(move |host| host.state().zapped(number)).ok_or_else(late)? {
                Zapped::Here => break,
                Zapped::Overtaken => return Ok(Err("another zap followed".into())),
                Zapped::Failed => {
                    said = Err("the channel did not come".to_owned());
                    break;
                }
                Zapped::Waiting if Instant::now() >= end => {
                    return Err("the box did not answer in time; look with tv_screen".into());
                }
                Zapped::Waiting => sleep(LOOK),
            }
        }
        let status = self.ask(|host| host.state().status()).ok_or_else(late)?;
        let with_status = |said| format!("{said}\n\n{status}");
        Ok(said.map(with_status).map_err(with_status))
    }

    /// Opens the small picture, by itself with the channel that is on, or closes it.
    fn small_picture(&self, what: &str, on: bool, end: Instant) -> Result<Told, String> {
        let channel = match on.then(|| self.channel(what)).transpose() {
            Ok(channel) => channel,
            Err(why) => return Ok(Err(why)),
        };
        let id = channel.as_ref().map(|channel| channel.id);
        let done = self.act(move |state| match state.pip_from_outside(id) {
            Ok(effects) => (Ok(()), effects),
            Err(why) => (Err(why), Vec::new()),
        });
        if let Err(why) = done.ok_or_else(late)? {
            return Ok(Err(why));
        }
        let Some(channel) = channel else { return Ok(Ok("the small picture is closed".into())) };
        // without a tuner for it, it is gone soon
        let end = end.min(Instant::now() + PIP_TIME);
        while Instant::now() < end {
            sleep(LOOK);
            if self.ask(|host| host.state().pip()).ok_or_else(late)?.is_none() {
                return Ok(Err(self.with_screen("the small picture did not come", end)));
            }
        }
        Ok(Ok(format!("{} is the small picture", channel.display_name())))
    }

    // --- the guide ---

    fn epg(&self, input: &Map<String, Value>) -> Told {
        let channel = self.channel(text(input, "channel"))?;
        let from = time(input, "from")?.unwrap_or_else(nn_hal::now);
        let details = flag(input, "details") == Some(true);
        let guide = &self.fixed.programmes;
        let mut out = format!("{}\n", channel.display_name());
        let list = guide.store.read().list(self.known().channels.guide(channel.id), &guide.languages);
        let coming: Vec<_> = list.iter().filter(|e| e.end() > from).take(limit(input, 15)).collect();
        for entry in &coming {
            out.push_str(&line(entry));
            out.push('\n');
            let event = if details { guide.store.read().event(entry.id) } else { None };
            let Some(event) = event else { continue };
            let mut long = event.extended(&guide.languages).replace('\n', " ");
            long.truncate(long.floor_char_boundary(LONG_TEXT));
            for text in [event.text(&guide.languages), long].iter().filter(|text| !text.is_empty()) {
                out.push_str(&format!("    {text}\n"));
            }
        }
        if coming.is_empty() {
            out.push_str(self.say("assistant.tool_no_epg"));
        }
        Ok(out)
    }

    /// What is not over yet, or is, with the channel it is on, by time.
    fn programmes(&self, words: &str, field: Field, past: bool) -> Vec<(ChannelId, Entry)> {
        let guide = &self.fixed.programmes;
        let known = self.known().by_guide();
        let found = guide.store.read().search(&Search::new(words, field), None, &guide.languages);
        let now = nn_hal::now();
        let place = |entry: Entry| {
            let channel = known.get(&entry.id.channel()).copied()?;
            ((entry.end() <= now) == past).then_some((channel, entry))
        };
        found.into_iter().filter_map(place).collect()
    }

    fn search_epg(&self, input: &Map<String, Value>) -> Told {
        let query = text(input, "query");
        if query.is_empty() {
            return Err("query is empty".into());
        }
        let past = flag(input, "past") == Some(true);
        let mut found = self.programmes(query, Field::All, past);
        if past {
            found.reverse();
        }
        // one that many channels show is one line
        let known = self.known();
        let mut lines: Vec<(Entry, Vec<&Channel>)> = Vec::new();
        let mut places = HashMap::new();
        for (channel, entry) in found {
            let Some(channel) = known.channels.get(channel) else { continue };
            let at = *places.entry((entry.start, entry.end(), entry.title.clone())).or_insert(lines.len());
            match lines.get_mut(at) {
                Some((_, channels)) => channels.push(channel),
                None => lines.push((entry, vec![channel])),
            }
        }
        let wanted = query.to_lowercase();
        lines.sort_by_key(|(entry, _)| !entry.title.to_lowercase().contains(&wanted));
        if lines.is_empty() {
            return Ok(self.say("assistant.tool_nothing_found").into());
        }
        let most = limit(input, 20);
        let mut out = String::new();
        for (entry, channels) in lines.iter_mut().take(most) {
            channels.sort_by_key(|channel| channel.number);
            let mut names: Vec<_> = channels.iter().map(|channel| channel.display_name()).collect();
            // the tuner and the internet may have the same one
            names.dedup();
            out.push_str(&names[..names.len().min(MOST_NAMES)].join(", "));
            if names.len() > MOST_NAMES {
                out.push_str(&format!(" and {} more", names.len() - MOST_NAMES));
            }
            out.push_str(&format!(": {}\n", line(entry)));
        }
        if lines.len() > most {
            out.push_str(&format!("... {} more; limit shows up to {MOST_EVENTS}\n", lines.len() - most));
        }
        Ok(out)
    }

    // --- timers ---

    fn list_timers(&self) -> String {
        let mut timers = self.timers();
        timers.sort_by_key(|timer| timer.alarm);
        let loads = self.ask(|host| host.state().loads()).unwrap_or_default();
        if timers.is_empty() && loads.is_empty() {
            return self.say("assistant.tool_no_timers").into();
        }
        let line = |timer: &nn_timer::Timer| {
            let mut line = format!("Timer {}:  {}  {}", timer.id, self.kind(&timer.action), day_and_time(timer.alarm));
            if timer.stop > 0 {
                line.push_str(&format!(" - {}", time_of_day(timer.stop)));
            }
            if let Some(Target { channel, title, .. }) = timer.target() {
                line.push_str(&format!("  {}", self.known().name(*channel)));
                if !title.is_empty() {
                    line.push_str(&format!("  {title}"));
                }
            }
            line + "\n"
        };
        let loads = loads.iter().map(|(id, name)| format!("Load {id}:  {name}\n"));
        timers.iter().map(line).chain(loads).collect()
    }

    fn kind(&self, action: &Action) -> &str {
        self.say(match action {
            Action::Record(_) => "timerlist.type.record",
            Action::Zap(_) => "timerlist.type.zapto",
            Action::Shutdown => "timerlist.type.shutdown",
            Action::Standby(_) => "timerlist.type.standby",
            Action::Sleep => "timerlist.type.sleeptimer",
            Action::Remind(_) => "timerlist.type.remind",
            Action::Plugin(_) => "timerlist.type.execplugin",
        })
    }

    /// The programme a timer is meant for, and its channel.
    fn wanted(&self, input: &Map<String, Value>, record: bool) -> Result<(ChannelId, Programme), String> {
        let start = time(input, "start")?;
        let of = |entry: &Entry| Programme {
            id: entry.id.0,
            start: entry.start,
            stop: entry.end(),
            title: entry.title.clone(),
            ..Programme::default()
        };
        let title = text(input, "title");
        if start.is_none() && !title.is_empty() {
            let now = nn_hal::now();
            let mut found = self.programmes(title, Field::Title, false);
            // a recording may begin late, a switch may not
            found.retain(|(_, entry)| record || entry.start > now);
            let wanted = title.to_lowercase();
            let exact = found.iter().find(|(_, entry)| is_title(&entry.title.to_lowercase(), &wanted));
            let (channel, entry) = exact.or(found.first()).ok_or(self.say("assistant.tool_nothing_found"))?;
            return Ok((*channel, of(entry)));
        }
        let channel = self.channel(text(input, "channel"))?.id;
        let guide = &self.fixed.programmes;
        let (store, under) = (guide.store.read(), self.known().channels.guide(channel));
        let Some(start) = start else {
            let current = store.now_next(under, nn_hal::now(), &guide.languages).current;
            return current.map(|e| (channel, of(&e))).ok_or_else(|| self.say("assistant.tool_no_epg").into());
        };
        let list = store.list(under, &guide.languages);
        let entry = list.iter().find(|entry| entry.start / 60 == start / 60);
        Ok((channel, entry.map_or(Programme { start, ..Programme::default() }, of)))
    }

    fn timer_add(&self, input: &Map<String, Value>) -> Told {
        let record = match text(input, "kind") {
            "record" => true,
            "zap" => false,
            _ => return Err("kind: record or zap".into()),
        };
        let stop = time(input, "stop")?;
        let is_plain = ["channel", "start", "stop", "title"].iter().all(|name| text(input, name).is_empty());
        if record && is_plain && matches!(self.mode(), Mode::WebTv | Mode::WebRadio) {
            let begun = self.act(|state| state.record_current(true)).ok_or_else(late)?;
            return match begun {
                true => Ok("the station is being recorded; tv_timers lists it".into()),
                false => Err("this channel of the internet cannot be recorded".into()),
            };
        }
        let (channel, mut programme) = self.wanted(input, record)?;
        programme.stop = stop.unwrap_or(programme.stop);
        let now = nn_hal::now();
        let new = if record {
            if programme.stop > 0 && programme.stop <= now {
                return Err("that is over; tv_library looks whether a media library has it".into());
            }
            if programme.stop <= programme.start {
                return Err(self.say("assistant.tool_record_times").into());
            }
            NewTimer::recording(channel, &programme, now)
        } else {
            if programme.start <= now {
                return Err(self.say("assistant.tool_started").into());
            }
            NewTimer::zap(channel, &programme, 0)
        };
        let mut line =
            format!("{}  {}  {}", self.kind(&new.action), self.known().name(channel), day_and_time(programme.start));
        let added = self.act(move |state| match state.put_timer(new, false) {
            Ok((id, effects)) => (Ok(id), effects),
            Err(why) => (Err(why), Vec::new()),
        });
        let id = added.ok_or_else(late)?.map_err(|why| match why {
            NoTimer::Conflict => self.say("assistant.tool_conflict").to_owned(),
            NoTimer::NoClock => "the clock of the box is not set yet".into(),
        })?;
        if programme.stop > 0 {
            line.push_str(&format!(" - {}", time_of_day(programme.stop)));
        }
        if !programme.title.is_empty() {
            line.push_str(&format!("  {}", programme.title));
        }
        Ok(format!("Timer {id}:  {line}"))
    }

    fn timer_remove(&self, input: &Map<String, Value>) -> Told {
        let id = |name| number(input, name).and_then(|id| u32::try_from(id).ok());
        if let Some(load) = id("load") {
            let ended = self.act(move |state| {
                let effects = state.end_load(load);
                (effects.is_some(), effects.unwrap_or_default())
            });
            return match ended.ok_or_else(late)? {
                true => Ok(format!("Load {load} is ended")),
                false => Err(format!("there is no Load {load}; tv_timers lists them")),
            };
        }
        let id = id("id").ok_or("id or load is needed")?;
        match self.remove_timer(id) {
            true => Ok(format!("Timer {id} {}", self.say("assistant.tool_removed"))),
            false => Err(format!("{} {id}", self.say("assistant.tool_no_timer"))),
        }
    }

    fn series_line(&self, rule: &Rule) -> String {
        let (title, channel) = (&rule.title, self.known().name(rule.channel));
        let mut line =
            format!("{} {}:  {title}  {channel}  Timer: {}", self.say("timer.series.single"), rule.id, rule.timers);
        if rule.conflicts > 0 {
            line.push_str("  ");
            line.push_str(&self.fixed.texts.with("timer.series.conflicts", &[("count", &rule.conflicts)]));
        }
        line
    }

    fn list_series(&self) -> String {
        let rules = self.series();
        if rules.is_empty() {
            return self.say("timer.series.none").into();
        }
        rules.iter().map(|rule| self.series_line(rule) + "\n").collect()
    }

    /// Without a channel for the one that shows the title next.
    fn series_add(&self, input: &Map<String, Value>) -> Told {
        let title = text(input, "title");
        if title.is_empty() {
            return Err("title: the title of the series".into());
        }
        let name = text(input, "channel");
        let channel = if name.is_empty() {
            let wanted = series_name(title).to_lowercase();
            let found = self.programmes(series_name(title), Field::Title, false);
            let same = |(_, entry): &&(ChannelId, Entry)| series_name(&entry.title).to_lowercase() == wanted;
            found.iter().find(same).ok_or(self.say("assistant.tool_nothing_found"))?.0
        } else {
            self.channel(name)?.id
        };
        match self.add_series(title, channel) {
            Ok((rule, added)) => Ok(format!("{}\ntimers set now: {added}", self.series_line(&rule))),
            Err(NoRule::Exists(id)) => {
                let rules = self.series();
                let line = rules.iter().find(|rule| rule.id == id).map(|rule| self.series_line(rule));
                Err(format!("there is one already: {}", line.unwrap_or(id)))
            }
            Err(_) => Err(self.say("timer.series.failed").into()),
        }
    }

    fn series_remove(&self, input: &Map<String, Value>) -> Told {
        let id = text(input, "id");
        match self.remove_series(id) {
            true => Ok(format!("{} {id} {}", self.say("timer.series.single"), self.say("assistant.tool_removed"))),
            false => Err("no series timer with that id; tv_series_timers lists them".into()),
        }
    }

    // --- sound ---

    fn change_volume(&self, input: &Map<String, Value>) -> Told {
        let percent = number(input, "percent").map(|percent| percent.clamp(0, 100) as u8);
        let mute = flag(input, "mute");
        if percent.is_none() && mute.is_none() {
            return Err("percent or mute is needed".into());
        }
        let changed = self.act(move |state| {
            let mut effects = percent.map(|percent| state.set_volume(percent)).unwrap_or_default();
            effects.extend(mute.into_iter().flat_map(|on| state.set_muted(on)));
            ((), effects)
        });
        changed.ok_or_else(late)?;
        let mut said = Vec::new();
        said.extend(percent.map(|percent| format!("{} {percent}%", self.say("assistant.tool_volume"))));
        let sound = |on| if on { "assistant.tool_muted" } else { "assistant.tool_not_muted" };
        said.extend(mute.map(|on| self.say(sound(on)).to_owned()));
        Ok(said.join(", "))
    }

    // --- plugins ---

    /// Without a wish the games are names only, as there may be many.
    fn list_plugins(&self, input: &Map<String, Value>) -> Told {
        let plugins = self.ask(|host| host.state().open_plugins()).ok_or_else(late)?;
        if plugins.is_empty() {
            return Ok(self.say("assistant.tool_no_plugins").into());
        }
        let (query, wanted) = (text(input, "query").to_lowercase(), text(input, "kind").to_lowercase());
        if !wanted.is_empty() && !KINDS.contains(&wanted.as_str()) {
            return Err(format!("kind: {}", KINDS.join(", ")));
        }
        let fits = |plugin: &&Found| {
            (wanted.is_empty() || kind_of(plugin) == wanted)
                && (plugin.about.name.to_lowercase().contains(&query)
                    || plugin.about.description.to_lowercase().contains(&query))
        };
        let is_short = query.is_empty() && wanted.is_empty();
        let (games, others): (Vec<&Found>, Vec<&Found>) =
            plugins.iter().filter(fits).partition(|plugin| is_short && plugin.about.kind == Kind::Game);
        if games.is_empty() && others.is_empty() {
            return Ok(self.say("assistant.tool_nothing_found").into());
        }
        let line = |plugin: &&Found| {
            let (name, kind, about) = (&plugin.about.name, kind_of(plugin), &plugin.about.description);
            if about.is_empty() { format!("{name} ({kind})\n") } else { format!("{name} ({kind}): {about}\n") }
        };
        let mut out: String = others.iter().map(line).collect();
        if !games.is_empty() {
            let names: Vec<_> = games.iter().map(|plugin| plugin.about.name.as_str()).collect();
            out.push_str(&format!("{} games: {}\n", names.len(), names.join("; ")));
        }
        Ok(out)
    }

    /// By its name or that of its file, or the shortest name with the text in it.
    pub(super) fn begin_plugin(&self, name: &str) -> Told {
        let plugins = self.ask(|host| host.state().open_plugins()).ok_or_else(late)?;
        let wanted = name.to_lowercase();
        let exact = plugins.iter().find(|p| p.stem == name || p.about.name.to_lowercase() == wanted);
        let part = || {
            let parts = plugins.iter().filter(|p| p.about.name.to_lowercase().contains(&wanted));
            parts.min_by_key(|p| p.about.name.len())
        };
        let found = exact.or_else(part).filter(|_| !wanted.is_empty());
        let found = found.ok_or_else(|| format!("{} \"{name}\"", self.say("assistant.tool_no_plugin")))?;
        let stem = found.stem.clone();
        let begun = self.act(move |state| match state.start_plugin(&stem) {
            Ok(effects) => (Ok(()), effects),
            Err(why) => (Err(why), Vec::new()),
        });
        begun.ok_or_else(late)??;
        Ok(format!("{} {}", self.say("assistant.tool_plugin_started"), found.about.name))
    }

    // --- recordings ---

    fn recordings(&self) -> Vec<Recording> {
        let (base, now) = (self.record_dir(), nn_hal::now());
        let files = recordings::files(&base);
        let mut list: Vec<_> = files.iter().map(|file| recordings::describe(&base, file, now)).collect();
        list.sort_by_key(|recording| Reverse(recording.time));
        list
    }

    fn recording(&self, what: &str) -> Result<Recording, String> {
        let mut list = self.recordings();
        let at = match list.iter().position(|recording| recording.id == what) {
            // an id of digits only is no number in the list
            Some(at) if what.len() > 5 => at,
            _ => find(list.iter().map(|recording| Some(recording.title.as_str())), what, "recording")?,
        };
        Ok(list.swap_remove(at))
    }

    fn list_recordings(&self, input: &Map<String, Value>) -> Told {
        let what = text(input, "recording");
        if !what.is_empty() {
            let one = self.recording(what)?;
            let info = if one.info.is_empty() { String::new() } else { format!("{}\n", one.info) };
            let cover = if one.cover.is_some() { "yes" } else { "no" };
            return Ok(format!("{}\n{info}file: {}\ncover: {cover}\nid: {}\n", describe(&one), one.file, one.id));
        }
        let list = self.recordings();
        if list.is_empty() {
            return Ok(format!("There are no recordings in {}.\n", self.record_dir().display()));
        }
        Ok(list.iter().enumerate().map(|(at, one)| format!("{}. {}\n", at + 1, describe(one))).collect())
    }

    fn play_recording(&self, input: &Map<String, Value>) -> Told {
        let one = self.recording(text(input, "recording"))?;
        if self.is_playing() {
            return Err("the box plays something already".into());
        }
        match self.play(&self.record_dir().join(&one.file), &one.title) {
            true => Ok(format!("plays {}", one.title)),
            false => Err("the box did not take the playback".into()),
        }
    }

    fn rename_recording(&self, input: &Map<String, Value>) -> Told {
        let one = self.recording(text(input, "recording"))?;
        let title = text(input, "title");
        if title.is_empty() {
            return Err("the title is empty".into());
        }
        let base = self.record_dir();
        let path = base.join(&one.file);
        if one.is_busy {
            return Err("the recording is still being written".into());
        }
        let playing = self.ask(|host| host.state().film_path()).ok_or_else(late)?;
        if playing.is_some_and(|playing| playing == path) {
            return Err("the recording is on".into());
        }
        let local = |at: std::time::SystemTime| {
            let since = at.duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
            crate::recorder::local(since.as_secs() as i64)
        };
        let new = library::rename(&path, title, local).map_err(|e| e.to_string())?;
        let file = new.strip_prefix(&base).unwrap_or(&new).to_string_lossy();
        Ok(format!("renamed: {}", describe(&recordings::describe(&base, &file, nn_hal::now()))))
    }

    // --- the screen ---

    /// Waits until the screen is another one.
    fn wait_for_screen(&self, time: Duration) {
        let key = || {
            // where a video is does not count
            let page =
                self.page_screen().map(|text| text.lines().filter(|line| !line.starts_with("Plays: ")).collect());
            page.or_else(|| self.ask(|host| host.state().screen_key()))
        };
        let end = Instant::now() + time;
        let first = key();
        while first.is_some() && Instant::now() < end {
            sleep(2 * LOOK);
            if key() != first {
                return;
            }
        }
    }

    /// What was done, and the screen it left. A plugin gets a moment to go on.
    pub(super) fn with_screen(&self, said: &str, end: Instant) -> String {
        if let Some(text) = self.settled_page(end.min(Instant::now() + PAGE_TIME)) {
            return format!("{said}\n\n{text}");
        }
        let end = end.min(Instant::now() + PLUGIN_TIME);
        loop {
            // what was done is through before the next question is
            let seen = self.ask(|host| (host.state().is_settled(), host.state().screen_text()));
            match seen {
                Some((false, _)) if Instant::now() < end => sleep(LOOK / 2),
                Some((_, text)) => return format!("{said}\n\n{text}"),
                None => return format!("{said}; look with tv_screen"),
            }
        }
    }

    /// The same for a plugin, which may open a page; that takes longer.
    fn with_page(&self, said: &str, end: Instant) -> String {
        let end = end.min(Instant::now() + PAGE_OPEN_TIME);
        while Instant::now() < end {
            match self.ask(|host| (host.state().has_page(), host.state().is_settled())) {
                Some((true, _)) => match self.settled_page(end) {
                    Some(text) => return format!("{said}\n\n{text}"),
                    None => break,
                },
                Some((false, false)) => sleep(LOOK),
                _ => break,
            }
        }
        self.with_screen(said, end)
    }

    /// One client at a time operates what is on the screen.
    fn alone(&self) -> Result<MutexGuard<'_, ()>, String> {
        match self.pressing.try_lock() {
            Ok(one) => Ok(one),
            Err(TryLockError::Poisoned(one)) => Ok(one.into_inner()),
            Err(TryLockError::WouldBlock) => Err("another client presses keys".into()),
        }
    }

    fn answer(
        &self,
        input: &Map<String, Value>,
        end: Instant,
        answer: impl FnOnce(&mut State) -> Result<Vec<Effect>, String> + Send + 'static,
    ) -> Result<Told, String> {
        let _one = match self.alone() {
            Ok(one) => one,
            Err(why) => return Ok(Err(why)),
        };
        let on = text(input, "on").to_lowercase();
        let done = self.act(move |state| {
            if !state.is_for_viewer()
                && let Err(why) = is_on(state, &on)
            {
                return (Err(why), Vec::new());
            }
            let before = state.page_answers();
            match answer(state) {
                Ok(effects) => {
                    let asks = effects.iter().any(hbbtv::is_question);
                    (Ok(before.filter(|_| asks)), effects)
                }
                Err(why) => (Err(why), Vec::new()),
            }
        });
        let asked = match done.ok_or_else(late)? {
            Ok(asked) => asked,
            Err(why) => return Ok(Err(why)),
        };
        if let Some(before) = asked {
            let answered = |said: &hbbtv::Said| said.count > before.count;
            let said = self.wait_for_page(|state| state.page_answers(), answered);
            let why = said.map_or_else(|| "The application does not answer.".into(), |said| said.text);
            if !why.is_empty() {
                return Ok(Err(why));
            }
        }
        Ok(Ok(self.with_screen("done", end)))
    }

    // --- HbbTV ---

    /// Asks the state until the answer is the wanted one, or the page has taken too long.
    fn wait_for_page<T: Send + 'static>(
        &self,
        look: fn(&State) -> Option<T>,
        is_wanted: impl Fn(&T) -> bool,
    ) -> Option<T> {
        let end = Instant::now() + PAGE_PATIENCE;
        while Instant::now() < end {
            let seen = self.ask(move |host| look(host.state())).flatten()?;
            if is_wanted(&seen) {
                return Some(seen);
            }
            sleep(LOOK / 2);
        }
        None
    }

    /// What the open application shows now, None if there is none.
    fn page_screen(&self) -> Option<String> {
        let before = self.act(|state| state.ask_page()).flatten()?;
        let seen = self.wait_for_page(State::page_screens, |count| *count > before);
        let text = self.ask(|host| host.state().has_page().then(|| host.state().screen_text())).flatten()?;
        Some(if seen.is_some() { text } else { format!("{text}The application does not answer now.\n") })
    }

    /// What the application shows once it holds still. What a key began may show late, so a page that did not change
    /// gets a moment before that counts as its answer; one that never holds still, with a clock or a ticker, gets a
    /// second, one without a word yet longer, and one that says it loads all of the time.
    fn settled_page(&self, end: Instant) -> Option<String> {
        let mut last: Option<String> = None;
        let mut calm = None;
        let mut has_changed = false;
        loop {
            let (is_loading, plays) = self.ask(|host| {
                let state = host.state();
                state.has_page().then(|| (state.page_loads(), state.page_plays()))
            })??;
            let is_late = Instant::now() >= end;
            if is_loading && !is_late {
                (last, calm) = (None, None);
                sleep(PAGE_LOOK);
                continue;
            }
            let calm = calm.get_or_insert_with(Instant::now).elapsed();
            let text = self.page_screen()?;
            let is_same = last.as_ref() == Some(&text);
            has_changed |= last.is_some() && !is_same;
            let is_blank = !plays && !text.contains("\nText:\n") && calm < PAGE_SILENT
                || text.contains("\nEntries are loading.\n");
            let is_still = if is_same { has_changed || calm >= PAGE_QUIET } else { calm >= PAGE_RESTLESS };
            if is_late || is_still && !is_blank {
                return Some(text);
            }
            last = Some(text);
            sleep(PAGE_LOOK);
        }
    }

    fn hbbtv(&self, input: &Map<String, Value>, end: Instant) -> Result<Told, String> {
        if flag(input, "close") == Some(true) {
            let closed = self.act(|state| {
                let is_open = state.has_page();
                (is_open, state.close_page("a remote client closed it"))
            });
            return Ok(match closed.ok_or_else(late)? {
                true => Ok(self.with_screen("closed", end)),
                false => Err("no HbbTV application is open".into()),
            });
        }
        let app = match input.get("app") {
            Some(Value::Number(number)) => number.to_string(),
            _ => text(input, "app").to_owned(),
        };
        // a channel tells of its applications a moment after the zap
        let wait = end.min(Instant::now() + APPS_TIME);
        while Instant::now() < wait && self.ask(|host| host.state().waits_for_apps()).ok_or_else(late)? {
            sleep(LOOK);
        }
        let opened = self.act(move |state| match state.open_app_named(&app) {
            Ok(effects) => (Ok(()), effects),
            Err(why) => (Err(why), Vec::new()),
        });
        if let Err(why) = opened.ok_or_else(late)? {
            return Ok(Err(why));
        }
        let text = self.settled_page(end.min(Instant::now() + PAGE_OPEN_TIME));
        Ok(match text {
            Some(text) => Ok(format!("opened\n\n{text}")),
            None => Err(self.with_screen("the application did not start", end)),
        })
    }

    fn walk(&self, input: &Map<String, Value>, end: Instant) -> Result<Told, String> {
        let name = |value: &Value| value.as_str().map_or_else(|| value.to_string(), str::to_owned);
        let path = match input.get("path") {
            Some(Value::Array(names)) => names.iter().map(name).collect(),
            Some(one) => vec![name(one)],
            None => Vec::new(),
        };
        let set = input.get("set").map(name);
        let here = flag(input, "here") == Some(true);
        let visible = flag(input, "visible").unwrap_or(here || set.is_none());
        let leave = flag(input, "leave").unwrap_or(set.is_some());
        let walk = Walk { path, set, leave, here, visible };
        let _one = match self.alone() {
            Ok(one) => one,
            Err(why) => return Ok(Err(why)),
        };
        let said = self.act(move |state| state.walk(&walk)).ok_or_else(late)?;
        if !visible {
            return Ok(said);
        }
        let with_screen = |said: String| self.with_screen(&said, end);
        Ok(said.map(with_screen).map_err(with_screen))
    }

    fn press_keys(&self, input: &Map<String, Value>, end: Instant) -> Result<Told, String> {
        let name = text(input, "key").to_lowercase();
        let Some(&(_, code)) = KEYS.iter().find(|(known, _)| *known == name) else {
            return Ok(Err(format!("no key \"{name}\"")));
        };
        let _one = match self.alone() {
            Ok(one) => one,
            Err(why) => return Ok(Err(why)),
        };
        // an application has a key for it
        let code_in = move |state: &State| if name == "back" && state.has_page() { BACK } else { code };
        let again = code_in.clone();
        let on = text(input, "on").to_lowercase();
        let times = number(input, "times").filter(|times| (1..=20).contains(times)).unwrap_or(1);
        // the screen is looked at and the key pressed in one go
        let first = self.act(move |state| {
            if state.is_for_viewer() {
                return (Err(VIEWER_ONLY.to_owned()), Vec::new());
            }
            if !state.knows_key(code) {
                return (Err("this version does nothing with that key yet".into()), Vec::new());
            }
            if let Err(why) = is_on(state, &on) {
                return (Err(why), Vec::new());
            }
            let code = code_in(state);
            let before = (state.window_key(), state.viewer_presses());
            (Ok(before), state.press(code).unwrap_or_default())
        });
        let (window, presses) = match first.ok_or_else(late)? {
            Ok(before) => before,
            Err(why) => return Ok(Err(why)),
        };
        for pressed in 1..times {
            let (window, code_in) = (window.clone(), again.clone());
            let next = self.act(move |state| {
                let why = if state.is_for_viewer() || state.window_key() != window {
                    "the screen changed"
                } else if state.viewer_presses() != presses {
                    "the viewer pressed a key"
                } else {
                    return (None, state.press(code_in(state)).unwrap_or_default());
                };
                (Some(why), Vec::new())
            });
            if let Some(why) = next.unwrap_or(Some("the box took no more")) {
                return Ok(Ok(self.with_screen(&format!("pressed {pressed} of {times} times, then {why}"), end)));
            }
        }
        Ok(Ok(self.with_screen("pressed", end)))
    }
}
