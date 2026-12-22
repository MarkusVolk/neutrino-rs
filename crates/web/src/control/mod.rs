//! `/control`, the interface of the old boxes. A failure is a 200 with `error`. Contract: docs/contracts/web.md,
//! section 4.

mod files;
mod guide;
mod lists;
mod live;
mod out;
mod playlists;
#[cfg(test)]
mod tests;
mod timers;

use crate::access::{Level, is_unknown_page};
use crate::http::{Params, Request, Response, Url, plain};
use crate::site::Site;
use Need::{Bare, Read, System, Write};
pub(crate) use live::MODE_TIME;
use out::{Format, Out};

pub struct Call<'a> {
    pub site: &'a Site,
    pub request: &'a Request,
    pub params: &'a Params,
    pub level: Level,
    /// The name of the call.
    pub name: &'a str,
}

/// The level a call needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Read,
    Write,
    System,
    /// It only reads while no parameter says more than the form of the answer.
    Bare,
}

type Function = fn(&Call) -> Response;

const CALLS: &[(&str, Need, Function)] = &[
    ("getservicesxml", Read, lists::file),
    ("getbouquetsxml", Read, lists::file),
    ("getubouquetsxml", Read, lists::file),
    ("channellist", Read, lists::channels),
    ("logolist", Read, lists::logos),
    ("getbouquet", Read, lists::bouquet),
    ("getchannel", Read, lists::channel),
    ("getbouquets", Read, lists::bouquets),
    ("getmode", Read, live::mode),
    ("setmode", Bare, live::set_mode),
    ("epgsearchxml", Read, guide::search_xml),
    ("epgsearch", Read, guide::search),
    ("epg", Read, guide::epg),
    ("zapto", Bare, live::zap),
    ("signal", Read, live::signal),
    ("getonidsid", Read, lists::channel_id),
    ("getchannelid", Read, lists::channel_id),
    ("getchannelinfo", Read, lists::channel_info),
    ("getepgid", Read, lists::epg_id),
    ("currenttpchannels", Read, lists::channels),
    ("standby", Bare, live::standby),
    ("shutdown", System, live::power),
    ("reboot", System, live::power),
    ("restart", System, live::power),
    ("getdate", Read, live::date),
    ("gettime", Read, live::time),
    ("info", Read, live::info),
    ("boxinfo", Read, live::box_info),
    ("osinfo", Read, live::os_info),
    ("version", Read, live::version),
    ("reloadsetup", System, live::reload),
    ("reloadplugins", System, live::reload),
    ("reloadchannels", System, live::reload),
    ("screenshot", Read, live::screenshot),
    ("volume", Bare, live::volume),
    ("lcd", Bare, nothing),
    ("system", System, system),
    ("message", Write, live::message),
    ("rc", Write, live::remote_control),
    ("rcem", Write, live::key),
    ("startplugin", System, live::plugin),
    ("wol", System, live::wake),
    ("aspectratio", Bare, live::format),
    ("videoformat", Bare, live::set_format),
    ("videooutput", Bare, nothing),
    ("vcroutput", Bare, nothing),
    ("avinputmode", Bare, nothing),
    ("audio", Bare, live::sound),
    ("crypt", Bare, live::crypt),
    ("timer", Bare, timers::timer),
    ("sendalltimers", Write, timers::send),
    ("setbouquet", Write, lists::set),
    ("savebouquet", Write, lists::save),
    ("movebouquet", Write, lists::shift),
    ("deletebouquet", Write, lists::delete),
    ("addbouquet", Write, lists::add),
    ("renamebouquet", Write, lists::rename),
    ("changebouquet", Write, lists::change),
    ("updatebouquet", Write, nothing),
    ("xmltv.data", Read, playlists::xmltv),
    ("xmltv.xml", Read, playlists::xmltv),
    ("xmltv.m3u", Read, playlists::m3u),
    ("xmltvlist", System, playlists::web_lists),
    ("build_live_url", Read, playlists::all),
    ("build_playlist", Read, playlists::one),
    ("streamurl", Read, playlists::address),
    ("netmount", System, files::shares),
    ("get_logo", Read, lists::logo),
    ("statfs", Read, files::space),
    ("getdir", Read, files::dirs),
    ("getmovies", Read, files::movies),
];

