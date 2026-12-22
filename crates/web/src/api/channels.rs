//! Channels, bouquets, zapping and streams.

use super::{Answer, Call, Problem, found_file, items, json, parse_hex, parse_uint, problem};
use crate::http::Response;
use crate::tv::{Channels, Mode};
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use serde_json::{Value, json};

pub(crate) fn kind(channel: &Channel) -> &'static str {
    match (channel.id.is_web(), channel.is_radio()) {
        (true, true) => "webradio",
        (true, false) => "webtv",
        (false, true) => "radio",
        (false, false) => "tv",
    }
}

fn channel_json(channels: &Channels, channel: &Channel) -> Value {
    let id = channel.id;
    let is_web = id.is_web();
    // a web channel has none of the numbers of the broadcast
    let number = |number: u16| if is_web { 0 } else { number };
    json!({
        "id": id.to_string(),
        "epg_id": channels.guide(id).to_string(),
        "number": channel.number,
        "name": channel.display_name(),
        "url": channel.url.as_deref().filter(|_| is_web).unwrap_or_default(),
        "service_id": number(id.service_id()),
        "transport_stream_id": number(id.stream_id()),
        "original_network_id": number(id.network_id()),
        "satellite_position": channel.position,
        "freq_id": channel.transponder.map_or(0, |transponder| transponder.freq_id()),
        "kind": kind(channel),
        "scrambled": channel.scrambled,
        "locked": channel.locked,
    })
}

/// The channel with an id as clients write it.
pub fn wanted<'a>(channels: &'a Channels, id: &str) -> Result<&'a Channel, Problem> {
    let bad = || problem(400, "bad-int", "parameter id is not a hexadecimal identifier");
    exists(channels, ChannelId(parse_hex(id).ok_or_else(bad)?))
}

pub fn exists(channels: &Channels, id: ChannelId) -> Result<&Channel, Problem> {
    channels.get(id).ok_or_else(|| problem(404, "no-such-channel", "no channel with that id"))
}

/// Which list of web channels a name or a number means: they take the numbers after the bouquets.
fn web_list(name: &str, count: usize) -> Option<bool> {
    let number = parse_uint(name);
    let is = |word: &str, place: usize| name == word || number == Some((count + place) as u64);
    if is("webtv", 1) { Some(false) } else { is("webradio", 2).then_some(true) }
}

/// The channels of the bouquet the request names; `radio` is the kind, None for both.
pub fn of_bouquet<'a>(call: &Call, channels: &'a Channels, radio: Option<bool>) -> Result<Vec<&'a Channel>, Problem> {
    let name = call.query("bouquet").unwrap_or_default();
    let none = |detail| Err(problem(404, "no-such-bouquet", detail));
    if let Some(web) = web_list(name, channels.bouquets.len()) {
        if radio.is_some_and(|radio| radio != web) {
            return none("no web bouquet of that kind in this mode");
        }
        let list = channels.web(web);
        return if list.is_empty() { none("the box keeps no such list of web channels") } else { Ok(list) };
    }
    let number = parse_uint(name).filter(|number| (1..=0x7fff_ffff).contains(number));
    let number = number.ok_or_else(|| problem(400, "bad-int", "bouquet is a number from 1, webtv or webradio"))?;
    let Some(bouquet) = channels.bouquets.get(number as usize - 1) else {
        return none("no bouquet at that position");
    };
    let tv = bouquet.tv.iter().filter(|_| radio != Some(true));
    let radio = bouquet.radio.iter().filter(|_| radio != Some(false));
    Ok(tv.chain(radio).filter_map(|id| channels.get(*id)).collect())
}

/// A page of a list: `limit` channels after the one the cursor names, and the cursor for the next page.
pub fn page<'a>(
    call: &Call,
    list: &[&'a Channel],
    limit: usize,
) -> Result<(Vec<&'a Channel>, Option<String>), Problem> {
    let start = match call.query("cursor") {
        None => 0,
        Some(cursor) => {
            let found = parse_hex(cursor).and_then(|id| list.iter().position(|channel| channel.id.0 == id));
            found.ok_or_else(|| problem(400, "no-such-channel", "the cursor names no channel of this list"))? + 1
        }
    };
    let page: Vec<_> = list.iter().skip(start).take(limit).copied().collect();
    let next = page.last().filter(|_| start + page.len() < list.len()).map(|channel| channel.id.to_string());
    Ok((page, next))
}

