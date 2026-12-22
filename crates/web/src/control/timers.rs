//! The timers.

use super::guide::time_and_date;
use super::lists::short;
use super::live::by_name;
use super::out::{Format, Out};
use super::{Call, error, hex, number, ok, text};
use crate::access::Level;
use crate::date::moment;
use crate::http::Response;
use crate::surroundings::Surroundings;
use crate::text::cut;
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use nn_record::LocalTime;
use nn_timer::{Action, Change, NewTimer, Repeat, Target, Timer, Tracks};
use std::fmt::Write;

/// The longest name in a plain list and the longest message in the others, in bytes.
const NAME: usize = 22;
const MESSAGE: usize = 20;

pub fn timer(call: &Call) -> Response {
    let (tv, out) = (&call.site.tv, call.out(false));
    if call.params.is_empty() || !call.get("format").is_empty() {
        return if out.format == Format::Plain { plain_list(call) } else { list(call, out) };
    }
    match call.get("action") {
        "new" => return set(call, false),
        "modify" => return set(call, true),
        "remove" => {
            let _ = tv.remove_timer(number(call.get("id")) as u32);
        }
        _ => {
            let (lead, lag) = tv.margins();
            return match call.get("get") {
                "" => out.page(""),
                "pre" => out.page(format!("{lead}\n")),
                "post" => out.page(format!("{lag}\n")),
                _ => out.error(""),
            };
        }
    }
    out.ok()
}

pub fn send(call: &Call) -> Response {
    let force = ["1", "true"].contains(&call.get("force"));
    let (address, name) = (call.get("ip"), call.get("name"));
    let is_sent = match (address, name) {
        _ if call.params.is_empty() => return text(""),
        ("", "") => false,
        ("", name) => call.site.tv.send_timers(name, true, force),
        (address, _) => call.site.tv.send_timers(address, false, force),
    };
    if is_sent { ok() } else { error() }
}

/// The number of a kind and the key of its name.
fn kind(action: &Action) -> (u8, &'static str) {
    match action {
        Action::Shutdown => (1, "shutdown"),
        Action::Zap(_) => (3, "zapto"),
        Action::Standby(_) => (4, "standby"),
        Action::Record(_) => (5, "record"),
        Action::Remind(_) => (6, "remind"),
        Action::Sleep => (7, "sleeptimer"),
        Action::Plugin(_) => (8, "execplugin"),
    }
}

fn channel_name(call: &Call, id: ChannelId) -> String {
    match call.site.tv.channels().get(id).map(Channel::display_name) {
        // what is unknown was taken for TV
        None | Some("") => "Unknown TV-Channel".into(),
        Some(name) => name.into(),
    }
}

fn plain_list(call: &Call) -> Response {
    let mut out = String::new();
    let by_id = call.get("format") == "id";
    for timer in call.site.tv.timers() {
        let data = match &timer.action {
            Action::Zap(target) | Action::Record(target) if by_id => target.channel.to_string(),
            _ if by_id => "0".into(),
            Action::Zap(target) | Action::Record(target) => cut(&channel_name(call, target.channel), NAME).into(),
            Action::Standby(on) => format!("Standby: {}", if *on { "ON" } else { "OFF" }),
            Action::Remind(message) => cut(message, NAME).into(),
            _ => String::new(),
        };
        let Timer { id, repeat, count, announce, alarm, stop, .. } = timer;
        let _ = writeln!(
            out,
            "{id} {} {} {count} {announce} {alarm} {stop} {data}",
            kind(&timer.action).0,
            repeat.number()
        );
    }
    Out::default().page(out)
}

