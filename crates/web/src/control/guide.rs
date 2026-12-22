//! The programme guide.

use super::lists::{encoded, in_bouquets, short};
use super::live::by_name;
use super::out::{Format, Out};
use super::{Call, error, hex, number};
use crate::date::Date;
use crate::http::Response;
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use nn_record::LocalTime;
use std::collections::HashMap;
use std::fmt::Write;

fn uint(text: &str) -> u64 {
    let digits = text.trim_start();
    digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())].parse().unwrap_or(0)
}

/// Shows a whole number of seconds since 1970 as a time and as a date.
pub fn time_and_date(at: LocalTime) -> [String; 2] {
    [format!("{:02}:{:02}", at.hour, at.minute), format!("{:02}.{:02}.{:04}", at.day, at.month, at.year)]
}

/// The programmes of a channel. `place` counts from 1 in a bouquet, 0 is a channel alone.
fn channel_guide(call: &Call, out: Out, place: usize, id: ChannelId, most: usize, until: Option<i64>) -> String {
    let (tv, surroundings) = (&call.site.tv, call.site.access.surroundings());
    let channels = tv.channels();
    let guide = channels.guide(id);
    let name = channels.get(id).map_or("", Channel::display_name);
    let about = out.pair("channel_name", out.value(name), true)
        + &out.pair("channel_id", id.to_string(), true)
        + &out.pair("channel_short_id", short(id), true)
        + &out.pair("epg_id", guide.to_string(), true)
        + &out.pair("short_epg_id", short(guide), true)
        + &out.pair("bouquetnr", place.to_string(), false);
    let about = if out.format == Format::Json { out.object("channelData", about, false) } else { about };
    let list = tv.list(guide).into_iter().take(most).take_while(|entry| until.is_none_or(|end| entry.start < end));
    let items = list.map(|entry| {
        let [start, date] = time_and_date(surroundings.local(entry.start));
        let [stop, _] = time_and_date(surroundings.local(entry.end()));
        let mut item = if out.format == Format::Plain { "\n".to_owned() } else { String::new() };
        for (name, value) in [
            ("bouquetnr", place.to_string()),
            ("channel_id", id.to_string()),
            ("epg_id", guide.to_string()),
            ("eventid", entry.id.0.to_string()),
            ("eventid_hex", format!("{:x}", entry.id.0)),
            ("start_sec", entry.start.to_string()),
            ("start_t", start),
            ("date", date),
            ("stop_sec", entry.end().to_string()),
            ("stop_t", stop),
            ("duration_min", (entry.duration / 60).to_string()),
        ] {
            item += &out.pair(name, value, true);
        }
        let details = (!call.get("details").is_empty()).then(|| tv.broadcast(entry.id.0, None)).flatten();
        if let Some(details) = details {
            item += &out.pair("info1", out.value(&details.info1), true);
            item += &out.pair("info2", out.value(&details.info2), true);
        }
        item + &out.pair("description", out.value(&entry.title), false)
    });
    let items = out.items("prog", items);
    let items = if out.format == Format::Json { out.array("progData", items, false) } else { items };
    about + out.next() + &items
}

fn detailed(call: &Call) -> Response {
    let out = call.out(true);
    let most = match call.get("max") {
        "" => usize::MAX,
        most => usize::try_from(number(most)).unwrap_or(usize::MAX),
    };
    let until = Some(call.get("stoptime")).filter(|time| !time.is_empty()).map(|time| uint(time) as i64);
    let channels = call.site.tv.channels();
    let all = call.get("bouquetnr") == "all";
    let place = Some(call.get("bouquetnr")).filter(|place| !place.is_empty() && !all).map(|place| number(place) - 1);
    let place = place.and_then(|place| usize::try_from(place).ok());
    if place.is_some_and(|place| place >= channels.bouquets.len()) {
        return error();
    }
    if !all && place.is_none() {
        let id = match (call.get("channelid"), call.get("channelname")) {
            ("", "") => None,
            ("", name) => by_name(call, name),
            (id, _) => hex(id).map(|(id, _)| ChannelId(id)),
        };
        let id = id.or(call.site.tv.current()).unwrap_or(ChannelId(0));
        return out.result(out.object("epglist", channel_guide(call, out, 0, id, most, until), false));
    }
    let radio = call.site.tv.is_radio();
    let list = channels.bouquets.iter().enumerate().filter(|(at, _)| place.is_none_or(|place| place == *at));
    let list = list.map(|(at, bouquet)| {
        let list = bouquet.list(radio).iter().enumerate();
        let list = list.map(|(at, id)| channel_guide(call, out, at + 1, *id, most, until));
        let list = out.list("channel", list);
        if !all {
            return list;
        }
        let list = if out.format == Format::Json { out.array("channels", list, false) } else { list };
        let number = out.pair("number", (at + 1).to_string(), true);
        let name = out.pair("name", out.value(&encoded(&bouquet.name)), true);
        number + &name + &list
    });
    let list = if all { out.list("bouquet", list) } else { list.collect() };
    out.result(out.array("epglist", list, false))
}

pub fn search_xml(call: &Call) -> Response {
    found(call, Out { format: Format::Xml, bare: true })
}

