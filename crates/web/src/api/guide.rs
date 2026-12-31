//! The programme guide.

use super::channels::{exists, limit, of_bouquet, page, wanted};
use super::{Answer, Call, Problem, items, json, parse_hex, parse_uint, problem};
use crate::http::Response;
use crate::tv::{Library, Offer};
use nn_dvb::ChannelId;
use nn_epg::Entry;
use serde_json::{Value, json};

/// One programme with its long text, which the grid leaves out.
pub fn event(call: &Call) -> Answer {
    let id = parse_hex(call.arg()).filter(|id| *id != 0);
    let id = id.ok_or_else(|| problem(400, "bad-int", "the event id is a hexadecimal identifier"))?;
    let bad = || problem(400, "bad-int", "parameter start is a time in seconds");
    let start = call.query("start").map(|start| parse_uint(start).ok_or_else(bad)).transpose()?;
    let start = start.filter(|start| *start != 0).map(|start| i64::try_from(start).unwrap_or(i64::MAX));
    let found = call.site.tv.broadcast(id, start);
    let found = found.ok_or_else(|| problem(404, "no-such-event", "the guide has no such programme"))?;
    Ok(json(
        200,
        &json!({"id": format!("{:x}", found.id), "title": found.title, "info1": found.info1, "info2": found.info2,
            "start": found.start, "duration": found.duration}),
    ))
}

fn entry(entry: &Entry, channel: &str) -> Value {
    json!({"id": format!("{:x}", entry.id.0), "channel_id": channel, "title": entry.title,
        "description": entry.text, "start": entry.start, "duration": entry.duration})
}

pub fn current(call: &Call) -> Answer {
    let id = call.query("channel");
    let id = id.ok_or_else(|| problem(400, "missing-parameter", "parameter channel is needed"))?;
    let channels = call.site.tv.channels();
    let id = wanted(&channels, id)?.id;
    let current = call.site.tv.now_next(channels.guide(id)).current;
    let current =
        current.ok_or_else(|| problem(404, "no-current-event", "the guide has nothing on this channel now"))?;
    Ok(json(200, &entry(&current, &id.to_string())))
}

/// What the channels of a bouquet, or those named, show between two times.
pub fn grid(call: &Call) -> Answer {
    let time = |name| call.query(name).and_then(parse_uint).map(|time| i64::try_from(time).unwrap_or(i64::MAX));
    let (Some(from), Some(to)) = (time("from"), time("to")) else {
        return Err(problem(400, "bad-int", "from and to are Unix times in seconds, to after from"));
    };
    if to <= from {
        return Err(problem(400, "bad-int", "from and to are Unix times in seconds, to after from"));
    }
    let limit = limit(call, 20, 100)?;
    let channels = call.site.tv.channels();
    let list = match (call.query("bouquet"), call.query("channels")) {
        (Some(_), None) => of_bouquet(call, &channels, None)?,
        (None, Some(ids)) => {
            let ids = ids.strip_suffix(',').unwrap_or(ids).split(',').filter(|_| !ids.is_empty());
            let list = ids.map(|id| wanted(&channels, id.trim())).collect::<Result<Vec<_>, _>>()?;
            if list.len() > 200 {
                return Err(problem(400, "too-many-channels", "at most 200 channels can be named"));
            }
            list
        }
        _ => return Err(problem(400, "missing-parameter", "name either a bouquet or channels")),
    };
    let (page, next) = page(call, &list, limit)?;
    let mut answer = items(page.into_iter().map(|channel| {
        let id = channel.id.to_string();
        let events = call.site.tv.list(channels.guide(channel.id));
        // how far the guide reaches, for the page to know its first and last day
        let until = events.iter().map(Entry::end).max().unwrap_or(0);
        let shown = events.iter().filter(|event| event.start < to && event.end() > from);
        let shown: Value = shown.map(|event| entry(event, &id)).collect();
        let since = events.iter().map(|event| event.start).min().unwrap_or(0);
        json!({"channel_id": id, "events": shown, "truncated": false, "since": since, "until": until})
    }));
    if let Some(next) = next {
        answer["next_cursor"] = next.into();
    }
    Ok(json(200, &answer))
}

fn offer(offer: &Offer) -> Value {
    json!({"title": offer.title, "channel": offer.channel, "start": offer.start, "duration": offer.duration,
        "url": offer.address})
}

/// A programme in the media libraries of the broadcasters, whether it is over or still to come.
pub fn library(call: &Call) -> Answer {
    let id = call.query("channel").ok_or_else(|| problem(400, "missing-parameter", "parameter channel is needed"))?;
    let (_, _, found) = look(call, id, call.query("start").and_then(parse_uint))?;
    let mut answer = items(found.all.iter().map(offer));
    answer["sure"] = found.sure.as_ref().map(offer).into();
    Ok(json(200, &answer))
}

fn look(call: &Call, id: &str, start: Option<u64>) -> Result<(ChannelId, Entry, Library), Problem> {
    let start = start.and_then(|start| i64::try_from(start).ok());
    let start = start.ok_or_else(|| problem(400, "bad-int", "start is a time in seconds"))?;
    let tv = &call.site.tv;
    let channels = tv.channels();
    let id = wanted(&channels, id)?.id;
    let entry = tv.list(channels.guide(id)).into_iter().find(|entry| entry.start == start);
    let entry = entry.ok_or_else(|| problem(404, "no-such-event", "the guide has no such programme"))?;
    let found = tv.library(id, &entry).map_err(|e| problem(502, "library-unavailable", e))?;
    Ok((id, entry, found))
}

/// Brings what a media library has of a programme to the recordings.
pub fn record(call: &Call) -> Answer {
    let body = call.body(&["channel", "start", "url"], &["channel", "start", "url"])?;
    let (id, address) = (body.text("channel", 16)?, body.text("url", 2048)?);
    // only what is really there
    let (id, entry, found) = look(call, &id, u64::try_from(body.int("start")?).ok())?;
    let is_sure = found.sure.as_ref().is_some_and(|offer| offer.address == address);
    let offer = found.sure.iter().chain(&found.all).find(|offer| offer.address == address);
    let offer = offer.ok_or_else(|| problem(404, "not-found", "the media libraries have no such film"))?;
    match call.site.tv.load(id, &entry, offer, is_sure) {
        true => Ok(Response::new(202)),
        false => Err(problem(409, "busy", "it is on its way already")),
    }
}

/// Shows a film of a media library on the TV.
pub fn play(call: &Call) -> Answer {
    let body = call.body(&["url", "title"], &["url", "title"])?;
    let (address, title) = (body.text("url", 2048)?, body.text("title", 512)?);
    let is_plain = !address.contains(|c: char| c.is_control() || c.is_whitespace());
    if !(is_plain && (address.starts_with("https://") || address.starts_with("http://"))) {
        return Err(problem(400, "bad-string", "url is no web address"));
    }
    if call.site.tv.is_playing() {
        return Err(problem(409, "busy", "the box plays something already"));
    }
    match call.site.tv.play_address(&address, &title) {
        true => Ok(Response::new(202)),
        false => Err(problem(503, "busy", "the box did not take the playback")),
    }
}

/// Series timers need a channel that exists, too.
pub fn is_there(call: &Call, id: u64) -> Result<ChannelId, Problem> {
    exists(&call.site.tv.channels(), ChannelId(id)).map(|channel| channel.id)
}
