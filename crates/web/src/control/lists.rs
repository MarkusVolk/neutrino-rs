//! Channels and bouquets.

use super::out::{Format, Out};
use super::{Call, did, error, hex, number, ok, text};
use crate::api::found_file;
use crate::http::{Response, Url, plain};
use crate::tv::{Bouquet, Channels, Edit, Mode};
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use nn_epg::Entry;
use std::collections::HashSet;
use std::fs;

/// Without what tells the transponder, as old programs know them.
pub fn short(id: ChannelId) -> String {
    format!("{:x}", id.without_place())
}

pub fn file(call: &Call) -> Response {
    let name = call.name.strip_prefix("get").and_then(|name| name.strip_suffix("xml")).unwrap_or_default();
    let file = found_file(&call.site.tv.channel_dir().join(format!("{name}.xml")), "text/xml");
    file.unwrap_or_else(|| plain(404, "text/html"))
}

/// Those of all bouquets, one after the other.
pub fn in_bouquets(channels: &Channels, radio: bool) -> impl Iterator<Item = &Channel> {
    let ids = channels.bouquets.iter().flat_map(move |bouquet| bouquet.list(radio));
    ids.filter_map(|id| channels.get(*id))
}

pub fn channels(call: &Call) -> Response {
    let tv = &call.site.tv;
    let channels = tv.channels();
    let transponder = |id: ChannelId| id.0 >> 16;
    let wanted = (call.name != "channellist").then(|| transponder(tv.current().unwrap_or(ChannelId(0))));
    let mut listed = HashSet::new();
    let mut out = String::new();
    for channel in in_bouquets(&channels, tv.is_radio()) {
        if wanted.is_none_or(|wanted| transponder(channel.id) == wanted) && listed.insert(channel.id) {
            out += &format!("{} {}\n", channel.id, channel.display_name());
        }
    }
    plain(200, "text/plain; charset=UTF-8").body(out)
}

/// The file of the logo as a text.
fn logo_file(call: &Call, id: ChannelId) -> String {
    call.site.tv.logo(id).map_or(String::new(), |file| file.to_string_lossy().into_owned())
}

pub fn logo(call: &Call) -> Response {
    text(hex(call.first()).map_or(String::new(), |(id, _)| logo_file(call, ChannelId(id))))
}

pub fn logos(call: &Call) -> Response {
    let out = call.out(false);
    let with_files = call.has_word("files") && call.get("files") != "false";
    let channels = call.site.tv.channels();
    let list = in_bouquets(&channels, call.site.tv.is_radio()).map(|channel| {
        let (id, name) = (channel.id, channel.display_name());
        let used = if with_files { logo_file(call, id) } else { String::new() };
        // where a link leads to
        let real = fs::canonicalize(&used).map_or(String::new(), |real| real.to_string_lossy().into_owned());
        let real = if real == used { String::new() } else { real };
        if out.format == Format::Plain {
            let files = [&used, &real].into_iter().filter(|file| !file.is_empty()).map(|file| format!(";{file}"));
            return format!("{id};{name};{}{}\n", short(id), files.collect::<String>());
        }
        let ids = out.pair("id", id.to_string(), true) + &out.pair("short_id", short(id), false);
        let mut item = out.pair("name", out.value(name), true) + &out.object("id", ids, with_files);
        if with_files {
            item += &out.object("logo", out.pair("used", used, true) + &out.pair("real", real, false), false);
        }
        item
    });
    out.result(out.array("logolist", out.items("channel", list), false))
}

