//! Timers and series timers.

use super::guide::is_there;
use super::{Answer, Call, items, json, parse_uint, problem};
use crate::http::Response;
use nn_dvb::ChannelId;
use nn_timer::{Action, NewTimer, NoRule, Repeat, Rule, Target, Timer};
use serde_json::{Value, json};

/// How late a timer may be set.
const LATE: i64 = 120;

pub(crate) fn kind(action: &Action) -> &'static str {
    match action {
        Action::Shutdown => "shutdown",
        Action::Zap(_) => "zapto",
        Action::Standby(_) => "standby",
        Action::Record(_) => "record",
        Action::Remind(_) => "remind",
        Action::Sleep => "sleeptimer",
        Action::Plugin(_) => "exec-plugin",
    }
}

pub(crate) fn title(timer: &Timer) -> &str {
    match &timer.action {
        Action::Record(target) | Action::Zap(target) => &target.title,
        Action::Remind(text) | Action::Plugin(text) => text,
        _ => "",
    }
}

fn timer_json(timer: &Timer) -> Value {
    let target = timer.target().cloned().unwrap_or_default();
    json!({
        "id": timer.id,
        "kind": kind(&timer.action),
        "channel_id": target.channel.to_string(),
        "start": timer.alarm,
        "stop": timer.stop,
        "title": title(timer),
        "repeat": timer.repeat.number(),
        "repeat_count": timer.count,
        "state": timer.state as u8,
        "announce": timer.announce,
        "epg_id": format!("{:x}", target.epg_id),
        "epg_start": target.epg_start,
        "standby_on": timer.action == Action::Standby(true),
        "recording_dir": target.dir,
    })
}

pub fn list(call: &Call) -> Answer {
    let mut timers = call.site.tv.timers();
    timers.sort_by_key(|timer| timer.alarm);
    Ok(json(200, &items(timers.iter().map(timer_json))))
}

const MEMBERS: [&str; 15] = [
    "kind",
    "start",
    "channel_id",
    "stop",
    "title",
    "repeat",
    "repeat_count",
    "announce",
    "epg_id",
    "epg_start",
    "standby_on",
    "recording_dir",
    "recording_safety",
    "auto_adjust",
    "force",
];

pub fn new(call: &Call) -> Answer {
    let body = call.body(&MEMBERS, &["kind", "start"])?;
    let (kind, mut start) = (body.text("kind", 32)?, body.int("start")?);
    let (channel, stop) = (ChannelId(body.hex("channel_id")?), body.int("stop")?);
    let (title, repeat) = (body.text("title", 512)?, body.int("repeat")?);
    let (count, mut announce) = (body.int("repeat_count")?, body.int("announce")?);
    let (epg_id, mut epg_start) = (body.hex("epg_id")?, body.int("epg_start")?);
    let standby_on = body.flag("standby_on", false)?;
    let dir = body.text("recording_dir", 1024)?;
    let (margins, adjust) = (body.flag("recording_safety", false)?, body.flag("auto_adjust", false)?);
    let force = body.flag("force", false)?;

    let (records, runs_now, zaps) = (kind == "record", kind == "immediate-record", kind == "zapto");
    let is_recording = records || runs_now;
    if !is_recording && !["shutdown", "zapto", "standby", "remind", "sleeptimer"].contains(&kind.as_str()) {
        let detail = format!("kind is not a timer this box can set: {kind}");
        return Err(problem(400, "not-a-listed-value", detail));
    }
    if (is_recording || zaps) && channel.0 == 0 {
        return Err(problem(400, "timer-without-channel", "this kind of timer needs channel_id"));
    }
    if channel.0 != 0 {
        is_there(call, channel.0)?;
    }
    let no_time = || Err(problem(400, "recording-without-duration", "a recording needs a stop after its start"));
    if is_recording && stop <= start {
        return no_time();
    }
    if !is_recording && stop != 0 {
        return Err(problem(400, "no-such-parameter", "only a recording takes stop"));
    }
    let now = call.site.access.surroundings().now();
    // a programme that runs already is recorded from now on; its own start stays for the guide
    if records && repeat == 0 && start < now && stop > now {
        if epg_start == 0 {
            epg_start = start;
        }
        start = now;
        if announce != 0 && announce < now {
            announce = now;
        }
    }
    if repeat == 0 && start < now.saturating_sub(LATE) {
        return Err(problem(400, "timer-in-the-past", "a one-time timer cannot start in the past"));
    }
    if runs_now {
        start = now;
        if stop <= now {
            return no_time();
        }
    }
    if announce == 0 {
        announce = start;
    }
    if is_recording && !force {
        no_conflict(call, start, stop, channel)?;
    }

    let target = Target { channel, epg_id, epg_start, dir, margins, adjust, ..Target::default() };
    let action = match kind.as_str() {
        "record" => Action::Record(target.clone()),
        "zapto" => Action::Zap(Target { dir: String::new(), ..target.clone() }),
        "standby" => Action::Standby(standby_on),
        "remind" => Action::Remind(title),
        "sleeptimer" => Action::Sleep,
        _ => Action::Shutdown,
    };
    let count = u32::try_from(count).unwrap_or(0);
    let repeat = Repeat::from_number(repeat);
    let id = match runs_now {
        true => call.site.tv.record_now(Target { dir: String::new(), ..target }, stop),
        false => call.site.tv.add_timer(NewTimer { announce, alarm: start, stop, repeat, count, action }),
    };
    let id = id.ok_or_else(|| problem(500, "timer-not-created", "the timer daemon did not take the timer"))?;
    Ok(json(201, &json!({"id": id.to_string()})).with("Location", format!("/api/v1/timers/{id}")))
}