/// `limit` of the query, from 1 to `most`.
pub fn limit(call: &Call, default: usize, most: u64) -> Result<usize, Problem> {
    let Some(limit) = call.query("limit") else { return Ok(default) };
    let limit = parse_uint(limit).filter(|limit| (1..=most).contains(limit));
    limit
        .map(|limit| limit as usize)
        .ok_or_else(|| problem(400, "bad-int", format!("limit is a number from 1 to {most}")))
}

pub fn list(call: &Call) -> Answer {
    let radio = match call.query("mode") {
        None | Some("tv") => false,
        Some("radio") => true,
        _ => return Err(problem(400, "not-a-listed-value", "mode is tv or radio")),
    };
    let limit = limit(call, 100, 500)?;
    let channels = call.site.tv.channels();
    let list = match call.query("bouquet") {
        None => channels.all_of(radio),
        Some(name) => {
            let mut list = of_bouquet(call, &channels, Some(radio))?;
            // Those with a guide go first, but not in pages: the guide changes, and the pages of one list neither
            // skip nor repeat a channel.
            let paged = call.query("limit").is_some() || call.query("cursor").is_some();
            if !paged && web_list(name, channels.bouquets.len()).is_some() {
                let guide = |channel: &Channel| call.site.tv.now_next(channels.guide(channel.id));
                list.sort_by_cached_key(|channel| guide(channel).current.is_none());
            }
            list
        }
    };
    let (page, next) = page(call, &list, limit)?;
    let mut answer = items(page.into_iter().map(|channel| channel_json(&channels, channel)));
    if let Some(next) = next {
        answer["next_cursor"] = next.into();
    }
    Ok(json(200, &answer))
}

pub fn current(call: &Call) -> Answer {
    let tv = &call.site.tv;
    let channels = tv.channels();
    let off = matches!(tv.mode(), Mode::Standby | Mode::Playback);
    let channel = tv.current().filter(|_| !off).and_then(|id| channels.get(id));
    let channel = channel.ok_or_else(|| problem(404, "no-running-channel", "no channel is running"))?;
    let streams = tv.streams();
    let mut answer = channel_json(&channels, channel);
    answer["video"] = json!({"codec": streams.video, "pid": streams.video_pid});
    let sound = |sound: &crate::tv::Sound| {
        let mut one = json!({"pid": sound.pid, "codec": sound.codec, "description": sound.description,
            "selected": sound.selected});
        if sound.describes {
            one["audio_description"] = true.into();
        }
        one
    };
    answer["audio"] = streams.audio.iter().map(sound).collect();
    answer["streams_known"] = streams.known.into();
    if let Some(apps) = streams.apps {
        let app = |app: crate::tv::App| {
            json!({"app_id": app.app, "org_id": app.organisation, "name": app.name, "url": app.url,
                "autostart": app.autostart})
        };
        answer["hbbtv"] = apps.into_iter().map(app).collect();
    }
    Ok(json(200, &answer))
}

pub fn one(call: &Call) -> Answer {
    let channels = call.site.tv.channels();
    Ok(json(200, &channel_json(&channels, wanted(&channels, call.arg())?)))
}

pub fn logo(call: &Call) -> Answer {
    let id = wanted(&call.site.tv.channels(), call.arg())?.id;
    let file = call.site.tv.logo(id);
    let answer = file.and_then(|file| {
        let kind = match file.extension().unwrap_or_default().to_ascii_lowercase().to_str() {
            Some("svg") => "image/svg+xml",
            Some("png") => "image/png",
            Some("jpg" | "jpeg") => "image/jpeg",
            Some("gif") => "image/gif",
            _ => "application/octet-stream",
        };
        found_file(&file, kind)
    });
    answer.ok_or_else(|| problem(404, "no-such-logo", "this channel has no logo"))
}