/// The programme that runs and the one after it.
fn events(call: &Call, out: Out, id: ChannelId) -> String {
    let channels = call.site.tv.channels();
    let is_current = call.site.tv.current() == Some(id);
    let mut item = out.pair("isActiveChannel", if is_current { "true" } else { "false" }, false);
    let events = call.site.tv.now_next(channels.guide(id));
    let Some(current) = events.current else { return item };
    let surroundings = call.site.access.surroundings();
    let texts = |event: &Entry| {
        let about = (call.get("epginfo") != "false").then(|| call.site.tv.broadcast(event.id.0, None)).flatten();
        let about = about.map_or(String::new(), |about| {
            out.pair("info1", out.value(&about.info1), true) + &out.pair("info2", out.value(&about.info2), true)
        });
        let start = surroundings.local(event.start);
        out.pair("eventid", event.id.0.to_string(), true)
            + &out.pair("description", out.value(&event.title), true)
            + &about
            + &out.pair("startTime", format!("{:02}:{:02}", start.hour, start.minute), true)
    };
    let (since, duration) = (surroundings.now() - current.start, i64::from(current.duration));
    let percentage = if duration > 0 { 100 * since / duration } else { 100 };
    let first = texts(&current)
        + &out.pair("timeTotal", (duration / 60).to_string(), true)
        + &out.pair("timeElapsed", (since / 60).to_string(), true)
        + &out.pair("percentage", percentage.to_string(), false);
    item += &(out.next().to_owned() + &out.object("firstEPG", first, false));
    if let Some(next) = events.next {
        let second = texts(&next) + &out.pair("timeTotal", (next.duration / 60).to_string(), false);
        item += &(out.next().to_owned() + &out.object("secondEPG", second, false));
    }
    item
}

/// `place` is the bouquet from 0 and the number in all of them.
fn channel_item(call: &Call, out: Out, channels: &Channels, id: ChannelId, place: Option<(usize, usize)>) -> String {
    let name = channels.get(id).map_or("", Channel::display_name);
    let (guide, with_events) = (channels.guide(id), !call.get("epg").is_empty());
    if out.format == Format::Plain {
        let number = place.map_or(u32::MAX, |(_, number)| number as u32);
        let current = with_events.then(|| call.site.tv.now_next(guide).current).flatten();
        let title = current.map_or(String::new(), |current| format!(" ({})", current.title));
        return format!("{number} {id} {name}{title}\n");
    }
    let mut item = place.map_or(String::new(), |(_, number)| out.pair("number", number.to_string(), true));
    for (name, value) in [
        ("id", id.to_string()),
        ("short_id", short(id)),
        ("epg_id", guide.to_string()),
        ("short_epg_id", short(guide)),
        ("name", out.value(name)),
    ] {
        item += &out.pair(name, value, true);
    }
    item += &out.pair("logo", out.value(&logo_file(call, id)), false);
    if let Some((bouquet, _)) = place {
        item += &(out.next().to_owned() + &out.pair("bouquetnr", bouquet.to_string(), false));
    }
    if with_events {
        item += &(out.next().to_owned() + &events(call, out, id));
    }
    out.item("channel", item, false)
}

/// TV and radio, as `mode` asks for them; else as the box is.
fn wanted_modes(call: &Call) -> (bool, bool) {
    match call.get("mode").to_ascii_lowercase().as_str() {
        "tv" => (true, false),
        "radio" => (false, true),
        "all" => (true, true),
        _ => (!call.site.tv.is_radio(), call.site.tv.is_radio()),
    }
}

pub fn bouquet(call: &Call) -> Response {
    let out = call.out(true);
    if call.params.is_empty() {
        return out.error("no parameter");
    }
    let tv = &call.site.tv;
    let channels = tv.channels();
    if call.first() == "actual" {
        let current = tv.current().unwrap_or(ChannelId(0));
        let place = channels.bouquets.iter().position(|bouquet| bouquet.holds(current));
        return out.page(place.map_or(0, |place| place + 1).to_string());
    }
    let count = channels.bouquets.len();
    let places = match call.get("bouquet") {
        "" => 0..count,
        // one beyond the last is the last
        wanted => {
            let place = (number(wanted).max(1) as usize - 1).min(count.saturating_sub(1));
            place..(place + 1).min(count)
        }
    };
    let (with_tv, with_radio) = wanted_modes(call);
    let mut items = Vec::new();
    for radio in [true, false].into_iter().filter(|radio| if *radio { with_radio } else { with_tv }) {
        let mut number = 1;
        for (place, bouquet) in channels.bouquets.iter().enumerate() {
            let list = bouquet.list(radio);
            if places.contains(&place) {
                let list = list.iter().enumerate();
                items.extend(list.map(|(at, &id)| channel_item(call, out, &channels, id, Some((place, number + at)))));
            }
            number += list.len();
        }
    }
    let between = if out.format == Format::Json { ",\n" } else { "" };
    out.result(out.array("channels", items.join(between), false))
}