pub fn search(call: &Call) -> Response {
    found(call, call.out(true))
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
const DAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

/// The month and the day of the week in the language of the box.
fn day_names(call: &Call, at: LocalTime) -> String {
    let day = crate::date::moment(at.year.into(), at.month.into(), at.day.into(), 0);
    let month = MONTHS.get(usize::from(at.month).wrapping_sub(1)).unwrap_or(&MONTHS[0]);
    let day = DAYS[Date::new(day).weekday];
    format!("{} {}", call.site.tv.text(&format!("date.{month}")), call.site.tv.text(&format!("date.{day}")))
}

fn found(call: &Call, out: Out) -> Response {
    if call.params.is_empty() {
        return error();
    }
    let words = if call.get("search").is_empty() { call.first() } else { call.get("search") };
    let info = call.get("epginfo");
    let (everywhere, with_info) = (info != "false", info == "true" || info.is_empty());
    let (tv, surroundings) = (&call.site.tv, call.site.access.surroundings());
    let channels = tv.channels();
    // the guide does not know the transponder of a channel
    let list = channels.all_of(tv.is_radio()).into_iter().map(|channel| (channel.id.without_place(), channel));
    let list: HashMap<u64, &Channel> = list.collect();
    let mut items = Vec::new();
    for entry in tv.search(words, everywhere) {
        let Some(channel) = list.get(&entry.channel.without_place()).filter(|_| entry.end() >= surroundings.now())
        else {
            continue;
        };
        let Some(about) = tv.broadcast(entry.id.0, Some(entry.start)) else { continue };
        let genre = if about.content == 0 { String::new() } else { genre_text(&tv.genre(about.content)) };
        let (at, minutes) = (surroundings.local(entry.start), entry.duration / 60);
        let date = format!("{:04}-{:02}-{:02}", at.year, at.month, at.day);
        let [time, _] = time_and_date(at);
        let name = channel.display_name();
        if out.format == Format::Plain {
            let mut item = format!("{date} {time} {} [{minutes} min]\n{name}\n{}\n", day_names(call, at), about.title);
            let infos = [&about.info1, &about.info2];
            for info in infos.into_iter().filter(|info| with_info && !info.is_empty()) {
                item += &format!("{info}\n");
            }
            item += &format!("fsk:{}\n", about.age);
            if !genre.is_empty() {
                item += &format!("{genre}\n");
            }
            items.push(item + &"-".repeat(58) + "\n");
            continue;
        }
        let mut item =
            out.pair("channelname", out.value(name), true) + &out.pair("epgtitle", out.value(&about.title), true);
        if with_info {
            item += &out.pair("info1", out.value(&about.info1), true);
            item += &out.pair("info2", out.value(&about.info2), true);
        }
        for (name, value) in [
            ("fsk", about.age.to_string()),
            ("genre", genre),
            ("date", date),
            ("time", time),
            ("duration", minutes.to_string()),
            ("channel_id", channel.id.to_string()),
            ("epg_id", channels.guide(channel.id).to_string()),
        ] {
            item += &out.pair(name, value, true);
        }
        items.push(item + &out.pair("eventid", entry.id.0.to_string(), false));
    }
    out.result(out.array("epgsearch", out.items("item", items), false))
}

/// Protected in all forms, as it always was.
fn genre_text(genre: &str) -> String {
    super::out::xml(genre)
}

pub fn epg(call: &Call) -> Response {
    let (tv, plain) = (&call.site.tv, Out::default());
    if call.out(false).format != Format::Plain || !call.get("detaillist").is_empty() {
        return detailed(call);
    }
    let mut out = String::new();
    let channels = tv.channels();
    if call.params.is_empty() || call.first() == "ext" {
        for channel in in_bouquets(&channels, tv.is_radio()) {
            let Some(now) = tv.now_next(channels.guide(channel.id)).current else { continue };
            let times = if call.params.is_empty() { String::new() } else { format!("{} {} ", now.start, now.duration) };
            let _ = writeln!(out, "{} {times}{} {}", channel.id, now.id.0, now.title);
        }
    } else if !call.get("search").is_empty() {
        return search(call);
    } else if !call.get("eventid").is_empty() {
        if let Some(about) = tv.broadcast(uint(call.get("eventid")), None) {
            out = format!("{}\n{}\n{}\n", about.title, about.info1, about.info2);
        }
    } else if !call.get("eventid2fsk").is_empty() {
        // the old program read the id from another parameter only
        let id = if call.get("fskid").is_empty() { call.get("eventid2fsk") } else { call.get("fskid") };
        let start = Some(call.get("starttime")).filter(|start| !start.is_empty()).map(|start| uint(start) as i64);
        match start.and_then(|start| tv.broadcast(uint(id), Some(start))) {
            Some(about) => out = format!("{}\n", about.age),
            None => return plain.error(""),
        }
    } else if !call.get("id").is_empty() {
        let id = hex(call.get("id")).map_or(0, |(id, _)| id);
        for entry in tv.list(ChannelId(id)) {
            let Some(about) = tv.broadcast(entry.id.0, None) else { continue };
            let _ = writeln!(out, "{} {} {}", entry.id.0, entry.start, entry.duration);
            let _ = writeln!(out, "{}\n{}\n{}\n", about.title, about.info1, about.info2);
        }
    } else {
        let id = hex(call.first()).map_or(0, |(id, _)| id);
        for entry in tv.list(ChannelId(id)) {
            let _ = writeln!(out, "{} {} {} {}", entry.id.0, entry.start, entry.duration, entry.title);
        }
    }
    plain.page(out)
}