/// The same check as in the menus: what cannot be recorded beside the timers there are is refused.
fn no_conflict(call: &Call, start: i64, stop: i64, channel: ChannelId) -> Result<(), super::Problem> {
    let conflicts = call.site.tv.conflicts(start, stop, channel);
    if conflicts.is_empty() {
        return Ok(());
    }
    let name = |timer| match title(timer) {
        "" => kind(&timer.action).to_owned(),
        title => title.to_owned(),
    };
    let time = |at| {
        let local = call.site.access.surroundings().local(at);
        format!("{:02}:{:02}", local.hour, local.minute)
    };
    let words = conflicts.iter().map(|t| format!("\"{}\" {}-{}", name(t), time(t.alarm), time(t.stop)));
    let detail = format!("overlaps with {}", words.collect::<Vec<_>>().join(", "));
    let list: Value = conflicts.iter().map(|t| json!({"title": name(t), "start": t.alarm, "stop": t.stop})).collect();
    Err(problem(409, "timer-conflict", detail).extra("conflicts", list))
}

pub fn delete(call: &Call) -> Answer {
    let id = parse_uint(call.arg()).filter(|id| (1..=0x7fff_ffff).contains(id));
    let id = id.ok_or_else(|| problem(400, "bad-int", "the timer id is a number from 1"))?;
    match call.site.tv.remove_timer(id as u32) {
        true => Ok(Response::new(204)),
        false => Err(problem(404, "no-such-timer", "no timer with that id")),
    }
}

fn rule_json(call: &Call, rule: &Rule) -> Value {
    let channels = call.site.tv.channels();
    let name = channels.get(rule.channel).map_or("", |channel| channel.display_name());
    json!({"id": rule.id, "title": rule.title, "channel_id": rule.channel.to_string(), "channel": name,
        "created": rule.created, "timers": rule.timers, "conflicts": rule.conflicts, "missed": rule.missed()})
}

pub fn series(call: &Call) -> Answer {
    Ok(json(200, &items(call.site.tv.series().iter().map(|rule| rule_json(call, rule)))))
}

pub fn series_new(call: &Call) -> Answer {
    let body = call.body(&["title", "channel_id"], &["title", "channel_id"])?;
    let title = body.text("title", 512)?;
    let channel = is_there(call, body.hex("channel_id")?)?;
    match call.site.tv.add_series(&title, channel) {
        Ok((rule, added)) => {
            let mut answer = rule_json(call, &rule);
            // timers for what the guide has now
            answer["added"] = added.into();
            Ok(json(201, &answer).with("Location", format!("/api/v1/timers/series/{}", rule.id)))
        }
        Err(NoRule::Exists(id)) => {
            let detail = "that title has a series timer on this channel already";
            Err(problem(409, "series-rule-exists", detail).extra("id", id))
        }
        Err(_) => Err(problem(500, "series-rule-not-created", "the series timer could not be made")),
    }
}

pub fn series_delete(call: &Call) -> Answer {
    match call.site.tv.remove_series(call.arg()) {
        true => Ok(Response::new(204)),
        false => Err(problem(404, "no-such-series-rule", "no series timer with that id")),
    }
}