pub fn channel(call: &Call) -> Response {
    let out = call.out(false);
    let id = match call.get("id") {
        "" => call.site.tv.current().map_or(0, |id| id.0),
        id => hex(id).map_or(0, |(id, _)| id),
    };
    if id == 0 {
        return out.error("");
    }
    let channels = call.site.tv.channels();
    // a transponder may have moved since the client learned the id
    let wanted = ChannelId(id).without_place();
    match channels.get(ChannelId(id)).or_else(|| channels.all.values().find(|c| c.id.without_place() == wanted)) {
        Some(channel) => out.result(out.array("channel", channel_item(call, out, &channels, channel.id, None), false)),
        None => out.error(&format!("{} seems wrong", call.get("id"))),
    }
}

/// As the old web interface has it: not that of an address, but entities.
pub fn encoded(text: &str) -> String {
    let letter = |b: u8| if b.is_ascii_alphanumeric() { char::from(b).to_string() } else { format!("&#{b};") };
    text.bytes().map(letter).collect()
}

pub fn bouquets(call: &Call) -> Response {
    let out = call.out(false);
    let (with_tv, with_radio) = wanted_modes(call);
    let (hidden, favourites) = (call.get("showhidden") != "false", call.get("fav") == "true");
    let channels = call.site.tv.channels();
    let is_listed = |bouquet: &Bouquet| {
        let has = with_tv && !bouquet.tv.is_empty() || with_radio && !bouquet.radio.is_empty();
        has && (hidden || !bouquet.hidden) && (!favourites || bouquet.user)
    };
    let list = channels.bouquets.iter().enumerate().filter(|(_, bouquet)| is_listed(bouquet));
    let list = list.map(|(place, bouquet)| {
        let name = if call.get("encode") == "true" { encoded(&bouquet.name) } else { bouquet.name.clone() };
        match out.format {
            Format::Plain => format!("{} {name}\n", place + 1),
            _ => out.pair("number", (place + 1).to_string(), true) + &out.pair("name", out.value(&name), false),
        }
    });
    out.result(out.array("bouquets", out.list("bouquet", list), false))
}

pub fn channel_id(call: &Call) -> Response {
    let id = call.site.tv.current().unwrap_or(ChannelId(0));
    if call.name == "getonidsid" {
        return text(short(id) + "\n");
    }
    let out = call.out(false);
    let ids = out.pair("id", id.to_string(), true) + &out.pair("short_id", short(id), false);
    out.result(out.object("id", ids, false))
}

pub fn epg_id(call: &Call) -> Response {
    let id = call.site.tv.current().unwrap_or(ChannelId(0));
    let (id, out) = (call.site.tv.channels().guide(id), call.out(false));
    let ids = out.pair("epg_id", id.to_string(), true) + &out.pair("short_epg_id", short(id), false);
    out.result(out.object("epg_id", ids, false))
}