fn repeat_name(call: &Call, repeat: Repeat) -> String {
    let name = |name: &str| call.site.tv.text(&format!("timerlist.repeat.{name}"));
    let days = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    match repeat {
        Repeat::Once => name("once"),
        Repeat::Daily => name("daily"),
        Repeat::Weekly => name("weekly"),
        Repeat::Biweekly => name("biweekly"),
        Repeat::Fourweekly => name("fourweekly"),
        Repeat::Monthly => name("monthly"),
        Repeat::Weekdays(on) => {
            let days = days.iter().enumerate().filter(|(day, _)| on >> day & 1 == 1);
            days.map(|(_, day)| name(day) + " ").collect()
        }
    }
}

fn list(call: &Call, out: Out) -> Response {
    let (tv, surroundings) = (&call.site.tv, call.site.access.surroundings());
    let (lead, lag) = tv.margins();
    let mut timers = tv.timers();
    timers.sort_by_key(|timer| timer.alarm);
    let time = |name: &str, at: i64, next: bool| {
        let local = surroundings.local(at);
        let [time, date] = time_and_date(local);
        let mut item = String::new();
        for (name, value) in [
            ("text", format!("{date} {time}")),
            ("date", date),
            ("time", time),
            ("digits", at.to_string()),
            ("day", local.day.to_string()),
            ("month", local.month.to_string()),
            ("year", local.year.to_string()),
            ("hour", local.hour.to_string()),
        ] {
            item += &out.pair(name, value, true);
        }
        out.item(name, item + &out.pair("min", local.minute.to_string(), false), next)
    };
    // as it is, and without the margin
    let times =
        |name, at, margin| out.array(name, time("normal", at, true) + &time("safety", at - margin, false), true);
    let items = timers.iter().map(|timer| {
        let (number, name) = kind(&timer.action);
        let mut item = out.pair("type", tv.text(&format!("timerlist.type.{name}")), true)
            + &out.pair("id", timer.id.to_string(), true)
            + &out.pair("state", (timer.state as u8).to_string(), true)
            + &out.pair("type_number", number.to_string(), true)
            + &times("alarm", timer.alarm, lead)
            + &times("announce", timer.announce, lead);
        if timer.stop > 0 {
            item += &times("stop", timer.stop, lag);
        }
        let start = timer.target().map_or(0, |target| target.epg_start);
        item += &out.array("start", time("normal", start, false), true);
        let count = match (timer.repeat, timer.count) {
            (Repeat::Once, _) => "-".into(),
            (_, 0) => "&#x221E;".into(),
            (_, count) => format!("{count}x"),
        };
        let repeat = out.pair("count", count, true)
            + &out.pair("number", timer.repeat.number().to_string(), true)
            + &out.pair("text", repeat_name(call, timer.repeat), true)
            + &out.pair("weekdays", timer.repeat.weekdays(), false);
        item += &out.object("repeat", repeat, false);
        item + &data(call, out, &timer.action)
    });
    let config = out.pair("pre_delay", lead.to_string(), true) + &out.pair("post_delay", lag.to_string(), false);
    let list = out.object("config", config, true) + &out.array("timer_list", out.items("timer", items), false);
    let list = if out.format == Format::Json { out.item("timer", list, false) } else { list };
    out.result(out.array("timer", list, false))
}

/// What a kind has beyond the others.
fn data(call: &Call, out: Out, action: &Action) -> String {
    let one = |name, value| out.next().to_owned() + &out.pair(name, value, false);
    let target = match action {
        Action::Standby(on) => return one("status", if *on { "on".into() } else { "off".into() }),
        Action::Remind(message) => return one("message", out.value(cut(message, MESSAGE))),
        Action::Plugin(name) => return one("plugin", out.value(name)),
        Action::Shutdown | Action::Sleep => return String::new(),
        Action::Zap(target) | Action::Record(target) => target,
    };
    let is_recording = matches!(action, Action::Record(_));
    let start = Some(target.epg_start);
    let known = (target.epg_id != 0).then(|| call.site.tv.broadcast(target.epg_id, start)).flatten();
    let title = known.map_or(target.title.clone(), |known| known.title);
    let item = out.next().to_owned()
        + &out.pair("channel_id", target.channel.to_string(), true)
        + &out.pair("channel_name", out.value(&channel_name(call, target.channel)), true)
        + &out.pair("title", out.value(&title), is_recording);
    if !is_recording {
        return item;
    }
    let has = |tracks: Tracks| if target.tracks.0 & tracks.0 != 0 { "true" } else { "false" };
    let configured = if target.tracks == Tracks::CONFIGURED { "true" } else { "false" };
    let audio = out.pair("apids_conf", configured, true)
        + &out.pair("apids_std", has(Tracks::STANDARD), true)
        + &out.pair("apids_alt", has(Tracks::ALTERNATIVE), true)
        + &out.pair("apids_ac3", has(Tracks::AC3), false);
    item + &out.object("audio", audio, true)
        + &out.pair("recording_dir", out.value(&target.dir), true)
        + &out.pair("epg_id", format!("{:x}", target.epg_id), false)
}

