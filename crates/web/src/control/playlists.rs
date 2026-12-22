//! Lists for players and for other boxes.

use super::lists::short;
use super::out::{Format, Out};
use super::{Call, error, hex, ok, text};
use crate::date::Date;
use crate::http::{Response, plain};
use crate::tv::{Bouquet, Channels, WebLists};
use nn_dvb::ChannelId;
use nn_dvb::lists::Channel;
use std::collections::HashSet;

const MOST_PROGRAMMES: usize = 50;

/// The name of the box as the client knows it, with its port.
fn host<'a>(call: &'a Call) -> &'a str {
    let host = call.get("host");
    if host.is_empty() { call.request.headers.get("Host") } else { host }
}

/// Where the box streams its channels.
fn base(call: &Call) -> String {
    let host = host(call);
    // the colons of an address in brackets belong to it
    let from = host.rfind(']').unwrap_or(0);
    let host = host[from..].rfind(':').map_or(host, |at| &host[..from + at]);
    format!("http://{host}:{}/id=", call.site.tv.stream_port())
}

/// A web channel plays from its own source.
fn stream(base: &str, channel: &Channel) -> String {
    let own = channel.url.as_ref().filter(|url| channel.id.is_web() && !url.is_empty());
    own.cloned().unwrap_or_else(|| format!("{base}{}", channel.id))
}

/// Which channels a list has.
struct Choice {
    tv: bool,
    radio: bool,
    /// For another box that plays the DVB channels of this one.
    dvb: bool,
    /// One of the favourites holds a DVB channel.
    favourites: bool,
}

impl Choice {
    fn new(call: &Call, channels: &Channels) -> Self {
        let mode = call.get("mode");
        let dvb = call.get("dvb") == "1";
        let favourite = |b: &&Bouquet| !b.hidden && !b.web && b.user;
        let favourites = channels.bouquets.iter().filter(favourite);
        let favourites = favourites.flat_map(|b| b.tv.iter().chain(&b.radio)).any(|id| !id.is_web());
        Self { tv: mode != "radio", radio: mode != "tv", dvb, favourites }
    }

    fn has(&self, bouquet: &Bouquet) -> bool {
        let is_wanted =
            if self.dvb { !bouquet.web && (bouquet.user || !self.favourites) } else { bouquet.user || bouquet.web };
        is_wanted && !bouquet.hidden
    }

    /// The channels of a bouquet and whether they are of the radio.
    fn channels<'a>(&'a self, all: &'a Channels, bouquet: &'a Bouquet) -> impl Iterator<Item = (&'a Channel, bool)> {
        let modes = [false, true].into_iter().filter(|radio| if *radio { self.radio } else { self.tv });
        let ids = modes.flat_map(|radio| bouquet.list(radio).iter().map(move |id| (*id, radio)));
        let ids = ids.filter(|(id, _)| !self.dvb || !id.is_web());
        ids.filter_map(|(id, radio)| Some((all.get(id)?, radio)))
    }
}

/// The guide for other programs, times in UTC.
pub fn xmltv(call: &Call) -> Response {
    let (tv, channels) = (&call.site.tv, call.site.tv.channels());
    let choice = Choice::new(call, &channels);
    // without dvb it is the guide of the favourites only
    let bouquets = channels.bouquets.iter().filter(|b| choice.has(b) && (choice.dvb || b.user));
    let mut listed = HashSet::new();
    let mut out = String::new();
    let (xml, shape) = (super::out::xml, Out { format: Format::Xml, bare: false });
    let time = |at| {
        let Date { year, month, day, hour, minute, second, .. } = Date::new(at);
        format!("{year:04}{month:02}{day:02}{hour:02}{minute:02}{second:02} +0000")
    };
    for (channel, _) in bouquets.flat_map(|bouquet| choice.channels(&channels, bouquet)) {
        let id = channel.id.without_place();
        if !listed.insert(id) {
            continue;
        }
        let name = shape.pair("display-name", xml(channel.display_name()), true);
        out += &shape.object(&format!("channel id=\"{id:x}\""), name, false);
        for entry in tv.list(ChannelId(id)).into_iter().take(MOST_PROGRAMMES) {
            let (start, stop) = (time(entry.start), time(entry.end()));
            let tag = format!("programme channel=\"{id:x}\" start=\"{start}\" stop=\"{stop}\" ");
            let texts = shape.pair("title lang=\"de\"", xml(&entry.title), false)
                + &shape.pair("desc lang=\"de\"", xml(&entry.text), true);
            out += &shape.item(&tag, texts, false);
        }
    }
    let out = shape.object("tv generator-info-name=\"Neutrino XMLTV Generator v1.0\"", out, false);
    shape.result(format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE tv SYSTEM \"xmltv.dtd\">\n{out}"))
}