pub fn bouquets(call: &Call) -> Answer {
    let bad = || problem(400, "bad-int", "parameter holds is not a hexadecimal identifier");
    let holds = call.query("holds").map(|id| parse_hex(id).ok_or_else(bad)).transpose()?;
    // 0 is no channel and leaves nothing out
    let holds = holds.filter(|id| *id != 0).map(ChannelId);
    let channels = call.site.tv.channels();
    let count = channels.bouquets.len();
    let own = channels.bouquets.iter().enumerate().filter(|(_, b)| holds.is_none_or(|id| b.holds(id)));
    let own = own.map(|(at, bouquet)| {
        json!({"id": at + 1, "kind": "dvb", "name": bouquet.name, "hidden": bouquet.hidden,
            "locked": bouquet.locked, "user_bouquet": bouquet.user, "tv_count": bouquet.tv.len(),
            "radio_count": bouquet.radio.len()})
    });
    let web = [("webtv", "bouquetname.webtv", false), ("webradio", "bouquetname.webradio", true)];
    let web = web.into_iter().enumerate().filter_map(|(at, (kind, name, radio))| {
        let list = channels.web(radio);
        let is_wanted = holds.is_none_or(|id| list.iter().any(|channel| channel.id == id));
        let (tv, radio) = if radio { (0, list.len()) } else { (list.len(), 0) };
        (!list.is_empty() && is_wanted).then(|| {
            json!({"id": count + 1 + at, "kind": kind, "name": call.site.tv.text(name), "hidden": false,
                "locked": false, "user_bouquet": false, "tv_count": tv, "radio_count": radio})
        })
    });
    Ok(json(200, &items(own.chain(web))))
}

pub fn zap(call: &Call) -> Answer {
    let body = call.body(&["channel_id", "wake", "stop_playback"], &["channel_id"])?;
    let id = ChannelId(body.hex("channel_id")?);
    let (wake, stop_playback) = (body.flag("wake", false)?, body.flag("stop_playback", false)?);
    let tv = &call.site.tv;
    exists(&tv.channels(), id)?;
    // a recording is not given up for a zap
    if !tv.can_zap(id) {
        let detail = "a recording runs and no tuner is free for this channel";
        return Err(problem(409, "recording-running", detail));
    }
    match tv.mode() {
        Mode::Playback if !stop_playback => {
            let detail = "a file or a plugin plays; send stop_playback to end it";
            return Err(problem(409, "playback-running", detail));
        }
        Mode::Standby if !wake => {
            return Err(problem(409, "box-in-standby", "the box is in standby; send wake to wake it"));
        }
        _ => {}
    }
    match tv.zap(id) {
        true => Ok(Response::new(202)),
        false => Err(problem(503, "busy", "the box did not take the zap")),
    }
}

/// The name of the box as the client knows it, without the port.
pub fn host<'a>(call: &'a Call) -> Option<&'a str> {
    let host = call.request.headers.get("Host");
    let end = if host.starts_with('[') { host.find(']').map(|at| at + 1) } else { host.find(':') };
    (!host.is_empty()).then_some(&host[..end.unwrap_or(host.len())])
}

pub fn stream(call: &Call) -> Answer {
    let channels = call.site.tv.channels();
    let channel = wanted(&channels, call.arg())?;
    let host = host(call).ok_or_else(|| problem(400, "no-authority", "the request names no host"))?;
    let port = call.site.tv.stream_port();
    // a web channel plays from its own source, the box streams only what it receives
    let own = channel.url.as_ref().filter(|url| channel.id.is_web() && !url.is_empty());
    if own.is_none() && port == 0 {
        return Err(problem(501, "not-possible", "this box streams no channels"));
    }
    let url = own.cloned().unwrap_or_else(|| format!("http://{host}:{port}/id={}", channel.id));
    Ok(json(200, &json!({"url": url, "name": channel.display_name(), "port": port})))
}