/// The moment the clock on the wall shows so. Days beyond the end of a month are in the next one.
fn from_local(surroundings: &dyn Surroundings, at: LocalTime) -> i64 {
    let as_utc = |at: LocalTime| {
        let seconds = i64::from(at.hour) * 3600 + i64::from(at.minute) * 60 + i64::from(at.second);
        moment(at.year.into(), at.month.into(), at.day.into(), seconds)
    };
    let wanted = as_utc(at);
    // the second look counts where the clock is changed in between
    let offset = |at| as_utc(surroundings.local(at)) - at;
    wanted - offset(wanted - offset(wanted))
}

/// Numbers with dots between, as far as there are any.
fn dotted(text: &str) -> Vec<i64> {
    let starts = |part: &&str| part.trim_start().starts_with(|c: char| c.is_ascii_digit());
    text.split('.').take_while(starts).map(number).collect()
}

/// Reads a day as DD.MM.YYYY and a time as HH.MM, with dots. What is missing stays.
fn change_time(at: &mut LocalTime, date: &str, time: &str) {
    if let [day, month, year, ..] = dotted(date)[..] {
        set_parts(at, [Some(day), Some(month), Some(year), None, None]);
    }
    let time = dotted(time);
    set_parts(at, [None, None, None, time.first().copied(), time.get(1).copied()]);
}

/// Day, month, year, hour and minute, each brought into its limits.
fn set_parts(at: &mut LocalTime, [day, month, year, hour, minute]: [Option<i64>; 5]) {
    at.year = year.map_or(at.year, |year| year.clamp(1970, 2099) as u16);
    let set = |part: &mut u8, value: Option<i64>, least, most| {
        *part = value.map_or(*part, |value| value.clamp(least, most) as u8);
    };
    set(&mut at.month, month, 1, 12);
    set(&mut at.day, day, 1, 31);
    set(&mut at.hour, hour, 0, 23);
    set(&mut at.minute, minute, 0, 59);
}

struct Times {
    announce: i64,
    alarm: i64,
    stop: i64,
}

/// The time comes in seconds, as texts or in pieces.
fn times(call: &Call) -> Times {
    if !call.get("alarm").is_empty() {
        let alarm = number(call.get("alarm"));
        let announce = if call.get("announce").is_empty() { alarm } else { number(call.get("announce")) };
        return Times { announce, alarm, stop: number(call.get("stop")) };
    }
    let surroundings = call.site.access.surroundings();
    let mut at = LocalTime { second: 0, ..surroundings.local(surroundings.now()) };
    if !call.get("alDate").is_empty() {
        change_time(&mut at, call.get("alDate"), call.get("alTime"));
        let alarm = from_local(surroundings, at);
        let mut end = LocalTime { second: 0, ..surroundings.local(alarm) };
        change_time(&mut end, call.get("stDate"), call.get("stTime"));
        let next_day = call.get("stDate").is_empty() && at.hour > end.hour;
        let stop = from_local(surroundings, end) + if next_day { 86400 } else { 0 };
        return Times { announce: alarm, alarm, stop };
    }
    let parts = |names: [&str; 5]| names.map(|name| Some(call.get(name)).filter(|part| !part.is_empty()).map(number));
    set_parts(&mut at, parts(["ad", "amo", "ay", "ah", "ami"]));
    let alarm = from_local(surroundings, at);
    set_parts(&mut at, parts(["sd", "smo", "sy", "sh", "smi"]));
    Times { announce: alarm, alarm, stop: from_local(surroundings, at) }
}