pub fn m3u(call: &Call) -> Response {
    let (tv, channels) = (&call.site.tv, call.site.tv.channels());
    let choice = Choice::new(call, &channels);
    let (own, base, box_name) = (host(call), base(call), call.site.access.surroundings().host_name());
    let mode = match call.get("mode") {
        mode @ ("tv" | "radio") => format!("?mode={mode}{}", if choice.dvb { "&dvb=1" } else { "" }),
        _ => if choice.dvb { "?dvb=1" } else { "" }.into(),
    };
    let mut out = format!("#EXTM3U tvg-url=\"http://{own}/control/xmltv.xml{mode}\"\n");
    for bouquet in channels.bouquets.iter().filter(|bouquet| choice.has(bouquet)) {
        for (channel, radio) in choice.channels(&channels, bouquet) {
            let (id, name) = (channel.id, channel.display_name());
            // the files are not below the pages, the interface sends them
            let logo = tv.logo(id).map_or(String::new(), |_| format!("http://{own}/api/v1/channels/{id}/logo"));
            out += &format!(
                "#EXTINF:-1 tvg-id=\"{}\" tvg-name=\"{}\" tvg-logo=\"{logo}\" radio=\"{}\" \
                 group-prefix=\"{box_name}\" group-title=\"{}\",{name}\n{}\n",
                short(id),
                name.replace(',', "."),
                if radio { "true" } else { "" },
                bouquet.name,
                stream(&base, channel)
            );
        }
    }
    text(out + "\n")
}

/// A list that is not given stays.
pub fn web_lists(call: &Call) -> Response {
    let list = |name: &str| {
        let lines = call.params.has(name).then(|| call.get(name).split('\n'));
        lines.map(|lines| {
            let lines = lines.map(|line| line.chars().filter(|c| !c.is_ascii_control()).collect::<String>());
            lines.filter(|line| !line.is_empty()).collect()
        })
    };
    let lists = WebLists { web_tv: list("webtv"), web_radio: list("webradio"), xmltv: list("xmltv") };
    let has_any = lists != WebLists::default();
    if has_any && call.site.tv.set_web_lists(lists) { ok() } else { error() }
}

/// The old program led to a file it did not hand out; this is what would have been in it.
fn playlist(content: String) -> Response {
    plain(200, "audio/x-mpegURL").body(format!("#EXTM3U\n{content}"))
}

pub fn all(call: &Call) -> Response {
    if call.get("vlc_link").is_empty() {
        return error();
    }
    let channels = call.site.tv.channels();
    let (base, radio) = (base(call), call.site.tv.is_radio());
    let bouquets = channels.bouquets.iter().filter(|b| !b.hidden && (b.user || b.web));
    let list = bouquets.flat_map(|bouquet| bouquet.list(radio)).filter_map(|id| channels.get(*id));
    playlist(list.map(|c| format!("#EXTINF:-1,{}\n{}\n", c.display_name(), stream(&base, c))).collect())
}

pub fn one(call: &Call) -> Response {
    if call.get("id").is_empty() {
        return error();
    }
    let channels = call.site.tv.channels();
    let id = ChannelId(hex(call.get("id")).map_or(0, |(id, _)| id));
    match channels.get(id) {
        Some(channel) => playlist(format!("#EXTINF:-1,{}\n{}", channel.display_name(), stream(&base(call), channel))),
        None => plain(404, "text/html"),
    }
}

pub fn address(call: &Call) -> Response {
    let id = match call.get("id") {
        "" => call.site.tv.current(),
        id => hex(id).map(|(id, _)| ChannelId(id)),
    };
    let channels = call.site.tv.channels();
    id.and_then(|id| channels.get(id)).map_or_else(error, |channel| text(stream(&base(call), channel)))
}