pub(crate) fn handles(path: &str) -> bool {
    path.strip_prefix("/control/").or(path.strip_prefix("/cgi-bin/")).is_some_and(|name| !name.contains('/'))
}

fn is_position(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_digit())
}

fn only_format(params: &Params) -> bool {
    params.iter().all(|(name, value)| match is_position(name) {
        true => ["format", "json", "xml"].contains(&value),
        false => name == "format",
    })
}

pub(crate) fn answer(site: &Site, request: &Request, url: &Url, params: &Params) -> Response {
    let refuse = |status| plain(status, "text/html");
    let name = url.file.to_ascii_lowercase();
    let Some(&(name, need, function)) = CALLS.iter().find(|call| call.0 == name) else { return refuse(501) };
    let need = match need {
        Bare if only_format(params) => Level::Read,
        Read => Level::Read,
        Bare | Write => Level::Write,
        System => Level::System,
    };
    // a GET is enough here, so a link or a picture on any page; the pages of the box say that they ask
    let headers = &request.headers;
    if site.access.is_foreign_page(headers) || need > Level::Read && is_unknown_page(headers) {
        return refuse(403);
    }
    let level = site.access.control_level(request);
    if level < need {
        // old clients sign in with Basic then
        return match headers.get("Authorization") {
            "" => refuse(401).with("WWW-Authenticate", format!("Basic realm=\"{REALM}\"")),
            _ => refuse(403),
        };
    }
    if request.is_head() {
        return text("");
    }
    function(&Call { site, request, params, level, name })
}

const REALM: &str = "yhttpd";

/// An answer that has one form only.
fn text(text: impl Into<String>) -> Response {
    plain(200, "text/plain").body(text.into())
}

fn ok() -> Response {
    text("ok")
}

fn error() -> Response {
    text("error")
}

/// Whether the box could do it.
fn did(is_done: bool) -> Response {
    if is_done { ok() } else { error() }
}

fn nothing(_: &Call) -> Response {
    ok()
}

fn system(call: &Call) -> Response {
    if call.params.is_empty() { error() } else { ok() }
}

impl Call<'_> {
    pub fn get(&self, name: &str) -> &str {
        self.params.get(name)
    }

    /// The first parameter by its position.
    pub fn first(&self) -> &str {
        self.params.get("1")
    }

    /// Whether the word is among the parameters.
    pub fn has_word(&self, word: &str) -> bool {
        self.params.iter().any(|(name, value)| is_position(name) && value == word)
    }

    /// The form the client wants.
    pub fn out(&self, bare: bool) -> Out {
        let is = |form| self.get("format") == form || !self.get(form).is_empty();
        let format = match (is("json"), is("xml")) {
            (true, _) => Format::Json,
            (_, true) => Format::Xml,
            _ => Format::Plain,
        };
        Out { format, bare }
    }
}

/// The number a text begins with, 0 without one.
fn number(text: &str) -> i64 {
    let text = text.trim_start();
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    let digits = &digits[..digits.find(|c: char| !c.is_ascii_digit()).unwrap_or(digits.len())];
    let number = digits.parse().unwrap_or(if digits.is_empty() { 0 } else { i64::MAX });
    let number = if text.starts_with('-') { -number } else { number };
    number.clamp(i32::MIN.into(), i32::MAX.into())
}

/// The hexadecimal number a text begins with, and the rest.
fn hex(text: &str) -> Option<(u64, &str)> {
    let text = text.trim_start();
    let digits = text.strip_prefix("0x").or(text.strip_prefix("0X")).unwrap_or(text);
    let (digits, rest) = digits.split_at(digits.find(|c: char| !c.is_ascii_hexdigit()).unwrap_or(digits.len()));
    Some((u64::from_str_radix(digits, 16).ok()?, rest))
}