fn set(call: &Call, is_change: bool) -> Response {
    let (tv, out) = (&call.site.tv, call.out(false));
    let is_on = |name: &str| ["1", "on"].contains(&call.get(name));
    let Times { mut announce, alarm, stop } = times(call);
    if announce != 0 {
        announce -= 60;
    }
    let repeat = match number(call.get("rep")) {
        // the days of the week may come by themselves
        repeat @ 0x100.. if call.get("wd").is_empty() => Repeat::from_number(repeat),
        0x100.. => Repeat::from_weekdays(call.get("wd")),
        repeat => Repeat::from_number(repeat),
    };
    let count = number(call.get("repcount")).max(0) as u32;
    let mut tracks = [("apst", Tracks::STANDARD), ("apal", Tracks::ALTERNATIVE), ("apac", Tracks::AC3)]
        .into_iter()
        .filter(|(name, _)| call.get(name) == "on")
        .map(|(_, tracks)| tracks.0)
        .reduce(|a, b| a | b)
        .map(Tracks);
    if call.get("apcf") == "on" {
        tracks = Some(Tracks::CONFIGURED);
    }
    let channel = match call.get("channel_id") {
        "" => by_name(call, call.get("channel_name")),
        id => hex(id).map(|(id, _)| ChannelId(id)),
    };
    // a transponder may have moved since the client learned the id
    let channel = channel.map(|wanted| {
        let channels = tv.channels();
        let same = channels.all.keys().find(|id| short(**id) == short(wanted));
        if channels.get(wanted).is_some() { wanted } else { same.copied().unwrap_or(wanted) }
    });
    let target = Target {
        channel: channel.unwrap_or(ChannelId(0)),
        epg_start: number(call.get("start")),
        margins: is_on("rs"),
        adjust: is_on("aj"),
        ..Target::default()
    };
    let dir = match call.get("rec_dir") {
        "" => tv.record_dir().to_string_lossy().into_owned(),
        dir => dir.into(),
    };
    let kind = if call.get("type").is_empty() { 5 } else { number(call.get("type")) };
    let action = match kind {
        1 => Action::Shutdown,
        3 => Action::Zap(target),
        4 => Action::Standby(call.get("sbon") == "1"),
        5 => Action::Record(Target { dir: dir.clone(), tracks: tracks.unwrap_or_default(), ..target }),
        6 => Action::Remind(call.get("msg").into()),
        7 => Action::Sleep,
        // as `startplugin`
        8 if call.level < Level::System => return out.page(""),
        8 => Action::Plugin(call.get("PluginName").into()),
        _ => return out.error(""),
    };
    let is_recording = matches!(action, Action::Record(_));
    if is_recording {
        announce -= 120;
    }
    let is_change = is_change || call.get("update") == "1";
    if is_change && !call.get("id").is_empty() {
        let dir = is_recording.then_some(dir);
        let change = Change { announce, alarm, stop, repeat, count, dir };
        tv.change_timer(number(call.get("id")) as u32, change, tracks);
        return out.ok();
    }
    if is_change {
        // without an id it takes the place of the one that starts then
        let begin = alarm - if is_on("rs") { tv.margins().0 } else { 0 };
        if let Some(old) = tv.timers().iter().find(|timer| timer.alarm == begin) {
            tv.remove_timer(old.id);
        }
    }
    tv.add_timer(NewTimer { announce, alarm, stop, repeat, count, action });
    out.ok()
}