pub fn channel_info(call: &Call) -> Response {
    let out = call.out(true);
    let id = call.site.tv.current().unwrap_or(ChannelId(0));
    let channels = call.site.tv.channels();
    let events = call.site.tv.now_next(channels.guide(id));
    let title = |entry: &Option<Entry>| entry.as_ref().map_or(String::new(), |entry| out.value(&entry.title));
    let duration = events.current.as_ref().map_or("0/0".into(), |current| {
        let since = (call.site.access.surroundings().now() - current.start).abs();
        format!("{}/{}", (since + 30) / 60, current.duration / 60)
    });
    out.result(
        out.pair("name", out.value(channels.get(id).map_or("", Channel::display_name)), true)
            + &out.pair("epg_now", title(&events.current), true)
            + &out.pair("duration", duration, true)
            + &out.pair("epg_next", title(&events.next), false),
    )
}

/// The place of the bouquet a change is for, None if there is no such one.
fn selected(call: &Call) -> Option<usize> {
    let place = usize::try_from(number(call.get("selected")) - 1).ok();
    place.filter(|place| *place < call.site.tv.channels().bouquets.len())
}

/// Without a bouquet that is an error, with one that is not there it is not.
fn edit(call: &Call, change: impl FnOnce(usize) -> Option<Edit>) -> Response {
    if call.get("selected").is_empty() {
        return error();
    }
    if let Some(edit) = selected(call).and_then(change) {
        return did(call.site.tv.edit_bouquets(edit));
    }
    ok()
}

pub fn set(call: &Call) -> Response {
    edit(call, |place| match call.get("action") {
        "hide" => Some(Edit::Hide(place, true)),
        "show" => Some(Edit::Hide(place, false)),
        "lock" => Some(Edit::Lock(place, true)),
        "unlock" => Some(Edit::Lock(place, false)),
        _ => None,
    })
}

pub fn save(call: &Call) -> Response {
    did(call.site.tv.save_bouquets())
}

pub fn shift(call: &Call) -> Response {
    let is_up = match call.get("action") {
        "up" => true,
        "down" => false,
        _ => return error(),
    };
    let last = call.site.tv.channels().bouquets.len().saturating_sub(1);
    edit(call, |place| {
        let to = if is_up { place.checked_sub(1) } else { Some(place + 1).filter(|to| *to <= last) };
        to.map(|to| Edit::Move(place, to))
    })
}

pub fn delete(call: &Call) -> Response {
    edit(call, |place| Some(Edit::Delete(place)))
}

fn is_name_free(call: &Call, name: &str) -> bool {
    !call.site.tv.channels().bouquets.iter().any(|bouquet| bouquet.name == name)
}

pub fn add(call: &Call) -> Response {
    let name = call.get("name");
    if name.is_empty() {
        return text("");
    }
    if !is_name_free(call, name) {
        return error();
    }
    did(call.site.tv.edit_bouquets(Edit::Add(name.into())))
}

pub fn rename(call: &Call) -> Response {
    let name = call.get("nameto");
    if name.is_empty() || !is_name_free(call, name) {
        return error();
    }
    edit(call, |place| Some(Edit::Rename(place, name.into())))
}

pub fn change(call: &Call) -> Response {
    let mut ids = Vec::new();
    let mut rest = call.get("bchannels");
    while let Some((id, more)) = hex(rest) {
        ids.push(ChannelId(id));
        let mut more = more.chars();
        more.next();
        rest = more.as_str();
    }
    let answer = edit(call, |place| Some(Edit::Channels(place, ids)));
    match call.get("redirect") {
        "" => answer,
        // a page of this server
        page => call.site.page(&Url::new(page), &call.request.headers),
    }
}

impl Bouquet {
    pub fn list(&self, radio: bool) -> &[ChannelId] {
        if radio { &self.radio } else { &self.tv }
    }
}

impl dyn crate::tv::Tv {
    /// The box shows its radio channels.
    pub fn is_radio(&self) -> bool {
        match self.mode() {
            Mode::Radio | Mode::WebRadio => true,
            Mode::Tv | Mode::WebTv => false,
            // else the channel tells it
            _ => self.current().and_then(|id| self.channels().get(id).map(Channel::is_radio)).unwrap_or(false),
        }
    }
}
